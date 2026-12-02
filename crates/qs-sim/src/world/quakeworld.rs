// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_main.c, SV_Frame, SVC_DirectConnect
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_user.c, SV_ExecuteUserCommand, SV_Spawn_f, SV_Begin_f

//! QuakeWorld's server frame and its clients' commands (`docs/spec/quakeworld.md`, QW-5.1 and
//! QW-8): the server runs its physics on its own clock, then reads each client's packet, its
//! string commands first.

use qc_builtins::mock::StaticBuffer;
use qc_progs::{Progs, QW_LIMIT_MAX_CLIENTS};
use qc_types::Slot;
use qc_vm::convert::double_to_float;

use super::{World, WorldError};
use crate::builtins::SimCall;
use crate::clients::{ClientId, NUM_SPAWN_PARMS, Role};
use crate::host_commands::{atoi, tokenize};
use crate::pmove::MoveCmd;
use crate::settings::Setting;

mod run_cmd;
mod userinfo;

impl World {
    /// QuakeWorld's `SV_Frame` (QW-5.1): `rand ()`, the clocks moved on by the frame's time as a
    /// float and the physics run unless paused, then each client's packet in slot order, the
    /// console's buffer, and the datagrams emptied as `SV_SendClientMessages` sends them.
    pub(super) fn frame_quakeworld(
        &mut self,
        progs: &Progs<'_>,
        frametime: f64,
    ) -> Result<(), WorldError> {
        // "keep the random time dependent"
        let _discarded = self.builtins.mock.engine_mut().rng.next_rand();
        if let Some(debugger) = &mut self.builtins.debugger {
            debugger.begin_frame();
        }
        if !self.builtins.paused {
            // `void SV_Frame (float time)`: `realtime += time; sv.time += time;`.
            let time = f64::from(double_to_float(frametime));
            self.builtins.quakeworld.realtime += time;
            self.builtins.mock.engine_mut().clock += time;
        }
        // QW-9.7: `SV_CheckTimeouts ();`.
        self.check_timeouts();
        if !self.builtins.paused {
            SimCall::frame(&mut self.machine, progs, &mut self.builtins)
                .physics_quakeworld()
                .map_err(WorldError::Frame)?;
        }
        // SV_ReadPackets: each client's packet, as the clients send in slot order.
        for id in self.maxplayers().ids() {
            self.read_packet_quakeworld(progs, id, frametime)?;
        }
        // SV_GetConsoleCommands and Cbuf_Execute.
        self.execute_console(progs);
        // QW-9.4: `SV_CheckVars ();`.
        self.check_vars();
        // SV_SendClientMessages: SV_UpdateToReliableMessages' `maxspeed/entgravity changes`,
        // which clear `sv.reliable_datagram` and `sv.datagram`, the mock's counts of them with
        // them (NET-5.1); then each client in use that `stuffcmd` marked dropped, `if (c->drop)
        // { SV_DropClient(c); c->drop = false; continue; }` (QW-3.9).
        let ids: Vec<ClientId> = self.maxplayers().ids().collect();
        let mut call = SimCall::frame(&mut self.machine, progs, &mut self.builtins);
        for &id in &ids {
            call.update_move_limits(id);
        }
        for id in ids {
            let in_use = self
                .builtins
                .messages
                .clients
                .get(id)
                .is_some_and(|slot| slot.active || slot.quakeworld.zombie_since.is_some());
            if in_use && self.builtins.mock.engine_mut().drops.remove(&id.slot()) {
                self.drop_quakeworld(progs, id)?;
            }
        }
        let messages = &mut self.builtins.messages;
        messages.datagram.clear();
        messages.reliable_datagram.clear();
        let buffers = &mut self.builtins.mock.engine_mut().buffers;
        buffers.unreliable = 0;
        buffers.reliable = 0;
        Ok(())
    }

    /// One client's packet (QW-8): a connection's `connect`, or a connected client's string
    /// commands, in the order sent, then its move (QW-11.1).
    fn read_packet_quakeworld(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        frametime: f64,
    ) -> Result<(), WorldError> {
        let commands = self
            .builtins
            .messages
            .clients
            .get_mut(id)
            .map_or_default(|slot| core::mem::take(&mut slot.commands));
        for text in commands {
            let words = tokenize(&text);
            let first = words.argv.first().map_or(&b""[..], Vec::as_slice);
            let active = self.builtins.messages.clients.is_active(id);
            match (active, first) {
                (false, b"connect") => {
                    let sent = words.argv.get(1).cloned().unwrap_or_default();
                    self.connect_quakeworld(progs, id, &sent)?;
                }
                (true, b"spawn") => self.spawn_quakeworld(progs, id, &words.argv)?,
                (true, b"setinfo") => self.setinfo_quakeworld(progs, id, &words.argv)?,
                (true, b"begin") => self.begin_quakeworld(progs, id, &words.argv)?,
                // QW-11.1: the oracle's client counts its moves from its first `soundlist`.
                (true, b"soundlist") if words.argv.get(2).is_some_and(|n| atoi(n) == 0) => {
                    if let Some(slot) = self.builtins.messages.clients.get_mut(id) {
                        slot.quakeworld.movemessages = Some(0);
                    }
                }
                // QW-8.4: the other signon commands and the rest of `ucmds` send the client
                // what it asks for and touch no QuakeC; any other is "Bad user command".
                _ => {}
            }
        }
        let Some(slot) = self.builtins.messages.clients.get_mut(id) else {
            return Ok(());
        };
        let Some(moves) = slot.quakeworld.movemessages.map(|m| m.saturating_add(1)) else {
            return Ok(());
        };
        slot.quakeworld.movemessages = Some(moves);
        let cmd = MoveCmd::sent(&mut slot.cmd, frametime, moves);
        SimCall::frame(&mut self.machine, progs, &mut self.builtins)
            .client_move(id, cmd)
            .map_err(WorldError::Frame)
    }

    /// `SV_Spawn_f` (QW-8.2): a connected client's edict cleared and named, its `gravity` 1 and
    /// `maxspeed` `sv_maxspeed` when the progs has those fields.
    fn spawn_quakeworld(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        argv: &[Vec<u8>],
    ) -> Result<(), WorldError> {
        if self.is_spawned(id) {
            // "Spawn not valid -- allready spawned"
            return Ok(());
        }
        // A spawn for another level starts the client over, `SV_New_f`, and so does a client
        // start past the last.
        let arg = |n: usize| argv.get(n).map_or(0, |word| atoi(word));
        // `n`, the first client whose details it sends: `if ( n < 0 || n > MAX_CLIENTS )`.
        let start = usize::try_from(arg(2))
            .ok()
            .filter(|&n| n <= QW_LIMIT_MAX_CLIENTS);
        if arg(1) != self.builtins.quakeworld.spawncount || start.is_none() {
            return Ok(());
        }
        let Some(name) = self
            .builtins
            .messages
            .clients
            .get(id)
            .map(|slot| slot.name.clone())
        else {
            return Ok(());
        };
        // `ent->v.netname = PR_SetString(host_client->name);`: the client's name buffer.
        let name = self
            .builtins
            .mock
            .engine_mut()
            .strings
            .set_static(StaticBuffer::ClientName(id.info_slot()), name);
        let mut call = SimCall::frame(&mut self.machine, progs, &mut self.builtins);
        call.clear_client_edict(id, name, 0);
        let ent = id.edict();
        // `val = GetEdictFieldValue(ent, "gravity"); if (val) val->_float = 1.0;`
        call.set_progs_field(ent, "gravity", Slot::from_f32(1.0));
        let maxspeed = call.setting(Setting::MaxSpeed);
        call.set_progs_field(ent, "maxspeed", Slot::from_f32(maxspeed));
        // `host_client->entgravity = 1.0;`, `host_client->maxspeed = sv_maxspeed.value;`.
        if let Some(slot) = call.sim.messages.clients.get_mut(id) {
            slot.quakeworld.entgravity = 1.0;
            slot.quakeworld.maxspeed = maxspeed;
        }
        Ok(())
    }

    /// `SV_Begin_f` (QW-8.3): a client not yet spawned is, then its parms go to `parm1` to
    /// `parm16` and `ClientConnect` and `PutClientInServer` run with `self` its edict.
    fn begin_quakeworld(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        argv: &[Vec<u8>],
    ) -> Result<(), WorldError> {
        let Some(slot) = self.builtins.messages.clients.get_mut(id) else {
            return Ok(());
        };
        // "don't begin again"
        if slot.spawned {
            return Ok(());
        }
        slot.spawned = true;
        let parms = slot.spawn_parms;
        let spawncount = argv.get(1).map_or(0, |word| atoi(word));
        if spawncount != self.builtins.quakeworld.spawncount {
            // "SV_Begin_f from different level": `SV_New_f`, which runs no QuakeC.
            return Ok(());
        }
        let role = slot.quakeworld.role;
        let ent = id.edict();
        let mut call = SimCall::frame(&mut self.machine, progs, &mut self.builtins);
        let entries = match role {
            Role::Player => vec![
                call.global("ClientConnect").as_i32(),
                call.global("PutClientInServer").as_i32(),
            ],
            // QW-9.8: `SV_SpawnSpectator ();`, then `SpectatorConnect` when the progs has it.
            Role::Spectator => {
                call.spawn_spectator(ent);
                let connect = call.function_named(b"SpectatorConnect");
                if connect == 0 {
                    Vec::new()
                } else {
                    vec![connect]
                }
            }
        };
        if !entries.is_empty() {
            for (n, parm) in (1..=NUM_SPAWN_PARMS).zip(parms) {
                call.set_global(&format!("parm{n}"), parm);
            }
        }
        for function in entries {
            call.set_time(call.clock());
            let value = call.value_of(ent);
            call.set_global("self", Slot::from_i32(value));
            call.run(function).map_err(WorldError::Frame)?;
        }
        // QW-9.5: the player and eye models' checksums looked up, `pmodel =
        // atoi(Info_ValueForKey (host_client->userinfo, "pmodel"));` and `emodel`'s, for a
        // warning printed to everyone.
        self.look_up_model_checks(id);
        Ok(())
    }
}

impl SimCall<'_, '_, '_> {
    /// Writes field `name` of the progs, not of the system set, when the progs has one:
    /// `GetEdictFieldValue`'s `if (val) val->_float = ...` (QW-8.2).
    fn set_progs_field(&mut self, n: usize, name: &str, value: Slot) {
        let Some(slot) = self
            .context
            .progs()
            .ed_find_field(name.as_bytes())
            .and_then(|def| usize::try_from(def.ofs).ok())
        else {
            return;
        };
        // A slot past the edict's fields is not written.
        let _written = self.context.machine().edicts_mut().set_field(
            qc_edict::EdictNumber::new(n),
            slot,
            value,
        );
    }
}

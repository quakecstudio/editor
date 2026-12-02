// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_main.c, SV_Frame, SV_DirectConnect
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_user.c, SV_ExecuteUserCommand, SV_Spawn_f, SV_Begin_f

//! QuakeWorld's server frame and its clients' commands (`docs/spec/quakeworld.md`, QW-5.1 and
//! QW-8): the server runs its physics on its own clock, then reads each client's packet, its
//! string commands first.

use qc_progs::{Progs, QW_LIMIT_MAX_CLIENTS};
use qc_types::Slot;
use qc_vm::convert::double_to_float;

use super::{World, WorldError};
use crate::builtins::SimCall;
use crate::clients::{ClientId, NUM_SPAWN_PARMS, SlotKind};
use crate::host_commands::{atoi, tokenize};
use crate::settings::Setting;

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
            SimCall::frame(&mut self.machine, progs, &mut self.builtins)
                .physics_quakeworld()
                .map_err(WorldError::Frame)?;
        }
        // SV_ReadPackets: each client's packet, as the clients send in slot order.
        for id in self.maxplayers().ids() {
            self.read_packet_quakeworld(progs, id)?;
        }
        // SV_GetConsoleCommands and Cbuf_Execute.
        self.execute_console(progs);
        // SV_SendClientMessages: `SZ_Clear (&sv.reliable_datagram); SZ_Clear (&sv.datagram);`,
        // the mock's counts of them with them (NET-5.1).
        let messages = &mut self.builtins.messages;
        messages.datagram.clear();
        messages.reliable_datagram.clear();
        let buffers = &mut self.builtins.mock.engine_mut().buffers;
        buffers.unreliable = 0;
        buffers.reliable = 0;
        Ok(())
    }

    /// One client's packet (QW-8): a connection's `connect`, or a connected client's string
    /// commands, in the order sent.
    fn read_packet_quakeworld(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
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
                    let name = words.argv.get(1).cloned().unwrap_or_default();
                    self.connect_quakeworld(progs, id, name)?;
                }
                (true, b"spawn") => self.spawn_quakeworld(progs, id, &words.argv)?,
                (true, b"begin") => self.begin_quakeworld(progs, id, &words.argv)?,
                // QW-8.4: the other signon commands and the rest of `ucmds` send the client
                // what it asks for and touch no QuakeC; any other is "Bad user command".
                _ => {}
            }
        }
        Ok(())
    }

    /// `SV_DirectConnect` (QW-8.1): slot `id` connected as `name`, its spawn parms
    /// `SetNewParms`'.
    fn connect_quakeworld(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        name: Vec<u8>,
    ) -> Result<(), WorldError> {
        if let Some(active) = self
            .builtins
            .mock
            .engine_mut()
            .clients_active
            .get_mut(id.slot())
        {
            *active = true;
        }
        if let Some(slot) = self.builtins.messages.clients.get_mut(id) {
            slot.active = true;
            slot.spawned = false;
            slot.kind = SlotKind::Local;
            slot.name = name;
        }
        let mut call = SimCall::frame(&mut self.machine, progs, &mut self.builtins);
        let new_parms = call.global("SetNewParms").as_i32();
        call.run(new_parms).map_err(WorldError::Frame)?;
        let parms: [Slot; NUM_SPAWN_PARMS] =
            core::array::from_fn(|n| call.global(&format!("parm{}", n.saturating_add(1))));
        if let Some(slot) = call.sim.messages.clients.get_mut(id) {
            slot.spawn_parms = parms;
        }
        Ok(())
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
        let name = self.make_string(name);
        let mut call = SimCall::frame(&mut self.machine, progs, &mut self.builtins);
        call.clear_client_edict(id, name, 0);
        let ent = id.edict();
        // `val = GetEdictFieldValue(ent, "gravity"); if (val) val->_float = 1.0;`
        call.set_progs_field(ent, "gravity", Slot::from_f32(1.0));
        let maxspeed = call.setting(Setting::MaxSpeed);
        call.set_progs_field(ent, "maxspeed", Slot::from_f32(maxspeed));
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
        let mut call = SimCall::frame(&mut self.machine, progs, &mut self.builtins);
        for (n, parm) in (1..=NUM_SPAWN_PARMS).zip(parms) {
            call.set_global(&format!("parm{n}"), parm);
        }
        let ent = id.edict();
        for entry in ["ClientConnect", "PutClientInServer"] {
            call.set_time(call.clock());
            let value = call.value_of(ent);
            call.set_global("self", Slot::from_i32(value));
            let function = call.global(entry).as_i32();
            call.run(function).map_err(WorldError::Frame)?;
        }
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

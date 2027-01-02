// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_checkclient_Internal, PF_dropclient, PF_spawnclient, PF_clienttype, PF_aim, PF_setspawnparms, PF_changelevel
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_init.c, SV_SpawnServer
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_phys.c, SV_Physics
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_main.c, SV_ExtractFromUserinfo, SV_DropClient

//! The builtins of FTE's about the client slots, and which level the clients go to next
//! (FTEBI-33).

use qc_builtins::fte::{Escapes, FteError, Function, quoted};
use qc_builtins::info::InfoTable;
use qc_progs::Game;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{double_to_int, float_to_int, int_to_float};
use qs_units::Vec3;

use super::connection::NetAdr;
use super::{
    ClientId, ClientParms, ClientSlot, Connection, Hexen2Client, Lifecycle, QuakeFlags,
    QuakeWorldClient, Role, SlotKind, Tell,
};
use crate::builtins::{PARM0, PARM1};
use crate::messages::{BIT_MASK, BYTE_SHIFT, Vis};
use crate::pmove::MoveCmd;
use crate::server::ServerCall;
use crate::settings::Setting;
use crate::spawn::c_atof;
use crate::user_commands::atoi;

/// The furthest that `checkclient` sees.
const SIGHT: f32 = 2048.0;
/// `autoaimdot` of a client that wants no aim.
const NO_AIM: f32 = 2.0;
/// `CLIENTTYPE_*`.
const DISCONNECTED: f32 = 0.0;
const REAL: f32 = 1.0;
const BOT: f32 = 2.0;
const NOT_A_CLIENT: f32 = 3.0;
/// `MAX_QPATH`.
const NAME: usize = 128;
const MS_PER_SECOND: f64 = 1000.0;
/// How many milliseconds one move of a bot lasts.
const SHORTEST_MOVE: f64 = 1000.0 / 77.0;
const LONGEST_MOVE: f64 = 250.0;
/// An angle as a message has it: how many steps a degree has as FTE counts them for a bot, and how
/// many degrees a step is.
const ANGLE_STEPS: f32 = 65535.0 / 360.0;
const ANGLE_STEP: f32 = 360.0 / 65536.0;
const ANGLE_MASK: i32 = 0xffff;
/// `SFL_NEW_UNIT` and `SFL_NEW_EPISODE` of `serverflags`: Hexen II keeps no level it has left.
const FORGETS_LEVELS: i32 = 16 | 32;

/// Where the client that `checkclient` chose last was, and the leaves that it saw: `None` when no
/// one asks which, id's `checkpvs`.
#[derive(Clone, Debug)]
pub(crate) struct Watched {
    eye: Vec3,
    leaves: Option<Vec<u8>>,
}

impl Default for Watched {
    /// A client that sees nothing.
    fn default() -> Self {
        Self {
            eye: Vec3::ZERO,
            leaves: Some(Vec::new()),
        }
    }
}

impl Watched {
    pub(crate) const fn new(eye: Vec3, leaves: Option<Vec<u8>>) -> Self {
        Self { eye, leaves }
    }

    /// Whether the client may see `view`: the leaf there, numbered from the first after leaf 0, is
    /// one that it sees.
    pub(crate) fn sees(&self, vis: &Vis, view: Vec3) -> bool {
        let Some(leaves) = &self.leaves else {
            return true;
        };
        let leaf = vis.point_in_leaf(view).and_then(|leaf| leaf.checked_sub(1));
        leaf.is_some_and(|leaf| {
            let byte = leaves.get(leaf >> BYTE_SHIFT);
            byte.is_some_and(|byte| byte & (1 << (leaf & BIT_MASK)) != 0)
        })
    }

    /// Whether `view` is as near to the client as FTE's `checkclient` sees (FTEBI-33.1).
    pub(crate) fn is_near(&self, view: Vec3) -> bool {
        let away = view - self.eye;
        away.dot(away) <= SIGHT * SIGHT
    }
}

impl Role {
    /// What FTE's console says of a client that has left (FTEBI-33.4).
    pub(crate) fn removed(self, name: &[u8]) -> Vec<u8> {
        let what = match self {
            Self::Player => b"Client \"".as_slice(),
            Self::Spectator => b"Spectator \"",
        };
        [what, name, b"\" removed\n"].concat()
    }
}

impl ServerCall<'_, '_, '_> {
    /// Answers `function` when it is one about the slots.
    pub(crate) fn slot_builtin(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::Dropclient => self.fte_dropclient(),
            Function::Spawnclient => self.fte_spawnclient(),
            Function::Clienttype => self.fte_clienttype(),
            Function::Setspawnparms => self.fte_setspawnparms(),
            Function::Changelevel => self.fte_changelevel(),
            _ => return None,
        })
    }

    /// `PF_dropclient` (FTEBI-33.4).
    fn fte_dropclient(&mut self) -> Result<(), RunError> {
        let n = self.vm.parm_edict(PARM0)?;
        let Some(id) = self.client_of(n) else {
            return Ok(());
        };
        let slot = self.server.clients.get(id);
        let is_here = id == ClientId::FIRST
            && slot.is_some_and(|slot| slot.kind == SlotKind::Local && slot.is_active());
        let engine = self.server.builtins.engine_mut();
        if is_here {
            engine.append_command(b"disconnect\n");
        } else {
            engine.drops.insert(id.slot());
        }
        Ok(())
    }

    /// `PF_spawnclient` (FTEBI-33.5).
    fn fte_spawnclient(&mut self) -> Result<(), RunError> {
        let is_free = |id: &ClientId| {
            let slot = self.server.clients.get(*id);
            slot.is_some_and(|slot| !slot.is_in_use() && slot.name.is_empty())
        };
        let Some(id) = self.server.clients.max().ids().find(is_free) else {
            return self.set_return_entity(0);
        };
        let userid = self.next_userid();
        self.seat_bot(id, userid, ClientParms::default());
        // No function of the program's is told of it.
        self.set_up_fte_client(id, 0);
        if let Some(slot) = self.server.clients.get_mut(id) {
            slot.enter_game();
        }
        self.set_return_entity(id.edict())
    }

    /// Puts a client of the program's own in slot `id`, with the number `userid` and `parms`.
    fn seat_bot(&mut self, id: ClientId, userid: i32, parms: ClientParms) {
        let game = self.game();
        let realtime = self.server.quakeworld.realtime;
        let maxspeed = self.setting(Setting::MaxSpeed);
        let flags = QuakeFlags {
            active: true,
            spawned: false,
        };
        let lifecycle = match game {
            Game::Quake => Lifecycle::Quake(flags),
            Game::Hexen2 => Lifecycle::Hexen2(Box::new(Hexen2Client {
                flags,
                ..Hexen2Client::default()
            })),
            Game::QuakeWorld => Lifecycle::QuakeWorld(Box::new(QuakeWorldClient {
                connection: Connection::connect(NetAdr::default(), 0, realtime),
                userid,
                connection_started: realtime,
                entgravity: 1.0,
                maxspeed,
                ..QuakeWorldClient::default()
            })),
        };
        if let Some(slot) = self.server.clients.get_mut(id) {
            *slot = ClientSlot {
                lifecycle,
                kind: SlotKind::Bot,
                spawn_parms: parms,
                ..ClientSlot::default()
            };
            slot.fte.userid = userid;
        }
        let engine = self.server.builtins.engine_mut();
        engine.drops.remove(&id.slot());
        if let Some(active) = engine.clients_active.get_mut(id.slot()) {
            *active = true;
        }
    }

    /// The end of `SV_SpawnServer`: the program's bots go on to the level that has started. Each
    /// enters as a player does (FTEBI-33.11). `carried` are those of a server that has emptied its
    /// slots.
    pub(crate) fn rejoin_bots(
        &mut self,
        carried: impl IntoIterator<Item = (ClientId, ClientParms)>,
    ) -> Result<(), RunError> {
        for (id, parms) in carried {
            let userid = parms.stayed.map_or(0, |stayed| stayed.userid);
            self.seat_bot(id, userid, parms);
        }
        for id in self.server.clients.max().ids() {
            let slot = self.server.clients.get(id);
            let waits = slot.is_some_and(|slot| {
                slot.kind == SlotKind::Bot && slot.is_active() && !slot.is_spawned()
            });
            if waits {
                self.rejoin_bot(id)?;
            }
        }
        Ok(())
    }

    fn rejoin_bot(&mut self, id: ClientId) -> Result<(), RunError> {
        let n = id.edict();
        self.read_userinfo(id, Tell::Everyone)?;
        let Some(slot) = self.server.clients.get(id) else {
            return Ok(());
        };
        let (name, colors, parms) = (slot.name.clone(), slot.colors, slot.spawn_parms.clone());
        self.give_parms(&parms);
        let name = self.server.builtins.engine_mut().strings.make(name);
        self.set_up_fte_client(id, name);
        self.set_progs_field(n, "clientcolors", Slot::from_f32(int_to_float(colors)));
        for entry in ["ClientConnect", "PutClientInServer"] {
            let function = self.global(entry).as_i32();
            if function != 0 {
                self.enter_with(id, function, 0.0)?;
            }
        }
        if let Some(slot) = self.server.clients.get_mut(id) {
            slot.enter_game();
            if let Some(link) = slot.link_mut() {
                link.sendinfo = true;
            }
        }
        Ok(())
    }

    /// The part of `SV_Physics` that moves a bot of a QuakeWorld program's as the program's fields
    /// say, once it has waited long enough (FTEBI-33.12).
    pub(crate) fn move_bot(&mut self, id: ClientId, frametime: f64) -> Result<(), RunError> {
        let Some(slot) = self.server.clients.get_mut(id) else {
            return Ok(());
        };
        slot.fte.unmoved += frametime * MS_PER_SECOND;
        if slot.fte.unmoved < SHORTEST_MOVE {
            return Ok(());
        }
        let msec = u8::try_from(double_to_int(slot.fte.unmoved.min(LONGEST_MOVE))).unwrap_or(0);
        slot.fte.unmoved = (slot.fte.unmoved - f64::from(msec)).min(LONGEST_MOVE);
        let n = id.edict();
        let angle = |angle: f32| {
            let steps = float_to_int(angle * ANGLE_STEPS) & ANGLE_MASK;
            int_to_float(steps) * ANGLE_STEP
        };
        let speed = |speed: f32| {
            let speed = float_to_int(speed).clamp(i16::MIN.into(), i16::MAX.into());
            i16::try_from(speed).unwrap_or(0)
        };
        let mut buttons = 0;
        for (button, bit) in [("button0", 1), ("button2", 2)] {
            if self.float(n, button) != 0.0 {
                buttons |= bit;
            }
        }
        let cmd = MoveCmd {
            msec,
            angles: <[f32; 3]>::from(self.vector(n, "v_angle")).map(angle),
            moves: <[f32; 3]>::from(self.progs_vector(n, "movement")).map(speed),
            buttons,
            impulse: 0,
        };
        self.client_move(id, [cmd, cmd, cmd], 0)
    }

    /// `PF_clienttype` (FTEBI-33.6).
    fn fte_clienttype(&mut self) -> Result<(), RunError> {
        let n = self.vm.parm_edict(PARM0)?;
        let id = self.client_of(n);
        let slot = id.and_then(|id| self.server.clients.get(id));
        let kind = match slot {
            None => NOT_A_CLIENT,
            Some(slot) if !slot.is_active() => DISCONNECTED,
            Some(slot) => match slot.kind {
                SlotKind::Bot => BOT,
                // The host's own bots play as people do, and a program that drives its bots
                // itself must not drive them.
                SlotKind::Local | SlotKind::HostBot => REAL,
            },
        };
        self.set_return(kind)
    }

    /// `PF_setspawnparms` (FTEBI-33.7).
    fn fte_setspawnparms(&mut self) -> Result<(), RunError> {
        let n = self.vm.parm_edict(PARM0)?;
        let slot = self.client_of(n).and_then(|id| self.server.clients.get(id));
        let Some(parms) = slot.map(|slot| slot.spawn_parms.clone()) else {
            return self.refuse(FteError::Refused("Entity is not a client"));
        };
        self.give_parms(&parms);
        Ok(())
    }

    /// `PF_changelevel` (FTEBI-33.8).
    fn fte_changelevel(&mut self) -> Result<(), RunError> {
        let engine = self.server.builtins.engine_mut();
        if core::mem::replace(&mut engine.changelevel_issued, true) {
            return Ok(());
        }
        let mut map = self.parm_text(PARM0);
        let has_spot = match self.game() {
            Game::Quake | Game::QuakeWorld => self.argc() == 2,
            Game::Hexen2 => {
                let flags = float_to_int(self.global("serverflags").as_f32());
                if flags & FORGETS_LEVELS != 0 {
                    map.insert(0, b'*');
                }
                true
            }
        };
        let word = |text: &[u8]| quoted(text, NAME, Escapes::None);
        let mut command = [b"\nchangelevel ".as_slice(), &word(&map)].concat();
        if has_spot {
            command.push(b' ');
            command.extend(word(&self.parm_text(PARM1)));
        }
        command.push(b'\n');
        self.server.builtins.engine_mut().append_command(&command);
        Ok(())
    }

    /// `autoaimdot`, which is a whole number: how far entity `n` may turn to aim (FTEBI-33.2).
    pub(crate) fn allowed_aim(&self, n: usize) -> f32 {
        let widest = self.setting(Setting::Aim);
        // The last slot has none of its own.
        let is_last = n == self.server.clients.max().get();
        let Some(id) = self.client_of(n).filter(|_| !is_last) else {
            return widest;
        };
        let wants = |key: &[u8]| self.info_text(InfoTable::User(id.info_slot()), key);
        if atoi(&wants(b"noaim")) > 0 {
            return NO_AIM;
        }
        let own = wants(b"aim");
        if own.is_empty() {
            return int_to_float(float_to_int(widest));
        }
        let own = float_to_int(c_atof(&own));
        // The cosine of an angle of 2 degrees or more, cut to a whole number.
        if own > 1 {
            let turn = f64::from(own).to_radians().cos();
            return int_to_float(double_to_int(turn));
        }
        int_to_float(own)
    }
}

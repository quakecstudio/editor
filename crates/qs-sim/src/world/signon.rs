// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1996-2001 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2007-2008 Kristian Duske
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/host_cmd.c, Host_PreSpawn_f, Host_Spawn_f, Host_Begin_f
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/cl_main.c, CL_SignonReply
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/cl_main.c, CL_SignonReply
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/host_cmd.c, Host_Spawn_f

//! How a client enters the game (PHYS-10): its slot taken, the level's data sent, its edict made
//! by the program's `PutClientInServer`, and its first move. QuakeWorld's clients enter by their
//! own messages, in `quakeworld/userinfo.rs`.

use qc_builtins::info::InfoTable;
use qc_progs::{Game, Progs};
use qc_types::Slot;
use qc_vm::convert::float_to_int;

use super::{World, WorldError};
use crate::clients::{ClientId, ConnectParms, LOOPBACK_ADDRESS, SlotKind};
use crate::spawn::{PlayerClass, ftoi};
use crate::user_commands::{COLOR_MASK, COLOR_SHIFT, ClientStage};

/// The stages of a client's entry, `CL_SignonReply`'s answers and the server's commands for
/// them (PHYS-10.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signon {
    /// `SV_ConnectClient`: the client's slot taken and its spawn parms chosen.
    Connect,
    /// `prespawn`, `Host_PreSpawn_f`: the map's signon data sent.
    Prespawn,
    /// `spawn`, `Host_Spawn_f`: the player's edict made.
    Spawn,
    /// `begin`, `Host_Begin_f`: the player moves from the next frame.
    Begin,
}

impl World {
    /// Client `id` connects in the next frame, at its `SV_CheckForNewClients` (PHYS-10.7);
    /// it then sends `prespawn`, `spawn` and `begin` as string commands.
    pub fn connect_next_frame(&mut self, id: ClientId) {
        if let Some(slot) = self.server.clients.get_mut(id) {
            slot.connecting = true;
        }
    }

    /// A local client enters the game in the first free slot, as `SV_CheckForNewClients` gives
    /// a new connection the first slot not active and `SV_ConnectClient` and `Host_Spawn_f`
    /// bring it in (NET-7.4, PHYS-10): every stage of [`Signon`] at once, as a host that does
    /// not count the frames between them does. Returns its slot, `None` when every slot is
    /// active, where id's server stops with "Host_CheckForNewClients: no free clients" and the
    /// world refuses the client instead (NET-7.4), and when the program keeps it out (FTEBI-38.8).
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when a function fails.
    pub fn connect(&mut self, progs: &Progs<'_>) -> Result<Option<ClientId>, WorldError> {
        let Some(id) = self.server.clients.free() else {
            return Ok(None);
        };
        // NET-7.12: what a client that had the slot set is not the new one's.
        drop(self.local_consoles.remove(&id));
        match self.game() {
            Game::QuakeWorld => {
                return Ok(self.connect_local_quakeworld(progs, id)?.then_some(id));
            }
            Game::Quake | Game::Hexen2 => {}
        }
        Ok(self.connect_stages(progs, id)?.then_some(id))
    }

    /// A local client enters the game in slot `id`, as [`World::connect`] brings one into the
    /// first free slot: the preview host's other local players come back to their own slots
    /// on the next level, so each takes the parms its slot carried (NET-7.13). Returns false,
    /// and does nothing, when the slot is active or past the last, or when the program keeps the
    /// client out (FTEBI-38.8).
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when a function fails.
    pub fn connect_in(&mut self, progs: &Progs<'_>, id: ClientId) -> Result<bool, WorldError> {
        let free = self
            .server
            .clients
            .get(id)
            .is_some_and(|slot| !slot.is_active());
        if !free {
            return Ok(false);
        }
        match self.game() {
            Game::QuakeWorld => {
                return self.connect_local_quakeworld(progs, id);
            }
            Game::Quake | Game::Hexen2 => {}
        }
        self.connect_stages(progs, id)
    }

    /// Every stage of [`Signon`] for a local client in slot `id`, at once. Gives `false` for one
    /// that the program keeps out (FTEBI-38.8).
    fn connect_stages(&mut self, progs: &Progs<'_>, id: ClientId) -> Result<bool, WorldError> {
        for stage in [
            Signon::Connect,
            Signon::Prespawn,
            Signon::Spawn,
            Signon::Begin,
        ] {
            if stage == Signon::Spawn {
                self.signon_reply_identity(progs, id)?;
                // H2-16.7: a client coming into a level of its unit is restored before it
                // spawns, as `RestoreClients` runs before the clients reconnect.
                self.restore_client(progs, id).map_err(WorldError::Hub)?;
            }
            self.signon(progs, id, stage)?;
            if !self.server.clients.is_active(id) {
                return Ok(false);
            }
            // PHYS-10.8: the spawn stage's frame ends with `SV_UpdateToReliableMessages`, so
            // the name and colours the client sent follow the spawn message.
            if stage == Signon::Spawn {
                self.call(progs).update_to_reliable_messages();
            }
        }
        Ok(true)
    }

    /// `CL_SignonReply`'s answer before `spawn` (PHYS-10.8): the first client's `name` and
    /// `color` string commands from `_cl_name` and `_cl_color`, and Hexen II's `playerclass`
    /// from `_cl_playerclass` (H2-13.6), which the server runs as
    /// PHYS-11.7 says, so a name or colour the console set before the client connected is the
    /// spawned player's. Another local client keeps the slot's (NET-7.4), and in Hexen II sends
    /// its class in turn (H2-29.2).
    fn signon_reply_identity(&mut self, progs: &Progs<'_>, id: ClientId) -> Result<(), WorldError> {
        if id != ClientId::FIRST {
            match self.game() {
                Game::Hexen2 => {
                    let class = format!("playerclass {}\n", self.class_in_turn(id).number());
                    self.reply_with(progs, id, class.as_bytes())?;
                }
                Game::Quake | Game::QuakeWorld => {}
            }
            return Ok(());
        }
        let cvars = &self.server.builtins.engine().cvars;
        let name = cvars.text("_cl_name").unwrap_or_default().to_owned();
        let color = float_to_int(cvars.value("_cl_color").unwrap_or(0.0));
        let top = color.wrapping_shr(COLOR_SHIFT);
        let bottom = color & COLOR_MASK;
        let mut replies = vec![format!("name \"{name}\"\n")];
        // H2-13.6: Hexen II's client sends `playerclass %i` of `cl_playerclass.integer` between
        // the two.
        match self.game() {
            Game::Hexen2 => {
                let class = ftoi(cvars.value("_cl_playerclass").unwrap_or(0.0));
                replies.push(format!("playerclass {class}\n"));
            }
            Game::Quake | Game::QuakeWorld => {}
        }
        replies.push(format!("color {top} {bottom}\n"));
        for text in replies {
            self.reply_with(progs, id, text.as_bytes())?;
        }
        Ok(())
    }

    /// The command `text` of client `id`, which is not in the game yet.
    pub(super) fn reply_with(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        text: &[u8],
    ) -> Result<(), WorldError> {
        self.call(progs)
            .client_command(id.edict(), text, ClientStage::Connecting)
            .map_err(WorldError::Frame)?;
        // FTE's program may give the command back.
        self.do_waiting(progs)
    }

    /// The Hexen II class a client other than the first sends in slot `id` (H2-29.2, BOT-10.1):
    /// the class as many places after the first player's `_cl_playerclass` as the slot's number.
    pub(crate) fn class_in_turn(&self, id: ClientId) -> PlayerClass {
        let first = self.server.builtins.engine().cvars.value("_cl_playerclass");
        PlayerClass::new(ftoi(first.unwrap_or(0.0))).in_turn(id.slot())
    }

    /// One stage of client `id`'s entry (PHYS-10.7): a local client's take a frame each, the
    /// server running each before that frame's moves and physics.
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when a function fails.
    pub fn signon(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        stage: Signon,
    ) -> Result<(), WorldError> {
        match stage {
            Signon::Connect => self.signon_connect(progs, id, SlotKind::Local),
            Signon::Prespawn => {
                let mut call = self.call(progs);
                call.prespawn(id);
                call.flush_signon(id);
                Ok(())
            }
            Signon::Spawn => self.signon_spawn(progs, id),
            Signon::Begin => {
                self.call(progs).begin(id);
                Ok(())
            }
        }
    }

    /// `SV_ConnectClient` for a client of `kind` (PHYS-10.7, NET-7.4, BOT-1.2), its parms what
    /// it carries from the last level, the saved ones in a loaded game, else `SetNewParms`'.
    pub(super) fn signon_connect(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        kind: SlotKind,
    ) -> Result<(), WorldError> {
        // PHYS-10.5: a saved game's world keeps the parms it saved.
        let parms = if self.server.loaded {
            ConnectParms::Saved
        } else {
            let is_ftes = self.profile().starts_as_fte();
            let carried = self.carried.as_mut().and_then(|c| c.slot_mut(id));
            // FTE's slot is its client's alone: the next one in it starts anew.
            let carried = if is_ftes {
                carried.and_then(Option::take)
            } else {
                carried.and_then(|parms| parms.clone())
            };
            carried.map_or(ConnectParms::New, ConnectParms::Carried)
        };
        if kind == SlotKind::Local
            && matches!(parms, ConnectParms::New)
            && self.keeps_out(progs, id)?
        {
            return Ok(());
        }
        let mut call = self.call(progs);
        // NET-2.1: a host that did not settle the world has its baselines made now.
        if call.server.messages.baselines.is_empty() {
            call.create_baselines().map_err(WorldError::Frame)?;
        }
        call.connect_client(id, kind, parms)
            .map_err(WorldError::Frame)
    }

    /// Whether the program keeps out the client that asks for slot `id` of a game without packets
    /// (FTEBI-38.8). The console says why.
    fn keeps_out(&mut self, progs: &Progs<'_>, id: ClientId) -> Result<bool, WorldError> {
        let version = self.server.messages.protocol.version();
        let info = self.server.builtins.engine().cvars.info();
        let userinfo = info
            .table(InfoTable::User(id.info_slot()))
            .as_bytes()
            .to_vec();
        let mut call = self.call(progs);
        let refusal = call.program_refuses(LOOPBACK_ADDRESS, &userinfo, Some(version));
        let Some(reason) = refusal.map_err(WorldError::Frame)? else {
            return Ok(false);
        };
        self.print([reason.as_slice(), b"\n"].concat());
        Ok(true)
    }

    /// `Host_Spawn_f` (PHYS-10.1): client `id`'s edict cleared and named, its parms set, then
    /// `ClientConnect` and `PutClientInServer`, and the spawn message (NET-2.4).
    fn signon_spawn(&mut self, progs: &Progs<'_>, id: ClientId) -> Result<(), WorldError> {
        let Some(slot) = self.server.clients.get(id) else {
            return Ok(());
        };
        let (name, colors, parms) = (slot.name.clone(), slot.colors, slot.spawn_parms.clone());
        let name = self.make_string(name);
        let loaded = self.server.loaded;
        let is_ftes = self.profile().starts_as_fte();
        let mut call = self.call(progs);
        // H2-29.4: Hexen II clears the message before the entrance script, so what it writes
        // to the client is sent; Quake's spawn message clears it after (NET-2.4).
        match call.game() {
            Game::Hexen2 => {
                call.clear_client_message(id);
            }
            Game::Quake | Game::QuakeWorld => {}
        }
        // PHYS-10.5: a saved game's world is "fully inited allready": no spawn functions.
        if loaded {
            if is_ftes {
                call.restore_fte_client(id).map_err(WorldError::Frame)?;
            }
            return call.spawn_message(id).map_err(WorldError::Frame);
        }
        let ent = id.edict();
        // H2-13.3: a Hexen II player whose stats a level change restored keeps its edict and
        // runs no entry point, but under `deathmatch.integer`.
        let restored = match call.game() {
            Game::Hexen2 => {
                call.float(ent, "stats_restored") != 0.0
                    && float_to_int(
                        call.server
                            .builtins
                            .engine()
                            .cvars
                            .value("deathmatch")
                            .unwrap_or(0.0),
                    ) == 0
            }
            Game::Quake | Game::QuakeWorld => false,
        };
        if restored {
            if is_ftes {
                call.start_view(id).map_err(WorldError::Frame)?;
            }
            return call.spawn_message(id).map_err(WorldError::Frame);
        }
        if is_ftes {
            call.set_up_fte_client(id, name);
            call.bring_in_fte_client(id).map_err(WorldError::Frame)?;
            return call.spawn_message(id).map_err(WorldError::Frame);
        }
        call.clear_client_edict(id, name, colors);
        call.give_parms(&parms);
        call.set_time(call.clock());
        let value = call.value_of(ent);
        call.set_global("self", Slot::from_i32(value));
        for entry in ["ClientConnect", "PutClientInServer"] {
            let function = call.global(entry).as_i32();
            call.run_entry(id, function).map_err(WorldError::Frame)?;
        }
        call.spawn_message(id).map_err(WorldError::Frame)
    }
}

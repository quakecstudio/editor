// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_user.c, SV_SetUpClientEdict, SV_Begin_Core, SV_SpawnSpectator
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, ED_Spawned

//! How FTEQW brings a client into the game (FTEBI-21.57, FTEBI-21.58).

use qc_builtins::info::InfoTable;
use qc_edict::EdictNumber;
use qc_progs::Game;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, int_to_float};
use qs_units::Vec3;

use crate::clients::{ClientId, Lifecycle, Role};
use crate::parms::{ClientParms, LeftPlayer};
use crate::physics::MoveType;
use crate::server::ServerCall;
use crate::user_commands::atoi;

/// The last colour that a player may wear, and the shift of the top one in the byte of both.
const LAST_COLOR: i32 = 13;
const TOP_COLORS: i32 = 16;
/// `playercolor & 15`: the colour of a player's trousers, which is its team.
const BOTTOM_COLOR: i32 = 15;
/// What a player has where the program has no `PutClientInServer`.
const HEALTH: f32 = 100.0;
const VIEW_HEIGHT: f32 = 22.0;
const PLAYER_MINS: Vec3 = Vec3::new(-16.0, -16.0, -24.0);
const PLAYER_MAXS: Vec3 = Vec3::new(16.0, 16.0, 32.0);

impl ServerCall<'_, '_, '_> {
    /// Whether a client plays or watches.
    pub(super) fn role_of(&self, id: ClientId) -> Role {
        let slot = self.server.clients.get(id);
        slot.map_or_default(|slot| match slot.lifecycle() {
            Lifecycle::QuakeWorld(client) => client.role,
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => Role::Player,
        })
    }

    /// `playercolor`: the colours of a client in one byte.
    fn colors_of(&mut self, id: ClientId) -> i32 {
        let [top, bottom] = match self.game() {
            Game::QuakeWorld => [b"topcolor".as_slice(), b"bottomcolor"].map(|key| {
                let info = self.server.builtins.engine_mut().cvars.info_mut();
                atoi(
                    info.value_for_key(InfoTable::User(id.info_slot()), key)
                        .text(),
                )
            }),
            Game::Quake | Game::Hexen2 => {
                let colors = self.server.clients.get(id).map_or(0, |slot| slot.colors);
                [colors.div_euclid(TOP_COLORS), colors & BOTTOM_COLOR]
            }
        }
        .map(|color| color.clamp(0, LAST_COLOR));
        top.saturating_mul(TOP_COLORS).saturating_add(bottom)
    }

    /// The class that a client of Hexen II's has chosen.
    pub(super) fn class_of(&self, id: ClientId) -> Option<f32> {
        let slot = self.server.clients.get(id)?;
        match slot.lifecycle() {
            Lifecycle::Hexen2(client) => Some(client.playerclass).filter(|class| *class != 0.0),
            Lifecycle::Quake(_) | Lifecycle::QuakeWorld(_) => None,
        }
    }

    /// `SV_SetUpClientEdict`: the entity of a client that is about to enter, its name `name`. A
    /// program of NetQuake's keeps what it has put in it (FTEBI-21.57).
    pub(crate) fn set_up_client_fteqw(&mut self, id: ClientId, name: i32) {
        let n = id.edict();
        match self.game() {
            Game::Quake => {}
            Game::QuakeWorld | Game::Hexen2 => {
                self.clear_entity(n);
                self.server.fteqw.fields.forget(n);
            }
        }
        self.set_entity_raw(n, "netname", name);
        self.start_entity(n);
        self.give_team(id);
        self.server.fteqw.time = self.clock();
        self.set_float(n, "colormap", i32::try_from(n).map_or(0.0, int_to_float));
        let colors = self.colors_of(id);
        self.set_extra(n, "clientcolors", int_to_float(colors));
        self.set_up_player(n);
    }

    /// The name of the client's team in the field that `teamfield` named (FTEBI-39.6).
    pub(super) fn give_team(&mut self, id: ClientId) {
        let Some(field) = self.server.fteqw.team_field else {
            return;
        };
        let team = self.team_of(id);
        let strings = &mut self.server.builtins.engine_mut().strings;
        let text = Slot::from_i32(strings.make(team));
        let edicts = self.vm.machine().edicts_mut();
        // A slot past the edict's fields is not written.
        let _written = edicts.set_field(EdictNumber::new(id.edict()), field, text);
    }

    /// `ED_Spawned`: what an entity starts with (FTEBI-15.2).
    fn start_entity(&mut self, n: usize) {
        let (machine, progs) = self.vm.program();
        let versions = &self.server.builtins.engine().fte.versions;
        versions.start(EdictNumber::new(n), machine, progs);
    }

    /// `SV_Begin_Core`: a client's player enters the game (FTEBI-21.58), with the parms it came
    /// with in `parm1` and on.
    pub(crate) fn begin_fteqw(
        &mut self,
        id: ClientId,
        parms: &ClientParms,
    ) -> Result<(), RunError> {
        let n = id.edict();
        self.server.fteqw.time = self.clock();
        let colors = self.colors_of(id);
        self.set_extra(n, "clientcolors", int_to_float(colors));
        match self.game() {
            Game::QuakeWorld => {}
            Game::Quake | Game::Hexen2 => {
                self.set_float(n, "team", int_to_float(colors & BOTTOM_COLOR));
                let local = self
                    .server
                    .builtins
                    .engine_mut()
                    .strings
                    .make(b"local".to_vec());
                self.set_extra_slots(n, "netaddress", [Slot::from_i32(local)]);
            }
        }
        if let Some(class) = self.class_of(id) {
            self.set_extra(n, "playerclass", class);
        }
        self.give_parms(parms);
        match self.role_of(id) {
            Role::Spectator => {
                self.set_vector(n, "origin", Vec3::ZERO);
                self.set_vector(n, "view_ofs", Vec3::new(0.0, 0.0, VIEW_HEIGHT));
                self.set_float(n, "movetype", MoveType::Noclip.to_float());
                self.put_at_start(n);
                self.enter_with("SpectatorConnect", n)?;
            }
            Role::Player => {
                match &parms.player {
                    Some(player) => self.enter_again(id, player)?,
                    None => self.enter_player(id)?,
                }
                self.command_at_rest(id)?;
            }
        }
        Ok(())
    }

    /// The first `info_player_start` is where a spectator begins.
    fn put_at_start(&mut self, n: usize) {
        let first = self.server.clients.max().get().saturating_add(1);
        let num_edicts = self.vm.machine_view().edicts().num_edicts();
        let start = (first..num_edicts).find(|&e| {
            let class = self.entity_raw(e, "classname");
            self.string_text(class) == b"info_player_start"
        });
        if let Some(start) = start {
            let origin = self.vector(start, "origin");
            self.set_vector(n, "origin", origin);
        }
    }

    fn enter_player(&mut self, id: ClientId) -> Result<(), RunError> {
        let n = id.edict();
        self.server.fteqw.outbox.entering = Some(id);
        let entered = self.enter_with("ClientConnect", n);
        self.server.fteqw.outbox.entering = None;
        entered?;
        if self.entry_point("PutClientInServer") == 0 {
            self.set_float(n, "health", HEALTH);
            self.set_vector(n, "view_ofs", Vec3::new(0.0, 0.0, VIEW_HEIGHT));
            self.set_vector(n, "mins", PLAYER_MINS);
            self.set_vector(n, "maxs", PLAYER_MAXS);
            self.set_float(n, "movetype", MoveType::Noclip.to_float());
        } else {
            self.enter_with("PutClientInServer", n)?;
        }
        let origin = self.vector(n, "origin");
        self.set_vector(n, "oldorigin", origin);
        Ok(())
    }

    /// The program's `ClientReEnter`, when it has one. The player that left the last level comes
    /// back with its fields, and the parameter is the time since then (FTEBI-50.4).
    fn enter_again(&mut self, id: ClientId, player: &LeftPlayer) -> Result<(), RunError> {
        let function = self.function_named(b"ClientReEnter");
        if function == 0 {
            return self.enter_player(id);
        }
        let n = id.edict();
        self.server.collision.unlink(n);
        self.as_builtin(|call| {
            call.read(|call| {
                call.call()
                    .restore_entity(EdictNumber::new(n), &player.text)
            })
        })?;
        self.server.print_ftes();
        self.set_extra(n, "stats_restored", 1.0);
        self.set_time(self.clock());
        let since = f64::from(player.time);
        let since = double_to_float(self.clock() - since);
        self.set_parms(&[Vec3::new(since, 0.0, 0.0)]);
        let value = self.value_of(n);
        self.set_global("self", Slot::from_i32(value));
        self.run(function)
    }

    /// `client->spawninfo`: the player that client `id` leaves the level with, for a program that
    /// has `ClientReEnter` (FTEBI-50.4). The hub of a Hexen II game keeps its players itself.
    pub(crate) fn leaving_player(&mut self, id: ClientId) -> Option<LeftPlayer> {
        match self.game() {
            Game::Quake | Game::QuakeWorld => {}
            Game::Hexen2 => return None,
        }
        if self.function_named(b"ClientReEnter") == 0 {
            return None;
        }
        let entity = EdictNumber::new(id.edict());
        Some(LeftPlayer {
            text: self.as_builtin(|call| call.call().entity_text(entity)),
            time: double_to_float(self.clock()),
        })
    }

    /// Runs a function of the program's that brings a client in. Its first parameter is whether
    /// the client runs a program of its own (`EXT_CSQC_1`).
    fn enter_with(&mut self, name: &str, n: usize) -> Result<(), RunError> {
        self.set_time(self.clock());
        let id = ClientId::of_edict(n);
        let listens = id.is_some_and(|id| self.is_listening(id));
        self.set_parms(&[Vec3::new(f32::from(u8::from(listens)), 0.0, 0.0)]);
        self.run_named(name, n)
    }

    /// `RestoreGame`, which tells a program that a saved game has been loaded
    /// (FTEBI-21.58).
    pub(crate) fn restore_fteqw(&mut self, id: ClientId) -> Result<(), RunError> {
        if self.function_named(b"RestoreGame") == 0 {
            return Ok(());
        }
        self.set_time(self.clock());
        self.run_named("RestoreGame", id.edict())
    }
}

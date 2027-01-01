// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_user.c, SV_SetUpClientEdict, SV_Begin_Core, SV_SpawnSpectator

//! How FTE's server brings a client into the game (FTEBI-21.57, FTEBI-21.58).

use qc_edict::EdictNumber;
use qc_progs::Game;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, int_to_float};
use qs_units::{Bounds, Vec3};

use super::parms::{LeftPlayer, REENTER};
use super::{ClientId, Lifecycle, Role};
use crate::builtins::PARM0;
use crate::physics::MoveType;
use crate::server::ServerCall;
use crate::settings::Setting;
use crate::user_commands::{COLOR_MASK, atoi};

/// What a player has where the program has no `PutClientInServer`.
const HEALTH: f32 = 100.0;
/// `DEFAULT_VIEWHEIGHT`.
const VIEW_HEIGHT: f32 = 22.0;
/// The fields that have a player's looks, and the keys of its info string that say them.
const PLAYER_LOOKS: [(&str, &[u8]); 2] = [("playermodel", b"model"), ("playerskin", b"skin")];
/// The last colour that a player may wear, and the shift of the top one in the byte of both.
const LAST_COLOR: i32 = 13;
const TOP_COLORS: i32 = 16;
/// Its box on a map without a hull for players.
const PLAYER: Bounds = Bounds::new(Vec3::new(-16.0, -16.0, -24.0), Vec3::new(16.0, 16.0, 32.0));

impl ServerCall<'_, '_, '_> {
    /// `SV_SetUpClientEdict`: the entity of a client that is about to enter, whose name is the
    /// string `name`. A program of NetQuake's keeps what it has put in it (FTEBI-21.57).
    pub(crate) fn set_up_fte_client(&mut self, id: ClientId, name: i32) {
        let n = id.edict();
        match self.game() {
            Game::Quake => self.start_client_entity(id),
            Game::QuakeWorld | Game::Hexen2 => self.empty_client_entity(id),
        }
        self.set_entity_raw(n, "netname", name);
        self.set_float(n, "colormap", i32::try_from(n).map_or(0.0, int_to_float));
        self.set_progs_field(n, "gravity", Slot::from_f32(1.0));
        let fastest = self.setting(Setting::MaxSpeed);
        self.set_progs_field(n, "maxspeed", Slot::from_f32(fastest));
        self.set_float(n, "movetype", MoveType::Noclip.to_float());
        self.set_float(n, "frags", 0.0);
    }

    /// `SV_Begin_Core`: a client enters the game, with the parms it came with in the program's
    /// globals (FTEBI-21.58).
    pub(crate) fn bring_in_fte_client(&mut self, id: ClientId) -> Result<(), RunError> {
        let n = id.edict();
        let Some(slot) = self.server.clients.get(id) else {
            return Ok(());
        };
        let parms = slot.spawn_parms.clone();
        let (role, followed) = (slot.role(), slot.followed());
        let class = match slot.lifecycle() {
            Lifecycle::Hexen2(client) => client.playerclass,
            Lifecycle::Quake(_) | Lifecycle::QuakeWorld(_) => 0.0,
        };
        if class != 0.0 {
            self.set_progs_field(n, "playerclass", Slot::from_f32(class));
        }
        let colors = self.fte_colors(id);
        self.set_progs_field(n, "clientcolors", Slot::from_f32(int_to_float(colors)));
        match self.game() {
            Game::QuakeWorld => {}
            Game::Quake | Game::Hexen2 => {
                self.set_float(n, "team", int_to_float(colors & COLOR_MASK));
                for (field, key) in PLAYER_LOOKS {
                    let text = self.userinfo(id.info_slot()).value_for_key(key);
                    self.set_progs_text(n, field, text);
                }
                self.set_progs_text(n, "netaddress", b"local".to_vec());
            }
        }
        match role {
            Role::Spectator => {
                self.spawn_spectator(n);
                let connect = self.function_named(b"SpectatorConnect");
                if connect == 0 {
                    return Ok(());
                }
                self.set_entity(n, "goalentity", followed.map_or(0, ClientId::edict));
                self.give_parms(&parms);
                self.enter_with(id, connect, 0.0)
            }
            Role::Player => {
                self.give_parms(&parms);
                let reenter = self.function_named(REENTER);
                match parms.player {
                    Some(player) if reenter != 0 => self.bring_back(id, &player, reenter),
                    Some(_) | None => self.put_in_new_player(id),
                }
            }
        }
    }

    /// `playercolor`: the colours of a client in one byte.
    fn fte_colors(&self, id: ClientId) -> i32 {
        match self.game() {
            Game::QuakeWorld => {
                let [top, bottom] = [b"topcolor".as_slice(), b"bottomcolor"].map(|key| {
                    atoi(&self.userinfo(id.info_slot()).value_for_key(key)).clamp(0, LAST_COLOR)
                });
                top.saturating_mul(TOP_COLORS).saturating_add(bottom)
            }
            Game::Quake | Game::Hexen2 => {
                let slot = self.server.clients.get(id);
                slot.map_or(0, |slot| slot.colors)
            }
        }
    }

    /// Sets text field `name` of the progs, when it has one.
    fn set_progs_text(&mut self, n: usize, name: &str, text: Vec<u8>) {
        if self.progs_field(n, name).is_some() {
            let text = self.server.builtins.engine_mut().strings.make(text);
            self.set_progs_field(n, name, Slot::from_i32(text));
        }
    }

    /// `ClientConnect` and `PutClientInServer`, or what the engine does without the second.
    fn put_in_new_player(&mut self, id: ClientId) -> Result<(), RunError> {
        let n = id.edict();
        let connect = self.global("ClientConnect").as_i32();
        if connect != 0 {
            self.enter_with(id, connect, 0.0)?;
        }
        let put = self.global("PutClientInServer").as_i32();
        if put == 0 {
            let size = self.server.collision.player_hull().unwrap_or(PLAYER);
            self.set_float(n, "health", HEALTH);
            self.set_vector(n, "view_ofs", Vec3::new(0.0, 0.0, VIEW_HEIGHT));
            self.set_vector(n, "mins", size.mins());
            self.set_vector(n, "maxs", size.maxs());
            self.set_float(n, "movetype", MoveType::Noclip.to_float());
        } else {
            self.enter_with(id, put, 0.0)?;
        }
        let origin = self.vector(n, "origin");
        self.set_vector(n, "oldorigin", origin);
        Ok(())
    }

    /// The player that left the last level comes back with its fields, and `reenter` runs with the
    /// time since then (FTEBI-50.4).
    fn bring_back(
        &mut self,
        id: ClientId,
        player: &LeftPlayer,
        reenter: i32,
    ) -> Result<(), RunError> {
        let n = id.edict();
        self.server.collision.unlink(n);
        // `entity_text` starts with the `{` that `read_entity` begins after.
        let fields = player.text.get(1..).unwrap_or_default();
        let (machine, progs) = self.vm.program();
        let engine = self.server.builtins.engine_mut();
        // A text that was cut short still sets what it has.
        let _length = engine.read_entity(machine, progs, EdictNumber::new(n), fields);
        self.set_progs_field(n, "stats_restored", Slot::from_f32(1.0));
        let since = double_to_float(self.clock() - f64::from(player.time));
        self.enter_with(id, reenter, since)
    }

    /// Runs `function`, which brings client `id` in, with `parameter` as its first. Without one of
    /// its own that is whether the client runs a program itself (`EXT_CSQC_1`), and ours does not.
    fn enter_with(&mut self, id: ClientId, function: i32, parameter: f32) -> Result<(), RunError> {
        self.set_time(self.clock());
        let value = self.value_of(id.edict());
        self.set_global("self", Slot::from_i32(value));
        self.vm
            .set_parm_vector(PARM0, Vec3::new(parameter, 0.0, 0.0));
        self.run_entry(id, function)
    }

    /// `RestoreGame`, which tells a program that a saved game has been loaded (FTEBI-21.58).
    pub(crate) fn restore_fte_client(&mut self, id: ClientId) -> Result<(), RunError> {
        let restore = self.function_named(b"RestoreGame");
        if restore == 0 {
            return Ok(());
        }
        self.set_time(self.clock());
        let value = self.value_of(id.edict());
        self.set_global("self", Slot::from_i32(value));
        self.run(restore)
    }
}

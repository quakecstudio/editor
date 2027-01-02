// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PR_SpawnInitialEntities
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_init.c, SV_SpawnServer
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_model.c, Mod_LoadEntitiesBlob

//! What FTE's server does around the entities of a level: where their text comes from, what the
//! program finds before them, and which of them the settings leave out (FTEBI-49).

use qc_builtins::info::InfoTable;
use qc_progs::{Game, Progs};
use qc_types::Slot;
use qc_vm::convert::float_to_int;
use qc_vm::{InProgram, RunError, ServerState};
use qs_bytes::crc::crc_block;

use super::World;
use super::load::GameRules;
use super::spawner::{SpawnWatch, Spawner};
use crate::clients::{ClientParms, SlotKind};
use crate::spawn::{Deathmatch, Hexen2Play, Inhibit, PlayerClass};

/// The skill below which a level is easy.
const EASY: f32 = 0.5;
/// The skill above which it is hard.
const HARD: f32 = 1.5;
/// `ent->v->items` where MVDSV is imitated.
const MVDSV_ITEMS: f32 = 103.0;

impl World {
    /// `Mod_LoadEntitiesBlob`: the entities of a file beside the map, when there is one, else
    /// `None` (FTEBI-49.1). The serverinfo's `*entfile` tells the clients which.
    pub(super) fn fte_entity_file(&mut self) -> Option<Vec<u8>> {
        let map = &self.map;
        let engine = self.server.builtins.engine_mut();
        let is_looked_for = engine.cvars.value("sv_loadentfiles").unwrap_or(0.0) != 0.0;
        let folder = engine.cvars.text("sv_loadentfiles_dir").unwrap_or_default();
        let in_folder = (!folder.is_empty()).then(|| format!("maps/{folder}/{map}.ent"));
        let names = [format!("maps/{map}.ent"), format!("maps/{map}.edo")];
        let mut names = in_folder.into_iter().chain(names);
        let system = engine.host.system();
        let text = names
            .find_map(|name| system.read(name.as_bytes()))
            .filter(|_| is_looked_for)
            .map(|text| -> Vec<u8> { text.into_iter().take_while(|byte| *byte != 0).collect() });
        let sum = text
            .as_ref()
            .map_or_default(|text| crc_block(text).to_string());
        let high = engine.cvars.high_chars();
        let _refused = engine.cvars.info_mut().set_value_for_star_key(
            InfoTable::Server,
            b"*entfile",
            sum.as_bytes(),
            high,
        );
        engine.sync_info_buffers();
        text
    }

    /// The kind of game that the settings ask for, which FTE leaves as they are (FTEBI-49.2).
    pub(super) fn fte_game_rules(
        &mut self,
        progs: &Progs<'_>,
        objectives: Option<[u32; 2]>,
    ) -> GameRules {
        let engine = self.server.builtins.engine_mut();
        // H2-16.8: a level after the first keeps the host's `info_mask`s.
        if let Some(objectives) = objectives {
            engine.objectives.set_masks(objectives);
        }
        let setting = |name: &str| engine.cvars.value(name).unwrap_or(0.0);
        let coop = setting("coop");
        let (deathmatch, coop) = if coop != 0.0 && progs.ed_find_global(b"coop").is_some() {
            (0.0, coop)
        } else {
            (setting("deathmatch"), 0.0)
        };
        GameRules {
            inhibit: None,
            deathmatch,
            coop,
        }
    }

    /// Tells a program of QuakeWorld's that FTE runs how the level is played. Other programs have
    /// the globals at a place that the engine knows.
    pub(super) fn tell_fte_play(&mut self, progs: &Progs<'_>, rules: &GameRules) {
        if !self.profile().runs_fte_vm() {
            return;
        }
        let (deathmatch, coop) = (rules.deathmatch, rules.coop);
        let mut call = self.call(progs);
        call.set_named_global("deathmatch", [Slot::from_f32(deathmatch)]);
        call.set_named_global("coop", [Slot::from_f32(coop)]);
    }

    /// What the program finds in the world before the level's entities, then its `initents`
    /// (FTEBI-49.2, FTEBI-49.10).
    pub(super) fn start_fte_program(&mut self, progs: &Progs<'_>) -> Result<(), RunError> {
        let is_imitated = self.setting("pr_imitatemvdsv").unwrap_or(0.0) > 0.0;
        match self.game() {
            Game::QuakeWorld if is_imitated => {
                let name = self.make_string(b"mvdsv".to_vec());
                let version = format!("QuakeC Studio {}", env!("CARGO_PKG_VERSION"));
                let version = self.make_string(version.into_bytes());
                let mut call = self.call(progs);
                call.set_entity_raw(0, "targetname", name);
                call.set_entity_raw(0, "netname", version);
                call.set_float(0, "impulse", 0.0);
                call.set_float(0, "items", MVDSV_ITEMS);
            }
            Game::Quake | Game::QuakeWorld | Game::Hexen2 => {}
        }
        let mut spawner = Spawner::new(self, progs, ServerState::Loading, SpawnWatch::Debugger);
        for number in spawner.world.machine.programs() {
            let machine = &spawner.world.machine;
            let within = InProgram::Number(number);
            if let Some(function) = machine.find_function(progs, b"initents", within) {
                spawner.run(function)?;
            }
        }
        Ok(())
    }

    /// Which entities the settings leave out of a level (FTEBI-49.6).
    pub(super) fn fte_inhibit(&mut self, progs: &Progs<'_>) -> Result<Inhibit, RunError> {
        let setting = |name: &str| self.setting(name).unwrap_or(0.0);
        let deathmatch = Deathmatch::from_setting(setting("deathmatch"));
        let cvars = &self.server.builtins.engine().cvars;
        let has_skill = cvars.text("skill").is_some_and(|text| !text.is_empty());
        if deathmatch == Deathmatch::Off && !has_skill {
            self.call(progs).cvar_set("skill", "1")?;
        }
        let setting = |name: &str| self.setting(name).unwrap_or(0.0);
        let skill = match setting("skill") {
            skill if skill < EASY => 0,
            skill if skill > HARD => 2,
            _ => 1,
        };
        Ok(match self.game() {
            Game::Quake | Game::QuakeWorld => Inhibit::Quake { deathmatch, skill },
            Game::Hexen2 => {
                let play = if deathmatch == Deathmatch::On {
                    Hexen2Play::Deathmatch
                } else if setting("coop") != 0.0 {
                    Hexen2Play::Coop
                } else {
                    let class = float_to_int(setting("_cl_playerclass"));
                    Hexen2Play::Single(PlayerClass::new(class))
                };
                Inhibit::Hexen2 { play, skill }
            }
        })
    }

    /// The level has started: the console says so, and the program learns where its players come
    /// in (FTEBI-49.9). Its bots follow (FTEBI-33.11).
    pub(super) fn fte_level_started(&mut self, progs: &Progs<'_>) -> Result<(), RunError> {
        if self.server.clients.max().get() != 1 {
            self.print("Server spawned.\n");
        }
        if !self.startspot.is_empty() {
            let spot = self.make_string(self.startspot.clone().into_bytes());
            self.call(progs)
                .set_named_global("startspot", [Slot::from_i32(spot)]);
        }
        let ids = self.maxplayers().ids();
        let bots: Vec<_> = ids
            .filter_map(|id| {
                let carried = self.carried.as_mut()?;
                let is_bot = |parms: &mut ClientParms| {
                    parms
                        .stayed
                        .is_some_and(|stayed| stayed.kind == SlotKind::Bot)
                };
                Some((id, carried.slot_mut(id)?.take_if(is_bot)?))
            })
            .collect();
        // A server of QuakeWorld's has its clients in their slots already.
        let bots = match self.game() {
            Game::Quake | Game::Hexen2 => bots,
            Game::QuakeWorld => Vec::new(),
        };
        self.call(progs).rejoin_bots(bots)
    }
}

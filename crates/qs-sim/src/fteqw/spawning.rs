// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, SV_BadField, PR_FallbackSpawn_Misc_Model, PR_FallbackSpawn_Func_Detail, PR_DoSpawnInitialEntity, PR_SpawnInitialEntities
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_init.c, SV_SpawnServer
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_edict.c, PR_LoadEnts
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_model.c, Mod_LoadEntitiesBlob

//! How a level starts under FTEQW: where its entities come from, and how each one is read, chosen
//! and given to the program (FTEBI-49).

use qc_builtins::fte::Function;
use qc_builtins::fte::value::{EntityWords, MapKey, MapPair};
use qc_builtins::info::InfoTable;
use qc_edict::{EdictNumber, Protection};
use qc_progs::Game;
use qc_types::Slot;
use qc_vm::convert::{double_to_float, float_to_int};
use qc_vm::{Context, InProgram, NoObserver, RunError, ServerState};
use qs_bytes::crc::crc_block;
use qs_bytes::cursor::Cursor;
use qs_units::Vec3;

use super::map::MapCall;
use crate::physics::MoveType;
use crate::server::{ServerCall, Vm};
use crate::spawn::{
    Deathmatch, Hexen2Play, Inhibit, LoadError, LoadedEntity, MusicKey, PlayerClass, SpawnCounts,
    SpawnError, c_atof,
};

/// The skill below which a level is easy.
const EASY: f32 = 0.5;
/// The skill above which it is hard.
const HARD: f32 = 1.5;
/// `sizeof(spawnwarned)`: how many classes without a function the console names.
const NAMED_CLASSES: usize = 32;
/// The model of an entity that says none.
const NO_MODEL: &[u8] = b"*null";
/// `SOLID_BSP`.
pub(super) const SOLID_BSP: f32 = 4.0;
/// `360.0/RAND_MAX`, with the `rand` that id's builtins use.
const DEGREES_OF_RAND: f64 = 360.0 / 32767.0;
/// `ent->v->items` where MVDSV is imitated.
const MVDSV_ITEMS: f32 = 103.0;

/// The functions that a program may have to follow the spawning, 0 for the ones it lacks.
#[derive(Clone, Copy, Debug)]
struct SpawnHooks {
    /// `CheckSpawn`: called with an entity's function in its place.
    check: i32,
    before: i32,
    /// `SV_OnEntityNoSpawnFunction`: for a class that has none.
    without: i32,
    after: i32,
}

/// What a level's entities are spawned by.
#[derive(Clone, Debug)]
pub(crate) struct Spawning {
    hooks: SpawnHooks,
    left_out: Inhibit,
    /// The classes that the console has said to have no function.
    unknown: Vec<Vec<u8>>,
}

impl ServerCall<'_, '_, '_> {
    /// Answers `function` with `parms`, as when the program calls it.
    fn answer_self(&mut self, function: Function, parms: &[Slot]) -> Result<(), RunError> {
        self.as_builtin(|call| {
            for (number, parm) in (0..).zip(parms) {
                // The first parameters are always in the program's globals.
                let _set = call.call().set_parm(number, *parm);
            }
            call.server.answer(0, function, call.context)
        })
    }

    /// Does what only a builtin can, between the runs of the program too.
    pub(super) fn as_builtin<T>(&mut self, act: impl FnOnce(&mut MapCall<'_, '_, '_>) -> T) -> T {
        let server = &mut *self.server;
        match &mut self.vm {
            Vm::Builtin(context) => act(&mut MapCall { server, context }),
            Vm::Frame { machine, progs } => {
                let mut observer = NoObserver;
                let state = server.run_state;
                let mut context = Context::outside(machine, progs, state, &mut observer);
                act(&mut MapCall {
                    server,
                    context: &mut context,
                })
            }
        }
    }

    /// `Mod_LoadEntitiesBlob`: the entities of a file beside the map, when there is one, else
    /// `None` (FTEBI-49.1). The serverinfo's `*entfile` tells the clients which.
    pub(crate) fn entity_file(&mut self, map: &str) -> Option<Vec<u8>> {
        let text = self.is_on("sv_loadentfiles").then(|| {
            let folder = self.setting_text("sv_loadentfiles_dir");
            let mut names = vec![format!("maps/{map}.ent"), format!("maps/{map}.edo")];
            if !folder.is_empty() {
                names.insert(0, format!("maps/{folder}/{map}.ent"));
            }
            let system = self.server.builtins.engine().fte.host.system();
            names.iter().find_map(|name| system.read(name.as_bytes()))
        })?;
        let text: Vec<u8> = text?.into_iter().take_while(|byte| *byte != 0).collect();
        let sum = crc_block(&text).to_string();
        self.set_quietly(InfoTable::Server, b"*entfile", sum.as_bytes());
        Some(text)
    }

    fn setting_text(&self, name: &str) -> String {
        let cvars = &self.server.builtins.engine().cvars;
        cvars.text(name).unwrap_or_default().to_owned()
    }

    /// What a program of QuakeWorld's finds in the world and its globals before the level's
    /// entities, then its `initents` (FTEBI-49.2, FTEBI-49.10).
    pub(crate) fn start_level(&mut self) -> Result<(), RunError> {
        match self.game() {
            Game::Quake | Game::Hexen2 => {}
            Game::QuakeWorld => {
                let coop = self.setting_named("coop", 0.0);
                if coop != 0.0 && self.named_global("coop").is_some() {
                    self.set_named_global("coop", [Slot::from_f32(coop)]);
                } else {
                    let deathmatch = self.setting_named("deathmatch", 0.0);
                    self.set_named_global("deathmatch", [Slot::from_f32(deathmatch)]);
                }
                if self.setting_named("pr_imitatemvdsv", 0.0) > 0.0 {
                    self.imitate_mvdsv();
                }
            }
        }
        self.server.run_state = ServerState::Loading;
        self.init_entities()
    }

    /// The level has started: the console says so, and the program learns where its players come in.
    pub(crate) fn level_started(&mut self, startspot: &str) {
        if self.server.clients.max().get() != 1 {
            self.server.con_printf(b"Server spawned.\n");
        }
        if !startspot.is_empty() {
            let strings = &mut self.server.builtins.engine_mut().strings;
            let spot = strings.make(startspot.as_bytes().to_vec());
            self.set_named_global("startspot", [Slot::from_i32(spot)]);
        }
    }

    fn imitate_mvdsv(&mut self) {
        let strings = &mut self.server.builtins.engine_mut().strings;
        let name = strings.make(b"mvdsv".to_vec());
        let version = strings.make(b"FTE".to_vec());
        self.set_entity_raw(0, "targetname", name);
        self.set_entity_raw(0, "netname", version);
        self.set_float(0, "impulse", 0.0);
        self.set_float(0, "items", MVDSV_ITEMS);
    }

    /// `PR_SpawnInitialEntities`: spawns each entity of `text`, the level's (FTEBI-49.3).
    pub(crate) fn spawn_entities(&mut self, text: &[u8]) -> Result<Vec<LoadedEntity>, LoadError> {
        if self.setting_named("deathmatch", 0.0) == 0.0 && self.is_unset("skill") {
            self.cvar_set("skill", "1").map_err(LoadError::Run)?;
        }
        self.server.run_state = ServerState::Loading;
        let mut spawning = self.spawning();
        let mut words = Cursor { text, at: 0 };
        let mut spawned: Vec<LoadedEntity> = Vec::new();
        let mut last = EdictNumber::WORLD;
        loop {
            let start = words.at;
            let Some(word) = words.next_word() else {
                break;
            };
            if word == b"Version" {
                let _version = words.next_word();
                continue;
            }
            if word != b"{" {
                return Err(LoadError::Spawn(SpawnError::BadLump {
                    token: word,
                    last: last.index(),
                }));
            }
            last = if spawned.is_empty() {
                self.as_builtin(|call| call.call().start_entity(EdictNumber::WORLD));
                EdictNumber::WORLD
            } else {
                self.new_entity().map_err(LoadError::Run)?
            };
            let rest = text.get(words.at..).unwrap_or_default();
            // A text that ends too soon still gives the entity that it breaks off in.
            let length = self
                .read_entity(last, rest)
                .map_err(LoadError::Run)?
                .unwrap_or(rest.len());
            words.skip(length);
            let own = text.get(start..words.at).unwrap_or_default();
            let entity = self
                .enter_level(&mut spawning, last, own)
                .map_err(LoadError::Run)?;
            spawned.push(entity);
            match self.game() {
                Game::Quake | Game::Hexen2 => {}
                Game::QuakeWorld => self
                    .server
                    .flush_quake_world_signon()
                    .map_err(|_full| LoadError::Spawn(SpawnError::SignonBuffers))?,
            }
        }
        self.finish_world();
        self.server.run_state = ServerState::Active;
        Ok(spawned)
    }

    /// `ED_Alloc`: an entity that has nothing yet.
    pub(crate) fn new_entity(&mut self) -> Result<EdictNumber, RunError> {
        self.as_builtin(|call| call.read(|call| call.call().spawn_entity()))
    }

    /// Reads the pairs of `text` into `entity`: how far they go, `None` when they do not end.
    pub(crate) fn read_entity(
        &mut self,
        entity: EdictNumber,
        text: &[u8],
    ) -> Result<Option<usize>, RunError> {
        let length = self.as_builtin(|call| call.call().read_entity(entity, text));
        self.take_map_keys()?;
        self.server.print_ftes();
        Ok(length)
    }

    /// `SV_BadField`: reads the keys that no field took (FTEBI-49.5).
    pub(super) fn take_map_keys(&mut self) -> Result<(), RunError> {
        let pairs = core::mem::take(&mut self.server.builtins.engine_mut().fte.map_keys);
        for MapPair { entity, key, text } in pairs {
            match key {
                MapKey::TrailEffect => self.name_effect(entity, "traileffectnum", &text)?,
                MapKey::EmitEffect => self.name_effect(entity, "emiteffectnum", &text)?,
                MapKey::SkyRoom => {
                    let mut parts = Cursor { text: &text, at: 0 };
                    let place = core::array::from_fn(|_| {
                        parts.next_word().map_or(0.0, |part| c_atof(&part))
                    });
                    self.server.fteqw.sky_room = Some(Vec3::from(place));
                }
                MapKey::Midi => {
                    let music = &mut self.server.messages.hexen2.music;
                    music.set(MusicKey::Midi, &text);
                }
                MapKey::CdTrack => {
                    let music = &mut self.server.messages.hexen2.music;
                    music.set(MusicKey::Cd, &text);
                }
            }
        }
        Ok(())
    }

    fn name_effect(
        &mut self,
        entity: EdictNumber,
        field: &'static str,
        name: &[u8],
    ) -> Result<(), RunError> {
        let number = self.particle_number(name)?;
        let number = f32::from(u16::try_from(number).unwrap_or(0));
        self.set_extra(entity.index(), field, number);
        Ok(())
    }

    /// What the level's entities are spawned by, as the program and the settings are now.
    pub(crate) fn spawning(&self) -> Spawning {
        let hooks = SpawnHooks {
            check: self.function_named(b"CheckSpawn"),
            before: self.function_named(b"SV_OnEntityPreSpawnFunction"),
            without: self.function_named(b"SV_OnEntityNoSpawnFunction"),
            after: self.function_named(b"SV_OnEntityPostSpawnFunction"),
        };
        let skill = self.setting_named("skill", 0.0);
        let skill = if skill < EASY {
            0
        } else if skill > HARD {
            2
        } else {
            1
        };
        let deathmatch = Deathmatch::from_setting(self.setting_named("deathmatch", 0.0));
        let left_out = match self.game() {
            Game::Quake | Game::QuakeWorld => Inhibit::Quake { deathmatch, skill },
            Game::Hexen2 => {
                let play = if deathmatch == Deathmatch::On {
                    Hexen2Play::Deathmatch
                } else if self.setting_named("coop", 0.0) != 0.0 {
                    Hexen2Play::Coop
                } else {
                    let own = self.setting_named("_cl_playerclass", 0.0);
                    let class = self.setting_named("cl_playerclass", own);
                    Hexen2Play::Single(PlayerClass::new(float_to_int(class)))
                };
                Inhibit::Hexen2 { play, skill }
            }
        };
        Spawning {
            hooks,
            left_out,
            unknown: Vec::new(),
        }
    }

    /// `PR_DoSpawnInitialEntity`: `entity`, which `text` gave its fields, enters the level or does
    /// not (FTEBI-49.6 to FTEBI-49.8).
    pub(crate) fn enter_level(
        &mut self,
        spawning: &mut Spawning,
        entity: EdictNumber,
        text: &[u8],
    ) -> Result<LoadedEntity, RunError> {
        let n = entity.index();
        let classname = self.class_of_entity(n);
        let before = self.spawn_counts();
        let hooks = spawning.hooks;
        let flags = self.float(n, "spawnflags");
        if hooks.check == 0 && spawning.left_out.inhibits(flags) {
            self.free_entity(entity);
        } else {
            self.run_with_self(n, hooks.before)?;
            if hooks.before == 0 || !self.is_free(n) {
                self.run_spawn_function(spawning, entity, text)?;
                if !self.is_free(n) {
                    self.run_with_self(n, hooks.after)?;
                }
            }
        }
        self.server.print_ftes();
        let is_in = !self.is_free(n) && !classname.is_empty();
        Ok(LoadedEntity {
            classname,
            edict: is_in.then_some(entity),
            counted: self.spawn_counts().since(before),
        })
    }

    fn class_of_entity(&self, n: usize) -> Vec<u8> {
        self.string_text(self.entity_raw(n, "classname"))
    }

    fn spawn_counts(&self) -> SpawnCounts {
        let read = |name| self.named_global(name).map_or(0.0, Slot::as_f32);
        SpawnCounts {
            monsters: read("total_monsters"),
            secrets: read("total_secrets"),
        }
    }

    /// Runs `function`, when there is one, with `self` as entity `n`.
    fn run_with_self(&mut self, n: usize, function: i32) -> Result<(), RunError> {
        if function == 0 {
            return Ok(());
        }
        let value = self.value_of(n);
        self.set_global("self", Slot::from_i32(value));
        self.run(function)
    }

    /// `ED_Free`.
    pub(super) fn free_entity(&mut self, entity: EdictNumber) {
        let now = self.server.builtins.engine().clock;
        self.as_builtin(|call| call.call().free_entity(entity, now));
    }

    fn run_spawn_function(
        &mut self,
        spawning: &mut Spawning,
        entity: EdictNumber,
        text: &[u8],
    ) -> Result<(), RunError> {
        let n = entity.index();
        let class = self.class_of_entity(n);
        if class.is_empty() {
            self.con_printf(b"No classname\n")?;
            self.free_entity(entity);
            return Ok(());
        }
        if self.named_global("__fullspawndata").is_some() {
            let blank = |byte: &u8| if *byte == b'\n' { b'\t' } else { *byte };
            let text = text.iter().map(blank).collect();
            let strings = &mut self.server.builtins.engine_mut().strings;
            let text = strings.set_temp(text);
            self.set_named_global("__fullspawndata", [Slot::from_i32(text)]);
        }
        let hooks = spawning.hooks;
        let function = [
            self.spawn_function(&[b"spawnfunc_", class.as_slice()].concat()),
            self.spawn_function(&class),
            hooks.without,
        ]
        .into_iter()
        .find(|function| *function != 0);
        if hooks.check != 0 {
            let function = Slot::from_i32(function.unwrap_or(0));
            self.as_builtin(|call| call.read(|call| call.call().set_parm(0, function)))?;
            return self.run_with_self(n, hooks.check);
        }
        if let Some(function) = function {
            self.warn_of_parameters(function)?;
            return self.run_with_self(n, function);
        }
        match class.as_slice() {
            b"misc_model" | b"func_detail_illusionary" => self.become_static(n),
            b"func_detail" | b"func_detail_wall" | b"func_detail_fence" | b"func_group" => {
                self.become_wall(n)
            }
            _ => {
                if spawning.unknown.len() < NAMED_CLASSES && !spawning.unknown.contains(&class) {
                    self.con_printf(
                        &[
                            b"Couldn't find spawn function for ",
                            class.as_slice(),
                            b"\n",
                        ]
                        .concat(),
                    )?;
                    spawning.unknown.push(class);
                }
                self.free_entity(entity);
                Ok(())
            }
        }
    }

    /// The function that a class names, in the last program that has it; 0 for none.
    fn spawn_function(&self, name: &[u8]) -> i32 {
        let (machine, progs) = (self.vm.machine_view(), self.vm.progs());
        machine
            .function_index(progs, name, InProgram::Last)
            .unwrap_or(0)
    }

    fn warn_of_parameters(&mut self, function: i32) -> Result<(), RunError> {
        let progs = self.vm.progs();
        let machine = self.vm.machine_view();
        let taking = machine
            .function(progs, function)
            .filter(|function| function.numparms != 0)
            .and_then(|_| machine.function_name(progs, function));
        match taking {
            Some(name) => self.con_dprintf(
                &[
                    b"Spawn function ",
                    name.as_slice(),
                    b" defined with unsatisfied arguments\n",
                ]
                .concat(),
            ),
            None => Ok(()),
        }
    }

    /// Gives entity `n` the model that it names, or one that says that it has none, and gives that
    /// back.
    fn name_model(&mut self, n: usize) -> Slot {
        if self.entity_raw(n, "model") == 0 {
            let other = self.extra_raw(n, "mdl");
            self.set_entity_raw(n, "model", other);
        }
        if self.string_text(self.entity_raw(n, "model")).is_empty() {
            let strings = &mut self.server.builtins.engine_mut().strings;
            let none = strings.make(NO_MODEL.to_vec());
            self.set_entity_raw(n, "model", none);
        }
        Slot::from_i32(self.entity_raw(n, "model"))
    }

    fn show_model(&mut self, n: usize, model: Slot) -> Result<(), RunError> {
        self.answer_self(Function::PrecacheModel, &[model])?;
        let entity = Slot::from_i32(self.value_of(n));
        self.answer_self(Function::Setmodel, &[entity, model])
    }

    /// `PR_FallbackSpawn_Misc_Model`: a model that only stands there.
    fn become_static(&mut self, n: usize) -> Result<(), RunError> {
        let model = self.name_model(n);
        let [pitch, yaw, roll] = self.vector(n, "angles").get();
        if yaw < 0.0 {
            let yaw = double_to_float(f64::from(self.rand()) * DEGREES_OF_RAND);
            self.set_vector(n, "angles", Vec3::new(pitch, yaw, roll));
        }
        self.show_model(n, model)?;
        let entity = Slot::from_i32(self.value_of(n));
        self.answer_self(Function::Makestatic, &[entity])
    }

    /// `PR_FallbackSpawn_Func_Detail`: a part of the map that is a model of its own.
    fn become_wall(&mut self, n: usize) -> Result<(), RunError> {
        let model = self.name_model(n);
        self.set_float(n, "solid", SOLID_BSP);
        self.set_float(n, "movetype", MoveType::Push.to_float());
        self.show_model(n, model)
    }

    /// The world stays as it is from now on (FTEBI-49.9).
    fn finish_world(&mut self) {
        self.set_vector(0, "angles", Vec3::ZERO);
        let is_kept = self.setting_named("sv_readonlyworld", 0.0) != 0.0;
        let kind = if is_kept {
            Protection::ReadOnly
        } else {
            Protection::Open
        };
        let edicts = self.vm.machine().edicts_mut();
        edicts.protect(EdictNumber::WORLD, kind);
        if is_kept && self.vector(0, "origin") != Vec3::ZERO {
            self.server.con_printf(
                b"Warning: The world has moved. Alert your nearest reputable news agency.\n",
            );
        }
    }
}

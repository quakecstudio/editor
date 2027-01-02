// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PR_FallbackSpawn_Misc_Model, PR_FallbackSpawn_Func_Detail, PR_DoSpawnInitialEntity
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_init.c, SV_SpawnServer

//! How FTE has an entity enter the level: what its text says, whether it stays, and which function
//! of the program it is given to (FTEBI-49.4 to FTEBI-49.9).

use qc_edict::{EdictNumber, Protection};
use qc_types::{Slot, ofs_parm};
use qc_vm::convert::double_to_float;
use qc_vm::{Context, InProgram, NoObserver, RunError};
use qs_units::Vec3;

use super::Spawner;
use crate::builtins::{MAKESTATIC, PRECACHE_MODEL, SETMODEL};
use crate::physics::MoveType;
use crate::spawn::{Inhibit, LoadError, LoadedEntity, Parser, SpawnCounts, SpawnHost};
use crate::world::load::SOLID_BSP;

/// `sizeof(spawnwarned)`: how many classes without a function the console names.
const NAMED_CLASSES: usize = 32;
/// The model of an entity that says none.
const NO_MODEL: &[u8] = b"*null";
/// `360.0/RAND_MAX`, with the `rand` that id's builtins use.
const DEGREES_OF_RAND: f64 = 360.0 / 32767.0;

/// The functions of a program that follow the spawning, `None` for the ones it lacks.
#[derive(Clone, Copy, Debug)]
struct SpawnHooks {
    /// `CheckSpawn`: called with an entity's function in its place.
    check: Option<i32>,
    /// `SV_OnEntityPreSpawnFunction`.
    before: Option<i32>,
    /// `SV_OnEntityNoSpawnFunction`: for a class that has none.
    without: Option<i32>,
    /// `SV_OnEntityPostSpawnFunction`.
    after: Option<i32>,
}

/// `struct spawnents_s`: what FTE knows while entities enter the level.
#[derive(Clone, Debug)]
pub(super) struct Entering {
    hooks: SpawnHooks,
    /// The classes that the console has said to have no function.
    unknown: Vec<Vec<u8>>,
}

/// How FTE dealt with an entity that was to enter the level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::world) enum Spawning {
    /// It had no class, or its class has no function, so it was removed.
    Unknown,
    /// The settings left it out, or it spawned. It may have removed itself since.
    Known,
}

impl Spawner<'_, '_> {
    /// Reads the entity whose `{` `parser` has read into `edict`, and has it enter the level.
    pub(super) fn load_fte_entity(
        &mut self,
        parser: &mut Parser<'_>,
        edict: EdictNumber,
        inhibit: Inhibit,
    ) -> Result<LoadedEntity, LoadError> {
        let rest = parser.rest();
        // A text that ends too soon still gives the entity that it breaks off in.
        let length = self.read_entity(edict, rest).map_err(LoadError::Run)?;
        let length = length.unwrap_or(rest.len());
        parser.skip(length);
        let classname = self.class(edict);
        let before = SpawnCounts::now(self);
        let _spawning = self
            .enter_level(edict, parser.entity_text(), inhibit)
            .map_err(LoadError::Run)?;
        self.flush_signon().map_err(LoadError::Spawn)?;
        Ok(LoadedEntity {
            classname,
            edict: self.is_in_level(edict).then_some(edict),
            counted: SpawnCounts::now(self).since(before),
        })
    }

    /// Sets `edict` from `text`, which follows a `{`: how far the entity goes, `None` when it does
    /// not end.
    pub(in crate::world) fn read_entity(
        &mut self,
        edict: EdictNumber,
        text: &[u8],
    ) -> Result<Option<usize>, RunError> {
        let world = &mut *self.world;
        let engine = world.server.builtins.engine_mut();
        let length = engine.read_entity(&mut world.machine, self.progs, edict, text);
        let taken = world.call(self.progs).take_map_words();
        world.print_engine_text();
        taken.map(|()| length)
    }

    /// `PR_DoSpawnInitialEntity`: `edict`, which `text` gave its fields, enters the level or does
    /// not (FTEBI-49.6 to FTEBI-49.8).
    pub(in crate::world) fn enter_level(
        &mut self,
        edict: EdictNumber,
        text: &[u8],
        inhibit: Inhibit,
    ) -> Result<Spawning, RunError> {
        let mut entering = self.entering.take().unwrap_or_else(|| Entering {
            hooks: SpawnHooks {
                check: self.function_in(InProgram::First, b"CheckSpawn"),
                before: self.function_in(InProgram::First, b"SV_OnEntityPreSpawnFunction"),
                without: self.function_in(InProgram::First, b"SV_OnEntityNoSpawnFunction"),
                after: self.function_in(InProgram::First, b"SV_OnEntityPostSpawnFunction"),
            },
            unknown: Vec::new(),
        });
        let spawning = self.follow_spawning(&mut entering, edict, text, inhibit);
        self.entering = Some(entering);
        self.world.print_engine_text();
        spawning
    }

    fn follow_spawning(
        &mut self,
        entering: &mut Entering,
        edict: EdictNumber,
        text: &[u8],
        inhibit: Inhibit,
    ) -> Result<Spawning, RunError> {
        let hooks = entering.hooks;
        if hooks.check.is_none() && inhibit.inhibits(self.spawnflags(edict)) {
            self.free(edict);
            return Ok(Spawning::Known);
        }
        if let Some(before) = hooks.before {
            self.spawn(edict, before)?;
            if !self.is_in_level(edict) {
                return Ok(Spawning::Known);
            }
        }
        let spawning = self.run_spawn_function(entering, edict, text)?;
        if let Some(after) = hooks.after.filter(|_| self.is_in_level(edict)) {
            self.spawn(edict, after)?;
        }
        Ok(spawning)
    }

    /// The function `name` of the programs `within`, as FTE finds one (FTEBI-19.1).
    fn function_in(&self, within: InProgram, name: &[u8]) -> Option<i32> {
        let machine = &self.world.machine;
        machine.find_function(self.progs, name, within)
    }

    fn is_in_level(&self, edict: EdictNumber) -> bool {
        self.world.machine.edicts().is_free(edict) == Some(false)
    }

    fn class(&mut self, edict: EdictNumber) -> Vec<u8> {
        let call = self.world.call(self.progs);
        call.string_text(call.entity_raw(edict.index(), "classname"))
    }

    fn run_spawn_function(
        &mut self,
        entering: &mut Entering,
        edict: EdictNumber,
        text: &[u8],
    ) -> Result<Spawning, RunError> {
        let class = self.class(edict);
        if class.is_empty() {
            self.world.print("No classname\n");
            self.free(edict);
            return Ok(Spawning::Unknown);
        }
        self.tell_text(text);
        let prefixed = [b"spawnfunc_", class.as_slice()].concat();
        let function = self
            .function_in(InProgram::Last, &prefixed)
            .or_else(|| self.function_in(InProgram::Last, &class))
            .or(entering.hooks.without);
        if let Some(check) = entering.hooks.check {
            let first = ofs_parm(0).map_or(0, i32::from);
            let function = Slot::from_i32(function.unwrap_or(0));
            // The first parameter is in every program's globals.
            let _set = self.world.machine.set_global(first, function);
            self.spawn(edict, check)?;
            return Ok(Spawning::Known);
        }
        if let Some(function) = function {
            self.warn_of_parameters(function);
            self.spawn(edict, function)?;
            return Ok(Spawning::Known);
        }
        match class.as_slice() {
            b"misc_model" | b"func_detail_illusionary" => self.become_static(edict)?,
            b"func_detail" | b"func_detail_wall" | b"func_detail_fence" | b"func_group" => {
                self.become_wall(edict)?;
            }
            _ => {
                if entering.unknown.len() < NAMED_CLASSES && !entering.unknown.contains(&class) {
                    let name = class.as_slice();
                    self.world.print(
                        [b"Couldn't find spawn function for ".as_slice(), name, b"\n"].concat(),
                    );
                    entering.unknown.push(class);
                }
                self.free(edict);
                return Ok(Spawning::Unknown);
            }
        }
        Ok(Spawning::Known)
    }

    /// Gives the program the entity's text, when it has a global for it.
    fn tell_text(&mut self, text: &[u8]) {
        let machine = &self.world.machine;
        let global = machine.find_global(self.progs, b"__fullspawndata", InProgram::First);
        let Some(slot) = global.and_then(|def| i32::try_from(def.ofs).ok()) else {
            return;
        };
        let blank = |byte: &u8| if *byte == b'\n' { b'\t' } else { *byte };
        let text = text.iter().map(blank).collect();
        let text = self.make_string(text);
        // The loader checks where a global is.
        let _set = self.world.machine.set_global(slot, Slot::from_i32(text));
    }

    /// Tells a developer of a spawn function that wants parameters, which nothing gives it.
    fn warn_of_parameters(&mut self, function: i32) {
        let machine = &self.world.machine;
        let called = machine.function(self.progs, function);
        if called.is_none_or(|called| called.numparms == 0) {
            return;
        }
        let name = machine.function_name(self.progs, function);
        let message = [
            b"Spawn function ",
            name.unwrap_or_default().as_slice(),
            b" defined with unsatisfied arguments\n",
        ]
        .concat();
        let engine = self.world.server.builtins.engine_mut();
        engine.print_for_developer(message);
        self.world.print_engine_text();
    }

    /// Calls builtin `number` of the program's own game with `parms`, as when the program does.
    fn call_builtin(&mut self, number: u32, parms: &[Slot]) -> Result<(), RunError> {
        let world = &mut *self.world;
        for (n, parm) in (0..).zip(parms) {
            let slot = ofs_parm(n).map_or(0, i32::from);
            // The first parameters are in every program's globals.
            let _set = world.machine.set_global(slot, *parm);
        }
        let mut observer = NoObserver;
        let mut context =
            Context::outside(&mut world.machine, self.progs, self.state, &mut observer);
        world.server.game_builtin(number, &mut context)
    }

    /// Gives `edict` the model that it names, or one that says that it has none.
    fn show_model(&mut self, edict: EdictNumber) -> Result<(), RunError> {
        let n = edict.index();
        let mut call = self.world.call(self.progs);
        if call.entity_raw(n, "model") == 0 {
            let other = call.progs_raw(n, "mdl");
            call.set_entity_raw(n, "model", other);
        }
        if call.string_text(call.entity_raw(n, "model")).is_empty() {
            let none = self.make_string(NO_MODEL.to_vec());
            self.world.call(self.progs).set_entity_raw(n, "model", none);
        }
        let call = self.world.call(self.progs);
        let model = Slot::from_i32(call.entity_raw(n, "model"));
        let entity = Slot::from_i32(call.value_of(n));
        self.call_builtin(PRECACHE_MODEL, &[model])?;
        self.call_builtin(SETMODEL, &[entity, model])
    }

    /// `PR_FallbackSpawn_Misc_Model`: a model that only stands there.
    fn become_static(&mut self, edict: EdictNumber) -> Result<(), RunError> {
        let n = edict.index();
        let mut call = self.world.call(self.progs);
        let [pitch, yaw, roll] = call.angles(n, "angles");
        if yaw < 0.0 {
            let yaw = double_to_float(f64::from(call.rand()) * DEGREES_OF_RAND);
            call.set_angles(n, "angles", [pitch, yaw, roll]);
        }
        self.show_model(edict)?;
        let entity = self.world.call(self.progs).value_of(n);
        self.call_builtin(MAKESTATIC, &[Slot::from_i32(entity)])
    }

    /// `PR_FallbackSpawn_Func_Detail`: a part of the map that is a model of its own.
    fn become_wall(&mut self, edict: EdictNumber) -> Result<(), RunError> {
        let mut call = self.world.call(self.progs);
        call.set_float(edict.index(), "solid", SOLID_BSP);
        call.set_float(edict.index(), "movetype", MoveType::Push.to_float());
        self.show_model(edict)
    }

    /// The world stays as it is from now on (FTEBI-49.9).
    pub(in crate::world) fn finish_world(&mut self) {
        let world = EdictNumber::WORLD;
        let mut call = self.world.call(self.progs);
        call.set_angles(world.index(), "angles", Vec3::ZERO.get());
        let has_moved = call.vector(world.index(), "origin") != Vec3::ZERO;
        let is_kept = self.world.setting("sv_readonlyworld").unwrap_or(0.0) != 0.0;
        let protection = if is_kept {
            Protection::ReadOnly
        } else {
            Protection::Open
        };
        self.world.machine.edicts_mut().protect(world, protection);
        if is_kept && has_moved {
            self.world
                .print("Warning: The world has moved. Alert your nearest reputable news agency.\n");
        }
    }
}

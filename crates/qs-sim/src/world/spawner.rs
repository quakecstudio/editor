// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_edict.c, ED_Alloc, ED_Free, ED_FindField, ED_FindFunction

//! Spawning entities into a world: `spawn.rs` reads the entity text, and this makes the edicts,
//! writes their fields and runs their spawn functions.

use qc_builtins::engine_state::EngineProfile;
use qc_edict::{Allocation, EdictNumber};
use qc_progs::{Definitions, Game, Progs};
use qc_types::{DefType, Etype, Slot};
use qc_vm::{NoObserver, Observer, RunError, ServerState};

use super::World;
use crate::offsets::{FieldOffset, GlobalOffset};
use crate::protocol::EntAlpha;
use crate::spawn::{EdictPlace, FieldDef, MusicKey, SpawnError, SpawnHost};

/// A [`World`] and its program, as `spawn.rs` asks for them while it spawns entities.
pub(super) struct Spawner<'a, 'p> {
    pub(super) world: &'a mut World,
    pub(super) progs: &'a Progs<'p>,
    /// `sv.state` while the spawn functions run: loading for the map's entities, where the
    /// precache builtins work, active for an entity spawned in play, where they stop the run
    /// (`PF_precache_model`: "Precache can only be done in spawn functions").
    pub(super) state: ServerState,
    /// Whether the debugger watches the spawn functions: the level's load's, not an entity
    /// spawned in play or read from a save (WORLD-9.6).
    pub(super) watch: SpawnWatch,
}

/// Whether a [`Spawner`]'s spawn functions run watched by the debugger (WORLD-9.6).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SpawnWatch {
    /// The level's load: the debugger, when there is one, watches each spawn function.
    Debugger,
    /// Run with no debugger.
    Unwatched,
}

impl SpawnHost for Spawner<'_, '_> {
    fn allocate(&mut self, place: EdictPlace) -> Result<EdictNumber, SpawnError> {
        if place == EdictPlace::World {
            // EDICT-4.2: the map's first entity goes into edict 0 without clearing it.
            return Ok(EdictNumber::WORLD);
        }
        match self.world.server.builtins.engine().profile {
            EngineProfile::Id | EngineProfile::VkQuake => {}
            EngineProfile::Fteqw => {
                let mut call = self.world.call(self.progs);
                return call.new_entity().map_err(|_| SpawnError::NoFreeEdicts);
            }
        }
        let clock = self.world.server.builtins.engine().clock;
        let allocation = self
            .world
            .machine
            .edicts_mut()
            .alloc(clock)
            .map_err(|_| SpawnError::NoFreeEdicts)?;
        // QW-2.2: SV_UnlinkEdict(e) on the edict stepped on.
        if let Allocation::SteppedOn(number) = allocation {
            self.world.server.collision.unlink(number.index());
        }
        Ok(allocation.number())
    }

    fn edict_value(&self, number: i32) -> Result<i32, SpawnError> {
        self.world
            .machine
            .edicts()
            .edict_num(number)
            .map(|entity| entity.bits())
            .map_err(|_| SpawnError::BadEdictNumber { number })
    }

    fn find_field(&self, name: &[u8]) -> Option<FieldDef> {
        let def = self.progs.ed_find_field(name)?;
        let slot = usize::try_from(def.ofs).ok()?;
        let etype = match def.def_type() {
            DefType::Known(etype) => etype,
            DefType::Unknown(_) => Etype::Float,
        };
        Some(FieldDef { slot, etype })
    }

    fn find_function(&self, name: &[u8]) -> Option<i32> {
        let target = self.progs.ed_find_function(name)?;
        self.progs
            .functions()
            .iter()
            .position(|f| f == target)
            .and_then(|i| i32::try_from(i).ok())
    }

    fn global(&self, slot: GlobalOffset) -> Option<Slot> {
        self.world
            .machine
            .global(i32::try_from(slot.index()).ok()?)
            .ok()
    }

    fn set_field(&mut self, edict: EdictNumber, field: FieldOffset, value: Slot) {
        self.world.set_field(edict.index(), field.index(), value);
    }

    fn make_string(&mut self, text: Vec<u8>) -> i32 {
        self.world.make_string(text)
    }

    fn spawnflags(&self, edict: EdictNumber) -> f32 {
        self.world
            .field_slot("spawnflags")
            .and_then(|slot| self.world.machine.edicts().field(edict, slot))
            .map_or(0.0, Slot::as_f32)
    }

    fn definitions(&self) -> Definitions {
        self.world.machine.edicts().layout().definitions()
    }

    fn spawn(&mut self, edict: EdictNumber, function: i32) -> Result<(), RunError> {
        // EDICT-8.6: set self to the entity and call the function.
        let value = self.world.entity_value(edict.index());
        self.world.set_global("self", Slot::from_i32(value));
        // WORLD-9.6: the level's spawn functions run watched by the debugger, lent so the
        // builtins and it are not borrowed twice; an entity spawned in play runs without it.
        let mut debugger = match self.watch {
            SpawnWatch::Debugger => self.world.server.debugger.take(),
            SpawnWatch::Unwatched => None,
        };
        let observer: &mut dyn Observer = match debugger.as_mut() {
            Some(debugger) => debugger,
            None => &mut NoObserver,
        };
        let outcome = self.world.machine.execute_program(
            self.progs,
            self.state,
            &mut self.world.server,
            observer,
            function,
        );
        if debugger.is_some() {
            self.world.server.debugger = debugger;
        }
        outcome
    }

    fn flush_signon(&mut self) -> Result<(), SpawnError> {
        match self.world.game() {
            Game::Quake | Game::Hexen2 => Ok(()),
            Game::QuakeWorld => self
                .world
                .server
                .flush_quake_world_signon()
                .map_err(|_full| SpawnError::SignonBuffers),
        }
    }

    fn free(&mut self, edict: EdictNumber) {
        let engine = self.world.server.builtins.engine();
        let clock = engine.clock;
        if edict == EdictNumber::WORLD {
            match engine.profile {
                // FTEBI-15.9: the world is never freed.
                EngineProfile::Fteqw => return,
                EngineProfile::Id | EngineProfile::VkQuake => {}
            }
        }
        // WORLD-8.3: ED_Free unlinks; NET-6.8: "reset alpha for next entity".
        self.world.server.collision.unlink(edict.index());
        self.world
            .server
            .messages
            .set_alpha(edict.index(), EntAlpha::DEFAULT);
        self.world.machine.edicts_mut().free(edict, clock);
    }

    fn set_alpha(&mut self, edict: EdictNumber, alpha: EntAlpha) {
        self.world.server.messages.set_alpha(edict.index(), alpha);
    }

    fn set_music(&mut self, key: MusicKey, value: &[u8]) {
        self.world.server.messages.hexen2.music.set(key, value);
    }
}

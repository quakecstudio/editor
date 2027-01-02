// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_fcloseall, search_close_progs, PR_fclose_progs
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, ED_Spawned

//! What the builtins of a program that FTEQW runs keep between calls.

use qc_edict::EdictNumber;
use qc_progs::{Game, Progs};
use qc_types::Slot;
use qc_vm::Machine;
use qc_vm::convert::int_to_float;

use super::buffers::Buffers;
use super::extensions::Logic;
use super::files::Files;
use super::hash::Tables;
use super::loaded::HeldSettings;
use super::search::Searches;
use crate::engine_state::EngineState;
use crate::music::MusicKey;

/// What the builtins of a program that FTEQW runs keep between calls.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FteState {
    /// The program's string buffers (FTEBI-6).
    pub(crate) buffers: Buffers,
    /// Its hash tables, and the one that outlives it (FTEBI-7).
    pub(crate) tables: Tables,
    /// The files it has open (FTEBI-11).
    pub(crate) files: Files,
    /// Its searches for files (FTEBI-12).
    pub(crate) searches: Searches,
    /// The name of the file that the program is from.
    pub program: String,
    /// Whose rules the program is written for (FTEBI-1.6).
    pub(crate) logic: Logic,
    /// The seconds that the server has run, whatever the level (FTEBI-14.2).
    pub realtime: f64,
    /// The settings that its globals hold (FTEBI-51).
    pub(crate) held: HeldSettings,
    /// How many entities have had each number (FTEBI-15.2).
    pub versions: Versions,
    /// What entities' texts name that the server reads itself, until it does (FTEBI-49.5).
    pub map_words: Vec<MapWord>,
}

/// A name that means something to the server where no field has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapKey {
    /// The world's music.
    Music(MusicKey),
    /// `skyroom`: where the camera of the sky stands.
    SkyRoom,
    /// `traileffect`: the effect that the entity leaves behind it.
    TrailEffect,
    /// `emiteffect`: the effect that is always at the entity.
    EmitEffect,
}

/// What the text of an entity says for such a name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapWord {
    /// The entity.
    pub entity: EdictNumber,
    /// The name.
    pub key: MapKey,
    /// The value as the text has it.
    pub text: Vec<u8>,
}

impl MapKey {
    /// `SV_BadField`: what `name` of `entity` means to the server.
    pub(crate) fn named(entity: EdictNumber, name: &[u8]) -> Option<Self> {
        match name {
            b"traileffect" => return Some(Self::TrailEffect),
            b"emiteffect" => return Some(Self::EmitEffect),
            _ => {}
        }
        match name.strip_prefix(b"_").unwrap_or(name) {
            b"skyroom" => Some(Self::SkyRoom),
            name if entity == EdictNumber::WORLD => MusicKey::named(name).map(Self::Music),
            _ => None,
        }
    }
}

impl FteState {
    /// What outlives the program: the one table that does (FTEBI-7.6), and the time.
    #[must_use]
    pub fn lasting(&self) -> Self {
        let mut tables = self.tables.clone();
        tables.end_program();
        Self {
            tables,
            realtime: self.realtime,
            ..Self::default()
        }
    }
}

/// What the `dimension_` fields of an entity start at, where the program has no
/// `dimension_default`.
const DIMENSION_DEFAULT: f32 = 255.0;
/// `SCALE_ORIGIN_ORIGIN`: what `drawflags` starts at but in Hexen II.
const SCALE_ORIGIN_ORIGIN: f32 = 96.0;

/// `sv.csqcentversion`: a number for each entity, which tells it from the ones that were there
/// before it (FTEBI-15.2).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Versions(Vec<i32>);

impl Versions {
    /// What every entity starts with.
    const FIRST: i32 = 1;

    /// The version of `entity`.
    #[must_use]
    pub fn of(&self, entity: EdictNumber) -> i32 {
        self.0.get(entity.index()).copied().unwrap_or(Self::FIRST)
    }

    /// `entity` is another one from now on, with version `version`.
    pub fn set(&mut self, entity: EdictNumber, version: i32) {
        let index = entity.index();
        if self.0.len() <= index {
            self.0.resize(index.saturating_add(1), Self::FIRST);
        }
        if let Some(own) = self.0.get_mut(index) {
            *own = version;
        }
    }

    /// `ED_Spawned`: what `entity` starts with (FTEBI-15.2).
    pub fn start(&self, entity: EdictNumber, machine: &mut Machine, progs: &Progs<'_>) {
        let dimension = progs
            .ed_find_global(b"dimension_default")
            .and_then(|def| i32::try_from(def.ofs).ok())
            .and_then(|slot| machine.global(slot).ok())
            .unwrap_or(Slot::from_f32(DIMENSION_DEFAULT));
        let game = machine.edicts().layout().game();
        let mut set = |name: &str, value| {
            let slot = progs
                .ed_find_field(name.as_bytes())
                .and_then(|def| usize::try_from(def.ofs).ok());
            if let Some(slot) = slot {
                // A slot past the entity's fields is not written.
                let _written = machine.edicts_mut().set_field(entity, slot, value);
            }
        };
        for name in [
            "dimension_see",
            "dimension_seen",
            "dimension_solid",
            "dimension_hit",
        ] {
            set(name, dimension);
        }
        let version = Slot::from_f32(int_to_float(self.of(entity)));
        for name in ["Version", "uniquespawnid"] {
            set(name, version);
        }
        match game {
            Game::Quake | Game::QuakeWorld => {
                set("drawflags", Slot::from_f32(SCALE_ORIGIN_ORIGIN));
            }
            Game::Hexen2 => {}
        }
    }

    /// `entity` is freed.
    pub(crate) fn next(&mut self, entity: EdictNumber) {
        let version = self.of(entity).wrapping_add(1);
        let count = entity.index().saturating_add(1);
        if self.0.len() < count {
            self.0.resize(count, Self::FIRST);
        }
        if let Some(own) = self.0.get_mut(entity.index()) {
            *own = version;
        }
    }
}

impl EngineState {
    /// The program of `machine` ends. The files that it left open are closed (FTEBI-11.7,
    /// BUILTIN-18.53), and its buffers, tables and searches go with it.
    pub fn end_program(&mut self, machine: &Machine) {
        self.files.close_all(self.host.system());
        for file in self.fte.files.close_all() {
            if file.is_written() || self.is_developer() {
                let message = [b"qc file ", &*file.name, b" was still open\n"];
                self.print(message.concat());
            }
            file.store(machine, &self.host);
        }
        for search in core::mem::take(&mut self.fte.searches).into_open() {
            let pattern = String::from_utf8_lossy(&search.pattern);
            self.print_for_developer(format!(
                "Warning: Progs search was still active (pattern: {pattern})\n"
            ));
        }
        self.fte = self.fte.lasting();
    }
}

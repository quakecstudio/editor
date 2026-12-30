// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_fcloseall, PR_fclose_progs
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, ED_Spawned

//! What FTEQW's builtins keep between calls.

use qc_edict::{EdictNumber, EdictStore};
use qc_progs::{Game, Progs};
use qc_types::Slot;
use qc_vm::Machine;
use qc_vm::convert::{float_to_int, int_to_float};

use super::buffers::Buffers;
use super::extensions::{Logic, Mvdsv, Offered, Rules};
use super::files::Files;
use super::hash::Tables;
use super::loaded::HeldSettings;
use super::search::Searches;
use super::settings::{SETTINGS, of_game};
use super::system::Host;
use super::threads::Threads;
use super::value::MapPair;
use super::{Numbers, ProgramKind};
use crate::engine_state::{EngineState, Letters, Starting};

/// The state of a program's builtins under FTEQW's profile.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FteState {
    /// The function of each builtin number (FTEBI-1).
    pub numbers: Numbers,
    /// The name of the file that the first program is from.
    pub program: String,
    /// Whose rules the program is written for (FTEBI-1.6).
    pub logic: Logic,
    /// The program's string buffers (FTEBI-6).
    pub buffers: Buffers,
    /// Its hash tables (FTEBI-7).
    pub tables: Tables,
    /// The files it has open (FTEBI-11).
    pub files: Files,
    /// Its searches for files (FTEBI-12).
    pub searches: Searches,
    /// Its functions that wait to go on (FTEBI-18).
    pub threads: Threads,
    /// How often each entity has been freed (FTEBI-15.2).
    pub versions: Versions,
    /// The seconds the server has run, whatever the level.
    pub realtime: f64,
    /// `gametime` of a client program: the clock that says when an entity's place may be used again.
    /// A server's is the level's own.
    pub entity_clock: Option<f64>,
    /// The settings that its programs' globals hold (FTEBI-51).
    pub followed: HeldSettings,
    /// Whose map the level is.
    pub map: MapOrigin,
    /// Where the game's files are.
    pub host: Host,
    /// What the builtins printed, which the host takes to its console.
    pub console: Vec<u8>,
    /// The keys of entities' texts that the host has still to read (FTEBI-49.3).
    pub map_keys: Vec<MapPair>,
}

/// `fromgame`: the game whose maps are as the level's is (FTEBI-48).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MapOrigin {
    /// The game's own.
    #[default]
    Ordinary,
    HalfLife,
}

/// What the `dimension_` fields of an entity start at, where the program has no
/// `dimension_default`.
const DIMENSION_DEFAULT: f32 = 255.0;
/// `SCALE_ORIGIN_ORIGIN`: what `drawflags` starts at but in Hexen II.
const SCALE_ORIGIN_ORIGIN: f32 = 96.0;

/// `MAXPRINTMSG`, less the 2 that `vsnprintf` keeps: the most text one `Con_Printf` prints.
const PRINTED: usize = 4096 - 2;

impl FteState {
    /// `Con_Printf`, which prints no more than a line of its buffer (FTEBI-2.6).
    pub fn print(&mut self, text: &[u8]) {
        let text = text.get(..PRINTED).unwrap_or(text);
        self.console.extend_from_slice(text);
    }
}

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

    /// `uniquespawnid`: the version `entity` was spawned with. A freed one keeps it until another
    /// is spawned in its place.
    #[must_use]
    pub fn spawned(&self, entity: EdictNumber, edicts: &EdictStore) -> i32 {
        let version = self.of(entity);
        if edicts.is_free(entity) == Some(true) {
            version.wrapping_sub(1)
        } else {
            version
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
            let slot = machine
                .find_field(progs, name.as_bytes())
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

    /// The program has given `entity` a version itself.
    pub fn set(&mut self, entity: EdictNumber, version: i32) {
        let count = entity.index().saturating_add(1);
        if self.0.len() < count {
            self.0.resize(count, Self::FIRST);
        }
        if let Some(own) = self.0.get_mut(entity.index()) {
            *own = version;
        }
    }

    /// `entity` is freed.
    pub fn next(&mut self, entity: EdictNumber) {
        self.set(entity, self.of(entity).wrapping_add(1));
    }
}

impl EngineState {
    /// The time that an entity is freed at, and that says whether its place may be used again.
    pub(crate) fn entity_clock(&self) -> f64 {
        self.fte.entity_clock.unwrap_or(self.clock)
    }

    /// Gets the engine ready for a program of `kind` of `game`'s that runs under FTEQW: its builtin numbers
    /// (FTEBI-1) and the settings its builtins read (FTEBI-2.1).
    pub fn start_fteqw(&mut self, kind: ProgramKind, game: Game, logic: Logic) {
        if !self.cvars.has_started() {
            self.start_settings(game);
        }
        let is_set = |name| self.cvars.value(name).is_some_and(|value| value > 0.0);
        let rules = Rules {
            logic,
            mvdsv: if is_set("pr_imitatemvdsv") {
                Mvdsv::Imitated
            } else {
                Mvdsv::Not
            },
            offered: if is_set("pr_compatabilitytest") {
                Offered::Asked
            } else {
                Offered::AtStart
            },
        };
        self.fte.logic = logic;
        self.fte.numbers = Numbers::new(kind, rules);
        kind.usual_file().clone_into(&mut self.fte.program);
        let is_imitator = match kind {
            ProgramKind::Server(Game::QuakeWorld) => rules.mvdsv == Mvdsv::Imitated,
            ProgramKind::Server(Game::Quake | Game::Hexen2)
            | ProgramKind::Client
            | ProgramKind::Menu => false,
        };
        if is_imitator {
            self.fte.print(
                b"Be aware that MVDSV does not follow standards. Please encourage mod developers to \
                  not require pr_imitatemvdsv to be set.\n",
            );
        }
    }

    /// Makes the settings that FTEQW's builtins read. The next level and the client's programs find
    /// them made, with what they were set to since.
    fn start_settings(&mut self, game: Game) {
        self.cvars.match_letters(Letters::AnyCase);
        let of_game = match self.cvars.starting() {
            Starting::OfTheGame => of_game(game),
            Starting::ByTheHost => &[],
        };
        let is_common = |name| !of_game.iter().any(|(own, _)| *own == name);
        let common = SETTINGS.iter().filter(|(name, _)| is_common(*name));
        for (name, value) in common.chain(of_game) {
            self.cvars.start(name, value);
        }
        self.cvars.join_names();
    }

    /// The program that ran under FTEQW ends, its memory still in `machine`. The files it left open
    /// are closed (FTEBI-11.7), and its buffers, tables and searches go with it.
    pub fn end_fteqw(&mut self, machine: &Machine) {
        let is_developer = self
            .cvars
            .value("developer")
            .is_some_and(|value| float_to_int(value) != 0);
        for file in self.fte.files.close_all() {
            if is_developer || file.is_written() {
                let message = [b"qc file ", &*file.name, b" was still open\n"].concat();
                self.fte.console.extend(message);
            }
            file.store(machine, &self.fte.host);
        }
        self.fte.buffers = Buffers::default();
        self.fte.tables = Tables::default();
        self.fte.searches = Searches::default();
        self.fte.threads = Threads::default();
        self.fte.versions = Versions::default();
        self.fte.followed = HeldSettings::default();
    }
}

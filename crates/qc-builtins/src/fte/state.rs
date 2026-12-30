// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_fcloseall, PR_fclose_progs

//! What FTEQW's builtins keep between calls.

use qc_edict::{EdictNumber, EdictStore};
use qc_progs::Game;
use qc_vm::Machine;
use qc_vm::convert::float_to_int;

use super::buffers::Buffers;
use super::files::Files;
use super::hash::Tables;
use super::search::Searches;
use super::settings::{SETTINGS, text_encoding};
use super::system::Host;
use super::threads::Threads;
use super::{Numbers, ProgramKind};
use crate::engine_state::{EngineState, Letters};

/// The state of a program's builtins under FTEQW's profile.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FteState {
    /// The function of each builtin number (FTEBI-1).
    pub numbers: Numbers,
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
    /// Where the game's files are.
    pub host: Host,
    /// What the builtins printed, which the host takes to its console.
    pub console: Vec<u8>,
}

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

    /// `entity` is freed.
    pub fn next(&mut self, entity: EdictNumber) {
        let count = entity.index().saturating_add(1);
        if self.0.len() < count {
            self.0.resize(count, Self::FIRST);
        }
        if let Some(version) = self.0.get_mut(entity.index()) {
            *version = version.wrapping_add(1);
        }
    }
}

impl EngineState {
    /// Gets the engine ready for a program of `kind` of `game`'s that runs under FTEQW: its builtin numbers
    /// (FTEBI-1) and the settings its builtins read (FTEBI-2.1).
    pub fn start_fteqw(&mut self, kind: ProgramKind, game: Game) {
        self.fte.numbers = Numbers::new(kind);
        self.cvars.match_letters(Letters::AnyCase);
        self.cvars.create("com_parseutf8", text_encoding(game));
        for (name, value) in SETTINGS {
            self.cvars.create(name, value);
        }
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
    }
}

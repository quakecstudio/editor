// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_fcloseall, PR_fclose_progs

//! What FTEQW's builtins keep between calls.

use qc_progs::Game;
use qc_vm::Machine;
use qc_vm::convert::float_to_int;

use super::buffers::Buffers;
use super::files::Files;
use super::hash::Tables;
use super::search::Searches;
use super::settings::{SETTINGS, text_encoding};
use super::system::Host;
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
    /// The seconds the server has run, whatever the level.
    pub realtime: f64,
    /// Where the game's files are.
    pub host: Host,
    /// What the builtins printed, which the host takes to its console.
    pub console: Vec<u8>,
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
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! What FTEQW's builtins keep between calls.

use qc_progs::Game;

use super::buffers::Buffers;
use super::hash::Tables;
use super::settings::{SETTINGS, text_encoding};
use super::{Numbers, ProgramKind};
use crate::engine_state::{EngineState, Letters};

/// The state of a program's builtins under FTEQW's profile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FteState {
    /// The function of each builtin number (FTEBI-1).
    pub numbers: Numbers,
    /// The program's string buffers (FTEBI-6).
    pub buffers: Buffers,
    /// Its hash tables (FTEBI-7).
    pub tables: Tables,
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
}

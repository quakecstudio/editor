// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_fcloseall, search_close_progs, PR_fclose_progs

//! What the builtins of a program that FTEQW runs keep between calls.

use qc_vm::Machine;

use super::buffers::Buffers;
use super::files::Files;
use super::hash::Tables;
use super::search::Searches;
use crate::engine_state::EngineState;

/// What the builtins of a program that FTEQW runs keep between calls.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FteState {
    /// The program's string buffers (FTEBI-6).
    pub(crate) buffers: Buffers,
    /// Its hash tables, and the one that outlives it (FTEBI-7).
    pub(crate) tables: Tables,
    /// The files it has open (FTEBI-11).
    pub(crate) files: Files,
    /// Its searches for files (FTEBI-12).
    pub(crate) searches: Searches,
}

impl FteState {
    /// What outlives the program: the one table that does (FTEBI-7.1).
    #[must_use]
    pub fn lasting(&self) -> Self {
        let mut tables = self.tables.clone();
        tables.end_program();
        Self {
            tables,
            ..Self::default()
        }
    }
}

impl EngineState {
    /// The program of `machine` ends. The files that it left open are closed (FTEBI-11.7,
    /// BUILTIN-18.52), and its buffers, tables and searches go with it.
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

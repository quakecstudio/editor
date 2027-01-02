// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_exec.c, PR_StackTrace

//! Making a `RunError`: the instruction it happened at, and the functions being called.

use qc_progs::Progs;

use super::frame::function_record;
use crate::error::{Divergence, ErrorKind, RunError, StackEntry};
use crate::machine::Machine;

impl Machine {
    /// Builds a [`RunError`] for an error raised by the current statement (VM-19.1): the
    /// current function and statement and the stack trace innermost first.
    pub(crate) fn run_error(&self, progs: &Progs<'_>, kind: ErrorKind) -> RunError {
        RunError {
            kind,
            function: self.xfunction,
            statement: self.xstatement,
            trace: stack_trace(self, progs),
        }
    }

    /// Builds the [`RunError`] for a divergence the current statement raised (VM-19.7).
    pub(crate) fn divergence(&self, progs: &Progs<'_>, divergence: Divergence) -> RunError {
        self.run_error(progs, ErrorKind::Divergence(divergence))
    }

    /// One stack-trace entry, resolving the function's name and file from the string table.
    #[must_use]
    pub fn stack_entry(&self, progs: &Progs<'_>, function: i32, statement: i32) -> StackEntry {
        let text = |offset| {
            let bytes = self.string(progs, offset).unwrap_or_default();
            String::from_utf8_lossy(&bytes).into_owned()
        };
        // The record of function 0 has a name as well, for a run that has not started.
        let record = function_record(progs, function).or_else(|| self.function(progs, function));
        let (name, file) = match record {
            Some(f) => (text(f.s_name), text(f.s_file)),
            None => (String::new(), String::new()),
        };
        StackEntry {
            function,
            statement,
            name,
            file,
        }
    }
}

/// Turns a [`GlobalAccessError`](crate::GlobalAccessError) into a VM-1.4 runtime error.
#[cold]
#[inline(never)]
pub(crate) fn global_error(
    machine: &Machine,
    progs: &Progs<'_>,
    error: crate::GlobalAccessError,
) -> RunError {
    machine.divergence(progs, Divergence::GlobalOutOfRange { slot: error.slot })
}

/// Builds a [`RunError`] for an error before a run's first statement (VM-2.1, VM-2.2, VM-2.4):
/// the function is the run's and the statement is -1 (TRACE-4.7).
pub(super) fn before_first_statement(
    machine: &Machine,
    progs: &Progs<'_>,
    function: i32,
    kind: ErrorKind,
) -> RunError {
    RunError {
        kind,
        function,
        statement: -1,
        trace: stack_trace(machine, progs),
    }
}

/// The QC stack trace id's `PR_StackTrace` prints, innermost first (VM-19.1).
fn stack_trace(machine: &Machine, progs: &Progs<'_>) -> Vec<StackEntry> {
    let mut trace = Vec::new();
    // The innermost frame is the current function and statement.
    trace.push(machine.stack_entry(progs, machine.xfunction, machine.xstatement));
    for frame in machine.stack.iter().rev() {
        trace.push(machine.stack_entry(progs, frame.function, frame.statement));
    }
    trace
}

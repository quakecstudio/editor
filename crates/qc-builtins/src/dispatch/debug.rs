// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_cmds.c, PF_traceon, PF_traceoff, PF_error, PF_objerror, PF_break, PF_coredump, PF_eprint

//! Stopping the program with an error, tracing it and printing its edicts.

use qc_vm::Context;

use super::engine_vars::checked_self;
use super::parms::{PARM0, read_parm_edictnum};
use super::{BaseBuiltins, running_name};
use crate::edict_text::EdictPrinter;
use crate::error::{BuiltinError, FatalError};

impl BaseBuiltins {
    /// `traceon()` (BUILTIN-16.4): sets the VM's trace flag, which the trace does not show
    /// (DIFF-6.7).
    pub(super) fn b_traceon(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        context.machine().set_tracing(true);
        Ok(())
    }

    /// `traceoff()` (BUILTIN-16.4): clears the VM's trace flag.
    pub(super) fn b_traceoff(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        context.machine().set_tracing(false);
        Ok(())
    }

    /// `break()` (BUILTIN-16.3).
    pub(super) fn b_break(&mut self) -> Result<(), BuiltinError> {
        self.engine.print("break statement\n");
        Err(BuiltinError::from(FatalError::BreakStatement))
    }

    /// `coredump()` (BUILTIN-16.5): prints every edict.
    pub(super) fn b_coredump(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let text = self.edict_printer(context).edicts();
        self.engine.print_lines(&text);
        Ok(())
    }

    /// `eprint(e)` (BUILTIN-16.5): prints `e`, which goes through `NUM_FOR_EDICT`.
    pub(super) fn b_eprint(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let number = read_parm_edictnum(context, PARM0)?;
        let text = self.edict_printer(context).edict(number);
        self.engine.print(text);
        Ok(())
    }

    /// `error(s)` (BUILTIN-16.1): prints the text and `self`, then a host error with the joined text
    /// (DIFF-8.2).
    pub(super) fn b_error(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let text = self.print_program_error("SERVER", context)?;
        Err(BuiltinError::Host(text))
    }

    /// `objerror(s)` (BUILTIN-16.2): prints the text and `self`, frees `self`, then a host error with
    /// the joined text.
    pub(super) fn b_objerror(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let text = self.print_program_error("OBJECT", context)?;
        if let Ok(self_num) = checked_self(context) {
            let now = self.engine.clock;
            context.machine().edicts_mut().free(self_num, now);
        }
        Err(BuiltinError::Host(text))
    }

    /// Prints the error that the program raises, a `kind` one, and `self`. Returns its text.
    fn print_program_error(
        &mut self,
        kind: &str,
        context: &mut Context<'_, '_>,
    ) -> Result<String, BuiltinError> {
        let text = self.engine.var_string(context, 0)?;
        let function = running_name(context);
        self.engine
            .print(format!("======{kind} ERROR in {function}:\n"));
        self.engine.print(&text);
        self.engine.print("\n");
        if let Ok(number) = checked_self(context) {
            let edict = self.edict_printer(context).edict(number);
            self.engine.print_lines(&edict);
        }
        Ok(String::from_utf8_lossy(&text).into_owned())
    }

    /// What prints the edicts of the program that called.
    fn edict_printer<'a>(&'a self, context: &'a Context<'_, '_>) -> EdictPrinter<'a> {
        EdictPrinter {
            machine: context.machine_view(),
            progs: context.progs(),
            strings: &self.engine.strings,
        }
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_cmds.c, PF_traceon, PF_traceoff, PF_error, PF_objerror

//! Stopping the program with an error, and tracing it.

use qc_vm::Context;

use super::BaseBuiltins;
use super::engine_vars::checked_self;
use crate::error::BuiltinError;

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

    /// `error(s)` (BUILTIN-16.1): a host error carrying the joined text (DIFF-8.2).
    pub(super) fn b_error(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let text = self.engine.var_string(context, 0)?;
        Err(BuiltinError::Host(
            String::from_utf8_lossy(&text).into_owned(),
        ))
    }

    /// `objerror(s)` (BUILTIN-16.2): frees `self`, then a host error with the joined text.
    pub(super) fn b_objerror(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let text = self.engine.var_string(context, 0)?;
        if let Ok(self_num) = checked_self(context) {
            let now = self.engine.clock;
            context.machine().edicts_mut().free(self_num, now);
        }
        Err(BuiltinError::Host(
            String::from_utf8_lossy(&text).into_owned(),
        ))
    }
}

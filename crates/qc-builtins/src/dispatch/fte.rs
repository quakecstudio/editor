// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_Fixme
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PR_BIError

//! The builtins of a program that FTEQW runs, which their numbers are looked up for (FTEBI-1).

mod memory;

use qc_types::PROGS_VECTOR_SLOTS;
use qc_vm::{Context, RunError};

use super::parms::write_return_vector;
use super::{BaseBuiltins, called_name, to_run_error};
use crate::engine_state::Unimplemented;
use crate::error::{BuiltinError, RuntimeError};
use crate::fte::{Answer, FteError, Function, Numbers};

impl BaseBuiltins {
    /// Finds what builtin `number` is in FTE's table and answers a call of it (FTEBI-1). Gives the
    /// number that the program's own game has for it when it is one of the game's, which the caller
    /// answers. On another engine that is `number` itself.
    ///
    /// # Errors
    ///
    /// The builtin's error, or that there is no such builtin.
    pub fn answer_fte(
        &mut self,
        number: u32,
        context: &mut Context<'_, '_>,
    ) -> Result<Option<u32>, RunError> {
        let Some(numbers) = &self.engine.fte_numbers else {
            return Ok(Some(number));
        };
        let answered = match numbers.answer(number) {
            Answer::Game(number) => return Ok(Some(number)),
            Answer::Fte(function) => self.fte_function(number, function, context),
            Answer::Missing => self.fte_fixme(number, context),
        };
        answered
            .map(|()| None)
            .map_err(|error| to_run_error(context, error))
    }

    /// Answers a call of `function`, which the program called as builtin `number`.
    fn fte_function(
        &mut self,
        number: u32,
        function: Function,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        match function {
            Function::Ignore => write_return_vector(context, [0.0; PROGS_VECTOR_SLOTS]),
            Function::Memalloc => self.b_fte_memalloc(context),
            Function::Memrealloc => self.b_fte_memrealloc(context),
            Function::Memfree => self.b_fte_memfree(context),
            _ => self.no_builtin(FteError::NotPorted { number, function }, context),
        }
    }

    /// `PF_Fixme` (FTEBI-1.5): prints the builtins that have the number as their extension number,
    /// and ends the program.
    fn fte_fixme(
        &mut self,
        number: u32,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let function = called_name(context);
        let mut names = Numbers::listed(number).peekable();
        if names.peek().is_some() {
            self.engine.print(format!(
                "\nMod forgot to ensure support for builtin {number}:{function}\n\
                 Please consult the extensionlist_ssqc command.\n\
                 Possible builtins:\n"
            ));
        }
        for name in names {
            self.engine.print(format!("{name}\n"));
        }
        self.engine.print("\n");
        let game = self.engine.profile.game();
        self.no_builtin(
            FteError::NotImplemented {
                number,
                function,
                game,
            },
            context,
        )
    }

    /// `error`, that there is no builtin to answer; the compiler differential has the call give 0
    /// (DIFF-12.26).
    fn no_builtin(
        &self,
        error: FteError,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        match self.engine.unimplemented {
            Unimplemented::Error => Err(BuiltinError::from(RuntimeError::Fte(error))),
            Unimplemented::ReturnsZero => write_return_vector(context, [0.0; PROGS_VECTOR_SLOTS]),
        }
    }

    /// `PR_BIError` (FTEBI-2.4): `error` ends the program, or for a developer is printed, and the
    /// call gives 0.
    fn fte_refuse(
        &mut self,
        error: FteError,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        if !self.engine.is_developer() {
            return Err(BuiltinError::from(RuntimeError::Fte(error)));
        }
        self.engine.print(format!("{error}\n"));
        write_return_vector(context, [0.0; PROGS_VECTOR_SLOTS])
    }
}

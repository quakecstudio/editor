// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_Fixme
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PR_BIError, PF_VarString

//! The builtins of a program that FTEQW runs, which their numbers are looked up for (FTEBI-1).
//!
//! A [`Call`] answers one call. Each group of functions is a module that reads its parameters and
//! gives its result through the call.

mod engine;
mod entities;
mod entity_text;
mod extensions;
mod files;
mod memory;
mod numbers;
mod programs;
mod search;
mod settings;
mod stores;
mod text;
mod words;

use qc_edict::EdictNumber;
use qc_types::{PROGS_VECTOR_SLOTS, Slot};
use qc_vm::convert::float_to_int;
use qc_vm::{Builtins, Context, RunError};

use super::parms::{
    entity_num_for, read_parm_float, read_parm_int, read_parm_raw, read_parm_slots,
    read_parm_vector, write_parm, write_parm_slots, write_return_float, write_return_int,
    write_return_vector,
};
use super::{BaseBuiltins, called_name, to_run_error};
use crate::engine_state::{EngineState, Unimplemented};
use crate::error::{BuiltinError, RuntimeError};
use crate::fte::value::Values;
use crate::fte::{Answer, FteError, Function, Numbers};

/// `VARSTRINGLEN`: the text that `PF_VarString` joins, with its ending 0.
const JOINED_SIZE: usize = 65536 + 8;

/// What a builtin leaves behind: its result is in `OFS_RETURN`.
type Outcome = Result<(), BuiltinError>;

/// What has to happen where an entity is linked into the map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Triggers {
    /// The triggers that it is in are touched.
    Touched,
    /// They are passed over.
    Passed,
}

/// The engine that FTE's builtins are called in. What a builtin does to the map or to a client is
/// here. An engine without them does nothing.
pub trait FteHost: Builtins {
    /// The builtins that need no map, with the state they all share.
    fn base(&mut self) -> &mut BaseBuiltins;

    /// `World_LinkEdict`: puts `entity` into the map where its fields say that it is.
    ///
    /// # Errors
    ///
    /// The error of a trigger's `touch`.
    fn link(
        &mut self,
        _context: &mut Context<'_, '_>,
        _entity: EdictNumber,
        _triggers: Triggers,
    ) -> Result<(), RunError> {
        Ok(())
    }

    /// `World_UnlinkEdict`: takes `entity` out of the map.
    fn unlink(&mut self, _entity: EdictNumber) {}

    /// Answers a call of `function` when it is one that looks at the map or moves things through it;
    /// `None` when it is not.
    fn map_builtin(
        &mut self,
        _function: Function,
        _context: &mut Context<'_, '_>,
    ) -> Option<Result<(), RunError>> {
        None
    }

    /// Whether the client whose entity is `entity` reads what the server sends it. A bot does not.
    fn reads_messages(&self, _entity: EdictNumber) -> bool {
        true
    }

    /// Finds what builtin `number` is in FTE's table and answers a call of it (FTEBI-1). Gives the
    /// number that the program's own game has for it when FTE's own is not here and the game has
    /// one, which the caller answers. On another engine that is `number` itself.
    ///
    /// # Errors
    ///
    /// The builtin's error, or that there is no such builtin.
    fn answer_fte(
        &mut self,
        number: u32,
        context: &mut Context<'_, '_>,
    ) -> Result<Option<u32>, RunError>
    where
        Self: Sized,
    {
        let Some(numbers) = &self.base().engine.fte_numbers else {
            return Ok(Some(number));
        };
        let answer = numbers.answer(number);
        let mut call = HostCall {
            host: self,
            context,
        };
        let answered = match answer {
            Answer::Missing => call.call().fixme(number),
            Answer::Function { function, game } => match (call.function(function), game) {
                (Some(outcome), _) => outcome,
                (None, Some(number)) => return Ok(Some(number)),
                (None, None) => call
                    .call()
                    .no_builtin(FteError::NotPorted { number, function }),
            },
        };
        answered
            .map(|()| None)
            .map_err(|error| to_run_error(context, error))
    }
}

/// A call of a builtin that the map has a part in, or that runs a function of the program's.
struct HostCall<'c, 'm, 'p> {
    host: &'c mut dyn FteHost,
    context: &'c mut Context<'m, 'p>,
}

impl<'m, 'p> HostCall<'_, 'm, 'p> {
    /// The call, for what needs neither.
    fn call(&mut self) -> Call<'_, 'm, 'p> {
        Call {
            engine: &mut self.host.base().engine,
            context: self.context,
        }
    }

    /// Answers a call of `function`; `None` when FTE's own is not here.
    fn function(&mut self, function: Function) -> Option<Outcome> {
        if function == Function::Checkextension {
            return Some(self.checkextension());
        }
        self.entities(function)
            .or_else(|| self.programs(function))
            .or_else(|| self.call().function(function))
            .or_else(|| {
                let answer = self.host.map_builtin(function, self.context)?;
                Some(answer.map_err(BuiltinError::from))
            })
    }
}

/// A call of a builtin: its parameters, its result and the engine.
struct Call<'c, 'm, 'p> {
    engine: &'c mut EngineState,
    context: &'c mut Context<'m, 'p>,
}

impl Call<'_, '_, '_> {
    /// Answers a call of `function`; `None` when FTE's own is not here.
    fn function(&mut self, function: Function) -> Option<Outcome> {
        if function == Function::Ignore {
            return Some(self.return_int(0));
        }
        self.text(function)
            .or_else(|| self.numbers(function))
            .or_else(|| self.words(function))
            .or_else(|| self.memory(function))
            .or_else(|| self.stores(function))
            .or_else(|| self.settings(function))
            .or_else(|| self.files(function))
            .or_else(|| self.searches(function))
            .or_else(|| self.entities(function))
            .or_else(|| self.entity_texts(function))
            .or_else(|| self.engine_calls(function))
            .or_else(|| self.programs(function))
            .or_else(|| self.extensions(function))
    }

    /// `PF_Fixme` (FTEBI-1.5): prints the builtins that have the number as their extension number,
    /// and ends the program.
    fn fixme(&mut self, number: u32) -> Outcome {
        let function = called_name(self.context);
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
        self.no_builtin(FteError::NotImplemented {
            number,
            function,
            game,
        })
    }

    /// `error`, that there is no builtin to answer; the compiler differential has the call give 0
    /// (DIFF-12.26).
    fn no_builtin(&mut self, error: FteError) -> Outcome {
        match self.engine.unimplemented {
            Unimplemented::Error => Err(BuiltinError::from(RuntimeError::Fte(error))),
            Unimplemented::ReturnsZero => self.return_vector([0.0; PROGS_VECTOR_SLOTS]),
        }
    }

    /// `PR_BIError` (FTEBI-2.4): `error` ends the program, or for a developer is printed, and the
    /// call gives 0.
    fn refuse(&mut self, error: FteError) -> Outcome {
        if !self.engine.is_developer() {
            return Err(BuiltinError::from(RuntimeError::Fte(error)));
        }
        self.engine.print(format!("{error}\n"));
        self.return_vector([0.0; PROGS_VECTOR_SLOTS])
    }

    /// `prinst->callargc`: how many parameters the program gave.
    fn argc(&self) -> u16 {
        u16::try_from(self.context.machine_view().argc()).unwrap_or(u16::MAX)
    }

    /// `G_FLOAT` of parameter `n`.
    fn float(&mut self, n: u16) -> Result<f32, BuiltinError> {
        read_parm_float(self.context, n)
    }

    /// A float parameter that C stores in an `int`.
    fn whole(&mut self, n: u16) -> Result<i32, BuiltinError> {
        read_parm_int(self.context, n)
    }

    /// As [`Self::whole`], or `without` when the program gave fewer parameters.
    fn whole_or(&mut self, n: u16, without: i32) -> Result<i32, BuiltinError> {
        if self.argc() > n {
            self.whole(n)
        } else {
            Ok(without)
        }
    }

    /// `G_INT` of parameter `n`.
    fn int(&mut self, n: u16) -> Result<i32, BuiltinError> {
        read_parm_raw(self.context, n)
    }

    /// `G_VECTOR` of parameter `n`.
    fn vector(&mut self, n: u16) -> Result<[f32; 3], BuiltinError> {
        read_parm_vector(self.context, n)
    }

    /// `G_EDICTNUM` of parameter `n`.
    fn edict(&mut self, n: u16) -> Result<EdictNumber, BuiltinError> {
        let value = self.int(n)?;
        entity_num_for(self.context, value)
    }

    /// `PR_StringToNative`: the text of the string `value`, empty and with a warning for a value
    /// that names none (FTEVM-5.2).
    fn text_of(&mut self, value: i32) -> Vec<u8> {
        self.values().text_of(value)
    }

    /// The values of the program as texts.
    fn values(&mut self) -> Values<'_, '_> {
        let (machine, progs) = self.context.program();
        Values {
            machine,
            progs,
            engine: self.engine,
        }
    }

    /// `PR_GetStringOfs`: the text of parameter `n`.
    fn string(&mut self, n: u16) -> Result<Vec<u8>, BuiltinError> {
        let value = self.int(n)?;
        Ok(self.text_of(value))
    }

    /// `PF_VarString`: the text of the parameters from `first` on, joined (FTEBI-3.1).
    fn var_string(&mut self, first: u16) -> Result<Vec<u8>, BuiltinError> {
        let argc = self.argc();
        if argc.checked_sub(first) == Some(1) {
            return self.string(first);
        }
        let mut text = Vec::new();
        for n in first..argc {
            text.extend(self.string(n)?);
            if text.len() >= JOINED_SIZE.saturating_sub(1) {
                self.engine.print_for_developer(format!(
                    "VarString (builtin call ending with strings) exceeded maximum string length \
                     of {JOINED_SIZE} chars"
                ));
            }
            text.truncate(JOINED_SIZE.saturating_sub(1));
        }
        Ok(text)
    }

    /// The three slots of parameter `n`, whatever they hold.
    fn parm_slots(&mut self, n: u16) -> Result<[Slot; PROGS_VECTOR_SLOTS], BuiltinError> {
        read_parm_slots(self.context, n)
    }

    /// Writes the three slots of parameter `n`.
    fn set_parm_slots(&mut self, n: u16, slots: [Slot; PROGS_VECTOR_SLOTS]) -> Outcome {
        write_parm_slots(self.context, n, slots)
    }

    /// Writes the first slot of parameter `n`.
    fn set_parm(&mut self, n: u16, value: Slot) -> Outcome {
        write_parm(self.context, n, value)
    }

    fn return_float(&mut self, value: f32) -> Outcome {
        write_return_float(self.context, value)
    }

    /// `G_INT(OFS_RETURN) = value`.
    fn return_int(&mut self, value: i32) -> Outcome {
        write_return_int(self.context, value)
    }

    fn return_vector(&mut self, value: [f32; 3]) -> Outcome {
        write_return_vector(self.context, value)
    }

    /// Three slots as they are, whatever they hold.
    fn return_slots(&mut self, slots: [Slot; PROGS_VECTOR_SLOTS]) -> Outcome {
        self.return_vector(slots.map(Slot::as_f32))
    }

    /// `RETURN_TSTRING`: a new temporary string.
    fn return_string(&mut self, text: Vec<u8>) -> Outcome {
        let value = self.engine.strings.set_temp(text);
        self.return_int(value)
    }

    /// The value of a setting as an `int`, `ival`: 0 when there is none.
    fn setting(&self, name: &str) -> i32 {
        float_to_int(self.engine.cvars.value(name).unwrap_or(0.0))
    }
}

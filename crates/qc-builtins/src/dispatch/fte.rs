// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PR_BIError, PF_VarString, PF_Warningf
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_Fixme

//! FTEQW's builtins that need no map (FTEBI).
//!
//! [`Function::call`] answers a call. Each group of functions is a module that reads its parameters
//! and gives its result through [`Call`].

mod encoding;
mod engine;
mod entities;
mod entity_text;
mod extensions;
mod files;
mod json;
mod memory;
mod menu;
mod mvdsv;
mod numbers;
mod programs;
mod search;
mod settings;
mod sql;
mod stores;
mod text;
mod words;

pub use memory::Span;
use qc_edict::EdictNumber;
use qc_edict::system::SysGlobal;
use qc_progs::Game;
use qc_types::{EntityRef, PROGS_OFS_RETURN, PROGS_VECTOR_SLOTS, Slot};
use qc_vm::convert::float_to_int;
use qc_vm::{Builtins, Context, RunError};
pub use settings::written;

use super::engine_vars::read_system_global_entity;
use super::parms::{
    read_parm_float, read_parm_raw, read_parm_slots, read_parm_vector, write_parm,
    write_parm_slots, write_return_float, write_return_int, write_return_vector,
};
use super::{BaseBuiltins, called_name, to_run_error};
use crate::engine_state::EngineState;
use crate::error::{BuiltinError, RuntimeError};
use crate::fte::value::Values;
use crate::fte::{Fault, FteError, Function, ProgramKind};

/// The most text `PF_VarString` joins.
const VAR_STRING: usize = 65536 + 8 - 1;

/// What a builtin leaves behind: its result is in `OFS_RETURN`.
type Outcome = Result<(), BuiltinError>;

/// The engine a program of FTEQW's calls: its builtins, and the state they share.
pub trait FteHost: Builtins {
    /// The state the builtins read and write.
    fn engine_mut(&mut self) -> &mut EngineState;

    /// `World_LinkEdict`: puts `entity` in the world where its fields say it is. A host with no
    /// world does nothing.
    ///
    /// # Errors
    ///
    /// That of a trigger's touch function.
    fn link(
        &mut self,
        _context: &mut Context<'_, '_>,
        _entity: EdictNumber,
        _triggers: Triggers,
    ) -> Result<(), RunError> {
        Ok(())
    }

    /// `World_UnlinkEdict`: takes `entity` out of the world.
    fn unlink(&mut self, _entity: EdictNumber) {}

    /// Whether `entity` is no client, or one that reads what the server sends (FTEBI-36.2).
    fn reads_messages(&self, _entity: EdictNumber) -> bool {
        true
    }
}

/// What an entity that is linked does to the triggers it is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Triggers {
    /// It touches them.
    Touched,
    /// Nothing.
    Passed,
}

/// A call of a builtin: its parameters, its result and the engine.
pub struct Call<'c, 'm, 'p> {
    /// The engine, which a builtin that runs a function of the program's gives to it.
    pub host: &'c mut dyn FteHost,
    /// The machine that waits.
    pub context: &'c mut Context<'m, 'p>,
}

impl Function {
    /// Answers a call of this function; `None` when it needs the map or a part of the engine that this
    /// crate has not.
    ///
    /// # Errors
    ///
    /// The builtin's own.
    pub fn call(
        self,
        host: &mut dyn FteHost,
        context: &mut Context<'_, '_>,
    ) -> Option<Result<(), RunError>> {
        let mut call = Call { host, context };
        let done = call
            .text(self)
            .or_else(|| call.numbers(self))
            .or_else(|| call.stores(self))
            .or_else(|| call.settings(self))
            .or_else(|| call.memory(self))
            .or_else(|| call.words(self))
            .or_else(|| call.files(self))
            .or_else(|| call.searches(self))
            .or_else(|| call.encodings(self))
            .or_else(|| call.engine_calls(self))
            .or_else(|| call.programs(self))
            .or_else(|| call.menu_calls(self))
            .or_else(|| call.entities(self))
            .or_else(|| call.entity_texts(self))
            .or_else(|| call.json(self))
            .or_else(|| call.extensions(self))
            .or_else(|| call.mvdsv(self))
            .or_else(|| call.sql(self));
        match done {
            Some(done) => Some(done.map_err(|error| to_run_error(context, error))),
            None => call
                .program_calls(self)
                .or_else(|| call.time_calls(self))
                .or_else(|| call.linking(self)),
        }
    }
}

/// `PF_Fixme` for the call of builtin `number` (FTEBI-1.5).
///
/// # Errors
///
/// Always.
pub fn fixme(
    number: u32,
    host: &mut dyn FteHost,
    context: &mut Context<'_, '_>,
) -> Result<(), RunError> {
    let done = Call { host, context }.fixme(number);
    done.map_err(|error| to_run_error(context, error))
}

impl FteHost for BaseBuiltins {
    fn engine_mut(&mut self) -> &mut EngineState {
        Self::engine_mut(self)
    }
}

impl BaseBuiltins {
    /// A call of builtin `number` of FTEQW's.
    pub(super) fn fte_call(
        &mut self,
        number: u32,
        context: &mut Context<'_, '_>,
    ) -> Result<(), RunError> {
        let function = usize::try_from(number)
            .ok()
            .and_then(|number| self.engine.fte.numbers.function(number));
        if let Some(function) = function {
            if let Some(done) = function.call(self, context) {
                return done;
            }
            // FTEBI-40.1: Hexen II's programs have their own engine's.
            let hexen2s = match context.machine_view().edicts().layout().game() {
                Game::Hexen2 => self.hexen2_builtin(number, context),
                Game::Quake | Game::QuakeWorld => None,
            };
            if let Some(done) = hexen2s {
                return done.map_err(|error| to_run_error(context, error));
            }
            if let Some(number) = function.id_number() {
                return self
                    .shared_builtin(number, context)
                    .map_err(|error| to_run_error(context, error));
            }
        }
        fixme(number, self, context)
    }
}

impl Call<'_, '_, '_> {
    /// The state the builtins share.
    pub fn engine(&mut self) -> &mut EngineState {
        self.host.engine_mut()
    }

    /// `prinst->callargc`: how many parameters the program gave.
    #[must_use]
    pub fn argc(&self) -> u16 {
        u16::try_from(self.context.machine_view().argc()).unwrap_or(u16::MAX)
    }

    /// `G_FLOAT` of parameter `n`.
    ///
    /// # Errors
    ///
    /// When the program's globals end before it.
    pub fn float(&mut self, n: u16) -> Result<f32, BuiltinError> {
        read_parm_float(self.context, n)
    }

    /// A float parameter that C stores in an `int`.
    ///
    /// # Errors
    ///
    /// As [`Self::float`].
    pub fn whole(&mut self, n: u16) -> Result<i32, BuiltinError> {
        Ok(float_to_int(self.float(n)?))
    }

    /// As [`Self::whole`], or `without` when the program gave fewer parameters.
    ///
    /// # Errors
    ///
    /// As [`Self::float`].
    pub fn whole_or(&mut self, n: u16, without: i32) -> Result<i32, BuiltinError> {
        if self.argc() > n {
            self.whole(n)
        } else {
            Ok(without)
        }
    }

    /// `G_INT` of parameter `n`.
    ///
    /// # Errors
    ///
    /// As [`Self::float`].
    pub fn int(&mut self, n: u16) -> Result<i32, BuiltinError> {
        read_parm_raw(self.context, n)
    }

    /// The 64 bits of parameter `n`, a `double` or an int of that size.
    ///
    /// # Errors
    ///
    /// As [`Self::float`].
    pub fn wide(&mut self, n: u16) -> Result<u64, BuiltinError> {
        let [low, high, _] = self.parm_slots(n)?.map(Slot::bits);
        Ok(u64::from(high) << u32::BITS | u64::from(low))
    }

    /// `G_VECTOR` of parameter `n`.
    ///
    /// # Errors
    ///
    /// As [`Self::float`].
    pub fn vector(&mut self, n: u16) -> Result<[f32; 3], BuiltinError> {
        read_parm_vector(self.context, n)
    }

    /// `G_EDICT` of parameter `n`: the world, with a message, for a number that no entity can
    /// have.
    ///
    /// # Errors
    ///
    /// As [`Self::float`].
    pub fn edict(&mut self, n: u16) -> Result<EdictNumber, BuiltinError> {
        let value = self.int(n)?;
        Ok(self.entity_of(value))
    }

    /// `PROG_TO_EDICT`: the entity that the value `value` names.
    pub fn entity_of(&mut self, value: i32) -> EdictNumber {
        let edicts = self.context.machine_view().edicts();
        if let Some(entity) = edicts.edict_number(EntityRef::from_bits(value)) {
            return entity;
        }
        self.print(format!("Bad entity index {value}\n").as_bytes());
        EdictNumber::WORLD
    }

    /// The entity that `self` names.
    pub fn self_entity(&mut self) -> EdictNumber {
        let value = read_system_global_entity(self.context, SysGlobal::SelfEntity);
        self.entity_of(value.unwrap_or(0))
    }

    /// `PR_StringToNative`: the text of the string `value`, empty and with a warning for a value
    /// that names none (FTEVM-5.2).
    pub fn text_of(&mut self, value: i32) -> Vec<u8> {
        self.values().text_of(value)
    }

    /// The values of the program as texts.
    pub(super) fn values(&mut self) -> Values<'_, '_> {
        let (machine, progs) = self.context.program();
        Values {
            machine,
            progs,
            engine: self.host.engine_mut(),
        }
    }

    /// `PR_GetStringOfs`: the text of parameter `n`.
    ///
    /// # Errors
    ///
    /// As [`Self::float`].
    pub fn string(&mut self, n: u16) -> Result<Vec<u8>, BuiltinError> {
        let value = self.int(n)?;
        Ok(self.text_of(value))
    }

    /// `PF_VarString`: the text of the parameters from `first` on, joined (FTEBI-3.1).
    ///
    /// # Errors
    ///
    /// As [`Self::float`].
    pub fn var_string(&mut self, first: u16) -> Result<Vec<u8>, BuiltinError> {
        let argc = self.argc();
        if argc.checked_sub(first) == Some(1) {
            return self.string(first);
        }
        let mut text = Vec::new();
        for n in first..argc {
            text.extend(self.string(n)?);
        }
        text.truncate(VAR_STRING);
        Ok(text)
    }

    /// Writes the first slot of parameter `n`.
    ///
    /// # Errors
    ///
    /// As [`Self::float`].
    pub fn set_parm(&mut self, n: u16, value: Slot) -> Outcome {
        write_parm(self.context, n, value)
    }

    /// The three slots of parameter `n`.
    pub(super) fn parm_slots(
        &mut self,
        n: u16,
    ) -> Result<[Slot; PROGS_VECTOR_SLOTS], BuiltinError> {
        read_parm_slots(self.context, n)
    }

    /// Writes the three slots of parameter `n`.
    ///
    /// # Errors
    ///
    /// As [`Self::float`].
    pub fn set_parm_slots(&mut self, n: u16, slots: [Slot; PROGS_VECTOR_SLOTS]) -> Outcome {
        write_parm_slots(self.context, n, slots)
    }

    /// `G_FLOAT(OFS_RETURN) = value`.
    ///
    /// # Errors
    ///
    /// When the program has no global to return in.
    pub fn return_float(&mut self, value: f32) -> Outcome {
        write_return_float(self.context, value)
    }

    /// `G_INT(OFS_RETURN) = value`.
    ///
    /// # Errors
    ///
    /// As [`Self::return_float`].
    pub fn return_int(&mut self, value: i32) -> Outcome {
        write_return_int(self.context, value)
    }

    /// A vector in the three slots from `OFS_RETURN`.
    ///
    /// # Errors
    ///
    /// As [`Self::return_float`].
    pub fn return_vector(&mut self, value: [f32; 3]) -> Outcome {
        write_return_vector(self.context, value)
    }

    /// The three slots from `OFS_RETURN`.
    ///
    /// # Errors
    ///
    /// As [`Self::return_float`].
    pub fn return_slots(&mut self, slots: [Slot; PROGS_VECTOR_SLOTS]) -> Outcome {
        self.context
            .machine()
            .set_global3(i32::from(PROGS_OFS_RETURN), slots)
            .map_err(|_| BuiltinError::from(RuntimeError::ReturnOutOfRange))
    }

    /// `RETURN_TSTRING`: a new temporary string.
    ///
    /// # Errors
    ///
    /// As [`Self::return_float`].
    pub fn return_string(&mut self, text: Vec<u8>) -> Outcome {
        let value = self.engine().strings.set_temp(text);
        self.return_int(value)
    }

    /// The value of a setting, 0 when there is none.
    pub fn setting(&mut self, name: &str) -> f32 {
        self.engine().cvars.value(name).unwrap_or(0.0)
    }

    /// `Con_Printf`, which prints no more than a line of its buffer (FTEBI-2.6).
    pub fn print(&mut self, text: &[u8]) {
        self.engine().fte.print(text);
    }

    /// `PR_RunWarning`: prints a message.
    pub fn warn(&mut self, message: &str) {
        self.print(message.as_bytes());
    }

    /// `Con_DPrintf`: printed for a developer (FTEBI-2.5).
    pub fn developer_print(&mut self, text: &[u8]) {
        if float_to_int(self.setting("developer")) != 0 {
            self.print(text);
        }
    }

    /// `PR_BIError`: ends the server, or for a developer is a warning and the call returns 0
    /// (FTEBI-2.4).
    ///
    /// # Errors
    ///
    /// `error`, but for a developer.
    pub fn fault(&mut self, error: FteError) -> Outcome {
        if self.setting("developer") == 0.0 {
            return Err(BuiltinError::Fte(Fault::Abort(error)));
        }
        self.print(format!("^&C0{error}\n").as_bytes());
        self.return_slots([Slot::ZERO; PROGS_VECTOR_SLOTS])
    }

    /// `error` as the program's, with the functions that run.
    #[must_use]
    pub fn run_error(&self, error: BuiltinError) -> RunError {
        to_run_error(self.context, error)
    }

    /// `PF_Fixme`: the call of builtin `number`, which the program's kind does not have
    /// (FTEBI-1.5).
    ///
    /// # Errors
    ///
    /// Always, with FTE's message.
    pub fn fixme(&mut self, number: u32) -> Outcome {
        let function = called_name(self.context);
        let numbers = &self.engine().fte.numbers;
        let kind = numbers.kind();
        match kind {
            ProgramKind::Server(_) => {}
            ProgramKind::Client | ProgramKind::Menu => {
                self.print(b"\n");
                return Err(BuiltinError::Fte(Fault::Run(FteError::NotImplemented {
                    number,
                    function,
                    kind,
                })));
            }
        }
        let listed = usize::try_from(number).map(|n| numbers.listed(n).collect::<Vec<_>>());
        let mut text = String::new();
        if let Ok([_, ..]) = listed.as_deref() {
            text = format!(
                "\nMod forgot to ensure support for builtin {number}:{function}\n\
                 Please consult the extensionlist_ssqc command.\nPossible builtins:\n"
            );
        }
        for name in listed.unwrap_or_default() {
            text.push_str(name);
            text.push('\n');
        }
        text.push('\n');
        self.print(text.as_bytes());
        Err(BuiltinError::Fte(Fault::Run(FteError::NotImplemented {
            number,
            function,
            kind,
        })))
    }

    /// `PF_NoCSQC`: the call of builtin `number`, which only a server answers (CSM-10.3).
    ///
    /// # Errors
    ///
    /// Always, with FTE's message.
    pub fn makes_no_sense(&mut self, number: u32) -> Outcome {
        let function = called_name(self.context);
        self.print(b"\n");
        Err(BuiltinError::Fte(Fault::Run(FteError::NoSense {
            number,
            function,
        })))
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_checkextension, PF_checkbuiltin, PF_builtinsupported

//! The builtins that say what the engine has (FTEBI-36).

use super::{Call, HostCall, Outcome};
use crate::dispatch::parms::{PARM0, PARM1, PARM2};
use crate::engine_state::Access;
use crate::error::BuiltinError;
use crate::fte::Function;
use crate::fte::extensions::{Extension, Logic, Needs, Taken};

impl HostCall<'_, '_, '_> {
    /// `checkextension`, which asks the host about a client.
    pub(super) fn checkextension(&mut self) -> Outcome {
        let name = self.call().string(PARM0)?;
        let has = match Extension::named(&name) {
            Some(extension) => {
                self.meets(extension.needs)? && self.call().enables(extension, &name)
            }
            None => false,
        };
        self.call().return_float(f32::from(u8::from(has)))
    }

    /// Whether the program has what an extension needs (FTEBI-36.2).
    fn meets(&mut self, needs: Needs) -> Result<bool, BuiltinError> {
        Ok(match needs {
            Needs::Nothing => true,
            Needs::Original => match self.call().engine.fte.logic {
                Logic::Original => true,
                Logic::Rerelease => false,
            },
            Needs::Client => self.is_for_reader()?,
            Needs::Setting(setting) => self.call().setting(setting) != 0 && self.is_for_reader()?,
        })
    }

    /// Whether the client in parameter 1 reads what the server sends. Without one, any may.
    fn is_for_reader(&mut self) -> Result<bool, BuiltinError> {
        let mut call = self.call();
        if call.argc() != PARM2 {
            return Ok(true);
        }
        let client = call.edict(PARM1)?;
        let is_client = call.context.machine_view().edicts().is_client(client);
        Ok(!is_client || self.host.reads_messages(client))
    }
}

impl Call<'_, '_, '_> {
    /// Answers the functions of this module that need no client.
    pub(super) fn extensions(&mut self, function: Function) -> Option<Outcome> {
        Some(match function {
            Function::Checkbuiltin => self.checkbuiltin(),
            Function::Builtinsupported => self.builtinsupported(),
            _ => return None,
        })
    }

    /// Gives the builtins of `extension`, which the program calls `name`, their numbers. Whether
    /// the program has them all, and no setting says no (FTEBI-36.3, FTEBI-36.4).
    fn enables(&mut self, extension: &Extension, name: &[u8]) -> bool {
        let setting = extension.setting();
        let cvars = &mut self.engine.cvars;
        if cvars.create_for_game(&setting, "1", Access::Private) {
            cvars.save(&setting);
        }
        // An empty one that the engine did not make says nothing.
        let says_nothing = cvars
            .setting(&setting)
            .is_some_and(|setting| setting.text().is_empty() && !setting.is_engines());
        if self.setting(&setting) == 0 && !says_nothing {
            return false;
        }
        let taken = Taken::of(&self.engine.cvars);
        for builtin in extension.builtins {
            let numbers = self.engine.fte_numbers.as_mut();
            if numbers.is_none_or(|numbers| numbers.enable_extension(builtin, taken) == 0) {
                let message = [
                    b"Failed to initialise builtin \"",
                    builtin.as_bytes(),
                    b"\" for extension \"",
                    name,
                    b"\"\n",
                ];
                self.engine.print(message.concat());
                return false;
            }
        }
        self.engine
            .print_for_developer([b"Extension ", name, b" is supported\n"].concat());
        true
    }

    /// `checkbuiltin`: whether the function in parameter 0 is a builtin that the engine has.
    fn checkbuiltin(&mut self) -> Outcome {
        let function = self.int(PARM0)?;
        let machine = self.context.machine_view();
        let number = machine.builtin_of(self.context.progs(), function);
        let numbers = self.engine.fte_numbers.as_ref();
        let has = number
            .zip(numbers)
            .is_some_and(|(number, numbers)| numbers.has(number));
        self.return_float(f32::from(u8::from(has)))
    }

    /// `builtin_find` and `map_builtin`: gives the builtin that parameter 0 names a number.
    fn builtinsupported(&mut self) -> Outcome {
        let name = self.string(PARM0)?;
        let number = self.whole_or(PARM1, 0)?;
        let taken = Taken::of(&self.engine.cvars);
        let numbers = self.engine.fte_numbers.as_mut();
        let is_enabled = numbers.is_some_and(|numbers| numbers.enable_at(&name, number, taken));
        self.return_float(f32::from(u8::from(is_enabled)))
    }
}

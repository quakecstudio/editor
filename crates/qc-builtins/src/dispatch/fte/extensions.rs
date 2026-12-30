// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_checkextension, PF_checkbuiltin, PF_builtinsupported, PF_Ignore

//! The builtins that say what the engine has (FTEBI-36).

use qc_types::Slot;
use qc_vm::convert::float_to_int;

use super::{Call, Outcome};
use crate::engine_state::{Asked, Maker, Registered};
use crate::error::BuiltinError;
use crate::fte::extensions::{Extension, Logic, Needs, Taken};
use crate::fte::{Function, ProgramKind};

const PARM0: u16 = 0;

impl Call<'_, '_, '_> {
    /// Answers the functions of this module.
    pub(super) fn extensions(&mut self, function: Function) -> Option<Outcome> {
        Some(match function {
            Function::Checkextension => self.checkextension(),
            Function::Checkbuiltin => self.checkbuiltin(),
            Function::Builtinsupported => self.builtinsupported(),
            // FTEBI-36.6: builtins that FTE knows and does nothing for.
            Function::Ignore => self.return_int(0),
            _ => return None,
        })
    }

    /// `pr_overridebuiltins`.
    pub(super) fn taken(&mut self) -> Taken {
        if self.setting("pr_overridebuiltins") == 0.0 {
            Taken::Kept
        } else {
            Taken::Replaced
        }
    }

    fn checkextension(&mut self) -> Outcome {
        let name = self.string(PARM0)?;
        let has = match self.engine().fte.numbers.kind() {
            ProgramKind::Server(_) => self.has_extension(&name)?,
            ProgramKind::Client | ProgramKind::Menu => self.client_has(&name),
        };
        self.return_float(f32::from(u8::from(has)))
    }

    /// Whether a client's program has the extension `name`, all of whose builtins the client must
    /// have (CSM-10.6).
    fn client_has(&mut self, name: &[u8]) -> bool {
        // A client's engine compares the letters' case too.
        let named = Extension::named(name);
        let Some(extension) = named.filter(|named| named.name.as_bytes() == name) else {
            return false;
        };
        match extension.needs {
            Needs::Nothing => {
                let numbers = &self.engine().fte.numbers;
                !extension.builtins.iter().any(|name| numbers.lacks(name))
            }
            Needs::Original | Needs::Client => true,
            Needs::Setting(setting) => float_to_int(self.setting(setting)) != 0,
        }
    }

    /// Whether the client in parameter 1, if there is one, reads what the server sends.
    fn is_for_reader(&mut self) -> Result<bool, BuiltinError> {
        Ok(self.argc() != 2 || {
            let client = self.edict(1)?;
            self.host.reads_messages(client)
        })
    }

    /// Whether the program has the extension `name`, whose builtins then get their numbers.
    fn has_extension(&mut self, name: &[u8]) -> Result<bool, BuiltinError> {
        let Some(extension) = Extension::named(name) else {
            return Ok(false);
        };
        let is_met = match extension.needs {
            Needs::Nothing => true,
            Needs::Original => match self.engine().fte.logic {
                Logic::Original => true,
                Logic::Rerelease => false,
            },
            Needs::Client => self.is_for_reader()?,
            Needs::Setting(setting) => {
                float_to_int(self.setting(setting)) != 0 && self.is_for_reader()?
            }
        };
        if !is_met {
            return Ok(false);
        }
        let setting = extension.setting();
        let cvars = &mut self.engine().cvars;
        if cvars.setting(&setting).is_none() {
            let asked = Asked {
                saved: true,
                private: true,
            };
            cvars.make(&setting, "1", Maker::Program(Registered::Asked(asked)));
        }
        // One that a program made by its use of the name says nothing while it is empty.
        let made_by_use = cvars.setting(&setting).is_some_and(|setting| {
            setting.text().is_empty() && setting.maker() == Maker::Program(Registered::ByUse)
        });
        if float_to_int(self.setting(&setting)) == 0 && !made_by_use {
            return Ok(false);
        }
        let taken = self.taken();
        for builtin in extension.builtins {
            if self
                .engine()
                .fte
                .numbers
                .enable(builtin, None, taken)
                .is_none()
            {
                self.print(
                    &[
                        b"Failed to initialise builtin \"",
                        builtin.as_bytes(),
                        b"\" for extension \"",
                        name,
                        b"\"\n",
                    ]
                    .concat(),
                );
                return Ok(false);
            }
        }
        self.developer_print(&[b"Extension ", name, b" is supported\n"].concat());
        Ok(true)
    }

    /// `PF_checkbuiltin`: whether the function that parameter 0 names is a builtin the engine has.
    fn checkbuiltin(&mut self) -> Outcome {
        let function = self.int(PARM0)?;
        let (machine, progs) = self.context.program();
        let number = machine.builtin_of(progs, function);
        let answers = number
            .and_then(|number| usize::try_from(number).ok())
            .and_then(|number| self.engine().fte.numbers.function(number));
        let has = answers
            .is_some_and(|function| !matches!(function, Function::Ignore | Function::NoCSQC));
        self.return_float(f32::from(u8::from(has)))
    }

    /// `PF_builtinsupported`: gives the builtin that parameter 0 names a number.
    fn builtinsupported(&mut self) -> Outcome {
        let name = String::from_utf8_lossy(&self.string(PARM0)?).into_owned();
        let number = usize::try_from(self.whole_or(1, 0)?).unwrap_or(0);
        let taken = self.taken();
        let asked = (number != 0).then_some(number);
        let enabled = self.engine().fte.numbers.enable(&name, asked, taken);
        self.return_slots([
            Slot::from_f32(f32::from(u8::from(enabled.is_some()))),
            Slot::ZERO,
            Slot::ZERO,
        ])
    }
}

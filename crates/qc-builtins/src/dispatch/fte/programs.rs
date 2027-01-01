// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_externrefcall, PF_externset, PF_externvalue, PF_externcall, PF_setwatchpoint, PF_isfunction, PF_callfunction
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/initlib.c, PR_FindFunc, PR_FindGlobal
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_edict.c, ED_FindTypeGlobalFromProgs16
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_exec.c, PR_SetWatchPoint, PR_ExecuteCode

//! The builtins that run the program's own functions, and that read and write its globals by name
//! (FTEBI-19). A program that runs on its own is the first one of its machine.

use qc_progs::Def;
use qc_types::{PROGS_VECTOR_SLOTS, Slot};
use qc_vm::{WatchChange, WatchType, WatchedBy};

use super::{Call, HostCall, Outcome};
use crate::dispatch::parms::{PARM0, PARM1, PARM2, PARM5};
use crate::error::BuiltinError;
use crate::fte::value::{FteType, Value, Values};
use crate::fte::{FteError, Function};

/// `PR_CURRENT`: the program that runs, which is the first one in a builtin (FTEVM-24.6).
const CURRENT_PROGRAM: i32 = -1;
/// `PR_ANY`: the first of the programs that has the name.
pub(super) const ANY_PROGRAM: i32 = -2;
/// The parameters of `externcall` and `externrefcall` that are not the function's.
const EXTERN_PARMS: u16 = 2;

impl Call<'_, '_, '_> {
    /// Answers the functions of this module that run no function of the program's.
    pub(super) fn programs(&mut self, function: Function) -> Option<Outcome> {
        Some(match function {
            Function::Isfunction => self.isfunction(),
            Function::Externset => self.externset(),
            Function::Externvalue => self.externvalue(),
            Function::Setwatchpoint => self.setwatchpoint(),
            _ => return None,
        })
    }

    /// `PR_FindFunc`: what the program calls to run the function `name` of program `program`
    /// (FTEBI-19.1). The global of that name may hold another function by now.
    pub(super) fn function_of(&mut self, program: i32, name: &[u8]) -> Option<i32> {
        let found = self.values().function_named(program, name)?;
        let progs = self.context.progs();
        let mut defs = progs.global_defs().iter();
        let held = defs.find(|def| {
            FteType::of(*def) == FteType::Function && progs.string(def.s_name) == Some(name)
        });
        let held = held.and_then(|def| i32::try_from(def.ofs).ok());
        let held = held.and_then(|slot| self.context.machine_view().global(slot).ok());
        // A global that holds none counts as no function.
        Some(held.map_or(found, Slot::as_i32)).filter(|function| *function != 0)
    }

    /// `PR_FindGlobal`: the global `name` of program `program` (FTEBI-19.2).
    fn global_of(&self, program: i32, name: &[u8]) -> Option<Def> {
        match program {
            ANY_PROGRAM | CURRENT_PROGRAM | 0 => self.context.progs().ed_find_global(name),
            _ => None,
        }
    }

    fn isfunction(&mut self) -> Outcome {
        let name = self.string(PARM0)?;
        let is_one = self.function_of(ANY_PROGRAM, &name).is_some();
        self.return_float(f32::from(u8::from(is_one)))
    }

    /// Moves each parameter from `by` on that many places down, as far as parameter `last`.
    fn move_parms(&mut self, by: u16, last: u16) -> Outcome {
        for to in PARM0..=last {
            let slots = self.parm_slots(to.saturating_add(by))?;
            self.set_parm_slots(to, slots)?;
        }
        Ok(())
    }

    /// The function that `externcall` names, with its parameters where it reads them (FTEBI-19.4).
    fn find_extern(&mut self) -> Result<Option<i32>, BuiltinError> {
        let program = self.whole(PARM0)?;
        let named = self.int(PARM1)?;
        let name = self.text_of(named);
        if let Some(function) = self.function_of(program, &name) {
            self.move_parms(EXTERN_PARMS, PARM5.saturating_sub(1))?;
            return Ok(Some(function));
        }
        let Some(function) = self.function_of(program, b"MissingFunc") else {
            let name = String::from_utf8_lossy(&name).into_owned();
            self.refuse(FteError::NoFunction(name))?;
            return Ok(None);
        };
        self.move_parms(1, PARM5)?;
        self.set_parm(PARM0, Slot::from_i32(named))?;
        Ok(Some(function))
    }

    fn externset(&mut self) -> Outcome {
        let program = self.whole(PARM0)?;
        let value = self.parm_slots(PARM1)?;
        let name = self.var_string(PARM2)?;
        let Some(def) = self.global_of(program, &name) else {
            return Ok(());
        };
        let count = FteType::of(def).slots();
        for (slot, value) in (0..).zip(value).take(count) {
            let slot = i32::try_from(def.ofs).unwrap_or(-1).wrapping_add(slot);
            // The loader checks where a global is.
            let _written = self.context.machine().set_global(slot, value);
        }
        Ok(())
    }

    fn externvalue(&mut self) -> Outcome {
        let program = self.whole(PARM0)?;
        let name = self.var_string(PARM1)?;
        if let Some(name) = name.strip_prefix(b"&") {
            let def = self.global_of(program, name);
            let machine = self.context.machine_view();
            let address = def.and_then(|def| machine.global_address(def));
            let address = Slot::from_bits(address.unwrap_or(0));
            return self.return_slots([address, Slot::ZERO, Slot::ZERO]);
        }
        if let Some(def) = self.global_of(program, &name) {
            let mut slots = [Slot::ZERO; PROGS_VECTOR_SLOTS];
            for (slot, value) in (def.ofs..).zip(&mut slots) {
                let slot = i32::try_from(slot).unwrap_or(-1);
                *value = self
                    .context
                    .machine_view()
                    .global(slot)
                    .unwrap_or(Slot::ZERO);
            }
            return self.return_slots(slots);
        }
        let function = Slot::from_i32(self.function_of(program, &name).unwrap_or(0));
        self.return_slots([function, Slot::ZERO, Slot::ZERO])
    }

    fn setwatchpoint(&mut self) -> Outcome {
        let name = self.string(PARM0)?;
        let etype = self.whole(PARM1)?;
        let address = self.int(PARM2)?.cast_unsigned();
        let etype = u16::try_from(etype).map_or(FteType::Integer, FteType::from_number);
        let (is, called) = match etype {
            FteType::Float => (WatchType::Float, "float"),
            FteType::String => (WatchType::String, "string"),
            _ => (WatchType::Integer, "int"),
        };
        if self.context.machine().watch(name, is, address) {
            self.engine.print_for_developer(b"Watchpoint set\n");
        } else {
            let zero = if address == 0 { "" } else { "0x" };
            self.engine.print(format!(
                "Unable to evaluate watch term \"*({called}*){zero}{address:x}\"\n"
            ));
            self.engine.print("Watchpoint failure\n");
        }
        Ok(())
    }
}

impl HostCall<'_, '_, '_> {
    /// Answers the functions that run one of the program's.
    pub(super) fn programs(&mut self, function: Function) -> Option<Outcome> {
        Some(match function {
            Function::Callfunction => self.callfunction(),
            Function::Externcall => self.externcall(),
            Function::Externrefcall => self.externrefcall(),
            Function::Calltimeofday => self.calltimeofday(),
            _ => return None,
        })
    }

    /// Runs the program's function `function`.
    pub(super) fn run(&mut self, function: i32) -> Outcome {
        Ok(self.context.execute_program(self.host, function)?)
    }

    /// `callfunction` (FTEBI-14.3).
    fn callfunction(&mut self) -> Outcome {
        let mut call = self.call();
        let Some(last) = call.argc().checked_sub(1) else {
            return call.refuse(FteError::Refused(
                "callfunction needs at least one argument\n",
            ));
        };
        let name = call.string(last)?;
        call.context.machine().set_argc(usize::from(last));
        match call.function_of(ANY_PROGRAM, &name) {
            Some(function) => self.run(function),
            None => Ok(()),
        }
    }

    /// `externcall` (FTEBI-19.4).
    fn externcall(&mut self) -> Outcome {
        match self.call().find_extern()? {
            Some(function) => self.run(function),
            None => Ok(()),
        }
    }

    /// `externrefcall` (FTEBI-19.4).
    fn externrefcall(&mut self) -> Outcome {
        let mut call = self.call();
        let function = call.int(PARM1)?;
        call.move_parms(EXTERN_PARMS, PARM5.saturating_sub(1))?;
        self.run(function)
    }
}

impl Values<'_, '_> {
    /// Says on the console that the watched word has changed (FTEVM-22.2).
    pub(crate) fn print_change(&mut self, change: &WatchChange) {
        let WatchChange {
            name,
            is,
            from,
            to,
            by,
        } = change;
        let (start, end) = match by {
            WatchedBy::Function(function) => (format!("^b^3Watch point hit in {function}, \""), ""),
            WatchedBy::Engine => ("Watch point \"".to_owned(), " by engine"),
        };
        let etype = match is {
            WatchType::Float => FteType::Float,
            WatchType::String => FteType::String,
            WatchType::Integer => FteType::Integer,
        };
        let mut text = [start.as_bytes(), name, b"\""].concat();
        let to = self.shown(etype, Value::new(&[*to]));
        match (is, by) {
            (WatchType::String, WatchedBy::Function(_)) => {
                text.extend([b" changed, now set to ", &*to].concat());
            }
            (WatchType::String, WatchedBy::Engine) => {
                text.extend([b" set by engine to ", &*to].concat());
            }
            (WatchType::Float | WatchType::Integer, _) => {
                let from = self.shown(etype, Value::new(&[*from]));
                text.extend([b" changed", end.as_bytes(), b" from ", &from, b" to ", &to].concat());
            }
        }
        text.extend(b".\n");
        self.engine.print(text);
    }
}

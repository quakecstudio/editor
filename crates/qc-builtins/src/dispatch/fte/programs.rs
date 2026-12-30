// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_Abort, PF_Sleep, PF_Fork, PF_externrefcall, PF_externset, PF_externvalue, PF_externcall, PF_setwatchpoint, PF_isfunction, PF_callfunction
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/initlib.c, PR_FindFunc, PR_FindGlobal
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_edict.c, ED_FindFunction
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_exec.c, PR_SetWatchPoint, PR_ExecuteCode

//! The builtins that run the program's own functions, stop them, and read and write its globals
//! by name (FTEBI-18, FTEBI-19).

use qc_edict::system::SysGlobal;
use qc_progs::Def;
use qc_types::{PROGS_VECTOR_SLOTS, Slot};
use qc_vm::{FTE_MAX_PROGS, InProgram, ProgramNumber, RunError, WatchChange, WatchType, WatchedBy};

use super::{Call, Outcome};
use crate::dispatch::engine_vars::read_system_global;
use crate::dispatch::parms::{PARM0, PARM1, PARM2, PARM5};
use crate::error::BuiltinError;
use crate::fte::threads::{Held, Waiting};
use crate::fte::value::{FteType, Value, Values};
use crate::fte::{FteError, Function};
use crate::userinfo::atoi;

/// `PR_CURRENT`: the program that runs, which is the first one in a builtin (FTEVM-24.6).
const CURRENT_PROGRAM: i32 = -1;
/// `PR_ANY`: the first of the programs that has the name.
const ANY_PROGRAM: i32 = -2;
/// `PR_ANYBACK`: the last of them.
const ANY_BACK: i32 = -3;
/// The parameters of `externcall` and `externrefcall` that are not the function's.
const EXTERN_PARMS: u16 = 2;

impl Call<'_, '_, '_> {
    /// Answers the functions of this module that run nothing of the program's.
    pub(super) fn programs(&mut self, function: Function) -> Option<Outcome> {
        Some(match function {
            Function::Isfunction => self.isfunction(),
            Function::Abort => {
                self.abort();
                Ok(())
            }
            Function::Sleep => self.sleep(),
            Function::Fork => self.fork(),
            Function::Externset => self.externset(),
            Function::Externvalue => self.externvalue(),
            Function::Setwatchpoint => self.setwatchpoint(),
            _ => return None,
        })
    }

    /// Answers the functions of this module that run one of the program's.
    pub(super) fn program_calls(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::Callfunction => self.callfunction(),
            Function::Externcall => self.externcall(),
            Function::Externrefcall => self.externrefcall(),
            _ => return None,
        })
    }

    pub(super) fn abort(&mut self) {
        let (machine, progs) = self.context.program();
        machine.abort(progs);
    }

    /// `PR_CreateThread`: the functions that run now go on in `delay` seconds.
    fn wait(&mut self, delay: f32) {
        let time = read_system_global(self.context, SysGlobal::Time).unwrap_or(Slot::ZERO);
        let number = self.self_entity();
        let edicts = self.context.machine_view().edicts();
        let entity = Held::new(number, &self.host.engine_mut().fte.versions, edicts);
        let (machine, progs) = self.context.program();
        let thread = machine.fork(progs);
        self.engine().fte.threads.add(Waiting {
            at: time.as_f32() + delay,
            entity,
            thread,
        });
    }

    fn sleep(&mut self) -> Outcome {
        let delay = self.float(PARM0)?;
        self.wait(delay);
        self.abort();
        Ok(())
    }

    fn fork(&mut self) -> Outcome {
        let delay = if self.argc() > 0 {
            self.float(PARM0)?
        } else {
            0.0
        };
        self.wait(delay);
        self.return_float(0.0)
    }

    /// `PR_FindFunc`: what the program calls to run the function `name` of program `program`
    /// (FTEBI-19.1). The global of that name may hold another function by now.
    pub(super) fn function_of(&mut self, program: i32, name: &[u8]) -> Option<i32> {
        let mut parts = name.splitn(2, |byte| *byte == b':');
        let (program, name) = match (parts.next(), parts.next(), program) {
            (Some(number), Some(name), _) => (Err(atoi(number)), name),
            (_, _, ANY_PROGRAM) => (Ok(InProgram::First), name),
            (_, _, ANY_BACK) => (Ok(InProgram::Last), name),
            // The first program is the current one in a builtin (FTEVM-24.6).
            (_, _, number) => (Err(number.max(0)), name),
        };
        let within = program.or_else(|number| {
            if usize::try_from(number).map_or(true, |number| number > FTE_MAX_PROGS) {
                self.warn(&format!("Progsnum {number} out of bounds\n"));
            }
            ProgramNumber::new(number).map(InProgram::Number).ok_or(())
        });
        let within = within.ok()?;
        let progs = self.context.progs();
        self.context
            .machine_view()
            .find_function(progs, name, within)
    }

    /// The function `name` of any program.
    pub(super) fn function_named(&mut self, name: &[u8]) -> Option<i32> {
        self.function_of(ANY_PROGRAM, name)
    }

    /// `PR_FindGlobal`: the global `name` of program `program` (FTEBI-19.2).
    fn global_of(&mut self, program: i32, name: &[u8]) -> Option<Def> {
        let within = match program {
            ANY_PROGRAM => InProgram::First,
            CURRENT_PROGRAM => InProgram::Number(ProgramNumber::FIRST),
            _ => InProgram::Number(ProgramNumber::new(program)?),
        };
        let progs = self.context.progs();
        self.context.machine_view().find_global(progs, name, within)
    }

    fn isfunction(&mut self) -> Outcome {
        let name = self.string(PARM0)?;
        let is_one = self.function_named(&name).is_some();
        self.return_float(f32::from(u8::from(is_one)))
    }

    /// Runs the program's function `function`.
    pub(super) fn run(&mut self, function: i32) -> Result<(), RunError> {
        self.context.execute_program(self.host, function)
    }

    fn callfunction(&mut self) -> Result<(), RunError> {
        let Some(last) = self.argc().checked_sub(1) else {
            let done = self.fault(FteError::Refused(
                "callfunction needs at least one argument\n",
            ));
            return self.ended(done);
        };
        let name = self.string(last);
        let name = self.ended(name)?;
        self.context.machine().set_argc(usize::from(last));
        match self.function_named(&name) {
            Some(function) => self.run(function),
            None => Ok(()),
        }
    }

    /// Moves each parameter from `by` on that many places down, as far as parameter `last`.
    fn move_parms(&mut self, by: u16, last: u16) -> Outcome {
        for to in PARM0..=last {
            let slots = self.parm_slots(to.saturating_add(by))?;
            self.set_parm_slots(to, slots)?;
        }
        Ok(())
    }

    fn externcall(&mut self) -> Result<(), RunError> {
        let found = self.find_extern();
        match self.ended(found)? {
            Some(function) => self.run(function),
            None => Ok(()),
        }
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
            self.fault(FteError::NoFunction(name))?;
            return Ok(None);
        };
        self.move_parms(1, PARM5)?;
        self.set_parm(PARM0, Slot::from_i32(named))?;
        Ok(Some(function))
    }

    fn externrefcall(&mut self) -> Result<(), RunError> {
        let function = self.int(PARM1);
        let function = self.ended(function)?;
        let moved = self.move_parms(EXTERN_PARMS, PARM5.saturating_sub(1));
        self.ended(moved)?;
        self.run(function)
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
            self.developer_print(b"Watchpoint set\n");
        } else {
            let zero = if address == 0 { "" } else { "0x" };
            self.warn(&format!(
                "Unable to evaluate watch term \"*({called}*){zero}{address:x}\"\n"
            ));
            self.warn("Watchpoint failure\n");
        }
        Ok(())
    }
}

impl Values<'_, '_> {
    /// Says on the console that the watched word has changed (FTEVM-22.2).
    pub fn print_change(&mut self, change: &WatchChange) {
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
        self.engine.fte.print(&text);
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_exec.c, PR_ExecuteCode16, PR_ExecuteCode32, PR_EnterFunction, PR_LeaveFunction, PR_ExecuteProgram, RUNAWAYCHECK

//! Starting a run, calling and returning (FTEVM-15).

use qc_edict::FTE_LOCALSTACK_SIZE;
use qc_progs::{CallPassing, Function, Op, Progs};
use qc_types::{PROGS_OFS_PARM0, PROGS_OFS_RETURN, PROGS_PARM_SLOTS, Slot};

use super::fault::FteFault;
use super::operand::GlobalSlot;
use super::program::FteStatement;
use super::programs::ProgramNumber;
use super::switch::Switch;
use super::{Caller, FteRun, FteState};
use crate::error::{Divergence, ErrorKind, RunError};
use crate::exec::Context;
use crate::machine::{Frame, Machine};
use crate::ops::Control;

/// `MAX_STACK_DEPTH`, "insanely high value requried for xonotic." (FTEVM-15.5).
const FTE_MAX_STACK_DEPTH: usize = 1024;

impl Machine {
    /// Function `function`, with the number its name was given for a builtin (FTEVM-15.8).
    pub(super) fn fte_function(&self, progs: &Progs<'_>, function: i32) -> Option<Function> {
        let mut callee = self.function(progs, function)?;
        if callee.first_statement == 0
            && let Some(fte) = &self.fte
            && let Some(number) = fte.named.get(&function)
        {
            callee.first_statement = number.cast_signed().wrapping_neg();
        }
        Some(callee)
    }
}

impl FteRun<'_, '_> {
    /// `PR_ExecuteProgram` up to its loop (FTEVM-15.1): enters function `function`. Gives whether
    /// there are statements to run: a builtin has run already, and no function is only a message.
    pub(super) fn start(&mut self, function: i32) -> Result<bool, RunError> {
        let program = ProgramNumber::of_function(function);
        if !self.machine.has_program(program) {
            self.builtins.warn(&format!(
                "PR_ExecuteProgram: tried branching into invalid progs ({function:#x})\n"
            ));
            return Ok(false);
        }
        let Some(callee) = self.machine.fte_function(self.progs, function) else {
            self.builtins
                .warn("PR_ExecuteProgram: NULL function from exe\n");
            return Ok(false);
        };
        if let Some(number) = callee.builtin_number() {
            match self.builtin_in_table(number) {
                Some(number) => self.call_builtin(number, ProgramNumber::FIRST)?,
                None => self
                    .builtins
                    .warn(&format!("Bad builtin call number {number} (from exe)\n")),
            }
            return Ok(false);
        }
        self.machine.trace_flag = false;
        // The engine and the builtins run functions from the first program.
        self.enter_function(function, &callee, ProgramNumber::FIRST)
            .map_err(|mut error| {
                // TRACE-4.7: an error before the first statement is the run's function's.
                error.function = function;
                error.statement = -1;
                error
            })?;
        Ok(true)
    }

    /// The builtin `number` when the engine's table has it, `i < externs->numglobalbuiltins`.
    fn builtin_in_table(&self, number: i32) -> Option<u32> {
        let limit = self.builtins.limit();
        u32::try_from(number)
            .ok()
            .filter(|number| limit.is_none_or(|limit| *number < limit))
    }

    /// Calls builtin `number` for the program `caller`. It reads and writes the first program's
    /// globals (FTEVM-24.6).
    fn call_builtin(&mut self, number: u32, caller: ProgramNumber) -> Result<(), RunError> {
        self.machine.switch_programs(caller, ProgramNumber::FIRST);
        let mut context = Context {
            machine: self.machine,
            progs: self.progs,
            server: self.server,
            observer: self.observer,
        };
        self.builtins.call(number, &mut context)?;
        self.machine.switch_programs(ProgramNumber::FIRST, caller);
        Ok(())
    }

    /// `RUNAWAYCHECK` (FTEVM-15.7): one fewer jump, call or return is left.
    pub(super) fn count_runaway(&mut self) -> Result<(), RunError> {
        self.runaway = self.runaway.wrapping_sub(1);
        if self.runaway == 0 {
            return Err(self.error(ErrorKind::Runaway));
        }
        Ok(())
    }

    /// `OP_CALL0` to `OP_CALL8` and `OP_CALL1H` to `OP_CALL8H` (FTEVM-15.2 to FTEVM-15.4).
    pub(super) fn call(&mut self, op: Op, st: &FteStatement) -> Result<Control, RunError> {
        let (arguments, passing) = op.call().unwrap_or((0, CallPassing::Slots));
        let parm0 = GlobalSlot::new(i32::from(PROGS_OFS_PARM0));
        if arguments != 0 && passing == CallPassing::Operands {
            if arguments >= 2 {
                self.copy_vector(st.c, parm0.past(i32::from(PROGS_PARM_SLOTS)))?;
            }
            self.copy_vector(st.b, parm0)?;
        }
        self.count_runaway()?;
        self.machine.argc = arguments;
        let function: i32 = self.read(st.a)?;

        let Some(callee) = self.machine.fte_function(self.progs, function) else {
            let name = self.function_name();
            return Err(self.fault(if ProgramNumber::index_of(function) == 0 {
                FteFault::NullFunction { function: name }
            } else {
                FteFault::InvalidFunction { function: name }
            }));
        };
        // FTEVM-14.4: `PR_ExecuteCode` starts again after a call, with no switch.
        self.switch = Switch::default();
        if callee.first_statement > 0 {
            let caller = ProgramNumber::of_function(self.machine.xfunction);
            self.enter_function(function, &callee, caller)?;
            return Ok(Control::Next { builtin: None });
        }
        let number = callee.first_statement.wrapping_neg();
        let Some(number) = self.builtin_in_table(number) else {
            return Err(self.fault(FteFault::BadBuiltin { number }));
        };
        let caller = ProgramNumber::of_function(self.machine.xfunction);
        self.call_builtin(number, caller)?;
        Ok(Control::Next {
            builtin: Some(number),
        })
    }

    /// `OP_DONE` and `OP_RETURN` (FTEVM-15.6): the three slots of a are the result.
    pub(super) fn done(&mut self, st: &FteStatement) -> Result<Control, RunError> {
        self.count_runaway()?;
        self.copy_vector(st.a, GlobalSlot::new(i32::from(PROGS_OFS_RETURN)))?;
        self.switch = Switch::default();
        Ok(Control::Return)
    }

    /// `PR_EnterFunction` (FTEVM-15.5): saves the globals the function uses for its parameters
    /// and locals, above what the caller has pushed, and gives it its parameters. `caller` is the
    /// program that runs until now.
    fn enter_function(
        &mut self,
        function: i32,
        callee: &Function,
        caller: ProgramNumber,
    ) -> Result<(), RunError> {
        self.machine
            .switch_programs(caller, ProgramNumber::of_function(function));
        if self.machine.stack.len() == FTE_MAX_STACK_DEPTH {
            return Err(self.fault(FteFault::StackOverflow {
                function: self.name(callee.s_name),
            }));
        }
        let locals = usize::try_from(callee.locals).map_err(|_| {
            self.divergence(Divergence::NegativeLocals {
                locals: callee.locals,
            })
        })?;
        let pushed = self.machine.fte.as_ref().map_or(0, |fte| fte.spushed);
        let most = usize::try_from(FTE_LOCALSTACK_SIZE).unwrap_or(usize::MAX);
        // `localstack_used + spushed`, and the locals after them, all on the local stack.
        let stack = isize::try_from(pushed)
            .ok()
            .and_then(|pushed| self.machine.localstack_used.checked_add_signed(pushed))
            .and_then(|start| Some((start, start.checked_add(locals)?)))
            .filter(|(_, end)| *end <= most);
        let Some((start, end)) = stack else {
            return Err(self.error(ErrorKind::LocalsStackOverflow));
        };
        for (slot, from) in (start..end).zip(callee.parm_start..) {
            let value = self.slot(GlobalSlot::new(from))?;
            self.set_local(slot, value);
        }

        self.machine.stack.push(Frame {
            statement: self.machine.xstatement,
            function: self.machine.xfunction,
        });
        if let Some(FteState {
            callers, spushed, ..
        }) = self.machine.fte.as_deref_mut()
        {
            callers.push(Caller {
                pushed,
                program: caller,
            });
            *spushed = 0;
        }
        self.machine.localstack_used = end;

        // The parameters, packed as the function declares them.
        let numparms = usize::try_from(callee.numparms).unwrap_or(0);
        let parms = (i32::from(PROGS_OFS_PARM0)..).step_by(usize::from(PROGS_PARM_SLOTS));
        let mut to = GlobalSlot::new(callee.parm_start);
        for (size, from) in callee.parm_size.into_iter().zip(parms).take(numparms) {
            for j in 0..i32::from(size) {
                let value = self.slot(GlobalSlot::new(from).past(j))?;
                self.set_slot(to, value)?;
                to = to.past(1);
            }
        }
        self.machine.xfunction = function;
        self.machine.xstatement = callee.first_statement.wrapping_sub(1);
        Ok(())
    }

    /// `PR_LeaveFunction` (FTEVM-15.6): puts back the globals the function used, frees what it
    /// pushed, and makes its caller the current function.
    pub(super) fn leave_function(&mut self) {
        let machine = &self.machine;
        let current = machine
            .function(self.progs, machine.xfunction)
            .unwrap_or_default();
        let locals = usize::try_from(current.locals).unwrap_or(0);
        let start = self.machine.localstack_used.saturating_sub(locals);
        for (slot, to) in (start..).take(locals).zip(current.parm_start..) {
            let value = self
                .machine
                .localstack
                .get(slot)
                .copied()
                .unwrap_or(Slot::ZERO);
            // Entering the function read this global, so there is one.
            let _written = self.set_slot(GlobalSlot::new(to), value);
        }
        let caller = self.machine.fte.as_deref_mut().map_or_default(|fte| {
            let caller = fte.callers.pop().unwrap_or_default();
            fte.spushed = caller.pushed;
            caller
        });
        self.machine.localstack_used = isize::try_from(caller.pushed)
            .ok()
            .and_then(|pushed| start.checked_add_signed(pushed.wrapping_neg()))
            .unwrap_or(0);
        if let Some(frame) = self.machine.stack.pop() {
            let returned = ProgramNumber::of_function(self.machine.xfunction);
            self.machine.xstatement = frame.statement;
            self.machine.xfunction = frame.function;
            self.machine.switch_programs(returned, caller.program);
        }
    }
}

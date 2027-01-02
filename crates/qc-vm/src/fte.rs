// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_exec.c, PR_ExecuteCode16, PR_ExecuteCode32, PR_ExecuteCode, PR_ExecuteProgram, PR_AbortStack

//! FTE's virtual machine, for a program that FTEQW runs.
//!
//! Implements `docs/spec/fte-vm.md` (FTEVM). FTE's opcodes are id's 66 and 216 more: whole
//! numbers of 32 and 64 bits, doubles, pointers, arrays, `switch`, and the arguments Hexen II's
//! calls carry. A pointer reaches the strings, the globals, the local stack and every entity's
//! fields, which are one block of memory ([`qc_edict::FteMemory`]).
//!
//! This is a loop of its own beside id's ([`crate::Machine::execute_program`]): the two number
//! their entities differently and count a runaway loop differently, and id's keeps its speed.

mod arithmetic;
mod arrays;
mod call;
mod execute;
mod fault;
mod fields;
mod heap;
mod host;
mod memory;
mod operand;
mod pointer;
mod program;
mod programs;
mod state;
mod switch;
mod text;
mod watch;

pub use fault::{Access, FteFault, PointerFault};
use heap::Heap;
pub use heap::HeapError;
use program::FteStatement;
use programs::AddedPrograms;
pub use programs::{
    AddError, Added, FTE_MAX_PROGS, FieldRoom, InProgram, NewProgram, ProgramNumber,
};
use switch::Switch;
pub use text::StringValue;
use watch::Watch;
pub use watch::{WatchChange, WatchType, WatchedBy};

use std::collections::BTreeMap;
use std::sync::Arc;

use qc_edict::FteMemory;
use qc_progs::Progs;

use crate::error::{Divergence, ErrorKind, RunError};
use crate::exec::{Builtins, Observer, ServerState};
use crate::machine::Machine;
use crate::ops::Control;

/// The zeros after the last global that an operand may name, `numglobals+3` in
/// `PR_CleanUpStatements16` and 32 (FTEVM-3.3).
pub(crate) const FTE_GLOBAL_SLACK: usize = 3;

/// What `prstack_t` has of a caller besides what id's has.
#[derive(Clone, Copy, Debug, Default)]
struct Caller {
    /// `pushed`: the words it had pushed.
    pushed: i32,
    /// `progsnum`: the program that goes on after the return. It is the first one when a builtin
    /// started the run, whichever program called the builtin (FTEVM-24.6).
    program: ProgramNumber,
}

/// What FTE's virtual machine keeps between runs besides what id's does.
#[derive(Debug)]
pub(crate) struct FteState {
    /// The program's statements as `PR_CleanUpStatements16` or `PR_CleanUpStatements32` leaves
    /// them (FTEVM-3), shared by the copies of a machine.
    statements: Arc<[FteStatement]>,
    /// Where the program's memory is (FTEVM-2).
    memory: FteMemory,
    /// The string table, which a pointer may write to, with the zeros after it (FTEVM-2.1).
    strings: Vec<u8>,
    /// The programs that were added (FTEVM-24).
    programs: AddedPrograms,
    /// The memory the program allocated (FTEVM-25).
    heap: Heap,
    /// The builtins found by their names, by the number of the function (FTEVM-15.8).
    named: BTreeMap<i32, u32>,
    /// Words `OP_PUSH` has taken in the current function, `prinst.spushed` (FTEVM-13.9).
    spushed: i32,
    /// What each frame of the call stack keeps of its caller.
    callers: Vec<Caller>,
    /// The global `cycle_wrapped`, when the program has one (FTEVM-16.3).
    cycle_wrapped: Option<i32>,
    /// The word the program watches (FTEVM-22).
    watch: Option<Watch>,
    /// Whether the builtin that is running stops the run it was called from (FTEVM-21.2).
    is_stopping: bool,
}

// Written out so that `clone_from` copies into the machine's own allocations, as `Machine`'s does.
impl Clone for FteState {
    fn clone(&self) -> Self {
        Self {
            statements: Arc::clone(&self.statements),
            memory: self.memory,
            strings: self.strings.clone(),
            programs: self.programs.clone(),
            heap: self.heap.clone(),
            named: self.named.clone(),
            spushed: self.spushed,
            callers: self.callers.clone(),
            cycle_wrapped: self.cycle_wrapped,
            watch: self.watch.clone(),
            is_stopping: self.is_stopping,
        }
    }

    fn clone_from(&mut self, source: &Self) {
        self.statements = Arc::clone(&source.statements);
        self.memory = source.memory;
        self.strings.clone_from(&source.strings);
        self.programs.clone_from(&source.programs);
        self.heap.clone_from(&source.heap);
        self.named.clone_from(&source.named);
        self.spushed = source.spushed;
        self.callers.clone_from(&source.callers);
        self.cycle_wrapped = source.cycle_wrapped;
        self.watch.clone_from(&source.watch);
        self.is_stopping = source.is_stopping;
    }
}

impl FteState {
    /// The state after an error ended every run: no function is active (VM-19.6).
    pub(crate) fn reset_depth(&mut self) {
        self.callers.clear();
        self.spushed = 0;
        self.is_stopping = false;
    }

    /// The statements and where memory is, for a run to hold while it changes the machine.
    pub(crate) fn program(&self) -> (Arc<[FteStatement]>, FteMemory) {
        (Arc::clone(&self.statements), self.memory)
    }
}

/// One run of FTE's virtual machine, nested or not: `PR_ExecuteCode`'s locals.
struct FteRun<'r, 'p> {
    machine: &'r mut Machine,
    progs: &'r Progs<'p>,
    server: ServerState,
    builtins: &'r mut dyn Builtins,
    observer: &'r mut dyn Observer,
    memory: FteMemory,
    /// `switchref` and `switchcomparison` (FTEVM-14.4).
    switch: Switch,
    /// Whether the current statement has already warned, so that a second string of it that is
    /// none says nothing (FTEVM-5.2).
    warned: bool,
    /// Jumps, calls and returns left before a runaway loop (FTEVM-15.7).
    runaway: u32,
}

impl Machine {
    /// `PR_AbortStack`, for a builtin: when it returns, every function of the run that called it
    /// returns too (FTEVM-21.2). Nothing happens in a machine that is not FTE's.
    pub fn stop_run(&mut self) {
        if let Some(fte) = self.fte.as_deref_mut() {
            fte.is_stopping = true;
        }
    }

    /// Whether the last builtin stopped the run, which is then seen to.
    fn take_stop(&mut self) -> bool {
        let fte = self.fte.as_deref_mut();
        fte.is_some_and(|fte| core::mem::take(&mut fte.is_stopping))
    }

    /// `PR_ExecuteProgram` on FTE's opcodes (FTEVM-15), the body of
    /// [`Machine::execute_program`] for a machine made for them.
    pub(crate) fn run_fte(
        &mut self,
        progs: &Progs<'_>,
        server: ServerState,
        builtins: &mut dyn Builtins,
        observer: &mut dyn Observer,
        function: i32,
        fte: (Arc<[FteStatement]>, FteMemory),
    ) -> Result<(), RunError> {
        let (statements, memory) = fte;
        observer.run(self, function);
        let runaway = self.runaway;
        let mut run = FteRun {
            machine: self,
            progs,
            server,
            builtins: &mut *builtins,
            observer: &mut *observer,
            memory,
            switch: Switch::default(),
            warned: false,
            runaway,
        };
        if run.start(function)? {
            run.statements(statements)?;
        } else {
            // The engine called the builtin itself: there is no function to stop.
            run.machine.take_stop();
        }
        observer.exit(self);
        // FTEVM-20.2: `if (!prinst.pr_depth) PR_RunGC (progfuncs);`
        if self.stack.is_empty() {
            builtins.run_ended(self);
        }
        Ok(())
    }
}

impl FteRun<'_, '_> {
    /// `PR_ExecuteCode16` and 32: runs statements until the function the run started with
    /// returns, or a builtin stops them all.
    fn statements(&mut self, mut statements: Arc<[FteStatement]>) -> Result<(), RunError> {
        // `prinst.exitdepth`: the depth before the run's function was entered.
        let exit_depth = self.machine.stack.len().saturating_sub(1);
        let mut is_watching = self.is_watching();
        if is_watching {
            self.check_watch(WatchedBy::Engine);
        }
        loop {
            self.machine.xstatement = self.machine.xstatement.wrapping_add(1);
            let (function, statement) = (self.machine.xfunction, self.machine.xstatement);
            let Some(st) = usize::try_from(statement)
                .ok()
                .and_then(|index| statements.get(index))
            else {
                return Err(self.divergence(Divergence::StatementOutOfRange { statement }));
            };
            // VM-20.1: the host's observer may stop the run before the statement.
            if self.observer.stop_before(self.machine, function, statement) {
                return Err(self.error(ErrorKind::Interrupted));
            }
            if is_watching {
                self.check_watch(WatchedBy::Function(self.function_name()));
            }
            self.warned = false;
            let Some(op) = st.op else {
                return Err(self.fault(FteFault::BadOpcode { opcode: st.stored }));
            };
            let (builtin, returned) = match self.execute(op, st)? {
                Control::Next { builtin } => {
                    // Only a builtin begins to watch a word, or stops the run.
                    let mut is_stopped = false;
                    if builtin.is_some() {
                        is_watching = self.is_watching();
                        is_stopped = self.machine.take_stop();
                        // FTEVM-24.1: it may have added a program too.
                        if let Some(fte) = self.machine.fte.as_deref()
                            && fte.statements.len() != statements.len()
                        {
                            (statements, self.memory) = fte.program();
                        }
                    }
                    if is_stopped {
                        while self.machine.stack.len() > exit_depth {
                            self.leave_function();
                        }
                    }
                    (builtin, is_stopped)
                }
                Control::Jump(target) => {
                    self.machine.xstatement = target.wrapping_sub(1);
                    (None, false)
                }
                Control::Return => {
                    self.leave_function();
                    (None, true)
                }
            };
            self.observer.step(
                self.machine,
                function,
                statement,
                op.statement_number(),
                builtin,
            );
            if returned && self.machine.stack.len() == exit_depth {
                return Ok(());
            }
        }
    }

    /// `PR_RunWarning`: prints `message` and carries on (FTEVM-17.2).
    #[cold]
    fn warn(&mut self, message: &str) {
        self.warned = true;
        self.builtins.warn(message);
    }

    /// The error `kind`, raised by the current statement.
    #[cold]
    fn error(&self, kind: ErrorKind) -> RunError {
        self.machine.run_error(self.progs, kind)
    }

    /// The error one of FTE's opcodes raises.
    #[cold]
    fn fault(&self, fault: FteFault) -> RunError {
        self.error(ErrorKind::Fte(fault))
    }

    /// The error this specification fixes where FTE's C is undefined (FTEVM-18).
    #[cold]
    fn divergence(&self, divergence: Divergence) -> RunError {
        self.machine.divergence(self.progs, divergence)
    }
}

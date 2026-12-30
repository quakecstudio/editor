// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_exec.c, PR_ExecuteCode16, PR_ExecuteCode32, PR_ExecuteCode, PR_ExecuteProgram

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
mod thread;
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
pub use thread::Thread;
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

/// The count a run's runaway counter starts from, `runaway = 100000000;` in `PR_ExecuteCode`
/// (FTEVM-15.7).
pub(crate) const FTE_RUNAWAY: u32 = 100_000_000;

/// The zeros after the last global that an operand may name, `numglobals+3` in
/// `PR_CleanUpStatements16` and 32 (FTEVM-3.3).
pub(crate) const FTE_GLOBAL_SLACK: usize = 3;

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
    /// The memory the program allocated (FTEVM-19).
    heap: Heap,
    /// The builtins found by their names, by the number of the function (FTEVM-15.8).
    named: BTreeMap<i32, u32>,
    /// Words `OP_PUSH` has taken in the current function, `prinst.spushed` (FTEVM-13.9).
    spushed: i32,
    /// `prstack_t.pushed` of each frame of the call stack: what the caller had pushed.
    pushed: Vec<i32>,
    /// `prinst.exitdepth`: the depth of the call stack before the current run's function.
    exit_depth: usize,
    /// The word the program watches (FTEVM-22).
    watch: Option<Watch>,
    /// The global `cycle_wrapped`, when the program has one (FTEVM-16.3).
    cycle_wrapped: Option<i32>,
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
            pushed: self.pushed.clone(),
            exit_depth: self.exit_depth,
            watch: self.watch.clone(),
            cycle_wrapped: self.cycle_wrapped,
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
        self.pushed.clone_from(&source.pushed);
        self.exit_depth = source.exit_depth;
        self.watch.clone_from(&source.watch);
        self.cycle_wrapped = source.cycle_wrapped;
    }
}

impl FteState {
    /// The state after an error ended every run: no function is active (VM-19.6).
    pub(crate) fn reset_depth(&mut self) {
        self.pushed.clear();
        self.exit_depth = 0;
        self.spushed = 0;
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
        let exit_depth = self.stack.len();
        let mut run = FteRun::new(self, progs, server, &mut *builtins, &mut *observer, memory);
        if run.start(function)? {
            run.until(exit_depth, |run| run.statements(statements))?;
        }
        observer.exit(self);
        // FTEVM-20.2: `if (!prinst.pr_depth) PR_RunGC (progfuncs);`
        if self.stack.is_empty() {
            builtins.run_ended(self);
        }
        Ok(())
    }
}

impl<'r, 'p> FteRun<'r, 'p> {
    /// A run that has done nothing yet.
    fn new(
        machine: &'r mut Machine,
        progs: &'r Progs<'p>,
        server: ServerState,
        builtins: &'r mut dyn Builtins,
        observer: &'r mut dyn Observer,
        memory: FteMemory,
    ) -> Self {
        let runaway = machine.runaway;
        Self {
            machine,
            progs,
            server,
            builtins,
            observer,
            memory,
            switch: Switch::default(),
            warned: false,
            runaway,
        }
    }

    /// Does `work` with `exit_depth` as the depth this run ends at, and puts the outer run's back.
    fn until(
        &mut self,
        exit_depth: usize,
        work: impl FnOnce(&mut Self) -> Result<(), RunError>,
    ) -> Result<(), RunError> {
        let set = |run: &mut Self, depth| {
            let fte = run.machine.fte.as_deref_mut();
            fte.map_or(0, |fte| core::mem::replace(&mut fte.exit_depth, depth))
        };
        let outer = set(self, exit_depth);
        let done = work(self);
        set(self, outer);
        done
    }

    /// `PR_ExecuteCode16` and 32: runs statements until the function the run started with
    /// returns, or a builtin makes every function of the run return (FTEVM-21.2).
    fn statements(&mut self, mut statements: Arc<[FteStatement]>) -> Result<(), RunError> {
        let exit_depth = self.machine.fte.as_ref().map_or(0, |fte| fte.exit_depth);
        let mut is_watching = self.is_watching();
        if is_watching {
            self.check_watch(WatchedBy::Engine);
        }
        loop {
            self.machine.xstatement = self.machine.xstatement.wrapping_add(1);
            if is_watching {
                self.check_watch(WatchedBy::Function(self.function_name()));
            }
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
            self.warned = false;
            let Some(op) = st.op else {
                return Err(self.fault(FteFault::BadOpcode { opcode: st.stored }));
            };
            let (builtin, returned) = match self.execute(op, st)? {
                Control::Next { builtin } => (builtin, false),
                Control::Jump(target) => {
                    self.machine.xstatement = target.wrapping_sub(1);
                    (None, false)
                }
                Control::Return => {
                    self.machine.leave_fte_function(self.progs);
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
            if returned || builtin.is_some() {
                if self.machine.stack.len() == exit_depth {
                    return Ok(());
                }
                is_watching = self.is_watching();
                // FTEVM-24.1: a builtin may have added a program.
                if builtin.is_some()
                    && let Some((now, memory)) = self.machine.fte.as_deref().map(FteState::program)
                    && now.len() != statements.len()
                {
                    statements = now;
                    self.memory = memory;
                }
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

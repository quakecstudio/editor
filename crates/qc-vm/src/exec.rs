// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_exec.c, PR_ExecuteProgram, PR_EnterFunction, PR_LeaveFunction

//! The statement loop, entering and leaving functions, and calls.
//!
//! Implements VM-2 (starting a run), VM-3 (the statement loop), VM-14 (calls), VM-15
//! (entering), VM-16 (returning) and VM-18 (nested runs), the body of id's
//! `PR_ExecuteProgram`, `PR_EnterFunction` and `PR_LeaveFunction`.

mod context;
mod fault;
mod frame;
mod host;

pub use context::Context;
use fault::before_first_statement;
pub(crate) use fault::global_error;
use frame::leave_function;
pub(crate) use frame::{enter_function, function_at};
#[cfg(test)]
pub(crate) use host::NoBuiltins;
pub use host::{Builtins, NoObserver, Observer, ServerState};

use qc_progs::{Game, Progs, Statement};

use crate::error::{Divergence, ErrorKind, RunError};
use crate::fte::FteState;
use crate::hexen2::{Instruction, Switch};
use crate::machine::Machine;
use crate::ops::{self, Control};

/// The games whose opcodes a statement loop runs. The loop is compiled once for each, so that
/// id's keeps nothing of Hexen II's in registers.
trait LoopGame {
    /// The game that decodes the opcodes (VM-3.4, H2-3.1).
    const GAME: Game;
}

/// Quake and QuakeWorld, which have id's opcodes alone.
struct IdOpcodes;

impl LoopGame for IdOpcodes {
    const GAME: Game = Game::Quake;
}

/// Hexen II, which has opcodes past id's.
struct Hexen2Opcodes;

impl LoopGame for Hexen2Opcodes {
    const GAME: Game = Game::Hexen2;
}

impl Machine {
    /// Runs QuakeC function `function`, id's `PR_ExecuteProgram` (VM-2 to VM-19).
    ///
    /// Starts a run (VM-2.3): sets a fresh runaway counter (LIMIT-4.1), clears the trace flag,
    /// records the exit depth, enters the function (VM-15) and runs the statement loop (VM-3)
    /// until a return brings the call depth back to the exit depth (VM-16.4). Builtins are
    /// dispatched through `builtins` (VM-14.7); `observer` records the run as a trace
    /// (TRACE-4).
    ///
    /// On a runtime error, id's `PR_RunError` sets the call depth to 0 but does not reset the
    /// local stack (VM-19.6); this VM does the same, so after one [`depth`](Machine::depth) is
    /// 0 and [`localstack_used`](Machine::localstack_used) keeps the aborted functions' slots.
    /// After a host error (`PR_ExecuteProgram: NULL function`, VM-2.1, or a builtin's, BUILTIN-3.2)
    /// or a fatal error (BUILTIN-3.3), which do not go through `PR_RunError`, the depth is
    /// still the depth at the error ([`ErrorKind::resets_depth`]), so a later run starts there
    /// (DIFF-8.4).
    ///
    /// # Errors
    ///
    /// A [`RunError`] on any runtime error (VM-19); the machine's globals keep the values they
    /// had when it happened (VM-19.6).
    pub fn execute_program(
        &mut self,
        progs: &Progs<'_>,
        server: ServerState,
        builtins: &mut dyn Builtins,
        observer: &mut dyn Observer,
        function: i32,
    ) -> Result<(), RunError> {
        // The outermost run emits the one error record (TRACE-4.6); a nested run started by a
        // builtin calls run_inner directly, so the record is written once (TRACE-4.9).
        let error = match self.run_inner(progs, server, builtins, observer, function) {
            Ok(()) => return Ok(()),
            Err(error) => error,
        };
        // VM-19.1: PR_RunError prints the current statement, the stack and the message, then
        // sets the depth to 0 ("dump the stack so host_error can shutdown functions"); the
        // local stack is not reset (VM-19.6). VM-2.1's NULL function and a builtin's host error
        // call Host_Error directly, and a fatal error Sys_Error, so the depth stays where the
        // error left it (BUILTIN-3.2, DIFF-8.4).
        observer.error(self, &error);
        if error.kind.resets_depth() {
            self.stack.clear();
            if let Some(fte) = &mut self.fte {
                fte.reset_depth();
            }
        }
        Err(error)
    }

    /// id's `PR_ExecuteProgram` body: one run, nested or not (VM-2, VM-3, VM-18). Returns the
    /// error as a value without observing it or resetting the depth;
    /// [`Machine::execute_program`] does that once.
    pub(crate) fn run_inner(
        &mut self,
        progs: &Progs<'_>,
        server: ServerState,
        builtins: &mut dyn Builtins,
        observer: &mut dyn Observer,
        function: i32,
    ) -> Result<(), RunError> {
        // FTEVM-1.1: a program FTEQW runs has FTE's opcodes.
        if let Some((statements, memory)) = self.fte.as_deref().map(FteState::program) {
            return self.run_fte(
                progs,
                server,
                builtins,
                observer,
                function,
                (statements, memory),
            );
        }
        observer.run(self, function);

        // VM-2.3: the run's exit depth is the depth before entering, and it clears the trace flag.
        let exit_depth = self.stack.len();
        self.start_run(progs, function)?;
        match self.edicts.layout().game() {
            Game::Quake | Game::QuakeWorld => {
                self.run_statements::<IdOpcodes>(progs, server, builtins, observer, exit_depth)
            }
            Game::Hexen2 => {
                self.run_statements::<Hexen2Opcodes>(progs, server, builtins, observer, exit_depth)
            }
        }
    }

    /// The statement loop (VM-3): runs statements until a return brings the call depth back to
    /// `exit_depth` (VM-16.4).
    ///
    /// The operations it is made of are marked `#[inline(always)]`. Left to the compiler, code
    /// added anywhere in this crate changed which of them it inlined, and id's programs ran up to
    /// 24% slower.
    #[inline(never)]
    fn run_statements<G: LoopGame>(
        &mut self,
        progs: &Progs<'_>,
        server: ServerState,
        builtins: &mut dyn Builtins,
        observer: &mut dyn Observer,
        exit_depth: usize,
    ) -> Result<(), RunError> {
        let statements = progs.statements();
        // VM-2.3: the run's own runaway counter.
        let mut runaway = self.runaway;
        // H2-3.10: the run's switch starts unset, its own and not a nested run's.
        let mut switch = Switch::Unset;

        loop {
            // VM-3.1: move to the next statement, count against runaway; the statement that
            // brings it to 0 fails without executing.
            self.xstatement = self.xstatement.wrapping_add(1);
            runaway = runaway.wrapping_sub(1);
            if runaway == 0 {
                return Err(self.run_error(progs, ErrorKind::Runaway));
            }

            // VM-3.3: a statement index outside 0..numstatements fails before it executes.
            let Some(statement) = statement_at(&statements, self.xstatement) else {
                return Err(self.divergence(
                    progs,
                    Divergence::StatementOutOfRange {
                        statement: self.xstatement,
                    },
                ));
            };

            let step_function = self.xfunction;
            let step_statement = self.xstatement;

            // VM-20.1: the host's observer may stop the run here, before the statement runs.
            if observer.stop_before(self, step_function, step_statement) {
                return Err(self.run_error(progs, ErrorKind::Interrupted));
            }

            // Decoded here and not in a function of its own: returning the instruction with the
            // statement or an error made every program 11 to 34% slower.
            // VM-3.4: an opcode above 65 fails with Bad opcode; above 104 in Hexen II's VM (H2-3.1).
            let Some(instruction) = Instruction::decode(statement.op, G::GAME) else {
                let opcode = statement.op;
                return Err(self.run_error(progs, ErrorKind::BadOpcode { opcode }));
            };
            // H2-3.11: Hexen II's VM widens a version 6 program's operands.
            let statement = match G::GAME {
                Game::Hexen2 if !progs.format().has_fte_header() => {
                    instruction.hexen2_v6_operands(statement)
                }
                Game::Hexen2 | Game::Quake | Game::QuakeWorld => statement,
            };
            let control = match instruction {
                Instruction::Id(opcode) => ops::execute_statement(
                    self, progs, server, builtins, observer, opcode, &statement,
                )?,
                Instruction::Hexen2(opcode) => {
                    self.execute_hexen2(progs, server, builtins, opcode, &statement, &mut switch)?
                }
            };
            match control {
                Control::Next { builtin } => {
                    observer.step(
                        self,
                        step_function,
                        step_statement,
                        instruction.number(),
                        builtin,
                    );
                }
                Control::Jump(target) => {
                    observer.step(
                        self,
                        step_function,
                        step_statement,
                        instruction.number(),
                        None,
                    );
                    // VM-13: the jump sets the next statement to target - 1, so the loop's +1
                    // lands on it. A jump out of range is caught on the next iteration (VM-3.3,
                    // VM-13.5).
                    self.xstatement = target.wrapping_sub(1);
                }
                Control::Return => {
                    // VM-16: leave the function (copy the return value, restore the locals, pop
                    // the frame) before the step record, so the restore is in the RETURN step's
                    // change set (TRACE-3.1); id does the leave as part of OP_DONE.
                    leave_function(self, progs);
                    observer.step(
                        self,
                        step_function,
                        step_statement,
                        instruction.number(),
                        None,
                    );
                    if self.stack.len() == exit_depth {
                        observer.exit(self);
                        return Ok(());
                    }
                }
            }
        }
    }

    /// Enters the function a run starts with (VM-2). An error here is before the run's first
    /// statement, so its function is the run's and its statement is -1 (TRACE-4.7).
    fn start_run(&mut self, progs: &Progs<'_>, function: i32) -> Result<(), RunError> {
        // VM-2.1, VM-2.2: fnum of 0, negative, or >= numfunctions fails with NULL function.
        let callee = function_at(progs, function).ok_or_else(|| {
            before_first_statement(self, progs, function, ErrorKind::NullRunFunction)
        })?;
        // VM-2.4: a builtin passed to PR_ExecuteProgram would start at a negative statement index,
        // undefined in C; this spec fails before any statement runs.
        if callee.first_statement < 0 {
            return Err(before_first_statement(
                self,
                progs,
                function,
                ErrorKind::Divergence(Divergence::RunBuiltin),
            ));
        }
        self.trace_flag = false;
        enter_function(self, progs, function, &callee).map_err(|mut error| {
            error.function = function;
            error.statement = -1;
            error
        })
    }
}

/// Statement `index`, or `None` outside 0..numstatements (VM-3.3).
fn statement_at(statements: &qc_progs::Table<'_, Statement>, index: i32) -> Option<Statement> {
    let i = usize::try_from(index).ok()?;
    statements.get(i)
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_exec.c, PR_ForkStack, PR_ResumeThread, PR_AbortStack

//! Stopping the functions of a run, and going on with them later (FTEVM-21).

use qc_edict::FTE_LOCALSTACK_SIZE;
use qc_progs::Progs;
use qc_types::Slot;

use super::call::FTE_MAX_STACK_DEPTH;
use super::fault::FteFault;
use super::{FteRun, FteState};
use crate::error::{ErrorKind, RunError};
use crate::exec::{Builtins, Observer, ServerState, function_at};
use crate::machine::{Frame, Machine};

/// The functions of a run as they were when it was forked: `qcthread_t` (FTEVM-21.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thread {
    /// The functions, the first called first.
    frames: Vec<ThreadFrame>,
}

/// A function of a [`Thread`].
#[derive(Clone, Debug, PartialEq, Eq)]
struct ThreadFrame {
    /// Where the function was, and which one it is.
    at: Frame,
    /// Its parameters and locals.
    locals: Vec<Slot>,
    /// What it had pushed.
    pushed: Vec<Slot>,
}

impl Machine {
    /// `PR_ForkStack`: the functions of the current run, for [`Self::resume`] to go on with. The
    /// run itself goes on too (FTEVM-21.1).
    #[must_use]
    pub fn fork(&mut self, progs: &Progs<'_>) -> Thread {
        let exit_depth = self.fte.as_ref().map_or(0, |fte| fte.exit_depth);
        let mut at = Frame {
            statement: self.xstatement,
            function: self.xfunction,
        };
        let mut pushed = self.fte.as_ref().map_or(0, |fte| fte.spushed);
        let mut end = self.localstack_used;
        let mut frames = Vec::new();
        // A function's locals are the globals of the last one called: each is taken out of the
        // globals, and what it covered put back, before its caller's are read.
        for depth in (exit_depth..self.stack.len()).rev() {
            let function = function_at(progs, at.function).unwrap_or_default();
            let start = end.saturating_sub(usize::try_from(function.locals).unwrap_or(0));
            let words = usize::try_from(pushed).unwrap_or(0);
            let covered = self.locals(start..end);
            frames.push(ThreadFrame {
                at,
                locals: self.swap_globals(function.parm_start, &covered),
                pushed: self.locals(end..end.saturating_add(words)),
            });
            if let Some(caller) = self.stack.get(depth) {
                at = *caller;
            }
            pushed = self
                .fte
                .as_ref()
                .and_then(|fte| fte.pushed.get(depth))
                .copied()
                .unwrap_or(0);
            end = start.saturating_sub(usize::try_from(pushed).unwrap_or(0));
        }
        frames.reverse();
        for frame in &frames {
            let first = function_at(progs, frame.at.function).unwrap_or_default();
            self.swap_globals(first.parm_start, &frame.locals);
        }
        Thread { frames }
    }

    /// `PR_AbortStack`: every function of the current run returns, with nothing in the return slots
    /// (FTEVM-21.2). The run ends when the builtin that asked for it does.
    pub fn abort(&mut self, progs: &Progs<'_>) {
        let exit_depth = self.fte.as_ref().map_or(0, |fte| fte.exit_depth);
        while self.stack.len() > exit_depth {
            self.leave_fte_function(progs);
        }
    }

    /// `PR_ResumeThread`: a run that goes on with `thread` after the call that forked it
    /// (FTEVM-21.3). The return slots are what that call gives.
    ///
    /// # Errors
    ///
    /// As [`Self::execute_program`], and when `thread` does not fit.
    pub fn resume(
        &mut self,
        progs: &Progs<'_>,
        server: ServerState,
        builtins: &mut dyn Builtins,
        observer: &mut dyn Observer,
        thread: &Thread,
    ) -> Result<(), RunError> {
        let Some((statements, memory)) = self.fte.as_deref().map(FteState::program) else {
            return Ok(());
        };
        let done = self.restore_frames(progs, thread).and_then(|exit_depth| {
            let mut run = FteRun::new(self, progs, server, builtins, observer, memory);
            run.until(exit_depth, |run| run.statements(&statements))
        });
        if let Err(error) = &done {
            self.end_with(observer, error);
        } else if self.stack.is_empty() {
            builtins.run_ended(self);
        }
        done
    }

    /// Puts the functions of `thread` on the stacks, and gives the depth there was before.
    fn restore_frames(&mut self, progs: &Progs<'_>, thread: &Thread) -> Result<usize, RunError> {
        let exit_depth = self.stack.len();
        let slots: usize = thread
            .frames
            .iter()
            .map(|frame| frame.locals.len().saturating_add(frame.pushed.len()))
            .sum();
        let most = usize::try_from(FTE_LOCALSTACK_SIZE).unwrap_or(usize::MAX);
        let fault = if self.localstack_used.saturating_add(slots) > most {
            Some(FteFault::ThreadLocals)
        } else if exit_depth.saturating_add(thread.frames.len()) > FTE_MAX_STACK_DEPTH {
            Some(FteFault::ThreadStack)
        } else if thread
            .frames
            .last()
            .is_some_and(|frame| !frame.pushed.is_empty())
        {
            Some(FteFault::ThreadPushed)
        } else {
            None
        };
        if let Some(fault) = fault {
            return Err(self.run_error(progs, ErrorKind::Fte(fault)));
        }
        for frame in &thread.frames {
            self.stack.push(Frame {
                statement: self.xstatement,
                function: self.xfunction,
            });
            if let Some(fte) = self.fte.as_deref_mut() {
                fte.pushed.push(fte.spushed);
                self.localstack_used = usize::try_from(fte.spushed)
                    .unwrap_or(0)
                    .saturating_add(self.localstack_used);
                fte.spushed = i32::try_from(frame.pushed.len()).unwrap_or(0);
            }
            self.xstatement = frame.at.statement;
            self.xfunction = frame.at.function;
            let function = function_at(progs, frame.at.function).unwrap_or_default();
            let covered = self.swap_globals(function.parm_start, &frame.locals);
            self.set_locals(self.localstack_used, &covered);
            self.localstack_used = self.localstack_used.saturating_add(covered.len());
            self.set_locals(self.localstack_used, &frame.pushed);
        }
        Ok(exit_depth)
    }

    /// Writes `values` to the globals from `first`, and gives what was there.
    fn swap_globals(&mut self, first: i32, values: &[Slot]) -> Vec<Slot> {
        let globals = usize::try_from(first)
            .ok()
            .and_then(|first| self.globals.get_mut(first..))
            .unwrap_or_default();
        globals
            .iter_mut()
            .zip(values)
            .map(|(global, value)| core::mem::replace(global, *value))
            .collect()
    }

    /// The slots `range` of the local stack.
    fn locals(&self, range: core::ops::Range<usize>) -> Vec<Slot> {
        range
            .map(|slot| self.localstack.get(slot).copied().unwrap_or(Slot::ZERO))
            .collect()
    }

    /// Writes `values` to the local stack from `first`.
    fn set_locals(&mut self, first: usize, values: &[Slot]) {
        for (slot, value) in (first..).zip(values) {
            self.set_local(slot, *value);
        }
    }
}

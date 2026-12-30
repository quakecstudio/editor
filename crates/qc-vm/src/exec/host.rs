// SPDX-License-Identifier: GPL-3.0-or-later

//! What the VM asks of the program that runs it: the engine's functions, and an observer to tell of each
//! instruction.

use qc_progs::{Game, Progs};

use super::context::Context;
use crate::error::RunError;
#[cfg(test)]
use crate::error::{Divergence, ErrorKind};
use crate::fte::WatchChange;
use crate::machine::Machine;

/// Whether the server is active or loading, which `ADDRESS` on the world checks (VM-12.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerState {
    /// `ss_loading`: a map is loading and spawn functions run; `ADDRESS` on the world
    /// succeeds (VM-12.2).
    Loading,
    /// `ss_active`: the server is running; `ADDRESS` on the world fails (VM-12.2).
    Active,
}

/// The builtin dispatch id's `pr_builtins` table provides (VM-14.7).
///
/// A `CALL` to a function whose `first_statement` is negative calls builtin `-first_statement`
/// (PROGS-10.2). The VM has already checked the number is at least 1 and below
/// [`Builtins::limit`] when there is one (VM-14.7) and set `pr_argc` (VM-14.1); the
/// implementation reads the parameter slots and `OFS_RETURN` through the [`Machine`] and may
/// start nested runs through [`Context`].
pub trait Builtins {
    /// Calls builtin `number` with argument count `argc` (already in [`Machine::argc`]).
    ///
    /// The implementation reads its arguments from the parameter slots `OFS_PARM0` up and
    /// writes its result to `OFS_RETURN` (PROGS-18). It returns `Ok(())` on success; an
    /// `Err(RunError)` ends every run as a builtin error does (VM-19.1).
    ///
    /// # Errors
    ///
    /// Whatever error the builtin raises; it ends every active run (VM-19.2).
    fn call(&mut self, number: u32, context: &mut Context<'_, '_>) -> Result<(), RunError>;

    /// The text of the engine-allocated string `value`, or `None` when `value` is not one.
    ///
    /// Implements PROGS-11.6 and EDICT-13.1: at run time a string value can point outside the
    /// string table, at text the engine allocated (`mapname`, `netname`, the world's `model`,
    /// an `ftos`/`vtos` buffer). The string opcodes `EQ_S`, `NE_S` and `NOT_S` (VM-7.3,
    /// VM-8.3) resolve such a value by asking the dispatch that owns the engine's strings for
    /// its text, so a comparison of an engine-made string reads its bytes instead of failing.
    /// The value is represented in a range that cannot be a string-table offset (EDICT-13.3).
    ///
    /// This is a required method so every dispatch decides it deliberately: one that makes no
    /// engine strings returns `None` for every value, which makes any string value outside the
    /// table the VM-19.7 runtime error (VM-7.3); one that allocates engine strings returns the
    /// text it holds for `value`. There is no default, so a dispatch that owns engine strings
    /// cannot silently fall back to `None` and fail every comparison of one at run time.
    fn engine_string(&self, value: i32) -> Option<&[u8]>;

    /// The builtin numbers the engine's table has for a progs of `game`, id's
    /// `pr_numbuiltins`: a call of a number not below it fails with `Bad builtin call number`;
    /// `None` when every number reaches [`Builtins::call`], as vkQuake sends a number past its
    /// table to `PF_Fixme` (VM-14.7). id's table has
    /// [`LIMIT_NUM_BUILTINS`](crate::LIMIT_NUM_BUILTINS) (LIMIT-5.1), QuakeWorld's 83 (QW-3.1).
    ///
    /// Required, as [`Builtins::engine_string`] is, so a dispatch that wraps another passes its
    /// limit on rather than falling back to id's.
    fn limit(&self, game: Game) -> Option<u32>;

    /// One draw of the engine's C `rand()`, from 0 to
    /// [`H2_RAND_MAX`](crate::H2_RAND_MAX), which Hexen II's `RAND` opcodes take (H2-3.7);
    /// `None`, the default, for a host with no engine, where those opcodes fail (H2-3.7).
    fn rand(&mut self) -> Option<u32> {
        None
    }

    /// The bytes of the engine's temporary string `value`, for a pointer into it to read, write
    /// and lengthen (FTEVM-11.3, FTEVM-12.4): the text and the zeros after it. `None`, the
    /// default, when `value` is not one, as for every value of a host that gives strings no
    /// room a pointer can write to.
    fn engine_buffer(&mut self, _value: i32) -> Option<&mut Vec<u8>> {
        None
    }

    /// The program returned to the engine, from a run no other run is waiting for: when the
    /// engine may free the temporary strings `machine` no longer has (FTEVM-20.2).
    fn run_ended(&mut self, _machine: &Machine) {}

    /// Prints `message` on the engine's console, `externs->Printf`: an opcode of FTE's that
    /// carries on after a mistake says so (FTEVM-17.2). A host with no console drops it, which
    /// is the default.
    fn warn(&mut self, _message: &str) {}

    /// The word the program watches has changed (FTEVM-22.2). A host with no console drops it,
    /// which is the default.
    fn watched(&mut self, _machine: &mut Machine, _progs: &Progs<'_>, _change: &WatchChange) {}
}

/// A [`Builtins`] that has no builtins: every call fails as `Bad builtin call number` would be
/// unreachable here, so it is used only when a progs makes no builtin calls.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct NoBuiltins;

#[cfg(test)]
impl Builtins for NoBuiltins {
    fn call(&mut self, number: u32, context: &mut Context<'_, '_>) -> Result<(), RunError> {
        Err(
            context.run_error(ErrorKind::Divergence(Divergence::UnregisteredBuiltin {
                number,
            })),
        )
    }

    /// `NoBuiltins` has no engine, so it makes no engine strings and resolves none (EDICT-13.1).
    fn engine_string(&self, _value: i32) -> Option<&[u8]> {
        None
    }

    /// id's table (VM-14.7).
    fn limit(&self, _game: Game) -> Option<u32> {
        Some(crate::LIMIT_NUM_BUILTINS)
    }
}

/// What a trace hook observes as a run proceeds (TRACE-4).
///
/// The VM calls these in the order the events happen so an observer can build a trace without
/// the VM depending on the trace format. The [`trace`](crate::trace) module has the observer
/// that builds a [`qc_trace::Trace`].
pub trait Observer {
    /// `PR_ExecuteProgram` was called with this function index (TRACE-4.1).
    fn run(&mut self, machine: &Machine, function: i32);
    /// A statement finished without an error (TRACE-4.2). `builtin` is the number a `CALL`
    /// called, when it called a builtin (TRACE-4.3).
    fn step(
        &mut self,
        machine: &Machine,
        function: i32,
        statement: i32,
        opcode: u16,
        builtin: Option<u32>,
    );
    /// `PR_ExecuteProgram` returned to its caller (TRACE-4.5).
    fn exit(&mut self, machine: &Machine);
    /// A runtime error ended the run (TRACE-4.6).
    fn error(&mut self, machine: &Machine, error: &RunError);

    /// Whether to stop the run before `statement` of `function` executes (VM-20.1); the run
    /// then ends with [`ErrorKind::Interrupted`], the machine as it was before the statement.
    /// Never, unless an observer says so.
    fn stop_before(&mut self, _machine: &Machine, _function: i32, _statement: i32) -> bool {
        false
    }
}

/// An [`Observer`] that records nothing.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoObserver;

impl Observer for NoObserver {
    fn run(&mut self, _machine: &Machine, _function: i32) {}
    fn step(&mut self, _m: &Machine, _f: i32, _s: i32, _o: u16, _b: Option<u32>) {}
    fn exit(&mut self, _machine: &Machine) {}
    fn error(&mut self, _machine: &Machine, _error: &RunError) {}
}

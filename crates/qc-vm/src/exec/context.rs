// SPDX-License-Identifier: GPL-3.0-or-later

//! What an engine function is given while the program waits for it.

use qc_progs::Progs;

use super::host::{Builtins, Observer, ServerState};
use crate::error::{ErrorKind, RunError};
use crate::machine::Machine;

/// The context a builtin runs in: the machine, the progs, the server state, the trace
/// observer and a way to start nested runs (VM-18).
///
/// It does not hold the [`Builtins`] dispatch: a builtin that starts a nested run passes its
/// own `self` back to [`Context::execute_program`], so the one trait object is threaded
/// through without a double mutable borrow.
pub struct Context<'a, 'p> {
    pub(crate) machine: &'a mut Machine,
    pub(crate) progs: &'a Progs<'p>,
    pub(crate) server: ServerState,
    pub(crate) observer: &'a mut dyn Observer,
}

impl<'a, 'p> Context<'a, 'p> {
    /// The context of a builtin that the engine itself calls, between the runs of the program.
    pub fn outside(
        machine: &'a mut Machine,
        progs: &'a Progs<'p>,
        server: ServerState,
        observer: &'a mut dyn Observer,
    ) -> Self {
        Self {
            machine,
            progs,
            server,
            observer,
        }
    }

    /// The machine, for reading parameter slots and writing `OFS_RETURN`.
    #[must_use]
    pub fn machine(&mut self) -> &mut Machine {
        self.machine
    }

    /// The machine, read only: for a builtin that reads edicts or globals while it holds
    /// other state of its own borrowed.
    #[must_use]
    pub fn machine_view(&self) -> &Machine {
        self.machine
    }

    /// The loaded progs.
    #[must_use]
    pub fn progs(&self) -> &Progs<'_> {
        self.progs
    }

    /// The machine and the progs together, for a builtin that writes the one while it reads the
    /// other.
    #[must_use]
    pub fn program(&mut self) -> (&mut Machine, &Progs<'_>) {
        (self.machine, self.progs)
    }

    /// The server state (VM-12.2).
    #[must_use]
    pub fn server(&self) -> ServerState {
        self.server
    }

    /// Starts a nested run of function `function`, id's `PR_ExecuteProgram` called from a
    /// builtin (VM-18).
    ///
    /// The nested run shares the call stack, call depth, local stack and globals with the
    /// outer run and has its own runaway counter and exit depth (VM-18.1). The builtin passes
    /// its own dispatch as `builtins` so the nested run's calls reach the same table.
    ///
    /// # Errors
    ///
    /// Whatever error the nested run raises; it ends every run (VM-18.4).
    pub fn execute_program(
        &mut self,
        builtins: &mut dyn Builtins,
        function: i32,
    ) -> Result<(), RunError> {
        self.machine
            .run_inner(self.progs, self.server, builtins, self.observer, function)
    }

    /// Builds a [`RunError`] for an error a builtin raises, with the current stack trace.
    #[must_use]
    pub fn run_error(&self, kind: ErrorKind) -> RunError {
        self.machine.run_error(self.progs, kind)
    }
}

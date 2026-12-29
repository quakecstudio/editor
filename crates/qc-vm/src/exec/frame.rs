// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_exec.c, PR_EnterFunction, PR_LeaveFunction

//! Entering a function and leaving it.

use qc_progs::{Function, Game, Progs};
use qc_types::{PROGS_OFS_PARM0, PROGS_PARM_SLOTS};

use crate::error::{Divergence, ErrorKind, RunError};
use crate::machine::{Frame, Machine};
use crate::ops;

/// id's `PR_EnterFunction` (VM-15).
pub(crate) fn enter_function(
    machine: &mut Machine,
    progs: &Progs<'_>,
    function: i32,
    callee: &Function,
) -> Result<(), RunError> {
    // VM-15.1: push a frame of the current statement and function, add one to the depth, and
    // fail with stack overflow when the new depth reaches LIMIT_MAX_STACK_DEPTH.
    machine.stack.push(Frame {
        statement: machine.xstatement,
        function: machine.xfunction,
    });
    let game = machine.edicts.layout().game();
    // H2-3.2: Hexen II's depth is 64.
    if machine.stack.len() >= game.max_stack_depth() {
        return Err(machine.run_error(progs, ErrorKind::StackOverflow));
    }

    // VM-15.6: a negative locals is undefined in C; this spec fails.
    let locals = usize::try_from(callee.locals).map_err(|_| {
        machine.divergence(
            progs,
            Divergence::NegativeLocals {
                locals: callee.locals,
            },
        )
    })?;

    // VM-15.2: fail with locals stack overflow before saving anything when the slots in use
    // plus locals exceed LIMIT_LOCALSTACK_SIZE.
    let new_used = machine
        .localstack_used
        .checked_add(locals)
        .filter(|used| *used <= crate::LIMIT_LOCALSTACK_SIZE);
    let Some(new_used) = new_used else {
        // H2-3.2: Hexen II's message names EnterFunction.
        let kind = match game {
            Game::Quake | Game::QuakeWorld => ErrorKind::LocalsStackOverflow,
            Game::Hexen2 => ErrorKind::EnterFunctionLocalsOverflow,
        };
        return Err(machine.run_error(progs, kind));
    };

    // VM-15.2: save the callee's locals slots, from parm_start up, onto the local stack.
    for offset in 0..locals {
        let slot = machine.add_i32(callee.parm_start, offset, progs)?;
        let value = ops::read_slot(machine, progs, slot)?;
        if let Some(cell) = machine
            .localstack
            .get_mut(machine.localstack_used.wrapping_add(offset))
        {
            *cell = value;
        }
    }
    machine.localstack_used = new_used;

    // VM-15.3: copy the parameters, packed, after the save, so the saved values are the
    // caller's.
    copy_parameters(machine, progs, callee)?;

    // VM-15.5: the callee becomes the current function; execution continues at its
    // first_statement (the loop's +1 lands there, so set xstatement to first_statement - 1).
    machine.xfunction = function;
    machine.xstatement = callee.first_statement.wrapping_sub(1);
    Ok(())
}

/// VM-15.3: copy the call parameters into the callee's local slots, packed by `parm_size`.
fn copy_parameters(
    machine: &mut Machine,
    progs: &Progs<'_>,
    callee: &Function,
) -> Result<(), RunError> {
    // VM-15.4: numparms of 0 or less copies nothing.
    let numparms = usize::try_from(callee.numparms).unwrap_or(0);
    let mut dest = callee.parm_start;
    for i in 0..numparms {
        // Parameter i starts at OFS_PARM0 + 3*i (PROGS-18.1); parm_size[i] slots are copied.
        let size = callee.parm_size.get(i).copied().unwrap_or(0);
        let parm_base = i32::from(PROGS_OFS_PARM0)
            .wrapping_add(i32::from(PROGS_PARM_SLOTS).wrapping_mul(i32::try_from(i).unwrap_or(0)));
        for j in 0..usize::from(size) {
            let src = parm_base.wrapping_add(i32::try_from(j).unwrap_or(0));
            let value = ops::read_slot(machine, progs, src)?;
            ops::write_slot(machine, progs, dest, value)?;
            dest = dest.wrapping_add(1);
        }
    }
    Ok(())
}

/// id's `PR_LeaveFunction` (VM-16.3): restore the callee's locals and pop the frame.
///
/// The callee is the current function (`pr_xfunction`); its `locals` slots are restored from
/// the top of the local stack to `parm_start` up, `localstack_used` drops by `locals`, and the
/// frame's saved function and statement become current again.
pub(crate) fn leave_function(machine: &mut Machine, progs: &Progs<'_>) {
    // The callee is the current function. A QC function always has a non-negative locals
    // (VM-15.6) and its index is valid, so these lookups succeed; fall back to 0 rather than
    // panic for a frame that somehow has no function.
    let current = function_record(progs, machine.xfunction);
    let locals = current
        .and_then(|f| usize::try_from(f.locals).ok())
        .unwrap_or(0);
    let parm_start = current.map_or(0, |f| f.parm_start);

    // VM-16.3: drop the slots in use by locals, then restore from there up.
    machine.localstack_used = machine.localstack_used.saturating_sub(locals);
    for offset in 0..locals {
        if let Some(value) = machine
            .localstack
            .get(machine.localstack_used.wrapping_add(offset))
            .copied()
        {
            let slot = parm_start.wrapping_add(i32::try_from(offset).unwrap_or(i32::MAX));
            // A restore to a slot outside the globals cannot happen: the save checked it
            // (VM-1.4); ignore a failure rather than panic.
            if machine.set_global(slot, value).is_err() {
                // Unreachable: the matching save checked this slot. Leave it unchanged.
            }
        }
    }

    // VM-16.3: pop the frame; the saved function and statement become current.
    if let Some(frame) = machine.stack.pop() {
        machine.xstatement = frame.statement;
        machine.xfunction = frame.function;
    }
}

/// Function `function`, or `None` for an index of 0, negative, or >= numfunctions (VM-2.1).
pub(crate) fn function_at(progs: &Progs<'_>, function: i32) -> Option<Function> {
    if function <= 0 {
        return None;
    }
    function_record(progs, function)
}

/// The functions-table record at `function`, function 0 included; `None` outside the table.
pub(super) fn function_record(progs: &Progs<'_>, function: i32) -> Option<Function> {
    let i = usize::try_from(function).ok()?;
    if i >= progs.functions().len() {
        return None;
    }
    progs.functions().get(i)
}

impl Machine {
    /// `base + offset` as an `i32`, failing with a VM-1.4 global error (overflow is out of range).
    fn add_i32(&self, base: i32, offset: usize, progs: &Progs<'_>) -> Result<i32, RunError> {
        i32::try_from(offset)
            .ok()
            .and_then(|o| base.checked_add(o))
            .ok_or_else(|| {
                self.divergence(progs, Divergence::GlobalOffsetOutOfRange { base, offset })
            })
    }
}

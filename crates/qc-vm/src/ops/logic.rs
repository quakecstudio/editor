// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_exec.c, PR_ExecuteProgram

//! The logical operators (VM-8).

use qc_progs::{Progs, Statement};

use super::compare::resolve_string;
use super::operand::{bool_slot, read_float, read_slot, read_vec, write_slot};
use super::{Control, NEXT};
use crate::error::{Divergence, RunError};
use crate::exec::Builtins;
use crate::machine::Machine;

/// `NOT_F` (VM-8.1): 1.0 when the float is 0.0 (for +0 and -0), 0.0 otherwise including NaN.
pub(super) fn not_float(
    machine: &mut Machine,
    progs: &Progs<'_>,
    st: &Statement,
) -> Result<Control, RunError> {
    let a = read_float(machine, progs, st.a)?;
    // VM-8.1: NOT_F writes 1.0 when a == 0.0, so for +0 and -0; NaN gives 0.0.
    let is_zero = a == 0.0;
    write_slot(machine, progs, st.c, bool_slot(is_zero))?;
    Ok(NEXT)
}

/// `NOT_V` (VM-8.2): 1.0 when all three components equal 0.0.
pub(super) fn not_vector(
    machine: &mut Machine,
    progs: &Progs<'_>,
    st: &Statement,
) -> Result<Control, RunError> {
    let a = read_vec(machine, progs, st.a)?;
    // VM-8.2: NOT_V writes 1.0 when every component equals 0.0.
    let all_zero = a[0] == 0.0 && a[1] == 0.0 && a[2] == 0.0;
    write_slot(machine, progs, st.c, bool_slot(all_zero))?;
    Ok(NEXT)
}

/// `NOT_S` (VM-8.3): 1.0 when the string value is 0 or names an empty string.
///
/// A string value outside the table is an engine-allocated string resolved through `builtins`
/// (VM-8.3, PROGS-11.6, EDICT-13.1); its text decides whether it is empty (EDICT-13.2).
pub(super) fn not_string(
    machine: &mut Machine,
    progs: &Progs<'_>,
    builtins: &dyn Builtins,
    st: &Statement,
) -> Result<Control, RunError> {
    let value = read_slot(machine, progs, st.a)?.as_i32();
    let bytes = resolve_string(progs, builtins, value)
        .map_err(|()| machine.divergence(progs, Divergence::BadString { value }))?;
    // VM-8.3: NOT_S writes 1.0 when the value is 0 or the first byte is NUL.
    let empty = bytes.first().copied().unwrap_or(0) == 0;
    write_slot(machine, progs, st.c, bool_slot(empty))?;
    Ok(NEXT)
}

/// `NOT_ENT` and `NOT_FNC` (VM-8.4, VM-8.5): 1.0 when the 32-bit value is 0.
pub(super) fn not_bits(
    machine: &mut Machine,
    progs: &Progs<'_>,
    st: &Statement,
) -> Result<Control, RunError> {
    let a = read_slot(machine, progs, st.a)?;
    // VM-8.4, VM-8.5: NOT_ENT and NOT_FNC write 1.0 when the value's bits are 0.
    write_slot(machine, progs, st.c, bool_slot(a.bits() == 0))?;
    Ok(NEXT)
}

/// Whether a logical or bitwise opcode is the `AND` or the `OR` of its pair (VM-8.6, VM-9).
#[derive(Clone, Copy, Debug)]
pub(super) enum Connective {
    And,
    Or,
}

/// `AND` and `OR` (VM-8.6): both operands read as floats; -0 is zero, NaN is non-zero.
pub(super) fn logical(
    machine: &mut Machine,
    progs: &Progs<'_>,
    st: &Statement,
    connective: Connective,
) -> Result<Control, RunError> {
    let a = read_float(machine, progs, st.a)?;
    let b = read_float(machine, progs, st.b)?;
    // VM-8.6: AND is 1.0 when both floats are non-zero, OR when either is; a NaN is
    // non-zero and -0 is zero. Both operands are always read.
    let (ta, tb) = (a != 0.0, b != 0.0);
    let result = match connective {
        Connective::And => ta && tb,
        Connective::Or => ta || tb,
    };
    write_slot(machine, progs, st.c, bool_slot(result))?;
    Ok(NEXT)
}

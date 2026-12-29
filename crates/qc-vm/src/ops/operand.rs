// SPDX-License-Identifier: GPL-3.0-or-later

//! Reading and writing an instruction's operands, each a global slot that is checked.

use qc_progs::Progs;
use qc_types::Slot;

use crate::error::RunError;
use crate::exec;
use crate::machine::{Machine, add_slot};

/// The float value `1.0` and `0.0` as slots (VM notation).
pub(crate) const ONE: Slot = Slot::from_bits(0x3F80_0000);

pub(super) const ZERO: Slot = Slot::ZERO;

/// Reads operand slot `slot`, bounds-checked (VM-1.3, VM-1.4).
pub(crate) fn read_slot(machine: &Machine, progs: &Progs<'_>, slot: i32) -> Result<Slot, RunError> {
    machine
        .global(slot)
        .map_err(|e| exec::global_error(machine, progs, e))
}

/// Reads the float in operand slot `slot`, bounds-checked (VM-1.3, VM-1.4).
pub(super) fn read_float(machine: &Machine, progs: &Progs<'_>, slot: i32) -> Result<f32, RunError> {
    Ok(read_slot(machine, progs, slot)?.as_f32())
}

/// Reads the three floats of a vector operand, slots `slot`, `slot + 1`, `slot + 2`.
pub(super) fn read_vec(
    machine: &Machine,
    progs: &Progs<'_>,
    slot: i32,
) -> Result<[f32; 3], RunError> {
    let cells = machine
        .global3(slot)
        .map_err(|e| exec::global_error(machine, progs, e))?;
    Ok([cells[0].as_f32(), cells[1].as_f32(), cells[2].as_f32()])
}

/// Writes a slot to operand slot `slot`, bounds-checked (VM-1.4).
pub(crate) fn write_slot(
    machine: &mut Machine,
    progs: &Progs<'_>,
    slot: i32,
    value: Slot,
) -> Result<(), RunError> {
    machine
        .set_global(slot, value)
        .map_err(|e| exec::global_error(machine, progs, e))
}

/// Writes a float result to operand slot `slot`.
pub(super) fn write_float(
    machine: &mut Machine,
    progs: &Progs<'_>,
    slot: i32,
    value: f32,
) -> Result<(), RunError> {
    write_slot(machine, progs, slot, Slot::from_f32(value))
}

/// A float comparison result as the `1.0`/`0.0` slot it writes (VM-6.1).
pub(super) const fn bool_slot(value: bool) -> Slot {
    if value { ONE } else { ZERO }
}

/// `operand + i` as an operand slot, failing as a VM-1.4 error on overflow.
pub(crate) fn add_operand(
    machine: &Machine,
    progs: &Progs<'_>,
    operand: i32,
    i: i32,
) -> Result<i32, RunError> {
    add_slot(operand, i).map_err(|e| exec::global_error(machine, progs, e))
}

/// `usize` as `i32`, saturating; a slot index is always small here.
pub(super) fn i32_from(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

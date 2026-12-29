// SPDX-License-Identifier: GPL-3.0-or-later

//! Reading and writing the globals and fields that the engine itself uses, such as `self` and `origin`.

use qc_edict::EdictNumber;
use qc_edict::system::{SysField, SysGlobal};
use qc_types::Slot;
use qc_vm::Context;

use super::parms::checked_edict;
use crate::error::{BuiltinError, RuntimeError};

/// The slot of system global `global` in the loaded progs' game, Quake's own for Quake
/// (QW-1.5).
fn system_global_ofs(
    context: &mut Context<'_, '_>,
    global: SysGlobal,
) -> Result<i32, BuiltinError> {
    context
        .machine()
        .edicts()
        .layout()
        .system_defs()
        .global_slot(global)
        .and_then(|slot| i32::try_from(slot).ok())
        .ok_or_else(|| BuiltinError::from(RuntimeError::NoSystemGlobal(global)))
}

/// The slot of system field `field` in the loaded progs' game, Quake's own for Quake
/// (QW-1.5).
fn system_field_slot(
    context: &mut Context<'_, '_>,
    field: SysField,
) -> Result<usize, BuiltinError> {
    context
        .machine()
        .edicts()
        .layout()
        .system_defs()
        .field_slot(field)
        .ok_or_else(|| BuiltinError::from(RuntimeError::NoField(field)))
}

/// Reads system global `global`.
pub(super) fn read_system_global(
    context: &mut Context<'_, '_>,
    global: SysGlobal,
) -> Result<Slot, BuiltinError> {
    let ofs = system_global_ofs(context, global)?;
    context
        .machine()
        .global(ofs)
        .map_err(|_| BuiltinError::from(RuntimeError::NoSystemGlobal(global)))
}

/// Writes system global `global`.
pub(super) fn write_system_global(
    context: &mut Context<'_, '_>,
    global: SysGlobal,
    value: Slot,
) -> Result<(), BuiltinError> {
    let ofs = system_global_ofs(context, global)?;
    context
        .machine()
        .set_global(ofs, value)
        .map_err(|_| BuiltinError::from(RuntimeError::NoSystemGlobal(global)))
}

/// Writes a float to system global `global`.
pub(super) fn write_system_global_float(
    context: &mut Context<'_, '_>,
    global: SysGlobal,
    value: f32,
) -> Result<(), BuiltinError> {
    write_system_global(context, global, Slot::from_f32(value))
}

/// The entity value in system global `global` (`self`, `msg_entity`).
pub(super) fn read_system_global_entity(
    context: &mut Context<'_, '_>,
    global: SysGlobal,
) -> Result<i32, BuiltinError> {
    Ok(read_system_global(context, global)?.as_i32())
}

/// Reads the global `self` with the `G_EDICT` check (BUILTIN-2.9): a `self` that names no edict
/// is `invalid entity`.
pub(super) fn checked_self(context: &mut Context<'_, '_>) -> Result<EdictNumber, BuiltinError> {
    let value = read_system_global_entity(context, SysGlobal::SelfEntity)?;
    checked_edict(context, value)
}

/// Reads vector system global `global` (`v_forward`).
pub(super) fn read_system_vector(
    context: &mut Context<'_, '_>,
    global: SysGlobal,
) -> Result<[f32; 3], BuiltinError> {
    let ofs = system_global_ofs(context, global)?;
    let slots = context
        .machine()
        .global3(ofs)
        .map_err(|_| BuiltinError::from(RuntimeError::NoSystemGlobal(global)))?;
    Ok(slots.map(Slot::as_f32))
}

/// Writes vector system global `global` (`v_forward`, `v_right`, `v_up`) (BUILTIN-6.1).
pub(super) fn write_system_vector(
    context: &mut Context<'_, '_>,
    global: SysGlobal,
    value: [f32; 3],
) -> Result<(), BuiltinError> {
    let ofs = system_global_ofs(context, global)?;
    context
        .machine()
        .set_global3(ofs, value.map(Slot::from_f32))
        .map_err(|_| BuiltinError::from(RuntimeError::NoSystemGlobal(global)))
}

/// Reads scalar field `field` of edict `number`.
pub(super) fn read_field(
    context: &mut Context<'_, '_>,
    number: EdictNumber,
    field: SysField,
) -> Result<Slot, BuiltinError> {
    let slot = system_field_slot(context, field)?;
    context
        .machine()
        .edicts()
        .field(number, slot)
        .ok_or_else(|| BuiltinError::from(RuntimeError::NoField(field)))
}

/// Reads float field `field` of edict `number`.
pub(super) fn read_field_float(
    context: &mut Context<'_, '_>,
    number: EdictNumber,
    field: SysField,
) -> Result<f32, BuiltinError> {
    Ok(read_field(context, number, field)?.as_f32())
}

/// Reads vector field `field` of edict `number`: all three slots, or the error.
pub(super) fn read_field_vector(
    context: &mut Context<'_, '_>,
    number: EdictNumber,
    field: SysField,
) -> Result<[f32; 3], BuiltinError> {
    let slot = system_field_slot(context, field)?;
    let edicts = context.machine().edicts();
    let mut value = [0.0; 3];
    for (offset, cell) in value.iter_mut().enumerate() {
        *cell = slot
            .checked_add(offset)
            .and_then(|s| edicts.field(number, s))
            .ok_or_else(|| BuiltinError::from(RuntimeError::NoVectorField(field)))?
            .as_f32();
    }
    Ok(value)
}

/// Writes scalar field `field` of edict `number`.
fn write_field(
    context: &mut Context<'_, '_>,
    number: EdictNumber,
    field: SysField,
    value: Slot,
) -> Result<(), BuiltinError> {
    let slot = system_field_slot(context, field)?;
    context
        .machine()
        .edicts_mut()
        .set_field(number, slot, value)
        .map_err(|_| BuiltinError::from(RuntimeError::NoField(field)))
}

/// Writes float field `field` of edict `number`.
pub(super) fn write_field_float(
    context: &mut Context<'_, '_>,
    number: EdictNumber,
    field: SysField,
    value: f32,
) -> Result<(), BuiltinError> {
    write_field(context, number, field, Slot::from_f32(value))
}

/// Writes an integer-valued field (a string or entity value) of edict `number`.
pub(super) fn write_field_int(
    context: &mut Context<'_, '_>,
    number: EdictNumber,
    field: SysField,
    value: i32,
) -> Result<(), BuiltinError> {
    write_field(context, number, field, Slot::from_i32(value))
}

/// Writes vector field `field` of edict `number`: each slot that exists is written, and a
/// missing one is the error once all three are tried.
pub(super) fn write_field_vector(
    context: &mut Context<'_, '_>,
    number: EdictNumber,
    field: SysField,
    value: [f32; 3],
) -> Result<(), BuiltinError> {
    let slot = system_field_slot(context, field)?;
    let edicts = context.machine().edicts_mut();
    let mut written = true;
    for (offset, component) in value.into_iter().enumerate() {
        written &= slot.checked_add(offset).is_some_and(|s| {
            edicts
                .set_field(number, s, Slot::from_f32(component))
                .is_ok()
        });
    }
    if written {
        Ok(())
    } else {
        Err(BuiltinError::from(RuntimeError::NoVectorField(field)))
    }
}

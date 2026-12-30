// SPDX-License-Identifier: GPL-3.0-or-later

//! Reading a builtin's arguments, and writing its result.

use std::borrow::Cow;

use qc_edict::EdictNumber;
use qc_types::{EntityRef, PROGS_OFS_RETURN, PROGS_VECTOR_SLOTS, Slot, ofs_parm};
use qc_vm::Context;
use qc_vm::convert::float_to_int;

use crate::engine_state::EngineState;
use crate::error::{BuiltinError, FatalError, RuntimeError};

/// A builtin's parameters, `OFS_PARM0` to `OFS_PARM5`, by number (PROGS-18.1).
pub(super) const PARM0: u16 = 0;

pub(super) const PARM1: u16 = 1;

pub(super) const PARM2: u16 = 2;

pub(super) const PARM3: u16 = 3;

pub(super) const PARM4: u16 = 4;

pub(super) const PARM5: u16 = 5;

/// The global slot of parameter `n`, id's `OFS_PARM0 + 3n` (PROGS-18.1).
fn parm_slot(n: u16) -> Result<i32, BuiltinError> {
    let offset =
        ofs_parm(n).ok_or_else(|| BuiltinError::from(RuntimeError::NoParameter { number: n }))?;
    Ok(i32::from(offset))
}

/// Reads parameter `n`'s slot (`OFS_PARM0` + 3n), bounds-checked (VM-1.4).
pub(super) fn read_parm(context: &mut Context<'_, '_>, n: u16) -> Result<Slot, BuiltinError> {
    let slot = parm_slot(n)?;
    context
        .machine()
        .global(slot)
        .map_err(|_| BuiltinError::from(RuntimeError::ParameterOutOfRange))
}

/// Reads parameter `n` as a float.
pub(super) fn read_parm_float(context: &mut Context<'_, '_>, n: u16) -> Result<f32, BuiltinError> {
    Ok(read_parm(context, n)?.as_f32())
}

/// Reads parameter `n` as an integer, id's `G_FLOAT` then `(int)` (BUILTIN-2.1, BUILTIN-2.2).
pub(super) fn read_parm_int(context: &mut Context<'_, '_>, n: u16) -> Result<i32, BuiltinError> {
    Ok(float_to_int(read_parm_float(context, n)?))
}

/// Reads parameter `n` as a vector from its three slots, bounds-checked (VM-1.4).
pub(super) fn read_parm_vector(
    context: &mut Context<'_, '_>,
    n: u16,
) -> Result<[f32; 3], BuiltinError> {
    Ok(read_parm_slots(context, n)?.map(Slot::as_f32))
}

/// Reads the three slots of parameter `n`.
pub(super) fn read_parm_slots(
    context: &mut Context<'_, '_>,
    n: u16,
) -> Result<[Slot; PROGS_VECTOR_SLOTS], BuiltinError> {
    let slot = parm_slot(n)?;
    context
        .machine()
        .global3(slot)
        .map_err(|_| BuiltinError::from(RuntimeError::ParameterOutOfRange))
}

/// Reads the raw bits of parameter `n`, for an entity, string or field value.
pub(super) fn read_parm_raw(context: &mut Context<'_, '_>, n: u16) -> Result<i32, BuiltinError> {
    Ok(read_parm(context, n)?.as_i32())
}

/// Reads entity parameter `n` with the `G_EDICT` check (BUILTIN-2.7).
pub(super) fn read_parm_edict(
    context: &mut Context<'_, '_>,
    n: u16,
) -> Result<EdictNumber, BuiltinError> {
    let value = read_parm_raw(context, n)?;
    checked_edict(context, value)
}

/// Reads entity parameter `n` with the `G_EDICTNUM` check (BUILTIN-2.4).
pub(super) fn read_parm_edictnum(
    context: &mut Context<'_, '_>,
    n: u16,
) -> Result<EdictNumber, BuiltinError> {
    let value = read_parm_raw(context, n)?;
    entity_num_for(context, value)
}

impl EngineState {
    /// Resolves a string value to its text bytes, with the string check (BUILTIN-2.5, BUILTIN-2.8).
    ///
    /// Valid when it is 0 to `numstrings - 1` (a string-table offset, PROGS-11.3) or exactly an
    /// engine-made string's value (EDICT-13.1); every other value is `invalid string`.
    pub(super) fn resolve_string(
        &self,
        context: &Context<'_, '_>,
        value: i32,
    ) -> Result<Vec<u8>, BuiltinError> {
        if value >= 0 {
            // A string-table offset (BUILTIN-2.8): read up to its NUL (PROGS-11.1).
            return context
                .machine_view()
                .string(context.progs(), value)
                .map(Cow::into_owned)
                .ok_or_else(invalid_string);
        }
        // A negative value is an engine-made string (EDICT-13.3).
        self.strings
            .text(value)
            .map(<[u8]>::to_vec)
            .ok_or_else(invalid_string)
    }

    /// Reads string parameter `n` as its text, with the string check (BUILTIN-2.5, BUILTIN-2.8).
    pub(super) fn read_parm_string(
        &self,
        context: &mut Context<'_, '_>,
        n: u16,
    ) -> Result<Vec<u8>, BuiltinError> {
        let value = read_parm_raw(context, n)?;
        self.resolve_string(context, value)
    }

    /// The joined text of every string parameter from `first` to the last the call supplied
    /// (BUILTIN-7.3); each is checked (BUILTIN-2.5). Argument count decides how many (VM-14.1).
    pub(super) fn joined_string(
        &self,
        context: &mut Context<'_, '_>,
        first: u16,
    ) -> Result<Vec<u8>, BuiltinError> {
        let argc = context.machine().argc();
        let mut text = Vec::new();
        let last = u16::try_from(argc).unwrap_or(u16::MAX);
        for n in first..last {
            let value = read_parm_raw(context, n)?;
            let part = self.resolve_string(context, value)?;
            text.extend_from_slice(&part);
        }
        Ok(text)
    }

    /// [`Self::joined_string`] as `PF_VarString` makes it for the six builtins that read their text
    /// with it, `bprint`, `sprint`, `centerprint`, `dprint`, `error` and `objerror`: with a
    /// localization loaded, localized and formatted (RRE-1.9); with none, as it is (RRE-1.6).
    pub(super) fn var_string(
        &self,
        context: &mut Context<'_, '_>,
        first: u16,
    ) -> Result<Vec<u8>, BuiltinError> {
        if self.localization.is_empty() {
            return self.joined_string(context, first);
        }
        let argc = context.machine().argc();
        let last = u16::try_from(argc).unwrap_or(u16::MAX);
        let mut parms = Vec::new();
        for n in first..last {
            let value = read_parm_raw(context, n)?;
            parms.push(self.resolve_string(context, value)?);
        }
        Ok(self.localization.pf_var_string(&parms))
    }
}

/// A C string's bytes: `text` up to its first zero.
pub(super) fn cstr(text: &[u8]) -> &[u8] {
    text.split(|&b| b == 0).next().unwrap_or_default()
}

/// Checks an entity value as `G_EDICT`/`PROG_TO_EDICT` do (BUILTIN-2.7): a value that names no
/// edict (EDICT-1.9) is `invalid entity`; a value that names one is returned as its number.
///
/// Unlike [`entity_num_for`] this accepts an edict at or above `num_edicts` and a free one
/// (BUILTIN-2.7).
pub(super) fn checked_edict(
    context: &mut Context<'_, '_>,
    value: i32,
) -> Result<EdictNumber, BuiltinError> {
    context
        .machine_view()
        .edicts()
        .layout()
        .multiple_of_edict(EntityRef::from_bits(value))
        .map(EdictNumber::new)
        .ok_or_else(invalid_entity)
}

/// Turns an entity value into its number as `G_EDICTNUM`/`NUM_FOR_EDICT` do (BUILTIN-2.4,
/// BUILTIN-2.9): the `G_EDICT` check first (`invalid entity`), then `NUM_FOR_EDICT` (the fatal
/// error when the number is at or above `num_edicts`).
pub(super) fn entity_num_for(
    context: &mut Context<'_, '_>,
    value: i32,
) -> Result<EdictNumber, BuiltinError> {
    let number = checked_edict(context, value)?;
    if number.index() >= context.machine().edicts().num_edicts() {
        return Err(num_for_edict_bad());
    }
    Ok(number)
}

/// A field value's slot, checked to be a field slot of the progs (BUILTIN-8.3): `invalid
/// field` outside 0 to `entityfields - 1`.
pub(super) fn checked_field(
    context: &mut Context<'_, '_>,
    value: i32,
) -> Result<usize, BuiltinError> {
    let fields = context.machine().edicts().layout().entityfields();
    match usize::try_from(value) {
        Ok(slot) if slot < fields => Ok(slot),
        _ => Err(invalid_field()),
    }
}

/// The runtime error for an entity value that names no edict (BUILTIN-2.7, DIFF-6.6).
pub(super) fn invalid_entity() -> BuiltinError {
    BuiltinError::from(RuntimeError::InvalidEntity)
}

/// The runtime error for a string value that is neither in the table nor an engine string
/// (BUILTIN-2.5, DIFF-6.6).
fn invalid_string() -> BuiltinError {
    BuiltinError::from(RuntimeError::InvalidString)
}

/// The runtime error for a field index outside the progs' fields (BUILTIN-8.3, DIFF-6.6).
pub(super) fn invalid_field() -> BuiltinError {
    BuiltinError::from(RuntimeError::InvalidField)
}

/// The fatal error `NUM_FOR_EDICT: bad pointer` for an entity at or above `num_edicts`
/// (BUILTIN-2.4).
pub(super) fn num_for_edict_bad() -> BuiltinError {
    BuiltinError::from(FatalError::BadPointer)
}

/// Writes a result to `OFS_RETURN` (BUILTIN-1.4, PROGS-18).
fn write_return(context: &mut Context<'_, '_>, value: Slot) -> Result<(), BuiltinError> {
    context
        .machine()
        .set_global(i32::from(PROGS_OFS_RETURN), value)
        .map_err(|_| BuiltinError::from(RuntimeError::ReturnOutOfRange))
}

/// Writes a float result to `OFS_RETURN`.
pub(super) fn write_return_float(
    context: &mut Context<'_, '_>,
    value: f32,
) -> Result<(), BuiltinError> {
    write_return(context, Slot::from_f32(value))
}

/// Writes an integer-valued result (an entity, string or field value) to `OFS_RETURN`.
pub(super) fn write_return_int(
    context: &mut Context<'_, '_>,
    value: i32,
) -> Result<(), BuiltinError> {
    write_return(context, Slot::from_i32(value))
}

/// Writes a string value to `OFS_RETURN` (BUILTIN-7.4, BUILTIN-10.2).
pub(super) fn write_return_string(
    context: &mut Context<'_, '_>,
    value: i32,
) -> Result<(), BuiltinError> {
    write_return_int(context, value)
}

/// Writes an entity value (the edict's value) to `OFS_RETURN`.
pub(super) fn write_return_edict(
    context: &mut Context<'_, '_>,
    number: i32,
) -> Result<(), BuiltinError> {
    let value = context
        .machine()
        .edicts()
        .edict_num(number)
        .map_err(|_| invalid_entity())?;
    write_return(context, Slot::from(value))
}

/// Writes a vector result to `OFS_RETURN` (BUILTIN-1.4, PROGS-18).
pub(super) fn write_return_vector(
    context: &mut Context<'_, '_>,
    value: [f32; 3],
) -> Result<(), BuiltinError> {
    context
        .machine()
        .set_global3(i32::from(PROGS_OFS_RETURN), value.map(Slot::from_f32))
        .map_err(|_| BuiltinError::from(RuntimeError::ReturnOutOfRange))
}

/// Writes the first slot of parameter `n`.
pub(super) fn write_parm(
    context: &mut Context<'_, '_>,
    n: u16,
    value: Slot,
) -> Result<(), BuiltinError> {
    let slot = ofs_parm(n).ok_or(BuiltinError::Runtime(RuntimeError::ParameterOutOfRange))?;
    context
        .machine()
        .set_global(i32::from(slot), value)
        .map_err(|_| BuiltinError::from(RuntimeError::ParameterOutOfRange))
}

/// Writes vector parameter `n` (`OFS_PARM0 + 3n`), as a builtin writes through `G_VECTOR`.
pub(super) fn write_parm_vector(
    context: &mut Context<'_, '_>,
    n: u16,
    value: [f32; 3],
) -> Result<(), BuiltinError> {
    write_parm_slots(context, n, value.map(Slot::from_f32))
}

/// Writes the three slots of parameter `n`.
pub(super) fn write_parm_slots(
    context: &mut Context<'_, '_>,
    n: u16,
    slots: [Slot; PROGS_VECTOR_SLOTS],
) -> Result<(), BuiltinError> {
    let slot = ofs_parm(n).ok_or(BuiltinError::Runtime(RuntimeError::ParameterOutOfRange))?;
    context
        .machine()
        .set_global3(i32::from(slot), slots)
        .map_err(|_| BuiltinError::from(RuntimeError::ParameterOutOfRange))
}

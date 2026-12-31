// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_exec.c, PR_ExecuteProgram

//! Moving values: to a global (VM-10), from an entity's field (VM-11) and to one (VM-12).

use qc_edict::EdictNumber;
use qc_progs::{Progs, Statement};
use qc_types::{EntityRef, PointerRef, Slot};

use super::operand::{add_operand, i32_from, read_slot, write_slot};
use super::{Control, NEXT};
use crate::error::{Divergence, ErrorKind, FieldFault, RunError};
use crate::exec::ServerState;
use crate::machine::Machine;

/// `STORE_F`, `STORE_S`, `STORE_ENT`, `STORE_FLD`, `STORE_FNC` (VM-10.1, VM-10.4): copy the
/// 32-bit pattern of `a` to `b`; `c` is unused. The type in the name is not checked.
#[inline(always)]
pub(super) fn store_scalar(
    machine: &mut Machine,
    progs: &Progs<'_>,
    st: &Statement,
) -> Result<Control, RunError> {
    let value = read_slot(machine, progs, st.a)?;
    // VM-10.1, VM-10.3: a bit-exact copy, every NaN pattern and -0.0 included.
    write_slot(machine, progs, st.b, value)?;
    Ok(NEXT)
}

/// `STORE_V` (VM-10.2): copy slots a, a+1, a+2 to b, b+1, b+2 one at a time in order, so an
/// overlap sees the slots already written.
pub(super) fn store_vector(
    machine: &mut Machine,
    progs: &Progs<'_>,
    st: &Statement,
) -> Result<Control, RunError> {
    // VM-1.4: all six slots must be inside the globals; checked before any is written, so a
    // partly out-of-range store writes nothing (vector_partly_out_of_range).
    for i in 0..3_i32 {
        let _ = read_slot(machine, progs, add_operand(machine, progs, st.a, i)?)?;
        let _ = read_slot(machine, progs, add_operand(machine, progs, st.b, i)?)?;
    }
    for i in 0..3_i32 {
        let value = read_slot(machine, progs, add_operand(machine, progs, st.a, i)?)?;
        write_slot(machine, progs, add_operand(machine, progs, st.b, i)?, value)?;
    }
    Ok(NEXT)
}

/// Resolves the entity value in `a` and the field index in `b` to an edict number and a field
/// slot, failing with VM-11.4 when either is out of range.
#[inline(always)]
fn load_target(
    machine: &Machine,
    progs: &Progs<'_>,
    st: &Statement,
) -> Result<(EdictNumber, usize), RunError> {
    let entity = read_slot(machine, progs, st.a)?.as_i32();
    let field = read_slot(machine, progs, st.b)?.as_i32();
    // VM-11.4: a value that does not name an edict, or a field slot outside 0..entityfields,
    // fails.
    let number = machine
        .edicts
        .num_for_edict(EntityRef::from_bits(entity))
        .map_err(|_| machine.divergence(progs, Divergence::Load(FieldFault::NotAnEdict)))?;
    let field_index = usize::try_from(field)
        .ok()
        .filter(|f| *f < machine.edicts.layout().entityfields())
        .ok_or_else(|| machine.divergence(progs, Divergence::Load(FieldFault::FieldOutOfRange)))?;
    Ok((number, field_index))
}

/// `LOAD_F`, `LOAD_S`, `LOAD_ENT`, `LOAD_FLD`, `LOAD_FNC` (VM-11.1): copy one field slot to c.
#[inline(always)]
pub(super) fn load_scalar(
    machine: &mut Machine,
    progs: &Progs<'_>,
    st: &Statement,
) -> Result<Control, RunError> {
    let (number, field) = load_target(machine, progs, st)?;
    let value = machine
        .edicts
        .field(number, field)
        .ok_or_else(|| machine.divergence(progs, Divergence::Load(FieldFault::FieldSlotMissing)))?;
    write_slot(machine, progs, st.c, value)?;
    Ok(NEXT)
}

/// `LOAD_V` (VM-11.2): copy field slots b, b+1, b+2 to c, c+1, c+2.
pub(super) fn load_vector(
    machine: &mut Machine,
    progs: &Progs<'_>,
    st: &Statement,
) -> Result<Control, RunError> {
    let (number, field) = load_target(machine, progs, st)?;
    // The three field slots must all exist (VM-11.4): b+2 below entityfields.
    let last = field
        .checked_add(2)
        .filter(|f| *f < machine.edicts.layout().entityfields());
    if last.is_none() {
        return Err(machine.divergence(progs, Divergence::Load(FieldFault::VectorFieldOutOfRange)));
    }
    for i in 0..3_usize {
        let f = field.wrapping_add(i);
        let value = machine.edicts.field(number, f).ok_or_else(|| {
            machine.divergence(progs, Divergence::Load(FieldFault::FieldSlotMissing))
        })?;
        write_slot(
            machine,
            progs,
            add_operand(machine, progs, st.c, i32_from(i))?,
            value,
        )?;
    }
    Ok(NEXT)
}

/// `ADDRESS` (VM-12.1, VM-12.2, VM-12.3): write a pointer to field slot b of entity a.
#[inline(always)]
pub(super) fn address(
    machine: &mut Machine,
    progs: &Progs<'_>,
    server: ServerState,
    st: &Statement,
) -> Result<Control, RunError> {
    let entity = read_slot(machine, progs, st.a)?.as_i32();
    let field = read_slot(machine, progs, st.b)?.as_i32();
    // VM-12.2: ADDRESS on the world fails while the server is active, succeeds while loading.
    if entity == 0 && server == ServerState::Active {
        return Err(machine.run_error(progs, ErrorKind::AssignmentToWorld));
    }
    // VM-12.3: ADDRESS checks neither the field index nor whether the edict is free, but the
    // pointer must name a real field slot of a real edict to have meaning; resolve it.
    let number = machine
        .edicts
        .num_for_edict(EntityRef::from_bits(entity))
        .map_err(|_| machine.divergence(progs, Divergence::Pointer(FieldFault::NotAnEdict)))?;
    let field_index = usize::try_from(field)
        .ok()
        .filter(|f| *f < machine.edicts.layout().entityfields())
        .ok_or_else(|| {
            machine.divergence(progs, Divergence::Pointer(FieldFault::FieldOutOfRange))
        })?;
    let pointer = machine
        .edicts
        .layout()
        .pointer_value(number, field_index)
        .ok_or_else(|| {
            machine.divergence(progs, Divergence::Pointer(FieldFault::PointerOutOfRange))
        })?;
    write_slot(machine, progs, st.c, Slot::from(pointer))?;
    Ok(NEXT)
}

/// The edict number and field slot a pointer value names, by inverting EDICT-1.6.
fn pointer_target(machine: &Machine, pointer: PointerRef) -> Option<(EdictNumber, usize)> {
    machine
        .edicts
        .layout()
        .pointer_slot(pointer)
        .filter(|&(number, _)| number.index() < machine.edicts.num_edicts())
}

/// `STOREP_F`, `STOREP_S`, `STOREP_ENT`, `STOREP_FLD`, `STOREP_FNC` (VM-12.4): copy a to the
/// field slot the pointer in b names.
#[inline(always)]
pub(super) fn storep_scalar(
    machine: &mut Machine,
    progs: &Progs<'_>,
    st: &Statement,
) -> Result<Control, RunError> {
    let (number, field) = machine.pointer_field(progs, st.b)?;
    let value = read_slot(machine, progs, st.a)?;
    // The pointer names an edict's field slot (VM-12.4), so the write cannot miss.
    let _written = machine.edicts.set_field(number, field, value);
    Ok(NEXT)
}

/// `STOREP_V` (VM-12.4): copy a, a+1, a+2 to the pointer's field slot and the next two.
pub(super) fn storep_vector(
    machine: &mut Machine,
    progs: &Progs<'_>,
    st: &Statement,
) -> Result<Control, RunError> {
    let (number, field) = machine.pointer_field(progs, st.b)?;
    // VM-12.5: all three field slots must be of the one edict; checked before any write.
    let last = field
        .checked_add(2)
        .filter(|f| *f < machine.edicts.layout().entityfields());
    if last.is_none() {
        return Err(machine.divergence(
            progs,
            Divergence::Pointer(FieldFault::VectorPointerOutOfRange),
        ));
    }
    for i in 0..3_usize {
        let value = read_slot(
            machine,
            progs,
            add_operand(machine, progs, st.a, i32_from(i))?,
        )?;
        // A vector whose y or z would fall past the edict's last field drops that component.
        let _written = machine
            .edicts
            .set_field(number, field.wrapping_add(i), value);
    }
    Ok(NEXT)
}

impl Machine {
    /// Resolves the pointer in `operand` to an edict number and field slot (VM-12.4,
    /// VM-12.5).
    pub(crate) fn pointer_field(
        &self,
        progs: &Progs<'_>,
        operand: i32,
    ) -> Result<(EdictNumber, usize), RunError> {
        let pointer = read_slot(self, progs, operand)?.as_i32();
        // VM-12.5: a pointer that does not name a field slot of an edict fails without writing.
        pointer_target(self, PointerRef::from_bits(pointer)).ok_or_else(|| {
            self.divergence(progs, Divergence::Pointer(FieldFault::PointerNotAField))
        })
    }
}

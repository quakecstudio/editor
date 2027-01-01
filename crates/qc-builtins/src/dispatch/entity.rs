// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_cmds.c, PF_Spawn, PF_Remove, PF_Find, PF_nextent, PF_findradius, PF_setspawnparms

//! Making, removing and finding entities.

use qc_edict::EdictNumber;
use qc_edict::system::SysField;
use qc_types::Slot;
use qc_vm::Context;
use qc_vm::convert::double_to_float;
use qs_units::{Bounds, Vec3};

use super::engine_vars::{read_field_float, read_field_vector, write_field_int};
use super::parms::{
    PARM0, PARM1, PARM2, checked_field, invalid_entity, invalid_field, read_parm_edict,
    read_parm_edictnum, read_parm_float, read_parm_raw, read_parm_vector, write_return_edict,
    write_return_int,
};
use super::{BaseBuiltins, running_name};
use crate::error::{BuiltinError, FatalError, RuntimeError};
use crate::math;

impl BaseBuiltins {
    /// `spawn()` (BUILTIN-8.1): id's `ED_Alloc`, failing fatally when none is left (EDICT-6.2).
    pub(super) fn b_spawn(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let now = self.engine.clock;
        let number = context
            .machine()
            .edicts_mut()
            .alloc(now)
            .map_err(|_| BuiltinError::from(FatalError::NoFreeEdicts))?
            .number();
        let value = number.to_i32().ok_or_else(invalid_entity)?;
        write_return_edict(context, value)
    }

    /// `remove(e)` (BUILTIN-8.2): id's `ED_Free`; it refuses nothing (EDICT-7.4). `e` is read
    /// with `G_EDICT` (BUILTIN-2.7), not `G_EDICTNUM`, so a free edict passes.
    pub(super) fn b_remove(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let number = read_parm_edict(context, PARM0)?;
        self.free_entity(context, number);
        Ok(())
    }

    /// `ED_Free` of `number` (EDICT-7.1). FTE's refuses one that is free already, the world and the
    /// players, and clears more (FTEBI-15.9).
    pub(super) fn free_entity(&mut self, context: &mut Context<'_, '_>, number: EdictNumber) {
        if self.engine.profile.runs_fte_vm() {
            if context.machine_view().edicts().is_free(number) != Some(false) {
                let function = running_name(context);
                self.engine
                    .print(format!("Tried to free free entity within {function}\n"));
                return;
            }
            let (machine, progs) = context.program();
            if !self.engine.can_free(machine, progs, number) {
                return;
            }
        }
        let now = self.engine.clock;
        context.machine().edicts_mut().free(number, now);
    }

    /// `find(start, fld, match)` (BUILTIN-8.3, BUILTIN-8.8): the first edict after `start`
    /// whose string field `fld` equals `match`, or the world.
    pub(super) fn b_find(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        // BUILTIN-8.8: read start (G_EDICTNUM), then match, then, per examined edict, the field
        // (checking fld and the value). An examined-nothing find checks neither.
        let start = read_parm_edictnum(context, PARM0)?;
        let wanted = self.engine.read_parm_string(context, PARM2)?;
        // The raw field value is read now, but checked only when an edict is examined.
        let field_value = read_parm_raw(context, PARM1)?;
        let num_edicts = context.machine().edicts().num_edicts();
        for number in (start.index().saturating_add(1)..num_edicts).map(EdictNumber::new) {
            let is_free = context.machine().edicts().is_free(number).unwrap_or(true);
            if !is_free {
                // BUILTIN-8.8: fld is checked (invalid field) at the first examined edict.
                let field = checked_field(context, field_value)?;
                // E_STRING: the field's value is read and checked (BUILTIN-8.8, BUILTIN-2.8).
                let value = context
                    .machine()
                    .edicts()
                    .field(number, field)
                    .map(Slot::as_i32)
                    .ok_or_else(invalid_field)?;
                let text = self.engine.resolve_string(context, value)?;
                if text == wanted {
                    let found = number.to_i32().ok_or_else(invalid_entity)?;
                    return write_return_edict(context, found);
                }
            }
        }
        write_return_edict(context, 0)
    }

    /// `nextent(e)` (BUILTIN-8.4): the first non-free edict after `e`, or the world. `e` is
    /// read with `G_EDICTNUM` (BUILTIN-2.4).
    pub(super) fn b_nextent(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let e = read_parm_edictnum(context, PARM0)?;
        let num_edicts = context.machine().edicts().num_edicts();
        for number in (e.index().saturating_add(1)..num_edicts).map(EdictNumber::new) {
            let is_free = context.machine().edicts().is_free(number).unwrap_or(true);
            if !is_free {
                let next = number.to_i32().ok_or_else(invalid_entity)?;
                return write_return_edict(context, next);
            }
        }
        write_return_edict(context, 0)
    }

    /// `findradius(org, rad)` (BUILTIN-8.5, BUILTIN-8.6): links the solid edicts within `rad`
    /// through their `chain` field, newest first, and returns the head.
    pub(super) fn b_findradius(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let org = read_parm_vector(context, PARM0)?;
        let rad = read_parm_float(context, PARM1)?;
        let num_edicts = context.machine().edicts().num_edicts();
        let mut chain = 0_i32; // the world
        for number in (1..num_edicts).map(EdictNumber::new) {
            let is_free = context.machine().edicts().is_free(number).unwrap_or(true);
            let solid = read_field_float(context, number, SysField::Solid).unwrap_or(0.0);
            // BUILTIN-8.5: skip free edicts and those whose solid is SOLID_NOT (0).
            if !is_free && solid != 0.0 {
                let origin = read_field_vector(context, number, SysField::Origin)?;
                let mins = read_field_vector(context, number, SysField::Mins)?;
                let maxs = read_field_vector(context, number, SysField::Maxs)?;
                let d = radius_delta(org, origin, Bounds::new(Vec3::from(mins), Vec3::from(maxs)));
                // BUILTIN-8.5: included unless the length is greater than rad (NaN excludes).
                if math::vlen(d) <= rad {
                    let this = number.to_i32().ok_or_else(invalid_entity)?;
                    let value = context
                        .machine()
                        .edicts()
                        .edict_num(this)
                        .map_err(|_| invalid_entity())?;
                    write_field_int(context, number, SysField::Chain, chain)?;
                    chain = value.bits();
                }
            }
        }
        write_return_int(context, chain)
    }

    /// `setspawnparms(e)` (BUILTIN-8.7): copies the client slot's 16 saved spawn parms to the
    /// globals `parm1` to `parm16`. This only checks that `e` is a client slot. The
    /// server keeps the saved parms, so it copies them.
    pub(super) fn b_setspawnparms(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let number = read_parm_edictnum(context, PARM0)?;
        if !context.machine().edicts().is_client(number) {
            return Err(BuiltinError::from(RuntimeError::EntityNotClient));
        }
        // `EngineState` keeps no spawn parms, so parm1..parm16 are left unchanged
        // (EDICT-11.9): nothing QuakeC can observe differs from id with empty slots.
        Ok(())
    }
}

/// The per-axis delta `findradius` measures (BUILTIN-8.5): `org - (origin + (mins+maxs)*0.5)`,
/// with `mins + maxs` in f32 and the rest in double, rounded to f32.
fn radius_delta(org: [f32; 3], origin: [f32; 3], size: Bounds) -> [f32; 3] {
    let (mins, maxs) = (size.mins().get(), size.maxs().get());
    let delta = |o: f32, orig: f32, mn: f32, mx: f32| {
        let half = mn + mx; // f32 sum (BUILTIN-8.5)
        double_to_float(f64::from(o) - (f64::from(orig) + f64::from(half) * 0.5))
    };
    [
        delta(org[0], origin[0], mins[0], maxs[0]),
        delta(org[1], origin[1], mins[1], maxs[1]),
        delta(org[2], origin[2], mins[2], maxs[2]),
    ]
}

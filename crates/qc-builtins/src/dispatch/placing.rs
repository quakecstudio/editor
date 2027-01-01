// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_cmds.c, PF_setorigin, PF_setsize, PF_setmodel

//! Placing an entity: where it is, its size, its model and the way it faces.

use qc_edict::EdictNumber;
use qc_edict::system::SysField;
use qc_vm::Context;
use qc_vm::convert::{float_to_int, int_to_float};
use qs_units::{Bounds, Vec3};

use super::BaseBuiltins;
use super::engine_vars::{
    checked_self, read_field_float, read_field_vector, write_field_float, write_field_int,
    write_field_vector,
};
use super::parms::{PARM0, PARM1, PARM2, read_parm_edict, read_parm_raw, read_parm_vector};
use crate::engine_state::Precache;
use crate::error::{BuiltinError, RuntimeError};
use crate::math;

/// `FL_ITEM`, which widens the link box by 15 on x and y (EDICT-12.2).
const BUILTIN_FL_ITEM: i32 = 256;

impl BaseBuiltins {
    /// Links `number` into the area tree without touching triggers, writing `absmin`/`absmax`
    /// (EDICT-12.2, DIFF-5.7). Not for the world (0) or a free edict.
    pub(super) fn link_edict(
        &mut self,
        context: &mut Context<'_, '_>,
        number: EdictNumber,
    ) -> Result<(), BuiltinError> {
        if number == EdictNumber::WORLD {
            return Ok(());
        }
        if context.machine().edicts().is_free(number).unwrap_or(true) {
            return Ok(());
        }
        let origin = read_field_vector(context, number, SysField::Origin)?;
        let mins = read_field_vector(context, number, SysField::Mins)?;
        let maxs = read_field_vector(context, number, SysField::Maxs)?;
        let flags = float_to_int(read_field_float(context, number, SysField::Flags).unwrap_or(0.0));
        let (wx, wz) = if flags & BUILTIN_FL_ITEM != 0 {
            (15.0_f32, 0.0_f32)
        } else {
            (1.0, 1.0)
        };
        let widen = [wx, wx, wz];
        let absmin = [
            origin[0] + mins[0] - widen[0],
            origin[1] + mins[1] - widen[1],
            origin[2] + mins[2] - widen[2],
        ];
        let absmax = [
            origin[0] + maxs[0] + widen[0],
            origin[1] + maxs[1] + widen[1],
            origin[2] + maxs[2] + widen[2],
        ];
        write_field_vector(context, number, SysField::Absmin, absmin)?;
        write_field_vector(context, number, SysField::Absmax, absmax)
    }

    /// `setorigin(e, o)` (BUILTIN-9.1): set `e`'s `origin` to `o` and link it.
    pub(super) fn b_setorigin(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let number = read_parm_edict(context, PARM0)?;
        let origin = read_parm_vector(context, PARM1)?;
        write_field_vector(context, number, SysField::Origin, origin)?;
        self.link_edict(context, number)
    }

    /// `setsize(e, min, max)` (BUILTIN-9.2): checks `min <= max` per axis, then sets `mins`,
    /// `maxs`, `size` and links.
    pub(super) fn b_setsize(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let number = read_parm_edict(context, PARM0)?;
        let min = read_parm_vector(context, PARM1)?;
        let max = read_parm_vector(context, PARM2)?;
        // BUILTIN-9.2: fail before writing anything when min > max on any axis; NaN passes. FTE
        // takes any size (FTEBI-31.3).
        let is_checked = !self.engine.profile.starts_as_fte();
        if is_checked && min.iter().zip(&max).any(|(a, b)| a > b) {
            return Err(BuiltinError::from(RuntimeError::BackwardsBounds));
        }
        set_size(
            context,
            number,
            Bounds::new(Vec3::from(min), Vec3::from(max)),
        )?;
        self.link_edict(context, number)
    }

    /// `setmodel(e, m)` (BUILTIN-9.3, BUILTIN-9.4): fail when `m` is not precached; else set
    /// `model`, `modelindex` and the size from the model's bounds.
    pub(super) fn b_setmodel(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        // BUILTIN-2.9: e is read before m.
        let number = read_parm_edict(context, PARM0)?;
        let model_value = read_parm_raw(context, PARM1)?;
        let model_text = self.engine.resolve_string(context, model_value)?;
        let name = String::from_utf8_lossy(&model_text).into_owned();
        let Some(index) = self.engine.precache_index(Precache::Model, &name) else {
            return Err(BuiltinError::from(RuntimeError::NoPrecache { name }));
        };
        // BUILTIN-9.4: model is the string value itself (BUILTIN-2.6), not the list's copy.
        write_field_int(context, number, SysField::Model, model_value)?;
        let index_f = int_to_float(i32::try_from(index).unwrap_or(0));
        write_field_float(context, number, SysField::Modelindex, index_f)?;
        let bounds = self.engine.model_bounds_for(&name);
        // Set the size as setsize does, from the model's bounds (these never go backwards).
        set_size(
            context,
            number,
            Bounds::new(Vec3::from(bounds.mins), Vec3::from(bounds.maxs)),
        )?;
        self.link_edict(context, number)
    }

    /// `ChangeYaw()` (BUILTIN-15.4): turns `self`'s yaw toward `ideal_yaw` by at most
    /// `yaw_speed`.
    pub(super) fn b_changeyaw(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let self_num = checked_self(context)?;
        self.change_yaw(context, self_num).map(|_| ())
    }

    /// The `ChangeYaw` turn of BUILTIN-15.4 on edict `number`, returning the turn wanted
    /// before `yaw_speed` limits it, 0 when `self` already faces `ideal_yaw` (H2-4.7).
    pub(super) fn change_yaw(
        &mut self,
        context: &mut Context<'_, '_>,
        number: EdictNumber,
    ) -> Result<f32, BuiltinError> {
        let angles_y = read_field_vector(context, number, SysField::Angles)?[1];
        let ideal = read_field_float(context, number, SysField::IdealYaw)?;
        let yaw_speed = read_field_float(context, number, SysField::YawSpeed)?;
        let current = math::anglemod(angles_y);
        #[expect(
            clippy::float_cmp,
            reason = "spec BUILTIN-15.4: exact IEEE comparison of current and ideal_yaw"
        )]
        if current == ideal {
            return Ok(0.0);
        }
        let mut mv = ideal - current;
        // id tests `ideal_yaw > current` before each wrap; with the two unequal, that is
        // `mv > 0`, so only `mv >= 180` can take 360 off and only `mv <= -180` can add it.
        if mv >= 180.0 {
            mv -= 360.0;
        } else if mv <= -180.0 {
            mv += 360.0;
        }
        let turn = mv;
        // id's `if (move > speed) move = speed` and `if (move < -speed) move = -speed`. A NaN
        // move fails both of id's tests and is left as it is.
        if mv > 0.0 {
            mv = mv.min(yaw_speed);
        } else if !mv.is_nan() {
            mv = mv.max(-yaw_speed);
        }
        let new_y = math::anglemod(current + mv);
        let mut angles = read_field_vector(context, number, SysField::Angles)?;
        if let Some(cell) = angles.get_mut(1) {
            *cell = new_y;
        }
        write_field_vector(context, number, SysField::Angles, angles)?;
        Ok(turn)
    }
}

/// Writes `mins`, `maxs` and `size` of edict `number`, the writes `setsize` and `setmodel`
/// share (BUILTIN-9.2, BUILTIN-9.4).
pub(super) fn set_size(
    context: &mut Context<'_, '_>,
    number: EdictNumber,
    bounds: Bounds,
) -> Result<(), BuiltinError> {
    write_field_vector(context, number, SysField::Mins, bounds.mins().get())?;
    write_field_vector(context, number, SysField::Maxs, bounds.maxs().get())?;
    write_field_vector(context, number, SysField::Size, bounds.size().get())
}

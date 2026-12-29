// SPDX-License-Identifier: GPL-3.0-or-later

//! Hexen II's builtins that only compute.

use qc_edict::system::SysGlobal;
use qc_vm::Context;

use crate::dispatch::BaseBuiltins;
use crate::dispatch::engine_vars::{read_system_vector, write_system_vector};
use crate::dispatch::parms::{
    PARM0, PARM1, read_parm_float, read_parm_vector, write_return_float, write_return_string,
    write_return_vector,
};
use crate::error::BuiltinError;
use crate::{hexen2_math, math};

impl BaseBuiltins {
    /// The builtin `number` of Hexen II's that only computes (H2-4.2).
    pub(super) fn hexen2_math_builtin(
        &mut self,
        number: u32,
        context: &mut Context<'_, '_>,
    ) -> Option<Result<(), BuiltinError>> {
        let result = match number {
            9 => read_parm_vector(context, PARM0)
                .and_then(|v| write_return_vector(context, hexen2_math::normalize(v))),
            12 => read_parm_vector(context, PARM0)
                .and_then(|v| write_return_float(context, hexen2_math::vlen(v))),
            36 => read_parm_float(context, PARM0)
                .and_then(|f| write_return_float(context, hexen2_math::rint(f))),
            50 => read_parm_vector(context, PARM0)
                .and_then(|v| write_return_float(context, hexen2_math::vhlen(v))),
            61 => read_parm_float(context, PARM0)
                .and_then(|f| write_return_float(context, hexen2_math::cos(f))),
            62 => read_parm_float(context, PARM0)
                .and_then(|f| write_return_float(context, hexen2_math::sin(f))),
            84 => read_parm_float(context, PARM0)
                .and_then(|f| write_return_float(context, hexen2_math::sqrt(f))),
            91 => read_parm_vector(context, PARM0).and_then(|v| {
                let range = read_parm_vector(context, PARM1)?;
                write_return_vector(context, hexen2_math::concatv(v, range))
            }),
            94 => read_axes(context).and_then(|axes| {
                let factor = read_parm_vector(context, PARM0)?;
                write_return_vector(context, axes.v_factor(factor))
            }),
            95 => read_axes(context).and_then(|axes| {
                let min = read_parm_vector(context, PARM0)?;
                let max = read_parm_vector(context, PARM1)?;
                let draws =
                    [(); qc_types::PROGS_VECTOR_SLOTS].map(|()| self.engine.rng.next_rand());
                write_return_vector(context, axes.v_factorrange(min, max, draws))
            }),
            _ => return None,
        };
        Some(result)
    }

    /// `makevectors(ang)` (H2-4.22): id's, with Hexen II's `AngleVectors`.
    pub(super) fn h2_makevectors(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let ang = read_parm_vector(context, PARM0)?;
        let axes = hexen2_math::Axes::of_angles(ang);
        write_system_vector(context, SysGlobal::VForward, axes.forward)?;
        write_system_vector(context, SysGlobal::VRight, axes.right)?;
        write_system_vector(context, SysGlobal::VUp, axes.up)
    }

    /// `ftos(f)` (H2-4.5): id's text, in the next of Hexen II's buffers.
    pub(super) fn h2_ftos(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let f = read_parm_float(context, PARM0)?;
        let text = math::ftos(f).into_bytes();
        let value = self.engine.strings.set_temp_ring(text);
        write_return_string(context, value)
    }

    /// `vtos(v)` (H2-4.5): id's text, in the next of Hexen II's buffers.
    pub(super) fn h2_vtos(&mut self, context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let v = read_parm_vector(context, PARM0)?;
        let text = math::vtos(v).into_bytes();
        let value = self.engine.strings.set_temp_ring(text);
        write_return_string(context, value)
    }
}

/// `v_forward`, `v_right` and `v_up`, which `makevectors` leaves (H2-4.2).
fn read_axes(context: &mut Context<'_, '_>) -> Result<hexen2_math::Axes, BuiltinError> {
    Ok(hexen2_math::Axes {
        forward: read_system_vector(context, SysGlobal::VForward)?,
        right: read_system_vector(context, SysGlobal::VRight)?,
        up: read_system_vector(context, SysGlobal::VUp)?,
    })
}

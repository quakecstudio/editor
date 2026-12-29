// SPDX-License-Identifier: GPL-3.0-or-later

//! vkQuake's builtins for numbers.

use qc_vm::Context;

use super::BaseBuiltins;
use crate::dispatch::parms::{PARM0, PARM1, PARM2, read_parm_float, write_return_float};
use crate::error::BuiltinError;

/// Which of `min` and `max` (BUILTIN-18.15).
#[derive(Clone, Copy)]
pub(super) enum Extreme {
    Min,
    Max,
}

impl BaseBuiltins {
    /// `min(a, b, ...)` and `max(a, b, ...)`, vkQuake's `PF_min` and `PF_max` (BUILTIN-18.15):
    /// the first argument, replaced by each later one the call passed that is below it (above
    /// it), so a NaN is replaced only when it comes first.
    pub(super) fn b_extreme(
        context: &mut Context<'_, '_>,
        extreme: Extreme,
    ) -> Result<(), BuiltinError> {
        let mut r = read_parm_float(context, PARM0)?;
        let argc = u16::try_from(context.machine().argc()).unwrap_or(u16::MAX);
        for n in 1..argc {
            let v = read_parm_float(context, n)?;
            let replace = match extreme {
                Extreme::Min => r > v,
                Extreme::Max => r < v,
            };
            if replace {
                r = v;
            }
        }
        write_return_float(context, r)
    }

    /// `bound(min, value, max)`, vkQuake's `PF_bound` (BUILTIN-18.15): `value` lowered to
    /// `max`, then raised to `min`.
    pub(super) fn b_bound(context: &mut Context<'_, '_>) -> Result<(), BuiltinError> {
        let low = read_parm_float(context, PARM0)?;
        let mut value = read_parm_float(context, PARM1)?;
        let high = read_parm_float(context, PARM2)?;
        if value > high {
            value = high;
        }
        if value < low {
            value = low;
        }
        write_return_float(context, value)
    }

    /// A float builtin of one argument: `sin` (BUILTIN-18.31).
    pub(super) fn b_unary(
        context: &mut Context<'_, '_>,
        f: impl Fn(f32) -> f32,
    ) -> Result<(), BuiltinError> {
        let value = read_parm_float(context, PARM0)?;
        write_return_float(context, f(value))
    }

    /// A float builtin of two arguments: `pow` and `mod` (BUILTIN-18.31).
    pub(super) fn b_binary(
        context: &mut Context<'_, '_>,
        f: impl Fn(f32, f32) -> f32,
    ) -> Result<(), BuiltinError> {
        let a = read_parm_float(context, PARM0)?;
        let b = read_parm_float(context, PARM1)?;
        write_return_float(context, f(a, b))
    }
}

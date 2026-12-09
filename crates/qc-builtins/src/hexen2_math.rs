// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/pr_cmds.c, PF_random, PF_normalize, PF_vlen, PF_rint, PF_vhlen, PF_Cos, PF_Sin, PF_sqrt, PF_concatv, PF_v_factor, PF_v_factorrange

//! Hexen II's pure math builtins (H2-4.2), exact without an engine: those whose arithmetic
//! differs from id's, and those id's table does not have. As in [`crate::math`], each gives
//! the expression as uHexen2 writes it, `float` operations rounding to f32 and a `double`
//! making the expression double.

use core::f64::consts::PI;

use qc_vm::H2_RAND_MAX;
use qc_vm::convert::{double_to_float, double_to_int, int_to_float};

/// What `PF_rint` adds before truncating, the double `0.1` (H2-4.2).
///
/// `H2_RINT_BIAS` in H2-4 (`docs/spec/hexen2.md`).
const H2_RINT_BIAS: f64 = 0.1;

/// Degrees in a turn, for `PF_Cos` and `PF_Sin`'s `angle * M_PI * 2 / 360`.
const DEGREES_PER_TURN: f64 = 360.0;

/// `rand() * (1.0 / RAND_MAX)`, a double from 0 to 1 (H2-4.2).
fn unit(draw: u32) -> f64 {
    f64::from(draw) * (1.0 / f64::from(H2_RAND_MAX))
}

/// `DotProductDBL(v, v)`: each component made a double before it is multiplied.
fn dot_double(v: [f32; 3]) -> f64 {
    let [x, y, z] = v.map(f64::from);
    x * x + y * y + z * z
}

/// `random()`, `PF_random` (H2-4.2): `rand() * (1.0 / RAND_MAX)` rounded to a float.
#[must_use]
pub fn random(draw: u32) -> f32 {
    double_to_float(unit(draw))
}

/// `normalize(v)`, `PF_normalize` (H2-4.2): v over its length, the length and its inverse
/// doubles; 0 for a zero vector.
#[must_use]
pub fn normalize(v: [f32; 3]) -> [f32; 3] {
    let length = dot_double(v).sqrt();
    if length == 0.0 {
        return [0.0; qc_types::PROGS_VECTOR_SLOTS];
    }
    let inverse = 1.0 / length;
    v.map(|c| double_to_float(f64::from(c) * inverse))
}

/// `vlen(v)`, `PF_vlen` (H2-4.2): the length taken in doubles.
#[must_use]
pub fn vlen(v: [f32; 3]) -> f32 {
    double_to_float(dot_double(v).sqrt())
}

/// `vhlen(v)`, `PF_vhlen` (H2-4.2): the length of x and y alone, in doubles.
#[must_use]
pub fn vhlen(v: [f32; 3]) -> f32 {
    let [x, y, _] = v.map(f64::from);
    double_to_float((x * x + y * y).sqrt())
}

/// `rint(f)`, `PF_rint` (H2-4.2): `(f > 0) ? (int)(f + 0.1) : (int)(f - 0.1)`, so 2.5 is 2.
#[must_use]
pub fn rint(f: f32) -> f32 {
    let biased = if f > 0.0 {
        f64::from(f) + H2_RINT_BIAS
    } else {
        f64::from(f) - H2_RINT_BIAS
    };
    int_to_float(double_to_int(biased))
}

/// `angle * M_PI * 2 / 360`, rounded to the float `angle` it is stored in.
fn radians(degrees: f32) -> f64 {
    f64::from(double_to_float(
        f64::from(degrees) * PI * 2.0 / DEGREES_PER_TURN,
    ))
}

/// `cos(degrees)`, `PF_Cos` (H2-4.2).
#[must_use]
pub fn cos(degrees: f32) -> f32 {
    double_to_float(radians(degrees).cos())
}

/// `sin(degrees)`, `PF_Sin` (H2-4.2).
#[must_use]
pub fn sin(degrees: f32) -> f32 {
    double_to_float(radians(degrees).sin())
}

/// `sqrt(f)`, `PF_sqrt` (H2-4.2).
#[must_use]
pub fn sqrt(f: f32) -> f32 {
    double_to_float(f64::from(f).sqrt())
}

/// `concatv(v, range)`, `PF_concatv` (H2-4.2): each component held between `-range` and
/// `range`, the low bound tested first.
#[must_use]
pub fn concatv(v: [f32; 3], range: [f32; 3]) -> [f32; 3] {
    let mut result = v;
    for (c, r) in result.iter_mut().zip(range) {
        if *c < -r {
            *c = -r;
        }
        if *c > r {
            *c = r;
        }
    }
    result
}

/// The globals `makevectors` leaves, which `v_factor` and `v_factorrange` read.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Axes {
    /// `v_forward`.
    pub forward: [f32; 3],
    /// `v_right`.
    pub right: [f32; 3],
    /// `v_up`.
    pub up: [f32; 3],
}

impl Axes {
    /// `v_right * factor[0] + v_forward * factor[1] + v_up * factor[2]`, each component a float
    /// sum from the left (`PF_v_factor`, H2-4.2).
    #[must_use]
    pub fn v_factor(self, factor: [f32; 3]) -> [f32; 3] {
        let Self { forward, right, up } = self;
        [0, 1, 2].map(|i| {
            let pick = |v: [f32; 3]| v.get(i).copied().unwrap_or(0.0);
            pick(right) * factor[0] + pick(forward) * factor[1] + pick(up) * factor[2]
        })
    }

    /// `v_factorrange(min, max)`, `PF_v_factorrange` (H2-4.2): a factor from `min` to `max`,
    /// one draw a component x first, `(max - min) * num + min` in floats with `num` the draw
    /// rounded to a float, then [`Self::v_factor`] of it.
    #[must_use]
    pub fn v_factorrange(self, min: [f32; 3], max: [f32; 3], draws: [u32; 3]) -> [f32; 3] {
        let factor = [0, 1, 2].map(|i| {
            let pick = |v: [f32; 3]| v.get(i).copied().unwrap_or(0.0);
            let num = random(draws.get(i).copied().unwrap_or(0));
            (pick(max) - pick(min)) * num + pick(min)
        });
        self.v_factor(factor)
    }
}

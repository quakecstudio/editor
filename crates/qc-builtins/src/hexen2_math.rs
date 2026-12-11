// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/r_light.c, R_AnimateLight
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/mathlib.c, AngleVectors
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/pr_cmds.c, PF_lightstylevalue, PF_findradius, PF_random, PF_normalize, PF_vlen, PF_rint, PF_vhlen, PF_Cos, PF_Sin, PF_sqrt, PF_concatv, PF_v_factor, PF_v_factorrange, PF_makevectors, PF_matchAngleToSlope

//! Hexen II's pure math builtins (H2-4.2), exact without an engine: those whose arithmetic
//! differs from id's, and those id's table does not have. As in [`crate::math`], each gives
//! the expression as uHexen2 writes it, `float` operations rounding to f32 and a `double`
//! making the expression double.

use core::f64::consts::PI;

use qc_vm::H2_RAND_MAX;
use qc_vm::convert::{double_to_float, double_to_int, int_to_float};

use crate::math::{AngleTrig, DEGREES_PER_TURN, vectoangles};
use crate::mock::LIMIT_MAX_LIGHTSTYLES;

/// What `PF_rint` adds before truncating, the double `0.1` (H2-4.2).
///
/// `H2_RINT_BIAS` in H2-4 (`docs/spec/hexen2.md`).
const H2_RINT_BIAS: f64 = 0.1;

/// The double `0.5` that halves `mins + maxs` to the box's centre (H2-4.4).
const BOX_CENTRE: f64 = 0.5;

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

/// Whether an edict whose box is `mins` to `maxs` about `origin` is within `findradius`'s
/// radius of `org`, `rad_sq` being the radius squared in a float, `PF_findradius` (H2-4.4).
///
/// Each axis's distance to the box centre is taken as id's is, in doubles rounded to a float
/// `d`; `d * d` is summed in floats x first, and the edict is out as soon as the sum is greater
/// than `rad_sq`, so a NaN keeps it in.
#[must_use]
pub fn within_radius(
    org: [f32; 3],
    origin: [f32; 3],
    mins: [f32; 3],
    maxs: [f32; 3],
    rad_sq: f32,
) -> bool {
    let mut lensq = 0.0_f32;
    for (((o, centre), low), high) in org.into_iter().zip(origin).zip(mins).zip(maxs) {
        let half = f64::from(low + high) * BOX_CENTRE;
        let d = double_to_float(f64::from(o) - (f64::from(centre) + half));
        lensq += d * d;
        if lensq > rad_sq {
            return false;
        }
    }
    true
}

/// `MAX_STYLESTRING`: the client keeps a style's first 63 bytes and its terminator (H2-4.18).
const H2_MAX_STYLESTRING: usize = 64;
/// What `R_AnimateLight` gives a style with no letters, or a rate and none after it.
const H2_NO_STYLE: i32 = 256;
/// The brightness one letter step adds, `(map[v]-'a')*22`, and `lightstylevalue` divides by.
const H2_LIGHT_STEP: i32 = 22;
/// The rates in frames a second of a style starting `1`, `2` and `3`; a style without one
/// animates at the first.
const H2_STYLE_RATES: [f64; 3] = [10.0, 20.0, 30.0];

/// `lightstylevalue(style)`, `PF_lightstylevalue` (H2-4.18), of the style strings `styles` at
/// the client's time `time`: 0 for a style outside the array, else the value
/// `R_AnimateLight` left over 22, truncated.
#[must_use]
pub fn lightstyle_value(styles: &[Option<String>], style: i32, time: f64) -> f32 {
    let Some(map) = usize::try_from(style)
        .ok()
        .filter(|&i| i < LIMIT_MAX_LIGHTSTYLES)
        .map(|i| styles.get(i).and_then(Option::as_deref).unwrap_or_default())
    else {
        return 0.0;
    };
    let value = animate_light(map.as_bytes(), time);
    int_to_float(double_to_int(f64::from(value) / f64::from(H2_LIGHT_STEP)))
}

/// `d_lightstylevalue` of one style, `R_AnimateLight` (H2-4.18), at the client's time `time`:
/// the letter the clock picks, `(map[v]-'a')*22` with the `char` signed. The server's
/// `lightstylevalue` and the client's renderer both read it.
#[must_use]
pub fn animate_light(map: &[u8], time: f64) -> i32 {
    let map = map
        .get(..H2_MAX_STYLESTRING.saturating_sub(1))
        .unwrap_or(map);
    let letter = |i: usize| {
        map.get(i).map_or(H2_NO_STYLE, |&c| {
            i32::from(i8::from_ne_bytes([c]))
                .saturating_sub(i32::from(b'a'))
                .saturating_mul(H2_LIGHT_STEP)
        })
    };
    let locus = |rate: f64| usize::try_from(double_to_int(time * rate)).unwrap_or(0);
    let [default_rate, ..] = H2_STYLE_RATES;
    match map.first() {
        None => H2_NO_STYLE,
        Some(&c @ b'1'..=b'3') => {
            let rate = H2_STYLE_RATES
                .get(usize::from(c.saturating_sub(b'1')))
                .copied()
                .unwrap_or(default_rate);
            // No letters after the rate leave nothing to pick: no remainder of 0 frames.
            let frames = map.len().saturating_sub(1);
            match locus(rate).checked_rem(frames) {
                Some(v) => letter(v.saturating_add(1)),
                None => H2_NO_STYLE,
            }
        }
        Some(_) => letter(locus(default_rate).checked_rem(map.len()).unwrap_or(0)),
    }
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

/// The degrees `matchAngleToSlope` takes from `vectoangles`' pitch (H2-4.23).
const H2_SLOPE_PITCH: f32 = 90.0;

/// `DotProduct`, `x[0]*y[0] + x[1]*y[1] + x[2]*y[2]` in floats from the left.
fn dot(x: [f32; 3], y: [f32; 3]) -> f32 {
    let [x0, x1, x2] = x;
    let [y0, y1, y2] = y;
    x0 * y0 + x1 * y1 + x2 * y2
}

/// What `matchAngleToSlope(slope, actor)` leaves (H2-4.23): `OFS_RETURN`, the globals
/// `v_right` and `v_up`, and the actor's new pitch and roll.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlopeMatch {
    /// `vectoangles(slope)`, which it leaves in `OFS_RETURN`.
    pub angles: [f32; 3],
    /// `v_right` from the second `AngleVectors`.
    pub v_right: [f32; 3],
    /// `v_up` from the second `AngleVectors`.
    pub v_up: [f32; 3],
    /// The actor's `angles_x`.
    pub pitch: f32,
    /// The actor's `angles_z`.
    pub roll: f32,
}

impl SlopeMatch {
    /// `PF_matchAngleToSlope` of the slope's direction `slope` for an actor at `angles`
    /// (H2-4.23): the slope's pitch less 90 shared between the actor's pitch and roll by how
    /// far the slope's yaw is from the actor's facing.
    #[must_use]
    pub fn of(slope: [f32; 3], angles: [f32; 3]) -> Self {
        let old = Axes::of_angles(angles);
        let returned = vectoangles(slope);
        let [slope_pitch, slope_yaw, _] = returned;
        let pitch = slope_pitch - H2_SLOPE_PITCH;
        let new = Axes::of_angles([0.0, slope_yaw, 0.0]);
        let side = if dot(new.forward, old.right) < 0.0 {
            1.0
        } else {
            -1.0
        };
        let facing = dot(new.forward, old.forward);
        Self {
            angles: returned,
            v_right: new.right,
            v_up: new.up,
            pitch: facing * pitch,
            roll: (1.0 - facing.abs()) * pitch * side,
        }
    }
}

impl Axes {
    /// Hexen II's `AngleVectors` of `angles` (H2-4.22): id's sines, cosines, `forward` and
    /// `up`, and `right` as `-1 * (sr*sp*cy + cr*-sy)`, `-1 * (sr*sp*sy + cr*cy)` and
    /// `-1 * (sr*cp)`, the sum negated where id negates each term.
    #[must_use]
    pub fn of_angles(angles: [f32; 3]) -> Self {
        let trig = AngleTrig::of(angles);
        let AngleTrig {
            sy,
            cy,
            sp,
            cp,
            sr,
            cr,
        } = trig;
        #[expect(
            clippy::neg_multiply,
            reason = "spec H2-4.22: uHexen2's -1 * (...) form; the sign of a zero sum is its"
        )]
        let right = [
            -1.0 * ((sr * sp * cy) + (cr * -sy)),
            -1.0 * ((sr * sp * sy) + (cr * cy)),
            -1.0 * (sr * cp),
        ];
        Self {
            forward: trig.forward(),
            right,
            up: trig.up(),
        }
    }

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

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2005-2012 O.Sezer <sezero@users.sourceforge.net>
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/gl_rmain.c, R_DrawGlow, R_DrawAllGlows
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/gl_model.c, Mod_SetAliasModelExtraFlags

//! uHexen2's model glows (H2-22.11): a flare in front of a torch, a mana or a missile, added
//! over the frame, fading in with its distance and flickering with a light style.

use core::f64::consts::PI;
use qs_units::Vec3;

use qs_client::normalize_fast;

use super::{FLOAT_HEIGHT, FLOAT_RATE, Rotates, narrow, widen};
use crate::alias::whole;
use crate::sprite::Eye;
use crate::vector::sub;
use crate::{AXES, RGB};

/// "`radius = 20.0f`", and "`radius += 5.0f`" "`for mana, make it bit bigger`".
const RADIUS: f32 = 20.0;
const BIG_RADIUS: f32 = 5.0;
/// "`(1024.0f - distance) / 1024.0f`": the distance a flare is at its full intensity from.
const FULL_DISTANCE: f32 = 1024.0;
/// "`glTranslatef_fp (0.0f, 0.0f, 8.0f)`": a torch's flame above its origin.
const TORCH_LIFT: f32 = 8.0;
/// The Egyptian torch's flame, "`cos(e->angles[1]/180*M_PI)*8.0f`" out along its yaw and
/// "`16.0f`" up.
const EGYPT_REACH: f64 = 8.0;
const EGYPT_LIFT: f32 = 16.0;
/// "`/180*M_PI`".
const HALF_TURN_DEGREES: f32 = 180.0;
/// `TORCH_STYLE`, `MISSILE_STYLE` and `PULSE_STYLE`: "`Flicker`", "`Flicker`" and "`Slow
/// pulse`".
const TORCH_STYLE: usize = 1;
const MISSILE_STYLE: usize = 6;
const PULSE_STYLE: usize = 11;
/// "`i = (int)(cl.time*10)`": a style's letters step ten times a second.
const FLICKER_RATE: f64 = 10.0;
/// "`j = 256`" for a style of no letters.
const NO_STYLE: i32 = 256;
/// "`map[j] - 'a'`" and "`j = j * 22`".
const STYLE_ZERO: i32 = 97;
const STYLE_STEP: i32 = 22;
/// "`intensity *= ((float)j / 255.0f)`".
const STYLE_FULL: f32 = 255.0;
/// "`for (i = 16; i >= 0; i--)`" with "`a = i / 16.0f * M_PI * 2`": the rim's segments.
const RIM_SEGMENTS: u8 = 16;
const SEGMENTS: f32 = 16.0;

/// Whether a kind of glow is drawn: `gl_glows`, `gl_missile_glows` or `gl_other_glows` 0 or
/// not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlowSetting {
    /// 0: not drawn.
    Off,
    /// Set: drawn.
    On,
}

/// Which glows are drawn (H2-22.11), each setting's "`{"gl_glows", "0", CVAR_ARCHIVE}`",
/// "`{"gl_missile_glows", "1", CVAR_ARCHIVE}`" and "`{"gl_other_glows", "0", CVAR_ARCHIVE}`"
/// by default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glows {
    /// `gl_glows`: the torches' and flames'.
    pub torches: GlowSetting,
    /// `gl_missile_glows`: the missiles'.
    pub missiles: GlowSetting,
    /// `gl_other_glows`: the mana's.
    pub others: GlowSetting,
}

impl GlowSetting {
    /// The setting's `integer`: 0 off, any other on.
    #[must_use]
    pub const fn of(integer: i32) -> Self {
        if integer == 0 { Self::Off } else { Self::On }
    }
}

impl Default for Glows {
    fn default() -> Self {
        Self {
            torches: GlowSetting::Off,
            missiles: GlowSetting::On,
            others: GlowSetting::Off,
        }
    }
}

/// A model's `ex_flags` glow (H2-22.11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GlowKind {
    /// `XF_TORCH_GLOW`.
    Torch,
    /// `XF_TORCH_GLOW | XF_TORCH_GLOW_EGYPT`: "`egypt torch fix`".
    EgyptTorch,
    /// `XF_GLOW`.
    Other,
    /// `XF_MISSILE_GLOW`.
    Missile,
}

/// The test `Mod_SetAliasModelExtraFlags` puts a model's name to: "`!q_strncasecmp
/// (mod->name, name, count)`", and for one "`&& strlen(mod->name) == length`".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GlowName {
    name: &'static str,
    count: usize,
    length: Option<usize>,
}

const fn named(name: &'static str, count: usize) -> GlowName {
    GlowName {
        name,
        count,
        length: None,
    }
}

const TORCH: [f32; RGB] = [0.8, 0.4, 0.1];
const ORANGE: [f32; RGB] = [1.0, 0.75, 0.25];
const RED: [f32; RGB] = [1.0, 0.25, 0.25];
const GREEN: [f32; RGB] = [0.2, 0.8, 0.2];
const BLUE: [f32; RGB] = [0.25, 0.25, 1.0];

/// `Mod_SetAliasModelExtraFlags`' chain, in its order: each name, its glow and its
/// "`glow_color`" (whose fourth, the alpha, `GL_ONE, GL_ONE` does not read).
const GLOWS: [(GlowName, GlowKind, [f32; RGB]); 33] = [
    (named("models/rflmtrch", 15), GlowKind::Torch, TORCH),
    (named("models/cflmtrch", 15), GlowKind::Torch, TORCH),
    (named("models/castrch", 15), GlowKind::Torch, TORCH),
    (named("models/rometrch", 15), GlowKind::Torch, TORCH),
    (named("models/egtorch", 14), GlowKind::Torch, TORCH),
    (named("models/flame", 12), GlowKind::Torch, TORCH),
    (named("models/eflmtrch", 15), GlowKind::EgyptTorch, TORCH),
    (named("models/i_bmana", 14), GlowKind::Other, BLUE),
    (
        named("models/i_gmana", 14),
        GlowKind::Other,
        [0.25, 1.0, 0.25],
    ),
    (named("models/i_btmana", 15), GlowKind::Other, RED),
    (named("models/drgnball", 15), GlowKind::Missile, ORANGE),
    (
        named("models/eidoball", 15),
        GlowKind::Missile,
        [1.0, 0.55, 0.25],
    ),
    (named("models/lavaball", 15), GlowKind::Missile, ORANGE),
    (named("models/glowball", 15), GlowKind::Missile, ORANGE),
    (named("models/fireball", 15), GlowKind::Missile, RED),
    (named("models/famshot", 14), GlowKind::Missile, GREEN),
    (
        named("models/pestshot", 15),
        GlowKind::Missile,
        [0.2, 0.2, 0.2],
    ),
    (named("models/mumshot", 14), GlowKind::Missile, ORANGE),
    (
        named("models/scrbstp1", 15),
        GlowKind::Missile,
        [1.0, 0.75, 0.05],
    ),
    (
        named("models/scrbpbody", 16),
        GlowKind::Missile,
        [1.0, 0.75, 0.05],
    ),
    (named("models/iceshot2", 15), GlowKind::Missile, BLUE),
    (named("models/iceshot", 14), GlowKind::Missile, BLUE),
    (
        named("models/flaming", 14),
        GlowKind::Missile,
        [1.0, 0.75, 0.55],
    ),
    (
        named("models/sucwp1p", 14),
        GlowKind::Missile,
        [8.0, 0.2, 0.2],
    ),
    (named("models/sucwp2p", 14), GlowKind::Missile, GREEN),
    (named("models/goop", 11), GlowKind::Missile, [1.0, 0.8, 0.2]),
    (named("models/purfir1", 14), GlowKind::Missile, ORANGE),
    (named("models/golemmis", 15), GlowKind::Missile, RED),
    (
        GlowName {
            name: "models/shard",
            count: 12,
            length: Some(12),
        },
        GlowKind::Missile,
        RED,
    ),
    (named("models/shardice", 15), GlowKind::Missile, BLUE),
    (named("models/snakearr", 15), GlowKind::Missile, RED),
    (
        named("models/spit", 11),
        GlowKind::Missile,
        [0.25, 1.0, 0.25],
    ),
    (
        named("models/spike", 12),
        GlowKind::Missile,
        [1.0, 1.0, 1.0],
    ),
];

/// "`if ( !q_strncasecmp(clmodel->name, "models/i_btmana", 15))`": the mana whose flare is
/// bigger.
const BIG_MANA: GlowName = named("models/i_btmana", 15);

impl GlowName {
    /// C's `q_strncasecmp (model, name, count) == 0`: the first `count` characters the same
    /// but for case, ending together where one ends; then the length, where there is one.
    fn matches(self, model: &str) -> bool {
        let (model, name) = (model.as_bytes(), self.name.as_bytes());
        for i in 0..self.count {
            let a = model.get(i).copied().unwrap_or(0);
            let b = name.get(i).copied().unwrap_or(0);
            if !a.eq_ignore_ascii_case(&b) {
                return false;
            }
            if a == 0 {
                break;
            }
        }
        self.length.is_none_or(|length| model.len() == length)
    }
}

/// A Hexen II model's glow (H2-22.11).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Glow {
    kind: GlowKind,
    color: [f32; RGB],
    radius: f32,
}

/// Where a glowing entity is drawn: its origin, its yaw, whether its model turns, and the
/// time (H2-22.11).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GlowAt {
    pub(crate) origin: [f32; AXES],
    pub(crate) yaw: f32,
    pub(crate) rotates: Rotates,
    pub(crate) time: f32,
}

/// One corner of a glow's triangles: its position and its colour, added over the frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlowVertex {
    /// Its position in the world.
    pub position: [f32; AXES],
    /// Its colour.
    pub color: [f32; RGB],
}

impl Glow {
    /// The glow of the model named `name`, by `Mod_SetAliasModelExtraFlags`' first match;
    /// `None` for a model with none.
    pub(crate) fn of(name: &str) -> Option<Self> {
        let (_, kind, color) = GLOWS.iter().find(|(glow, ..)| glow.matches(name))?;
        let radius = if BIG_MANA.matches(name) {
            RADIUS + BIG_RADIUS
        } else {
            RADIUS
        };
        Some(Self {
            kind: *kind,
            color: *color,
            radius,
        })
    }

    /// `R_DrawGlow`'s fan as triangles, appended to `out`, for an entity `at` seen from
    /// `eye`, flickering by `style`'s letters: drawn when `glows` draws its kind and the eye
    /// is farther than the radius from the origin, its centre toward the eye by the radius,
    /// its rim of 17 points around the origin across the view, a torch's 8 up (an Egyptian
    /// torch's 8 out along its yaw and 16 up) and an `EF_ROTATE` model's floating.
    pub(crate) fn triangles<'a>(
        self,
        at: GlowAt,
        eye: &Eye,
        (glows, style): (Glows, &'a dyn Fn(usize) -> Option<&'a [u8]>),
        out: &mut Vec<GlowVertex>,
    ) {
        let (shown, flicker) = match self.kind {
            GlowKind::Torch | GlowKind::EgyptTorch => (glows.torches, TORCH_STYLE),
            GlowKind::Missile => (glows.missiles, MISSILE_STYLE),
            GlowKind::Other => (glows.others, PULSE_STYLE),
        };
        if shown == GlowSetting::Off {
            return;
        }
        let vp2 = sub(at.origin, eye.origin);
        let (toward, distance) = normalize_fast(Vec3::from(vp2));
        if distance <= self.radius || distance.is_nan() {
            return;
        }
        let mut shift = [0.0; AXES];
        match self.kind {
            GlowKind::Torch => shift[2] = TORCH_LIFT,
            GlowKind::EgyptTorch => {
                let yaw = f64::from(at.yaw / HALF_TURN_DEGREES) * PI;
                shift = [
                    narrow(yaw.cos() * EGYPT_REACH),
                    narrow(yaw.sin() * EGYPT_REACH),
                    EGYPT_LIFT,
                ];
            }
            GlowKind::Other | GlowKind::Missile => {}
        }
        if at.rotates == Rotates::Yes {
            let phase = f64::from(at.origin[0] + at.origin[1]) + f64::from(at.time) * FLOAT_RATE;
            shift[2] += narrow(phase.sin() * FLOAT_HEIGHT);
        }
        let intensity = (1.0 - (FULL_DISTANCE - distance) / FULL_DISTANCE).clamp(0.0, 1.0);
        let intensity = intensity * widen(flicker_of(style(flicker), at.time)) / STYLE_FULL;
        let mut position = at.origin;
        for ((p, t), s) in position.iter_mut().zip(toward.get()).zip(shift) {
            *p = *p - t * self.radius + s;
        }
        let centre = GlowVertex {
            position,
            color: self.color.map(|c| c * intensity),
        };
        let radius = f64::from(self.radius);
        let rim: Vec<GlowVertex> = (0..=RIM_SEGMENTS)
            .rev()
            .map(|i| {
                let a = f64::from(narrow(f64::from(f32::from(i) / SEGMENTS) * PI * 2.0));
                let mut position = at.origin;
                let across = eye.right.iter().zip(eye.up).zip(shift);
                for (p, ((r, u), s)) in position.iter_mut().zip(across) {
                    let on = f64::from(*p)
                        + f64::from(*r) * a.cos() * radius
                        + f64::from(u) * a.sin() * radius;
                    *p = narrow(on) + s;
                }
                GlowVertex {
                    position,
                    color: [0.0; RGB],
                }
            })
            .collect();
        for pair in rim.windows(2) {
            if let [from, to] = pair {
                out.extend([centre, *from, *to]);
            }
        }
    }
}

/// "`j = i % cl_lightstyle[STYLE].length`", "`j = cl_lightstyle[STYLE].map[j] - 'a'`",
/// "`j = j * 22`" for "`i = (int)(cl.time*10)`": the flicker of a style's letters at `time`;
/// "`j = 256`" for a style of none.
fn flicker_of(letters: Option<&[u8]>, time: f32) -> i32 {
    let Some(letters) = letters.filter(|l| !l.is_empty()) else {
        return NO_STYLE;
    };
    let step = whole(f64::from(time) * FLICKER_RATE);
    let letter = step
        .checked_rem(letters.len())
        .and_then(|n| letters.get(n))
        .copied()
        .unwrap_or(0);
    i32::from(letter)
        .wrapping_sub(STYLE_ZERO)
        .wrapping_mul(STYLE_STEP)
}

#[cfg(test)]
mod tests;

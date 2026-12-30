// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/view.c, V_CalcRoll, V_CalcBob, V_StartPitchDrift, V_StopPitchDrift, V_DriftPitch, V_ParseDamage, V_BonusFlash_f, V_SetContentsColor, V_CalcPowerupCshift, V_CalcBlend, V_UpdatePalette, BuildGammaTable, angledelta, CalcGunAngle, V_BoundOffsets, V_AddIdle, V_CalcViewRoll, V_CalcIntermissionRefdef, V_CalcRefdef, V_RenderView

//! The view (`docs/spec/engine/view.md`, VIEW-1 to VIEW-4): the roll and bob of movement,
//! the pitch drift toward the server's ideal pitch, the eye and the weapon each frame, and
//! the colour shifts blended over the view.
//!
//! Implements VIEW-1 to VIEW-4; [`hexen2`] Hexen II's differences, H2-25.

mod hexen2;

pub use self::hexen2::{Camera, Hexen2View, Motion};

use crate::client::{DynamicLightSettings, ModelIndex, Role};
use crate::particles::hexen2::normalize_fast;
use qc_builtins::math::anglemod;
use qc_vm::convert::{double_to_float, double_to_int, float_to_int, int_to_float};
use qs_bsp::{BSP_CONTENTS_EMPTY, BSP_CONTENTS_LAVA, BSP_CONTENTS_SLIME, BSP_CONTENTS_SOLID};
use qs_sim::angle_vectors;
use qs_units::{Axis, Vec3};

/// `cl_rollspeed`'s default (VIEW-1.1).
const DEFAULT_ROLLSPEED: f32 = 200.0;
/// `cl_rollangle`'s default (VIEW-1.1).
const DEFAULT_ROLLANGLE: f32 = 2.0;
/// `cl_bob`'s default (VIEW-1.2).
const DEFAULT_BOB: f32 = 0.02;
/// `cl_bobcycle`'s default (VIEW-1.2).
const DEFAULT_BOBCYCLE: f32 = 0.6;
/// `cl_bobup`'s default (VIEW-1.2).
const DEFAULT_BOBUP: f32 = 0.5;
/// `v_centermove`'s default (VIEW-2.2).
const DEFAULT_CENTERMOVE: f32 = 0.15;
/// `v_centerspeed`'s default (VIEW-2.1).
const DEFAULT_CENTERSPEED: f32 = 500.0;
/// `cl_forwardspeed`'s default (VIEW-2.2).
const DEFAULT_FORWARDSPEED: f32 = 200.0;
/// QuakeWorld's `V_DriftPitch`: "`fabs(cl.frames[...].cmd.forwardmove) < 200`", a number,
/// not `cl_forwardspeed` (VIEW-5.3).
const QUAKEWORLD_DRIFT_SPEED: f32 = 200.0;
/// `v_kicktime`'s default (VIEW-3.2).
const DEFAULT_KICKTIME: f32 = 0.5;
/// `v_kickroll`'s default (VIEW-4.1).
const DEFAULT_KICKROLL: f32 = 0.6;
/// `v_kickpitch`'s default (VIEW-4.1).
const DEFAULT_KICKPITCH: f32 = 0.6;
/// `v_ipitch_cycle`, `v_iyaw_cycle`, `v_iroll_cycle`'s defaults (VIEW-3.3), in pitch, yaw,
/// roll order.
const DEFAULT_IDLE_CYCLES: [f32; 3] = [1.0, 2.0, 0.5];
/// `v_ipitch_level`, `v_iyaw_level`, `v_iroll_level`'s defaults (VIEW-3.3), in pitch, yaw,
/// roll order.
const DEFAULT_IDLE_LEVELS: [f32; 3] = [0.3, 0.3, 0.1];
/// `gl_cshiftpercent`'s default (VIEW-4.6).
const DEFAULT_CSHIFTPERCENT: f32 = 100.0;
/// `viewsize`'s default, which lifts the weapon (VIEW-3.6).
const DEFAULT_VIEWSIZE: f32 = 100.0;
/// `SCR_CalcRefdef`'s view sizes: from 120 no bar, from 110 no inventory (VIEW-6.4).
pub const VIEWSIZE_NO_BAR: f32 = 120.0;
const VIEWSIZE_NO_INVENTORY: f32 = 110.0;
/// `sb_lines`: "`24; // no inventory`" and "`24+16+8`" (VIEW-6.4).
const BAR_LINES_SHORT: i32 = 24;
const BAR_LINES_FULL: i32 = 48;
/// `fov`'s default (VIEW-6.1).
const DEFAULT_FOV: f32 = 90.0;
/// QuakeWorld's `v_contentblend`'s default (VIEW-5.5).
const DEFAULT_CONTENTBLEND: f32 = 1.0;
/// QuakeWorld's `crosshaircolor`'s default (VIEW-6.3).
const DEFAULT_CROSSHAIRCOLOR: f32 = 79.0;
/// `SCR_CalcRefdef`'s bounds of `viewsize` and `fov` (VIEW-6.1).
const VIEWSIZE_BOUNDS: (f32, f32) = (30.0, 120.0);
const FOV_BOUNDS: (f32, f32) = (10.0, 170.0);
/// uHexen2's `SCR_CalcRefdef`: "`else if (scr_viewsize.integer > 130)`" (H2-25.15).
const HEXEN2_VIEWSIZE_BOUNDS: (f32, f32) = (30.0, 130.0);

/// Whose `SCR_CalcRefdef` bounds `viewsize` and `fov` (VIEW-6.1, H2-25.15).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RefdefBounds {
    /// id's: the values compared, `viewsize` up to 120.
    #[default]
    Quake,
    /// uHexen2's: each value's `integer` compared, `viewsize` up to 130.
    Hexen2,
}

impl RefdefBounds {
    /// The bounds of `viewsize`.
    const fn viewsize(self) -> (f32, f32) {
        match self {
            Self::Quake => VIEWSIZE_BOUNDS,
            Self::Hexen2 => HEXEN2_VIEWSIZE_BOUNDS,
        }
    }

    /// What the bounds are compared with: id's "`scr_viewsize.value < 30`" the value,
    /// uHexen2's "`scr_viewsize.integer < 30`" the value truncated toward zero.
    fn compared(self, value: f32) -> f32 {
        match self {
            Self::Quake => value,
            Self::Hexen2 => value.trunc(),
        }
    }
}
/// `crosshair 2`, QuakeWorld's drawn cross (VIEW-6.3).
const CROSSHAIR_CROSS: f32 = 2.0;
/// `Draw_Crosshair`: the character's offset back to its centre, `-4`, and the cross's, `- 3`
/// (VIEW-6.3).
const CROSSHAIR_CHAR_OFFSET: i32 = 4;
const CROSSHAIR_CROSS_OFFSET: i32 = 3;
/// The character `Draw_Character` draws for the crosshair, `'+'`.
const CROSSHAIR_CHAR: u8 = b'+';

/// `CSHIFT_CONTENTS` to `CSHIFT_POWERUP` (VIEW-4).
pub const VIEW_NUM_CSHIFTS: usize = 4;
const CSHIFT_CONTENTS: usize = 0;
const CSHIFT_DAMAGE: usize = 1;
const CSHIFT_BONUS: usize = 2;
const CSHIFT_POWERUP: usize = 3;

const IT_INVISIBILITY: i32 = 524_288;
const IT_INVULNERABILITY: i32 = 1_048_576;
const IT_SUIT: i32 = 2_097_152;
const IT_QUAD: i32 = 4_194_304;

/// `V_CalcBob`'s steady share of the bob, and the share that follows the cycle's sine
/// (VIEW-1.2).
const BOB_STEADY: f32 = 0.3;
const BOB_SWING: f32 = 0.7;
/// The bob's lowest and highest (VIEW-1.2).
const BOB_MIN: f32 = -7.0;
const BOB_MAX: f32 = 4.0;
/// Half a turn and a whole one, in degrees (VIEW-3.5).
pub(crate) const HALF_TURN: f32 = 180.0;
pub(crate) const FULL_TURN: f32 = 360.0;
/// A vector's components, `vec3_t`'s three (`mathlib.h`: "`typedef vec_t vec3_t[3];`").
pub(crate) const AXES: usize = 3;
/// The gamma table's entries, and its largest value (VIEW-4.7).
const GAMMA_ENTRIES: usize = 256;
const GAMMA_MAX: i32 = 255;
/// `BuildGammaTable`'s `(i + 0.5) / 255.5` and `255 * ... + 0.5` (VIEW-4.7).
const GAMMA_HALF: f64 = 0.5;
const GAMMA_SPAN: f64 = 255.5;
const GAMMA_SCALE: f64 = 255.0;
/// `V_ParseDamage`: each of the armor and blood bytes counts half (VIEW-4.1).
const DAMAGE_SHARE: f32 = 0.5;
/// `if (count < 10) count = 10;` (VIEW-4.1).
const DAMAGE_MIN_COUNT: f32 = 10.0;
/// How long the status bar's face shows pain, in seconds (VIEW-4.1).
const DAMAGE_FACE_TIME: f32 = 0.2;
/// The damage shift's percent per count, and its most (VIEW-4.1).
const DAMAGE_PERCENT_PER_COUNT: f32 = 3.0;
const DAMAGE_MAX_PERCENT: i32 = 150;
/// The damage shift's colour when armor took more, when some armor took it, and when
/// none did (VIEW-4.1).
const DAMAGE_ARMOR_COLOR: [i32; 3] = [200, 100, 100];
const DAMAGE_MIXED_COLOR: [i32; 3] = [220, 50, 50];
const DAMAGE_BLOOD_COLOR: [i32; 3] = [255, 0, 0];
/// `V_BonusFlash_f`'s shift (VIEW-4.2).
const BONUS_SHIFT: Shift = Shift::new([215, 186, 69], 50);
/// Hexen II's rider death at its seventh stage: white at 256 (H2-21.5).
const RIDER_SHIFT: Shift = Shift::new([255, 255, 255], 256);
/// `V_SetContentsColor`'s shifts: empty, lava, slime and water (VIEW-4.3).
const EMPTY_SHIFT: Shift = Shift::new([130, 80, 50], 0);
const LAVA_SHIFT: Shift = Shift::new([255, 80, 0], 150);
const SLIME_SHIFT: Shift = Shift::new([0, 25, 5], 150);
const WATER_SHIFT: Shift = Shift::new([130, 80, 50], 128);
/// `V_CalcPowerupCshift`'s shifts: quad, suit, invisibility and invulnerability (VIEW-4.4).
const QUAD_SHIFT: Shift = Shift::new([0, 0, 255], 30);
const SUIT_SHIFT: Shift = Shift::new([0, 255, 0], 20);
const INVISIBILITY_SHIFT: Shift = Shift::new([100, 100, 100], 100);
const INVULNERABILITY_SHIFT: Shift = Shift::new([255, 255, 0], 30);
/// `V_UpdatePalette`'s fade rates, in percent a second: damage and bonus (VIEW-4.5).
const DAMAGE_FADE: f64 = 150.0;
const BONUS_FADE: f64 = 100.0;
/// A percent's whole, and a colour channel's (VIEW-4.6).
const PERCENT: f32 = 100.0;
const CHANNEL_MAX: f32 = 255.0;
/// `V_CalcRefdef`'s nudge off the plane of a wall, `1.0/32` (VIEW-3.1).
const EYE_NUDGE: f32 = 1.0 / 32.0;
/// QuakeWorld's `V_CalcRefdef`'s nudge, "`add 1/16 in each axis`" (VIEW-5.1).
const QUAKEWORLD_EYE_NUDGE: f32 = 1.0 / 16.0;
/// QuakeWorld's view heights: "`+= 8; // gib view height`", "`-= 16; // corpse view height`"
/// and "`+= 22; // view height`" (VIEW-5.1).
const QUAKEWORLD_GIB_HEIGHT: f32 = 8.0;
const QUAKEWORLD_CORPSE_HEIGHT: f32 = -16.0;
const QUAKEWORLD_VIEW_HEIGHT: f32 = 22.0;
/// The roll of a dead player's view (VIEW-3.2).
const DEAD_ROLL: f32 = 80.0;
/// `V_BoundOffsets`: how far the eye may move from the entity, sideways, down and up
/// (VIEW-3.4).
const BOUND_SIDE: f32 = 14.0;
const BOUND_DOWN: f32 = 22.0;
const BOUND_UP: f32 = 30.0;
/// How much of the bob moves the weapon forward (VIEW-3.6).
const WEAPON_BOB: f32 = 0.4;
/// The smoothed step's climb, in units a second, and its largest lag (VIEW-3.7).
const STEP_SPEED: f32 = 80.0;
const STEP_MAX_LAG: f32 = 12.0;
/// `CalcGunAngle`: the share of the turn the weapon lags, its most, and its catch-up speed
/// in degrees a second (VIEW-3.5).
const GUN_LAG_SHARE: f32 = 0.4;
const GUN_LAG_MAX: f32 = 10.0;
const GUN_LAG_SPEED: f32 = 20.0;
/// The view sizes that lift the weapon, with each lift (VIEW-3.6).
const VIEWSIZE_LIFTS: [(f32, f32); 4] = [(110.0, 1.0), (100.0, 2.0), (90.0, 1.0), (80.0, 0.5)];

/// A colour shift, `cshift_t`: a colour and a percent (VIEW-4).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shift {
    /// `destcolor`.
    pub color: [i32; 3],
    /// `percent`, an `int` (VIEW-4.7).
    pub percent: i32,
}

impl Shift {
    /// A shift of `color` at `percent`.
    const fn new(color: [i32; 3], percent: i32) -> Self {
        Self { color, percent }
    }
}

/// Whether the player stands on the ground, `cl.onground`, for the pitch drift (VIEW-2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Footing {
    /// On the ground.
    OnGround,
    /// In the air.
    InAir,
}

/// The contents the eye is in, for the contents shift (VIEW-4.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Contents {
    /// `CONTENTS_EMPTY`.
    Empty,
    /// `CONTENTS_SOLID`: Quake's empty shift, QuakeWorld's slime (VIEW-5.5).
    Solid,
    /// `CONTENTS_LAVA`.
    Lava,
    /// `CONTENTS_SLIME`.
    Slime,
    /// Any other: water.
    Water,
}

impl Contents {
    /// A leaf's `contents` (BSP-6) as `V_SetContentsColor` tells them apart (VIEW-4.3): empty and
    /// solid their own, lava and slime theirs, any other water's.
    #[must_use]
    pub const fn of_leaf(contents: i32) -> Self {
        match contents {
            BSP_CONTENTS_EMPTY => Self::Empty,
            BSP_CONTENTS_SOLID => Self::Solid,
            BSP_CONTENTS_LAVA => Self::Lava,
            BSP_CONTENTS_SLIME => Self::Slime,
            _ => Self::Water,
        }
    }
}

/// The idle sway's settings (VIEW-3.3): `v_idlescale`, and each angle's cycle and level in
/// pitch, yaw, roll order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IdleSettings {
    /// `v_idlescale`.
    pub scale: f32,
    /// `v_ipitch_cycle`, `v_iyaw_cycle`, `v_iroll_cycle`.
    pub cycles: [f32; 3],
    /// `v_ipitch_level`, `v_iyaw_level`, `v_iroll_level`.
    pub levels: [f32; 3],
}

impl IdleSettings {
    /// `V_AddIdle`'s term for each angle at `time`, in pitch, yaw, roll order:
    /// `v_idlescale * sin (cl.time * cycle) * level` (VIEW-3.3).
    fn sway(&self, time: f32) -> [f32; 3] {
        let mut sway = [0.0; AXES];
        for ((s, cycle), level) in sway.iter_mut().zip(self.cycles).zip(self.levels) {
            *s = self.scale * double_to_float(f64::from(time * cycle).sin()) * level;
        }
        sway
    }

    /// `V_AddIdle` (VIEW-3.3): the idle sway added to `angles`' roll, then pitch, then yaw.
    fn add_idle(&self, angles: &mut [f32; 3], time: f32) {
        let [sp, sy, sr] = self.sway(time);
        angles[2] += sr;
        angles[0] += sp;
        angles[1] += sy;
    }
}

/// The crosshair's settings (VIEW-6.3): `crosshair`, `cl_crossx`, `cl_crossy`, and
/// QuakeWorld's `crosshaircolor`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CrosshairSettings {
    /// `crosshair`.
    pub crosshair: f32,
    /// `cl_crossx`, `cl_crossy`.
    pub offset: [f32; 2],
    /// `crosshaircolor`, a palette index.
    pub color: f32,
}

impl CrosshairSettings {
    /// The crosshair on a screen of `vrect`'s `[x, y, width, height]` (VIEW-6.3), under
    /// `rules`: none at `crosshair 0`. Quake's GLQuake draws `'+'` at the centre, "`if
    /// (crosshair.value) Draw_Character (scr_vrect.x + scr_vrect.width/2, scr_vrect.y +
    /// scr_vrect.height/2, '+');`"; QuakeWorld's `Draw_Crosshair` draws its cross at `crosshair
    /// 2` and otherwise the character centred, each moved by `cl_crossx` and `cl_crossy`.
    #[must_use]
    pub fn place(&self, vrect: [i32; 4], rules: Dialect) -> Option<Crosshair> {
        let settings = self;
        if settings.crosshair == 0.0 {
            return None;
        }
        let [x, y, width, height] = vrect;
        let cx = x.saturating_add(width.checked_div(2).unwrap_or(0));
        let cy = y.saturating_add(height.checked_div(2).unwrap_or(0));
        // `x + cl_crossx.value`: the int and the float added as floats, truncated back into
        // the int `Draw_Character` takes.
        let moved = |at: i32, by: f32| float_to_int(int_to_float(at) + by);
        let [dx, dy] = settings.offset;
        match rules {
            Dialect::Quake => Some(Crosshair::Char {
                x: cx,
                y: cy,
                ch: CROSSHAIR_CHAR,
            }),
            #[expect(
                clippy::float_cmp_const,
                reason = "spec VIEW-6.3: `if (crosshair.value == 2)` compares exactly"
            )]
            Dialect::QuakeWorld if settings.crosshair == CROSSHAIR_CROSS => {
                Some(Crosshair::Cross {
                    pixmap: CrossPixmap::QuakeWorld,
                    x: moved(cx.saturating_sub(CROSSHAIR_CROSS_OFFSET), dx),
                    y: moved(cy.saturating_sub(CROSSHAIR_CROSS_OFFSET), dy),
                    // `d_8to24table[(byte) crosshaircolor.value]`: the float converted to the
                    // byte, as C's conversion through an int wraps it.
                    color: u8::try_from(float_to_int(settings.color) & i32::from(u8::MAX))
                        .unwrap_or(0),
                })
            }
            Dialect::QuakeWorld => Some(Crosshair::Char {
                x: moved(cx.saturating_sub(CROSSHAIR_CHAR_OFFSET), dx),
                y: moved(cy.saturating_sub(CROSSHAIR_CHAR_OFFSET), dy),
                ch: CROSSHAIR_CHAR,
            }),
            Dialect::Hexen2 => settings.place_hexen2([moved(cx, dx), moved(cy, dy)]),
        }
    }
}

/// The view's settings (VIEW-6.2): each a cvar of `view.c` or `screen.c`, read each frame,
/// with id's default.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewSettings {
    /// `cl_rollspeed` (VIEW-1.1).
    pub rollspeed: f32,
    /// `cl_rollangle` (VIEW-1.1).
    pub rollangle: f32,
    /// `cl_bob` (VIEW-1.2).
    pub bob: f32,
    /// `cl_bobcycle` (VIEW-1.2).
    pub bobcycle: f32,
    /// `cl_bobup` (VIEW-1.2).
    pub bobup: f32,
    /// `v_centermove` (VIEW-2.2).
    pub centermove: f32,
    /// `v_centerspeed` (VIEW-2.1).
    pub centerspeed: f32,
    /// Hexen II's `v_centerrollspeed` (H2-25.4).
    pub centerrollspeed: f32,
    /// `cl_forwardspeed`, which Quake's pitch drift reads (VIEW-2.2).
    pub forwardspeed: f32,
    /// `v_kicktime` (VIEW-3.2).
    pub kicktime: f32,
    /// `v_kickroll` (VIEW-4.1).
    pub kickroll: f32,
    /// `v_kickpitch` (VIEW-4.1).
    pub kickpitch: f32,
    /// The idle sway (VIEW-3.3).
    pub idle: IdleSettings,
    /// `scr_ofsx`, `scr_ofsy`, `scr_ofsz` (VIEW-3.4).
    pub offsets: [f32; 3],
    /// `viewsize` (VIEW-3.6), bounded (VIEW-6.1).
    pub viewsize: f32,
    /// `fov` (VIEW-6.1), bounded.
    pub fov: f32,
    /// `gl_cshiftpercent` (VIEW-4.6).
    pub cshiftpercent: f32,
    /// QuakeWorld's `v_contentblend` (VIEW-5.5).
    pub contentblend: f32,
    /// `gamma` (VIEW-4.7).
    pub gamma: f32,
    /// The crosshair (VIEW-6.3).
    pub crosshair: CrosshairSettings,
    /// `lcd_x` and `lcd_yaw` (VIEW-6.8).
    pub lcd: LcdSettings,
    /// Hexen II's `gl_colored_dynamic_lights` and `gl_extra_dynamic_lights` (H2-20.3,
    /// H2-20.4).
    pub lights: DynamicLightSettings,
}

/// Quake's `lcd_x` and `lcd_yaw` (VIEW-6.8): how far apart, and how far turned from each
/// other, the two interleaved views are.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LcdSettings {
    /// `lcd_x`: each view's distance from the eye along `right`; 0 draws one view.
    pub x: f32,
    /// `lcd_yaw`: each view's turn from the eye's yaw.
    pub yaw: f32,
}

/// One of the two views of VIEW-6.8: where it is drawn from and which way it looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StereoEye {
    /// Its `r_refdef.vieworg`.
    pub origin: Vec3,
    /// Its `r_refdef.viewangles`.
    pub angles: [f32; 3],
}

/// The two views `V_RenderView` draws with `lcd_x` set (VIEW-6.8, VIEW-6.9).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stereo {
    /// The first, drawn on the even rows.
    pub even: StereoEye,
    /// The second, drawn on the odd rows.
    pub odd: StereoEye,
}

impl Default for ViewSettings {
    fn default() -> Self {
        Self {
            rollspeed: DEFAULT_ROLLSPEED,
            rollangle: DEFAULT_ROLLANGLE,
            bob: DEFAULT_BOB,
            bobcycle: DEFAULT_BOBCYCLE,
            bobup: DEFAULT_BOBUP,
            centermove: DEFAULT_CENTERMOVE,
            centerspeed: DEFAULT_CENTERSPEED,
            centerrollspeed: hexen2::DEFAULT_CENTERROLLSPEED,
            forwardspeed: DEFAULT_FORWARDSPEED,
            kicktime: DEFAULT_KICKTIME,
            kickroll: DEFAULT_KICKROLL,
            kickpitch: DEFAULT_KICKPITCH,
            idle: IdleSettings {
                scale: 0.0,
                cycles: DEFAULT_IDLE_CYCLES,
                levels: DEFAULT_IDLE_LEVELS,
            },
            offsets: [0.0; AXES],
            viewsize: DEFAULT_VIEWSIZE,
            fov: DEFAULT_FOV,
            cshiftpercent: DEFAULT_CSHIFTPERCENT,
            contentblend: DEFAULT_CONTENTBLEND,
            gamma: 1.0,
            crosshair: CrosshairSettings {
                crosshair: 0.0,
                offset: [0.0; 2],
                color: DEFAULT_CROSSHAIRCOLOR,
            },
            lcd: LcdSettings::default(),
            lights: DynamicLightSettings::default(),
        }
    }
}

impl ViewSettings {
    /// `SCR_CalcRefdef`'s bounds (VIEW-6.1): "`if (scr_viewsize.value < 30) Cvar_Set
    /// ("viewsize","30");`" and up to 120, and `fov` from 10 to 170, or by `bounds` uHexen2's
    /// (H2-25.15); each setting moved, with its new value, for the host to set as `Cvar_Set`
    /// does.
    #[must_use]
    pub fn bound(&mut self, bounds: RefdefBounds) -> Vec<(&'static str, f32)> {
        let mut moved = Vec::new();
        for (name, value, (low, high)) in [
            ("viewsize", &mut self.viewsize, bounds.viewsize()),
            ("fov", &mut self.fov, FOV_BOUNDS),
        ] {
            let compared = bounds.compared(*value);
            let bounded = if compared < low {
                low
            } else if compared > high {
                high
            } else {
                continue;
            };
            *value = bounded;
            moved.push((name, bounded));
        }
        moved
    }

    /// `V_CalcRoll (angles, velocity)` with `cl_rollangle` and `cl_rollspeed` (VIEW-1.1).
    #[must_use]
    pub fn calc_roll(&self, angles: [f32; 3], velocity: Vec3) -> f32 {
        let (_, right, _) = angle_vectors(angles);
        let side = velocity.dot(right);
        let sign = if side < 0.0 { -1.0 } else { 1.0 };
        let side = side.abs();
        let value = if side < self.rollspeed {
            side * self.rollangle / self.rollspeed
        } else {
            self.rollangle
        };
        value * sign
    }

    /// `V_CalcBob` (VIEW-1.2), of the float `cl.time`.
    #[must_use]
    pub fn calc_bob(&self, time: f32, velocity: Vec3) -> f32 {
        let whole = float_to_int(time / self.bobcycle);
        let cycle = time - int_to_float(whole) * self.bobcycle;
        self.bob_of_cycle(cycle, velocity)
    }

    /// `V_CalcBob`'s bob from `cycle`, `t - (int)(t/cl_bobcycle.value)*cl_bobcycle.value` of
    /// its clock `t`, for `velocity` (VIEW-1.2, VIEW-5.2).
    fn bob_of_cycle(&self, cycle: f32, velocity: Vec3) -> f32 {
        let mut cycle = cycle / self.bobcycle;
        let pi = double_to_float(core::f64::consts::PI);
        cycle = if cycle < self.bobup {
            pi * cycle / self.bobup
        } else {
            pi + pi * (cycle - self.bobup) / (1.0 - self.bobup)
        };
        let [vx, vy, _] = velocity.get();
        let speed = double_to_float(f64::from(vx * vx + vy * vy).sqrt());
        let bob = speed * self.bob;
        let bob = bob * BOB_STEADY + bob * BOB_SWING * double_to_float(f64::from(cycle).sin());
        bob.clamp(BOB_MIN, BOB_MAX)
    }
}

/// What the crosshair draws (VIEW-6.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Crosshair {
    /// `Draw_Character (x, y, ch)`.
    Char {
        /// Its left edge.
        x: i32,
        /// Its top edge.
        y: i32,
        /// The character, `'+'`.
        ch: u8,
    },
    /// The GL cross: QuakeWorld's 8 by 8 `crosshair` texture, or Hexen II's pixmap, drawn 16
    /// by 16 from `(x - 4, y - 4)`, its texels times palette colour `color`.
    Cross {
        /// Whose texture.
        pixmap: CrossPixmap,
        /// `x` of `glVertex2f (x - 4, y - 4)`.
        x: i32,
        /// `y` of it.
        y: i32,
        /// `crosshaircolor` as a palette index.
        color: u8,
    },
}

/// Which `view.c` builds the view (VIEW-5, H2-25): Quake's, QuakeWorld's or Hexen II's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialect {
    /// `WinQuake/view.c`.
    Quake,
    /// `QW/client/view.c`.
    QuakeWorld,
    /// uHexen2's `engine/hexen2/view.c`.
    Hexen2,
}

impl Dialect {
    /// `V_ParseDamage`'s normalized direction of `v`: `VectorNormalize`'s, or Hexen II's
    /// `VectorNormalizeFast`, of `Q_rsqrt` (H2-25.13).
    fn normalize(self, v: Vec3) -> Vec3 {
        match self {
            Self::Hexen2 => normalize_fast(v).0,
            Self::Quake | Self::QuakeWorld => v.normalize().0,
        }
    }
}

/// Whose cross texture `Draw_Crosshair` draws (VIEW-6.3, H2-25.14).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CrossPixmap {
    /// QuakeWorld's 8 by 8 `cs_data`, palette colour 254.
    QuakeWorld,
    /// uHexen2's 32 by 32 `cs_data` pixmap, white, its solid texels' alpha 224.
    Hexen2,
}

/// What QuakeWorld's view reads of its client besides Quake's input (VIEW-5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuakeWorldView {
    /// `view_message->flags`' `PF_DEAD` and `PF_GIB`.
    pub body: Body,
    /// `cl.spectator`.
    pub role: Role,
    /// `onground` as the last player move left it, which `V_CalcBob` reads (VIEW-5.2).
    pub moved: Footing,
}

/// The `viewsize` the view rectangle is made for, and whether an intermission shows (VIEW-6.4):
/// GLQuake's `SCR_CalcRefdef` makes an intermission "always full screen", QuakeSpasm's only
/// leaves it no status bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ViewSize {
    /// Not an intermission: the bounded `viewsize`.
    Playing(f32),
    /// `cl.intermission` set, with the bounded `viewsize`.
    Intermission(f32),
}

impl Default for ViewSize {
    fn default() -> Self {
        Self::Playing(DEFAULT_VIEWSIZE)
    }
}

impl ViewSize {
    /// GLQuake's `sb_lines`, how many rows of the bar this view size leaves (VIEW-6.4):
    /// "`if (size >= 120) sb_lines = 0; // no status bar at all`", "`else if (size >= 110)
    /// sb_lines = 24; // no inventory`", "`else sb_lines = 24+16+8;`", and 0 in an
    /// intermission. QuakeSpasm's `Sbar_Draw` draws by the same `scr_viewsize` steps, "`check
    /// viewsize instead of sb_lines`" (HUD-1.1).
    #[must_use]
    pub fn bar_lines(self) -> i32 {
        match self {
            Self::Intermission(_) => 0,
            Self::Playing(size) if size >= VIEWSIZE_NO_BAR => 0,
            Self::Playing(size) if size >= VIEWSIZE_NO_INVENTORY => BAR_LINES_SHORT,
            Self::Playing(_) => BAR_LINES_FULL,
        }
    }
}

/// The own player's body in the frame read last, by `PF_DEAD` and `PF_GIB` (VIEW-5.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Body {
    /// Neither flag.
    #[default]
    Alive,
    /// `PF_DEAD`.
    Dead,
    /// `PF_GIB`, "PF_GIB will also set PF_DEAD".
    Gibbed,
}

/// The view state the client keeps between frames (VIEW-2, VIEW-3, VIEW-4): `cl`'s, which a
/// new level clears, and `view.c`'s globals and statics, which last the whole run.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewState {
    /// `cl.cshifts`.
    pub shifts: [Shift; VIEW_NUM_CSHIFTS],
    /// `v_dmg_time`, `v_dmg_roll`, `v_dmg_pitch` (VIEW-3.2), globals.
    pub dmg_time: f32,
    dmg_roll: f32,
    dmg_pitch: f32,
    /// `cl.faceanimtime` (VIEW-4.1).
    pub faceanimtime: f32,
    /// `cl.nodrift`, `cl.pitchvel`, `cl.driftmove`, `cl.laststop` (VIEW-2).
    pub nodrift: bool,
    pitchvel: f32,
    /// Hexen II's `cl.rollvel` (H2-25.4).
    rollvel: f32,
    driftmove: f32,
    laststop: f32,
    /// `CalcGunAngle`'s statics `oldyaw` and `oldpitch` (VIEW-3.5).
    gun_lag: (f32, f32),
    /// `V_CalcRefdef`'s static `oldz` (VIEW-3.7).
    oldz: f32,
    /// `cshift_empty`, which `v_cshift` changes (VIEW-4.9).
    empty: Shift,
    /// QuakeWorld's `V_CalcBob`'s statics `bobtime` and `bob` (VIEW-5.2).
    bobtime: f64,
    bob: f32,
    /// The global `right` that `V_CalcRoll` last wrote (VIEW-6.8).
    right: Vec3,
    /// The `svc_damage` messages read, wrapping, for an agent waiting for damage (AGPLAY-3.3).
    damage_read: u32,
    /// The last [`HITS_KEPT`] of them, oldest first (AGPLAY-2.14).
    hits: std::collections::VecDeque<Damage>,
}

/// How many of the last `svc_damage` messages [`ViewState::hits_since`] keeps (AGPLAY-2.14).
pub const HITS_KEPT: usize = 16;

/// What a `svc_damage` told the player: the damage its armour took, the damage its health took,
/// and the point it came from (VIEW-4.1, AGPLAY-2.14).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Damage {
    /// The armor byte.
    pub armor: i32,
    /// The blood byte.
    pub blood: i32,
    /// Where it came from.
    pub from: Vec3,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            shifts: [Shift::default(); VIEW_NUM_CSHIFTS],
            dmg_time: 0.0,
            dmg_roll: 0.0,
            dmg_pitch: 0.0,
            faceanimtime: 0.0,
            // `memset (&cl, 0, sizeof(cl))`: the drift is on from the start (VIEW-2.4).
            nodrift: false,
            pitchvel: 0.0,
            rollvel: 0.0,
            driftmove: 0.0,
            laststop: 0.0,
            gun_lag: (0.0, 0.0),
            oldz: 0.0,
            empty: EMPTY_SHIFT,
            bobtime: 0.0,
            bob: 0.0,
            right: Vec3::ZERO,
            damage_read: 0,
            hits: std::collections::VecDeque::new(),
        }
    }
}

/// What `V_DriftPitch` reads of the client and the frame (VIEW-2.2, VIEW-5.3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drift {
    /// `cl.time`.
    pub time: f32,
    /// `host_frametime`.
    pub frametime: f32,
    /// `cl.onground`, or QuakeWorld's `view_message->onground`; in the air while a demo plays.
    pub footing: Footing,
    /// The move's `forwardmove`: Quake's `cl.cmd`, QuakeWorld's last command sent.
    pub forwardmove: f32,
    /// Whose `view.c`, and the pitch it drifts toward.
    pub rules: DriftRules,
}

/// Whose `V_DriftPitch` (VIEW-2.2, VIEW-5.3), with what it drifts toward.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DriftRules {
    /// Quake's, toward `cl.idealpitch`, counting a move from `cl_forwardspeed`.
    Quake {
        /// `cl.idealpitch`.
        idealpitch: f32,
    },
    /// QuakeWorld's, toward 0, "`delta = 0 - cl.viewangles[PITCH];`", counting a move from 200.
    QuakeWorld,
    /// Hexen II's (H2-25.3), toward `cl.idealpitch`, held while flying or passing through
    /// walls, counting a move from `cl.v.hasted` times `cl_forwardspeed`, less 10.
    Hexen2 {
        /// `cl.idealpitch`.
        idealpitch: f32,
        /// `cl.v.movetype`.
        motion: Motion,
        /// `cl.v.hasted`.
        hasted: f32,
    },
}

/// What `V_ParseDamage` reads (VIEW-4.1): the message's bytes and point, and the view entity's
/// origin and angles, QuakeWorld's `cl.simorg` and `cl.simangles`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// The armor byte.
    pub armor: i32,
    /// The blood byte.
    pub blood: i32,
    /// Where the damage came from.
    pub from: Vec3,
    /// The view entity's origin.
    pub origin: Vec3,
    /// The view entity's angles.
    pub angles: [f32; 3],
}

/// What a frame's view is built from (VIEW-3.1): the view entity and the client's data.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewInput {
    /// The client's clock, `cl.time`.
    pub time: f32,
    /// The host's frame, `host_frametime`.
    pub frametime: f32,
    /// `cl.time - cl.oldtime`, Quake's `steptime` (VIEW-3.7).
    pub steptime: f32,
    /// The view entity's origin; QuakeWorld's `cl.simorg`.
    pub origin: Vec3,
    /// The view entity's angles, which VIEW-3.1 turns to the view.
    pub entity_angles: [f32; 3],
    /// `cl.viewangles`; QuakeWorld's `cl.simangles`.
    pub viewangles: [f32; 3],
    /// `cl.velocity` (CLIENT-5.3); QuakeWorld's `cl.simvel`.
    pub velocity: Vec3,
    /// `cl.viewheight`.
    pub viewheight: f32,
    /// `cl.punchangle`.
    pub punchangle: [f32; 3],
    /// `cl.onground`; QuakeWorld's `view_message->onground`.
    pub onground: Footing,
    /// Whether the player is dead: Quake's `STAT_HEALTH`, Hexen II's `cl.v.health`, at most 0
    /// (VIEW-3.2, H2-25.1).
    pub body: Body,
    /// `cl.intermission` is on.
    pub intermission: bool,
    /// The model index of `STAT_WEAPON` and `STAT_WEAPONFRAME`.
    pub weapon: (usize, i32),
    /// Whose view this is.
    pub game: ViewGame,
}

/// Whose `view.c` builds the frame, with what each reads beyond Quake's input.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum ViewGame {
    /// Quake's (VIEW-3).
    #[default]
    Quake,
    /// QuakeWorld's (VIEW-5).
    QuakeWorld(QuakeWorldView),
    /// Hexen II's (H2-25).
    Hexen2(Hexen2View),
}

impl ViewGame {
    /// `V_CalcBob`'s bob (VIEW-1.2), or Hexen II's 1 while flying (H2-25.5).
    fn bob(self, input: &ViewInput, settings: &ViewSettings) -> f32 {
        match self {
            Self::Hexen2(h2) => h2.bob(input, settings),
            Self::Quake | Self::QuakeWorld(_) => settings.calc_bob(input.time, input.velocity),
        }
    }

    /// `V_BoundOffsets`' bounds below and above the entity (VIEW-3.4, H2-25.7).
    const fn bounds(self) -> (f32, f32) {
        match self {
            Self::Hexen2(_) => hexen2::BOUNDS,
            Self::Quake | Self::QuakeWorld(_) => (BOUND_DOWN, BOUND_UP),
        }
    }

    /// How far `viewsize` lifts the weapon (VIEW-3.6, H2-25.7).
    fn weapon_lift(self, viewsize: f32) -> f32 {
        match self {
            Self::Hexen2(_) => hexen2::weapon_lift(viewsize),
            Self::Quake | Self::QuakeWorld(_) => viewsize_lift(viewsize),
        }
    }
}

/// Where the eye is and what the weapon shows (VIEW-3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Refdef {
    /// `r_refdef.vieworg`.
    pub origin: Vec3,
    /// `r_refdef.viewangles`, pitch, yaw, roll.
    pub angles: [f32; 3],
    /// The view entity's angles as VIEW-3.1 sets them.
    pub entity_angles: [f32; 3],
    /// The weapon: its model index (0 for none), origin, angles and frame.
    pub weapon: Weapon,
    /// `r_refdef.fov_x`, "`r_refdef.fov_x = scr_fov.value;`" (VIEW-6.1).
    pub fov_x: f32,
}

impl Default for Refdef {
    fn default() -> Self {
        Self {
            origin: Vec3::from([0.0; AXES]),
            angles: [0.0; AXES],
            entity_angles: [0.0; AXES],
            weapon: Weapon::default(),
            fov_x: DEFAULT_FOV,
        }
    }
}

/// `cl.viewent`: the weapon in the player's hands (VIEW-3.5, VIEW-3.6).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Weapon {
    /// Its model index, 0 for none.
    pub model: ModelIndex,
    /// Its origin.
    pub origin: Vec3,
    /// Its angles.
    pub angles: [f32; 3],
    /// Its frame.
    pub frame: i32,
    /// How far up the view is at this moment of the player's walk.
    pub bob: f32,
}

/// `angledelta (a)`: `a` wrapped into -180 to 180 (VIEW-3.5).
#[must_use]
pub fn angledelta(a: f32) -> f32 {
    let a = anglemod(a);
    if a > HALF_TURN { a - FULL_TURN } else { a }
}

/// The gamma table (VIEW-4.7): `(int) (255 * pow ((i + 0.5) / 255.5, gamma) + 0.5)` clamped.
#[must_use]
pub fn gamma_table(gamma: f32) -> [u8; GAMMA_ENTRIES] {
    let mut table = [0_u8; GAMMA_ENTRIES];
    for (i, entry) in table.iter_mut().enumerate() {
        #[expect(
            clippy::float_cmp,
            reason = "spec VIEW-4.7: gamma 1 is the identity, tested exactly as id does"
        )]
        if gamma == 1.0 {
            *entry = u8::try_from(i).unwrap_or(u8::MAX);
            continue;
        }
        let base = (f64::from(u8::try_from(i).unwrap_or(u8::MAX)) + GAMMA_HALF) / GAMMA_SPAN;
        let inf = float_to_int(double_to_float(
            GAMMA_SCALE * base.powf(f64::from(gamma)) + GAMMA_HALF,
        ));
        *entry = u8::try_from(inf.clamp(0, GAMMA_MAX)).unwrap_or(u8::MAX);
    }
    table
}

impl ViewState {
    /// The `svc_damage` messages read so far, wrapping (AGPLAY-3.3).
    #[must_use]
    pub const fn damage_read(&self) -> u32 {
        self.damage_read
    }

    /// The `svc_damage` messages read after the count [`Self::damage_read`] was `since`, of the
    /// last [`HITS_KEPT`], oldest first (AGPLAY-2.14).
    #[must_use]
    pub fn hits_since(&self, since: u32) -> Vec<Damage> {
        let new = usize::try_from(self.damage_read.wrapping_sub(since)).unwrap_or(usize::MAX);
        let skip = self.hits.len().saturating_sub(new);
        self.hits.iter().skip(skip).copied().collect()
    }

    /// The state a new level starts with, `CL_ClearState`'s `memset (&cl, 0, sizeof(cl))`:
    /// `cl`'s fields cleared, `view.c`'s globals and statics kept (VIEW-4.9), and the hits an
    /// agent reads (AGPLAY-2.14) kept.
    #[must_use]
    pub fn cleared(&self) -> Self {
        Self {
            dmg_time: self.dmg_time,
            dmg_roll: self.dmg_roll,
            dmg_pitch: self.dmg_pitch,
            gun_lag: self.gun_lag,
            oldz: self.oldz,
            empty: self.empty,
            bobtime: self.bobtime,
            bob: self.bob,
            // AGPLAY-2.14: the hits read are the client's run's, which an agent reads across levels.
            damage_read: self.damage_read,
            hits: self.hits.clone(),
            ..Self::default()
        }
    }

    /// `V_cshift_f` (VIEW-4.9): `v_cshift`'s words, each `atoi`'d, the colour and the percent
    /// of `cshift_empty`.
    pub fn set_empty_shift(&mut self, color: [i32; 3], percent: i32) {
        self.empty = Shift::new(color, percent);
    }

    /// `V_StartPitchDrift` (VIEW-2.1), with `v_centerspeed`.
    pub fn start_pitch_drift(&mut self, time: f32, settings: &ViewSettings) {
        #[expect(
            clippy::float_cmp,
            reason = "spec VIEW-2.1: nothing happens when laststop is exactly the current time"
        )]
        if self.laststop == time {
            return;
        }
        if self.nodrift || self.pitchvel == 0.0 {
            self.pitchvel = settings.centerspeed;
            self.nodrift = false;
            self.driftmove = 0.0;
        }
    }

    /// `V_StopPitchDrift` (VIEW-2.1).
    pub fn stop_pitch_drift(&mut self, time: f32) {
        self.laststop = time;
        self.nodrift = true;
        self.pitchvel = 0.0;
    }

    /// `V_DriftPitch` (VIEW-2.2, VIEW-2.3, VIEW-5.3): moves `viewangles[PITCH]` toward
    /// the ideal pitch as `drift` says.
    pub fn drift_pitch(
        &mut self,
        drift: &Drift,
        viewangles: &mut [f32; 3],
        settings: &ViewSettings,
    ) {
        let Drift {
            time,
            frametime,
            footing,
            forwardmove,
            rules,
        } = *drift;
        let held = match rules {
            DriftRules::Hexen2 { motion, .. } => motion.holds_drift(),
            DriftRules::Quake { .. } | DriftRules::QuakeWorld => false,
        };
        if footing == Footing::InAir || held {
            self.driftmove = 0.0;
            self.pitchvel = 0.0;
            return;
        }
        if self.nodrift {
            // Quake's `cl_forwardspeed.value`, QuakeWorld's `200`, Hexen II's
            // "`(cl.v.hasted*cl_forwardspeed.value)-10`" (H2-25.3).
            let speed = match rules {
                DriftRules::Quake { .. } => settings.forwardspeed,
                DriftRules::QuakeWorld => QUAKEWORLD_DRIFT_SPEED,
                DriftRules::Hexen2 { hasted, .. } => {
                    hexen2::drift_speed(hasted, settings.forwardspeed)
                }
            };
            if forwardmove.abs() < speed {
                self.driftmove = 0.0;
            } else {
                self.driftmove += frametime;
            }
            if self.driftmove > settings.centermove {
                self.start_pitch_drift(time, settings);
            }
            return;
        }
        let idealpitch = match rules {
            DriftRules::Quake { idealpitch } | DriftRules::Hexen2 { idealpitch, .. } => idealpitch,
            DriftRules::QuakeWorld => 0.0,
        };
        let delta = idealpitch - viewangles[0];
        if delta == 0.0 {
            self.pitchvel = 0.0;
            return;
        }
        let mut mv = frametime * self.pitchvel;
        self.pitchvel += frametime * settings.centerspeed;
        if delta > 0.0 {
            if mv > delta {
                self.pitchvel = 0.0;
                mv = delta;
            }
            viewangles[0] += mv;
        } else {
            if mv > -delta {
                self.pitchvel = 0.0;
                mv = -delta;
            }
            viewangles[0] -= mv;
        }
    }

    /// `V_ParseDamage`'s effect (VIEW-4.1): `armor` and `blood` bytes and the `from` point,
    /// against the view entity's origin and angles (QuakeWorld's `cl.simorg` and
    /// `cl.simangles`).
    pub fn damage(&mut self, time: f32, hit: &Hit, dialect: Dialect, settings: &ViewSettings) {
        self.count_damage(time, hit);
        self.feel_damage(hit, dialect, settings);
    }

    /// The part of it that the status bar and an agent know of.
    pub(crate) fn count_damage(&mut self, time: f32, hit: &Hit) {
        self.faceanimtime = time + DAMAGE_FACE_TIME;
        self.damage_read = self.damage_read.wrapping_add(1);
        if self.hits.len() >= HITS_KEPT {
            self.hits.pop_front();
        }
        self.hits.push_back(Damage {
            armor: hit.armor,
            blood: hit.blood,
            from: hit.from,
        });
    }

    /// The part of it that the player sees and feels.
    pub(crate) fn feel_damage(&mut self, hit: &Hit, dialect: Dialect, settings: &ViewSettings) {
        let Hit {
            armor,
            blood,
            from,
            origin,
            angles,
        } = *hit;
        let count = int_to_float(blood) * DAMAGE_SHARE + int_to_float(armor) * DAMAGE_SHARE;
        let count = count.max(DAMAGE_MIN_COUNT);
        let damage = &mut self.shifts[CSHIFT_DAMAGE];
        // `percent += 3*count`: the int plus the float, truncated back into the int (VIEW-4.7).
        damage.percent =
            float_to_int(int_to_float(damage.percent) + DAMAGE_PERCENT_PER_COUNT * count)
                .clamp(0, DAMAGE_MAX_PERCENT);
        damage.color = if armor > blood {
            DAMAGE_ARMOR_COLOR
        } else if armor != 0 {
            DAMAGE_MIXED_COLOR
        } else {
            DAMAGE_BLOOD_COLOR
        };
        let dir = dialect.normalize(from - origin);
        let (forward, right, _) = angle_vectors(angles);
        let side = dir.dot(right);
        self.dmg_roll = count * side * settings.kickroll;
        let side = dir.dot(forward);
        self.dmg_pitch = count * side * settings.kickpitch;
        self.dmg_time = settings.kicktime;
    }

    /// `V_BonusFlash_f` (VIEW-4.2).
    pub fn bonus_flash(&mut self) {
        self.shifts[CSHIFT_BONUS] = BONUS_SHIFT;
    }

    /// Hexen II's rider death at its seventh stage, `cl.cshifts[CSHIFT_BONUS]` white at 256
    /// (H2-21.5).
    pub fn rider_flash(&mut self) {
        self.shifts[CSHIFT_BONUS] = RIDER_SHIFT;
    }

    /// `V_SetContentsColor` (VIEW-4.3, VIEW-5.5): Quake's, or QuakeWorld's, which gives
    /// `cshift_empty` for any contents under `v_contentblend 0` and slime's for solid.
    pub fn set_contents(&mut self, contents: Contents, dialect: Dialect, settings: &ViewSettings) {
        let quake_world = match dialect {
            Dialect::QuakeWorld => true,
            Dialect::Quake | Dialect::Hexen2 => false,
        };
        self.shifts[CSHIFT_CONTENTS] = if quake_world && settings.contentblend == 0.0 {
            self.empty
        } else {
            match contents {
                Contents::Empty => self.empty,
                Contents::Solid if quake_world => SLIME_SHIFT,
                Contents::Solid => self.empty,
                Contents::Lava => LAVA_SHIFT,
                Contents::Slime => SLIME_SHIFT,
                Contents::Water => WATER_SHIFT,
            }
        };
    }

    /// `V_CalcPowerupCshift` (VIEW-4.4).
    pub fn powerup_shift(&mut self, items: i32) {
        let shift = &mut self.shifts[CSHIFT_POWERUP];
        if items & IT_QUAD != 0 {
            *shift = QUAD_SHIFT;
        } else if items & IT_SUIT != 0 {
            *shift = SUIT_SHIFT;
        } else if items & IT_INVISIBILITY != 0 {
            *shift = INVISIBILITY_SHIFT;
        } else if items & IT_INVULNERABILITY != 0 {
            *shift = INVULNERABILITY_SHIFT;
        } else {
            shift.percent = 0;
        }
    }

    /// `V_UpdatePalette`'s fades (VIEW-4.5): the damage and bonus percents lose their rates,
    /// each `percent -= host_frametime*rate` truncating the float result back into the int
    /// (VIEW-4.7).
    pub fn fade(&mut self, frametime: f32) {
        let fade = |percent: i32, rate: f64| {
            let faded = double_to_int(f64::from(percent) - f64::from(frametime) * rate);
            if faded <= 0 { 0 } else { faded }
        };
        let damage = &mut self.shifts[CSHIFT_DAMAGE];
        damage.percent = fade(damage.percent, DAMAGE_FADE);
        let bonus = &mut self.shifts[CSHIFT_BONUS];
        bonus.percent = fade(bonus.percent, BONUS_FADE);
    }

    /// `V_CalcBlend` (VIEW-4.6): the shifts folded into one RGBA, colours over 255.
    #[must_use]
    pub fn blend(&self, cshiftpercent: f32) -> [f32; 4] {
        let (mut r, mut g, mut b, mut a) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
        for shift in &self.shifts {
            if cshiftpercent == 0.0 {
                continue;
            }
            let mut a2 = ((int_to_float(shift.percent) * cshiftpercent) / PERCENT) / CHANNEL_MAX;
            if a2 == 0.0 {
                continue;
            }
            a += a2 * (1.0 - a);
            a2 /= a;
            let [cr, cg, cb] = shift.color.map(int_to_float);
            r = r * (1.0 - a2) + cr * a2;
            g = g * (1.0 - a2) + cg * a2;
            b = b * (1.0 - a2) + cb * a2;
        }
        [
            r / CHANNEL_MAX,
            g / CHANNEL_MAX,
            b / CHANNEL_MAX,
            a.clamp(0.0, 1.0),
        ]
    }

    /// `V_RenderView` (VIEW-3, VIEW-5): the eye and the weapon for a frame, either the
    /// intermission's (VIEW-3.8) or `V_CalcRefdef`'s, Quake's (VIEW-3.1 to VIEW-3.7) or
    /// QuakeWorld's (VIEW-5.1).
    pub fn render(&mut self, input: &ViewInput, settings: &ViewSettings) -> Refdef {
        if input.intermission {
            return Self::intermission(input, settings);
        }
        match input.game {
            ViewGame::Quake | ViewGame::Hexen2(_) => self.calc_refdef(input, settings),
            ViewGame::QuakeWorld(qw) => self.calc_refdef_quakeworld(input, qw, settings),
        }
    }

    /// Quake's two interleaved views of `refdef` (VIEW-6.8), none at `lcd_x 0`: the first
    /// turned `lcd_yaw` and moved `lcd_x` along `right` one way, the second, from the first,
    /// turned and moved twice that the other way, in `float` as `V_RenderView` does.
    #[must_use]
    pub fn stereo(&self, refdef: &Refdef, lcd: LcdSettings) -> Option<Stereo> {
        if lcd.x == 0.0 {
            return None;
        }
        let mut even = StereoEye {
            origin: refdef.origin,
            angles: refdef.angles,
        };
        even.angles[1] -= lcd.yaw;
        even.origin -= self.right * lcd.x;
        let mut odd = even;
        odd.angles[1] += lcd.yaw * 2.0;
        odd.origin += self.right * 2.0 * lcd.x;
        Some(Stereo { even, odd })
    }

    /// `V_CalcIntermissionRefdef` (VIEW-3.8, VIEW-5.6): "allways idle in intermission",
    /// `V_AddIdle` with `v_idlescale` 1 and the other idle settings as they are, turned by the
    /// view entity's angles, QuakeWorld's by `cl.simangles`; Hexen II's eye at the view height
    /// (H2-25.6).
    fn intermission(input: &ViewInput, settings: &ViewSettings) -> Refdef {
        let mut angles = match input.game {
            ViewGame::QuakeWorld(_) => input.viewangles,
            ViewGame::Quake | ViewGame::Hexen2(_) => input.entity_angles,
        };
        let mut origin = input.origin;
        match input.game {
            ViewGame::Hexen2(_) => origin[Axis::Z] += input.viewheight,
            ViewGame::Quake | ViewGame::QuakeWorld(_) => {}
        }
        let idle = IdleSettings {
            scale: 1.0,
            ..settings.idle
        };
        idle.add_idle(&mut angles, input.time);
        Refdef {
            origin,
            angles,
            entity_angles: input.entity_angles,
            weapon: Weapon::default(),
            fov_x: settings.fov,
        }
    }

    /// `V_CalcRefdef` (VIEW-3.1 to VIEW-3.7), and Hexen II's (H2-25.5, H2-25.7).
    fn calc_refdef(&mut self, input: &ViewInput, settings: &ViewSettings) -> Refdef {
        let [pitch, yaw, _] = input.viewangles;
        let entity_angles = [-pitch, yaw, input.entity_angles[2]];
        let bob = input.game.bob(input, settings);
        let [ox, oy, oz] = input.origin.get();
        let mut vieworg = Vec3::new(
            ox + EYE_NUDGE,
            oy + EYE_NUDGE,
            oz + input.viewheight + bob + EYE_NUDGE,
        );
        let mut viewangles = input.viewangles;
        // V_CalcViewRoll (VIEW-3.2), whose `V_CalcRoll` leaves `right` (VIEW-6.8).
        viewangles[2] += settings.calc_roll(entity_angles, input.velocity);
        (_, self.right, _) = angle_vectors(entity_angles);
        self.kick(&mut viewangles, input.frametime, settings);
        if input.body != Body::Alive {
            viewangles[2] = DEAD_ROLL;
        }
        settings.idle.add_idle(&mut viewangles, input.time);
        // VIEW-3.4: the offsets along the entity's axes with its pitch negated.
        let angles = [-entity_angles[0], entity_angles[1], entity_angles[2]];
        let (forward, right, up) = angle_vectors(angles);
        let [sx, sy, sz] = settings.offsets;
        vieworg += forward * sx + right * sy + up * sz;
        // V_BoundOffsets.
        vieworg[Axis::X] = vieworg.x().clamp(ox - BOUND_SIDE, ox + BOUND_SIDE);
        vieworg[Axis::Y] = vieworg.y().clamp(oy - BOUND_SIDE, oy + BOUND_SIDE);
        let (down, up) = input.game.bounds();
        vieworg[Axis::Z] = vieworg.z().clamp(oz - down, oz + up);
        // VIEW-3.5: the weapon's angles, from `r_refdef.viewangles` as the roll, the kick
        // and the idle have left them.
        let mut weapon_angles = input.viewangles;
        self.gun_angle(input, viewangles, &mut weapon_angles, &settings.idle);
        // VIEW-3.6: the weapon's origin.
        let mut weapon_origin = Vec3::new(ox, oy, oz + input.viewheight);
        weapon_origin += forward * bob * WEAPON_BOB;
        weapon_origin[Axis::Z] += bob;
        weapon_origin[Axis::Z] += input.game.weapon_lift(settings.viewsize);
        let (weapon_model, weapon_frame) = input.weapon;
        for (v, p) in viewangles.iter_mut().zip(input.punchangle) {
            *v += p;
        }
        // VIEW-3.7: smoothed stepping, `steptime = cl.time - cl.oldtime`, at least 0.
        let steptime = input.steptime.max(0.0);
        self.smooth_step(input, steptime, [&mut vieworg, &mut weapon_origin]);
        Refdef {
            origin: vieworg,
            angles: viewangles,
            entity_angles,
            weapon: Weapon {
                model: ModelIndex::new(weapon_model),
                origin: weapon_origin,
                angles: weapon_angles,
                frame: weapon_frame,
                bob,
            },
            fov_x: settings.fov,
        }
    }

    /// QuakeWorld's `V_CalcRefdef` (VIEW-5.1, VIEW-5.2, VIEW-5.4): from `cl.simorg` and
    /// `cl.simangles`, its own bob, `1.0/16` off the node lines, the view height by
    /// `view_message`'s flags, no `scr_ofs` and no bound, the punch on the pitch alone, and no
    /// weapon on a dead or gibbed player.
    fn calc_refdef_quakeworld(
        &mut self,
        input: &ViewInput,
        qw: QuakeWorldView,
        settings: &ViewSettings,
    ) -> Refdef {
        let bob = self.quakeworld_bob(input.frametime, input.velocity, qw, settings);
        let mut vieworg = input.origin;
        vieworg[Axis::Z] += bob;
        vieworg = vieworg.map(|v| v + QUAKEWORLD_EYE_NUDGE);
        let simangles = input.viewangles;
        let mut viewangles = simangles;
        // V_CalcViewRoll: "`side = V_CalcRoll (cl.simangles, cl.simvel);`", then the kick.
        viewangles[2] += settings.calc_roll(simangles, input.velocity);
        self.kick(&mut viewangles, input.frametime, settings);
        settings.idle.add_idle(&mut viewangles, input.time);
        vieworg[Axis::Z] += match qw.body {
            Body::Gibbed => QUAKEWORLD_GIB_HEIGHT,
            Body::Dead => QUAKEWORLD_CORPSE_HEIGHT,
            Body::Alive => QUAKEWORLD_VIEW_HEIGHT,
        };
        // "`PF_GIB will also set PF_DEAD`".
        if qw.body != Body::Alive {
            viewangles[2] = DEAD_ROLL;
        }
        let (forward, _, _) = angle_vectors(simangles);
        let mut weapon_angles = simangles;
        self.gun_angle(input, viewangles, &mut weapon_angles, &settings.idle);
        let mut weapon_origin = input.origin;
        weapon_origin[Axis::Z] += QUAKEWORLD_VIEW_HEIGHT;
        weapon_origin += forward * bob * WEAPON_BOB;
        weapon_origin[Axis::Z] += bob;
        weapon_origin[Axis::Z] += viewsize_lift(settings.viewsize);
        let (weapon_model, weapon_frame) = input.weapon;
        let weapon_model = match qw.body {
            Body::Alive => weapon_model,
            Body::Dead | Body::Gibbed => 0,
        };
        // "`r_refdef.viewangles[PITCH] += cl.punchangle;`"
        viewangles[0] += input.punchangle[0];
        // "`steptime = host_frametime;`"
        self.smooth_step(input, input.frametime, [&mut vieworg, &mut weapon_origin]);
        Refdef {
            origin: vieworg,
            angles: viewangles,
            entity_angles: input.entity_angles,
            weapon: Weapon {
                model: ModelIndex::new(weapon_model),
                origin: weapon_origin,
                angles: weapon_angles,
                frame: weapon_frame,
                bob,
            },
            fov_x: settings.fov,
        }
    }

    /// QuakeWorld's `V_CalcBob` (VIEW-5.2): 0 for a spectator; the last bob again when the
    /// last player move left the player off the ground; else `bobtime` gains `host_frametime`
    /// and the bob is VIEW-1.2's at it, of `cl.simvel`.
    fn quakeworld_bob(
        &mut self,
        frametime: f32,
        simvel: Vec3,
        qw: QuakeWorldView,
        settings: &ViewSettings,
    ) -> f32 {
        if qw.role == Role::Spectator {
            return 0.0;
        }
        if qw.moved == Footing::InAir {
            return self.bob;
        }
        self.bobtime += f64::from(frametime);
        // The double `bobtime`, so the cycle is the double's, stored in the float.
        let bobcycle = f64::from(settings.bobcycle);
        let whole = double_to_int(self.bobtime / bobcycle);
        let cycle = double_to_float(self.bobtime - f64::from(whole) * bobcycle);
        self.bob = settings.bob_of_cycle(cycle, simvel);
        self.bob
    }

    /// `V_CalcViewRoll`'s kick (VIEW-3.2): while `v_dmg_time` is above 0, roll and pitch gain
    /// their share of the kick and `v_dmg_time` loses `host_frametime`.
    fn kick(&mut self, viewangles: &mut [f32; 3], frametime: f32, settings: &ViewSettings) {
        if self.dmg_time > 0.0 {
            viewangles[2] += self.dmg_time / settings.kicktime * self.dmg_roll;
            viewangles[0] += self.dmg_time / settings.kicktime * self.dmg_pitch;
            self.dmg_time -= frametime;
        }
    }

    /// The smoothed step (VIEW-3.7): on the ground and risen above `oldz`, `oldz` climbs by
    /// `steptime * 80`, no higher than the origin nor more than 12 below it, and the eye and
    /// the weapon drop to it; otherwise `oldz` is the origin's z.
    fn smooth_step(&mut self, input: &ViewInput, steptime: f32, [eye, weapon]: [&mut Vec3; 2]) {
        let oz = input.origin.z();
        if input.onground == Footing::OnGround && oz - self.oldz > 0.0 {
            self.oldz += steptime * STEP_SPEED;
            if self.oldz > oz {
                self.oldz = oz;
            }
            if oz - self.oldz > STEP_MAX_LAG {
                self.oldz = oz - STEP_MAX_LAG;
            }
            eye[Axis::Z] += self.oldz - oz;
            weapon[Axis::Z] += self.oldz - oz;
        } else {
            self.oldz = oz;
        }
    }

    /// `CalcGunAngle` (VIEW-3.5): the weapon's yaw and pitch from the view angles with the
    /// smoothed lag, less the idle terms.
    fn gun_angle(
        &mut self,
        input: &ViewInput,
        refdef_angles: [f32; 3],
        angles: &mut [f32; 3],
        idle: &IdleSettings,
    ) {
        let [view_pitch, view_yaw, _] = refdef_angles;
        let yaw = view_yaw;
        let pitch = -view_pitch;
        let mut yaw = (angledelta(yaw - view_yaw) * GUN_LAG_SHARE).clamp(-GUN_LAG_MAX, GUN_LAG_MAX);
        let mut pitch =
            (angledelta(-pitch - view_pitch) * GUN_LAG_SHARE).clamp(-GUN_LAG_MAX, GUN_LAG_MAX);
        let mv = input.frametime * GUN_LAG_SPEED;
        let (oldyaw, oldpitch) = self.gun_lag;
        if yaw > oldyaw {
            if oldyaw + mv < yaw {
                yaw = oldyaw + mv;
            }
        } else if oldyaw - mv > yaw {
            yaw = oldyaw - mv;
        }
        if pitch > oldpitch {
            if oldpitch + mv < pitch {
                pitch = oldpitch + mv;
            }
        } else if oldpitch - mv > pitch {
            pitch = oldpitch - mv;
        }
        self.gun_lag = (yaw, pitch);
        angles[1] = view_yaw + yaw;
        angles[0] = -(view_pitch + pitch);
        // Roll, then pitch, then yaw, as `CalcGunAngle` subtracts them.
        let [sp, sy, sr] = idle.sway(input.time);
        angles[2] -= sr;
        angles[0] -= sp;
        angles[1] -= sy;
    }
}

/// How much `scr_viewsize` lifts the weapon (VIEW-3.6).
#[expect(
    clippy::float_cmp,
    reason = "spec VIEW-3.6: the lift is chosen by the view size's exact value"
)]
pub(crate) fn viewsize_lift(viewsize: f32) -> f32 {
    VIEWSIZE_LIFTS
        .iter()
        .find(|&&(size, _)| size == viewsize)
        .map_or(0.0, |&(_, lift)| lift)
}

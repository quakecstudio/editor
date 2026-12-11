// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/view.c, V_DriftPitch, V_DriftRoll, V_CalcViewRoll, V_BoundOffsets, V_CalcIntermissionRefdef, V_CalcRefdef, V_DarkFlash_f, V_WhiteFlash_f, V_CalcPowerupCshift, V_CalcBlend
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/gl_draw.c, Draw_Crosshair

//! What Hexen II's view does that Quake's does not (H2-25): the roll drifts toward the server's
//! ideal roll, flying holds the drifts and the bob, the eye's bounds and the weapon's lift are
//! its own, its artifacts tint the view, and its crosshair is its own.

use qc_vm::convert::float_to_int;

use super::{
    CSHIFT_BONUS, CSHIFT_POWERUP, CrossPixmap, Crosshair, CrosshairSettings, PERCENT, RIDER_SHIFT,
    Shift, ViewInput, ViewSettings, ViewState,
};

/// `v_centerrollspeed`'s default, "`{"v_centerrollspeed", "125", CVAR_NONE}`" (H2-25.4).
pub(super) const DEFAULT_CENTERROLLSPEED: f32 = 125.0;
/// `MOVETYPE_FLY` and `MOVETYPE_NOCLIP`, `engine/hexen2/server.h` (H2-25.3).
const MOVETYPE_FLY: f32 = 5.0;
const MOVETYPE_NOCLIP: f32 = 8.0;
/// `V_DriftPitch`'s "`(cl.v.hasted*cl_forwardspeed.value)-10`": the margin under the full
/// speed a move must reach to count (H2-25.3).
const DRIFT_SPEED_MARGIN: f32 = 10.0;
/// `V_CalcRefdef`'s "`bob = 1`": the bob while flying (H2-25.5).
const FLYING_BOB: f32 = 1.0;
/// `V_BoundOffsets`: "`ent->origin[2] - 0`" and "`ent->origin[2] + 86`", the eye's bounds
/// below and above the entity (H2-25.7).
pub(super) const BOUNDS: (f32, f32) = (0.0, 86.0);
/// `V_CalcRefdef`'s lifts of the weapon: "`if (scr_viewsize.integer >= 110)`" 1, then 100,
/// 90 and 80 exactly (H2-25.7).
const LIFT_FROM: (i32, f32) = (110, 1.0);
const LIFTS: [(i32, f32); 3] = [(100, 2.0), (90, 1.0), (80, 0.5)];
/// `ART_INVINCIBILITY`, `ART_INVISIBILITY`, `ARTFLAG_FROZEN`, `ARTFLAG_STONED` and
/// `ARTFLAG_DIVINE_INTERVENTION`, `engine/hexen2/quakedef.h`: `cl.v.artifact_active`'s bits
/// that tint the view (H2-25.10).
const ART_INVINCIBILITY: i32 = 1 << 1;
const ART_INVISIBILITY: i32 = 1 << 3;
const ARTFLAG_FROZEN: i32 = 1 << 7;
const ARTFLAG_STONED: i32 = 1 << 8;
const ARTFLAG_DIVINE_INTERVENTION: i32 = 1 << 9;
/// `V_CalcPowerupCshift`'s tints: frozen, stoned (its percent the grayscale's mark),
/// invisible and invincible (H2-25.10).
const FROZEN_SHIFT: Shift = Shift::new([20, 70, 255], 65);
const STONED_SHIFT: Shift = Shift::new([205, 205, 205], 11_000);
const INVISIBLE_SHIFT: Shift = Shift::new([100, 100, 100], 100);
const INVINCIBLE_SHIFT: Shift = Shift::new([255, 255, 0], 30);
/// `V_DarkFlash_f` and `V_WhiteFlash_f`: black and white at 255 (H2-25.12).
const DARK_SHIFT: Shift = Shift::new([0, 0, 0], 255);
const WHITE_SHIFT: Shift = Shift::new([255, 255, 255], 255);
/// `V_CalcBlend`'s "`if (cl.cshifts[j].percent > 10000) { // Set percent for grayscale
/// cl.cshifts[j].percent = 80; }`" (H2-25.11).
const GRAYSCALE_MARK: i32 = 10_000;
const GRAYSCALE_PERCENT: i32 = 80;
/// `Draw_Crosshair`: "`if (crosshair.integer == 2)`" the cross, else the character (H2-25.14).
const CROSSHAIR_CROSS: i32 = 2;
/// The cross's corner from the centre, "`glVertex2f_fp (x - 7, y - 7)`", less the 4 back that
/// [`Crosshair::Cross`] draws from; and the character's, "`Draw_Character (x - 4, y - 4,
/// '+')`" (H2-25.14).
const CROSS_TO_CORNER: i32 = 3;
const CHAR_BACK: i32 = 4;
/// The character the crosshair draws.
const CROSSHAIR_CHAR: u8 = b'+';

/// How the player moves, `cl.v.movetype`, as Hexen II's view reads it (H2-25.3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Motion {
    /// Any other move type.
    #[default]
    Other,
    /// `MOVETYPE_FLY`.
    Flying,
    /// `MOVETYPE_NOCLIP`.
    Noclip,
}

impl Motion {
    /// The motion of `cl.v.movetype`, compared as the float it is.
    #[must_use]
    #[expect(
        clippy::float_cmp_const,
        reason = "spec H2-25.3: `cl.v.movetype == MOVETYPE_FLY` compares the float exactly"
    )]
    pub fn of(movetype: f32) -> Self {
        if movetype == MOVETYPE_FLY {
            Self::Flying
        } else if movetype == MOVETYPE_NOCLIP {
            Self::Noclip
        } else {
            Self::Other
        }
    }

    /// Whether the pitch drift is held and forgotten, "`cl.v.movetype == MOVETYPE_FLY ||
    /// cl.v.movetype == MOVETYPE_NOCLIP`" (H2-25.3).
    pub(super) const fn holds_drift(self) -> bool {
        matches!(self, Self::Flying | Self::Noclip)
    }
}

/// Whose eyes the view is from, `cl.v.cameramode` (H2-25.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Camera {
    /// 0: the player's own.
    #[default]
    Own,
    /// Any other entity: neither drift runs.
    Remote,
}

impl Camera {
    /// The camera of `cl.v.cameramode`, "`if (!cl.v.cameramode)`".
    #[must_use]
    pub fn of(cameramode: f32) -> Self {
        if cameramode == 0.0 {
            Self::Own
        } else {
            Self::Remote
        }
    }
}

/// What Hexen II's view reads of `cl.v` beside Quake's input (H2-25).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hexen2View {
    /// `cl.v.movetype`.
    pub motion: Motion,
}

impl Hexen2View {
    /// `V_CalcRefdef`'s bob: `V_CalcBob`'s, but "`bob = 1`" "`// no bobbing when you fly`"
    /// (H2-25.5).
    pub(super) fn bob(self, input: &ViewInput, settings: &ViewSettings) -> f32 {
        if self.motion == Motion::Flying {
            FLYING_BOB
        } else {
            settings.calc_bob(input.time, input.velocity)
        }
    }
}

impl CrosshairSettings {
    /// `Draw_Crosshair` at the view's centre moved by `cl_crossx` and `cl_crossy`, `at`
    /// (H2-25.14): none unless "`crosshair.integer`", the cross at 2, else the character.
    pub(super) fn place_hexen2(&self, at: [i32; 2]) -> Option<Crosshair> {
        let [x, y] = at;
        match float_to_int(self.crosshair) {
            0 => None,
            CROSSHAIR_CROSS => Some(Crosshair::Cross {
                pixmap: CrossPixmap::Hexen2,
                x: x.saturating_sub(CROSS_TO_CORNER),
                y: y.saturating_sub(CROSS_TO_CORNER),
                // "`d_8to24table[(byte) crosshaircolor.integer]`".
                color: u8::try_from(float_to_int(self.color) & i32::from(u8::MAX)).unwrap_or(0),
            }),
            _ => Some(Crosshair::Char {
                x: x.saturating_sub(CHAR_BACK),
                y: y.saturating_sub(CHAR_BACK),
                ch: CROSSHAIR_CHAR,
            }),
        }
    }
}

/// `V_DriftPitch`'s least `forwardmove` that counts as a move, "`(cl.v.hasted *
/// cl_forwardspeed.value) - 10`" (H2-25.3).
pub(super) fn drift_speed(hasted: f32, forwardspeed: f32) -> f32 {
    hasted * forwardspeed - DRIFT_SPEED_MARGIN
}

/// `V_CalcRefdef`'s lift of the weapon by `scr_viewsize.integer` (H2-25.7).
pub(super) fn weapon_lift(viewsize: f32) -> f32 {
    let size = float_to_int(viewsize);
    if size >= LIFT_FROM.0 {
        return LIFT_FROM.1;
    }
    LIFTS
        .iter()
        .find(|&&(at, _)| at == size)
        .map_or(0.0, |&(_, lift)| lift)
}

impl ViewState {
    /// `V_CalcPowerupCshift` (H2-25.10), of `cl.v.artifact_active` as an int: divine
    /// intervention flashes white at 256, and the powerup tint is the first of frozen, stoned,
    /// invisible and invincible, else none.
    pub fn powerup_shift_hexen2(&mut self, artifact_active: f32) {
        let active = float_to_int(artifact_active);
        if active & ARTFLAG_DIVINE_INTERVENTION != 0 {
            self.shifts[CSHIFT_BONUS] = RIDER_SHIFT;
        }
        let shift = &mut self.shifts[CSHIFT_POWERUP];
        if active & ARTFLAG_FROZEN != 0 {
            *shift = FROZEN_SHIFT;
        } else if active & ARTFLAG_STONED != 0 {
            *shift = STONED_SHIFT;
        } else if active & ART_INVISIBILITY != 0 {
            *shift = INVISIBLE_SHIFT;
        } else if active & ART_INVINCIBILITY != 0 {
            *shift = INVINCIBLE_SHIFT;
        } else {
            shift.percent = 0;
        }
    }

    /// `V_DarkFlash_f`, the `df` command (H2-25.12).
    pub fn dark_flash(&mut self) {
        self.shifts[CSHIFT_BONUS] = DARK_SHIFT;
    }

    /// `V_WhiteFlash_f`, the `wf` command (H2-25.12).
    pub fn white_flash(&mut self) {
        self.shifts[CSHIFT_BONUS] = WHITE_SHIFT;
    }

    /// Hexen II's `V_CalcBlend` (H2-25.11): a shift over 10000 set to 80 for good, then
    /// Quake's fold with no `gl_cshiftpercent`, "`a2 = cl.cshifts[j].percent / 255.0;`".
    pub fn blend_hexen2(&mut self) -> [f32; 4] {
        for shift in &mut self.shifts {
            if shift.percent > GRAYSCALE_MARK {
                shift.percent = GRAYSCALE_PERCENT;
            }
        }
        self.blend(PERCENT)
    }

    /// `V_DriftRoll` (H2-25.4): the roll moved toward `idealroll` at a speed that grows by
    /// `v_centerrollspeed` a second, stopping on it. The caller skips it for `MOVETYPE_NOCLIP`,
    /// a demo playing or a remote camera.
    pub fn drift_roll(
        &mut self,
        frametime: f32,
        idealroll: f32,
        viewangles: &mut [f32; 3],
        settings: &ViewSettings,
    ) {
        let delta = idealroll - viewangles[2];
        if delta == 0.0 {
            self.rollvel = 0.0;
            return;
        }
        let mut mv = frametime * self.rollvel;
        self.rollvel += frametime * settings.centerrollspeed;
        if delta > 0.0 {
            if mv > delta {
                self.rollvel = 0.0;
                mv = delta;
            }
            viewangles[2] += mv;
        } else {
            if mv > -delta {
                self.rollvel = 0.0;
                mv = -delta;
            }
            viewangles[2] -= mv;
        }
    }
}

#[cfg(test)]
mod tests;

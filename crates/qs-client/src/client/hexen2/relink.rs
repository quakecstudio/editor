// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/cl_main.c, CL_RelinkEntities
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/gl_rmain.c, R_RotateForEntity2

//! What Hexen II's `CL_RelinkEntities` does beyond Quake's (H2-20): its effects' lights and
//! particles, its models' trails and the lights some of them carry.

use crate::client::lights::DLight;
use qc_vm::convert::{double_to_float, int_to_float};
use qs_sim::angle_vectors;
use qs_units::{Axis, Vec3};

use super::super::Client;
use crate::client::GameState;
use crate::client::relink::{
    BRIGHT_RADIUS, BRIGHT_UP, DIM_RADIUS, FLASH_AHEAD, FLASH_MINLIGHT, FLASH_RADIUS, FLASH_UP,
    LIGHT_JITTER,
};
use crate::entity::Entity;
use crate::models::Random;
use crate::particles::hexen2::Hexen2Trail;
use crate::scene::LightKind;

/// `R_RotateForEntity2`'s "`(e->origin[0] + e->origin[1])*0.8`": a rotating model's yaw starts
/// from its origin (H2-20.5).
pub(in crate::client) const H2_ROTATE_PHASE: f32 = 0.8;
/// "`+ (108*cl.time)`": and turns 108 degrees a second (H2-20.5).
pub(in crate::client) const H2_ROTATE_SPEED: f32 = 108.0;
/// `EF_NODRAW`: the entity is not drawn (H2-20.5).
pub(in crate::client) const H2_EF_NODRAW: i32 = 0x80;

/// `EF_DARKLIGHT` (H2-20.6).
const EF_DARKLIGHT: i32 = 0x10;
/// `EF_DARKFIELD` (H2-20.6).
const EF_DARKFIELD: i32 = 0x20;
/// `EF_LIGHT` (H2-20.6).
const EF_LIGHT: i32 = 0x40;
/// `EF_MUZZLEFLASH` (H2-20.6).
const EF_MUZZLEFLASH: i32 = 0x02;
/// `EF_BRIGHTLIGHT` (H2-20.6).
const EF_BRIGHTLIGHT: i32 = 0x04;
/// `EF_DIMLIGHT` (H2-20.6).
const EF_DIMLIGHT: i32 = 0x08;

/// The model flags whose trails `CL_RelinkEntities` leaves, `engine/h2shared/gl_model.h`
/// (H2-20.3).
const EF_ROCKET: i32 = 1 << 0;
const EF_GRENADE: i32 = 1 << 1;
const EF_GIB: i32 = 1 << 2;
const EF_TRACER: i32 = 1 << 4;
const EF_ZOMGIB: i32 = 1 << 5;
const EF_TRACER2: i32 = 1 << 6;
const EF_TRACER3: i32 = 1 << 7;
const EF_FIREBALL: i32 = 1 << 8;
const EF_ICE: i32 = 1 << 9;
const EF_SPIT: i32 = 1 << 11;
const EF_SPELL: i32 = 1 << 13;
const EF_VORP_MISSILE: i32 = 1 << 17;
const EF_SET_STAFF: i32 = 1 << 18;
const EF_MAGICMISSILE: i32 = 1 << 19;
const EF_BONESHARD: i32 = 1 << 20;
const EF_SCARAB: i32 = 1 << 21;
const EF_ACIDBALL: i32 = 1 << 22;
const EF_BLOODSHOT: i32 = 1 << 23;

/// The effects' lights: "`dl->die = cl.time + 0.1`" for the flash, "`+ 0.001`" for the
/// others (H2-20.6).
const FLASH_LIFE: f64 = 0.1;
const EFFECT_LIFE: f64 = 0.001;
/// `EF_LIGHT`'s "`dl->radius = 200`".
const PLAIN_RADIUS: f32 = 200.0;
/// A missile's light: "`120 - (rand() % 20)`", "`240 - (rand() % 20)`" for the extra ones,
/// and the spit's "`-120 - (rand() % 20)`" (H2-20.3).
const MISSILE_RADIUS: i32 = 120;
const EXTRA_RADIUS: i32 = 240;
const MISSILE_JITTER: i32 = 20;
/// "`dl->die = cl.time + 0.01`", the spit's "`+ 0.05`".
const MISSILE_LIFE: f64 = 0.01;
const SPIT_LIFE: f64 = 0.05;
/// "`if ((rand() & 3) < 1)`": a magic missile leaves its trail one frame in four.
const MAGIC_MISSILE_ODDS: i32 = 3;

/// `gl_colored_dynamic_lights`' colours (H2-20.4).
const MUZZLE_COLOR: [f32; 3] = [1.0, 1.0, 0.5];
const BRIGHT_COLOR: [f32; 3] = [0.8, 0.8, 1.0];
const DIM_COLOR: [f32; 3] = [0.8, 0.6, 0.2];
const PLAIN_COLOR: [f32; 3] = [0.8, 0.4, 0.2];
const FIREBALL_COLOR: [f32; 3] = [0.8, 0.2, 0.2];
const ACIDBALL_COLOR: [f32; 3] = [0.2, 0.8, 0.2];
const SPIT_COLOR: [f32; 3] = [0.2, 0.6, 0.2];
const VORPAL_COLOR: [f32; 3] = [0.3, 0.3, 0.8];
const MAGIC_MISSILE_COLOR: [f32; 3] = [0.1, 0.1, 0.8];
const SCARAB_COLOR: [f32; 3] = [0.9, 0.6, 0.1];

/// `gl_colored_dynamic_lights`: whether Hexen II's lights take their colours (H2-20.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LightColors {
    /// 0, the default: every light white.
    #[default]
    White,
    /// Each light its colour.
    Colored,
}

/// `gl_extra_dynamic_lights`: whether the vorpal, magic missile and scarab missiles carry a
/// light (H2-20.3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExtraLights {
    /// 0, the default.
    #[default]
    Off,
    /// They light.
    On,
}

/// Hexen II's GL build's dynamic-light settings (H2-20.3, H2-20.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DynamicLightSettings {
    /// `gl_colored_dynamic_lights`.
    pub colors: LightColors,
    /// `gl_extra_dynamic_lights`.
    pub extra: ExtraLights,
}

impl DynamicLightSettings {
    /// The settings from the two cvars' values, each read as its `integer`, the value
    /// truncated toward zero.
    #[must_use]
    pub fn read(colored: f32, extra: f32) -> Self {
        Self {
            colors: if colored.abs() >= 1.0 {
                LightColors::Colored
            } else {
                LightColors::White
            },
            extra: if extra.abs() >= 1.0 {
                ExtraLights::On
            } else {
                ExtraLights::Off
            },
        }
    }
}

/// The light a trail's missile carries (H2-20.3).
#[derive(Clone, Copy)]
enum MissileLight {
    /// None.
    Dark,
    /// Always, of `radius - (rand() % 20)`, for `life`, in `color`.
    Always(i32, f64, [f32; 3]),
    /// Under `gl_extra_dynamic_lights`, of `240 - (rand() % 20)` for 0.01, in `color`.
    Extra([f32; 3]),
}

/// `CL_RelinkEntities`' trails, the first of the model's flags in its order, each with the
/// light its missile carries (H2-20.3).
const TRAILS: [(i32, Hexen2Trail, MissileLight); 18] = [
    (EF_GIB, Hexen2Trail::Blood, MissileLight::Dark),
    (EF_ZOMGIB, Hexen2Trail::SlightBlood, MissileLight::Dark),
    (EF_BLOODSHOT, Hexen2Trail::Bloodshot, MissileLight::Dark),
    (EF_TRACER, Hexen2Trail::Tracer, MissileLight::Dark),
    (EF_TRACER2, Hexen2Trail::Tracer2, MissileLight::Dark),
    (EF_ROCKET, Hexen2Trail::RocketTrail, MissileLight::Dark),
    (
        EF_FIREBALL,
        Hexen2Trail::Fireball,
        MissileLight::Always(MISSILE_RADIUS, MISSILE_LIFE, FIREBALL_COLOR),
    ),
    (
        EF_ACIDBALL,
        Hexen2Trail::AcidBall,
        MissileLight::Always(MISSILE_RADIUS, MISSILE_LIFE, ACIDBALL_COLOR),
    ),
    (EF_ICE, Hexen2Trail::Ice, MissileLight::Dark),
    (
        EF_SPIT,
        Hexen2Trail::Spit,
        MissileLight::Always(-MISSILE_RADIUS, SPIT_LIFE, SPIT_COLOR),
    ),
    (EF_SPELL, Hexen2Trail::Spell, MissileLight::Dark),
    (EF_GRENADE, Hexen2Trail::Smoke, MissileLight::Dark),
    (EF_TRACER3, Hexen2Trail::VoorTrail, MissileLight::Dark),
    (
        EF_VORP_MISSILE,
        Hexen2Trail::Vorpal,
        MissileLight::Extra(VORPAL_COLOR),
    ),
    (EF_SET_STAFF, Hexen2Trail::SetStaff, MissileLight::Dark),
    (
        EF_MAGICMISSILE,
        Hexen2Trail::MagicMissile,
        MissileLight::Extra(MAGIC_MISSILE_COLOR),
    ),
    (EF_BONESHARD, Hexen2Trail::BoneShard, MissileLight::Dark),
    (
        EF_SCARAB,
        Hexen2Trail::Scarab,
        MissileLight::Extra(SCARAB_COLOR),
    ),
];

impl Client {
    /// `CL_RelinkEntities`' effects of slot `i` in Hexen II, which `moved` from its old origin
    /// to its new one, and its model's trail by `model_flags` (H2-20.6, H2-20.3).
    pub(in crate::client) fn relink_effects_hexen2(
        &mut self,
        rand: &mut dyn Random,
        i: usize,
        (oldorg, origin): (Vec3, Vec3),
        model_flags: i32,
    ) {
        let time = self.clock.time;
        let Some(&Entity {
            angles, effects, ..
        }) = self.entities.get(i)
        else {
            return;
        };
        let key = i32::try_from(i).unwrap_or(0);
        if effects & EF_DARKFIELD != 0
            && let Some(h2) = match &mut self.state {
                GameState::Hexen2(state) => Some(&mut **state),
                GameState::Quake | GameState::QuakeWorld(_) => None,
            }
        {
            h2.particles.dark_field(rand, time, origin);
        }
        if effects & EF_MUZZLEFLASH != 0 {
            let (forward, _, _) = angle_vectors(angles);
            let mut at = origin;
            at[Axis::Z] += FLASH_UP;
            let at = at.scaled_add(FLASH_AHEAD, forward);
            let radius = FLASH_RADIUS + int_to_float(rand.rand() & LIGHT_JITTER);
            self.light_hexen2(key, (at, radius), FLASH_LIFE, Some(MUZZLE_COLOR))
                .minlight = FLASH_MINLIGHT;
        }
        if effects & EF_BRIGHTLIGHT != 0 {
            let mut at = origin;
            at[Axis::Z] += BRIGHT_UP;
            let radius = BRIGHT_RADIUS + int_to_float(rand.rand() & LIGHT_JITTER);
            self.light_hexen2(key, (at, radius), EFFECT_LIFE, Some(BRIGHT_COLOR));
        }
        if effects & EF_DIMLIGHT != 0 {
            let radius = DIM_RADIUS + int_to_float(rand.rand() & LIGHT_JITTER);
            self.light_hexen2(key, (origin, radius), EFFECT_LIFE, Some(DIM_COLOR));
        }
        if effects & EF_DARKLIGHT != 0 {
            let radius = DIM_RADIUS + int_to_float(rand.rand() & LIGHT_JITTER);
            self.light_hexen2(key, (origin, radius), EFFECT_LIFE, None)
                .kind = LightKind::Dark;
        }
        if effects & EF_LIGHT != 0 {
            self.light_hexen2(key, (origin, PLAIN_RADIUS), EFFECT_LIFE, Some(PLAIN_COLOR));
        }
        let Some(&(flag, trail, light)) =
            TRAILS.iter().find(|(flag, _, _)| model_flags & flag != 0)
        else {
            return;
        };
        let leaves = flag != EF_MAGICMISSILE || rand.rand() & MAGIC_MISSILE_ODDS < 1;
        if leaves
            && let Some(h2) = match &mut self.state {
                GameState::Hexen2(state) => Some(&mut **state),
                GameState::Quake | GameState::QuakeWorld(_) => None,
            }
        {
            h2.particles
                .rocket_trail(rand, time, (oldorg, origin), trail);
        }
        let (radius, life, color) = match light {
            MissileLight::Dark => return,
            MissileLight::Always(radius, life, color) => (radius, life, color),
            MissileLight::Extra(color) => match self.settings.view.lights.extra {
                ExtraLights::Off => return,
                ExtraLights::On => (EXTRA_RADIUS, MISSILE_LIFE, color),
            },
        };
        let jitter = rand.rand().checked_rem(MISSILE_JITTER).unwrap_or(0);
        let radius = int_to_float(radius.wrapping_sub(jitter));
        self.light_hexen2(key, (origin, radius), life, Some(color));
    }

    /// `CL_AllocDlight (key)` at `origin` of `radius` until `cl.time + life`, in `color` under
    /// `gl_colored_dynamic_lights` and white otherwise (H2-20.6, H2-20.4).
    fn light_hexen2(
        &mut self,
        key: i32,
        (origin, radius): (Vec3, f32),
        life: f64,
        color: Option<[f32; 3]>,
    ) -> &mut DLight {
        let colors = self.settings.view.lights.colors;
        let die = double_to_float(f64::from(self.clock.time) + life);
        let dl = self.lights.alloc(key, self.clock.time);
        dl.origin = origin;
        dl.radius = radius;
        dl.die = die;
        if let (LightColors::Colored, Some(color)) = (colors, color) {
            dl.color = color;
        }
        dl
    }
}

#[cfg(test)]
mod tests;

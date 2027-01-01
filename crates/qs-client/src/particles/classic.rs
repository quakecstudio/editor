// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/p_classic.c, PClassic_FindParticleType, PClassic_RunParticleEffectState, Classic_RunParticleEffect, Classic_ParticleTrail

//! FTEQW's "classic" particles: id's own, asked for by the names of effects (FTENET-11).

use qc_vm::convert::{float_to_int, int_to_float};
use qs_units::Vec3;

use super::{
    BLOOD_COLOR, COLOR_SPREAD, EFFECT_LIFE_STEP, EFFECT_LIFE_STEPS, EFFECT_SPEED, Particle,
    ParticleType, Particles, SMOKE_RAMP_START, TRACER_BRIGHT, TRACER_COLOR, TRACER_LIFE,
    TRACER_SPEED, TRACER2_COLOR, TRAIL_JITTER, TRAIL_JITTER_CENTRE, TRAIL_LIFE, TRAIL_SPREAD_MASK,
    TRAIL_STEP, VOOR_COLOR, VOOR_LIFE, jitter, ramp3,
};
use crate::models::Random;

/// How many particles each shot, each hit and each lightning bolt of QuakeWorld's has, with the
/// first of their colours.
const SHOT: (i32, f32) = (0, 20.0);
const HIT: (i32, f32) = (73, 20.0);
const LIGHTNING_HIT: (i32, f32) = (225, 50.0);

/// An effect that id's own particles can show, `effect_type_t`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Classic {
    Rocket,
    /// A rocket's trail with twice as many particles.
    AltRocket,
    SlightBlood,
    Grenade,
    Blood,
    Tracer,
    Tracer2,
    Voor,
    TarExplosion,
    LavaSplash,
    Explosion,
    /// With the first of its colours, and how many it has.
    Explosion2 {
        first: i32,
        colors: i32,
    },
    Teleport,
    /// A light and no particles.
    MuzzleFlash,
    BrightField,
    /// QuakeWorld's shots, its blood and the blood of its lightning.
    Shots,
    Hits,
    LightningHits,
}

impl Classic {
    /// `PClassic_FindParticleType`: the effect of a name, `None` for one that only a script can
    /// have.
    pub(crate) fn named(name: &[u8]) -> Option<Self> {
        const NAMES: [(&[u8], Classic); 17] = [
            (b"tr_rocket", Classic::Rocket),
            (b"tr_altrocket", Classic::AltRocket),
            (b"tr_slightblood", Classic::SlightBlood),
            (b"tr_grenade", Classic::Grenade),
            (b"tr_blood", Classic::Blood),
            (b"tr_wizspike", Classic::Tracer),
            (b"tr_knightspike", Classic::Tracer2),
            (b"tr_vorespike", Classic::Voor),
            (b"te_tarexplosion", Classic::TarExplosion),
            (b"te_lavasplash", Classic::LavaSplash),
            (b"te_explosion", Classic::Explosion),
            (b"te_teleport", Classic::Teleport),
            (b"te_muzzleflash", Classic::MuzzleFlash),
            (b"ef_brightfield", Classic::BrightField),
            (b"te_qwgunshot", Classic::Shots),
            (b"te_qwblood", Classic::Hits),
            (b"te_lightningblood", Classic::LightningHits),
        ];
        let lower = name.to_ascii_lowercase();
        let known = NAMES.iter().find(|(known, _)| *known == lower);
        known
            .map(|(_, effect)| *effect)
            .or_else(|| Self::explosion2(&lower))
    }

    /// `te_explosion2_<first>_<colors>`, each no more than 255.
    fn explosion2(name: &[u8]) -> Option<Self> {
        let numbers = name.strip_prefix(b"te_explosion2_")?;
        let split = numbers.iter().position(|byte| *byte == b'_')?;
        let (first, colors) = numbers.split_at_checked(split)?;
        let number = |digits: &[u8]| {
            let digits = core::str::from_utf8(digits).ok()?;
            digits.parse::<u8>().ok().map(i32::from)
        };
        Some(Self::Explosion2 {
            first: number(first)?,
            colors: number(colors.strip_prefix(b"_")?)?,
        })
    }

    /// How far apart the particles of this trail are, `None` for an effect at one place.
    pub(crate) const fn trail_step(self) -> Option<f32> {
        const CLOSE_STEP: f32 = 1.5;
        const FAR_STEP: f32 = 6.0;
        match self {
            Self::AltRocket => Some(CLOSE_STEP),
            Self::SlightBlood => Some(FAR_STEP),
            Self::Rocket
            | Self::Grenade
            | Self::Blood
            | Self::Tracer
            | Self::Tracer2
            | Self::Voor => Some(TRAIL_STEP),
            Self::BrightField
            | Self::TarExplosion
            | Self::LavaSplash
            | Self::Explosion
            | Self::Explosion2 { .. }
            | Self::Teleport
            | Self::MuzzleFlash
            | Self::Shots
            | Self::Hits
            | Self::LightningHits => None,
        }
    }
}

impl Particles {
    /// `PClassic_RunParticleEffectState`: the particles of `effect` at a place. A muzzle flash and a
    /// trail have none there.
    pub(crate) fn classic_burst(
        &mut self,
        rand: &mut dyn Random,
        time: f32,
        effect: Classic,
        (place, direction, count): (Vec3, Vec3, f32),
    ) {
        match effect {
            Classic::BrightField => self.entity_field(rand, time, place),
            Classic::TarExplosion => self.blob_explosion(rand, time, place),
            Classic::LavaSplash => self.lava_splash(rand, time, place),
            Classic::Explosion => self.explosion(rand, time, place),
            Classic::Explosion2 { first, colors } => {
                self.explosion2(rand, time, place, first, colors);
            }
            Classic::Teleport => self.teleport_splash(rand, time, place),
            Classic::Shots => self.quake_world_burst(rand, time, (place, direction), SHOT, count),
            Classic::Hits => self.quake_world_burst(rand, time, (place, direction), HIT, count),
            Classic::LightningHits => {
                self.quake_world_burst(rand, time, (place, direction), LIGHTNING_HIT, count);
            }
            Classic::MuzzleFlash
            | Classic::Rocket
            | Classic::AltRocket
            | Classic::SlightBlood
            | Classic::Grenade
            | Classic::Blood
            | Classic::Tracer
            | Classic::Tracer2
            | Classic::Voor => {}
        }
    }

    /// `Classic_RunParticleEffect` as QuakeWorld has it: the more particles, the farther apart.
    fn quake_world_burst(
        &mut self,
        rand: &mut dyn Random,
        time: f32,
        (place, direction): (Vec3, Vec3),
        (color, each): (i32, f32),
        count: f32,
    ) {
        const MANY: i32 = 130;
        const SOME: i32 = 20;
        const WIDEST: f32 = 3.0;
        let count = float_to_int(count * each);
        let spread = if count > MANY {
            WIDEST
        } else if count > SOME {
            2.0
        } else {
            1.0
        };
        for _ in 0..count.max(0) {
            let steps = rand.rand().checked_rem(EFFECT_LIFE_STEPS).unwrap_or(0);
            let die = time + EFFECT_LIFE_STEP * int_to_float(steps);
            let color = (color & !COLOR_SPREAD).wrapping_add(rand.rand() & COLOR_SPREAD);
            let mut particle = Particle::at(place, color, die, ParticleType::Grav);
            let apart = [jitter(rand), jitter(rand), jitter(rand)];
            particle.origin += Vec3::from(apart) * spread;
            particle.velocity = direction * EFFECT_SPEED;
            if !self.alloc(particle) {
                return;
            }
        }
    }

    /// `Classic_ParticleTrail`: a trail that goes on from the last one, which left `leftover` of
    /// its way without a particle. The result is what this one leaves.
    pub(crate) fn classic_trail(
        &mut self,
        rand: &mut dyn Random,
        time: f32,
        (effect, step): (Classic, f32),
        (start, end): (Vec3, Vec3),
        leftover: f32,
    ) -> f32 {
        let (direction, length) = (end - start).normalize();
        if length == 0.0 {
            return leftover;
        }
        let length = length + leftover;
        let count = float_to_int(length / step);
        let mut place = start - direction * leftover;
        for _ in 0..count {
            let particle = self.trail_particle(rand, time, effect, (place, direction));
            if !self.alloc(particle) {
                break;
            }
            place += direction * step;
        }
        length - int_to_float(count) * step
    }

    /// One particle of a trail that goes in `direction`.
    fn trail_particle(
        &mut self,
        rand: &mut dyn Random,
        time: f32,
        effect: Classic,
        (place, direction): (Vec3, Vec3),
    ) -> Particle {
        let near = |rand: &mut dyn Random| {
            let at = rand.rand().checked_rem(TRAIL_JITTER).unwrap_or(0);
            int_to_float(at.wrapping_sub(TRAIL_JITTER_CENTRE))
        };
        let mut particle = Particle::at(place, 0, time + TRAIL_LIFE, ParticleType::Static);
        match effect {
            Classic::SlightBlood | Classic::Blood => {
                particle.kind = ParticleType::SlowGrav;
                particle.color = BLOOD_COLOR.wrapping_add(rand.rand() & TRAIL_SPREAD_MASK);
                particle.origin += Vec3::from([near(rand), near(rand), near(rand)]);
            }
            Classic::Tracer | Classic::Tracer2 => {
                let first = if effect == Classic::Tracer {
                    TRACER_COLOR
                } else {
                    TRACER2_COLOR
                };
                particle.die = time + TRACER_LIFE;
                particle.color = first.wrapping_add((self.tracercount & TRACER_BRIGHT) << 1);
                self.tracercount = self.tracercount.wrapping_add(1);
                let aside = Vec3::new(direction.y(), -direction.x(), 0.0) * TRACER_SPEED;
                particle.velocity = if self.tracercount & 1 == 0 {
                    -aside
                } else {
                    aside
                };
            }
            Classic::Voor => {
                particle.color = VOOR_COLOR.wrapping_add(rand.rand() & TRAIL_SPREAD_MASK);
                particle.die = time + VOOR_LIFE;
                particle.origin += Vec3::from([jitter(rand), jitter(rand), jitter(rand)]);
            }
            _ => {
                let first = if effect == Classic::Grenade {
                    SMOKE_RAMP_START
                } else {
                    0.0
                };
                particle.ramp = int_to_float(rand.rand() & TRAIL_SPREAD_MASK) + first;
                particle.color = ramp3(particle.ramp);
                particle.kind = ParticleType::Fire;
                particle.origin += Vec3::from([near(rand), near(rand), near(rand)]);
            }
        }
        particle
    }
}

#[cfg(test)]
mod tests;

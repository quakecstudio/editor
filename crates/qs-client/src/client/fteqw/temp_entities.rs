// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_tent.c, CL_ParseTEnt, CL_ParseTEnt_Sized

//! The temporary entities as FTE's client shows them (FTENET-7.1 to FTENET-7.4).
//!
//! FTE asks for most of them by the name of an effect and shows plain particles for a name that its
//! particles do not have. This shows what comes of that with the classic ones. They have nothing
//! for sparks, smoke, rain, snow, boxes of particles and rails (FTENET-11.6).

use qc_progs::Game;
use qc_vm::convert::int_to_float;
use qs_sim::protocol::fteqw::{QUAKE_FORM, TempEntity};
use qs_units::Vec3;

use super::effects::{EffectSettings, ExplosionSprite, Flash};
use crate::client::quakeworld::EXPLOSION_SPRITE;
use crate::client::temp_entities::{
    BEAM_MODEL, EXPLOSION_SOUND, GUNSHOT_EFFECT, KNIGHTSPIKE_EFFECT, LIGHTNING1_MODEL,
    LIGHTNING2_MODEL, LIGHTNING3_MODEL, SPIKE_EFFECT, WIZSPIKE_EFFECT,
};
use crate::client::{Client, Event, ParseError};
use crate::message::{Reader, SHORT_BITS, SVC_TEMP_ENTITY};
use crate::models::Random;
use crate::particles::classic::Classic;
use crate::view::AXES;

/// The particles of one shot, and the colours of a flame and of plasma with its count.
const SHOT: i32 = 20;
const FLAME: i32 = 232;
const PLASMA: (i32, i32) = (15, 50);
/// Frames in a second of an explosion's sprite.
const SPRITE_RATE: f32 = 10.0;
/// How much of its radius the light of an explosion loses in a second.
const EXPLOSION_DECAY: f32 = 300.0;
const BYTE: f32 = 255.0;

const SMALL_FLASH: Flash = Flash {
    decay: 1000.0,
    color: Vec3::splat(2.0),
    ..Flash::new(Vec3::ZERO, 200.0, 0.2)
};
const COLORED_EXPLOSION: Flash = Flash {
    decay: EXPLOSION_DECAY,
    ..Flash::new(Vec3::ZERO, 350.0, 0.5)
};
/// The lights whose radius follows the player's setting.
const QUAD_EXPLOSION: Flash = Flash {
    decay: EXPLOSION_DECAY,
    color: EffectSettings::EXPLOSION_COLOR,
    fade: Vec3::new(0.196, 0.23, 0.12),
    ..Flash::new(Vec3::ZERO, 0.0, 1.0)
};
const LIT_EXPLOSION: Flash = Flash {
    decay: EXPLOSION_DECAY,
    ..Flash::new(Vec3::ZERO, 0.0, 0.5)
};
const BIG_EXPLOSION: Flash = Flash {
    decay: 500.0,
    color: Vec3::new(2.0, 1.5, 0.75),
    ..Flash::new(Vec3::ZERO, 500.0, 1.0)
};
const EXPLOSION_SECONDS: f32 = 0.75;

impl Client {
    /// `CL_ParseTEnt_Sized` (FTENET-7.4).
    pub(super) fn read_sized_temp_entities(
        &mut self,
        r: &mut Reader<'_>,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        let size = r.short() & SHORT_BITS;
        let form = if size & QUAKE_FORM == 0 {
            Game::QuakeWorld
        } else {
            Game::Quake
        };
        let mut own = r.part(usize::try_from(size & !QUAKE_FORM).unwrap_or(0));
        loop {
            self.read_temp_entity(form, &mut own, rand, events)?;
            if own.bad() {
                let told = "Tempentity size did not match parsed size misread a gamecode packet\n";
                events.push(Event::Print(told.into()));
                return Ok(());
            }
            if own.done() {
                return Ok(());
            }
            let next = own.byte();
            if next != SVC_TEMP_ENTITY {
                let left = own.rest().len();
                let told = format!(
                    "Sized temp_entity data too large (next byte {next}, {left} bytes unread)\n"
                );
                events.push(Event::Print(told.into_bytes()));
                return Ok(());
            }
        }
    }

    /// `CL_ParseTEnt`: a temporary entity with the numbers of `form`.
    pub(in crate::client) fn read_temp_entity(
        &mut self,
        form: Game,
        r: &mut Reader<'_>,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        let number = r.byte();
        let kind = u8::try_from(number).ok();
        let kind = kind.and_then(|number| TempEntity::of(number, form));
        let kind = kind.ok_or(ParseError::TempEntity(number))?;
        match kind {
            TempEntity::Spike | TempEntity::SpikeQuad | TempEntity::Bullet => {
                let place = r.coords();
                self.show_plain((place, Vec3::ZERO), SPIKE_EFFECT, rand);
                events.push(Self::ricochet(rand, place));
            }
            TempEntity::SuperSpike | TempEntity::SuperSpikeQuad | TempEntity::SuperBullet => {
                let place = r.coords();
                self.show_plain((place, Vec3::ZERO), GUNSHOT_EFFECT, rand);
                events.push(Self::ricochet(rand, place));
            }
            TempEntity::WizardSpike => {
                let place = r.coords();
                self.show_plain((place, Vec3::ZERO), WIZSPIKE_EFFECT, rand);
                events.push(Self::temp_sound("wizard/hit.wav", place));
            }
            TempEntity::KnightSpike => {
                let place = r.coords();
                self.show_plain((place, Vec3::ZERO), KNIGHTSPIKE_EFFECT, rand);
                events.push(Self::temp_sound("hknight/hit.wav", place));
            }
            TempEntity::Gunshot | TempEntity::GunshotQuad => {
                self.show_plain((r.coords(), Vec3::ZERO), GUNSHOT_EFFECT, rand);
            }
            TempEntity::Gunshots => {
                let count = r.byte().wrapping_mul(SHOT);
                self.show_plain((r.coords(), Vec3::ZERO), (0, count), rand);
            }
            TempEntity::Blood => {
                let count = int_to_float(r.byte());
                self.show_burst(Classic::Hits, (r.coords(), Vec3::ZERO), count, rand);
            }
            TempEntity::LightningBlood => {
                let at = (r.coords(), Vec3::ZERO);
                self.show_burst(Classic::LightningHits, at, 1.0, rand);
            }
            TempEntity::LavaSplash => {
                self.show_burst(Classic::LavaSplash, (r.coords(), Vec3::ZERO), 1.0, rand);
            }
            TempEntity::Teleport => {
                self.show_burst(Classic::Teleport, (r.coords(), Vec3::ZERO), 1.0, rand);
            }
            TempEntity::PlasmaBurn => self.show_plain((r.coords(), Vec3::ZERO), PLASMA, rand),
            TempEntity::FlameJet => {
                let at = (r.coords(), r.coords());
                self.show_plain(at, (FLAME, r.byte()), rand);
            }
            TempEntity::Explosion
            | TempEntity::PlainExplosion
            | TempEntity::ExplosionQuad
            | TempEntity::TarExplosion
            | TempEntity::ColoredExplosion
            | TempEntity::NehahraExplosion
            | TempEntity::LitExplosion
            | TempEntity::BigExplosion => self.read_explosion(kind, r, rand, events),
            TempEntity::Lightning1 => self.read_beam(r, LIGHTNING1_MODEL),
            TempEntity::Lightning2 => self.read_beam(r, LIGHTNING2_MODEL),
            TempEntity::Lightning3 => self.read_beam(r, LIGHTNING3_MODEL),
            TempEntity::Beam => self.read_beam(r, BEAM_MODEL),
            TempEntity::ModelBeam => {
                r.string();
                self.read_beam(r, LIGHTNING2_MODEL);
            }
            TempEntity::SmallFlash => {
                let place = r.coords();
                self.show_flash(&Flash {
                    place,
                    ..SMALL_FLASH
                });
            }
            TempEntity::CustomFlash => self.read_custom_flash(r),
            TempEntity::RailTrail => {
                r.coords();
                r.coords();
            }
            TempEntity::NexBeam => {
                r.coords();
                r.coords();
                r.coords();
            }
            TempEntity::BloodSpray | TempEntity::Spark => {
                r.coords();
                r.bytes(AXES);
                r.byte();
            }
            TempEntity::Smoke | TempEntity::PlasmaHit => {
                r.coords();
                r.coords();
                r.byte();
            }
            TempEntity::BloodShower => {
                r.coords();
                r.coords();
                r.coord();
                r.short();
            }
            TempEntity::Rain | TempEntity::Snow => {
                r.coords();
                r.coords();
                r.coords();
                r.short();
                r.byte();
            }
            TempEntity::ParticleCube => {
                r.coords();
                r.coords();
                r.coords();
                r.short();
                r.byte();
                r.byte();
                r.coord();
            }
        }
        Ok(())
    }

    /// `CL_ParseBeam`.
    fn read_beam(&mut self, r: &mut Reader<'_>, model: usize) {
        let entity = r.entity();
        self.show_beam(entity, model, (r.coords(), r.coords()));
    }

    /// The light of a custom flash: its radius in eights of units, its time in 256ths of a second.
    fn read_custom_flash(&mut self, r: &mut Reader<'_>) {
        const RADIUS_STEP: f32 = 8.0;
        const PARTS: f32 = 256.0;
        const COLOR_STEPS: Vec3 = Vec3::new(127.0, 127.5, 127.0);
        let place = r.coords();
        let radius = int_to_float(r.byte()) * RADIUS_STEP;
        let seconds = (int_to_float(r.byte()) + 1.0) / PARTS;
        self.show_flash(&Flash {
            decay: radius / seconds,
            color: COLOR_STEPS.map(|steps| int_to_float(r.byte()) / steps),
            ..Flash::new(place, radius, seconds)
        });
    }

    fn read_explosion(
        &mut self,
        kind: TempEntity,
        r: &mut Reader<'_>,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) {
        let place = r.coords();
        let settings = self.settings.fteqw.effects;
        let mut effect = Classic::Explosion;
        let light = match kind {
            TempEntity::TarExplosion => {
                effect = Classic::TarExplosion;
                None
            }
            TempEntity::ColoredExplosion => {
                let (first, colors) = (r.byte(), r.byte());
                effect = Classic::Explosion2 { first, colors };
                Some(Flash {
                    place,
                    ..COLORED_EXPLOSION
                })
            }
            TempEntity::ExplosionQuad => Some(Flash {
                place,
                radius: settings.explosion_radius(),
                ..QUAD_EXPLOSION
            }),
            TempEntity::LitExplosion => {
                let color = Vec3::from([(); AXES].map(|()| int_to_float(r.byte()) / BYTE));
                Some(settings.lit_explosion(place, color))
            }
            TempEntity::NehahraExplosion => Some(settings.lit_explosion(place, r.coords())),
            TempEntity::BigExplosion => Some(Flash {
                place,
                radius: BIG_EXPLOSION.radius * settings.explosion_light,
                ..BIG_EXPLOSION
            }),
            _ => {
                let radius = settings.explosion_radius();
                Some(Flash {
                    decay: radius + radius,
                    color: settings.explosion_color,
                    fade: settings.explosion_fade,
                    ..Flash::new(place, radius, EXPLOSION_SECONDS)
                })
            }
        };
        self.show_burst(effect, (place, Vec3::ZERO), 1.0, rand);
        if let Some(light) = light.filter(|_| settings.explosion_light != 0.0) {
            self.show_flash(&light);
        }
        events.push(Self::temp_sound(EXPLOSION_SOUND, place));
        let has_sprite = match kind {
            TempEntity::Explosion | TempEntity::ExplosionQuad => {
                settings.explosion_sprite == ExplosionSprite::Shown
            }
            _ => false,
        };
        if has_sprite {
            self.show_model(EXPLOSION_SPRITE.to_owned(), place, (0, 0), SPRITE_RATE);
        }
    }
}

impl EffectSettings {
    /// The radius of the light of an explosion.
    fn explosion_radius(&self) -> f32 {
        const LEAST: f32 = 150.0;
        const MORE: f32 = 200.0;
        LEAST + self.explosion_light * MORE
    }

    /// The light of an explosion that has a colour of its own.
    fn lit_explosion(&self, place: Vec3, color: Vec3) -> Flash {
        const SHARE: f32 = 0.4;
        Flash {
            place,
            radius: self.explosion_radius(),
            color: color * SHARE,
            ..LIT_EXPLOSION
        }
    }
}

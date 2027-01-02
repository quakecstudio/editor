// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_tent.c, CL_SpawnSpriteEffect, CL_UpdateExplosions, CL_ParseEffect, CL_ParseTrailParticles, CL_ParsePointParticles, CLNQ_ParseParticleEffect
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/p_classic.c, PClassic_RunParticleEffectState, PClassic_ParticleTrail

//! How a client of FTE's server shows its effects (FTENET-11): particles by the names of effects,
//! lights that lose their colours, and models that run once.

use qc_vm::convert::{float_to_int, int_to_float};
use qs_sim::protocol::fteqw::{
    SVC_CUSTOM_EFFECT, SVC_EFFECT, SVC_EFFECT2, SVC_PARTICLE2, SVC_PARTICLE3, SVC_PARTICLE4,
    SVC_POINTPARTICLES, SVC_POINTPARTICLES1, SVC_TEMP_ENTITY_SIZED, SVC_TRAILPARTICLES,
};
use qs_sim::protocol::{EntAlpha, EntScale};
use qs_units::Vec3;

use super::settings::numbers;
use crate::client::{Client, Event, ModelIndex, ParseError};
use crate::message::{Reader, SHORT_BITS, SVC_PARTICLE};
use crate::models::{ModelKind, Random};
use crate::particles::classic::Classic;
use crate::scene::{EntitySlot, Paint, PoseBlend, SceneEntity};
use crate::view::AXES;

/// What is shown for an effect that the client does not have: its colour and its count.
const UNKNOWN_EFFECT: (i32, i32) = (15, 15);
/// The bytes of two places of floats, in Hexen II's particles.
const TWO_PLACES: usize = 24;

/// What of the player's settings changes how a server's effects look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectSettings {
    /// `r_explosionlight`: how large the light of an explosion is, from 0 for none to 1.
    pub explosion_light: f32,
    /// `r_explosionlight_colour` and `r_explosionlight_fade`.
    pub explosion_color: Vec3,
    pub explosion_fade: Vec3,
    pub explosion_sprite: ExplosionSprite,
    /// `cl_part_density_fade_start` and `cl_part_density_fade`: how far away the particles of a
    /// program begin to be fewer, and over how far each particle is lost. 0 loses none.
    pub density_fade_start: f32,
    pub density_fade: f32,
}

/// `cl_expsprite`: whether an explosion has a sprite in its middle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExplosionSprite {
    #[default]
    Shown,
    Hidden,
}

impl EffectSettings {
    /// FTE's own `r_explosionlight_colour` and `r_explosionlight_fade`.
    pub const EXPLOSION_COLOR: Vec3 = Vec3::new(4.0, 2.0, 0.5);
    pub const EXPLOSION_FADE: Vec3 = Vec3::new(0.784, 0.92, 0.48);

    /// The settings that `number` and `text` give by name, FTE's own for one that they lack.
    pub(super) fn read<'a>(
        number: impl Fn(&str) -> Option<f32>,
        text: impl Fn(&str) -> Option<&'a str>,
    ) -> Self {
        let usual = Self::default();
        let color =
            |name: &str, usual| text(name).map_or(usual, |text| Vec3::from(numbers::<AXES>(text)));
        Self {
            explosion_light: number("r_explosionlight")
                .map_or(usual.explosion_light, |light| light.clamp(0.0, 1.0)),
            explosion_color: color("r_explosionlight_colour", usual.explosion_color),
            explosion_fade: color("r_explosionlight_fade", usual.explosion_fade),
            explosion_sprite: match number("cl_expsprite") {
                Some(0.0) => ExplosionSprite::Hidden,
                _ => ExplosionSprite::Shown,
            },
            density_fade_start: number("cl_part_density_fade_start")
                .unwrap_or(usual.density_fade_start),
            density_fade: number("cl_part_density_fade").unwrap_or(usual.density_fade),
        }
    }
}

impl Default for EffectSettings {
    fn default() -> Self {
        const DENSITY_FADE: f32 = 1024.0;
        Self {
            explosion_light: 1.0,
            explosion_color: Self::EXPLOSION_COLOR,
            explosion_fade: Self::EXPLOSION_FADE,
            explosion_sprite: ExplosionSprite::Shown,
            density_fade_start: DENSITY_FADE,
            density_fade: DENSITY_FADE,
        }
    }
}

/// A light that goes out by itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Flash {
    /// The entity whose last light it takes the place of.
    pub(super) entity: EntitySlot,
    pub(super) place: Vec3,
    pub(super) radius: f32,
    pub(super) seconds: f32,
    /// How much smaller its radius gets in a second.
    pub(super) decay: f32,
    pub(super) color: Vec3,
    /// How much of each colour it loses in a second.
    pub(super) fade: Vec3,
    pub(super) minlight: f32,
}

impl Flash {
    /// `CL_AllocDlight`: a white light of no entity.
    pub(super) const fn new(place: Vec3, radius: f32, seconds: f32) -> Self {
        Self {
            entity: EntitySlot::NONE,
            place,
            radius,
            seconds,
            decay: 0.0,
            color: Vec3::splat(1.0),
            fade: Vec3::ZERO,
            minlight: 0.0,
        }
    }
}

/// A model that shows its frames once, `explosion_t`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct LiveModel {
    /// Its name, which finds it when the server gives its number to another.
    pub(super) model: String,
    pub(super) place: Vec3,
    pub(super) first_frame: i32,
    /// How many frames it shows, 0 for all from the first on.
    pub(super) frames: i32,
    /// Frames in a second.
    pub(super) rate: f32,
    pub(super) since: f32,
}

impl LiveModel {
    /// `CL_UpdateExplosions`: the model as it is at `time`, `None` when it has shown its last
    /// frame. A sprite stays as solid as it was, and another model fades out (FTENET-11.5).
    fn drawn(&self, time: f32, model: ModelIndex, kind: &ModelKind) -> Option<SceneEntity> {
        let (own, poses) = match kind {
            ModelKind::Sprite { frames } => (*frames, None),
            ModelKind::Animated(model) => (model.animation_count(), None),
            ModelKind::Alias { frames } => (frames.len(), Some(frames)),
            ModelKind::Brush => (2, None),
        };
        let is_sprite = match kind {
            ModelKind::Sprite { .. } => true,
            ModelKind::Alias { .. } | ModelKind::Animated(_) | ModelKind::Brush => false,
        };
        let count = match self.frames {
            0 => i32::try_from(own)
                .unwrap_or(i32::MAX)
                .wrapping_sub(self.first_frame),
            frames => frames,
        };
        let at = self.rate * (time - self.since);
        let frame = float_to_int(at);
        let before = frame.wrapping_sub(1);
        // A sprite that has shown its last frame gets smaller for the time of one more.
        let (shown, scale) = if is_sprite && frame == count {
            (before, 1.0 - (at - int_to_float(frame)))
        } else if (0..count).contains(&frame) {
            (frame, 1.0)
        } else {
            return None;
        };
        let number = |frame: i32| frame.wrapping_add(self.first_frame);
        let pose = |frame: i32| {
            let frame = usize::try_from(number(frame)).ok();
            let info = frame.and_then(|frame| poses?.get(frame));
            info.map_or(0, |info| info.first_pose)
        };
        Some(SceneEntity {
            entity: EntitySlot::NONE,
            model,
            origin: self.place,
            angles: <[f32; 3]>::default(),
            // `R_GetSpriteFrame` draws the older of the two frames.
            frame: number(before.max(0)),
            colormap: 0,
            skin: 0,
            syncbase: 0.0,
            poses: poses.map(|_| PoseBlend {
                previous: pose(before.max(0)),
                current: pose(shown),
                blend: at - int_to_float(frame),
            }),
            animation: None,
            alpha: if is_sprite {
                EntAlpha::DEFAULT
            } else {
                EntAlpha::encode(1.0 - at / int_to_float(count))
            },
            scale: EntScale::encode(scale),
            looks: None,
            paint: Paint::default(),
        })
    }
}

impl Client {
    /// Reads message `cmd` when it is one that shows an effect.
    pub(super) fn read_effect(
        &mut self,
        cmd: i32,
        r: &mut Reader<'_>,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) -> Option<Result<(), ParseError>> {
        match cmd {
            // A QuakeWorld client has no message of its game's for particles.
            SVC_PARTICLE => self.read_particle(r, rand),
            // `P_RunParticleEffect2` to `P_RunParticleEffect4` do nothing with the classic
            // particles.
            SVC_PARTICLE2 => {
                r.coords();
                r.bytes(TWO_PLACES);
                Self::skip_look(r);
            }
            SVC_PARTICLE3 => {
                r.coords();
                r.bytes(AXES);
                Self::skip_look(r);
            }
            SVC_PARTICLE4 => {
                r.coords();
                r.byte();
                Self::skip_look(r);
            }
            SVC_EFFECT | SVC_EFFECT2 => self.read_model_effect(cmd, r),
            SVC_TRAILPARTICLES => self.read_trail(r, rand),
            SVC_POINTPARTICLES | SVC_POINTPARTICLES1 => self.read_point(cmd, r, rand),
            sized if sized == i32::from(SVC_TEMP_ENTITY_SIZED) => {
                return Some(self.read_sized_temp_entities(r, rand, events));
            }
            SVC_CUSTOM_EFFECT => return Some(self.read_custom_effect(r, rand)),
            _ => return None,
        }
        Some(Ok(()))
    }

    /// The colour, the count and the kind of Hexen II's particles.
    fn skip_look(r: &mut Reader<'_>) {
        r.short();
        r.byte();
        r.byte();
    }

    /// `CL_ParseEffect`: a model that the server has named runs through its frames.
    fn read_model_effect(&mut self, cmd: i32, r: &mut Reader<'_>) {
        let place = r.coords();
        let mut number = || {
            if cmd == SVC_EFFECT2 {
                r.short() & SHORT_BITS
            } else {
                r.byte()
            }
        };
        let (model, first_frame) = (number(), number());
        let (frames, rate) = (r.byte(), int_to_float(r.byte()));
        let model = usize::try_from(model).ok();
        let model = model.and_then(|model| self.level.model_names.get(model).cloned());
        self.show_model(
            model.unwrap_or_default(),
            place,
            (first_frame, frames),
            rate,
        );
    }

    /// `CL_SpawnSpriteEffect`: `frames` frames of a model from `first_frame` on, all for 0.
    pub(super) fn show_model(
        &mut self,
        model: String,
        place: Vec3,
        (first_frame, frames): (i32, i32),
        rate: f32,
    ) {
        let since = self.clock.time;
        if let Some(told) = &mut self.fteqw {
            told.live_models.push(LiveModel {
                model,
                place,
                first_frame,
                frames,
                rate,
                since,
            });
        }
    }

    /// The effect that the server's program has given the number `effect` (FTENET-7.7).
    fn effect_of(&self, effect: i32) -> Option<Classic> {
        let number = usize::try_from(effect).ok()?;
        self.fteqw.as_ref()?.effects.get(&number).copied()
    }

    /// `CL_ParseTrailParticles`: blood for an effect that the client does not have.
    fn read_trail(&mut self, r: &mut Reader<'_>, rand: &mut dyn Random) {
        let entity = r.entity();
        let effect = r.short() & SHORT_BITS;
        let way = (r.coords(), r.coords());
        let effect = self.effect_of(effect).unwrap_or(Classic::Blood);
        self.show_trail(
            EntitySlot::new(usize::try_from(entity).unwrap_or(0)),
            effect,
            way,
            rand,
        );
    }

    /// `PClassic_ParticleTrail` of `entity`, whose next trail goes on from this one. The world
    /// stands for none (FTENET-11.2).
    pub(super) fn show_trail(
        &mut self,
        entity: EntitySlot,
        effect: Classic,
        way: (Vec3, Vec3),
        rand: &mut dyn Random,
    ) {
        let time = self.clock.time;
        let Some(step) = effect.trail_step() else {
            return self.show_burst(effect, (way.1, Vec3::ZERO), 1.0, rand);
        };
        let Some(told) = &mut self.fteqw else {
            return;
        };
        let left = told.leftovers.get(&entity).copied().unwrap_or(0.0);
        let trail = (effect, step);
        let left = self.particles.classic_trail(rand, time, trail, way, left);
        if entity != EntitySlot::NONE {
            told.leftovers.insert(entity, left);
        }
    }

    /// `CL_ParsePointParticles`: fewer particles far away (FTENET-7.7).
    fn read_point(&mut self, cmd: i32, r: &mut Reader<'_>, rand: &mut dyn Random) {
        let effect = r.short() & SHORT_BITS;
        let place = r.coords();
        let (direction, count) = if cmd == SVC_POINTPARTICLES1 {
            (Vec3::ZERO, 1.0)
        } else {
            (r.coords(), int_to_float(r.short() & SHORT_BITS))
        };
        let EffectSettings {
            density_fade_start: start,
            density_fade: fade,
            ..
        } = self.settings.fteqw.effects;
        let distance = (place - self.drawn.view.origin).length();
        let count = if fade > 0.0 && distance > start {
            count - (distance - start) / fade
        } else {
            count
        };
        if count < 0.0 {
            return;
        }
        match self
            .effect_of(effect)
            .filter(|effect| effect.trail_step().is_none())
        {
            Some(effect) => self.show_burst(effect, (place, direction), count, rand),
            None => self.show_plain((place, direction), UNKNOWN_EFFECT, rand),
        }
    }

    /// `R_RunParticleEffect`: `count` particles of `color` at a place, in a direction.
    pub(super) fn show_plain(
        &mut self,
        (place, direction): (Vec3, Vec3),
        (color, count): (i32, i32),
        rand: &mut dyn Random,
    ) {
        let time = self.clock.time;
        self.particles
            .run_effect(rand, time, place, direction, color, count);
    }

    /// `PClassic_RunParticleEffectState`: `count` of `effect` at a place, in a direction.
    pub(super) fn show_burst(
        &mut self,
        effect: Classic,
        (place, direction): (Vec3, Vec3),
        count: f32,
        rand: &mut dyn Random,
    ) {
        if effect == Classic::MuzzleFlash {
            self.show_light_of_shot(EntitySlot::NONE, (place, direction), rand);
            return;
        }
        let time = self.clock.time;
        let at = (place, direction, count);
        self.particles.classic_burst(rand, time, effect, at);
    }

    /// The light of a shot that `entity` fires from a place in a direction.
    pub(super) fn show_light_of_shot(
        &mut self,
        entity: EntitySlot,
        (place, direction): (Vec3, Vec3),
        rand: &mut dyn Random,
    ) {
        const AHEAD: f32 = 15.0;
        const LIGHT: Flash = Flash {
            decay: 1000.0,
            color: Vec3::new(1.5, 1.3, 1.0),
            fade: Vec3::new(1.5, 0.75, 0.375),
            minlight: 32.0,
            ..Flash::new(Vec3::ZERO, 200.0, 0.1)
        };
        const MORE: i32 = 31;
        self.show_flash(&Flash {
            entity,
            place: place + direction * AHEAD,
            radius: LIGHT.radius + int_to_float(rand.rand() & MORE),
            ..LIGHT
        });
    }

    /// `CL_AllocDlight`.
    pub(super) fn show_flash(&mut self, flash: &Flash) {
        let time = self.clock.time;
        let entity = i32::try_from(flash.entity.get()).unwrap_or(0);
        let light = self.lights.alloc(entity, time);
        light.origin = flash.place;
        light.radius = flash.radius;
        light.die = time + flash.seconds;
        light.decay = flash.decay;
        light.color = flash.color.get();
        light.fade = flash.fade.get();
        light.minlight = flash.minlight;
    }

    /// `CL_UpdateExplosions`: the models that the effects show now are drawn.
    pub(in crate::client) fn draw_model_effects(&mut self) {
        let time = self.clock.time;
        let Some(told) = &mut self.fteqw else {
            return;
        };
        let (level, drawn) = (&self.level, &mut self.drawn.entities);
        let most = self.limits.visedicts;
        told.live_models.retain(|live| {
            let named = level
                .model_names
                .iter()
                .position(|name| *name == live.model);
            let found = named.and_then(|at| Some((at, level.models.get(at)?.as_ref()?)));
            let Some((at, info)) = found else {
                return false;
            };
            let shown = live.drawn(time, ModelIndex::new(at), &info.kind);
            let stays = shown.is_some();
            drawn.extend(shown.filter(|_| drawn.len() < most));
            stays
        });
    }
}

#[cfg(test)]
pub(super) mod tests;

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_tent.c, CL_NewBeam, CL_AddBeam, CL_UpdateBeams, CL_SpawnSpriteEffect, CL_UpdateExplosions
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/p_classic.c, PClassic_RunParticleEffectState
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_rlight.c, R_UpdateLightStyle

//! The effects that the server, or a client's program, has a client show (FTENET-11).

use qc_edict::{EdictNumber, SoundEntity};
use qc_vm::convert::{float_to_int, int_to_float};
use qs_mdl::animated::{Blend, FrameState};
use qs_sim::angle_vectors;
use qs_sim::client_program::{
    Beam, BeamKind, Burst, ClientSound, DrawnAs, DrawnEntity, Effect, Flash, LightStyle,
    ModelEffect, PlainTrail, Shown, Trail,
};
use qs_sim::fteqw_network::TrailLook;
use qs_units::Vec3;

use crate::client::{Client, Event, ParseError};
use crate::models::{ModelKind, Random};
use crate::particles::classic::Classic;
use crate::scene::StyleRates;

/// How long a beam stays, and how far apart the models are that it is made of.
const BEAM_SECONDS: f32 = 0.2;
const BEAM_STEP: f32 = 30.0;

/// Whose numbers the entities of an effect are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shower {
    Server,
    /// The client's own program, or its menu.
    Program,
}

impl Shower {
    /// The number of an entity: a program's own are below 0, and 0 is for none.
    #[must_use]
    pub fn number(self, entity: EdictNumber) -> i32 {
        let number = i32::try_from(entity.index()).unwrap_or(0);
        match self {
            Self::Server => number,
            Self::Program => number.wrapping_neg(),
        }
    }
}

/// A beam that is on the screen, `beam_t`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct LiveBeam {
    kind: BeamKind,
    owner: i32,
    start: Vec3,
    end: Vec3,
    ends: f32,
}

/// A model that shows its frames once, `explosion_t`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct LiveModel {
    effect: ModelEffect,
    since: f32,
}

/// The file of the models that a beam is made of, `beamtypes`.
const fn beam_model(kind: BeamKind) -> &'static str {
    match kind {
        BeamKind::Lightning1 => "progs/bolt.mdl",
        BeamKind::Lightning2 => "progs/bolt2.mdl",
        BeamKind::Lightning3 => "progs/bolt3.mdl",
        BeamKind::Grapple => "progs/beam.mdl",
    }
}

impl LiveModel {
    /// `CL_UpdateExplosions`: the model as it is at `time`, `None` when it has shown its last
    /// frame. A sprite stays as solid as it was, and another model fades out.
    fn drawn(&self, time: f32, kind: &ModelKind) -> Option<DrawnEntity> {
        let (count, fades) = match kind {
            ModelKind::Sprite { frames } => (*frames, false),
            ModelKind::Alias { frames } => (frames.len(), true),
            ModelKind::Animated(model) => (model.animation_count(), true),
            ModelKind::Brush => (2, true),
        };
        let effect = &self.effect;
        let count = match effect.frames {
            0 => i32::try_from(count)
                .unwrap_or(i32::MAX)
                .wrapping_sub(effect.first_frame),
            frames => frames,
        };
        let at = effect.rate * (time - self.since);
        let frame = float_to_int(at);
        // A sprite that has shown its last frame gets smaller for the time of one more.
        let is_going = !fades && frame == count;
        if !is_going && !(0..count).contains(&frame) {
            return None;
        }
        let before = frame.wrapping_sub(1);
        let part = at - int_to_float(frame);
        let (shown, scale) = if is_going {
            (int_to_float(before), 1.0 - part)
        } else {
            (at, 1.0)
        };
        let between = shown - int_to_float(float_to_int(shown));
        let blend = |frame: i32, weight: f32| Blend {
            animation: frame.wrapping_add(effect.first_frame),
            time: 0.0,
            weight,
        };
        let mut state = FrameState::default();
        for (kept, blend) in state.regular.blends.iter_mut().zip([
            blend(before.max(0), 1.0 - between),
            blend(float_to_int(shown), between),
        ]) {
            *kept = blend;
        }
        let name = String::from_utf8_lossy(&effect.name);
        let angles = <[f32; 3]>::default();
        let (forward, right, up) = angle_vectors(angles);
        let alpha = if fades {
            1.0 - shown / int_to_float(count)
        } else {
            1.0
        };
        Some(DrawnEntity {
            shown: Shown::of(state),
            scale,
            alpha,
            ..DrawnEntity::of_model(&name, effect.place, angles, [forward, -right, up])
        })
    }
}

impl Client {
    /// Shows `effect`, or has the host play it when it is a sound.
    pub fn show_effect(
        &mut self,
        shower: Shower,
        effect: Effect,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) {
        match effect {
            Effect::Burst(burst) => self.show_burst(&burst, rand),
            Effect::Trail(trail) => self.show_trail(shower.number(trail.entity), &trail, rand),
            Effect::ModelTrail(trail) => {
                let names = &self.level.model_names;
                let at = names.iter().position(|name| *name == trail.model);
                let info = at.and_then(|at| self.level.models.get(at)?.as_ref());
                let flags = info.map_or(0, |info| info.flags.cast_unsigned());
                let Some(look) = TrailLook::usual(0, flags) else {
                    return;
                };
                let trail = Trail {
                    effect: look.effect,
                    start: trail.start,
                    end: trail.end,
                    seconds: trail.seconds,
                    entity: trail.entity,
                    plain: PlainTrail::Nothing,
                };
                self.show_trail(Shower::Server.number(trail.entity), &trail, rand);
            }
            Effect::Beam(beam) => self.show_beam(shower.number(beam.entity), beam),
            Effect::Flash(flash) => self.show_flash(0, &flash),
            Effect::Model(effect) => {
                let since = self.clock.time;
                if let Some(fteqw) = &mut self.fteqw {
                    fteqw.models.push(LiveModel { effect, since });
                }
            }
            Effect::LightStyle(style) => self.change_style(style),
            Effect::StaticEntity(entity) => {
                if let Some(fteqw) = &mut self.fteqw {
                    fteqw.program_statics.push(*entity);
                }
            }
            // `P_RunParticleWeather`, `P_RunParticleCube` and `P_RunParticleEffect2` to
            // `P_RunParticleEffect4` do nothing with the classic particles. `Surf_AddStain` does
            // nothing without `r_stains`.
            Effect::Weather(_) | Effect::Cube(_) | Effect::Scatter(_) | Effect::Stain(_) => {}
            Effect::Sound(_)
            | Effect::ChangeSound(_)
            | Effect::StopSound { .. }
            | Effect::StaticSound { .. }
            | Effect::Audio(_)
            | Effect::Listener(_)
            | Effect::Reverb(_) => {
                events.push(Event::Effect(shower, Box::new(effect)));
            }
        }
    }

    /// `P_RunParticleEffectState`: the first of the effects that there is, else the plain
    /// particles.
    pub(super) fn show_burst(&mut self, burst: &Burst, rand: &mut dyn Random) {
        let time = self.clock.time;
        let direction = burst.direction.unwrap_or(Vec3::ZERO);
        let known = burst.choices.iter().find_map(|(name, count)| {
            let effect = Classic::named(name)?;
            Some((effect, *count))
        });
        match (known, burst.plain) {
            (Some((Classic::MuzzleFlash, _)), _) => {
                self.flash_muzzle(burst.place, burst.direction, rand);
            }
            (Some((effect, count)), _) => {
                let at = (burst.place, direction, count);
                self.particles.classic(rand, time, effect, at);
            }
            (None, Some(plain)) => {
                let (color, count) = (plain.color, plain.count);
                self.particles
                    .run_effect(rand, time, burst.place, direction, color, count);
            }
            (None, None) => {}
        }
    }

    /// `MUZZLEFLASH_POINT`: only a light.
    fn flash_muzzle(&mut self, place: Vec3, direction: Option<Vec3>, rand: &mut dyn Random) {
        const AHEAD: f32 = 15.0;
        const RADIUS: f32 = 200.0;
        const MORE: i32 = 31;
        const LEAST: f32 = 32.0;
        const SECONDS: f32 = 0.1;
        const DECAY: f32 = 1000.0;
        const COLOR: Vec3 = Vec3::new(1.5, 1.3, 1.0);
        const FADE: Vec3 = Vec3::new(1.5, 0.75, 0.375);
        let ahead = direction.map_or(Vec3::ZERO, |direction| direction * AHEAD);
        let light = Flash {
            place: place + ahead,
            radius: RADIUS + int_to_float(rand.rand() & MORE),
            seconds: SECONDS,
            decay: DECAY,
            color: COLOR,
            fade: FADE,
        };
        self.show_flash(0, &light);
        if let Some(light) = self.lights.slots.iter_mut().find(|slot| {
            slot.origin == light.place && slot.radius.to_bits() == light.radius.to_bits()
        }) {
            light.minlight = LEAST;
        }
    }

    /// `CL_AllocDlight`: the light of `key`, or one of no entity when it is 0.
    pub(super) fn show_flash(&mut self, key: i32, flash: &Flash) {
        let time = self.clock.time;
        let light = self.lights.alloc(key, time);
        light.origin = flash.place;
        light.radius = flash.radius;
        light.die = time + flash.seconds;
        light.decay = flash.decay;
        light.color = flash.color.get();
        light.fade = flash.fade.get();
    }

    /// `P_ParticleTrail` of the thing that has the number `key`.
    pub(super) fn show_trail(&mut self, key: i32, trail: &Trail, rand: &mut dyn Random) {
        let (time, way) = (self.clock.time, (trail.start, trail.end));
        let effect = match (Classic::named(&trail.effect), trail.plain) {
            (Some(effect), _) => effect,
            (None, PlainTrail::Blood) => Classic::Blood,
            // `P_ParticleTrailIndex` does nothing with the classic particles.
            (None, PlainTrail::Nothing | PlainTrail::Colors { .. }) => return,
        };
        let Some(fteqw) = &mut self.fteqw else {
            return;
        };
        let left = fteqw.leftovers.get(&key).copied().unwrap_or(0.0);
        let left = if key == 0 { 0.0 } else { left };
        let left = self.particles.classic_trail(rand, time, effect, way, left);
        if key != 0 {
            fteqw.leftovers.insert(key, left);
        }
    }

    /// `CL_AddBeam`: a new beam of an entity takes the place of its last one.
    fn show_beam(&mut self, owner: i32, beam: Beam) {
        let ends = self.clock.time + BEAM_SECONDS;
        let Some(fteqw) = &mut self.fteqw else {
            return;
        };
        let live = LiveBeam {
            kind: beam.kind,
            owner,
            start: beam.start,
            end: beam.end,
            ends,
        };
        let beams = &mut fteqw.beams;
        match beams.iter_mut().find(|b| owner != 0 && b.owner == owner) {
            Some(known) => *known = live,
            None => beams.push(live),
        }
    }

    /// `R_UpdateLightStyle` (FTENET-8.4).
    fn change_style(&mut self, style: LightStyle) {
        /// `INVALID_LIGHTSTYLE`.
        const LAST_STYLE: usize = 0xffff;
        let Some(fteqw) = &mut self.fteqw else {
            return;
        };
        if style.number > LAST_STYLE {
            return;
        }
        fteqw.style_colors.insert(style.number, style.color);
        let styles = &mut self.level.lightstyles;
        if style.number >= styles.len() {
            styles.resize_with(style.number.saturating_add(1), Vec::new);
        }
        if let Some(pattern) = styles.get_mut(style.number) {
            *pattern = style.pattern;
        }
    }

    /// `svc_lightstyle`: the game's own server says that the light style `number` is `pattern`.
    ///
    /// # Errors
    ///
    /// [`ParseError::LightStyle`] for a style that the game does not have.
    pub(in crate::client) fn hear_light_style(
        &mut self,
        number: i32,
        pattern: Vec<u8>,
    ) -> Result<(), ParseError> {
        let style = usize::try_from(number).ok();
        if let (Some(number), Some(_)) = (style, &self.fteqw) {
            self.change_style(LightStyle {
                number,
                pattern,
                color: Vec3::splat(1.0),
            });
            return Ok(());
        }
        let own = style.and_then(|style| self.level.lightstyles.get_mut(style));
        *own.ok_or(ParseError::LightStyle(number))? = pattern;
        Ok(())
    }

    /// How the light styles of the game change.
    pub(in crate::client) fn style_rates(&self) -> StyleRates {
        match self.fteqw {
            Some(_) => StyleRates::Fteqw,
            None => self.state.style_rates(),
        }
    }

    /// The styles whose light is not white.
    pub(in crate::client) fn style_colors(&self) -> Vec<(usize, Vec3)> {
        let colors = self.fteqw.iter().flat_map(|fteqw| &fteqw.style_colors);
        colors
            .filter(|(_, color)| **color != Vec3::splat(1.0))
            .map(|(style, color)| (*style, *color))
            .collect()
    }

    /// `CL_UpdateBeams` and `CL_UpdateExplosions`: the models that the effects are made of now.
    /// The player's own beams start where the player is.
    pub(super) fn models_of_effects(&mut self, rand: &mut dyn Random) -> Vec<DrawnEntity> {
        let time = self.clock.time;
        let viewer = i32::try_from(self.level.viewentity).unwrap_or(-1);
        let eye = self.viewer_origin();
        let Some(fteqw) = &mut self.fteqw else {
            return Vec::new();
        };
        let mut drawn = Vec::new();
        fteqw.beams.retain(|beam| beam.ends >= time);
        for beam in &mut fteqw.beams {
            if beam.owner == viewer {
                beam.start = eye;
            }
            beam.add_to(&mut drawn, rand);
        }
        let level = &self.level;
        fteqw.models.retain(|live| {
            let name = String::from_utf8_lossy(&live.effect.name);
            let at = level.model_names.iter().position(|known| *known == name);
            let info = at.and_then(|at| level.models.get(at)?.as_ref());
            let shown = info.and_then(|info| live.drawn(time, &info.kind));
            let stays = shown.is_some();
            drawn.extend(shown);
            stays
        });
        drawn
    }

    /// Where the entity is that the player looks out of, without its eyes' height.
    fn viewer_origin(&self) -> Vec3 {
        let viewer = self.entities.get(self.level.viewentity);
        viewer.map_or_default(|entity| entity.origin)
    }

    /// The sound of FTEQW's that the player hears, kept for an agent (AGPLAY-2.16).
    pub(in crate::client) fn note_effect(&mut self, shower: Shower, effect: &Effect) {
        let Effect::Sound(sound) = effect else {
            return;
        };
        let ClientSound {
            entity,
            name,
            place,
            volume,
            attenuation,
            ..
        } = sound;
        if name.is_empty() || *volume <= 0.0 {
            return;
        }
        let origin = place.unwrap_or(self.drawn.view.origin);
        let entity = SoundEntity::new(shower.number(*entity));
        let name = String::from_utf8_lossy(name).into_owned();
        self.heard.sounds.start_named(
            self.level.viewentity,
            (entity, origin),
            name,
            (*volume, *attenuation),
        );
    }
}

impl LiveBeam {
    fn add_to(&self, drawn: &mut Vec<DrawnEntity>, rand: &mut dyn Random) {
        const TURN: i32 = 360;
        let (direction, mut left) = (self.end - self.start).normalize();
        let [pitch, yaw, _] = way_of(direction);
        let mut place = self.start;
        while left > 0.0 {
            let roll = int_to_float(rand.rand().checked_rem(TURN).unwrap_or(0));
            let (forward, right, up) = angle_vectors([-pitch, yaw, roll]);
            let angles = [pitch, yaw, roll];
            let name = beam_model(self.kind);
            let model = DrawnEntity::of_model(name, place, angles, [forward, -right, up]);
            drawn.push(DrawnEntity {
                drawn_as: DrawnAs::NO_SHADOW,
                ..model
            });
            place += direction * BEAM_STEP;
            left -= BEAM_STEP;
        }
    }
}

/// The pitch, up from the ground, and the yaw of a direction.
fn way_of(direction: Vec3) -> [f32; 3] {
    const UP: f32 = 90.0;
    const DOWN: f32 = 270.0;
    let [x, y, z] = direction.get();
    if x == 0.0 && y == 0.0 {
        return [if z > 0.0 { UP } else { DOWN }, 0.0, 0.0];
    }
    let pitch = z.atan2(x.hypot(y)).to_degrees();
    [pitch, y.atan2(x).to_degrees(), 0.0]
}

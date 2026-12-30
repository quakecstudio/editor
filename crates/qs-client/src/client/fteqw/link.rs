// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_ents.c, CL_LinkPacketEntities, CL_LinkStaticEntities

//! What a client of FTEQW's server draws in a frame (FTENET-9, FTENET-10).

use qc_edict::EdictNumber;
use qc_vm::convert::float_to_int;
use qs_sim::client_program::{
    Burst, ClothesColor, DrawnEntity, Flash, PlainTrail, StaticEntity, Trail,
};
use qs_sim::fteqw_network::{LinkContext, Linked, SteadyEffect};
use qs_sim::protocol::{EntAlpha, EntScale};
use qs_units::Vec3;

use super::{Fteqw, Shower};
use crate::client::game_state::GameState;
use crate::client::level::Level;
use crate::client::{Client, ModelIndex};
use crate::models::{ModelKind, Random};
use crate::scene::{EntitySlot, SceneEntity};

const PLAYER_MODEL: &str = "progs/player.mdl";

impl Client {
    /// Has the entities where they are now, and finds what is drawn for them. The parts of the map
    /// that move are drawn as those of the other games are.
    pub(in crate::client) fn link_fteqw(&mut self, rand: &mut dyn Random) {
        let Some(mut fteqw) = self.fteqw.take() else {
            return;
        };
        self.run_clock(&mut fteqw);
        let now = fteqw.clock.shown;
        let packs = [&fteqw.reader.before, &fteqw.reader.entities];
        fteqw.tracks.advance(packs, now, fteqw.settings.tracks);
        fteqw.flicker.at(now, &mut || rand.rand());
        self.keep_entities(&fteqw);
        let (linked, still) = self.link(&mut fteqw);
        let (parts, drawn) = self.level.parted(linked.entities);
        self.drawn.entities.extend(parts);
        fteqw.drawn = drawn;
        let program = fteqw.program_statics.iter();
        let program = program.map(|entity| entity.drawn.clone());
        (fteqw.still_parts, fteqw.still) = self.level.parted(still.into_iter().chain(program));
        self.fteqw = Some(fteqw);
        for light in linked.lights {
            let color = light.color * self.level.style_brightness(light.style, now);
            let flash = Flash {
                place: light.place,
                radius: light.radius,
                seconds: light.seconds,
                decay: 0.0,
                color,
                fade: Vec3::ZERO,
            };
            self.show_flash(number_of(light.entity), &flash);
        }
        self.light_statics(now);
        self.show_staying(rand);
        for trail in linked.trails {
            let shown = Trail {
                effect: trail.look.effect,
                start: trail.start,
                end: trail.end,
                seconds: self.clock.frametime,
                entity: trail.entity,
                plain: PlainTrail::Nothing,
            };
            self.show_trail(number_of(trail.entity), &shown, rand);
        }
        self.show_steady(linked.steady, rand);
        let effects = self.models_of_effects(rand);
        if let Some(fteqw) = &mut self.fteqw {
            fteqw.drawn.extend(effects);
        }
    }

    /// `P_EmitEffect`: how much of an effect shows is how long the frame takes.
    fn show_steady(&mut self, steady: Vec<SteadyEffect>, rand: &mut dyn Random) {
        const LONGEST: f32 = 0.1;
        if self.level.paused {
            return;
        }
        for steady in steady {
            let [_, _, up] = steady.axes;
            let burst = Burst {
                choices: vec![(steady.effect, self.clock.frametime.min(LONGEST))],
                place: steady.place,
                direction: Some(-up),
                plain: None,
            };
            self.show_burst(&burst, rand);
        }
    }

    /// The effects that the server's program has made to stay (FTENET-8.3).
    fn show_staying(&mut self, rand: &mut dyn Random) {
        if self.level.paused {
            return;
        }
        let now = f64::from(self.clock.time);
        let effects = self
            .fteqw
            .as_mut()
            .map_or_default(|fteqw| fteqw.reader.staying_effects(now, &mut || rand.rand()));
        // None of them is a sound, so none is for the host.
        for effect in effects {
            self.show_effect(Shower::Server, effect, rand, &mut Vec::new());
        }
    }

    /// The entities, linked, and those that stay where they are.
    fn link(&self, fteqw: &mut Fteqw) -> (Linked, Vec<DrawnEntity>) {
        let clothes = self.clothes();
        let names = &self.level.model_names;
        let player_model = names.iter().position(|name| name == PLAYER_MODEL);
        let context = LinkContext {
            time: f64::from(self.clock.time),
            server_time: fteqw.clock.shown,
            viewer: EdictNumber::new(self.level.viewentity),
            without: &fteqw.without,
            clothes: &clothes,
            player_model: player_model.and_then(|at| u16::try_from(at).ok()),
            models: &self.level,
            settings: &fteqw.settings.links,
            effects: fteqw.reader.effect_names(),
        };
        let mut linked = context.link(&fteqw.reader.entities, &mut fteqw.tracks, fteqw.flicker);
        let mut still = Vec::new();
        for sent in &fteqw.statics {
            let one = context.link_static(sent);
            still.extend(one.entities);
            linked.steady.extend(one.steady);
        }
        (linked, still)
    }

    /// The shirt and the trousers of each player.
    pub(super) fn clothes(&self) -> Vec<[ClothesColor; 2]> {
        const ROWS: i32 = 16;
        let row = |color: i32| {
            let row = color.checked_rem_euclid(ROWS).unwrap_or(0);
            ClothesColor::Row(u8::try_from(row).unwrap_or(0))
        };
        match &self.state {
            GameState::QuakeWorld(qw) => return qw.clothes().collect(),
            GameState::Quake | GameState::Hexen2(_) => {}
        }
        let scores = self.level.scores.iter();
        scores
            .map(|score| {
                let shirt = score.colors.checked_div(ROWS).unwrap_or(0);
                [row(shirt), row(score.colors)]
            })
            .collect()
    }

    /// The slots that the rest of the client reads: where the player is, what a sound follows and
    /// what a hit comes from.
    fn keep_entities(&mut self, fteqw: &Fteqw) {
        let time = self.clock.messages[0];
        let sent = &fteqw.reader.entities.entities;
        for (at, slot) in self.entities.iter_mut().enumerate().skip(1) {
            if !sent.contains_key(&EdictNumber::new(at)) {
                slot.model = 0;
            }
        }
        for (number, entity) in sent {
            let Ok(slot) = self.entity_num(number_of(*number)) else {
                continue;
            };
            let shown = fteqw.tracks.get(*number).map(|track| track.shifted);
            let shown = shown.unwrap_or(entity.shifted);
            // A QuakeWorld player's own place is the one that its client has predicted.
            let predicted = self.state.simulated_origin();
            let predicted = predicted.filter(|_| self.state.predicted_entity() == Some(slot));
            let origin = predicted.unwrap_or(shown.origin);
            let Some(kept) = self.entities.get_mut(slot) else {
                continue;
            };
            kept.msgtime = time;
            kept.msg_origins = [entity.origin; 2];
            kept.msg_angles = [entity.angles; 2];
            kept.origin = origin;
            kept.angles = shown.angles;
            kept.model = usize::from(entity.model);
            kept.frame = i32::from(entity.frame);
            kept.skin = entity.skin.cast_signed();
            kept.colormap = i32::from(entity.colormap);
            kept.effects = entity.effects.cast_signed();
        }
    }

    /// The lights that the entities have which a client's program made to stay.
    fn light_statics(&mut self, now: f32) {
        /// `light_lev` without `PFLAGS_FULLDYNAMIC` lights nothing.
        const LIGHTS: i32 = 128;
        const USUAL_RADIUS: f32 = 350.0;
        const SECONDS: f32 = 0.1;
        let Some(fteqw) = &self.fteqw else {
            return;
        };
        let of = |(at, entity): (usize, &StaticEntity)| {
            let style = u8::try_from(entity.light_style).unwrap_or(0);
            let radius = if entity.light_level == 0.0 {
                USUAL_RADIUS
            } else {
                entity.light_level
            };
            let color = if entity.light_color == Vec3::ZERO {
                Vec3::splat(1.0)
            } else {
                entity.light_color
            };
            let flash = Flash {
                place: entity.drawn.origin,
                radius,
                seconds: SECONDS,
                decay: 0.0,
                color: color * self.level.style_brightness(style, now),
                fade: Vec3::ZERO,
            };
            (
                i32::MIN.saturating_add(number_of(EdictNumber::new(at))),
                flash,
            )
        };
        let lights = fteqw.program_statics.iter().enumerate();
        let lights = lights.filter(|(_, entity)| entity.light_flags & LIGHTS != 0);
        let lights: Vec<_> = lights.map(of).collect();
        for (key, light) in lights {
            self.show_flash(key, &light);
        }
    }
}

impl Level {
    /// The parts of the map among `entities`, and the rest.
    pub(super) fn parted(
        &self,
        entities: impl IntoIterator<Item = DrawnEntity>,
    ) -> (Vec<SceneEntity>, Vec<DrawnEntity>) {
        let (mut parts, mut rest) = (Vec::new(), Vec::new());
        for drawn in entities {
            match self.map_part(&drawn) {
                Some(part) => parts.push(part),
                None => rest.push(drawn),
            }
        }
        (parts, rest)
    }

    /// The entity as a part of the map that the renderer draws, when that is what it is.
    fn map_part(&self, drawn: &DrawnEntity) -> Option<SceneEntity> {
        let at = usize::try_from(drawn.model).ok()?;
        let info = self.models.get(at)?.as_ref()?;
        match info.kind {
            ModelKind::Brush => {}
            ModelKind::Alias { .. } | ModelKind::Animated(_) | ModelKind::Sprite { .. } => {
                return None;
            }
        }
        let state = drawn.shown.state();
        let [shown, ..] = state.regular.blends;
        Some(SceneEntity {
            entity: EntitySlot::new(usize::try_from(drawn.key).unwrap_or(0)),
            model: ModelIndex::new(at),
            origin: drawn.origin,
            angles: drawn.angles,
            frame: shown.animation,
            skin: drawn.skin,
            alpha: EntAlpha::encode(drawn.alpha.max(f32::MIN_POSITIVE)),
            scale: EntScale::encode(drawn.scale),
            ..SceneEntity::default()
        })
    }

    /// `d_lightstylevalue`: how bright a light of the style is at `time`, 1 for one of no style.
    pub(super) fn style_brightness(&self, style: u8, time: f32) -> f32 {
        let pattern = self.lightstyles.get(usize::from(style));
        let pattern = pattern.filter(|_| style != 0);
        brightness(pattern.map_or(&[], Vec::as_slice), time)
    }
}

/// How bright a light is at `time` that follows `pattern`, 1 without one.
pub(super) fn brightness(pattern: &[u8], time: f32) -> f32 {
    const CHANGES: f32 = 10.0;
    const STEP: f32 = 22.0;
    const WHOLE: f32 = 256.0;
    if pattern.is_empty() {
        return 1.0;
    }
    let at = usize::try_from(float_to_int(time * CHANGES)).unwrap_or(0);
    let letter = at
        .checked_rem(pattern.len())
        .and_then(|at| pattern.get(at))
        .copied()
        .unwrap_or(b'm');
    f32::from(letter.saturating_sub(b'a')) * STEP / WHOLE
}

fn number_of(entity: EdictNumber) -> i32 {
    i32::try_from(entity.index()).unwrap_or(i32::MAX)
}

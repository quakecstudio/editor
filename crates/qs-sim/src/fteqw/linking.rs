// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_ents.c, CL_LinkPacketEntities, CL_LinkStaticEntities, CL_RotateAroundTag, CL_AddVWeapModel, CLQ1_AddPowerupShell
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/r_part.c, P_DefaultTrail

//! What a client draws for the server's entities, and the lights and trails that they give
//! (FTENET-10).

use std::rc::Rc;

use qc_builtins::engine_state::Cvars;
use qc_edict::EdictNumber;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qs_mdl::animated::{BoneMatrix, FrameState};
use qs_units::{Axis, Vec3};

use super::client_program::{ClothesColor, DrawnAs, DrawnEntity, Shader};
use super::deltas::SentEntities;
use super::sent::{ClothesUse, SentEntity};
use super::setting_values::SettingValues;
use super::skeletons::Shown;
use super::surfaces::ModelIndex;
use super::tracks::{Seen, Track, Tracks};
use crate::angle_vectors;

/// `effects`.
const BRIGHT_FIELD: u32 = 1;
const BRIGHT_LIGHT: u32 = 1 << 2;
const DIM_LIGHT: u32 = 1 << 3;
const NOT_DRAWN: u32 = 1 << 4;
const BLUE: u32 = 1 << 6;
const RED: u32 = 1 << 7;
const FLAME: u32 = 1 << 10;
const STARDUST: u32 = 1 << 11;
const GREEN: u32 = 1 << 18;
/// `EF_NOMODELFLAGS`: the flags in the high byte take the place of the model's own.
const OWN_FLAGS_ONLY: u32 = 1 << 23;
/// Where those are.
const FLAGS_SHIFT: u32 = 24;
/// `EF_HASPARTICLETRAIL`.
const HAS_TRAIL: u32 = 0xff80_0000 | BRIGHT_FIELD | FLAME | STARDUST;

/// `DPEF_NOGUNBOB`.
const STEADY_WEAPON: u32 = 1 << 8;
/// How each effect has the entity drawn.
const WAYS: [(u32, DrawnAs); 4] = [
    (1 << 5, DrawnAs::ADDED),
    (1 << 9, DrawnAs::FULL_BRIGHT),
    (1 << 12, DrawnAs::NO_SHADOW),
    (1 << 13, DrawnAs::THROUGH_WALLS),
];

/// `RENDER_VIEWMODEL` and `RENDER_EXTERIORMODEL`.
const IN_HAND: u8 = 4;
const EXTERIOR: u8 = 8;

/// `pflags`: a light that has a glow, and one that lights what is near it.
const GLOWS: u8 = 2;
const LIGHTS: u8 = 128;

/// The flags of a model.
const ROCKET: u32 = 1;
const TURNS: u32 = 1 << 3;

/// `tag_index` of a portal and its camera.
const PORTAL: u16 = 0xffff;
/// How many entities, each held at a tag of the next, are gone through.
const LONGEST_CHAIN: usize = 10;
/// What scales, sizes and tints of 1 are sent as.
const WHOLE_SCALE: f32 = 16.0;
const WHOLE_TINT: u8 = 32;
const OPAQUE: u8 = 254;
/// How long a light stays when the entity does not renew it.
const LIGHT_SECONDS: f32 = 0.1;

/// Which way round a model's pitch goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leaning {
    /// `mod_alias`: as `r_meshpitch` and `r_meshroll` say.
    AsMeshes,
    AsTheMap,
}

/// What the link has to know of a model.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkedModel {
    pub name: String,
    pub leaning: Leaning,
    pub flags: u32,
    /// The effects that the console commands `r_trail` and `r_effect` gave the model.
    pub trail: Option<Vec<u8>>,
    pub steady_effect: Option<Vec<u8>>,
}

/// The models of the game, by the server's numbers.
pub trait LinkedModels {
    /// `None` for a number that has no model, or one that could not be read.
    fn model(&self, number: ModelIndex) -> Option<LinkedModel>;
    /// `Mod_GetTag`: where a tag or a bone of the model is, from 1 on.
    fn tag(&self, number: ModelIndex, tag: u16, shown: &FrameState<'_>) -> Option<BoneMatrix>;
}

/// A colour, and the radius of the light that has it.
pub type LightColor = [f32; 4];

/// The settings that the look of the server's entities depends on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinkSettings {
    /// `r_brightlight_colour`, `r_dimlight_colour`, `r_bluelight_colour`, `r_redlight_colour` and
    /// `r_greenlight_colour`.
    pub bright: LightColor,
    pub dim: LightColor,
    pub blue: LightColor,
    pub red: LightColor,
    pub green: LightColor,
    /// `r_rocketlight_colour` and `r_rocketlight`.
    pub rocket: LightColor,
    pub rocket_light: f32,
    /// `r_lightflicker`: 0 has the lights shine evenly.
    pub flicker: f32,
    /// `r_powerupglow`: 0 is for players that give no light.
    pub player_glow: f32,
    /// `cl_model_bobbing`: 0 has turning things stay at their height.
    pub bobbing: f32,
    /// `r_meshpitch` and `r_meshroll`.
    pub mesh_pitch: f32,
    pub mesh_roll: f32,
    /// `v_powerupshell`: how strongly the shell around a thing shines whose effects are coloured.
    pub shell: f32,
}

impl Default for LinkSettings {
    fn default() -> Self {
        const BRIGHT: LightColor = [2.0, 1.0, 0.5, 400.0];
        const DIM: LightColor = [2.0, 1.0, 0.5, 200.0];
        const BLUE: LightColor = [0.5, 0.5, 3.0, 200.0];
        const RED: LightColor = [3.0, 0.5, 0.5, 200.0];
        const GREEN: LightColor = [0.5, 3.0, 0.5, 200.0];
        const ROCKET: LightColor = [2.0, 1.0, 0.25, 200.0];
        Self {
            bright: BRIGHT,
            dim: DIM,
            blue: BLUE,
            red: RED,
            green: GREEN,
            rocket: ROCKET,
            rocket_light: 1.0,
            flicker: 1.0,
            player_glow: 1.0,
            bobbing: 0.0,
            mesh_pitch: -1.0,
            mesh_roll: 1.0,
            shell: 0.0,
        }
    }
}

impl LinkSettings {
    /// The settings that `cvars` has, each of them as FTEQW starts with it when it is not there.
    #[must_use]
    pub fn of(cvars: &Cvars) -> Self {
        let otherwise = Self::default();
        let values = SettingValues(cvars);
        Self {
            bright: values.numbers("r_brightlight_colour", otherwise.bright),
            dim: values.numbers("r_dimlight_colour", otherwise.dim),
            blue: values.numbers("r_bluelight_colour", otherwise.blue),
            red: values.numbers("r_redlight_colour", otherwise.red),
            green: values.numbers("r_greenlight_colour", otherwise.green),
            rocket: values.numbers("r_rocketlight_colour", otherwise.rocket),
            rocket_light: values
                .number("r_rocketlight", otherwise.rocket_light)
                .clamp(0.0, 1.0),
            flicker: values.number("r_lightflicker", otherwise.flicker),
            player_glow: values.number("r_powerupglow", otherwise.player_glow),
            bobbing: values.number("cl_model_bobbing", otherwise.bobbing),
            mesh_pitch: values.number("r_meshpitch", otherwise.mesh_pitch),
            mesh_roll: values.number("r_meshroll", otherwise.mesh_roll),
            shell: values.number("v_powerupshell", otherwise.shell),
        }
    }

    /// The directions of a model that has these angles: forward, left and up.
    #[must_use]
    pub fn turned(&self, angles: [f32; 3], leaning: Leaning) -> [Vec3; 3] {
        let [pitch, yaw, roll] = angles;
        let (forward, right, up) = angle_vectors(match leaning {
            Leaning::AsTheMap => angles,
            Leaning::AsMeshes => [pitch * self.mesh_pitch, yaw, roll * self.mesh_roll],
        });
        [forward, -right, up]
    }

    /// `CLQ1_AddPowerupShell`: the shell around `drawn`, whose server's `effects` colour it.
    #[must_use]
    pub fn shell_of(&self, drawn: &DrawnEntity, effects: u32) -> Option<DrawnEntity> {
        if effects & (BLUE | RED | GREEN) == 0 || self.shell == 0.0 {
            return None;
        }
        // One around a weapon is so near that it may be only a little larger.
        let (name, size) = if drawn.drawn_as.has(DrawnAs::WEAPON) {
            ("powerups/shellweapon", "0.5")
        } else {
            ("powerups/shell", "3")
        };
        let script = format!(
            "{{
                program defaultpowerupshell
                sort additive
                deformVertexes wave 100 sin {size} 0 0 0
                noshadows
                surfaceparm nodlight
                {{
                    map $whiteimage
                    rgbgen entity
                    alphagen entity
                    blendfunc src_alpha one
                }}
            }}"
        );
        let own = drawn.tint.unwrap_or(Vec3::splat(1.0));
        let shines = |bit: u32| if effects & bit == 0 { 0.0 } else { 1.0 };
        Some(DrawnEntity {
            tint: Some(own.mul_each(Vec3::new(shines(RED), shines(GREEN), shines(BLUE)))),
            alpha: drawn.alpha * self.shell,
            shader: Some(Rc::new(Shader {
                name: name.as_bytes().to_vec(),
                script: Some(script.into_bytes()),
            })),
            ..drawn.clone()
        })
    }
}

/// What the link reads.
pub struct LinkContext<'c> {
    /// `cl.time`, and the server's clock as the client has it.
    pub time: f64,
    pub server_time: f32,
    /// The entity that the player looks out of, which the player does not see.
    pub viewer: EdictNumber,
    /// The entities that the client's program draws itself.
    pub without: &'c [EdictNumber],
    /// The shirt and the trousers of each player.
    pub clothes: &'c [[ClothesColor; 2]],
    /// The model of the players, `progs/player.mdl`.
    pub player_model: Option<u16>,
    pub models: &'c dyn LinkedModels,
    pub settings: &'c LinkSettings,
    /// The names of the server's effects, by their numbers.
    pub effects: &'c [Vec<u8>],
}

/// The light that an entity gives, in the place of the last one that it gave.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityLight {
    pub entity: EdictNumber,
    pub place: Vec3,
    pub radius: f32,
    pub color: Vec3,
    /// How long it stays.
    pub seconds: f32,
    /// The light style that it follows, 0 for one that is steady.
    pub style: u8,
}

/// The particles behind an entity that moves.
#[derive(Clone, Debug, PartialEq)]
pub struct EntityTrail {
    pub entity: EdictNumber,
    pub start: Vec3,
    pub end: Vec3,
    pub axes: [Vec3; 3],
    pub look: TrailLook,
}

/// Which trail it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrailLook {
    pub effect: Vec<u8>,
    /// The first of the colours of the palette that are shown when the client does not have the
    /// effect.
    pub color: Option<i32>,
}

/// The particles that an entity gives off all the time.
#[derive(Clone, Debug, PartialEq)]
pub struct SteadyEffect {
    pub entity: EdictNumber,
    pub effect: Vec<u8>,
    pub place: Vec3,
    pub axes: [Vec3; 3],
}

/// What is drawn for the server's entities in one frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Linked {
    pub entities: Vec<DrawnEntity>,
    pub lights: Vec<EntityLight>,
    pub trails: Vec<EntityTrail>,
    pub steady: Vec<SteadyEffect>,
}

/// `flickertime` and `flicker`: how bright the lights are, which changes 20 times in a second.
#[derive(Clone, Copy, Debug, Default)]
pub struct Flicker {
    since: i32,
    value: i32,
}

impl Flicker {
    /// The flicker at a time of the server.
    pub fn at(&mut self, server_time: f32, rand: &mut dyn FnMut() -> i32) {
        const CHANGES: f32 = 20.0;
        let now = float_to_int(server_time * CHANGES);
        if self.since != now {
            self.since = now;
            self.value = rand();
        }
    }

    /// How much larger the light of an entity is.
    fn of(self, entity: EdictNumber, settings: &LinkSettings) -> f32 {
        const BITS: i32 = 31;
        if settings.flicker == 0.0 {
            return 0.0;
        }
        int_to_float(self.value.wrapping_add(number_of(entity)) & BITS)
    }
}

/// The number of an entity as the client's programs have it.
fn number_of(entity: EdictNumber) -> i32 {
    i32::try_from(entity.index()).unwrap_or(i32::MAX)
}

impl LinkContext<'_> {
    /// `CL_LinkPacketEntities`: what is drawn for `sent`, whose entities are where `tracks` has them.
    pub fn link(&self, sent: &SentEntities, tracks: &mut Tracks, flicker: Flicker) -> Linked {
        let mut linked = Linked::default();
        let mut has_trail = Vec::new();
        let link = Link {
            sent,
            tracks,
            context: self,
            flicker,
        };
        for (entity, sent) in &sent.entities {
            if self.without.contains(entity) {
                continue;
            }
            let Some(track) = link.tracks.get(*entity) else {
                continue;
            };
            if link.add(sent, track, &mut linked) {
                has_trail.push(*entity);
            }
        }
        for entity in has_trail {
            tracks.see(entity);
        }
        linked
    }

    /// `CL_LinkStaticEntities`: what is drawn for an entity that stays as it is. It shows the frame that
    /// it came with, whose time is the client's own (FTENET-10.8).
    #[must_use]
    pub fn link_static(&self, sent: &SentEntity) -> Linked {
        let mut linked = Linked::default();
        let track = Track::standing(sent);
        let model = self.models.model(ModelIndex::new(sent.model.into()));
        let (Some(model), true) = (model, sent.model != 0) else {
            return linked;
        };
        let turn = self.settings.turned(sent.angles, model.leaning);
        let named = self.effect(sent.steady_effect);
        if let Some(effect) = named.or_else(|| model.steady_effect.clone()) {
            linked.steady.push(SteadyEffect {
                entity: EdictNumber::WORLD,
                effect,
                place: sent.origin,
                axes: turn,
            });
        }
        let shown = track.shown(double_to_float(self.time));
        let drawn = self.drawn(sent, &model, shown, (sent.origin, sent.angles));
        linked.entities.push(DrawnEntity { key: 0, ..drawn });
        linked
    }

    /// The name of an effect that the server gave a number.
    fn effect(&self, number: u16) -> Option<Vec<u8>> {
        let name = self.effects.get(usize::from(number))?;
        (number != 0 && !name.is_empty()).then(|| name.clone())
    }

    /// An entity as it is drawn, but for the tag that it may be held at (FTENET-10.1).
    fn drawn(
        &self,
        sent: &SentEntity,
        model: &LinkedModel,
        shown: Shown,
        (origin, angles): (Vec3, [f32; 3]),
    ) -> DrawnEntity {
        let ways = WAYS.into_iter().filter(|(bit, _)| sent.effects & bit != 0);
        let mut drawn_as = ways.fold(DrawnAs::default(), |ways, (_, way)| ways.with(way));
        drawn_as = drawn_as.with(self.part_of_the_player(sent));
        if drawn_as.has(DrawnAs::WEAPON) && sent.effects & STEADY_WEAPON != 0 {
            drawn_as = drawn_as.with(DrawnAs::STEADY);
        }
        let (player, [shirt, trousers]) = self.clothes_of(sent);
        let part = |color: u8| f32::from(color) / f32::from(WHOLE_TINT);
        let tint = sent
            .tint
            .iter()
            .any(|color| *color != WHOLE_TINT)
            .then(|| Vec3::from(sent.tint.map(part)));
        DrawnEntity {
            key: number_of(sent.entity),
            model: sent.model.into(),
            model_name: model.name.clone(),
            origin,
            old_origin: origin,
            angles,
            axes: self.settings.turned(angles, model.leaning),
            scale: f32::from(sent.scale) / WHOLE_SCALE,
            drawn_as,
            shown,
            player,
            shirt,
            trousers,
            tint,
            alpha: f32::from(sent.opacity.min(OPAQUE)) / f32::from(OPAQUE),
            glow: Vec3::from(sent.glow.map(part)),
            draw_flags: sent.draw_flags.into(),
            own_light: sent.own_light.into(),
            skin: sent.skin.cast_signed(),
            fatness: f32::from(sent.fatness) / WHOLE_SCALE,
            shader: None,
            custom_skin: None,
            lighting: None,
        }
    }

    /// Whether the entity is in the player's hand, or a part of the player that only others see.
    fn part_of_the_player(&self, sent: &SentEntity) -> DrawnAs {
        let mut ways = DrawnAs::default();
        if sent.render_flags & EXTERIOR != 0 || sent.entity == self.viewer {
            ways = ways.with(DrawnAs::EXTERNAL);
        }
        if sent.render_flags & IN_HAND != 0 {
            ways = ways.with(DrawnAs::WEAPON).with(DrawnAs::NEAR);
        }
        ways
    }

    fn clothes_of(&self, sent: &SentEntity) -> (Option<usize>, [ClothesColor; 2]) {
        const ROW: u16 = 0xf;
        const SHIRT_SHIFT: u32 = 4;
        let row = |bits: u16| ClothesColor::Row(u8::try_from(bits & ROW).unwrap_or(0));
        let plain = [ClothesColor::SHIRT, ClothesColor::TROUSERS];
        match sent.clothes() {
            ClothesUse::Rows => {
                let shirt = row(sent.colormap.wrapping_shr(SHIRT_SHIFT));
                (None, [shirt, row(sent.colormap)])
            }
            ClothesUse::Player => {
                let player = usize::from(sent.colormap).checked_sub(1);
                let known = player.and_then(|n| Some((Some(n), *self.clothes.get(n)?)));
                known.unwrap_or((None, plain))
            }
        }
    }
}

/// What one frame's link goes by.
struct Link<'l> {
    sent: &'l SentEntities,
    tracks: &'l Tracks,
    context: &'l LinkContext<'l>,
    flicker: Flicker,
}

impl Link<'_> {
    /// Adds what is drawn for one entity; whether its trail goes on from here in the next frame.
    fn add(&self, sent: &SentEntity, track: &Track, linked: &mut Linked) -> bool {
        let context = self.context;
        let settings = context.settings;
        let origin = track.shifted.origin;
        linked.lights.extend(self.glow(sent, origin));
        linked.lights.extend(self.own_light(sent, origin));
        // FTE draws a view of another place for a portal, which this client does not.
        if sent.model == 0 || sent.effects & NOT_DRAWN != 0 || sent.tag == PORTAL {
            return false;
        }
        let index = ModelIndex::new(sent.model.into());
        let Some(model) = context.models.model(index) else {
            return false;
        };
        let mut flags = sent.effects.wrapping_shr(FLAGS_SHIFT);
        if sent.effects & OWN_FLAGS_ONLY == 0 {
            flags |= model.flags;
        }

        let (mut place, mut angles) = (origin, track.shifted.angles);
        if flags & TURNS != 0 {
            const SPEED: f32 = 100.0;
            const WHOLE_TURN: f64 = 360.0;
            let turned =
                double_to_float(f64::from(SPEED * context.server_time).rem_euclid(WHOLE_TURN));
            angles = [0.0, turned, 0.0];
            if settings.bobbing != 0.0 {
                place[Axis::Z] += bob(context.time, sent.origin);
            }
        }
        let shown = track.shown(context.server_time);
        let mut drawn = context.drawn(sent, &model, shown, (place, angles));
        self.hold(&mut drawn, sent);

        let (end, axes) = (drawn.origin, drawn.axes);
        let second = ModelIndex::new(sent.second_model.into());
        if sent.second_model != 0
            && let Some(weapon) = context.models.model(second)
        {
            linked.entities.push(DrawnEntity {
                model: sent.second_model.into(),
                model_name: weapon.name,
                axes: settings.turned(drawn.angles, Leaning::AsTheMap),
                scale: 1.0,
                ..drawn.clone()
            });
        }
        linked
            .entities
            .extend(settings.shell_of(&drawn, sent.effects));
        linked.entities.push(drawn);

        let steady = context.effect(sent.steady_effect);
        if let Some(effect) = steady.or_else(|| model.steady_effect.clone()) {
            linked.steady.push(SteadyEffect {
                entity: sent.entity,
                effect,
                place: end,
                axes,
            });
        }
        let look = self.trail(sent, flags, &model);
        if flags & !TURNS == 0 && look.is_none() {
            return false;
        }
        if track.seen == Seen::New {
            return true;
        }
        if let Some(look) = look {
            linked.trails.push(EntityTrail {
                entity: sent.entity,
                start: trail_start(track.last_origin, end),
                end,
                axes,
                look,
            });
        }
        let has_light = sent.light_flags & (LIGHTS | GLOWS) != 0;
        if settings.rocket_light != 0.0 && flags & ROCKET != 0 && !has_light {
            let [red, green, blue, radius] = settings.rocket;
            let radius = radius + self.flicker.of(sent.entity, settings);
            linked.lights.push(EntityLight {
                entity: sent.entity,
                place: end + Vec3::new(0.0, 0.0, 1.0),
                radius: radius * settings.rocket_light,
                color: Vec3::new(red, green, blue),
                seconds: 0.0,
                style: 0,
            });
        }
        true
    }

    /// The light of an entity's `effects` (FTENET-10.3).
    fn glow(&self, sent: &SentEntity, origin: Vec3) -> Option<EntityLight> {
        /// A bright light is about where a player's weapon is.
        const WEAPON_HEIGHT: f32 = 16.0;
        let settings = self.context.settings;
        let is_player = self.context.player_model == Some(sent.model);
        if is_player && settings.player_glow == 0.0 {
            return None;
        }
        let has = |bit: u32| sent.effects & bit != 0;
        let is_colored = has(RED | GREEN | BLUE);
        let mut radius: f32 = 0.0;
        let mut color = Vec3::ZERO;
        for (bit, [red, green, blue, reach]) in [
            (BRIGHT_LIGHT, settings.bright),
            (DIM_LIGHT, settings.dim),
            (BLUE, settings.blue),
            (RED, settings.red),
            (GREEN, settings.green),
        ] {
            if !has(bit) {
                continue;
            }
            radius = radius.max(reach);
            // The plain lights only make the coloured ones reach farther.
            if !is_colored || bit & (BRIGHT_LIGHT | DIM_LIGHT) == 0 {
                color += Vec3::new(red, green, blue);
            }
        }
        let up = if has(BRIGHT_LIGHT) {
            WEAPON_HEIGHT
        } else {
            0.0
        };
        (radius != 0.0).then(|| EntityLight {
            entity: sent.entity,
            place: origin + Vec3::new(0.0, 0.0, up),
            radius: radius + self.flicker.of(sent.entity, settings),
            color,
            seconds: LIGHT_SECONDS,
            style: 0,
        })
    }

    /// The light of its `light_lev` and `color` (FTENET-10.4). One that only glows lights nothing.
    fn own_light(&self, sent: &SentEntity, origin: Vec3) -> Option<EntityLight> {
        const FULL: f32 = 1024.0;
        const RADIUS: f32 = 350.0;
        if sent.light_flags & LIGHTS == 0 {
            return None;
        }
        let [colors @ .., radius] = sent.light;
        let color = if colors.iter().all(|part| *part == 0) {
            Vec3::splat(1.0)
        } else {
            Vec3::from(colors.map(|part| f32::from(part) / FULL))
        };
        Some(EntityLight {
            entity: sent.entity,
            place: origin,
            radius: if radius == 0 { RADIUS } else { radius.into() },
            color,
            seconds: LIGHT_SECONDS,
            style: sent.light_style,
        })
    }

    /// `CL_RotateAroundTag`: puts an entity where the tag is that holds it (FTENET-10.5).
    fn hold(&self, drawn: &mut DrawnEntity, sent: &SentEntity) {
        let context = self.context;
        let mut held = sent;
        let mut place = BoneMatrix::from_columns(drawn.axes, drawn.origin);
        for _ in 0..LONGEST_CHAIN {
            let holder = usize::try_from(held.tag_entity).unwrap_or(0);
            if holder == 0 {
                break;
            }
            let holder = EdictNumber::new(holder);
            drawn.key = number_of(holder);
            let known = self.sent.entities.get(&holder);
            let Some((parent, track)) = known.zip(self.tracks.get(holder)) else {
                break;
            };
            let number = ModelIndex::new(parent.model.into());
            let model = context.models.model(number);
            let leaning = model.map_or(Leaning::AsTheMap, |model| model.leaning);
            if let Some(tag) =
                context
                    .models
                    .tag(number, held.tag, &track.shown(context.server_time).state())
            {
                place = tag.times(&place);
            }
            let axes = context.settings.turned(track.shifted.angles, leaning);
            place = BoneMatrix::from_columns(axes, track.shifted.origin).times(&place);
            drawn.drawn_as = drawn.drawn_as.with(context.part_of_the_player(parent));
            if drawn.drawn_as.has(DrawnAs::WEAPON)
                && drawn.player.is_none()
                && let (Some(player), [shirt, trousers]) = context.clothes_of(parent)
            {
                drawn.player = Some(player);
                drawn.shirt = shirt;
                drawn.trousers = trousers;
            }
            held = parent;
        }
        drawn.axes = place.columns();
        drawn.origin = place.place();
    }

    /// Which trail the entity leaves (FTENET-10.6).
    fn trail(&self, sent: &SentEntity, flags: u32, model: &LinkedModel) -> Option<TrailLook> {
        let named = |effect: Vec<u8>| TrailLook {
            effect,
            color: None,
        };
        if let Some(effect) = self.context.effect(sent.trail_effect) {
            return Some(named(effect));
        }
        if sent.effects & HAS_TRAIL != 0 || flags != 0 {
            return TrailLook::usual(sent.effects, flags);
        }
        model.trail.clone().map(named)
    }
}

impl TrailLook {
    /// `P_DefaultTrail`: the trail of an entity's effects, else of the flags of its model.
    #[must_use]
    pub fn usual(effects: u32, flags: u32) -> Option<Self> {
        const OF_EFFECTS: [(u32, &str, i32); 3] = [
            (BRIGHT_FIELD, "EF_BRIGHTFIELD", 70),
            (FLAME, "EF_FLAME", 70),
            (STARDUST, "EF_STARDUST", 70),
        ];
        const OF_MODELS: [(u32, &str, i32); 19] = [
            (ROCKET, "TR_ROCKET", 109),
            (1 << 1, "TR_GRENADE", 6),
            (1 << 2, "TR_BLOOD", 70),
            (1 << 4, "TR_WIZSPIKE", 60),
            (1 << 5, "TR_SLIGHTBLOOD", 70),
            (1 << 6, "TR_KNIGHTSPIKE", 238),
            (1 << 7, "TR_VORESPIKE", 154),
            // Hexen II's.
            (1 << 23, "tr_bloodshot", 136),
            (1 << 8, "tr_fireball", 424),
            (1 << 22, "tr_acidball", 440),
            (1 << 9, "tr_ice", 408),
            (1 << 11, "tr_spit", 260),
            (1 << 13, "tr_spell", 260),
            (1 << 17, "tr_vorpmissile", 302),
            (1 << 18, "tr_setstaff", 424),
            (1 << 19, "tr_magicmissile", 149),
            (1 << 20, "tr_boneshard", 384),
            (1 << 21, "tr_scarab", 254),
            (1 << 31, "TR_GREENBLOOD", 70),
        ];
        let of_effects = OF_EFFECTS.iter().find(|(bit, ..)| effects & bit != 0);
        let known = of_effects.or_else(|| OF_MODELS.iter().find(|(bit, ..)| flags & bit != 0));
        known.map(|(_, name, color)| Self {
            effect: name.as_bytes().to_vec(),
            color: Some(*color),
        })
    }
}

/// How high a thing is that bobs up and down where it is.
fn bob(time: f64, place: Vec3) -> f32 {
    const HEIGHT: f64 = 5.0;
    const REACH: f64 = 5.5;
    const SPEED: f64 = 3.0;
    const APART: f64 = 8.0;
    let phase = f64::from(place.x() + place.y()) / APART;
    double_to_float((time * SPEED + phase).sin().mul_add(REACH, HEIGHT))
}

/// Where a trail starts that ends at `end`: a thing that has gone too far leaves none.
fn trail_start(last: Vec3, end: Vec3) -> Vec3 {
    const FARTHEST: f32 = 128.0;
    let is_far = Axis::ALL
        .iter()
        .any(|axis| (last[*axis] - end[*axis]).abs() > FARTHEST);
    if is_far { end } else { last }
}

#[cfg(test)]
mod tests;

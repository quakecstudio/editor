// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_ents.c, CL_LinkPacketEntities, CL_LinkStaticEntities, CL_RotateAroundTag, CL_AddVWeapModel
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/r_part.c, P_DefaultTrail

//! What a client draws for the server's entities, and the lights and trails that they give
//! (FTENET-10).

use std::collections::BTreeMap;

use qc_builtins::fte::Axes;
use qc_edict::EdictNumber;
use qc_progs::Game;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qs_mdl::animated::BoneMatrix;
use qs_sim::protocol::fteqw::{ClothesUse, EntityState};
use qs_sim::protocol::{EntAlpha, EntScale};
use qs_units::{Axis, Vec3};

use super::effects::Flash;
use super::entities::SentEntities;
use super::settings::{GlowLight, LinkSettings};
use super::tracks::{Seen, Track, Tracks};
use crate::client::ModelIndex;
use crate::client::level::Level;
use crate::client::quakeworld::PLAYER_MODEL;
use crate::entity::LerpSettings;
use crate::models::{ModelInfo, ModelKind};
use crate::particles::classic::Classic;
use crate::scene::{DrawLooks, EntitySlot, Glare, Mixing, Paint, SceneEntity};

/// `effects`.
const BRIGHT_FIELD: u32 = 1;
const BRIGHT_LIGHT: u32 = 1 << 2;
const DIM_LIGHT: u32 = 1 << 3;
const NOT_DRAWN: u32 = 1 << 4;
const ADDED: u32 = 1 << 5;
const BLUE: u32 = 1 << 6;
const RED: u32 = 1 << 7;
const FULL_BRIGHT: u32 = 1 << 9;
const FLAME: u32 = 1 << 10;
const STARDUST: u32 = 1 << 11;
const GREEN: u32 = 1 << 18;
/// `EF_NOMODELFLAGS`: the flags in the high byte take the place of the model's own.
const OWN_FLAGS_ONLY: u32 = 1 << 23;
/// Where those are.
const FLAGS_SHIFT: u32 = 24;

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
/// What scales, tints and opacities of 1 are sent as.
const WHOLE_SCALE: i32 = 16;
const WHOLE_TINT: f32 = 32.0;
const OPAQUE: u8 = 254;
/// Hexen II's scale of 1.
const WHOLE_SCALE_HEXEN2: i32 = 100;
/// How long a light stays when the entity does not renew it.
const LIGHT_SECONDS: f32 = 0.1;

/// The particles behind an entity that moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct EntityTrail {
    pub(super) entity: EntitySlot,
    pub(super) start: Vec3,
    pub(super) end: Vec3,
    pub(super) effect: Classic,
}

/// The particles that an entity gives off all the time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SteadyEffect {
    pub(super) effect: Classic,
    pub(super) place: Vec3,
    pub(super) direction: Vec3,
}

/// A model in the player's hand.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Held {
    /// Where it is from the hand.
    place: BoneMatrix,
    leaning: Leaning,
    entity: SceneEntity,
}

impl Held {
    /// The model in a hand that is at `origin` and points along `angles`, and whether it is a
    /// mesh, which is drawn as the player's weapon is.
    pub(super) fn in_hand(&self, origin: Vec3, angles: [f32; 3]) -> (SceneEntity, Leaning) {
        let hand = matrix(Axes::of_angles(angles), origin);
        let place = hand.times(&self.place);
        (
            SceneEntity {
                origin: place.place(),
                angles: self.leaning.angles_of(&place),
                ..self.entity.clone()
            },
            self.leaning,
        )
    }
}

/// What is drawn for the server's entities in one frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Linked {
    pub(super) entities: Vec<SceneEntity>,
    pub(super) held: Vec<Held>,
    pub(super) lights: Vec<Flash>,
    pub(super) trails: Vec<EntityTrail>,
    pub(super) steady: Vec<SteadyEffect>,
}

/// `flickertime` and `flicker`: how bright the lights are, which changes 20 times in a second.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Flicker {
    since: i32,
    value: i32,
}

impl Flicker {
    /// The flicker at a time of the server.
    pub(super) fn at(&mut self, server_time: f32, rand: &mut dyn FnMut() -> i32) {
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
        let number = i32::try_from(entity.index()).unwrap_or(i32::MAX);
        int_to_float(self.value.wrapping_add(number) & BITS)
    }
}

/// Which way round a model's pitch goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Leaning {
    /// `mod_alias`: as `r_meshpitch` and `r_meshroll` say.
    AsMeshes,
    AsTheMap,
}

impl Leaning {
    const fn of(model: &ModelInfo) -> Self {
        match model.kind {
            ModelKind::Alias { .. } | ModelKind::Animated(_) => Self::AsMeshes,
            ModelKind::Brush | ModelKind::Sprite { .. } => Self::AsTheMap,
        }
    }

    /// The directions of a model that has these angles.
    fn axes(self, angles: [f32; 3], settings: &LinkSettings) -> Axes {
        match self {
            Self::AsTheMap => Axes::of_angles(angles),
            Self::AsMeshes => Axes::of_mesh_angles(angles, settings.mesh),
        }
    }

    /// The angles that the renderer turns a model by to have it stand so. It turns a mesh's pitch
    /// the other way.
    fn angles_of(self, place: &BoneMatrix) -> [f32; 3] {
        let directions = place.columns().map(Vec3::get);
        let [pitch, yaw, roll] = Axes::of_directions(directions).view_angles();
        match self {
            Self::AsTheMap => [pitch, yaw, roll],
            Self::AsMeshes => [-pitch, yaw, roll],
        }
    }
}

fn matrix(axes: Axes, place: Vec3) -> BoneMatrix {
    BoneMatrix::from_columns(axes.directions().map(Vec3::from), place)
}

/// What the link reads.
pub(super) struct LinkContext<'c> {
    /// `cl.time`, and the server's clock as the client has it.
    pub(super) time: f32,
    pub(super) server_time: f32,
    pub(super) level: &'c Level,
    pub(super) game: Game,
    pub(super) settings: &'c LinkSettings,
    pub(super) lerp: LerpSettings,
    pub(super) flicker: Flicker,
    /// The effects that the client has of those with a number.
    pub(super) effects: &'c BTreeMap<usize, Classic>,
}

impl LinkContext<'_> {
    /// `CL_LinkPacketEntities`: what is drawn for `sent`, whose entities are where `tracks` has
    /// them.
    pub(super) fn link(&self, sent: &SentEntities, tracks: &mut Tracks) -> Linked {
        let mut linked = Linked::default();
        let mut has_trail = Vec::new();
        for (entity, state) in &sent.entities {
            let Some(track) = tracks.get(*entity) else {
                continue;
            };
            if self.add(state, track, (sent, tracks), &mut linked) {
                has_trail.push(*entity);
            }
        }
        for entity in has_trail {
            tracks.see(entity);
        }
        linked
    }

    /// `CL_LinkStaticEntities`: what is drawn for an entity that stays as it is. It shows the frame
    /// that it came with, whose time is the client's own (FTENET-10.8).
    pub(super) fn link_static(
        &self,
        sent: &EntityState,
    ) -> Option<(SceneEntity, Option<SteadyEffect>)> {
        let model = self.model(sent.model)?;
        let leaning = Leaning::of(model);
        let place = matrix(leaning.axes(sent.angles, self.settings), sent.origin);
        let track = Track::standing(sent);
        let entity = SceneEntity {
            entity: EntitySlot::NONE,
            origin: sent.origin,
            angles: leaning.angles_of(&place),
            ..self.drawn(sent, model, &track, self.time)
        };
        Some((entity, self.steady(sent, &place)))
    }

    /// The model of a number; `None` for one that has none, or whose file could not be read.
    fn model(&self, number: u16) -> Option<&ModelInfo> {
        let models = &self.level.models;
        models
            .get(usize::from(number))
            .filter(|_| number != 0)?
            .as_ref()
    }

    /// Whether the entity looks as the players do, `cl_playerindex`.
    fn is_player(&self, sent: &EntityState) -> bool {
        let name = self.level.model_names.get(usize::from(sent.model));
        name.is_some_and(|name| name == PLAYER_MODEL)
    }

    /// The effect of a number. One that the client does not have shows nothing.
    fn effect(&self, number: u16) -> Option<Classic> {
        self.effects.get(&usize::from(number)).copied()
    }

    fn steady(&self, sent: &EntityState, place: &BoneMatrix) -> Option<SteadyEffect> {
        let effect = self.effect(sent.steady_effect)?;
        let [_, _, up] = place.columns();
        Some(SteadyEffect {
            effect,
            place: place.place(),
            direction: -up,
        })
    }

    /// An entity as it is drawn, but for where it is (FTENET-10.1).
    fn drawn(
        &self,
        sent: &EntityState,
        model: &ModelInfo,
        track: &Track,
        time: f32,
    ) -> SceneEntity {
        let (poses, animation) = match model.kind {
            ModelKind::Alias { .. } => (Some(track.poses(model, time, self.lerp)), None),
            ModelKind::Animated(_) => (None, Some(track.animation(time, self.lerp))),
            ModelKind::Brush | ModelKind::Sprite { .. } => (None, None),
        };
        let scale = i32::from(sent.scale);
        let (scale, looks) = match self.game {
            Game::Quake | Game::QuakeWorld => (EntScale::from_byte(sent.scale), None),
            Game::Hexen2 => (
                EntScale::DEFAULT,
                Some(DrawLooks {
                    scale: scale
                        .wrapping_mul(WHOLE_SCALE_HEXEN2)
                        .wrapping_div(WHOLE_SCALE),
                    drawflags: sent.draw_flags.into(),
                    abslight: sent.own_light.into(),
                    colorshade: 0,
                }),
            ),
        };
        let (colormap, colors) = self.clothes(sent);
        SceneEntity {
            entity: EntitySlot::new(sent.entity.index()),
            model: ModelIndex::new(sent.model.into()),
            frame: sent.frame.into(),
            colormap,
            skin: sent.skin.cast_signed(),
            poses,
            animation,
            alpha: if sent.opacity < OPAQUE {
                EntAlpha::from_byte(sent.opacity.saturating_add(1))
            } else {
                EntAlpha::DEFAULT
            },
            scale,
            looks,
            paint: Paint {
                tint: sent.tint.map(|part| f32::from(part) / WHOLE_TINT),
                colors,
                glare: if sent.effects & FULL_BRIGHT == 0 {
                    Glare::Lit
                } else {
                    Glare::Full
                },
                mixing: if sent.effects & ADDED != 0 {
                    Mixing::Added
                } else if sent.opacity < OPAQUE {
                    Mixing::Through
                } else {
                    Mixing::Over
                },
            },
            ..SceneEntity::default()
        }
    }

    /// The player whose clothes the entity has, as its game's client draws those, or the colours
    /// that it has without one.
    fn clothes(&self, sent: &EntityState) -> (i32, Option<i32>) {
        let number = i32::from(sent.colormap);
        match sent.clothes() {
            ClothesUse::Rows => (0, Some(number)),
            ClothesUse::Player => {
                let player = usize::from(sent.colormap).checked_sub(1);
                let score = player.and_then(|player| self.level.scores.get(player));
                let Some(score) = score else {
                    return (0, None);
                };
                match self.game {
                    Game::QuakeWorld if self.is_player(sent) => (number, None),
                    Game::Quake | Game::QuakeWorld => (0, Some(score.colors)),
                    Game::Hexen2 => (number, None),
                }
            }
        }
    }

    /// Adds what is drawn for one entity; whether its trail goes on from here in the next frame.
    fn add(
        &self,
        sent: &EntityState,
        track: &Track,
        around: (&SentEntities, &Tracks),
        linked: &mut Linked,
    ) -> bool {
        let settings = self.settings;
        linked.lights.extend(self.glow(sent, track.origin));
        linked.lights.extend(self.own_light(sent, track.origin));
        // FTE draws a view of another place for a portal, which this client does not.
        if sent.effects & NOT_DRAWN != 0 || sent.tag == PORTAL {
            return false;
        }
        let Some(model) = self.model(sent.model) else {
            return false;
        };
        let mut flags = sent.effects.wrapping_shr(FLAGS_SHIFT);
        if sent.effects & OWN_FLAGS_ONLY == 0 {
            flags |= model.flags.cast_unsigned();
        }
        let (mut origin, mut angles) = (track.origin, track.angles);
        if flags & TURNS != 0 {
            const SPEED: f32 = 100.0;
            const WHOLE_TURN: f32 = 360.0;
            angles = [0.0, (SPEED * self.server_time).rem_euclid(WHOLE_TURN), 0.0];
            if settings.bobbing != 0.0 {
                origin[Axis::Z] += bob(self.time.into(), sent.origin);
            }
        }
        let leaning = Leaning::of(model);
        let own = matrix(leaning.axes(angles, settings), origin);
        let mut shown = Shown {
            place: own,
            sight: Sight::of(sent, self.level),
            entity: self.drawn(sent, model, track, self.server_time),
        };
        self.hold(&mut shown, sent, around);
        let place = shown.place;
        if let Some(weapon) = self.model(sent.second_model) {
            // `CL_AddVWeapModel`: it stands by the angles alone.
            linked.show(
                Shown {
                    place: matrix(Axes::of_angles(angles), place.place()),
                    sight: shown.sight,
                    entity: SceneEntity {
                        model: ModelIndex::new(sent.second_model.into()),
                        scale: EntScale::DEFAULT,
                        ..shown.entity.clone()
                    },
                },
                Leaning::of(weapon),
            );
        }
        linked.show(shown, leaning);
        linked.steady.extend(self.steady(sent, &place));

        let trail = match sent.trail_effect {
            0 => usual_trail(sent.effects, flags),
            effect => self.effect(effect),
        };
        if flags & !TURNS == 0 && trail.is_none() {
            return false;
        }
        if track.seen == Seen::New {
            return true;
        }
        let end = place.place();
        linked.trails.extend(trail.map(|effect| EntityTrail {
            entity: EntitySlot::new(sent.entity.index()),
            start: trail_start(track.last_origin, end),
            end,
            effect,
        }));
        let has_light = sent.light_flags & (LIGHTS | GLOWS) != 0;
        if settings.rocket_light != 0.0 && flags & ROCKET != 0 && !has_light {
            let GlowLight { color, radius } = settings.rocket;
            let radius = radius + self.flicker.of(sent.entity, settings);
            linked.lights.push(Flash {
                entity: EntitySlot::new(sent.entity.index()),
                color,
                ..Flash::new(
                    end + Vec3::new(0.0, 0.0, 1.0),
                    radius * settings.rocket_light,
                    0.0,
                )
            });
        }
        true
    }

    /// The light of an entity's `effects` (FTENET-10.3).
    fn glow(&self, sent: &EntityState, origin: Vec3) -> Option<Flash> {
        /// A bright light is about where a player's weapon is.
        const WEAPON_HEIGHT: f32 = 16.0;
        let settings = self.settings;
        if self.is_player(sent) && settings.player_glow == 0.0 {
            return None;
        }
        let has = |bit: u32| sent.effects & bit != 0;
        let is_colored = has(RED | GREEN | BLUE);
        let mut reach: f32 = 0.0;
        let mut sum = Vec3::ZERO;
        for (bit, GlowLight { color, radius }) in [
            (BRIGHT_LIGHT, settings.bright),
            (DIM_LIGHT, settings.dim),
            (BLUE, settings.blue),
            (RED, settings.red),
            (GREEN, settings.green),
        ] {
            if !has(bit) {
                continue;
            }
            reach = reach.max(radius);
            // The plain lights only make the coloured ones reach farther.
            if !is_colored || bit & (BRIGHT_LIGHT | DIM_LIGHT) == 0 {
                sum += color;
            }
        }
        let up = if has(BRIGHT_LIGHT) {
            WEAPON_HEIGHT
        } else {
            0.0
        };
        (reach != 0.0).then(|| Flash {
            entity: EntitySlot::new(sent.entity.index()),
            color: sum,
            ..Flash::new(
                origin + Vec3::new(0.0, 0.0, up),
                reach + self.flicker.of(sent.entity, settings),
                LIGHT_SECONDS,
            )
        })
    }

    /// The light of its `light_lev` and `color` (FTENET-10.4). One that only glows lights nothing.
    fn own_light(&self, sent: &EntityState, origin: Vec3) -> Option<Flash> {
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
        let radius = if radius == 0 { RADIUS } else { radius.into() };
        Some(Flash {
            entity: EntitySlot::new(sent.entity.index()),
            color: color
                * self
                    .level
                    .style_brightness(sent.light_style, self.server_time),
            ..Flash::new(origin, radius, LIGHT_SECONDS)
        })
    }

    /// `CL_RotateAroundTag`: puts an entity where the tag is that holds it (FTENET-10.5).
    fn hold(&self, shown: &mut Shown, sent: &EntityState, (all, tracks): (&SentEntities, &Tracks)) {
        let mut held = sent;
        for _ in 0..LONGEST_CHAIN {
            let holder = usize::try_from(held.tag_entity).unwrap_or(0);
            if holder == 0 {
                break;
            }
            let holder = EdictNumber::new(holder);
            let known = all.entities.get(&holder);
            let Some((parent, track)) = known.zip(tracks.get(holder)) else {
                break;
            };
            let model = self.model(parent.model);
            if let Some(ModelKind::Animated(bones)) = model.map(|model| &model.kind)
                && let Some(tag) = usize::from(held.tag).checked_sub(1)
            {
                let animation = track.animation(self.server_time, self.lerp);
                if let Some(tag) = bones.tag_place(tag, &animation.state()) {
                    shown.place = tag.times(&shown.place);
                }
            }
            let leaning = model.map_or(Leaning::AsTheMap, Leaning::of);
            let axes = leaning.axes(track.angles, self.settings);
            shown.place = matrix(axes, track.origin).times(&shown.place);
            shown.sight = shown.sight.max(Sight::of(parent, self.level));
            let entity = &mut shown.entity;
            if shown.sight == Sight::InHand && entity.colormap == 0 && entity.paint.colors.is_none()
            {
                (entity.colormap, entity.paint.colors) = self.clothes(parent);
            }
            held = parent;
        }
    }
}

/// Who sees an entity, and where. What is held by something takes the later of the two.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Sight {
    InTheWorld,
    InHand,
    /// Others than the player, and the player in mirrors.
    OfOthers,
}

impl Sight {
    /// Where `sent` is drawn for the player of `level`.
    fn of(sent: &EntityState, level: &Level) -> Self {
        if sent.render_flags & EXTERIOR != 0 || sent.entity.index() == level.viewentity {
            Self::OfOthers
        } else if sent.render_flags & IN_HAND != 0 {
            Self::InHand
        } else {
            Self::InTheWorld
        }
    }
}

/// An entity with a model, and where it is.
struct Shown {
    place: BoneMatrix,
    sight: Sight,
    entity: SceneEntity,
}

impl Linked {
    fn show(&mut self, shown: Shown, leaning: Leaning) {
        let Shown {
            place,
            sight,
            entity,
        } = shown;
        match sight {
            Sight::OfOthers => {}
            Sight::InHand => self.held.push(Held {
                place,
                leaning,
                entity,
            }),
            Sight::InTheWorld => self.entities.push(SceneEntity {
                origin: place.place(),
                angles: leaning.angles_of(&place),
                ..entity
            }),
        }
    }
}

/// `P_DefaultTrail`: the trail of an entity's effects, else of the flags of its model. FTE's
/// classic particles have none for a flame, for stardust and for Hexen II's flags.
fn usual_trail(effects: u32, flags: u32) -> Option<Classic> {
    const OF_MODELS: [(u32, Classic); 7] = [
        (ROCKET, Classic::Rocket),
        (1 << 1, Classic::Grenade),
        (1 << 2, Classic::Blood),
        (1 << 4, Classic::Tracer),
        (1 << 5, Classic::SlightBlood),
        (1 << 6, Classic::Tracer2),
        (1 << 7, Classic::Voor),
    ];
    if effects & BRIGHT_FIELD != 0 {
        return Some(Classic::BrightField);
    }
    if effects & (FLAME | STARDUST) != 0 {
        return None;
    }
    let known = OF_MODELS.iter().find(|(bit, _)| flags & bit != 0);
    known.map(|(_, effect)| *effect)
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

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2011 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, PF_DeltaListen, PF_getentity, AngleVectorsIndex, CSQC_PitchScaleForModelIndex, CSQC_LerpStateToCSQC, CSQC_EntStateToCSQC, CSQC_PlayerStateToCSQC, CSQC_DeltaPlayer, CSQC_DeltaStart, CSQC_DeltaUpdate, CSQC_DeltaEnd

//! The server's own entities, which a client's program may ask about, and may draw in place of the
//! engine (CSM-29).

use std::collections::BTreeMap;
use std::rc::Rc;

use qc_builtins::engine_state::Precache;
use qc_builtins::fte::Function;
use qc_edict::EdictNumber;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, float_to_uint, int_to_float};
use qs_mdl::mdl::MDL_EF_ROTATE;
use qs_units::{Bounds, Vec3};

use super::effects::{Effect, ModelTrail};
use super::frame::ClothesColor;
use super::sent::{
    ClothesUse, FrameChange, GROWS_FROM_ORIGIN, SentEntity, SentPlayer, Shifted, SolidSize,
};
use super::side::{Access, Flavour};
use crate::angle_vectors;
use crate::fteqw::animations::ModelFile;
use crate::fteqw::map::MapCall;
use crate::fteqw::spawning::SOLID_BSP;
use crate::server::ServerCall;

/// `MASK_DELTA`: the bit of `drawmask` that stands for the engine's own entities.
const DRAWN_WITH_ENGINES: f32 = 1.0;
const SOLID_NOT: f32 = 0.0;
const SOLID_BBOX: f32 = 2.0;
/// `MAX_PRECACHE_MODELS`.
const MOST_MODELS: u16 = 16384;
/// What a colour of a tint and a scale of 1 are sent as.
const FULL_TINT: f32 = 32.0;
const FULL_SCALE: f32 = 16.0;
/// How much a unit of speed is sent as.
const SPEED_STEPS: f32 = 8.0;
/// An entity that is all there, and one that does not say, which a program has as 0.
const OPAQUE: f32 = 254.0;
/// How fast a model that turns does, in degrees a second.
const TURNING_SPEED: f32 = 100.0;
/// The share of a player's pitch that its model leans by.
const LEANING: f64 = 0.333;

/// `RSES_NOLERP`, `RSES_NOROTATE` and `RSES_NOTRAILS`: what the engine leaves to the program.
const UNSHIFTED: u32 = 1;
const UNTURNED: u32 = 2;
const NO_TRAILS: u32 = 4;

/// `deltafunction` and `deltaflags`: what a program has called for the entities of a model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Listener {
    function: i32,
    flags: u32,
}

/// The server's entities that the program shows, each with the program's entity for it.
#[derive(Clone, Debug, Default)]
pub(super) struct Followed {
    /// The listener for every model that has none of its own in `by_model`.
    every: Option<Listener>,
    by_model: BTreeMap<u16, Listener>,
    /// `csqcdelta_playerents`, by the player's place in the list.
    players: BTreeMap<usize, EdictNumber>,
    /// `csqcdelta_pack_new`.
    entities: BTreeMap<EdictNumber, EdictNumber>,
}

impl Followed {
    fn listener(&self, model: u16) -> Option<Listener> {
        let own = self.by_model.get(&model).copied();
        own.or(self.every)
            .filter(|listener| listener.function != 0 && model < MOST_MODELS)
    }

    /// The program's entity for the server's entity `sent`.
    pub(super) fn shown(&self, sent: EdictNumber) -> Option<EdictNumber> {
        let place = sent.index().checked_sub(1);
        let player = place.and_then(|place| self.players.get(&place));
        player.or_else(|| self.entities.get(&sent)).copied()
    }
}

/// What `getentity` asks for, by FTE's numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Query {
    /// `GE_MAXENTS`: how many entities there is room for.
    Room,
    Active,
    Place(Place),
    Look(Look),
}

/// What is told of players and of other entities alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Origin,
    Angles,
    Forward,
    Right,
    Up,
    /// The place, and the directions in `v_forward`, `v_right` and `v_up`.
    OriginAndDirections,
    Mins,
    Maxs,
    AbsMin,
    AbsMax,
    Model,
}

/// What a player has another answer to than another entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    Scale,
    Alpha,
    Tint,
    Trousers,
    Shirt,
    Skin,
    Light,
    SecondModel,
    Effects,
    Frame,
    Fatness,
    DrawFlags,
    OwnLight,
    Glow,
    GlowSize,
    GlowColor,
    LightStyle,
    LightFlags,
    LightColor,
    LightRadius,
    TagEntity,
    Tag,
    Gravity,
    TrailEffect,
}

impl Query {
    /// `GE_MAXENTS` to `GE_TRAILEFFECTNUM`.
    const NUMBERS: &[(i32, Self)] = &[
        (-1, Self::Room),
        (0, Self::Active),
        (1, Self::Place(Place::Origin)),
        (2, Self::Place(Place::Forward)),
        (3, Self::Place(Place::Right)),
        (4, Self::Place(Place::Up)),
        (5, Self::Look(Look::Scale)),
        (6, Self::Place(Place::OriginAndDirections)),
        (7, Self::Look(Look::Alpha)),
        (8, Self::Look(Look::Tint)),
        (9, Self::Look(Look::Trousers)),
        (10, Self::Look(Look::Shirt)),
        (11, Self::Look(Look::Skin)),
        (12, Self::Place(Place::Mins)),
        (13, Self::Place(Place::Maxs)),
        (14, Self::Place(Place::AbsMin)),
        (15, Self::Place(Place::AbsMax)),
        (16, Self::Look(Look::Light)),
        (200, Self::Place(Place::Model)),
        (201, Self::Look(Look::SecondModel)),
        (202, Self::Look(Look::Effects)),
        (203, Self::Look(Look::Frame)),
        (204, Self::Place(Place::Angles)),
        (205, Self::Look(Look::Fatness)),
        (206, Self::Look(Look::DrawFlags)),
        (207, Self::Look(Look::OwnLight)),
        (208, Self::Look(Look::Glow)),
        (209, Self::Look(Look::GlowSize)),
        (210, Self::Look(Look::GlowColor)),
        (211, Self::Look(Look::LightStyle)),
        (212, Self::Look(Look::LightFlags)),
        (213, Self::Look(Look::LightColor)),
        (214, Self::Look(Look::LightRadius)),
        (215, Self::Look(Look::TagEntity)),
        (216, Self::Look(Look::Tag)),
        (217, Self::Look(Look::Gravity)),
        (218, Self::Look(Look::TrailEffect)),
    ];

    fn from_number(number: i32) -> Option<Self> {
        let known = Self::NUMBERS.iter().find(|(known, _)| *known == number);
        known.map(|(_, query)| *query)
    }
}

/// An answer of `getentity`'s.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Told {
    Number(f32),
    Vector(Vec3),
}

impl Told {
    fn whole(value: u32) -> Self {
        Self::Number(double_to_float(f64::from(value)))
    }

    fn color(value: ClothesColor) -> Self {
        Self::whole(value.number())
    }
}

/// Where a player or another entity is, how large it is and what model it has.
struct Standing<'a> {
    shifted: &'a Shifted,
    size: Bounds,
    model: u16,
}

impl SentPlayer {
    const fn standing(&self) -> Standing<'_> {
        Standing {
            shifted: &self.shifted,
            size: self.size,
            model: self.model,
        }
    }

    /// What `getentity` gives of the player that wears `shirt` and `trousers`.
    fn told(&self, look: Look, [shirt, trousers]: [ClothesColor; 2]) -> Told {
        const EIGHTH: f32 = 0.125;
        match look {
            Look::Scale => Told::Number(self.scale / FULL_SCALE),
            Look::Alpha => Told::Number(f32::from(self.opacity) / f32::from(u8::MAX)),
            Look::Tint => Told::Vector(Vec3::from(self.tint.map(f32::from)) * EIGHTH),
            Look::Trousers => Told::color(trousers),
            Look::Shirt => Told::color(shirt),
            Look::Skin => Told::Number(int_to_float(self.skin)),
            Look::SecondModel => Told::Number(self.weapon_model.into()),
            Look::Effects => Told::whole(self.effects),
            Look::Frame => Told::Number(self.frame.into()),
            Look::Fatness => Told::Number(self.fatness),
            Look::DrawFlags => Told::Number(GROWS_FROM_ORIGIN.into()),
            Look::Glow | Look::LightColor => Told::Vector(Vec3::splat(1.0)),
            Look::Gravity => Told::Vector(self.gravity),
            Look::Light
            | Look::OwnLight
            | Look::GlowSize
            | Look::GlowColor
            | Look::LightStyle
            | Look::LightFlags
            | Look::LightRadius
            | Look::TagEntity
            | Look::Tag
            | Look::TrailEffect => Told::Number(0.0),
        }
    }
}

impl SentEntity {
    fn standing(&self) -> Standing<'_> {
        Standing {
            shifted: &self.shifted,
            size: self.solid.bounds(),
            model: self.model,
        }
    }

    /// The way that the entity falls. FTE's client falls down when both are 0, though FTE's
    /// `PF_getentity` says up.
    fn gravity_direction(&self) -> Vec3 {
        const PLAIN: Vec3 = Vec3::new(0.0, 0.0, -1.0);
        if self.gravity == [0, 0] {
            return PLAIN;
        }
        const DOWN: f32 = 192.0;
        const STEPS: f32 = 256.0;
        const TURN: f32 = 360.0;
        let [pitch, yaw] = self.gravity.map(f32::from);
        let angles = [(DOWN + pitch) / STEPS * TURN, yaw / STEPS * TURN, 0.0];
        angle_vectors(angles).0
    }
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one about the server's entities or the map's places; `None`
    /// when it is another's.
    pub(super) fn client_entities(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::DeltaListen => self.deltalisten(),
            Function::Getentity => self.getentity(),
            Function::Getlocationname => self.getlocationname(),
            _ => return None,
        })
    }

    /// `PF_DeltaListen` (CSM-29.1).
    fn deltalisten(&mut self) -> Result<(), RunError> {
        const EVERY: &[u8] = b"*";
        let (name, function) = (self.text(0)?, self.whole(1)?);
        let flags = float_to_uint(self.number_of(2)?);
        let mut world = self.world();
        match world.side().access {
            Access::Game => {}
            Access::HudOnly => {
                world.deprecate("PF_DeltaListen: game access is blocked");
                return Ok(());
            }
        }
        let functions = world.vm.progs().functions().len();
        if usize::try_from(function).map_or(true, |function| function >= functions) {
            return world.con_printf(b"PF_DeltaListen: Bad function index\n");
        }
        let listener = Listener { function, flags };
        if name == EVERY {
            let followed = &mut world.side().followed;
            followed.every = Some(listener);
            followed.by_model.clear();
            return Ok(());
        }
        let names = world
            .server
            .builtins
            .engine()
            .precache_names(Precache::Model);
        let known = (0..MOST_MODELS)
            .zip(names)
            .skip(1)
            .take_while(|(_, known)| !known.is_empty())
            .find(|(_, known)| known.as_bytes() == name);
        if let Some((model, _)) = known {
            world.side().followed.by_model.insert(model, listener);
        }
        Ok(())
    }

    /// `PF_getentity` (CSM-29.6).
    fn getentity(&mut self) -> Result<(), RunError> {
        let (number, field) = (self.int_of(0)?, self.int_of(1)?);
        let query = Query::from_number(field);
        let mut world = self.world();
        let side = world.side();
        match side.access {
            Access::Game => {}
            Access::HudOnly => return self.give_point(Vec3::ZERO),
        }
        if query == Some(Query::Room) {
            let room = i32::try_from(side.frame.entity_room).unwrap_or(i32::MAX);
            return self.give(int_to_float(room));
        }
        let number = usize::try_from(number).ok();
        let place = number.and_then(|number| number.checked_sub(1));
        let player = place.and_then(|place| {
            let sent = side.frame.sent_players.get(place).copied().flatten()?;
            let clothes = side.frame.players.get(place);
            let clothes = clothes.map(|player| [player.shirt, player.trousers]);
            Some((sent, clothes.unwrap_or_default()))
        });
        if let Some((sent, clothes)) = player {
            let told = match query {
                Some(Query::Active) => Told::Number(1.0),
                Some(Query::Place(place)) => world.told_place(place, &sent.standing())?,
                Some(Query::Look(look)) => sent.told(look, clothes),
                Some(Query::Room) | None => Told::Vector(Vec3::ZERO),
            };
            return self.give_told(told);
        }
        let sent = number.and_then(|number| side.frame.sent_entity(EdictNumber::new(number)));
        let Some(sent) = sent.copied() else {
            if query != Some(Query::Active) {
                let number = self.int_of(0)?;
                let text = format!("PF_getentity: entity {number} is not valid\n");
                self.world().con_dprintf(text.as_bytes())?;
            }
            return self.give_point(Vec3::ZERO);
        };
        let told = match query {
            Some(Query::Active) => Told::Number(1.0),
            Some(Query::Place(place)) => world.told_place(place, &sent.standing())?,
            Some(Query::Look(look)) => world.told_look(look, &sent),
            Some(Query::Room) | None => {
                let text = format!("PF_getentity: field {field} is not supported\n");
                world.con_printf(text.as_bytes())?;
                Told::Vector(Vec3::ZERO)
            }
        };
        self.give_told(told)
    }

    fn give_told(&mut self, told: Told) -> Result<(), RunError> {
        match told {
            Told::Number(number) => self.give(number),
            Told::Vector(vector) => self.give_point(vector),
        }
    }
}

impl ServerCall<'_, '_, '_> {
    fn told_place(&mut self, place: Place, standing: &Standing<'_>) -> Result<Told, RunError> {
        let Shifted { origin, angles, .. } = *standing.shifted;
        Ok(match place {
            Place::Origin => Told::Vector(origin),
            Place::Angles => Told::Vector(angles.into()),
            Place::Forward => Told::Vector(self.axes_of(standing)?.0),
            Place::Right => Told::Vector(self.axes_of(standing)?.1),
            Place::Up => Told::Vector(self.axes_of(standing)?.2),
            Place::OriginAndDirections => {
                let (forward, right, up) = self.axes_of(standing)?;
                for (name, axis) in [("v_forward", forward), ("v_right", right), ("v_up", up)] {
                    self.set_named_global(name, axis.get().map(Slot::from_f32));
                }
                Told::Vector(origin)
            }
            Place::Mins => Told::Vector(standing.size.mins()),
            Place::Maxs => Told::Vector(standing.size.maxs()),
            Place::AbsMin => Told::Vector(standing.size.mins() + origin),
            Place::AbsMax => Told::Vector(standing.size.maxs() + origin),
            Place::Model => Told::Number(standing.model.into()),
        })
    }

    /// `AngleVectorsIndex`: the directions of an entity. The pitch of a model that is not of the
    /// map is the other way.
    fn axes_of(&mut self, standing: &Standing<'_>) -> Result<(Vec3, Vec3, Vec3), RunError> {
        let [pitch, yaw, roll] = standing.shifted.angles;
        let file = self.model_file(standing.model.into())?;
        let lean = match file {
            Some(ModelFile::Animated(..)) => self.setting_named("r_meshpitch", -1.0),
            Some(ModelFile::Nothing | ModelFile::Brush | ModelFile::Sprite(_)) | None => 1.0,
        };
        Ok(angle_vectors([pitch * lean, yaw, roll]))
    }

    fn told_look(&mut self, look: Look, sent: &SentEntity) -> Told {
        const EIGHTH: f32 = 0.125;
        const FULL_LIGHT: f32 = 1024.0;
        const ROW: u16 = 15;
        const ROW_BITS: u32 = 4;
        let [red, green, blue, radius] = sent.light.map(f32::from);
        match look {
            Look::Scale => Told::Number(f32::from(sent.scale) / FULL_SCALE),
            Look::Alpha => Told::Number(f32::from(sent.opacity) / f32::from(u8::MAX)),
            Look::Tint => Told::Vector(Vec3::from(sent.tint.map(f32::from)) * EIGHTH),
            Look::Trousers | Look::Shirt => {
                let players = &self.side().frame.players;
                let slot = usize::from(sent.colormap);
                if slot <= players.len() && sent.clothes == ClothesUse::Player {
                    let player = players.get(slot);
                    return Told::color(player.map_or_default(|player| {
                        if look == Look::Shirt {
                            player.shirt
                        } else {
                            player.trousers
                        }
                    }));
                }
                Told::Number(if look == Look::Shirt {
                    sent.colormap.wrapping_shr(ROW_BITS).into()
                } else {
                    (sent.colormap & ROW).into()
                })
            }
            Look::Skin => Told::whole(sent.skin),
            Look::Light => Told::Number(0.0),
            Look::SecondModel => Told::Number(sent.second_model.into()),
            Look::Effects => Told::whole(sent.effects),
            Look::Frame => Told::Number(sent.frame.into()),
            Look::Fatness => Told::Number(sent.fatness.into()),
            Look::DrawFlags => Told::Number(sent.draw_flags.into()),
            Look::OwnLight => Told::Number(sent.own_light.into()),
            Look::Glow => Told::Vector(Vec3::from(sent.glow.map(f32::from)) * EIGHTH),
            Look::GlowSize => Told::Number(sent.glow_size.into()),
            Look::GlowColor => Told::Number(sent.glow_color.into()),
            Look::LightStyle => Told::Number(sent.light_style.into()),
            Look::LightFlags => Told::Number(sent.light_flags.into()),
            Look::LightColor => Told::Vector(Vec3::new(red, green, blue) * (1.0 / FULL_LIGHT)),
            Look::LightRadius => Told::Number(radius),
            Look::TagEntity => Told::whole(sent.tag_entity),
            Look::Tag => Told::Number(sent.tag.into()),
            Look::Gravity => Told::Vector(sent.gravity_direction()),
            Look::TrailEffect => Told::Number(sent.trail_effect.into()),
        }
    }

    /// `CL_LinkPlayers` and `CL_LinkPacketEntities`, as far as they are the program's: has it see
    /// to the entities that it listens for, and gives those that it draws itself (CSM-29.2).
    pub(super) fn follow_entities(&mut self) -> Result<Vec<EdictNumber>, RunError> {
        let mut drawn = Vec::new();
        let players = Rc::clone(&self.side().frame.sent_players);
        for (place, player) in players.iter().enumerate() {
            if self.update_player(place, player.as_ref())? {
                drawn.push(EdictNumber::new(place.saturating_add(1)));
            }
        }
        let Some(entities) = self.side().frame.entities.clone() else {
            return Ok(drawn);
        };
        let mut before = core::mem::take(&mut self.side().followed.entities);
        for sent in entities.iter() {
            if self.update_entity(sent, &mut before)? {
                drawn.push(sent.entity);
            }
        }
        for gone in before.into_values() {
            self.entity_goes(gone)?;
        }
        Ok(drawn)
    }

    /// `CSQC_DeltaPlayer`: whether the program draws the player at `place` itself.
    fn update_player(&mut self, place: usize, sent: Option<&SentPlayer>) -> Result<bool, RunError> {
        let followed = &mut self.side().followed;
        let sent = sent.filter(|sent| sent.model != 0);
        let heard = sent.and_then(|sent| Some((sent, followed.listener(sent.model)?)));
        let known = followed.players.get(&place).copied();
        let Some((sent, listener)) = heard else {
            if let Some(gone) = known {
                self.entity_goes(gone)?;
                self.side().followed.players.remove(&place);
            }
            return Ok(false);
        };
        let entity = match known {
            Some(entity) => entity,
            None => self.make_followed(DRAWN_WITH_ENGINES)?,
        };
        self.show_player(entity.index(), place, sent);
        let is_drawn = self.tell_listener(listener, entity, known.is_none())?;
        self.side().followed.players.insert(place, entity);
        Ok(is_drawn)
    }

    /// `CSQC_DeltaUpdate`: whether the program draws the entity itself. `before` has the entities
    /// that it was told of the last time, less those that this pass is done with.
    fn update_entity(
        &mut self,
        sent: &SentEntity,
        before: &mut BTreeMap<EdictNumber, EdictNumber>,
    ) -> Result<bool, RunError> {
        let side = self.side();
        let Some(listener) = side.followed.listener(sent.model) else {
            return Ok(false);
        };
        let (flavour, is_own) = (side.flavour, side.entities.contains_key(&sent.entity));
        while let Some(stale) = before.first_entry().filter(|old| *old.key() < sent.entity) {
            let gone = stale.remove();
            self.entity_goes(gone)?;
        }
        let known = before.remove(&sent.entity);
        if is_own {
            if let Some(gone) = known {
                self.entity_goes(gone)?;
            }
            return Ok(false);
        }
        let entity = match (known, flavour) {
            (Some(entity), _) => entity,
            (None, Flavour::Fte) => self.make_followed(DRAWN_WITH_ENGINES)?,
            (None, Flavour::DarkPlaces) => self.make_followed(0.0)?,
        };
        self.show_entity(entity.index(), sent, listener.flags)?;
        let is_drawn = self.tell_listener(listener, entity, known.is_none())?;
        let entities = &mut self.side().followed.entities;
        entities.insert(sent.entity, entity);
        Ok(is_drawn)
    }

    fn make_followed(&mut self, mask: f32) -> Result<EdictNumber, RunError> {
        let entity = self.as_builtin(|call| call.read(|call| call.call().spawn_entity()))?;
        self.set_extra(entity.index(), "drawmask", mask);
        Ok(entity)
    }

    /// Runs the listener's function, which is told whether the entity is new; whether the program
    /// draws the entity itself.
    fn tell_listener(
        &mut self,
        listener: Listener,
        entity: EdictNumber,
        is_new: impl Into<f32>,
    ) -> Result<bool, RunError> {
        self.set_self(entity);
        let is_new = Slot::from_f32(is_new.into());
        self.set_parm_slots(&[[is_new, Slot::ZERO, Slot::ZERO]]);
        self.run(listener.function)?;
        Ok(self.returned().as_f32() != 0.0)
    }

    /// `CSQC_LerpStateToCSQC`, but for the place: the animations of entity `n`.
    fn show_frames(&mut self, n: usize, shifted: &Shifted) {
        let now = self.side().frame.server_time;
        let passed = |since: f32| double_to_float((now - f64::from(since)).max(0.0));
        let part = |change: &FrameChange| {
            let left = 1.0 - passed(change.since) / change.lasts;
            // A change that takes no time is over, also as it starts.
            if left >= 0.0 { left.min(1.0) } else { 0.0 }
        };
        let (frame, base) = (&shifted.frame, &shifted.base);
        self.set_extra(n, "frame", frame.frame.into());
        self.set_extra(n, "frame1time", passed(frame.since));
        self.set_extra(n, "frame2", frame.before.into());
        self.set_extra(n, "frame2time", passed(frame.before_since));
        self.set_extra(n, "lerpfrac", part(frame));
        self.set_extra(n, "baseframe", base.frame.into());
        self.set_extra(n, "baseframe1time", passed(base.since));
        self.set_extra(n, "baseframe2", base.before.into());
        self.set_extra(n, "baseframe2time", passed(base.before_since));
        self.set_extra(n, "baselerpfrac", part(base));
        self.set_extra(n, "basebone", shifted.base_bone.into());
    }

    /// `CSQC_EntStateToCSQC` (CSM-29.4): entity `n` of the program's is as the server's `sent`.
    fn show_entity(&mut self, n: usize, sent: &SentEntity, flags: u32) -> Result<(), RunError> {
        let has = |flag: u32| flags & flag != 0;
        let shifted = &sent.shifted;
        self.show_frames(n, shifted);
        let (origin, angles) = if has(UNSHIFTED) {
            (shifted.next_origin, shifted.next_angles)
        } else {
            (shifted.origin, shifted.angles)
        };
        self.set_vector(n, "origin", origin);
        self.set_angles(n, "angles", angles);

        let model = i32::from(sent.model);
        let name = self.model_name(model);
        let look = match &name {
            Some(name) => Some(self.look_of(model, name)?),
            None => None,
        };
        // One without a number is new, and has come from nowhere.
        if let Some(name) = name
            && !has(NO_TRAILS)
            && self.extra(n, "entnum") != 0.0
        {
            let seconds = double_to_float(self.side().frame.frame_time);
            self.side()
                .asked
                .effects
                .push(Effect::ModelTrail(ModelTrail {
                    model: name,
                    start: origin,
                    end: sent.origin,
                    seconds,
                    entity: sent.entity,
                }));
        }

        let number = i32::try_from(sent.entity.index()).unwrap_or(i32::MAX);
        self.set_extra(n, "entnum", int_to_float(number));
        self.set_float(n, "modelindex", sent.model.into());
        let whole = |value: u32| double_to_float(f64::from(value));
        self.set_extra(n, "effects", whole(sent.effects));
        self.set_extra(n, "colormap", sent.colormap.into());
        self.set_extra(n, "skin", whole(sent.skin));
        self.set_extra(n, "scale", f32::from(sent.scale) / FULL_SCALE);
        self.set_extra(n, "fatness", f32::from(sent.fatness) / FULL_SCALE);
        self.set_extra(n, "drawflags", sent.draw_flags.into());
        self.set_extra(n, "abslight", sent.own_light.into());
        for (field, tint) in [("colormod", sent.tint), ("glowmod", sent.glow)] {
            let tint = tint.map(|part| Slot::from_f32(f32::from(part) / FULL_TINT));
            self.set_extra_slots(n, field, tint);
        }
        self.set_extra(n, "alpha", alpha_of(sent.opacity));
        self.set_extra_slot(n, "tag_entity", Slot::from_bits(sent.tag_entity));
        self.set_extra(n, "tag_index", sent.tag.into());

        let (solid, size) = match sent.solid {
            SolidSize::NOT => (SOLID_NOT, None),
            SolidSize::MODEL => (SOLID_BSP, look.as_ref().map(|look| look.size)),
            solid => (SOLID_BBOX, Some(solid.bounds())),
        };
        self.set_float(n, "solid", solid);
        if let Some(size) = size {
            self.set_vector(n, "mins", size.mins());
            self.set_vector(n, "maxs", size.maxs());
        }
        self.set_extra(n, "movetype", sent.movetype.into());
        let velocity = sent.velocity.map(|part| f32::from(part) / SPEED_STEPS);
        self.set_vector(n, "velocity", velocity.into());

        let turns = look.is_some_and(|look| look.flags & MDL_EF_ROTATE.cast_unsigned() != 0);
        if turns && !has(UNTURNED) {
            let time = double_to_float(self.side().frame.entities_at);
            self.set_angles(n, "angles", [0.0, TURNING_SPEED * time, 0.0]);
        }
        Ok(())
    }

    /// `CSQC_PlayerStateToCSQC` (CSM-29.5).
    fn show_player(&mut self, n: usize, place: usize, sent: &SentPlayer) {
        let number = int_to_float(i32::try_from(place.saturating_add(1)).unwrap_or(i32::MAX));
        self.show_frames(n, &sent.shifted);
        self.set_extra(n, "entnum", number);
        self.set_float(n, "modelindex", sent.model.into());
        self.set_extra(n, "skin", int_to_float(sent.skin));
        self.set_vector(n, "origin", sent.origin);
        let [pitch, yaw, roll] = sent.view_angles;
        let lean = f64::from(self.setting_named("r_meshpitch", -1.0)) * LEANING;
        let pitch = double_to_float(f64::from(pitch) * lean);
        self.set_angles(n, "angles", [pitch, yaw, roll]);
        self.set_vector(n, "velocity", sent.velocity);
        self.set_extra(n, "colormap", number);
        self.set_extra(n, "scale", sent.scale);
        self.set_extra(n, "alpha", alpha_of(sent.opacity));
    }
}

/// `alpha` of an entity that the server sends as `opacity`: 0 when it does not say.
fn alpha_of(opacity: u8) -> f32 {
    if opacity == u8::MAX {
        0.0
    } else {
        f32::from(opacity) / OPAQUE
    }
}

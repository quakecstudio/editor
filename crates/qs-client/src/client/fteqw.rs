// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_parse.c, CL_ParsePrecache, CL_ParsePortalState
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_rlight.c, R_UpdateLightStyle

//! What FTE's server tells a client besides its game's own messages: names added to the lists
//! after the level's start (FTEBI-30.3), the colours of light styles (FTEBI-32.2), and sounds.

pub(super) mod clock;
mod custom_effects;
mod effects;
mod entities;
pub(super) mod link;
mod linking;
mod pictures;
mod settings;
mod sounds;
mod temp_entities;
mod tracks;

use std::collections::BTreeMap;

use qc_vm::convert::int_to_float;
use qs_sim::protocol::Protocol;
use qs_sim::protocol::fteqw::{
    EntityState, PORTAL_SHORTS, PRECACHE_EFFECT, PRECACHE_SOUND, STYLE_COLORS, STYLE_TINT_SCALE,
    STYLE_TINTED, STYLE_WIDE, SVC_CGAMEPACKET_SIZED, SVC_LIGHTSTYLECOL, SVC_MODELLIST_SHORT,
    SVC_PRECACHE, SVC_SETPORTALSTATE, SVC_SOUND_EXTENDED, SVC_SOUNDLIST_SHORT, SVC_SPAWN_STATIC,
    SVC_SPAWN_STATIC_HEXEN2, SVC_STAT_FLOAT, SVC_STAT_TEXT, SVC_STATIC_SOUND_EXTENDED,
    SVC_UPDATE_ENTITIES,
};
use qs_sim::{Message, Overflow, ToldEntities, Viewer};
use qs_units::Vec3;

use self::clock::ServerClock;
use self::custom_effects::CustomEffects;
use self::effects::LiveModel;
pub use self::effects::{EffectSettings, ExplosionSprite};
use self::entities::SentEntities;
pub use self::entities::UpdateError;
use self::linking::{Flicker, Held};
use self::pictures::Picture;
pub use self::settings::{FteqwSettings, GlowLight, LinkSettings};
pub use self::tracks::TrackSettings;
use self::tracks::Tracks;
use super::game_state::GameState;
use super::quakeworld::EXPLOSION_SPRITE;
use super::{
    CLIENT_BEAM_MODELS, CLIENT_MAX_LIGHTSTYLES, Client, ClientLimits, Event, ModelIndex, Models,
    ParseError, Random,
};
use crate::message::{Reader, SVC_LIGHTSTYLE, SVC_SETVIEW};
use crate::particles::classic::Classic;
use crate::scene::{EntitySlot, SceneEntity, StyleRates};

/// `MAX_STYLESTRING`, the NUL included.
const STYLE_TEXT: usize = 64;
/// `MAX_PRECACHE_MODELS`.
const MAX_MODELS: usize = 16384;
/// `MAX_PRECACHE_SOUNDS`.
const MAX_SOUNDS: usize = 4096;
/// `MAX_SSPARTICLESPRE`.
const MAX_EFFECTS: usize = 1024;
/// The numbers of `svc_setportalstate`: the portal's and two areas'.
const PORTAL_NUMBERS: usize = 3;
const WHITE: Vec3 = Vec3::splat(1.0);
const BYTE_BITS: u32 = 8;
const SHORT_BITS: i32 = 0xffff;

/// What FTE's server has told a client of the level.
#[derive(Clone, Debug, Default)]
pub(super) struct Told {
    /// The colours of the styles that are not white.
    colors: BTreeMap<usize, Vec3>,
    /// The last message of each thing told of, which a demo started later begins with.
    messages: BTreeMap<Subject, Vec<u8>>,
    /// The effects that the client has of those with a number.
    effects: BTreeMap<usize, Classic>,
    custom: CustomEffects,
    /// The way that the last trail of each entity left without a particle.
    leftovers: BTreeMap<EntitySlot, f32>,
    live_models: Vec<LiveModel>,
    /// The pictures on the screen, in the order in which their slots were named.
    pictures: Vec<Picture>,
    no_picture: Picture,
    /// The entities of the last message and of the one before it.
    entities: SentEntities,
    before: SentEntities,
    clock: ServerClock,
    tracks: Tracks,
    flicker: Flicker,
    /// The entities that stay as they are, and how they are drawn now.
    statics: Vec<EntityState>,
    still: Vec<SceneEntity>,
    /// What is drawn in the player's hand.
    held: Vec<Held>,
}

/// A model of the client's own whose place the server gave another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MovedModel {
    pub(super) from: ModelIndex,
    pub(super) to: ModelIndex,
}

/// What a message of FTE's tells of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Subject {
    /// A light style.
    Style(usize),
    /// The number of a name, with the bits that say which list it is in.
    Name(usize),
    /// How an effect of the program's own looks.
    CustomEffect(u8),
    /// One of the effects that stay at an entity.
    Staying(EntitySlot, usize),
    /// One of the pictures, by their order.
    Picture(usize),
    /// One of the entities that stay as they are, by their order.
    Still(usize),
    /// A number about the player.
    Stat(i32),
    /// The entity that a QuakeWorld player sees from.
    View,
}

impl Told {
    /// The messages, in a level whose coordinates are `protocol`'s.
    fn messages(&self, protocol: Protocol) -> Vec<Vec<u8>> {
        let mut messages: Vec<Vec<u8>> = self.messages.values().cloned().collect();
        let sent = &self.entities;
        if !sent.entities.is_empty() {
            let mut message = Message::new(usize::MAX, Overflow::Allowed).with_protocol(protocol);
            let entities = sent.entities.values().cloned().collect();
            let viewer = Viewer::default();
            ToldEntities::default().tell(&mut message, viewer, sent.time, entities, |_| false);
            messages.push(message.take());
        }
        messages
    }

    /// Keeps message `cmd` as the last one about `subject`.
    fn keep(&mut self, subject: Subject, cmd: i32, body: &[u8]) {
        let head = [u8::try_from(cmd).unwrap_or(0)];
        self.messages.insert(subject, [&head, body].concat());
    }

    /// Forgets the messages about each subject that `is_over`.
    fn forget(&mut self, is_over: impl Fn(&Subject) -> bool) {
        self.messages.retain(|subject, _| !is_over(subject));
    }
}

impl ClientLimits {
    /// `MAX_PRECACHE_MODELS` and `MAX_PRECACHE_SOUNDS` (FTEBI-2.2).
    const fn with_fteqw_lists(self) -> Self {
        Self {
            models: MAX_MODELS,
            sounds: MAX_SOUNDS,
            ..self
        }
    }
}

impl Client {
    /// The client of a server that runs as FTE's does, whose messages it reads too.
    #[must_use]
    pub fn on_fteqw_server(self) -> Self {
        Self {
            limits: self.limits.with_fteqw_lists(),
            fteqw: Some(Told::default()),
            ..self
        }
    }

    /// The messages that tell another client what FTE's server told this one (FTENET-12.1).
    pub(super) fn fteqw_messages(&self) -> Vec<Vec<u8>> {
        let told = self.fteqw.as_ref();
        told.map_or_default(|told| told.messages(self.protocol))
    }

    /// Reads message `cmd`, which is not one of its game's. Gives the model that it moved, which
    /// Hexen II's effects hold by number.
    pub(super) fn read_fteqw(
        &mut self,
        cmd: i32,
        r: &mut Reader<'_>,
        (models, rand): (&mut dyn Models, &mut dyn Random),
        events: &mut Vec<Event>,
    ) -> Result<Option<MovedModel>, ParseError> {
        if self.fteqw.is_none() {
            return Err(ParseError::Illegible(cmd));
        }
        match u8::try_from(cmd) {
            Ok(SVC_SOUNDLIST_SHORT) => {
                let before = r.short() & SHORT_BITS;
                self.parse_soundlist(before, r, models, events)?;
                return Ok(None);
            }
            Ok(SVC_MODELLIST_SHORT) => {
                let before = r.short() & SHORT_BITS;
                self.parse_modellist(before, r, models, events)?;
                return Ok(None);
            }
            Ok(SVC_SOUND_EXTENDED) => {
                let sound = self.read_sound(r)?;
                events.push(self.started(sound));
                return Ok(None);
            }
            Ok(SVC_STATIC_SOUND_EXTENDED) => {
                events.push(Self::read_static_sound(r)?);
                return Ok(None);
            }
            Ok(SVC_UPDATE_ENTITIES) => return self.hear_entities(r, rand).map(|()| None),
            Ok(still @ (SVC_SPAWN_STATIC | SVC_SPAWN_STATIC_HEXEN2)) => {
                return self.hear_static(still, r).map(|()| None);
            }
            Ok(SVC_STAT_FLOAT) => return self.hear_stat(SVC_STAT_FLOAT, r).map(|()| None),
            // A text is for a client's own program alone.
            Ok(SVC_STAT_TEXT) => {
                r.byte();
                r.string();
                return Ok(None);
            }
            Ok(SVC_CGAMEPACKET_SIZED) => {
                let length = usize::try_from(r.short() & SHORT_BITS).unwrap_or(0);
                r.bytes(length);
                let said = b"Unable to parse gamecode packet\n";
                events.push(Event::Print(said.to_vec()));
                return Ok(None);
            }
            _ => {}
        }
        if cmd == SVC_SETPORTALSTATE {
            Self::read_portal_state(r);
            return Ok(None);
        }
        if let Some(read) = self.read_effect(cmd, r, rand, events) {
            return read.map(|()| None);
        }
        if self.read_picture(cmd, r).is_some() {
            return Ok(None);
        }
        let body = r.rest();
        let (subject, moved) = match cmd {
            SVC_LIGHTSTYLECOL => (Subject::Style(self.read_colored_style(r)?), None),
            SVC_PRECACHE => {
                let (code, moved) = self.read_name(r, models, events);
                (Subject::Name(code), moved)
            }
            // QuakeWorld's own servers have no such message.
            SVC_SETVIEW => {
                self.level.viewentity = usize::try_from(r.entity()).unwrap_or(0);
                (Subject::View, None)
            }
            _ => return Err(ParseError::Illegible(cmd)),
        };
        if let Some(told) = &mut self.fteqw {
            told.keep(subject, cmd, r.read_since(body));
        }
        Ok(moved)
    }

    /// `CL_ParsePortalState` (FTEBI-39.7). No map of Quake's has portals to open.
    fn read_portal_state(r: &mut Reader<'_>) {
        let parts = r.byte();
        for _ in 0..PORTAL_NUMBERS {
            if parts & PORTAL_SHORTS != 0 {
                r.short();
            } else {
                r.byte();
            }
        }
    }

    /// How many names a list of QuakeWorld's has room for: `own`, or FTE's `fteqw` (FTEBI-2.2).
    pub(super) const fn list_limit(&self, own: usize, fteqw: usize) -> usize {
        match self.fteqw {
            Some(_) => fteqw,
            None => own,
        }
    }

    /// The names that the next part of a list comes after, 0 when there is none. `said` is the
    /// byte that ends this part, whose `names` names came after `before` others. FTE's server
    /// says no more than the low byte (FTEBI-30.10).
    pub(super) fn next_part(&self, said: i32, before: i32, names: usize) -> i32 {
        match self.fteqw {
            Some(_) if said != 0 => before.saturating_add(i32::try_from(names).unwrap_or(i32::MAX)),
            Some(_) | None => said,
        }
    }

    /// `svcfte_lightstylecol` (FTEBI-32.2): the style's number.
    fn read_colored_style(&mut self, r: &mut Reader<'_>) -> Result<usize, ParseError> {
        let mut number = r.byte();
        let parts = r.byte();
        if parts & STYLE_WIDE != 0 {
            number |= r.byte().wrapping_shl(BYTE_BITS);
        }
        let color = STYLE_COLORS.map(|bit| match parts & bit {
            0 => 0.0,
            _ if parts & STYLE_TINTED != 0 => int_to_float(r.short()) / STYLE_TINT_SCALE,
            _ => 1.0,
        });
        let text = r.string();
        let is_set = !text.is_empty();
        self.set_light_style(number, text)?;
        let style = usize::try_from(number).unwrap_or(0);
        if let Some(told) = &mut self.fteqw
            && is_set
            && Vec3::from(color) != WHITE
        {
            told.colors.insert(style, color.into());
        }
        Ok(style)
    }

    /// Sets the text of light style `number`, white (CLIENT-1.4). FTE's server has more styles
    /// than id's 64.
    pub(super) fn set_light_style(
        &mut self,
        number: i32,
        mut text: Vec<u8>,
    ) -> Result<(), ParseError> {
        let style = usize::try_from(number).map_err(|_| ParseError::LightStyle(number))?;
        let styles = &mut self.level.lightstyles;
        if let Some(told) = &mut self.fteqw {
            text.truncate(STYLE_TEXT.saturating_sub(1));
            told.colors.remove(&style);
            // The demo writes id's own styles itself.
            told.messages.remove(&Subject::Style(style));
            if style >= CLIENT_MAX_LIGHTSTYLES {
                let body = [&[u8::try_from(number).unwrap_or(0)], text.as_slice(), &[0]].concat();
                told.keep(Subject::Style(style), SVC_LIGHTSTYLE, &body);
            }
            if style >= styles.len() {
                styles.resize_with(style.saturating_add(1), Vec::new);
            }
        }
        let slot = styles
            .get_mut(style)
            .ok_or(ParseError::LightStyle(number))?;
        *slot = text;
        Ok(())
    }

    /// `CL_ParsePrecache` (FTEBI-30.3): the name's number, with the bits of its list, and the model
    /// that it moved.
    fn read_name(
        &mut self,
        r: &mut Reader<'_>,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) -> (usize, Option<MovedModel>) {
        let code = usize::try_from(r.short() & SHORT_BITS).unwrap_or(0);
        let name = String::from_utf8_lossy(&r.string()).into_owned();
        let index = code & !(PRECACHE_SOUND | PRECACHE_EFFECT);
        let complaint = |kind: &str, room: usize| {
            let range = format!("outside range 1...{room}");
            Event::Print(format!("svc_precache: {kind} index {index} {range}\n").into_bytes())
        };
        let ClientLimits {
            models: most_models,
            sounds: most_sounds,
            ..
        } = self.limits;
        let mut moved = None;
        match code & (PRECACHE_SOUND | PRECACHE_EFFECT) {
            // The client has read it in the list too, when it was added as the client came in.
            0 if self.level.model_names.get(index) == Some(&name) => {}
            0 if (1..most_models).contains(&index) => {
                moved = self.add_model(index, name, models);
                events.push(Event::PrecacheModel);
            }
            0 => events.push(complaint("model", most_models)),
            PRECACHE_SOUND if (1..most_sounds).contains(&index) => {
                events.push(Event::PrecacheSound { index, name });
            }
            PRECACHE_SOUND => events.push(complaint("sound", most_sounds)),
            PRECACHE_EFFECT if (1..MAX_EFFECTS).contains(&index) => {
                let effects = self.fteqw.as_mut().map(|told| &mut told.effects);
                match (effects, Classic::named(name.as_bytes())) {
                    (Some(effects), Some(effect)) => drop(effects.insert(index, effect)),
                    (Some(effects), None) => drop(effects.remove(&index)),
                    (None, _) => {}
                }
            }
            PRECACHE_EFFECT => events.push(complaint("particle", MAX_EFFECTS)),
            _ => {}
        }
        (code, moved)
    }

    /// Puts the model `name` in the list at `index`. One that cannot be read leaves the place
    /// empty, as a model that `Mod_ForName` does not find is not drawn.
    fn add_model(
        &mut self,
        index: usize,
        name: String,
        models: &mut dyn Models,
    ) -> Option<MovedModel> {
        match &mut self.state {
            GameState::QuakeWorld(qw) => qw.name_model(ModelIndex::new(index), &name),
            GameState::Quake | GameState::Hexen2(_) => {}
        }
        let level = &mut self.level;
        let length = level.models.len().max(index.saturating_add(1));
        level.models.resize_with(length, || None);
        level.model_names.resize_with(length, String::new);
        let info = models.describe(&name);
        let name = if info.is_some() { name } else { String::new() };
        let before = level
            .models
            .get_mut(index)
            .and_then(|model| core::mem::replace(model, info));
        let name_before = level
            .model_names
            .get_mut(index)
            .map(|own| core::mem::replace(own, name));
        // QW-14.2: the models that a QuakeWorld client adds are after the server's, which are
        // found by their names and so may move.
        let (model, name) = (before?, name_before?);
        let to = ModelIndex::new(level.models.len());
        level.models.push(Some(model));
        level.model_names.push(name);
        Some(MovedModel {
            from: ModelIndex::new(index),
            to,
        })
    }

    /// The models of FTE's own effects, after the server's. One that the game does not have is not
    /// shown.
    pub(super) fn load_effect_models(&mut self, models: &mut dyn Models) {
        if self.fteqw.is_some() {
            let names = CLIENT_BEAM_MODELS.into_iter().chain([EXPLOSION_SPRITE]);
            self.load_client_models(names, models);
        }
    }

    /// How its light styles run.
    pub(super) fn style_rates(&self) -> StyleRates {
        match self.fteqw {
            Some(_) => StyleRates::Fteqw,
            None => self.state.style_rates(),
        }
    }

    /// The light styles that are not white, each with its colour.
    pub(super) fn style_colors(&self) -> Vec<(usize, Vec3)> {
        let told = self.fteqw.iter();
        told.flat_map(|told| told.colors.iter().map(|(style, color)| (*style, *color)))
            .collect()
    }
}

#[cfg(test)]
mod tests;

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! What the host and an agent ask of the client.

use crate::client::{CLIENT_SIGNONS, Client, ModelIndex, quakeworld};
use qs_units::Vec3;

use crate::client::game_state::GameState;
use crate::client::heard::{HeardLine, HeardSound};
use crate::client::player::CLIENT_MAX_STATS;
use crate::entity::Entity;
use crate::models::ModelInfo;
use crate::particles::Particles;
use crate::view::Footing;

/// An entity a message sent the client (AGPLAY-2.6).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SentEntity {
    /// Its number, the edict's on the server.
    pub number: usize,
    /// Where the message put it.
    pub origin: Vec3,
    /// Its model ([`Client::model_name`]).
    pub model: ModelIndex,
    /// The frame it is drawn with: a brush model's 1 is its alternate textures, as a pressed
    /// button's (AGPLAY-2.13).
    pub frame: i32,
}

impl Client {
    /// The entities the latest message sent the client, with a model (AGPLAY-2.6): Quake's
    /// updated by it, Hexen II's updated by it or kept by its frames (`BE_ON`, H2-20.1), the
    /// world left out, and QuakeWorld's players and packet entities of the packet last read. Those
    /// of FTEQW's server are the same for every game.
    #[must_use]
    pub fn sent_entities(&self) -> Vec<SentEntity> {
        if let Some(fteqw) = &self.fteqw {
            return fteqw.sent_with_models();
        }
        match &self.state {
            GameState::QuakeWorld(quake_world) => quake_world.sent_entities(),
            GameState::Quake | GameState::Hexen2(_) => (0..)
                .zip(&self.entities)
                .skip(1)
                .filter(|(number, entity)| {
                    entity.model != 0
                        && (entity.msgtime.to_bits() == self.clock.messages[0].to_bits()
                            || self.state.keeps(*number))
                })
                .map(|(number, entity)| SentEntity {
                    number,
                    origin: entity.msg_origins[0],
                    model: ModelIndex::new(entity.model),
                    frame: entity.frame,
                })
                .collect(),
        }
    }

    /// `cl.time`.
    #[must_use]
    pub const fn time(&self) -> f32 {
        self.clock.time
    }

    /// `cl.mtime[0]`, the time of the latest server message.
    #[must_use]
    pub const fn message_time(&self) -> f32 {
        self.clock.messages[0]
    }

    /// `cls.signon`, 0 to `CLIENT_SIGNONS` (CLIENT-1.5).
    #[must_use]
    pub const fn signon(&self) -> i32 {
        self.signon
    }

    /// The model of its server's list a QuakeWorld client could not load, which disconnected
    /// it (QW-14.2), until it next connects; `None` for a client of another game, which stops
    /// on such a model as it reads the level ([`ParseError::ModelNotFound`]).
    #[must_use]
    pub fn missing_model(&self) -> Option<&str> {
        match &self.state {
            GameState::QuakeWorld(qw) => qw.missing_model(),
            GameState::Quake | GameState::Hexen2(_) => None,
        }
    }

    /// Whether it has signed on to its server's level: every signon stage read
    /// (`cls.signon == SIGNONS`, CLIENT-1.5), or for a QuakeWorld client, which counts no
    /// stages, `cls.state == ca_active` (QW-14.2).
    #[must_use]
    pub fn signed_on(&self) -> bool {
        match &self.state {
            GameState::QuakeWorld(qw) => qw.stage() == quakeworld::Stage::Active,
            GameState::Quake | GameState::Hexen2(_) => self.signon == CLIENT_SIGNONS,
        }
    }

    /// The `svc_damage` messages it has read, wrapping: the view's count, which a new level
    /// keeps (AGPLAY-3.3).
    #[must_use]
    pub const fn damage_read(&self) -> u32 {
        self.view.damage_read()
    }

    /// The `svc_damage` messages read since the count [`Self::damage_read`] was `since`, of the
    /// last [`crate::HITS_KEPT`] (AGPLAY-2.14).
    #[must_use]
    pub fn hits_since(&self, since: u32) -> Vec<crate::Damage> {
        self.view.hits_since(since)
    }

    /// The lines printed to the console or centred on the screen after the first `since` the
    /// client has read, of the last [`HEARD_KEPT`], and how many it has read in all
    /// (AGPLAY-2.12).
    #[must_use]
    pub fn heard_since(&self, since: u64) -> (Vec<&HeardLine>, u64) {
        self.heard.lines.since(since)
    }

    /// The sounds the player heard start after the first `since`, of the last
    /// [`SOUNDS_KEPT`], oldest first, and how many it has heard in all (AGPLAY-2.16).
    #[must_use]
    pub fn sounds_since(&self, since: u64) -> (Vec<&HeardSound>, u64) {
        self.heard.sounds.heard.since(since)
    }

    /// How many sounds the player had heard when the level began (AGPLAY-4.20): those after it
    /// are the level's.
    #[must_use]
    pub const fn sounds_before_level(&self) -> u64 {
        self.heard.sounds.before_level
    }

    /// `cl.stats`.
    #[must_use]
    pub const fn stats(&self) -> &[i32; CLIENT_MAX_STATS] {
        &self.player.stats
    }

    /// `cl.items`.
    #[must_use]
    pub const fn items(&self) -> i32 {
        self.player.items
    }

    /// `cl.item_gettime`: when each item bit was last set (CLIENT-3.2).
    #[must_use]
    pub const fn item_gettime(&self) -> &[f32; 32] {
        &self.player.item_gettime
    }

    /// `cl.maxclients`.
    #[must_use]
    pub const fn maxclients(&self) -> usize {
        self.level.maxclients
    }

    /// `cl.gametype`.
    #[must_use]
    pub const fn gametype(&self) -> i32 {
        self.level.gametype
    }

    /// The level name (CLIENT-1.1).
    #[must_use]
    pub fn levelname(&self) -> &[u8] {
        &self.level.name
    }

    /// `cl.viewentity`.
    #[must_use]
    pub const fn viewentity(&self) -> usize {
        self.level.viewentity
    }

    /// `cl.velocity`, or QuakeWorld's `cl.simvel`: how fast the player goes.
    #[must_use]
    pub fn own_velocity(&self) -> Vec3 {
        match &self.state {
            GameState::QuakeWorld(qw) => qw.predicted_velocity(),
            GameState::Quake | GameState::Hexen2(_) => self.player.velocity,
        }
    }

    /// `cl.cdtrack`, the track `svc_cdtrack` named (RRE-3).
    #[must_use]
    pub const fn cdtrack(&self) -> i32 {
        self.level.cdtrack.0
    }

    /// `cl.paused`.
    #[must_use]
    pub const fn paused(&self) -> bool {
        self.level.paused
    }

    /// `cl.onground`.
    #[must_use]
    pub const fn onground(&self) -> Footing {
        self.player.onground
    }

    /// `cl.inwater`.
    #[must_use]
    pub const fn inwater(&self) -> bool {
        self.player.inwater
    }

    /// `cl.idealpitch`.
    #[must_use]
    pub const fn idealpitch(&self) -> f32 {
        self.player.idealpitch
    }

    /// The entity slots, `cl_entities` up to `num_entities`.
    #[must_use]
    pub fn entities(&self) -> &[Entity] {
        &self.entities
    }

    /// The static entities (CLIENT-1.3).
    #[must_use]
    pub fn statics(&self) -> &[Entity] {
        &self.statics
    }

    /// The models the server named, by precache index; `None` for index 0 and past the list.
    #[must_use]
    pub fn model(&self, index: ModelIndex) -> Option<&ModelInfo> {
        self.level.models.get(index.0).and_then(Option::as_ref)
    }

    /// The name of precached model `index`, such as `progs/soldier.mdl` (CLIENT-1.5).
    #[must_use]
    pub fn model_name(&self, index: ModelIndex) -> Option<&str> {
        self.level.model_names.get(index.0).map(String::as_str)
    }

    /// Every precached model's name, index 0 empty (CLIENT-1.5).
    #[must_use]
    pub fn model_names(&self) -> &[String] {
        &self.level.model_names
    }

    /// The light styles' strings (CLIENT-1.4).
    #[must_use]
    pub fn lightstyles(&self) -> &[Vec<u8>] {
        &self.level.lightstyles
    }

    /// The particles (PART).
    #[must_use]
    pub const fn particles(&self) -> &Particles {
        &self.particles
    }
}

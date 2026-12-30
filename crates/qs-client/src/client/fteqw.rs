// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_parse.c, CL_ParsePrecache, CL_SetStat_Internal
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_pred.c, CL_CalcClientTime

//! What a client keeps of a game that FTEQW's server runs, in any of the three games: the
//! messages that FTEQW adds, and what they show (FTENET-7 to FTENET-11).

mod effects;
mod frame;
mod link;
mod models;
mod program_scene;
mod telling;
mod weapon;

use std::collections::BTreeMap;

use qc_builtins::engine_state::Cvars;
use qc_edict::EdictNumber;
use qc_progs::Game;
use qc_vm::convert::double_to_float;
use qs_sim::client_program::{DrawnEntity, Packet, SentEntity, StaticEntity, Stats};
use qs_sim::fteqw_network::{
    AddedBrushes, EffectSettings, Flicker, LinkSettings, MessageContext, MessageReader,
    PictureChange, ProgramRead, Recorded, ServerMessage, Spot, StatValue, TrackSettings, Tracks,
};
use qs_sim::reading::{Reader, StringEnd};
use qs_units::Vec3;

pub use self::effects::Shower;
use self::effects::{LiveBeam, LiveModel};
pub use self::program_scene::DrawnParts;
pub use self::telling::LevelNames;
use self::weapon::{GunSettings, HeldWeapon};
use super::game_state::GameState;
use super::player::CLIENT_MAX_STATS;
use super::{CLIENT_SIGNONS, Client, Event, ModelIndex, ParseError, readings};
use crate::message::SVC_SETVIEW;
use crate::models::{Models, Random};
use crate::scene::SceneEntity;

/// Whether a message was one of those that FTEQW adds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reading {
    Read,
    /// It is one of the game's own.
    Games,
}

/// A picture that the server's program has put on the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerPicture {
    pub name: Vec<u8>,
    pub spot: Spot,
}

/// The server's clock, as the client shows it.
#[derive(Clone, Copy, Debug, Default)]
struct ServerClock {
    /// `cl.oldgametime`, `cl.gametime` and `cl.gametimemark`: the times of the last two messages,
    /// and when the latest one came.
    before: f32,
    latest: f32,
    arrived: f64,
    /// `realtime`.
    now: f64,
    /// `cl.servertime`.
    shown: f32,
}

/// How the clock goes from one message to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pace {
    /// From the time before to the latest one, in as long as lies between them.
    Between,
    /// By itself, drawn to the latest message.
    Drifting,
}

impl ServerClock {
    /// The times of the last two messages, the older first.
    const fn messages(self) -> [f32; 2] {
        [self.before, self.latest]
    }

    /// A message has come whose time is `time`.
    const fn hear(&mut self, time: f32) {
        self.before = self.latest;
        self.latest = time;
        self.arrived = self.now;
    }

    /// `CL_CalcClientTime`: the time to show after `frametime` more seconds.
    fn advance(&mut self, frametime: f32, pace: Pace) {
        const LONGEST: f32 = 0.1;
        let gap = self.latest - self.before;
        self.shown = match pace {
            Pace::Between => {
                let since = double_to_float(self.now - self.arrived);
                let part = if gap > 0.0 {
                    (since / gap.min(LONGEST)).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                self.before + part * gap
            }
            Pace::Drifting => self.drifted(frametime),
        };
    }

    /// With `cl_lerp_driftfrac` and `cl_lerp_driftbias` 0, as they are when FTE starts.
    fn drifted(&self, frametime: f32) -> f32 {
        const PULL: f32 = 0.02;
        const SLOW_PULL: f32 = 0.01;
        const FARTHEST: f32 = 0.5;
        const FAR: f32 = 0.3;
        if self.before == 0.0 || self.latest == 0.0 {
            return self.latest;
        }
        let time = self.shown + frametime;
        if time > self.latest {
            return self.latest;
        }
        if time > self.before {
            return (time - PULL * (self.latest - time)).max(self.shown);
        }
        if time < self.before - FARTHEST {
            self.before - FARTHEST
        } else if time < self.before - FAR {
            time + PULL * (self.before - time)
        } else {
            time + SLOW_PULL * (self.before - time)
        }
    }
}

/// The settings of FTEQW's client that these messages are shown by.
#[derive(Clone, Debug, Default)]
pub struct FteqwSettings {
    pub effects: EffectSettings,
    pub links: LinkSettings,
    pub tracks: TrackSettings,
    pub guns: GunSettings,
}

impl FteqwSettings {
    /// The settings that `cvars` has, each of them as FTEQW starts with it when it is not there.
    #[must_use]
    pub fn of(cvars: &Cvars) -> Self {
        Self {
            effects: EffectSettings::of(cvars),
            links: LinkSettings::of(cvars),
            tracks: TrackSettings::of(cvars),
            guns: GunSettings::of(cvars),
        }
    }
}

/// What a client knows of FTEQW's server beside what its own game's protocol says.
#[derive(Clone, Debug, Default)]
pub(super) struct Fteqw {
    pub(super) settings: FteqwSettings,
    /// The game whose protocol the server's own messages are added to. The state of Hexen II's
    /// client is not in its place while a message is read.
    game: Option<Game>,
    reader: MessageReader,
    clock: ServerClock,
    /// `playernum`: the place of the client's own player, which the first `setview` of a level names.
    player: Option<usize>,
    tracks: Tracks,
    flicker: Flicker,
    statics: Vec<SentEntity>,
    /// Those that a client's program made.
    program_statics: Vec<StaticEntity>,
    stats: Stats,
    /// The names of the server's sounds by their numbers; the first is empty.
    sounds: Vec<String>,
    pictures: BTreeMap<Vec<u8>, ServerPicture>,
    /// The brushes that the server has added to each model of the map, by the model's number.
    brushes: BTreeMap<usize, AddedBrushes>,
    /// The colours of the light styles that have one.
    style_colors: BTreeMap<usize, Vec3>,
    models: Vec<LiveModel>,
    beams: Vec<LiveBeam>,
    /// How much of its way the last trail of each entity left without a particle.
    leftovers: BTreeMap<i32, f32>,
    /// The entities that the client's program draws itself.
    without: Vec<EdictNumber>,
    pub(super) drawn: Vec<DrawnEntity>,
    /// What stays where it is as long as the map does: the parts of the map, and the rest.
    pub(super) still_parts: Vec<SceneEntity>,
    pub(super) still: Vec<DrawnEntity>,
    weapon: HeldWeapon,
}

impl Fteqw {
    /// A new level: everything is as at the start but for the settings.
    pub(super) fn cleared(&self) -> Self {
        Self {
            settings: self.settings.clone(),
            game: self.game,
            clock: ServerClock {
                now: self.clock.now,
                ..ServerClock::default()
            },
            ..Self::default()
        }
    }

    fn name_sounds(&mut self, names: &[String]) {
        self.sounds = vec![String::new()];
        self.sounds.extend_from_slice(names);
    }

    /// The entities of the latest message that have a model.
    pub(super) fn sent_with_models(&self) -> Vec<readings::SentEntity> {
        let sent = self.reader.entities.entities.values();
        sent.filter(|sent| sent.model != 0)
            .map(|sent| readings::SentEntity {
                number: sent.entity.index(),
                origin: sent.origin,
                model: ModelIndex::new(usize::from(sent.model)),
                frame: i32::from(sent.frame),
            })
            .collect()
    }

    /// `SCR_ShowPic_Create`, `SCR_ShowPic_Hide`, `SCR_ShowPic_Move` and `SCR_ShowPic_Update`.
    fn change_picture(&mut self, change: PictureChange) {
        match change {
            PictureChange::Show { slot, name, spot } => {
                self.pictures.insert(slot, ServerPicture { name, spot });
            }
            PictureChange::Hide(slot) => {
                self.pictures.remove(&slot);
            }
            PictureChange::Move { slot, spot } => {
                if let Some(picture) = self.pictures.get_mut(&slot) {
                    picture.spot = spot;
                }
            }
            PictureChange::Change { slot, name } => {
                if let Some(picture) = self.pictures.get_mut(&slot) {
                    picture.name = name;
                }
            }
        }
    }
}

impl Client {
    /// Has the client read the messages of FTEQW's server, which `settings` say how to show.
    #[must_use]
    pub fn of_fteqw(mut self, settings: FteqwSettings) -> Self {
        self.fteqw = Some(Box::new(Fteqw {
            settings,
            game: Some(self.state.game()),
            ..Fteqw::default()
        }));
        self
    }

    /// The settings that the messages of FTEQW's server are shown by, when it reads those.
    pub fn fteqw_settings(&mut self) -> Option<&mut FteqwSettings> {
        self.fteqw.as_deref_mut().map(|fteqw| &mut fteqw.settings)
    }

    /// The entities of the server that the client's program draws itself.
    pub fn leave_to_program(&mut self, entities: Vec<EdictNumber>) {
        if let Some(fteqw) = &mut self.fteqw {
            fteqw.without = entities;
        }
    }

    /// The stats that FTEQW's server has sent, with those of the game's own protocol.
    #[must_use]
    pub fn fteqw_stats(&self) -> Option<Stats> {
        let mut stats = self.fteqw.as_ref()?.stats.clone();
        // The latest of either stands: a number of FTEQW's keeps its fraction until the game's own
        // protocol says another.
        for (stat, value) in self.player.stats.iter().enumerate() {
            if stats.whole(stat) != *value {
                stats.set_whole(stat, *value);
            }
        }
        Some(stats)
    }

    /// The pictures that the server's program has on the screen.
    pub fn server_pictures(&self) -> impl Iterator<Item = &ServerPicture> {
        self.fteqw.iter().flat_map(|fteqw| fteqw.pictures.values())
    }

    /// The brushes that the server has added to the map, by the numbers of the models.
    pub fn added_brushes(&self) -> impl Iterator<Item = (usize, &AddedBrushes)> {
        let fteqw = self.fteqw.iter();
        fteqw.flat_map(|fteqw| {
            fteqw
                .brushes
                .iter()
                .map(|(model, brushes)| (*model, brushes))
        })
    }

    /// The entities of the server's latest message, and where the client shows them.
    #[must_use]
    pub fn fteqw_entities(&self) -> Option<Vec<SentEntity>> {
        let fteqw = self.fteqw.as_ref()?;
        let sent = &fteqw.reader.entities.entities;
        let shown = sent.iter().map(|(number, entity)| {
            let shifted = fteqw.tracks.get(*number).map(|track| track.shifted);
            SentEntity {
                shifted: shifted.unwrap_or(entity.shifted),
                ..entity.clone()
            }
        });
        Some(shown.collect())
    }

    /// The messages that tell the player of a demo what this client knows of FTEQW's server
    /// (FTENET-12).
    pub(super) fn fteqw_recorded(&self) -> Vec<Vec<u8>> {
        let Some(fteqw) = &self.fteqw else {
            return Vec::new();
        };
        let pattern = |style: usize| self.level.lightstyles.get(style).cloned();
        let styles = fteqw.style_colors.iter();
        let styles = styles
            .map(|(style, color)| (*style, (pattern(*style).unwrap_or_default(), *color)))
            .collect();
        fteqw.reader.recorded(Recorded {
            game: fteqw.game.unwrap_or(Game::Quake),
            protocol: self.protocol,
            statics: &fteqw.statics,
            stats: &fteqw.stats,
            styles: &styles,
        })
    }

    /// The names of the level's sounds, from number 1 on.
    pub(super) fn name_sounds(&mut self, names: &[String]) {
        if let Some(fteqw) = &mut self.fteqw {
            fteqw.name_sounds(names);
        }
    }

    /// How the texts of the messages end: FTEQW cuts none of them short.
    pub(super) fn string_end(&self, games: StringEnd) -> StringEnd {
        self.fteqw.as_ref().map_or(games, |_| StringEnd::NulFarAway)
    }

    /// Reads the rest of a message that starts with `command` when it is one that FTEQW adds.
    pub(super) fn read_fteqw(
        &mut self,
        command: i32,
        r: &mut Reader<'_>,
        models: &mut dyn Models,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) -> Result<Reading, ParseError> {
        const SUBDIVISIONS: f32 = 2.0;
        let Ok(command) = u8::try_from(command) else {
            return Ok(Reading::Games);
        };
        let Some(fteqw) = &mut self.fteqw else {
            return Ok(Reading::Games);
        };
        if i32::from(command) == SVC_SETVIEW {
            let entity = usize::try_from(r.entity()).unwrap_or(0);
            self.level.viewentity = entity;
            fteqw.player.get_or_insert_with(|| entity.saturating_sub(1));
            return Ok(Reading::Read);
        }
        // The program that reads its part is shown everything else that the client knows.
        let mut reader = core::mem::take(&mut fteqw.reader);
        let ears = self.drawn.view.origin;
        let told = {
            let client = &*self;
            let Some(fteqw) = client.fteqw.as_deref() else {
                return Ok(Reading::Games);
            };
            let game = fteqw.game.unwrap_or(Game::Quake);
            let mut context = MessageContext {
                game,
                models: &client.level.model_names,
                sounds: &fteqw.sounds,
                settings: &fteqw.settings.effects,
                ears: Some(ears),
                coarseness: SUBDIVISIONS,
                rand: &mut || rand.rand(),
                program: &mut |message: &mut Reader<'_>, packet: Packet| -> ProgramRead {
                    models.program_reads(client, message, packet)
                },
            };
            reader.read(command, r, &mut context)
        };
        if let Some(fteqw) = &mut self.fteqw {
            fteqw.reader = reader;
        }
        let Some(told) = told else {
            return Ok(Reading::Games);
        };
        for message in told.map_err(ParseError::Fteqw)? {
            self.hear_fteqw(message, models, rand, events)?;
        }
        Ok(Reading::Read)
    }

    /// Does what one message says.
    fn hear_fteqw(
        &mut self,
        message: ServerMessage,
        models: &mut dyn Models,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        match message {
            ServerMessage::Entities => self.hear_entities(),
            ServerMessage::Stat { stat, value } => self.hear_stat(stat, value)?,
            ServerMessage::Effect(effect) => {
                self.show_effect(Shower::Server, effect, rand, events);
            }
            ServerMessage::Sound(sound) => {
                self.hear_fteqw_sound(sound, models, events);
            }
            ServerMessage::Print(text) => events.push(Event::Print(text)),
            ServerMessage::Model { model, name } => {
                let name = String::from_utf8_lossy(&name).into_owned();
                self.name_model(model.index(), name, models, events);
            }
            ServerMessage::Static(sent) => {
                if let Some(fteqw) = &mut self.fteqw {
                    fteqw.statics.push(*sent);
                }
            }
            ServerMessage::Picture(change) => {
                if let Some(fteqw) = &mut self.fteqw {
                    fteqw.change_picture(change);
                }
            }
            ServerMessage::SoundName { number, name } => {
                if let Some(fteqw) = &mut self.fteqw {
                    let name = String::from_utf8_lossy(&name).into_owned();
                    let count = fteqw.sounds.len().max(number.saturating_add(1));
                    fteqw.sounds.resize(count, String::new());
                    if let Some(known) = fteqw.sounds.get_mut(number) {
                        known.clone_from(&name);
                    }
                    events.push(Event::PrecacheSound { number, name });
                }
            }
            ServerMessage::Brushes { model, change } => {
                if let Some(fteqw) = &mut self.fteqw {
                    fteqw
                        .brushes
                        .entry(model.index())
                        .or_default()
                        .change(change);
                }
            }
            // The reader keeps the names, and the host tells the client's program of them.
            ServerMessage::EffectName { number, name } => {
                events.push(Event::PrecacheEffect { number, name });
            }
        }
        Ok(())
    }

    /// The model `number` has a name from now on, and is read when it was not before.
    fn name_model(
        &mut self,
        number: usize,
        name: String,
        models: &mut dyn Models,
        events: &mut Vec<Event>,
    ) {
        let info = self.describe_model(&name, models, events);
        let count = self
            .level
            .models
            .len()
            .max(self.level.model_names.len())
            .max(number.saturating_add(1));
        self.level.models.resize(count, None);
        self.level.model_names.resize(count, String::new());
        if let Some(known) = self.level.models.get_mut(number) {
            *known = info;
        }
        if let Some(known) = self.level.model_names.get_mut(number) {
            known.clone_from(&name);
        }
        events.push(Event::PrecacheModel { number, name });
    }

    /// The entities are at new places. A client of Quake or Hexen II draws the level from the first
    /// of them on.
    fn hear_entities(&mut self) {
        let Some(mut fteqw) = self.fteqw.take() else {
            return;
        };
        fteqw.clock.hear(fteqw.reader.entities.time);
        match self.state {
            GameState::Quake | GameState::Hexen2(_) => {
                if self.signon == CLIENT_SIGNONS.saturating_sub(1) {
                    self.signon = CLIENT_SIGNONS;
                }
            }
            GameState::QuakeWorld(_) => self.hear_players(fteqw.reader.entities.entities.values()),
        }
        self.fteqw = Some(fteqw);
    }

    /// `CL_SetStat_Internal`.
    fn hear_stat(&mut self, stat: usize, value: StatValue) -> Result<(), ParseError> {
        let Some(fteqw) = &mut self.fteqw else {
            return Ok(());
        };
        let whole = match value {
            StatValue::Whole(value) => {
                fteqw.stats.set_whole(stat, value);
                value
            }
            StatValue::Number(value) => {
                fteqw.stats.set_number(stat, value);
                fteqw.stats.whole(stat)
            }
            StatValue::Text(text) => {
                fteqw.stats.set_text(stat, &text);
                return Ok(());
            }
        };
        if stat >= CLIENT_MAX_STATS {
            return Ok(());
        }
        match self.state {
            GameState::QuakeWorld(_) => {
                self.set_stat_quakeworld(i32::try_from(stat).unwrap_or(i32::MAX), whole)?;
            }
            GameState::Quake | GameState::Hexen2(_) => {
                if let Some(kept) = self.player.stats.get_mut(stat) {
                    *kept = whole;
                }
            }
        }
        Ok(())
    }

    /// The time of the frame, which its messages come at.
    pub(super) fn advance_fteqw(&mut self, frametime: f32) {
        if let Some(fteqw) = &mut self.fteqw {
            fteqw.clock.now += f64::from(frametime);
        }
    }

    /// The clock of FTEQW's server goes on once the frame's messages are read.
    fn run_clock(&self, fteqw: &mut Fteqw) {
        let pace = match &self.state {
            GameState::QuakeWorld(qw) => qw.pace(),
            GameState::Quake | GameState::Hexen2(_) => Pace::Between,
        };
        fteqw.clock.advance(self.clock.frametime, pace);
    }
}

#[cfg(test)]
pub(super) mod tests;

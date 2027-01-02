// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_ents.c, CL_LinkPacketEntities, CL_LinkStaticEntities
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_parse.c, CL_MuzzleFlash, CL_SetStat_Internal, CL_SetStatNumeric

//! How a client hears of the entities of FTE's server and draws them in a frame (FTENET-9,
//! FTENET-10).

use qc_builtins::math::q_atof;
use qc_edict::EdictNumber;
use qc_progs::Game;
use qc_vm::convert::float_to_int;
use qs_sim::angle_vectors;
use qs_sim::protocol::quakeworld::SVC_UPDATESTATLONG;

use super::clock::Pace;
use super::entities::UpdateError;
use super::linking::{Leaning, LinkContext, Linked};
use super::{Subject, Told};
use crate::client::game_state::GameState;
use crate::client::level::Level;
use crate::client::readings::SentEntity;
use crate::client::relink::EF_MUZZLEFLASH;
use crate::client::{CLIENT_SIGNONS, Client, ModelIndex, ParseError};
use crate::message::{Reader, SVC_UPDATESTAT};
use crate::models::Random;
use crate::scene::{EntitySlot, SceneEntity};
use crate::view::Refdef;

impl Told {
    /// The entities of the latest message that have a model.
    pub(in crate::client) fn sent_with_models(&self) -> Vec<SentEntity> {
        let sent = self.entities.entities.values();
        sent.filter(|sent| sent.model != 0)
            .map(|sent| SentEntity {
                number: sent.entity.index(),
                origin: sent.origin,
                model: ModelIndex::new(sent.model.into()),
                frame: sent.frame.into(),
            })
            .collect()
    }

    /// Whether the server has told of any entities.
    pub(in crate::client) fn has_entities(&self) -> bool {
        !self.entities.entities.is_empty()
    }

    /// What is in the player's hand, which is where `view` has the weapon: the meshes, and the
    /// rest, which is drawn with the other entities.
    pub(in crate::client) fn in_hand(&self, view: &Refdef) -> (Vec<SceneEntity>, Vec<SceneEntity>) {
        let (mut meshes, mut rest) = (Vec::new(), Vec::new());
        for held in &self.held {
            let (entity, leaning) = held.in_hand(view.weapon.origin, view.angles);
            match leaning {
                Leaning::AsMeshes => meshes.push(entity),
                Leaning::AsTheMap => rest.push(entity),
            }
        }
        (meshes, rest)
    }

    /// The entities that stay as they are.
    pub(in crate::client) fn still(&self) -> &[SceneEntity] {
        &self.still
    }
}

impl Client {
    /// The entities are at new places. A client of Quake or Hexen II draws the level from the first
    /// of them on.
    pub(super) fn hear_entities(
        &mut self,
        r: &mut Reader<'_>,
        rand: &mut dyn Random,
    ) -> Result<(), ParseError> {
        let Some(mut told) = self.fteqw.take() else {
            return Ok(());
        };
        told.before.clone_from(&told.entities);
        let read = told.entities.read(r);
        told.clock.hear(told.entities.time);
        match self.state {
            GameState::Quake | GameState::Hexen2(_) => {
                if self.signon == CLIENT_SIGNONS.saturating_sub(1) {
                    self.signon = CLIENT_SIGNONS;
                }
            }
            GameState::QuakeWorld(_) => self.hear_players(told.entities.entities.values()),
        }
        let flashing: Vec<EdictNumber> = told
            .entities
            .told_now()
            .filter(|sent| sent.effects & EF_MUZZLEFLASH.cast_unsigned() != 0)
            .map(|sent| sent.entity)
            .collect();
        self.fteqw = Some(told);
        read.map_err(ParseError::Entities)?;
        // QuakeWorld's servers tell of a flash in a message of its own.
        match self.state {
            GameState::Quake | GameState::Hexen2(_) => {
                for entity in flashing {
                    self.show_muzzle_flash(entity, rand);
                }
            }
            GameState::QuakeWorld(_) => {}
        }
        Ok(())
    }

    /// QuakeWorld's message that an entity shoots.
    pub(in crate::client) fn hear_muzzle_flash(
        &mut self,
        r: &mut Reader<'_>,
        rand: &mut dyn Random,
    ) {
        let entity = usize::try_from(r.entity()).unwrap_or(0);
        self.show_muzzle_flash(EdictNumber::new(entity), rand);
    }

    /// `CL_MuzzleFlash`: the light in front of an entity that shoots.
    fn show_muzzle_flash(&mut self, entity: EdictNumber, rand: &mut dyn Random) {
        let told = self.fteqw.as_ref();
        let Some(sent) = told.and_then(|told| told.entities.entities.get(&entity)) else {
            return;
        };
        let (forward, _, _) = angle_vectors(sent.angles);
        let at = (sent.origin, forward);
        self.show_light_of_shot(EntitySlot::new(entity.index()), at, rand);
    }

    /// `CL_ParseStaticProt`: an entity that stays as it is for as long as the level does.
    pub(super) fn hear_static(&mut self, cmd: u8, r: &mut Reader<'_>) -> Result<(), ParseError> {
        let body = r.rest();
        let sent = r.whole_entity().map_err(ParseError::Entities)?;
        if r.bad() {
            return Err(ParseError::Entities(UpdateError::PastTheEnd));
        }
        if let Some(told) = &mut self.fteqw {
            let subject = Subject::Still(told.statics.len());
            told.keep(subject, cmd.into(), r.read_since(body));
            told.statics.push(sent);
        }
        Ok(())
    }

    /// `CL_SetStatNumeric`: a whole number about the player. FTE's servers have more of them than the
    /// engine itself has a use for.
    pub(in crate::client) fn set_stat(&mut self, stat: i32, value: i32) -> Result<(), ParseError> {
        let index = usize::try_from(stat).ok();
        match index.and_then(|index| self.player.stats.get_mut(index)) {
            Some(slot) => *slot = value,
            None if self.fteqw.is_some() => {}
            None => return Err(ParseError::Stat(stat)),
        }
        if let Some(told) = &mut self.fteqw
            && let Ok(number) = u8::try_from(stat)
        {
            let cmd = match self.state {
                GameState::QuakeWorld(_) => SVC_UPDATESTATLONG.into(),
                GameState::Quake | GameState::Hexen2(_) => SVC_UPDATESTAT,
            };
            let body = [&[number], value.to_le_bytes().as_slice()].concat();
            told.keep(Subject::Stat(stat), cmd, &body);
        }
        Ok(())
    }

    /// `CL_SetStat_Internal`: a stat that is a number with a fraction, whose whole part is the
    /// game's own (FTENET-5).
    pub(super) fn hear_stat(&mut self, cmd: u8, r: &mut Reader<'_>) -> Result<(), ParseError> {
        let body = r.rest();
        let stat = r.byte();
        let whole = float_to_int(r.float());
        match self.state {
            GameState::QuakeWorld(_) => self.set_stat_quakeworld(stat, whole)?,
            GameState::Quake | GameState::Hexen2(_) => self.set_stat(stat, whole)?,
        }
        if let Some(told) = &mut self.fteqw {
            told.keep(Subject::Stat(stat), cmd.into(), r.read_since(body));
        }
        Ok(())
    }

    /// A frame begins, whose messages come now.
    pub(in crate::client) fn tick_fteqw(&mut self, frametime: f32) {
        if let Some(told) = &mut self.fteqw {
            told.clock.tick(frametime);
        }
    }

    /// Has the entities where they are now, and finds what is drawn for them.
    pub(in crate::client) fn link_fteqw(&mut self, rand: &mut dyn Random) {
        let Some(mut told) = self.fteqw.take() else {
            return;
        };
        let pace = match &self.state {
            GameState::QuakeWorld(qw) => qw.pace(),
            GameState::Quake | GameState::Hexen2(_) => Pace::Between,
        };
        told.clock.advance(self.clock.frametime, pace);
        let now = told.clock.shown();
        let settings = self.settings.fteqw;
        let packs = [&told.before, &told.entities];
        told.tracks.advance(packs, now, settings.tracks);
        told.flicker.at(now, &mut || rand.rand());
        self.keep_entities(&told);
        let (linked, still) = self.link_told(&mut told);
        told.held = linked.held;
        told.still = still;
        self.fteqw = Some(told);
        self.drawn.entities.extend(linked.entities);
        for light in &linked.lights {
            self.show_flash(light);
        }
        for trail in linked.trails {
            self.show_trail(trail.entity, trail.effect, (trail.start, trail.end), rand);
        }
        if self.level.paused {
            return;
        }
        for steady in linked.steady {
            /// `P_EmitEffect`: how much of an effect shows is how long the frame takes.
            const LONGEST: f32 = 0.1;
            let at = (steady.place, steady.direction);
            self.show_burst(steady.effect, at, self.clock.frametime.min(LONGEST), rand);
        }
    }

    /// The entities, linked, and those that stay where they are.
    fn link_told(&self, told: &mut Told) -> (Linked, Vec<SceneEntity>) {
        let context = LinkContext {
            time: self.clock.time,
            server_time: told.clock.shown(),
            level: &self.level,
            game: match self.state {
                GameState::Quake => Game::Quake,
                GameState::QuakeWorld(_) => Game::QuakeWorld,
                GameState::Hexen2(_) => Game::Hexen2,
            },
            settings: &self.settings.fteqw.links,
            lerp: self.settings.lerp,
            flicker: told.flicker,
            effects: &told.effects,
        };
        let mut linked = context.link(&told.entities, &mut told.tracks);
        let mut still = Vec::new();
        for sent in &told.statics {
            if let Some((entity, steady)) = context.link_static(sent) {
                still.push(entity);
                linked.steady.extend(steady);
            }
        }
        (linked, still)
    }

    /// The slots that the rest of the client reads: where the player is, what a sound follows and
    /// what a hit comes from.
    fn keep_entities(&mut self, told: &Told) {
        let time = self.clock.messages[0];
        let sent = &told.entities.entities;
        for (at, slot) in self.entities.iter_mut().enumerate().skip(1) {
            if !sent.contains_key(&EdictNumber::new(at)) {
                slot.model = 0;
            }
        }
        for (number, entity) in sent {
            let number_of = i32::try_from(number.index()).unwrap_or(i32::MAX);
            let Ok(slot) = self.entity_num(number_of) else {
                continue;
            };
            let Some(track) = told.tracks.get(*number) else {
                continue;
            };
            // A QuakeWorld player's own place is the one that its client has predicted.
            let predicted = match &self.state {
                GameState::QuakeWorld(qw) => qw.predicted_place(slot),
                GameState::Quake | GameState::Hexen2(_) => None,
            };
            let Some(kept) = self.entities.get_mut(slot) else {
                continue;
            };
            kept.msgtime = time;
            kept.msg_origins = [entity.origin; 2];
            kept.msg_angles = [entity.angles; 2];
            kept.origin = predicted.unwrap_or(track.origin);
            kept.angles = track.angles;
            kept.model = entity.model.into();
            kept.frame = entity.frame.into();
            kept.skin = entity.skin.cast_signed();
            kept.colormap = entity.colormap.into();
            kept.effects = entity.effects.cast_signed();
        }
    }
}

impl Level {
    /// `d_lightstylevalue`: how bright a light of the style is at `time`, 1 for one of no style
    /// (FTEBI-32.4).
    pub(super) fn style_brightness(&self, style: u8, time: f32) -> f32 {
        const CHANGES: f32 = 10.0;
        const STEP: f32 = 22.0;
        const WHOLE: f32 = 256.0;
        let pattern = self.lightstyles.get(usize::from(style));
        let pattern = pattern.filter(|pattern| style != 0 && !pattern.is_empty());
        let Some(pattern) = pattern else {
            return 1.0;
        };
        if let Some(brightness) = pattern.strip_prefix(b"=") {
            return q_atof(&String::from_utf8_lossy(brightness));
        }
        let at = usize::try_from(float_to_int(time * CHANGES)).unwrap_or(0);
        let letter = at.checked_rem(pattern.len()).and_then(|at| pattern.get(at));
        letter.map_or(1.0, |letter| {
            f32::from(letter.saturating_sub(b'a')) * STEP / WHOLE
        })
    }
}

#[cfg(test)]
pub(in crate::client) mod tests;

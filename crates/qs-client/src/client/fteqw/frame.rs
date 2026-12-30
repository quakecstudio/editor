// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_ents.c, CL_SetSolidEntities
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_parse.c, CL_ProcessUserInfo, CLNQ_CheckPlayerIsSpectator

//! What the client shows its program of the game in each frame (FTENET-13).

use qc_vm::convert::int_to_float;
use qs_sim::client_program::{
    ClientFrame, Footing, MoveRules, Pace, Part, Pause, Player, Seat, SentEntity, SentShape,
    SentSolid,
};
use qs_sim::fteqw_network::SolidSize;
use qs_units::Vec3;

use super::Fteqw;
use crate::client::Client;
use crate::client::game_state::GameState;
use crate::client::level::Level;
use crate::view;

/// A velocity is sent in eighths.
const VELOCITY_STEP: f32 = 0.125;

impl Client {
    /// Puts what this client knows of the game into `frame`, whose other parts are the host's to
    /// fill: the screen, the keys, the consoles, and what is between the player and the game.
    ///
    /// The view in it is that of the last scene. For Quake's and Hexen II's protocols the host
    /// keeps the moves too, because it is what sends them.
    pub fn show_to_program(&self, frame: &mut ClientFrame) {
        let Some(fteqw) = self.fteqw.as_deref() else {
            return;
        };
        self.show_clocks_to_program(frame);
        self.level.show_to_program(frame, fteqw.clock.now);
        frame.protocol = self.protocol;
        frame.rules = MoveRules::default();
        frame.seats.resize_with(1, Seat::default);
        for seat in &mut frame.seats {
            self.show_seat(fteqw, seat);
        }
        for (player, [shirt, trousers]) in frame.players.iter_mut().zip(self.clothes()) {
            player.shirt = shirt;
            player.trousers = trousers;
        }
        match &self.state {
            GameState::QuakeWorld(qw) => qw.show_to_program(frame, self.clock.time),
            GameState::Quake | GameState::Hexen2(_) => {}
        }
        for seat in &mut frame.seats {
            frame.rules = frame.rules.told_by(&seat.stats);
            seat.pace = seat.pace.told_by(&seat.stats);
        }
        frame.solids = fteqw.solids().collect();
        let sent = self.fteqw_entities().unwrap_or_default();
        let highest = sent.last().map_or(0, |sent| sent.entity.index());
        frame.entity_room = highest.saturating_add(1);
        frame.entities = frame.message_times.map(|_| sent.into());
    }

    /// The part of it that the messages of the server change as they are read, one by one.
    pub fn show_clocks_to_program(&self, frame: &mut ClientFrame) {
        let Some(fteqw) = self.fteqw.as_deref() else {
            return;
        };
        frame.now = fteqw.clock.now;
        frame.time = self.clock.time.into();
        frame.last_time = self.clock.old_time.into();
        frame.server_time = fteqw.clock.shown.into();
        frame.frame_time = self.clock.frametime.into();
        frame.entities_at = fteqw.clock.shown.into();
        frame.message_times =
            (fteqw.clock.latest != 0.0).then(|| fteqw.clock.messages().map(f64::from));
    }

    fn show_seat(&self, fteqw: &Fteqw, seat: &mut Seat) {
        seat.stats = self.fteqw_stats().unwrap_or_default();
        seat.view_entity = i32::try_from(self.level.viewentity).unwrap_or(0);
        seat.view_angles = self.player.viewangles;
        seat.eye = self.drawn.view.origin;
        seat.eye_angles = self.drawn.view.angles;
        seat.pace = Pace::default();
        match &self.state {
            GameState::QuakeWorld(qw) => qw.show_seat(seat),
            GameState::Quake | GameState::Hexen2(_) => {
                seat.player = fteqw.player.unwrap_or(0);
                let own = self.entities.get(seat.player.saturating_add(1));
                seat.origin = own.map_or(Vec3::ZERO, |own| own.origin);
                seat.velocity = self.player.velocity;
                seat.footing = match self.player.onground {
                    view::Footing::OnGround => Footing::OnGround,
                    view::Footing::InAir => Footing::InAir,
                };
            }
        }
        let mut sent = fteqw.reader.entities.entities.values();
        let own = sent.find(|sent| Some(seat.player) == sent.entity.index().checked_sub(1));
        seat.sent_velocity = own.map_or(Vec3::ZERO, |own| {
            Vec3::from(own.velocity.map(f32::from)) * VELOCITY_STEP
        });
    }
}

impl Fteqw {
    /// `CL_SetSolidEntities`: the entities that things run into.
    fn solids(&self) -> impl Iterator<Item = SentSolid> {
        let shape = |sent: &SentEntity| match (sent.solid, sent.model) {
            (SolidSize::NOT, _) | (SolidSize::MODEL, 0) => None,
            (SolidSize::MODEL, model) => Some(SentShape::Model(model.into())),
            (size, _) => Some(SentShape::Box(size.bounds())),
        };
        let sent = self.reader.entities.entities.values();
        sent.filter_map(move |sent| {
            Some(SentSolid {
                entity: sent.entity,
                shape: shape(sent)?,
                origin: sent.origin,
                angles: sent.angles,
                skin: int_to_float(sent.skin.cast_signed()),
            })
        })
    }
}

impl Level {
    /// The level and its players, as Quake's and Hexen II's servers tell them.
    fn show_to_program(&self, frame: &mut ClientFrame, now: f64) {
        /// The frags that games give to one who only watches.
        const WATCHING: [i32; 2] = [-999, -99];
        frame.pause = if self.paused {
            Pause::Paused
        } else {
            Pause::Running
        };
        frame.intermission = self.intermission;
        frame.completed_at = self.completed_time.into();
        frame.deathmatch = self.gametype;
        frame.game_speed = 1.0;
        frame
            .players
            .resize_with(self.scores.len(), Player::default);
        for ((slot, player), score) in (0..).zip(&mut frame.players).zip(&self.scores) {
            if player.name.is_empty() && !score.name.is_empty() {
                player.entered_at = now;
            }
            player.name.clone_from(&score.name);
            player.userid = slot;
            player.frags = score.frags;
            let is_watching = !score.name.is_empty() && WATCHING.contains(&score.frags);
            player.part = if is_watching {
                Part::Watching
            } else {
                Part::Playing
            };
        }
    }
}

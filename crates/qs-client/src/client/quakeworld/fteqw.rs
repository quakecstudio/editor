// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_pred.c, CL_EntStateToPlayerState, CL_EntStateToPlayerCommand
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_ents.c, CL_SetSolidEntities
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_parse.c, CL_ProcessUserInfo
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_main.c, CL_CheckServerInfo

//! What the prediction of a QuakeWorld client takes from the entities of FTEQW's server, which has
//! the players among them (FTENET-9.7), and what it shows its program (FTENET-13).

use qc_vm::convert::double_to_float;
use qs_sim::client_program::{
    ClientFrame, ClothesColor, Footing, Move, MoveRules, Pace as MovePace, Part, Player, Seat,
    SentEntity, SentMoves,
};
use qs_sim::fteqw_network::SolidSize;
use qs_sim::quakeworld_client::{MoveCmd, PhysEnt, Shape};
use qs_units::Vec3;

use super::entities::PlayerState;
use super::predict::WORLD_MODEL;
use super::{MAX_CLIENTS, PF_DEAD, PlayerInfo, QuakeWorld, Role};
use crate::client::Client;
use crate::client::fteqw::Pace;
use crate::client::game_state::GameState;

/// `pmovetype`: the way that a player moves, and whether it stands on something and holds the key
/// for jumping.
const WAYS: u8 = 0x3f;
const HOLDS_JUMP: u8 = 0x40;
const ON_GROUND: u8 = 0x80;
/// `MOVETYPE_TOSS` and `MOVETYPE_BOUNCE`: how a dead player moves.
const FALLS: [u8; 2] = [6, 10];
/// The button of a command for jumping.
const JUMP: u8 = 2;
/// A velocity is sent in eighths, and a turn has 65536 parts.
const VELOCITY_STEP: f32 = 0.125;
const TURN_STEP: f32 = 360.0 / 65536.0;

impl QuakeWorld {
    /// How the client's clock goes on: by itself in a demo, for a spectator and when nobody else
    /// can come in.
    pub(in crate::client) fn pace(&self) -> Pace {
        let is_alone = self.serverinfo.value_for_key(b"maxclients") == b"1";
        if is_alone || self.role == Role::Spectator || self.demos.playing() {
            Pace::Drifting
        } else {
            Pace::Between
        }
    }

    /// The shirt and the trousers of each player, as its info string has them.
    pub(in crate::client) fn clothes(&self) -> impl Iterator<Item = [ClothesColor; 2]> {
        let color = |player: &PlayerInfo, key: &[u8]| {
            ClothesColor::read(&player.userinfo.value_for_key(key)).unwrap_or_default()
        };
        self.players
            .iter()
            .map(move |player| [color(player, b"topcolor"), color(player, b"bottomcolor")])
    }

    /// Shows a client's program the players, how they move and what the player here has asked for.
    /// The client's clock is at `time`.
    pub(in crate::client) fn show_to_program(&self, frame: &mut ClientFrame, time: f32) {
        let now = self.connection.realtime;
        frame.now = now;
        frame.completed_at = self.completed_time.into();
        frame.challenge = self.connection.connecting.challenge().cast_unsigned();
        let info = |key: &[u8]| self.serverinfo.value_for_key(key);
        frame.deathmatch = qs_sim::atoi(&info(b"deathmatch"));
        frame.game_speed = game_speed(&info(b"*gamespeed"));
        let vars = self.prediction.movevars;
        frame.rules = MoveRules {
            gravity: vars.gravity,
            stop_speed: vars.stopspeed,
            spectator_speed: vars.spectatormaxspeed,
            accelerate: vars.accelerate,
            water_accelerate: vars.wateraccelerate,
            friction: vars.friction,
            water_friction: vars.waterfriction,
            ..MoveRules::default()
        };
        let shown = frame.players.iter_mut().zip(&self.players);
        for (player, info) in shown {
            info.show(player);
            player.entered_at = now - f64::from(time - info.entertime);
        }
        self.show_moves(frame);
    }

    /// The player here: where the client has predicted that it is.
    pub(in crate::client) fn show_seat(&self, seat: &mut Seat) {
        let vars = self.prediction.movevars;
        seat.player = self.playernum.index();
        seat.origin = self.prediction.simorg;
        seat.velocity = self.prediction.simvel;
        seat.pace = MovePace {
            top_speed: vars.maxspeed,
            gravity: vars.entgravity,
        };
        let state = self
            .frame(self.packets.validsequence)
            .and_then(|frame| frame.playerstate.get(seat.player));
        seat.footing = match state.and_then(|state| state.onground) {
            Some(_) => Footing::OnGround,
            None => Footing::InAir,
        };
    }

    /// The moves whose frames the client still has.
    fn show_moves(&self, frame: &mut ClientFrame) {
        let next = self.connection.netchan.outgoing();
        frame.sequence = next.cast_signed();
        frame.answered = self.packets.parsecount.cast_signed();
        frame.pending = vec![Move::default()];
        let kept = u32::try_from(self.packets.frames.len()).unwrap_or(0);
        frame.sent = (next.saturating_sub(kept).max(1)..next)
            .filter_map(|sequence| {
                let sent = self.frame(sequence)?;
                let sequence = sequence.cast_signed();
                Some(SentMoves {
                    sequence,
                    sent_at: sent.senttime,
                    moves: vec![Move::of_sent(sequence, &sent.cmd)],
                })
            })
            .collect();
    }

    /// `CL_SetSolidEntities`: what a player runs into beside the map and the other players.
    fn solid_of(&self, sent: &SentEntity) -> Option<PhysEnt> {
        if sent.solid == SolidSize::NOT {
            return None;
        }
        let shape = if sent.solid == SolidSize::MODEL {
            let collision = self.prediction.collision.as_ref()?;
            let model = collision.model(f32::from(sent.model))?;
            if sent.model == 0 || f32::from(sent.model).to_bits() == WORLD_MODEL.to_bits() {
                return None;
            }
            Shape::Brush(*model)
        } else {
            Shape::Box(sent.solid.bounds())
        };
        Some(PhysEnt {
            origin: sent.origin,
            shape,
            info: 0,
        })
    }
}

impl Client {
    /// The players of FTEQW's latest message, as the frame that came with it has them, and what the
    /// other entities stop.
    pub(in crate::client) fn hear_players<'e>(
        &mut self,
        sent: impl Iterator<Item = &'e SentEntity>,
    ) {
        let weapon_frame = self.player.stats[super::stat::WEAPONFRAME];
        let Some(qw) = (match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }) else {
            return;
        };
        let message = qw.packets.parsecount;
        let heard = qw.packets.parsecounttime;
        let mut players = Vec::new();
        let mut solids = Vec::new();
        for sent in sent {
            let slot = sent.entity.index().checked_sub(1);
            match slot.filter(|slot| *slot < MAX_CLIENTS && sent.movetype != 0) {
                Some(slot) => {
                    let state = PlayerState {
                        messagenum: message,
                        weaponframe: weapon_frame,
                        ..PlayerState::of_sent(sent, heard)
                    };
                    players.push((slot, state));
                }
                None => solids.extend(qw.solid_of(sent)),
            }
        }
        qw.prediction.sent_solids = Some(solids);
        qw.packets.validsequence = message;
        let Some(frame) = qw.frame_mut(message) else {
            return;
        };
        for (slot, state) in players {
            if let Some(kept) = frame.playerstate.get_mut(slot) {
                *kept = state;
            }
        }
    }
}

/// `cl.gamespeed`: the server tells it as a percentage. One below a tenth is no speed at all.
fn game_speed(told: &[u8]) -> f32 {
    const WHOLE: f64 = 100.0;
    const SLOWEST: f32 = 0.1;
    let speed = double_to_float(f64::from(qs_sim::c_atof(told)) / WHOLE);
    if speed < SLOWEST { 1.0 } else { speed }
}

impl PlayerInfo {
    /// `CL_ProcessUserInfo`: shows `player` as this one.
    fn show(&self, player: &mut Player) {
        player.name = self.userinfo.value_for_key(b"name");
        player.userid = self.userid;
        player.ping = self.ping;
        player.lost = self.pl;
        player.part = match self.role() {
            Role::Player => Part::Playing,
            Role::Spectator => Part::Watching,
        };
    }
}

impl PlayerState {
    /// `CL_EntStateToPlayerState` and `CL_EntStateToPlayerCommand`: a player of a message that came
    /// at `heard`.
    fn of_sent(sent: &SentEntity, heard: f64) -> Self {
        const SECONDS: f64 = 0.001;
        let turned = sent.aim.map(|part| f32::from(part) * TURN_STEP);
        let holds_jump = sent.movetype & HOLDS_JUMP != 0;
        let is_dead = FALLS.contains(&(sent.movetype & WAYS));
        Self {
            state_time: heard - f64::from(sent.age) * SECONDS,
            command: MoveCmd {
                angles: turned,
                moves: sent.movement,
                msec: sent.age,
                ..MoveCmd::default()
            },
            onground: (sent.movetype & ON_GROUND != 0).then_some(0),
            oldbuttons: if holds_jump { JUMP } else { 0 },
            flags: if is_dead { PF_DEAD } else { 0 },
            origin: sent.origin,
            frame: i32::from(sent.frame),
            viewangles: turned,
            velocity: Vec3::from(sent.velocity.map(f32::from)) * VELOCITY_STEP,
            modelindex: usize::from(sent.model),
            skin: sent.skin.cast_signed(),
            effects: sent.effects.cast_signed(),
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests;

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_pred.c, CL_EntStateToPlayerState, CL_EntStateToPlayerCommand
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_ents.c, CL_SetSolidEntities

//! What the prediction of a QuakeWorld client takes from the entities of FTE's server, which has
//! the players among them (FTENET-9.7).

use qs_sim::protocol::fteqw::{EntityState, SolidSize};
use qs_sim::quakeworld_client::{MoveCmd, PhysEnt, Shape};
use qs_units::Vec3;

use super::entities::PlayerState;
use super::predict::WORLD_MODEL;
use super::{MAX_CLIENTS, PF_DEAD, QuakeWorld, Role};
use crate::client::fteqw::clock::Pace;
use crate::client::{Client, GameState, ParseError, stat};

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

    /// Where the client has predicted entity `number`, when that is its own player.
    pub(in crate::client) fn predicted_place(&self, number: usize) -> Option<Vec3> {
        (number == self.playernum.entity()).then_some(self.prediction.simorg)
    }

    /// `CL_SetSolidEntities`: what a player runs into beside the map and the other players.
    fn solid_of(&self, sent: &EntityState) -> Option<PhysEnt> {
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
    /// The players of FTE's latest message, as the frame that came with it has them, and what the
    /// other entities stop.
    pub(in crate::client) fn hear_players<'e>(
        &mut self,
        sent: impl Iterator<Item = &'e EntityState>,
    ) {
        let weapon_frame = self.player.stats[stat::WEAPONFRAME];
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

    /// `CL_EmitEntities` with the entities of FTE's server, which has linked the players among
    /// them: the view is where the player's own state has it.
    pub(super) fn view_own_player(&mut self) -> Result<(), ParseError> {
        let qw = self.qw_reading()?;
        let own = qw
            .frame(qw.connection.netchan.incoming())
            .and_then(|frame| frame.playerstate.get(qw.playernum.index()))
            .copied();
        qw.placed.slots = (1..=MAX_CLIENTS).collect();
        self.place_view(&own.unwrap_or_default());
        Ok(())
    }
}

impl PlayerState {
    /// `CL_EntStateToPlayerState` and `CL_EntStateToPlayerCommand`: a player of a message that came
    /// at `heard`.
    fn of_sent(sent: &EntityState, heard: f64) -> Self {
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

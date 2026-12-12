// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_pred.c, CL_PredictUsercmd, CL_PredictMove
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_ents.c, CL_SetSolidEntities, CL_SetUpPlayerPrediction, CL_SetSolidPlayers

//! QuakeWorld's prediction (`docs/spec/quakeworld.md`, QW-14.13 to QW-14.15): the client moves
//! its own player through the commands the server has not yet answered, and the other players
//! half the time since their last move, with the server's own player move.

use qc_vm::convert::{double_to_float, double_to_int};
use qs_sim::protocol::quakeworld::{MAX_CLIENTS, PF_DEAD};
use qs_sim::quakeworld_client::{
    CollisionError, Life, MoveCmd, PLAYER_MAXS, PLAYER_MINS, PhysEnt, PlayerMove, Role, Shape,
};

use super::{
    Client, ParseError, PlayerNum, PlayerState, PredictedPlayer, Presence, QuakeWorld, Stage,
    UPDATE_BACKUP_LIMIT, stat, too_old,
};
use crate::client::GameState;
use crate::view::AXES;

/// `if (u->msec > 50)`: a longer command is predicted as two halves (QW-14.14).
const MAX_SPLIT_MSEC: u8 = 50;
/// `cl_pushlatency.value*0.001`, milliseconds to seconds.
const PUSHLATENCY_SCALE: f64 = 0.001;
/// `if ( fabs(...) > 128)`: a player moved further than this between two frames teleported.
const TELEPORT_DISTANCE: f32 = 128.0;
/// `playertime = realtime - cls.latency + 0.02;`.
const PLAYER_LEAD: f64 = 0.02;
/// `msec = 500*(playertime - state->state_time);`: "only predict half the move to minimize
/// overruns".
const HALF_MOVE_MS: f64 = 500.0;
/// `if (msec > 255) msec = 255;`.
const MAX_PREDICT_MSEC: u8 = 255;

/// Whether `CL_SetUpPlayerPrediction` predicts the other players' moves, its `dopred`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PlayerPrediction {
    /// `CL_SetUpPlayerPrediction(false)`: each at its state's origin.
    Unmoved,
    /// `CL_SetUpPlayerPrediction(true)`: each moved half the time since its move.
    Moved,
}

impl QuakeWorld {
    /// `CL_SetSolidEntities` (QW-14.13): the world, physent 0, then each entity of the frame
    /// of `cl.parsecount` whose model has a hull 1, `hulls[1].firstclipnode`, at its origin.
    pub(super) fn set_solid_entities(&mut self) {
        self.physents = self.solid_entities();
    }

    /// [`Self::set_solid_entities`]' physents.
    fn solid_entities(&self) -> Vec<PhysEnt> {
        let mut physents = Vec::new();
        let Some(collision) = self.collision.as_ref() else {
            return physents;
        };
        let Some(world) = collision.model(WORLD_MODEL) else {
            return physents;
        };
        physents.push(PhysEnt {
            origin: [0.0; AXES],
            shape: Shape::Brush(*world),
            info: 0,
        });
        let Some(frame) = self.frame(self.parsecount) else {
            return physents;
        };
        for state in &frame.packet_entities {
            let Some(model) = model_index(state.modelindex).and_then(|m| collision.model(m)) else {
                continue;
            };
            if model.heads[1] != 0 {
                physents.push(PhysEnt {
                    origin: state.origin,
                    shape: Shape::Brush(*model),
                    info: 0,
                });
            }
        }
        physents
    }

    /// `CL_SetUpPlayerPrediction (dopred)` (QW-14.15): where each player of the latest packet
    /// is, for the players' boxes: the client's own player where its last command left it,
    /// `cl.frames[cls.netchan.outgoing_sequence&UPDATE_MASK].playerstate[cl.playernum].origin`,
    /// each other one at its state's origin, or with `dopred` and `cl_predict_players` or
    /// `cl_predict_players2` moved half the time since its move.
    ///
    /// # Errors
    ///
    /// A clipnode outside a hull, `Sys_Error`.
    pub(super) fn set_up_player_prediction(
        &mut self,
        dopred: PlayerPrediction,
        life: Life,
    ) -> Result<(), CollisionError> {
        let playertime = self.player_time();
        let parsecount = self.parsecount;
        let own = self
            .frame(self.netchan.outgoing())
            .and_then(|f| f.playerstate.get(self.playernum.index()))
            .map_or([0.0; AXES], |s| s.origin);
        let states = self
            .frame(parsecount)
            .map_or_default(|f| f.playerstate.clone());
        for (j, state) in states.iter().enumerate().take(MAX_CLIENTS) {
            let mut player = PredictedPlayer::default();
            // "not present this frame"
            if state.messagenum == parsecount && state.modelindex != 0 {
                player.active = Presence::Present;
                player.flags = state.flags;
                player.origin = if j == self.playernum.index() {
                    // "the local player is special, since he moves locally"
                    own
                } else {
                    match self.half_move(state, playertime) {
                        Some(command) if dopred == PlayerPrediction::Moved => {
                            // `state->command.msec = msec;`, kept in the frame.
                            if let Some(kept) = self
                                .frame_mut(parsecount)
                                .and_then(|f| f.playerstate.get_mut(j))
                            {
                                kept.command.msec = command.msec;
                            }
                            let physents = self.physents.clone();
                            self.predict_usercmd(state, command, (Role::Player, life), &physents)?
                                .origin
                        }
                        _ => state.origin,
                    }
                };
            }
            if let Some(slot) = self.predicted.get_mut(j) {
                *slot = player;
            }
        }
        Ok(())
    }

    /// `CL_SetSolidPlayers (playernum)` (QW-14.15): `pmove.physents` with, under
    /// `cl_solid_players`, a box of the player's size at each predicted player that is present
    /// and not dead, but `playernum`.
    pub(super) fn solid_players(&self, playernum: PlayerNum) -> Vec<PhysEnt> {
        let mut physents = self.physents.clone();
        if self.settings.solid_players == 0.0 {
            return physents;
        }
        for (j, player) in self.predicted.iter().enumerate() {
            if player.active == Presence::Absent
                || j == playernum.index()
                || player.flags & PF_DEAD != 0
            {
                continue;
            }
            physents.push(PhysEnt {
                origin: player.origin,
                shape: Shape::Box {
                    mins: PLAYER_MINS,
                    maxs: PLAYER_MAXS,
                },
                info: 0,
            });
        }
        physents
    }

    /// `playertime = realtime - cls.latency + 0.02;`, no later than `realtime`.
    pub(super) fn player_time(&self) -> f64 {
        (self.realtime - self.latency + PLAYER_LEAD).min(self.realtime)
    }

    /// A player's last command with `msec` half the time from its move to `playertime`, at
    /// most 255; `None` when that is not after its move or neither `cl_predict_players` nor
    /// `cl_predict_players2` is set, which leaves it at its state's origin.
    pub(super) fn half_move(&self, state: &PlayerState, playertime: f64) -> Option<MoveCmd> {
        // `msec = 500*(playertime - state->state_time);`, a double truncated to an int.
        let msec = double_to_int(HALF_MOVE_MS * (playertime - state.state_time));
        if msec <= 0
            || (self.settings.predict_players == 0.0 && self.settings.predict_players2 == 0.0)
        {
            return None;
        }
        Some(MoveCmd {
            msec: u8::try_from(msec).unwrap_or(MAX_PREDICT_MSEC),
            ..state.command
        })
    }

    /// `CL_PredictUsercmd (from, to, u, spectator)` (QW-14.14): `from` moved by `u` through
    /// `physents`, a command of more than 50 milliseconds as two halves; the move takes its
    /// angles from the command, and `pmove.dead` from the client's own health.
    ///
    /// # Errors
    ///
    /// A clipnode outside a hull, `Sys_Error`.
    pub(super) fn predict_usercmd(
        &mut self,
        from: &PlayerState,
        u: MoveCmd,
        (role, life): (Role, Life),
        physents: &[PhysEnt],
    ) -> Result<PlayerState, CollisionError> {
        // "split up very long moves"
        if u.msec > MAX_SPLIT_MSEC {
            let split = MoveCmd {
                msec: u.msec.checked_div(2).unwrap_or(0),
                ..u
            };
            let temp = self.predict_usercmd(from, split, (role, life), physents)?;
            return self.predict_usercmd(&temp, split, (role, life), physents);
        }
        let Some(collision) = self.collision.as_ref() else {
            return Ok(*from);
        };
        let Some(world) = collision.model(WORLD_MODEL).copied() else {
            return Ok(*from);
        };
        let mut pm = PlayerMove::new(collision, world, &self.pmove);
        pm.physents = physents.to_vec();
        pm.vars = self.movevars;
        pm.origin = from.origin;
        pm.angles = u.angles;
        pm.velocity = from.velocity;
        pm.oldbuttons = from.oldbuttons;
        pm.waterjumptime = from.waterjumptime;
        pm.life = life;
        pm.role = role;
        pm.cmd = u;
        pm.player_move()?;
        self.pmove = self.pmove.after(&pm);
        Ok(PlayerState {
            waterjumptime: pm.waterjumptime,
            oldbuttons: pm.cmd.buttons,
            origin: pm.origin,
            viewangles: pm.angles,
            velocity: pm.velocity,
            onground: pm.onground,
            weaponframe: from.weaponframe,
            ..PlayerState::default()
        })
    }
}

impl Client {
    /// `CL_PredictMove` (QW-14.14): the client's clock, `cl.time = realtime - cls.latency -
    /// cl_pushlatency.value*0.001;` no later than `realtime`, then, outside an intermission and
    /// with a valid frame not too far behind, the first frame after the signon the client's
    /// first active one, and its own player moved from the last frame the server answered
    /// through each command sent since until one sent after `cl.time`, its origin and velocity
    /// part way between the last two by `cl.time`, `cl.simorg` and `cl.simvel`; under
    /// `cl_nopred` the frame's, and at a teleport the last's.
    ///
    /// # Errors
    ///
    /// A clipnode outside a hull, `Sys_Error`.
    pub(super) fn predict_move(&mut self) -> Result<(), ParseError> {
        let life = self.life();
        let (paused, intermission) = (self.paused, self.intermission);
        let viewangles = self.viewangles;
        let Some(qw) = (match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }) else {
            return Ok(());
        };
        if paused {
            return Ok(());
        }
        // `if (cl_pushlatency.value > 0) Cvar_Set ("pushlatency", "0");`
        let pushlatency = f64::from(qw.settings.pushlatency.min(0.0));
        let time = (qw.realtime - qw.latency - pushlatency * PUSHLATENCY_SCALE).min(qw.realtime);
        self.time = double_to_float(time);
        if intermission != 0
            || qw.validsequence == 0
            || too_old(qw.netchan.outgoing(), qw.netchan.incoming())
        {
            return Ok(());
        }
        // "`VectorCopy (cl.viewangles, cl.simangles);`"
        qw.simangles = viewangles;
        let incoming = qw.netchan.incoming();
        let playernum = qw.playernum;
        let state_of = |qw: &QuakeWorld, sequence: u32| {
            qw.frame(sequence)
                .and_then(|f| f.playerstate.get(playernum.index()))
                .copied()
                .unwrap_or_default()
        };
        // "this is the last frame received from the server"
        let mut from = (incoming, state_of(qw, incoming));
        // "we can now render a frame": "first update is the final signon stage".
        if qw.stage == Stage::OnServer {
            qw.stage = Stage::Active;
        }
        if qw.settings.nopred != 0.0 {
            qw.simvel = from.1.velocity;
            qw.simorg = from.1.origin;
            return Ok(());
        }
        // "predict forward until cl.time <= to->senttime"
        let physents = qw.solid_players(playernum);
        let role = qw.role;
        let mut to = None;
        let mut i = 1;
        while i < UPDATE_BACKUP_LIMIT && incoming.wrapping_add(i) < qw.netchan.outgoing() {
            let sequence = incoming.wrapping_add(i);
            let cmd = qw.frame(sequence).map_or_default(|f| f.cmd);
            let moved = qw
                .predict_usercmd(&from.1, cmd, (role.into(), life), &physents)
                .map_err(|e| ParseError::predicted(&e))?;
            if let Some(state) = qw
                .frame_mut(sequence)
                .and_then(|f| f.playerstate.get_mut(playernum.index()))
            {
                *state = moved;
            }
            to = Some((sequence, moved));
            let senttime = qw.frame(sequence).map_or(0.0, |f| f.senttime);
            if senttime >= time {
                break;
            }
            from = (sequence, moved);
            i = i.saturating_add(1);
        }
        // "net hasn't deliver packets in a long time..."
        let Some(to) = to.filter(|_| i != UPDATE_BACKUP_LIMIT) else {
            return Ok(());
        };
        let senttime = |sequence: u32| qw.frame(sequence).map_or(0.0, |f| f.senttime);
        let (from_sent, to_sent) = (senttime(from.0), senttime(to.0));
        // "now interpolate some fraction of the final frame"
        #[expect(
            clippy::float_cmp,
            reason = "spec QW-14.14: two frames sent at exactly the same time are not lerped"
        )]
        let f = if to_sent == from_sent {
            0.0
        } else {
            ((time - from_sent) / (to_sent - from_sent)).clamp(0.0, 1.0)
        };
        let (from, to) = (from.1, to.1);
        if from
            .origin
            .iter()
            .zip(to.origin)
            .any(|(a, b)| (a - b).abs() > TELEPORT_DISTANCE)
        {
            // "teleported, so don't lerp"
            qw.simvel = to.velocity;
            qw.simorg = to.origin;
            return Ok(());
        }
        let f = double_to_float(f);
        for axis in 0..AXES {
            let (Some(o), Some(v)) = (qw.simorg.get_mut(axis), qw.simvel.get_mut(axis)) else {
                break;
            };
            let (Some(fo), Some(to_o)) = (from.origin.get(axis), to.origin.get(axis)) else {
                break;
            };
            let (Some(fv), Some(to_v)) = (from.velocity.get(axis), to.velocity.get(axis)) else {
                break;
            };
            *o = fo + f * (to_o - fo);
            *v = fv + f * (to_v - fv);
        }
        Ok(())
    }

    /// `pmove.dead = cl.stats[STAT_HEALTH] <= 0;`.
    pub(super) fn life(&self) -> Life {
        if self.stats[stat::HEALTH] <= 0 {
            Life::Dead
        } else {
            Life::Alive
        }
    }
}

/// `cl.model_precache[1]`, the world, `cl.worldmodel`, as a model index of the collision.
pub(super) const WORLD_MODEL: f32 = 1.0;

/// A packet entity's model index as the collision's, `None` for none.
fn model_index(modelindex: usize) -> Option<f32> {
    if modelindex == 0 {
        return None;
    }
    u16::try_from(modelindex).ok().map(f32::from)
}

impl ParseError {
    /// The prediction's `Sys_Error`: a walk reached a clipnode outside its hull.
    fn predicted(error: &CollisionError) -> Self {
        Self::Predict(error.to_string())
    }
}

impl From<super::Role> for Role {
    fn from(role: super::Role) -> Self {
        match role {
            super::Role::Player => Self::Player,
            super::Role::Spectator => Self::Spectator,
        }
    }
}

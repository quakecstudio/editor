// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_pred.c, CL_PredictUsercmd, CL_PredictMove
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_ents.c, CL_SetSolidEntities, CL_SetUpPlayerPrediction, CL_SetSolidPlayers
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_main.c, CL_CheckServerInfo

//! QuakeWorld's prediction (`docs/spec/quakeworld.md`, QW-14.13 to QW-14.15): the client moves
//! its own player through the commands the server has not yet answered, and the other players
//! half the time since their last move, with the server's own player move.

use qc_builtins::math::q_atof;
use qc_vm::convert::{double_to_float, double_to_int, int_to_float};
use qs_sim::protocol::quakeworld::{MAX_CLIENTS, PF_DEAD};
use qs_sim::quakeworld_client::{
    Collision, CollisionError, Kind, MoveCmd, MoveRules, MoveSettings, MoveVars, PLAYER_MAXS,
    PLAYER_MINS, PhysEnt, PhysEnts, PlayerMove, PmoveGlobals, Role, Shape,
};
use qs_units::{Axis, Bounds, Vec3};

use super::{
    Client, ParseError, PlayerNum, PredictedPlayer, Presence, QuakeWorld, Stage,
    UPDATE_BACKUP_LIMIT, stat, too_old,
};
use crate::client::GameState;
use crate::client::quakeworld::entities::PlayerState;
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

/// What the prediction works from and what it found, `cl.sim*` and `pmove`.
#[derive(Clone, Debug)]
pub(super) struct Prediction {
    /// `cl.simorg`, the predicted origin.
    pub(super) simorg: Vec3,
    /// `cl.simvel`.
    pub(super) simvel: Vec3,
    /// `cl.simangles`: `cl.viewangles` as the prediction found them, or the intermission's.
    pub(super) simangles: [f32; 3],
    /// What `pmove.c`'s globals keep from one move to the next.
    pub(super) pmove: PmoveGlobals,
    /// `pmove.physents` as `CL_SetSolidEntities` left them, the world first.
    pub(super) physents: Vec<PhysEnt>,
    /// What the entities of FTE's server stop, which take the place of the packet's.
    pub(super) sent_solids: Option<Vec<PhysEnt>>,
    /// `predicted_players`.
    pub(super) predicted: Vec<PredictedPlayer>,
    /// The hulls of the level's brush models, `cl.model_precache[...]->hulls`, the host's to
    /// give.
    pub(super) collision: Option<Collision>,
    /// `movevars` from the serverdata, `svc_maxspeed` and `svc_entgravity`, which the
    /// prediction reads.
    pub(super) movevars: MoveVars,
}

impl Default for Prediction {
    fn default() -> Self {
        Self {
            simorg: Vec3::from([0.0; AXES]),
            simvel: Vec3::from([0.0; AXES]),
            simangles: [0.0; AXES],
            pmove: PmoveGlobals::default(),
            physents: Vec::new(),
            sent_solids: None,
            predicted: vec![PredictedPlayer::default(); MAX_CLIENTS],
            collision: None,
            movevars: MoveVars::default(),
        }
    }
}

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
        self.prediction.physents = self.solid_entities();
    }

    /// [`Self::set_solid_entities`]' physents.
    fn solid_entities(&self) -> Vec<PhysEnt> {
        let mut physents = Vec::new();
        let Some(collision) = self.prediction.collision.as_ref() else {
            return physents;
        };
        let Some(world) = collision.model(WORLD_MODEL) else {
            return physents;
        };
        physents.push(PhysEnt {
            origin: Vec3::from([0.0; AXES]),
            shape: Shape::Brush(*world),
            info: 0,
        });
        if let Some(sent) = &self.prediction.sent_solids {
            physents.extend_from_slice(sent);
            return physents;
        }
        let Some(frame) = self.frame(self.packets.parsecount) else {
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
        kind: Kind,
    ) -> Result<(), CollisionError> {
        let playertime = self.player_time();
        let parsecount = self.packets.parsecount;
        let own = self
            .frame(self.connection.netchan.outgoing())
            .and_then(|f| f.playerstate.get(self.playernum.index()))
            .map_or(Vec3::ZERO, |s| s.origin);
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
                            let physents = self.prediction.physents.clone();
                            self.predict_usercmd(state, command, kind, &physents)?
                                .origin
                        }
                        _ => state.origin,
                    }
                };
            }
            if let Some(slot) = self.prediction.predicted.get_mut(j) {
                *slot = player;
            }
        }
        Ok(())
    }

    /// `CL_SetSolidPlayers (playernum)` (QW-14.15): `pmove.physents` with, under
    /// `cl_solid_players`, a box of the player's size at each predicted player that is present
    /// and not dead, but `playernum`.
    pub(super) fn solid_players(&self, playernum: PlayerNum) -> Vec<PhysEnt> {
        let mut physents = self.prediction.physents.clone();
        if self.settings.solid_players == 0.0 {
            return physents;
        }
        for (j, player) in self.prediction.predicted.iter().enumerate() {
            if player.active == Presence::Absent
                || j == playernum.index()
                || player.flags & PF_DEAD != 0
            {
                continue;
            }
            physents.push(PhysEnt {
                origin: player.origin,
                shape: Shape::Box(Bounds::new(PLAYER_MINS, PLAYER_MAXS)),
                info: 0,
            });
        }
        physents
    }

    /// `playertime = realtime - cls.latency + 0.02;`, no later than `realtime`.
    pub(super) fn player_time(&self) -> f64 {
        (self.connection.realtime - self.connection.latency + PLAYER_LEAD)
            .min(self.connection.realtime)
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
        kind: Kind,
        physents: &[PhysEnt],
    ) -> Result<PlayerState, CollisionError> {
        // "split up very long moves"
        if u.msec > MAX_SPLIT_MSEC {
            let split = MoveCmd {
                msec: u.msec.checked_div(2).unwrap_or(0),
                ..u
            };
            let temp = self.predict_usercmd(from, split, kind, physents)?;
            return self.predict_usercmd(&temp, split, kind, physents);
        }
        let Some(collision) = self.prediction.collision.as_ref() else {
            return Ok(*from);
        };
        let Some(world) = collision.model(WORLD_MODEL).copied() else {
            return Ok(*from);
        };
        let mut around = PhysEnts::new(collision, world);
        around.list = physents.to_vec();
        let mut pm = PlayerMove::new(around, &self.prediction.pmove);
        pm.vars = self.prediction.movevars;
        pm.origin = from.origin;
        pm.angles = u.angles;
        pm.velocity = from.velocity;
        pm.oldbuttons = from.oldbuttons;
        pm.waterjumptime = from.waterjumptime;
        pm.kind = kind;
        pm.cmd = u;
        pm.player_move()?;
        self.prediction.pmove = self.prediction.pmove.after(&pm);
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
    /// `CL_CheckServerInfo`: the player's move of FTE's server, whose settings are keys of the
    /// server's info string (PRULE-2.27). Another server's players move as QuakeWorld's do.
    pub(super) fn read_move_settings(&mut self) {
        if self.fteqw.is_none() {
            return;
        }
        let Some(qw) = self.qw_mut() else {
            return;
        };
        let read = |name: &str| {
            let text = qw.serverinfo.value_for_key(name.as_bytes());
            (!text.is_empty()).then(|| q_atof(&String::from_utf8_lossy(&text)))
        };
        let settings = MoveSettings::of_level(read).with(read);
        qw.prediction.movevars.rules = MoveRules::Fteqw;
        qw.prediction.movevars.settings = settings;
    }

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
        let health = self.health();
        let (paused, intermission) = (self.level.paused, self.level.intermission);
        let viewangles = self.player.viewangles;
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
        let time =
            (qw.connection.realtime - qw.connection.latency - pushlatency * PUSHLATENCY_SCALE)
                .min(qw.connection.realtime);
        self.clock.time = double_to_float(time);
        if intermission != 0
            || qw.packets.validsequence == 0
            || too_old(
                qw.connection.netchan.outgoing(),
                qw.connection.netchan.incoming(),
            )
        {
            return Ok(());
        }
        // "`VectorCopy (cl.viewangles, cl.simangles);`"
        qw.prediction.simangles = viewangles;
        let incoming = qw.connection.netchan.incoming();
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
        if qw.connection.stage == Stage::OnServer {
            qw.connection.stage = Stage::Active;
        }
        if qw.settings.nopred != 0.0 {
            qw.prediction.simvel = from.1.velocity;
            qw.prediction.simorg = from.1.origin;
            return Ok(());
        }
        // "predict forward until cl.time <= to->senttime"
        let physents = qw.solid_players(playernum);
        let kind = Kind::quake_worlds(qw.role.into(), health);
        let mut to = None;
        let mut i = 1;
        while i < UPDATE_BACKUP_LIMIT && incoming.wrapping_add(i) < qw.connection.netchan.outgoing()
        {
            let sequence = incoming.wrapping_add(i);
            let cmd = qw.frame(sequence).map_or_default(|f| f.cmd);
            let moved = qw
                .predict_usercmd(&from.1, cmd, kind, &physents)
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
        let jump = from.origin - to.origin;
        if Axis::ALL
            .into_iter()
            .any(|axis| jump[axis].abs() > TELEPORT_DISTANCE)
        {
            // "teleported, so don't lerp"
            qw.prediction.simvel = to.velocity;
            qw.prediction.simorg = to.origin;
            return Ok(());
        }
        let f = double_to_float(f);
        qw.prediction.simorg = from.origin.scaled_add(f, to.origin - from.origin);
        qw.prediction.simvel = from.velocity.scaled_add(f, to.velocity - from.velocity);
        Ok(())
    }

    /// `cl.stats[STAT_HEALTH]`, which tells whether `pmove.dead` is set.
    fn health(&self) -> f32 {
        int_to_float(self.player.stats[stat::HEALTH])
    }

    /// How another player is predicted to move: as dead as the client's own.
    pub(super) fn others_kind(&self) -> Kind {
        Kind::quake_worlds(Role::Player, self.health())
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

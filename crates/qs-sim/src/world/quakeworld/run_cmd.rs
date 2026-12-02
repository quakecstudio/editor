// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_user.c, SV_ExecuteClientMessage, SV_PreRunCmd, SV_RunCmd, SV_PostRunCmd, AddLinksToPmove, V_CalcRoll
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_send.c, SV_UpdateToReliableMessages
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/common.c, MSG_WriteAngle16, MSG_ReadAngle16

//! A QuakeWorld client's move (`docs/spec/quakeworld.md`, QW-11): the command its packet
//! carries, run on its player at once with the player's thinks around it, `PlayerMove` between.

use std::collections::BTreeSet;

use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, double_to_int, float_to_int, int_to_float};

use crate::builtins::{FL_ONGROUND, SimCall};
use crate::client::{UserCmd, angle_vectors};
use crate::clients::{ClientId, Role};
use crate::collision::{CollisionError, Host, Solid};
use crate::pmove::{
    Life, MAX_PHYSENTS, MoveCmd, MoveVars, PLAYER_MINS, PhysEnt, PhysentBoxes, PlayerMove, Shape,
};
use crate::settings::Setting;

/// `if (cmd.msec > 50)`: a longer command runs as two halves (QW-11.2).
const MSEC_CHOP: u8 = 50;
/// `if (host_frametime > 0.1)`, the longest a command moves (QW-11.2).
const MAX_FRAMETIME: f64 = 0.1;
/// `ucmd->msec * 0.001`, a millisecond in seconds (QW-11.2).
const MSEC: f64 = 0.001;
/// `pmove_mins[i] = pmove.origin[i] - 256;`, how far around the player its move looks for
/// entities (QW-11.3).
const PMOVE_REACH: f32 = 256.0;
/// `-sv_player->v.v_angle[PITCH]/3`, the share of the view's pitch the body shows (QW-11.2).
const PITCH_SHARE: f32 = 3.0;
/// `V_CalcRoll (...)*4`, the server's lean on the client's roll (QW-11.2).
const ROLL_SCALE: f32 = 4.0;
/// The oracle's client's `if (++cl->movemessages > 2)`: its first two moves of a level are
/// empty (QW-11.1).
const EMPTY_MOVES: u32 = 2;
/// Host_Frame's `if (host_frametime > 0.2)`, the longest frame the client's command measures
/// (QW-11.1).
const CLIENT_MAX_FRAMETIME: f64 = 0.2;
/// `ms = host_frametime * 1000;`, a second in milliseconds (QW-11.1).
const MS_PER_SECOND: f64 = 1000.0;
/// The units of a 16-bit angle and of a byte's, `65536` and `360` (QW-11.1).
const ANGLE16_STEPS: f64 = 65536.0;
const DEGREES: f64 = 360.0;
/// The same in float, as `MSG_WriteAngle16`'s `f*65536/360` works in it.
const ANGLE16_STEPS_F32: f32 = 65536.0;
const DEGREES_F32: f32 = 360.0;
/// `& 65535`: an angle's 16 bits.
const ANGLE16_MASK: i32 = 0xffff;
/// `MakeChar`: a move kept to 4-unit steps of at most 127 (QW-11.1).
const MOVE_STEP_MASK: i32 = !3;
const MOVE_LIMIT: i32 = 127 * 4;

impl MoveCmd {
    /// `CL_SendCmd` and the server's `MSG_ReadDeltaUsercmd` (QW-11.1): the command the oracle's
    /// client sends for `cmd`, as the server reads it. Its angles go through 16 bits twice, as
    /// `CL_FinishMove` keeps them and `MSG_WriteAngle16` sends them; its moves to `MakeChar`'s
    /// steps; `msec` the client's frame in whole milliseconds. An empty command until the
    /// client's third move of the level; from then on the impulse is sent once, `cl->move.impulse
    /// = 0;`.
    pub(crate) fn sent(cmd: &mut UserCmd, frametime: f64, moves: u32) -> Self {
        if moves <= EMPTY_MOVES {
            return Self::default();
        }
        let impulse = core::mem::take(&mut cmd.impulse);
        let frametime = frametime.min(CLIENT_MAX_FRAMETIME);
        let msec = u8::try_from(double_to_int(frametime * MS_PER_SECOND)).unwrap_or(0);
        Self {
            msec,
            angles: cmd.angles.map(|a| {
                let steps = double_to_int(f64::from(a) * ANGLE16_STEPS / DEGREES) & ANGLE16_MASK;
                let kept = double_to_float(f64::from(steps) * (DEGREES / ANGLE16_STEPS));
                // MSG_WriteAngle16 in float, MSG_ReadAngle16's short times 360.0/65536.
                let sent = float_to_int(kept * ANGLE16_STEPS_F32 / DEGREES_F32) & ANGLE16_MASK;
                let [low, high, ..] = sent.to_le_bytes();
                let short = i16::from_le_bytes([low, high]);
                double_to_float(f64::from(short) * (DEGREES / ANGLE16_STEPS))
            }),
            moves: [cmd.forward, cmd.side, cmd.up].map(|m| {
                let m = (float_to_int(m) & MOVE_STEP_MASK).clamp(-MOVE_LIMIT, MOVE_LIMIT);
                i16::try_from(m).unwrap_or(0)
            }),
            buttons: cmd.buttons,
            impulse,
        }
    }
}

impl SimCall<'_, '_, '_> {
    /// `SV_ExecuteClientMessage`'s `clc_move` (QW-11.1): for a spawned client, unless the
    /// server is paused, `SV_PreRunCmd`, the command and `SV_PostRunCmd`. The loopback loses
    /// no packet, so `net_drop` is 0 and only the newest of the three commands runs.
    pub(crate) fn client_move(&mut self, id: ClientId, cmd: MoveCmd) -> Result<(), RunError> {
        let Some(slot) = self.sim.messages.clients.get(id) else {
            return Ok(());
        };
        if !slot.spawned || self.sim.paused {
            return Ok(());
        }
        let role = slot.quakeworld.role;
        // SV_PreRunCmd: `memset(playertouch, 0, sizeof(playertouch));`.
        let mut touched = BTreeSet::new();
        self.run_cmd(id, role, cmd, &mut touched)?;
        self.post_run_cmd(id, role)
    }

    /// `SV_RunCmd` (QW-11.2): the command's view, buttons and impulse on the player, its lean,
    /// `PlayerPreThink` and the player's think for a player, the move, then the player linked
    /// and what it touched touched, each edict once a packet.
    fn run_cmd(
        &mut self,
        id: ClientId,
        role: Role,
        cmd: MoveCmd,
        touched: &mut BTreeSet<usize>,
    ) -> Result<(), RunError> {
        // "chop up very long commands"
        if cmd.msec > MSEC_CHOP {
            let msec = cmd.msec >> 1;
            self.run_cmd(id, role, MoveCmd { msec, ..cmd }, touched)?;
            return self.run_cmd(
                id,
                role,
                MoveCmd {
                    msec,
                    impulse: 0,
                    ..cmd
                },
                touched,
            );
        }
        let player = id.edict();
        let fixed = self.float(player, "fixangle") != 0.0;
        if !fixed {
            self.set_vector(player, "v_angle", cmd.angles);
        }
        self.set_float(player, "button0", f32::from(cmd.buttons & 1));
        self.set_float(player, "button2", f32::from((cmd.buttons & 2) >> 1));
        if cmd.impulse != 0 {
            self.set_float(player, "impulse", f32::from(cmd.impulse));
        }
        // "show 1/3 the pitch angle and all the roll angle"
        if self.float(player, "health") > 0.0 {
            let mut angles = self.vector(player, "angles");
            if !fixed {
                let v_angle = self.vector(player, "v_angle");
                angles[0] = -v_angle[0] / PITCH_SHARE;
                angles[1] = v_angle[1];
            }
            angles[2] = self.calc_roll(angles, self.vector(player, "velocity")) * ROLL_SCALE;
            self.set_vector(player, "angles", angles);
        }
        let frametime = (f64::from(cmd.msec) * MSEC).min(MAX_FRAMETIME);
        if role == Role::Player {
            self.set_global("frametime", Slot::from_f32(double_to_float(frametime)));
            self.set_time(self.clock());
            let value = self.value_of(player);
            self.set_global("self", Slot::from_i32(value));
            let prethink = self.global("PlayerPreThink").as_i32();
            self.run(prethink)?;
            self.run_think(player, frametime)?;
        }
        let result = self.player_move(id, role, cmd)?;
        self.sim.quakeworld.physent_boxes = result.physent_boxes;
        self.apply_move(id, role, &result, touched)
    }

    /// The player's move from its edict and its client (QW-11.3): its box's centre at the
    /// player hull's, the level's movement settings with the client's gravity and top speed,
    /// and the solid entities within 256 units of it, by `AddLinksToPmove`.
    fn player_move(&self, id: ClientId, role: Role, cmd: MoveCmd) -> Result<Moved, RunError> {
        let player = id.edict();
        let client = self
            .sim
            .messages
            .clients
            .get(id)
            .map_or_default(|slot| slot.quakeworld);
        let collision = &self.sim.collision;
        let world = collision
            .model(1.0)
            .copied()
            .ok_or_else(|| self.error(CollisionError::PushWithoutBsp))?;
        let mut pm = PlayerMove::new(collision, world);
        let (origin, mins) = (self.vector(player, "origin"), self.vector(player, "mins"));
        for ((o, m), (at, p)) in pm
            .origin
            .iter_mut()
            .zip(mins)
            .zip(origin.into_iter().zip(PLAYER_MINS))
        {
            *o = at + (m - p);
        }
        pm.velocity = self.vector(player, "velocity");
        pm.angles = self.vector(player, "v_angle");
        pm.role = role;
        pm.waterjumptime = self.float(player, "teleport_time");
        pm.cmd = cmd;
        pm.life = if self.float(player, "health") <= 0.0 {
            Life::Dead
        } else {
            Life::Alive
        };
        pm.oldbuttons = client.oldbuttons;
        pm.vars = MoveVars {
            entgravity: client.entgravity,
            maxspeed: client.maxspeed,
            ..self.sim.quakeworld.movevars
        };
        let reach = (
            pm.origin.map(|o| o - PMOVE_REACH),
            pm.origin.map(|o| o + PMOVE_REACH),
        );
        self.add_links_to_pmove(0, player, reach, &mut pm.physents)
            .map_err(|e| self.error(e))?;
        pm.player_move().map_err(|e| self.error(e))?;
        Ok(Moved {
            physent_boxes: self.sim.quakeworld.physent_boxes.after(&pm.physents),
            origin: pm.origin,
            velocity: pm.velocity,
            angles: pm.angles,
            oldbuttons: pm.oldbuttons,
            waterjumptime: pm.waterjumptime,
            waterlevel: pm.waterlevel,
            watertype: pm.watertype,
            ground: pm
                .onground
                .and_then(|n| pm.physents.get(n))
                .map(|pe| pe.info),
            touched: pm
                .touches
                .iter()
                .filter_map(|&n| pm.physents.get(n))
                .map(|pe| pe.info)
                .collect(),
        })
    }

    /// `AddLinksToPmove` (QW-11.3): the solid entities linked in area node `node` and below
    /// whose bounds meet `(mins, maxs)`, but the player and what it owns, as physents, up to
    /// [`MAX_PHYSENTS`].
    fn add_links_to_pmove(
        &self,
        node: usize,
        player: usize,
        (mins, maxs): ([f32; 3], [f32; 3]),
        physents: &mut Vec<PhysEnt>,
    ) -> Result<(), CollisionError> {
        let area = self.sim.collision.area();
        for &check in area.listed(node, false) {
            let Some(body) = self.body(check) else {
                continue;
            };
            // "player's own missile"
            if body.owner == Some(player) {
                continue;
            }
            if !matches!(body.solid, Solid::Bsp | Solid::BBox | Solid::SlideBox) || check == player
            {
                continue;
            }
            let apart = body
                .absmin
                .iter()
                .zip(body.absmax)
                .zip(mins.iter().zip(maxs))
                .any(|((&low, high), (&min, max))| low > max || high < min);
            if apart {
                continue;
            }
            if physents.len() == MAX_PHYSENTS {
                return Ok(());
            }
            let shape = if body.solid == Solid::Bsp {
                match self.sim.collision.model(body.modelindex) {
                    Some(&model) => Shape::Brush(model),
                    None => self.sim.quakeworld.physent_boxes.shape(physents.len()),
                }
            } else {
                Shape::Box {
                    mins: body.mins,
                    maxs: body.maxs,
                }
            };
            physents.push(PhysEnt {
                origin: body.origin,
                shape,
                info: check,
            });
        }
        // "recurse down both sides"
        if let Some((axis, dist, [front, back])) = area.split(node) {
            if maxs.get(axis).is_some_and(|&m| m > dist) {
                self.add_links_to_pmove(front, player, (mins, maxs), physents)?;
            }
            if mins.get(axis).is_some_and(|&m| m < dist) {
                self.add_links_to_pmove(back, player, (mins, maxs), physents)?;
            }
        }
        Ok(())
    }

    /// The end of `SV_RunCmd` (QW-11.2): the move's results on the player and its client, then
    /// for a player the link that touches triggers, and each edict it touched whose `touch` is
    /// set run with `self` that edict and `other` the player, once a packet.
    fn apply_move(
        &mut self,
        id: ClientId,
        role: Role,
        moved: &Moved,
        touched: &mut BTreeSet<usize>,
    ) -> Result<(), RunError> {
        let player = id.edict();
        if let Some(slot) = self.sim.messages.clients.get_mut(id) {
            slot.quakeworld.oldbuttons = moved.oldbuttons;
        }
        self.set_float(player, "teleport_time", moved.waterjumptime);
        self.set_float(player, "waterlevel", f32::from(moved.waterlevel));
        self.set_float(player, "watertype", int_to_float(moved.watertype));
        let flags = float_to_int(self.float(player, "flags"));
        if let Some(ground) = moved.ground {
            self.set_float(player, "flags", int_to_float(flags | FL_ONGROUND));
            self.set_entity(player, "groundentity", ground);
        } else {
            self.set_float(player, "flags", int_to_float(flags & !FL_ONGROUND));
        }
        let mins = self.vector(player, "mins");
        let mut origin = moved.origin;
        for ((o, m), p) in origin.iter_mut().zip(mins).zip(PLAYER_MINS) {
            *o -= m - p;
        }
        self.set_vector(player, "origin", origin);
        self.set_vector(player, "velocity", moved.velocity);
        self.set_vector(player, "v_angle", moved.angles);
        if role == Role::Spectator {
            return Ok(());
        }
        // "link into place and touch triggers"
        self.link(player, true)?;
        // "touch other objects"
        for &n in &moved.touched {
            let touch = self.function(n, "touch");
            if touch == 0 || touched.contains(&n) {
                continue;
            }
            let (value, other) = (self.value_of(n), self.value_of(player));
            self.set_global("self", Slot::from_i32(value));
            self.set_global("other", Slot::from_i32(other));
            self.run(touch)?;
            touched.insert(n);
        }
        Ok(())
    }

    /// `SV_PostRunCmd` (QW-11.4): a player's `PlayerPostThink` and the missile it made; a
    /// spectator's `SpectatorThink` when the progs has one.
    fn post_run_cmd(&mut self, id: ClientId, role: Role) -> Result<(), RunError> {
        let think = match role {
            Role::Player => self.global("PlayerPostThink").as_i32(),
            Role::Spectator => match self.function_named(b"SpectatorThink") {
                0 => return Ok(()),
                think => think,
            },
        };
        self.set_time(self.clock());
        let value = self.value_of(id.edict());
        self.set_global("self", Slot::from_i32(value));
        self.run(think)?;
        if role == Role::Player {
            self.run_newmis(0.0)?;
        }
        Ok(())
    }

    /// QuakeWorld's server's `V_CalcRoll` (QW-11.2): the lean of a sideways speed, up to
    /// `cl_rollangle` at `cl_rollspeed`, toward the side moved.
    fn calc_roll(&self, angles: [f32; 3], velocity: [f32; 3]) -> f32 {
        let (_, right, _) = angle_vectors(angles);
        let side = velocity[0] * right[0] + velocity[1] * right[1] + velocity[2] * right[2];
        let sign = if side < 0.0 { -1.0 } else { 1.0 };
        let side = side.abs();
        let value = self.setting(Setting::RollAngle);
        let speed = self.setting(Setting::RollSpeed);
        let lean = if side < speed {
            side * value / speed
        } else {
            value
        };
        lean * sign
    }

    /// `SV_UpdateToReliableMessages`' `maxspeed/entgravity changes` (QW-11.4): each spawned
    /// client's move takes its edict's `gravity` and `maxspeed` when the progs has the fields.
    pub(crate) fn update_move_limits(&mut self, id: ClientId) {
        let player = id.edict();
        let gravity = self.progs_field(player, "gravity").map(Slot::as_f32);
        let maxspeed = self.progs_field(player, "maxspeed").map(Slot::as_f32);
        let Some(slot) = self.sim.messages.clients.get_mut(id) else {
            return;
        };
        if !slot.spawned {
            return;
        }
        if let Some(gravity) = gravity {
            slot.quakeworld.entgravity = gravity;
        }
        if let Some(maxspeed) = maxspeed {
            slot.quakeworld.maxspeed = maxspeed;
        }
    }
}

/// What a player's move left, read back onto its edict and client.
struct Moved {
    origin: [f32; 3],
    velocity: [f32; 3],
    angles: [f32; 3],
    oldbuttons: u8,
    waterjumptime: f32,
    waterlevel: u8,
    watertype: i32,
    /// The edict stood on.
    ground: Option<usize>,
    /// The edicts touched, in order.
    touched: Vec<usize>,
    /// The bounds the move's physents leave behind.
    physent_boxes: PhysentBoxes,
}

#[cfg(test)]
mod tests;

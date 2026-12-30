// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_user.c, SV_ExecuteClientMessage, SV_PreRunCmd, SV_RunCmd, SV_PostRunCmd, AddLinksToPmove, V_CalcRoll
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_send.c, SV_UpdateToReliableMessages
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/cl_input.c, CL_FinishMove, MakeChar

//! A QuakeWorld client's move (`docs/spec/quakeworld.md`, QW-11): the command its packet
//! carries, run on its player at once with the player's thinks around it, `PlayerMove` between.

use std::collections::BTreeSet;

use qc_builtins::EngineProfile;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, double_to_int, float_to_int, int_to_float};
use qs_units::{Axis, Bounds, Vec3};

use crate::clients::{ClientId, Lifecycle, Role};
use crate::collision::{CollisionError, Host, Solid};
use crate::player::UserCmd;
use crate::pmove::{
    Life, MAX_PHYSENTS, MoveCmd, MoveVars, PLAYER_MINS, PhysEnt, PlayerMove, PmoveGlobals, Shape,
};
use crate::server::{FL_ONGROUND, ServerCall};

use super::move_message::ClientMove;

/// `if (cmd.msec > 50)`: a longer command runs as two halves (QW-11.2).
const MSEC_CHOP: u8 = 50;
/// `if (net_drop < 20)`: the most packets lost whose commands are run again.
const MAX_CATCH_UP: u32 = 20;
/// `while (net_drop > 2)`: the lost packets the oldest and older commands stand for.
const LOST_COMMANDS: u32 = 2;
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
/// `& 65535`: an angle's 16 bits.
const ANGLE16_MASK: i32 = 0xffff;
/// `MakeChar`: a move kept to 4-unit steps of at most 127 (QW-11.1).
const MOVE_STEP_MASK: i32 = !3;
const MOVE_LIMIT: i32 = 127 * 4;

impl MoveCmd {
    /// How long it lasts, in seconds.
    pub(crate) fn lasts(&self) -> f32 {
        double_to_float(f64::from(self.msec) * MSEC)
    }

    /// `CL_FinishMove` (QW-11.1): the command the oracle's client sends for `cmd`. Its angles
    /// are kept to 16-bit steps, `cmd->angles[i] = ((int)(cmd->angles[i]*65536.0/360)&65535) *
    /// (360.0/65536.0);`, and `MSG_WriteAngle16` sends them again (QW-11.5); its moves go to
    /// `MakeChar`'s steps; `msec` the client's frame in whole milliseconds. An empty command until the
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
                double_to_float(f64::from(steps) * (DEGREES / ANGLE16_STEPS))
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

impl ServerCall<'_, '_, '_> {
    /// `SV_ExecuteClientMessage`'s `clc_move` (QW-11.1): for a spawned client, unless the
    /// server is paused, `SV_PreRunCmd`, then for fewer than 20 packets lost before this one,
    /// `lastcmd` for each lost past two and the oldest and older of `cmds` for the two lost
    /// before it, then the newest, then `SV_PostRunCmd`.
    pub(crate) fn client_move(
        &mut self,
        id: ClientId,
        cmds: [MoveCmd; 3],
        net_drop: u32,
    ) -> Result<(), RunError> {
        let Some(slot) = self.server.clients.get(id) else {
            return Ok(());
        };
        let Some(state) = (match slot.lifecycle() {
            Lifecycle::QuakeWorld(client) => Some(&**client),
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
        }) else {
            return Ok(());
        };
        if !state.connection.is_spawned() || self.server.paused {
            return Ok(());
        }
        let role = state.role;
        let lastcmd = state.lastcmd;
        let [oldest, oldcmd, newcmd] = cmds;
        match self.profile() {
            EngineProfile::Id | EngineProfile::VkQuake => {}
            EngineProfile::Fteqw => return self.client_move_fteqw(id, cmds, net_drop),
        }
        // SV_PreRunCmd: `memset(playertouch, 0, sizeof(playertouch));`.
        let mut touched = BTreeSet::new();
        if net_drop < MAX_CATCH_UP {
            for _ in LOST_COMMANDS..net_drop {
                self.run_cmd(id, role, lastcmd, &mut touched)?;
            }
            if net_drop > 1 {
                self.run_cmd(id, role, oldest, &mut touched)?;
            }
            if net_drop > 0 {
                self.run_cmd(id, role, oldcmd, &mut touched)?;
            }
        }
        self.run_cmd(id, role, newcmd, &mut touched)?;
        self.post_run_cmd(id, role)
    }

    /// The same under FTEQW, whose commands last as long as it is since the last (FTEBI-21.40). A
    /// lost packet's impulse is not lost.
    fn client_move_fteqw(
        &mut self,
        id: ClientId,
        cmds: [MoveCmd; 3],
        net_drop: u32,
    ) -> Result<(), RunError> {
        let [oldest, oldcmd, newcmd] = cmds;
        // The first packets of a client have no command yet.
        if newcmd == MoveCmd::default() {
            return Ok(());
        }
        let lost = match net_drop {
            0 => [0, 0],
            1 => [0, oldcmd.impulse],
            _ => [oldest.impulse, oldcmd.impulse],
        };
        let [forward, side, up] = newcmd.moves.map(f32::from);
        let impulses = std::iter::once(newcmd.impulse).chain(lost);
        let cmd = UserCmd {
            angles: newcmd.angles,
            forward,
            side,
            up,
            buttons: newcmd.buttons,
            impulse: impulses
                .into_iter()
                .find(|impulse| *impulse != 0)
                .unwrap_or(0),
            ..UserCmd::default()
        };
        self.command_fteqw(id, cmd, self.clock())
    }

    /// `SV_ExecuteClientMessage`'s check byte that differs (QW-11.5): `Con_DPrintf ("Failed
    /// command checksum for %s(%d) (%d != %d)\n", cl->name, cl->netchan.incoming_sequence,
    /// checksum, calculatedChecksum);`, and the rest of the packet is not read.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error.
    pub(crate) fn failed_command_checksum(
        &mut self,
        id: ClientId,
        sequence: u32,
        read: ClientMove,
    ) -> Result<(), RunError> {
        let mut text = b"Failed command checksum for ".to_vec();
        if let Some(slot) = self.server.clients.get(id) {
            text.extend_from_slice(&slot.name);
        }
        let numbers = format!("({sequence}) ({} != {})\n", read.checksum, read.calculated);
        text.extend_from_slice(numbers.as_bytes());
        self.con_dprintf(&text)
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
            self.set_angles(player, "v_angle", cmd.angles);
        }
        self.set_float(player, "button0", f32::from(cmd.buttons & 1));
        self.set_float(player, "button2", f32::from((cmd.buttons & 2) >> 1));
        if cmd.impulse != 0 {
            self.set_float(player, "impulse", f32::from(cmd.impulse));
        }
        // "show 1/3 the pitch angle and all the roll angle"
        if self.float(player, "health") > 0.0 {
            let mut angles = self.angles(player, "angles");
            if !fixed {
                let v_angle = self.angles(player, "v_angle");
                angles[0] = -v_angle[0] / PITCH_SHARE;
                angles[1] = v_angle[1];
            }
            angles[2] = self.calc_roll(angles, self.vector(player, "velocity")) * ROLL_SCALE;
            self.set_angles(player, "angles", angles);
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
        self.server.quakeworld.pmove = result.pmove;
        self.apply_move(id, role, &result, touched)
    }

    /// The player's move from its edict and its client (QW-11.3): its box's centre at the
    /// player hull's, the level's movement settings with the client's gravity and top speed,
    /// and the solid entities within 256 units of it, by `AddLinksToPmove`.
    fn player_move(&self, id: ClientId, role: Role, cmd: MoveCmd) -> Result<Moved, RunError> {
        let player = id.edict();
        let (oldbuttons, entgravity, maxspeed) = self
            .server
            .clients
            .get(id)
            .and_then(|slot| match slot.lifecycle() {
                Lifecycle::QuakeWorld(client) => Some(&**client),
                Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
            })
            .map_or_default(|state| (state.oldbuttons, state.entgravity, state.maxspeed));
        let collision = &self.server.collision;
        let world = collision
            .model(1.0)
            .copied()
            .ok_or_else(|| self.error(CollisionError::PushWithoutBsp))?;
        let mut pm = PlayerMove::new(collision, world, &self.server.quakeworld.pmove);
        let (origin, mins) = (self.vector(player, "origin"), self.vector(player, "mins"));
        pm.origin = origin + (mins - PLAYER_MINS);
        pm.velocity = self.vector(player, "velocity");
        pm.angles = self.angles(player, "v_angle");
        pm.role = role;
        pm.waterjumptime = self.float(player, "teleport_time");
        pm.cmd = cmd;
        pm.life = if self.float(player, "health") <= 0.0 {
            Life::Dead
        } else {
            Life::Alive
        };
        pm.oldbuttons = oldbuttons;
        pm.vars = MoveVars {
            entgravity,
            maxspeed,
            ..self.server.quakeworld.movevars
        };
        let reach = Bounds::new(
            pm.origin.map(|o| o - PMOVE_REACH),
            pm.origin.map(|o| o + PMOVE_REACH),
        );
        self.add_links_to_pmove(0, player, reach, &mut pm.physents)
            .map_err(|e| self.error(e))?;
        pm.player_move().map_err(|e| self.error(e))?;
        let pmove = self.server.quakeworld.pmove.after(&pm);
        Ok(Moved {
            pmove,
            origin: pm.origin,
            velocity: pm.velocity,
            angles: pm.angles,
            oldbuttons: pm.oldbuttons,
            waterjumptime: pm.waterjumptime,
            waterlevel: pm.waterlevel,
            watertype: pm.watertype,
            ground: pmove.ground(),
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
        bounds: Bounds,
        physents: &mut Vec<PhysEnt>,
    ) -> Result<(), CollisionError> {
        let (mins, maxs) = (bounds.mins(), bounds.maxs());
        let area = self.server.collision.area();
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
            let apart = Axis::ALL.iter().any(|&axis| {
                body.abs.mins()[axis] > maxs[axis] || body.abs.maxs()[axis] < mins[axis]
            });
            if apart {
                continue;
            }
            if physents.len() == MAX_PHYSENTS {
                return Ok(());
            }
            let shape = if body.solid == Solid::Bsp {
                match self.server.collision.model(body.modelindex) {
                    Some(&model) => Shape::Brush(model),
                    None => self.server.quakeworld.pmove.next_box(physents),
                }
            } else {
                Shape::Box(body.bounds)
            };
            physents.push(PhysEnt {
                origin: body.origin,
                shape,
                info: check,
            });
        }
        // "recurse down both sides"
        if let Some((axis, dist, [front, back])) = area.split(node) {
            if maxs.get().get(axis).is_some_and(|&m| m > dist) {
                self.add_links_to_pmove(front, player, bounds, physents)?;
            }
            if mins.get().get(axis).is_some_and(|&m| m < dist) {
                self.add_links_to_pmove(back, player, bounds, physents)?;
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
        if let Some(state) =
            self.server
                .clients
                .get_mut(id)
                .and_then(|slot| match slot.lifecycle_mut() {
                    Lifecycle::QuakeWorld(client) => Some(&mut **client),
                    Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
                })
        {
            state.oldbuttons = moved.oldbuttons;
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
        self.set_vector(player, "origin", moved.origin - (mins - PLAYER_MINS));
        self.set_vector(player, "velocity", moved.velocity);
        self.set_angles(player, "v_angle", moved.angles);
        if role == Role::Spectator {
            return Ok(());
        }
        // "link into place and touch triggers"
        self.link_and_touch(player)?;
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
}

/// What a player's move left, read back onto its edict and client.
struct Moved {
    origin: Vec3,
    velocity: Vec3,
    angles: [f32; 3],
    oldbuttons: u8,
    waterjumptime: f32,
    waterlevel: u8,
    watertype: i32,
    /// The edict stood on.
    ground: Option<usize>,
    /// The edicts touched, in order.
    touched: Vec<usize>,
    /// pmove.c's globals as the move leaves them.
    pmove: PmoveGlobals,
}

#[cfg(test)]
mod tests;

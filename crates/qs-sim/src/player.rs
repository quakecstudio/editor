// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/sv_user.c, SV_ClientThink, SV_AirMove, SV_WaterMove, SV_WaterJump, SV_UserFriction, SV_Accelerate, SV_AirAccelerate, DropPunchAngle, SV_ReadClientMove
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/sv_phys.c, SV_Physics_Client, SV_WalkMove, SV_CheckWater, SV_CheckStuck, SV_WallFriction, SV_TryUnstick
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/view.c, V_CalcRoll
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_phys.c, SV_Physics_Client, SV_WalkMove
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_user.c, SV_ClientThink, SV_NoclipMove, SV_FlightMove, SV_WaterMove, SV_UserFriction, SV_ReadClientMove, SV_ReadClientMessage
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/mathlib.c, AngleVectors, Length

//! How the server moves a player (PHYS-8, PHYS-9, and Hexen II's H2-17). Each frame a client sends a
//! [`UserCmd`]: where the player looks, how it runs and which buttons are down. The server then does
//! two things with it, in order:
//!
//! 1. `client_think` turns the command into a velocity: running, swimming, friction.
//! 2. `physics_client` moves the player by that velocity, up steps and along walls, between the
//!    game's `PlayerPreThink` and `PlayerPostThink`.
//!
//! QuakeWorld moves its players with [`crate::pmove`] instead.

use qc_progs::{Game, H2_PROGS_V112_CRC};
use qc_types::Slot;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qc_vm::{ErrorKind, RunError};
use qs_units::{Axis, Vec3};

use self::motion::STEP_HEIGHT;
use crate::collision::{MoveKind, Solid, Trace, liquid_at, test_entity_position};
use crate::physics::rules::{Flight, Walk};
use crate::physics::{BLOCKED_STUCK, BLOCKED_WALL, FLOOR_NORMAL, MoveType};
use crate::protocol::Protocol;
use crate::server::{FL_ONGROUND, ServerCall};
use crate::settings::Setting;
use crate::{HALF, POINT};

pub(crate) mod fteqw;
pub(crate) mod motion;

/// The air speed an airborne player may add toward, `wishspd > 30` (PHYS-9.4).
const AIR_SPEED: f32 = 30.0;
/// `FL_WATERJUMP` (PHYS-8.2).
pub(crate) const FL_WATERJUMP: i32 = 2048;
/// The turn of a circle in degrees, as `AngleVectors` divides by it (PHYS-9.2).
const TURN: f64 = 360.0;
/// A leaning player's model leans this much more than its view, `V_CalcRoll (...)*4` (PHYS-9.1).
const MODEL_ROLL: f32 = 4.0;
/// A player's model pitches a third as far as its view, `-v_angle[PITCH]/3` (PHYS-9.1).
pub(crate) const MODEL_PITCH: f32 = 3.0;
/// `waterlevel`: how deep a player stands in a liquid (PHYS-8.4).
const WATER_TO_FEET: f32 = 1.0;
pub(crate) const WATER_TO_WAIST: f32 = 2.0;
const WATER_TO_EYES: f32 = 3.0;
/// How many units up `SV_CheckStuck` looks for room, `z<18` (PHYS-8.7).
const STUCK_SEARCH: i32 = 18;
/// `SV_WallFriction` slows a player that looks at a wall closer than this, `d += 0.5` (PHYS-8.5).
const WALL_FACING: f32 = 0.5;
/// `SV_TryUnstick` tries each push for this many seconds (PHYS-8.6).
const UNSTICK_TIME: f32 = 0.1;
/// A push that takes the player farther than this has freed it (PHYS-8.6).
const UNSTICK_DISTANCE: f32 = 4.0;
/// How far `SV_UserFriction` looks ahead for an edge (PHYS-9.3).
const EDGE_AHEAD: f32 = 16.0;
/// How far below the feet the edge is looked for (PHYS-9.3).
const EDGE_DEPTH: f32 = 34.0;
/// A swimmer with no input sinks at this (PHYS-9.5).
const SINK: f32 = 60.0;
/// Swimming is this much of the wished speed (PHYS-9.5).
const SWIM_SCALE: f32 = 0.7;
/// A punch fades at 10 degrees a second (PHYS-9.1).
const PUNCH_FADE: f32 = 10.0;
/// Hexen II's `FL2_CROUCHED`, the `flags2` bit the move's third button sets (H2-17.6).
const FL2_CROUCHED: i32 = 4096;
/// The move's crouch button, `bits & 4` (H2-17.6, H2-17.7).
pub(crate) const CROUCH_BUTTON: u8 = 4;
/// Hexen II's `CLASS_PALADIN` and `CLASS_DEMON` (H2-17.4).
const CLASS_PALADIN: f32 = 1.0;
const CLASS_DEMON: f32 = 5.0;
/// The Demoness's swimming speed, `wishspeed *= 0.5` (H2-17.4).
const DEMON_SWIM_SCALE: f32 = 0.5;
/// The Paladin's swimming speed by `level`, "unrestricted movement in water": levels 1 to 8 in
/// pairs from the second, and any other level its full speed (H2-17.4).
const PALADIN_SWIM_SCALES: [(f32, f32); 8] = [
    (1.0, 0.75),
    (2.0, 0.80),
    (3.0, 0.85),
    (4.0, 0.85),
    (5.0, 0.90),
    (6.0, 0.90),
    (7.0, 0.95),
    (8.0, 0.95),
];
/// The alternate noclip's up move, "doubled to match running speed" (H2-17.2).
const NOCLIP_UP_SCALE: f32 = 2.0;

/// When a command is run, in seconds of the player's own moves from now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CommandTimes {
    /// How long it is until it begins.
    pub begins: f32,
    /// How long it lasts.
    pub lasts: f32,
}

/// What a client asks for in a frame, `usercmd_t` and the move message (PHYS-9).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UserCmd {
    /// The view's pitch, yaw and roll, which become `v_angle`.
    pub angles: [f32; 3],
    /// Units a second forward, negative back: `cl_forwardspeed` 200 a key.
    pub forward: f32,
    /// Units a second right, negative left: `cl_sidespeed` 350.
    pub side: f32,
    /// Units a second up, for swimming and flying: `cl_upspeed` 200.
    pub up: f32,
    /// Bit 0 attack, bit 1 jump, and in Hexen II bit 2 crouch (H2-17.6).
    pub buttons: u8,
    /// An impulse, 0 for none.
    pub impulse: u8,
    /// Hexen II's light level at the player, as the client draws it (H2-17.6).
    pub light_level: u8,
    /// Hexen II's inventory slot the client selected, `clc_inv_select`; `None` for none
    /// (H2-17.6).
    pub inventory: Option<u8>,
}

/// How much of the wished speed a swim or a flight keeps (PHYS-9.5, H2-17.3, H2-17.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SwimScale {
    /// Hexen II's flight: all of it.
    Full,
    /// Quake's swim: `wishspeed *= 0.7`.
    Quake,
    /// Hexen II's swim: by the player's class and level.
    Hexen2Class,
}

/// The angle `f` of a move as the server reads it in `game`: Quake's and Hexen II's
/// `SV_ReadClientMove` (PHYS-9.6, H2-17.9), and QuakeWorld's `MSG_WriteDeltaUsercmd`, whose
/// `MSG_WriteShort (sb, (int)(f*65536/360) & 65535);` in float `MSG_ReadAngle16` reads back as
/// `MSG_ReadShort() * (360.0/65536)` (QW-11.5).
pub(crate) fn move_angle(game: Game, f: f32) -> f32 {
    match game {
        Game::Hexen2 => Protocol::HEXEN2.wire_angle(f),
        Game::Quake => Protocol::NETQUAKE.wire_angle(f),
        Game::QuakeWorld => {
            let [low, high, ..] =
                (float_to_int(f * ANGLE16_STEPS / DEGREES) & ANGLE16_MASK).to_le_bytes();
            double_to_float(
                f64::from(i16::from_le_bytes([low, high])) * f64::from(DEGREES / ANGLE16_STEPS),
            )
        }
    }
}

/// QuakeWorld's move angle: `65536` steps in `360` degrees, kept to 16 bits (QW-11.5).
const ANGLE16_STEPS: f32 = 65536.0;
const DEGREES: f32 = 360.0;
const ANGLE16_MASK: i32 = 65535;

/// A move as `MSG_WriteShort` sends it: the float to an int, kept to 16 bits (PHYS-9.6).
pub(crate) fn wire_short(f: f32) -> i16 {
    let bytes = float_to_int(f).to_le_bytes();
    i16::from_le_bytes([bytes[0], bytes[1]])
}

/// `AngleVectors`: forward, right and up for `angles` in degrees, each angle stored in a
/// float before its double `sin` and `cos` (PHYS-9.2).
#[must_use]
pub fn angle_vectors([pitch, yaw, roll]: [f32; 3]) -> (Vec3, Vec3, Vec3) {
    let radians = |a: f32| double_to_float(f64::from(a) * (core::f64::consts::PI * 2.0 / TURN));
    let trig = |a: f32| {
        let a = f64::from(radians(a));
        (double_to_float(a.sin()), double_to_float(a.cos()))
    };
    let (sy, cy) = trig(yaw);
    let (sp, cp) = trig(pitch);
    let (sr, cr) = trig(roll);
    let forward = Vec3::new(cp * cy, cp * sy, -sp);
    let right = Vec3::new(
        -sr * sp * cy + -cr * -sy,
        -sr * sp * sy + -cr * cy,
        -sr * cp,
    );
    let up = Vec3::new(cr * sp * cy + -sr * -sy, cr * sp * sy + -sr * cy, cr * cp);
    (forward, right, up)
}

/// `V_CalcRoll`: the lean of a sideways `velocity` across `angles`, up to `rollangle` at
/// `rollspeed`, toward the side moved (PHYS-9.1).
fn calc_roll(angles: [f32; 3], velocity: Vec3, (rollangle, rollspeed): (f32, f32)) -> f32 {
    let (_, right, _) = angle_vectors(angles);
    let side = velocity.dot(right);
    let sign = if side < 0.0 { -1.0 } else { 1.0 };
    let side = side.abs();
    let lean = if side < rollspeed {
        side * rollangle / rollspeed
    } else {
        rollangle
    };
    lean * sign
}

/// `SV_WalkMove`: less than this far along x and y after stepping up is no progress
/// (PHYS-8.3).
const STEP_PROGRESS: f32 = 0.031_25;

/// Whether the player is on the ground, `FL_ONGROUND`, which picks `SV_AirMove`'s friction
/// and acceleration (PHYS-9.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ground {
    /// On the ground.
    On,
    /// In the air.
    Off,
}

impl ServerCall<'_, '_, '_> {
    /// `V_CalcRoll`, which either game's server runs (PHYS-9.1, QW-11.2), with the settings
    /// `cl_rollangle` and `cl_rollspeed` as they are.
    pub(crate) fn calc_roll(&self, angles: [f32; 3], velocity: Vec3) -> f32 {
        let roll = (
            self.setting(Setting::RollAngle),
            self.setting(Setting::RollSpeed),
        );
        calc_roll(angles, velocity, roll)
    }

    /// "show 1/3 the pitch angle and all the roll angle" of `looks` in the player's model. It leans
    /// by the way that the model faced before (PHYS-9.1, FTEBI-21.38).
    fn turn_model(&mut self, ent: usize, looks: [f32; 3]) {
        let mut angles = self.angles(ent, "angles");
        angles[2] = self.calc_roll(angles, self.vector(ent, "velocity")) * MODEL_ROLL;
        if self.float(ent, "fixangle") == 0.0 {
            angles[0] = -looks[0] / MODEL_PITCH;
            angles[1] = looks[1];
        }
        self.set_angles(ent, "angles", angles);
    }

    /// `SV_ReadClientMove`: the command as it arrives, its angles through `MSG_WriteAngle`
    /// and its moves through `MSG_WriteShort`, then `v_angle`, the buttons and the impulse
    /// (PHYS-9.6); a Hexen II client's angles through Hexen II's `MSG_WriteAngle` (H2-17.9).
    pub(crate) fn read_move(&mut self, ent: usize, cmd: &UserCmd) -> UserCmd {
        let game = self.game();
        let cmd = UserCmd {
            angles: cmd.angles.map(|f| move_angle(game, f)),
            forward: f32::from(wire_short(cmd.forward)),
            side: f32::from(wire_short(cmd.side)),
            up: f32::from(wire_short(cmd.up)),
            ..*cmd
        };
        self.set_angles(ent, "v_angle", cmd.angles);
        self.set_float(ent, "button0", f32::from(cmd.buttons & 1));
        self.set_float(ent, "button2", f32::from((cmd.buttons & 2) >> 1));
        if cmd.impulse != 0 {
            self.set_float(ent, "impulse", f32::from(cmd.impulse));
        }
        self.read_hexen2_move(ent, &cmd);
        cmd
    }

    /// What a move has that only Hexen II reads (H2-17.6): the crouch bit, the light level and the
    /// inventory slot.
    pub(crate) fn read_hexen2_move(&mut self, ent: usize, cmd: &UserCmd) {
        match self.game() {
            Game::Hexen2 => {
                let flags2 = float_to_int(self.float(ent, "flags2"));
                let flags2 = if cmd.buttons & CROUCH_BUTTON != 0 {
                    flags2 | FL2_CROUCHED
                } else {
                    flags2 & !FL2_CROUCHED
                };
                self.set_float(ent, "flags2", int_to_float(flags2));
                self.set_float(ent, "light_level", f32::from(cmd.light_level));
                if let Some(slot) = cmd.inventory {
                    self.set_float(ent, "inventory", f32::from(slot));
                }
            }
            Game::Quake | Game::QuakeWorld => {}
        }
    }

    /// `SV_ClientThink` (PHYS-9.1, PHYS-9.2).
    pub(crate) fn client_think(
        &mut self,
        ent: usize,
        cmd: &UserCmd,
        frametime: f64,
    ) -> Result<(), RunError> {
        if self.movetype(ent) == MoveType::None {
            return Ok(());
        }
        let ground = if self.flags(ent) & FL_ONGROUND != 0 {
            Ground::On
        } else {
            Ground::Off
        };
        // DropPunchAngle
        let (punch, len) = Vec3::from(self.angles(ent, "punchangle")).normalize();
        // PHYS-9.7: `len -= 10*host_frametime`, in double.
        let len = double_to_float(f64::from(len) - f64::from(PUNCH_FADE) * frametime).max(0.0);
        self.set_angles(ent, "punchangle", (punch * len).get());
        if self.float(ent, "health") <= 0.0 {
            return Ok(());
        }
        let v_angle =
            Vec3::from(self.angles(ent, "v_angle")) + Vec3::from(self.angles(ent, "punchangle"));
        self.turn_model(ent, v_angle.get());
        if self.flags(ent) & FL_WATERJUMP != 0 {
            self.water_jump(ent);
            return Ok(());
        }
        let hexen2 = match self.game() {
            Game::Hexen2 => true,
            Game::Quake | Game::QuakeWorld => false,
        };
        let movetype = self.movetype(ent);
        // H2-17.1: `if (sv_player->v.movetype == MOVETYPE_NOCLIP && sv_altnoclip.integer)`.
        if hexen2
            && movetype == MoveType::Noclip
            && float_to_int(self.setting(Setting::AltNoclip)) != 0
        {
            self.noclip_move(ent, cmd);
            return Ok(());
        }
        if self.float(ent, "waterlevel") >= WATER_TO_WAIST && movetype != MoveType::Noclip {
            self.water_move(ent, cmd, frametime);
            return Ok(());
        }
        if hexen2 && movetype == MoveType::Fly {
            self.flight_move(ent, cmd, frametime);
            return Ok(());
        }
        self.air_move(ent, cmd, ground, frametime)
    }

    /// Hexen II's `SV_NoclipMove`, "alternate q2-style noclip from Fitzquake" (H2-17.2): the
    /// velocity the view's forward and right moves, and twice the up move, at most
    /// `sv_maxspeed` long.
    fn noclip_move(&mut self, ent: usize, cmd: &UserCmd) {
        let (forward, right, _) = angle_vectors(self.angles(ent, "v_angle"));
        let mut velocity = forward * cmd.forward + right * cmd.side;
        velocity[Axis::Z] += cmd.up * NOCLIP_UP_SCALE;
        let max_speed = self.setting(Setting::MaxSpeed);
        if velocity.length() > max_speed {
            let (dir, _) = velocity.normalize();
            velocity = dir * max_speed;
        }
        self.set_vector(ent, "velocity", velocity);
    }

    /// Hexen II's `SV_FlightMove`, "just the same as SV_WaterMove but with a few changes to
    /// make it flight" (H2-17.3): the wish is the view's forward, right and up moves at most
    /// `sv_maxspeed`, at its full speed, with no sinking.
    fn flight_move(&mut self, ent: usize, cmd: &UserCmd, frametime: f64) {
        let (forward, right, up) = angle_vectors(self.angles(ent, "v_angle"));
        let wishvel = forward * cmd.forward + (right * cmd.side + up * cmd.up);
        self.swim(ent, wishvel, SwimScale::Full, frametime);
    }

    /// `SV_WaterJump` (PHYS-9.5).
    fn water_jump(&mut self, ent: usize) {
        let teleport = self.float(ent, "teleport_time");
        if self.command_time() > f64::from(teleport) || self.float(ent, "waterlevel") == 0.0 {
            let flags = self.flags(ent) & !FL_WATERJUMP;
            self.set_flags(ent, flags);
            self.set_float(ent, "teleport_time", 0.0);
        }
        let movedir = self.vector(ent, "movedir");
        let z = self.vector(ent, "velocity").z();
        self.set_vector(ent, "velocity", movedir.with_z(z));
    }

    /// `SV_AirMove` (PHYS-9.2).
    fn air_move(
        &mut self,
        ent: usize,
        cmd: &UserCmd,
        ground: Ground,
        frametime: f64,
    ) -> Result<(), RunError> {
        let (forward, right, _) = angle_vectors(self.angles(ent, "angles"));
        let mut fmove = cmd.forward;
        let smove = cmd.side;
        if self.command_time() < f64::from(self.float(ent, "teleport_time")) && fmove < 0.0 {
            fmove = 0.0;
        }
        let movetype = self.movetype(ent);
        let mut wishvel = forward * fmove + right * smove;
        wishvel[Axis::Z] = if movetype == MoveType::Walk {
            0.0
        } else {
            cmd.up
        };
        let (wishdir, mut wishspeed) = wishvel.normalize();
        let max_speed = match self.server.rules.walk {
            Walk::Id => self.setting(Setting::MaxSpeed),
            Walk::Fteqw => self.hasted(ent, self.progs_float(ent, "maxspeed")),
        };
        if wishspeed > max_speed {
            wishvel = wishvel * (max_speed / wishspeed);
            wishspeed = max_speed;
        }
        if movetype == MoveType::Noclip {
            self.set_vector(ent, "velocity", wishvel);
        } else if ground == Ground::On {
            self.user_friction(ent, frametime)?;
            self.accelerate(ent, wishdir, wishspeed, frametime);
        } else {
            self.air_accelerate(ent, wishvel, wishspeed, frametime);
        }
        Ok(())
    }

    /// `SV_UserFriction` (PHYS-9.3).
    fn user_friction(&mut self, ent: usize, frametime: f64) -> Result<(), RunError> {
        let vel = self.vector(ent, "velocity");
        let speed = double_to_float(f64::from(vel.x() * vel.x() + vel.y() * vel.y()).sqrt());
        if speed == 0.0 {
            return Ok(());
        }
        let origin = self.vector(ent, "origin");
        let x = origin.x() + vel.x() / speed * EDGE_AHEAD;
        let y = origin.y() + vel.y() / speed * EDGE_AHEAD;
        let z = origin.z() + self.vector(ent, "mins").z();
        let line = (
            Vec3::new(x, y, z),
            POINT,
            POINT,
            Vec3::new(x, y, z - EDGE_DEPTH),
        );
        let look = |call: &mut Self| call.trace(line, MoveKind::NoMonsters, ent);
        let walk = self.server.rules.walk;
        let trace = match walk {
            // H2-17.5: Hexen II's trace is with the player's `hull` 0.
            Walk::Id => self.hull_cleared(ent, look)?,
            Walk::Fteqw => look(self)?,
        };
        #[expect(
            clippy::float_cmp,
            reason = "spec PHYS-9.3: id tests trace.fraction == 1.0"
        )]
        let edge = trace.fraction == 1.0;
        let friction = if edge {
            self.setting(Setting::Friction) * self.setting(Setting::EdgeFriction)
        } else {
            self.setting(Setting::Friction)
        };
        // H2-17.5: times the player's `friction`, which 1.11's progs leaves 0, so a progs not
        // 1.12's has it set to 1 first.
        let friction = match (self.game(), walk) {
            (Game::Hexen2, Walk::Id) => {
                if self.server.messages.crc.header != H2_PROGS_V112_CRC {
                    self.set_float(ent, "friction", 1.0);
                }
                friction * self.float(ent, "friction")
            }
            (Game::Hexen2, Walk::Fteqw) | (Game::Quake | Game::QuakeWorld, _) => friction,
        };
        let stop_speed = self.setting(Setting::StopSpeed);
        let control = if speed < stop_speed {
            stop_speed
        } else {
            speed
        };
        // PHYS-9.7: `speed - host_frametime*control*friction`, in double.
        let newspeed = double_to_float(
            f64::from(speed) - frametime * f64::from(control) * f64::from(friction),
        )
        .max(0.0)
            / speed;
        self.set_vector(ent, "velocity", vel * newspeed);
        Ok(())
    }

    /// `SV_Accelerate` (PHYS-9.4).
    fn accelerate(&mut self, ent: usize, wishdir: Vec3, wishspeed: f32, frametime: f64) {
        let velocity = self.vector(ent, "velocity");
        let addspeed = wishspeed - velocity.dot(wishdir);
        if addspeed <= 0.0 {
            return;
        }
        // PHYS-9.7: `sv_accelerate.value*host_frametime*wishspeed`, in double.
        let accelspeed = double_to_float(
            f64::from(self.setting(Setting::Accelerate)) * frametime * f64::from(wishspeed),
        )
        .min(addspeed);
        self.set_vector(ent, "velocity", velocity + wishdir * accelspeed);
    }

    /// `SV_AirAccelerate` (PHYS-9.4).
    fn air_accelerate(&mut self, ent: usize, wishvel: Vec3, wishspeed: f32, frametime: f64) {
        let velocity = self.vector(ent, "velocity");
        let (wishveloc, wishspd) = wishvel.normalize();
        let wishspd = wishspd.min(AIR_SPEED);
        let addspeed = wishspd - velocity.dot(wishveloc);
        if addspeed <= 0.0 {
            return;
        }
        // PHYS-9.7: `sv_accelerate.value*wishspeed * host_frametime`: a float product, then
        // double.
        let accelspeed =
            double_to_float(f64::from(self.setting(Setting::Accelerate) * wishspeed) * frametime)
                .min(addspeed);
        self.set_vector(ent, "velocity", velocity + wishveloc * accelspeed);
    }

    /// `SV_WaterMove` (PHYS-9.5): the view's forward and right moves, sinking with no move
    /// and rising with the up move; Hexen II's speed by class (H2-17.4).
    fn water_move(&mut self, ent: usize, cmd: &UserCmd, frametime: f64) {
        let (forward, right, _) = angle_vectors(self.angles(ent, "v_angle"));
        let mut wishvel = forward * cmd.forward + right * cmd.side;
        if cmd.forward == 0.0 && cmd.side == 0.0 && cmd.up == 0.0 {
            // "drift towards bottom"
            wishvel[Axis::Z] -= SINK;
        } else {
            wishvel[Axis::Z] += cmd.up;
        }
        let scale = match self.game() {
            Game::Hexen2 => SwimScale::Hexen2Class,
            Game::Quake | Game::QuakeWorld => SwimScale::Quake,
        };
        self.swim(ent, wishvel, scale, frametime);
    }

    /// `SV_WaterMove`'s and Hexen II's `SV_FlightMove`'s tail (PHYS-9.5, H2-17.3): the wish
    /// held to `sv_maxspeed` and scaled, the velocity slowed by `sv_friction`, then sped
    /// toward the wish by `sv_accelerate`.
    fn swim(&mut self, ent: usize, mut wishvel: Vec3, scale: SwimScale, frametime: f64) {
        let mut wishspeed = wishvel.length();
        let max_speed = match (self.server.rules.walk, self.client_of(ent)) {
            (Walk::Fteqw, Some(id)) => self.pace(id).1,
            (Walk::Id, _) | (Walk::Fteqw, None) => self.setting(Setting::MaxSpeed),
        };
        if wishspeed > max_speed {
            wishvel = wishvel * (max_speed / wishspeed);
            wishspeed = max_speed;
        }
        wishspeed *= match scale {
            SwimScale::Full => 1.0,
            SwimScale::Quake => SWIM_SCALE,
            SwimScale::Hexen2Class => self.hexen2_swim_scale(ent),
        };
        let velocity = self.vector(ent, "velocity");
        let speed = velocity.length();
        let newspeed = if speed == 0.0 {
            0.0
        } else {
            // PHYS-9.7: `speed - host_frametime * speed * sv_friction.value`, in double.
            let newspeed = double_to_float(
                f64::from(speed)
                    - frametime * f64::from(speed) * f64::from(self.setting(Setting::Friction)),
            )
            .max(0.0);
            self.set_vector(ent, "velocity", velocity * (newspeed / speed));
            newspeed
        };
        if wishspeed == 0.0 {
            return;
        }
        let addspeed = wishspeed - newspeed;
        if addspeed <= 0.0 {
            return;
        }
        let (wishvel, _) = wishvel.normalize();
        // PHYS-9.7: `sv_accelerate.value * wishspeed * host_frametime`: a float product, then
        // double.
        let accelspeed =
            double_to_float(f64::from(self.setting(Setting::Accelerate) * wishspeed) * frametime)
                .min(addspeed);
        let velocity = self.vector(ent, "velocity");
        self.set_vector(ent, "velocity", velocity + wishvel * accelspeed);
    }

    /// Hexen II's swimming speed for the player's class (H2-17.4): the Demoness's half, a
    /// class but the Paladin's 0.7, and the Paladin's by `level`.
    fn hexen2_swim_scale(&self, ent: usize) -> f32 {
        let class = self.float(ent, "playerclass");
        let level = self.float(ent, "level");
        #[expect(
            clippy::float_cmp,
            clippy::float_cmp_const,
            reason = "spec H2-17.4: uHexen2 compares the class and the level exactly"
        )]
        if class == CLASS_DEMON {
            DEMON_SWIM_SCALE
        } else if class != CLASS_PALADIN {
            SWIM_SCALE
        } else {
            PALADIN_SWIM_SCALES
                .iter()
                .find(|(at, _)| *at == level)
                .map_or(1.0, |(_, scale)| *scale)
        }
    }

    /// `SV_Physics_Client` for a connected client (PHYS-8.1, PHYS-8.2); Hexen II's flies or
    /// swims with `SV_FlyExtras` for `sv_player` (H2-12.6).
    pub(crate) fn physics_client(
        &mut self,
        ent: usize,
        frametime: f64,
        sv_player: usize,
    ) -> Result<(), RunError> {
        let flight = self.server.rules.flight;
        let value = self.value_of(ent);
        self.set_time(self.clock());
        self.set_global("self", Slot::from_i32(value));
        let pre = self.global("PlayerPreThink").as_i32();
        self.run(pre)?;
        self.check_velocity(ent);
        let movetype = float_to_int(self.float(ent, "movetype"));
        let t = double_to_float(frametime);
        match (MoveType::from_float(int_to_float(movetype)), flight) {
            (MoveType::None, _) => {
                if !self.run_think(ent, frametime)? {
                    return Ok(());
                }
            }
            (MoveType::Walk, _) => {
                if !self.run_think(ent, frametime)? {
                    return Ok(());
                }
                self.walk(ent, frametime)?;
            }
            (MoveType::Toss | MoveType::Bounce, _) => self.physics_toss(ent, frametime)?,
            (MoveType::Fly, Flight::Slides) => {
                if !self.run_think(ent, frametime)? {
                    return Ok(());
                }
                self.fly_move(ent, t, &mut None)?;
            }
            (MoveType::Fly | MoveType::Swim, Flight::Hovers) => {
                if !self.run_think(ent, frametime)? {
                    return Ok(());
                }
                self.check_water(ent)?;
                self.fly_move(ent, t, &mut None)?;
                self.fly_extras(ent, sv_player);
            }
            (MoveType::Noclip, _) => {
                if !self.run_think(ent, frametime)? {
                    return Ok(());
                }
                let velocity = self.vector(ent, "velocity");
                let origin = self.vector(ent, "origin") + velocity * t;
                self.set_vector(ent, "origin", origin);
            }
            (_, Flight::Slides | Flight::Hovers) => {
                // H2-12.6: uHexen2 names the function as it is spelled.
                let function = match flight {
                    Flight::Slides => "SV_Physics_client",
                    Flight::Hovers => "SV_Physics_Client",
                };
                return Err(self.vm.run_error(ErrorKind::Fatal {
                    message: format!("{function}: bad movetype {movetype}"),
                }));
            }
        }
        self.link_and_touch(ent)?;
        self.set_time(self.clock());
        self.set_global("self", Slot::from_i32(value));
        let post = self.global("PlayerPostThink").as_i32();
        self.run(post)
    }

    /// What `MOVETYPE_WALK` does once the entity has thought (PHYS-8.2): a player's, and any
    /// entity's in FTE (FTEBI-21.17).
    pub(crate) fn walk(&mut self, ent: usize, frametime: f64) -> Result<(), RunError> {
        let climbs = match self.server.rules.walk {
            Walk::Id => false,
            Walk::Fteqw => {
                self.find_ladder(ent)?;
                self.is_on_ladder(ent)
            }
        };
        if !self.check_water(ent)? && self.flags(ent) & FL_WATERJUMP == 0 && !climbs {
            self.add_gravity(ent, frametime);
        }
        self.check_stuck(ent)?;
        self.walk_move(ent, frametime)
    }

    /// `SV_CheckWater`: whether the player is in liquid to the waist (PHYS-8.4).
    fn check_water(&mut self, ent: usize) -> Result<bool, RunError> {
        let [x, y, z] = self.vector(ent, "origin").get();
        let mins = self.vector(ent, "mins");
        let maxs = self.vector(ent, "maxs");
        self.set_float(ent, "waterlevel", 0.0);
        self.set_float(ent, "watertype", -1.0);
        let liquid = |call: &Self, h: f32| {
            liquid_at(call, Vec3::new(x, y, z + h)).map_err(|e| call.error(e))
        };
        if let Some(feet) = liquid(self, mins.z() + 1.0)? {
            self.set_float(ent, "watertype", int_to_float(feet));
            self.set_float(ent, "waterlevel", WATER_TO_FEET);
            if liquid(self, (mins.z() + maxs.z()) * HALF)?.is_some() {
                self.set_float(ent, "waterlevel", WATER_TO_WAIST);
                let eyes = self.vector(ent, "view_ofs").z();
                if liquid(self, eyes)?.is_some() {
                    self.set_float(ent, "waterlevel", WATER_TO_EYES);
                }
            }
        }
        Ok(self.float(ent, "waterlevel") > WATER_TO_FEET)
    }

    /// `SV_CheckStuck` (PHYS-8.7).
    fn check_stuck(&mut self, ent: usize) -> Result<(), RunError> {
        let stuck = |call: &Self| test_entity_position(call, ent).map_err(|e| call.error(e));
        if !stuck(self)? {
            let origin = self.vector(ent, "origin");
            self.set_vector(ent, "oldorigin", origin);
            return Ok(());
        }
        let org = self.vector(ent, "origin");
        let old = self.vector(ent, "oldorigin");
        self.set_vector(ent, "origin", old);
        if !stuck(self)? {
            self.con_dprintf(b"Unstuck.\n")?;
            return self.link_and_touch(ent);
        }
        let most = match self.server.rules.walk {
            Walk::Id => STUCK_SEARCH,
            Walk::Fteqw => float_to_int(self.step_height()),
        };
        for z in 0..most {
            for i in [-1.0, 0.0, 1.0] {
                for j in [-1.0, 0.0, 1.0] {
                    self.set_vector(ent, "origin", org + Vec3::new(i, j, int_to_float(z)));
                    if !stuck(self)? {
                        self.con_dprintf(b"Unstuck.\n")?;
                        return self.link_and_touch(ent);
                    }
                }
            }
        }
        self.set_vector(ent, "origin", org);
        self.con_dprintf(b"player is stuck.\n")
    }

    /// `SV_WallFriction` (PHYS-8.5).
    fn wall_friction(&mut self, ent: usize, trace: &Trace) {
        let (forward, _, _) = angle_vectors(self.angles(ent, "v_angle"));
        let d = trace.plane.normal.dot(forward) + WALL_FACING;
        // A trace that started in solid has no plane to look at.
        let is_unknown = match self.server.rules.walk {
            Walk::Id => false,
            Walk::Fteqw => d.is_nan(),
        };
        if d >= 0.0 || is_unknown {
            return;
        }
        let velocity = self.vector(ent, "velocity");
        let i = trace.plane.normal.dot(velocity);
        let side = velocity - trace.plane.normal * i;
        self.set_vector(ent, "velocity", (side * (1.0 + d)).with_z(velocity.z()));
    }

    /// `SV_TryUnstick` (PHYS-8.6).
    fn try_unstick(&mut self, ent: usize, oldvel: Vec3) -> Result<i32, RunError> {
        let oldorg = self.vector(ent, "origin");
        let pushes = [
            [2.0, 0.0],
            [0.0, 2.0],
            [-2.0, 0.0],
            [0.0, -2.0],
            [2.0, 2.0],
            [-2.0, 2.0],
            [2.0, -2.0],
            [-2.0, -2.0],
        ];
        for [x, y] in pushes {
            self.push_entity(ent, Vec3::new(x, y, 0.0))?;
            self.set_vector(ent, "velocity", oldvel.with_z(0.0));
            let mut steptrace = None;
            let clip = self.fly_move(ent, UNSTICK_TIME, &mut steptrace)?;
            let origin = self.vector(ent, "origin");
            if (oldorg.y() - origin.y()).abs() > UNSTICK_DISTANCE
                || (oldorg.x() - origin.x()).abs() > UNSTICK_DISTANCE
            {
                return Ok(clip);
            }
            self.set_vector(ent, "origin", oldorg);
        }
        self.set_vector(ent, "velocity", Vec3::ZERO);
        // "still not moving"
        Ok(BLOCKED_STUCK)
    }

    /// `SV_WalkMove` (PHYS-8.3).
    fn walk_move(&mut self, ent: usize, host_frametime: f64) -> Result<(), RunError> {
        match self.server.rules.walk {
            Walk::Id => {}
            Walk::Fteqw => return self.walk_up_and_down(ent, host_frametime),
        }
        // `SV_FlyMove (ent, host_frametime, ...)` takes it as a float.
        let frametime = double_to_float(host_frametime);
        let oldonground = self.flags(ent) & FL_ONGROUND;
        let flags = self.flags(ent) & !FL_ONGROUND;
        self.set_flags(ent, flags);
        let oldorg = self.vector(ent, "origin");
        let oldvel = self.vector(ent, "velocity");
        let mut steptrace = None;
        let clip = self.fly_move(ent, frametime, &mut steptrace)?;
        // "move didn't block on a step"
        if clip & BLOCKED_WALL == 0 {
            return Ok(());
        }
        // "don't stair up while jumping"
        if oldonground == 0 && self.float(ent, "waterlevel") == 0.0 {
            return Ok(());
        }
        // "gibbed by a trigger"
        if self.movetype(ent) != MoveType::Walk {
            return Ok(());
        }
        // PHYS-12.2: `if (sv_nostep.value) return;`; H2-12.6: Hexen II's reads
        // `sv_nostep.integer`, the value truncated.
        let nostep = self.setting(Setting::NoStep);
        let stepping_off = match self.game() {
            Game::Hexen2 => float_to_int(nostep) != 0,
            Game::Quake | Game::QuakeWorld => nostep != 0.0,
        };
        if stepping_off {
            return Ok(());
        }
        if self.flags(ent) & FL_WATERJUMP != 0 {
            return Ok(());
        }
        let nosteporg = self.vector(ent, "origin");
        let nostepvel = self.vector(ent, "velocity");
        // "try moving up and forward to go up a step"
        self.set_vector(ent, "origin", oldorg);
        let upmove = Vec3::new(0.0, 0.0, STEP_HEIGHT);
        // PHYS-9.7: `-STEP_HEIGHT + oldvel[2]*host_frametime`, in double.
        let downmove = Vec3::new(
            0.0,
            0.0,
            double_to_float(f64::from(-STEP_HEIGHT) + f64::from(oldvel.z()) * host_frametime),
        );
        self.push_entity(ent, upmove)?;
        self.set_vector(ent, "velocity", oldvel.with_z(0.0));
        let mut clip = self.fly_move(ent, frametime, &mut steptrace)?;
        if clip != 0 {
            let origin = self.vector(ent, "origin");
            if (oldorg.y() - origin.y()).abs() < STEP_PROGRESS
                && (oldorg.x() - origin.x()).abs() < STEP_PROGRESS
            {
                // "stepping up didn't make any progress"
                clip = self.try_unstick(ent, oldvel)?;
            }
        }
        if clip & BLOCKED_WALL != 0
            && let Some(trace) = steptrace
        {
            self.wall_friction(ent, &trace);
        }
        let downtrace = self.push_entity(ent, downmove)?;
        if downtrace.plane.normal.z() > FLOOR_NORMAL {
            // id tests the player's own solid here, which is never SOLID_BSP.
            if self.solid(ent) == Solid::Bsp {
                let flags = self.flags(ent) | FL_ONGROUND;
                self.set_flags(ent, flags);
                self.set_entity(ent, "groundentity", downtrace.ent.unwrap_or(0));
            }
        } else {
            // "use the move without the step up"
            self.set_vector(ent, "origin", nosteporg);
            self.set_vector(ent, "velocity", nostepvel);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{angle_vectors, calc_roll, wire_short};
    use crate::protocol::Protocol;
    use qs_units::Vec3;

    fn near(got: [f32; 3], want: [f32; 3]) -> bool {
        got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-5)
    }

    // spec PHYS-9.2: forward and right come from the angles as AngleVectors gives them
    #[test]
    fn angle_vectors_of_pitch_yaw_and_roll() {
        let (forward, right, up) = angle_vectors([30.0, 45.0, 60.0]);
        assert!(
            near(forward.get(), [0.612_372_4, 0.612_372_4, -0.5]),
            "{forward:?}"
        );
        assert!(
            near(right.get(), [0.047_367_17, -0.659_739_6, -0.75]),
            "{right:?}"
        );
        assert!(
            near(up.get(), [0.789_149_1, -0.435_595_7, 0.433_012_7]),
            "{up:?}"
        );
    }

    // spec PHYS-9.6: angles go as (int)f*256/360 in a byte, read back signed; moves as the
    // int kept to 16 bits
    #[test]
    fn the_wire_quantises_the_command() {
        assert_eq!(Protocol::NETQUAKE.wire_angle(90.0), 90.0);
        assert_eq!(Protocol::NETQUAKE.wire_angle(100.7), 99.843_75);
        assert_eq!(Protocol::NETQUAKE.wire_angle(-10.0), -9.843_75);
        assert_eq!(Protocol::NETQUAKE.wire_angle(180.0), -180.0);
        assert_eq!(Protocol::NETQUAKE.wire_angle(720.0), 0.0);
        assert_eq!(wire_short(200.9), 200);
        assert_eq!(wire_short(-200.9), -200);
        assert_eq!(wire_short(70_000.0), 4464);
        assert_eq!(wire_short(-70_000.0), -4464);
    }

    // spec PHYS-9.1: the roll is the sideways speed times 2/200 below 200 and 2 from there,
    // its sign kept
    #[test]
    fn the_roll_leans_with_the_sideways_speed() {
        let roll = (2.0, 200.0);
        assert_eq!(calc_roll([0.0; 3], Vec3::new(0.0, -100.0, 0.0), roll), 1.0);
        assert_eq!(calc_roll([0.0; 3], Vec3::new(0.0, 100.0, 0.0), roll), -1.0);
        assert_eq!(calc_roll([0.0; 3], Vec3::new(0.0, -200.0, 0.0), roll), 2.0);
        assert_eq!(calc_roll([0.0; 3], Vec3::new(0.0, -900.0, 0.0), roll), 2.0);
        assert_eq!(calc_roll([0.0; 3], Vec3::new(500.0, 0.0, 0.0), roll), 0.0);
        // `cl_rollangle` and `cl_rollspeed` as they are set: 4 degrees at 100.
        assert_eq!(
            calc_roll([0.0; 3], Vec3::new(0.0, -50.0, 0.0), (4.0, 100.0)),
            2.0
        );
        assert_eq!(
            calc_roll([0.0; 3], Vec3::new(0.0, -150.0, 0.0), (4.0, 100.0)),
            4.0
        );
    }
}

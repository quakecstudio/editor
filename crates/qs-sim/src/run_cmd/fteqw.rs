// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_user.c, SV_PMTypeForClient, SV_RunCmd, SV_PostRunCmd, SVFTE_ExecuteClientMove, SV_Begin_Core
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, SV_SetSSQCInputs, SV_RunFullQCMovement, SV_SetEntityButtons, PF_runclientphys
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_phys.c, World_Physics_Frame

//! What only FTEQW does with a command that a client sends (FTEBI-21.40 to 21.46): the program's own
//! `SV_RunClientCommand` moves the player, or the command waits for the frame, or the engine moves
//! the player by [`crate::pmove`] whatever the game is.

use std::collections::BTreeSet;

use qc_builtins::fte::{Axes, Function};
use qc_edict::EdictNumber;
use qc_progs::Game;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, double_to_int, float_to_int, int_to_float};
use qs_units::{Bounds, DVec3, Vec3};

use super::around::Around;
use super::{MS_PER_SECOND, MSEC_CHOP, Met, Moved};
use crate::builtins::PARM0;
use crate::clients::{ClientId, ClientSlot, Lifecycle, Role, SlotKind};
use crate::collision::CONTENTS_EMPTY;
use crate::messages::Delivery;
use crate::physics::MoveType;
use crate::player::fteqw::PMF_LADDER;
use crate::player::motion::JUMP_SPEED;
use crate::player::{FL_WATERJUMP, UserCmd, angle_vectors, move_angle, wire_short};
use crate::pmove::{
    BUTTON_JUMP, Coordinates, DOWN, HALF, Kind, MoveCmd, MoveSettings, MoveVars, PlayerMove,
    PmoveGlobals,
};
use crate::protocol::SVC_SETANGLE;
use crate::server::{FL_ONGROUND, ServerCall};
use crate::settings::Setting;

/// `bound(0, timesincelast*1000, 250)`: the longest command of a client, in milliseconds.
const LONGEST: u32 = 250;
/// The one of a player who jumps out of the water.
const WATER_JUMP: f32 = 225.0;
/// `FL_JUMPRELEASED`.
pub(crate) const FL_JUMP_RELEASED: i32 = 1 << 12;
/// `PMF_JUMP_HELD`: the bit of `pmove_flags` of a player who still holds the jump button.
const PMF_JUMP_HELD: i32 = 1;
/// How far a player looks up and down, where `minpitch` and `maxpitch` are not set.
const MIN_PITCH: f32 = -70.0;
const MAX_PITCH: f32 = 80.0;
/// The most that `runstandardplayerphysics` reads of a move.
const MAX_MOVE: f32 = 32767.0;
/// The steps of a turn that the angles of a program's bot are cut to.
const BOT_STEPS: f32 = 65535.0;
const DEGREES: f32 = 360.0;
/// The brightness that a program of Hexen II's is told where it moves its players itself.
const DUMMY_LIGHT: f32 = 128.0;
/// How much of where a player looks shows in its model when it does not fall straight down.
const VIEW_SHARE: f64 = 0.333;
/// `(1u<<15)/8`: how far out a client can be told of in eighths of a unit.
const FARTHEST: f32 = 4096.0;
/// `sv_nqplayerphysics` 2: players move as Quake's do, and the client is not told so.
const QUIETLY: f32 = 2.0;

/// The fields of the buttons past the first three, and the bit of each (FTEBI-21.42).
const BUTTONS: [(&str, u32); 17] = [
    ("button3", 2),
    ("button4", 3),
    ("button5", 4),
    ("button6", 5),
    ("button7", 6),
    ("button8", 7),
    ("buttonuse", 8),
    ("buttonchat", 9),
    ("cursor_active", 10),
    ("button9", 11),
    ("button10", 12),
    ("button11", 13),
    ("button12", 14),
    ("button13", 15),
    ("button14", 16),
    ("button15", 17),
    ("button16", 18),
];

/// A command as the server keeps it, with what a program is told of it beside the move.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Command {
    pub(crate) cmd: MoveCmd,
    /// `sequence`: how many the client has sent.
    sequence: u32,
    /// `fservertime`: when the client's frame was, by the server's clock.
    server_time: f64,
    /// `lightlevel`.
    light_level: u8,
}

/// Whether a command moves its player as it comes, `isindependant`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Turn {
    /// The frame moves the player.
    #[default]
    Waits,
    /// It does.
    Now,
}

/// What the server keeps of the commands of a client (FTEBI-21.40).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Commands {
    /// `lastcmd`.
    pub(crate) last: Command,
    /// `lastruncmd`: when the last one ran, in milliseconds.
    ran: u32,
    /// The buttons that the last move left held, of a client that is not QuakeWorld's.
    pub(crate) oldbuttons: u8,
    /// Who moves the player.
    pub(crate) turn: Turn,
}

/// What others are told of a player that its commands move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MovedByCommands {
    /// `jump_held`.
    pub(crate) holds_jump: bool,
    /// How long ago its last one ran, in milliseconds.
    pub(crate) age: u8,
}

/// What a command may move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Play {
    /// The game goes on.
    On,
    /// It is paused, or the console holds it.
    Stopped,
}

impl<'m, 'a, 'p> ServerCall<'m, 'a, 'p> {
    /// Answers `function` when it is one that moves a player.
    pub(crate) fn player_builtin(&mut self, function: Function) -> Option<Result<(), RunError>> {
        match function {
            Function::Runclientphys => Some(self.runclientphys()),
            _ => None,
        }
    }

    /// `sv.time` in milliseconds.
    fn milliseconds(&self) -> u32 {
        u32::try_from(double_to_int(self.command_time() * MS_PER_SECOND)).unwrap_or(0)
    }

    fn commands_mut(&mut self, id: ClientId) -> Option<&mut Commands> {
        let slot = self.server.clients.get_mut(id)?;
        Some(&mut slot.fte.commands)
    }

    fn commands(&self, id: ClientId) -> Commands {
        let slot = self.server.clients.get(id);
        slot.map_or_default(|slot| slot.fte.commands)
    }

    /// `lastcmd`: the newest command of client `id`.
    pub(crate) fn last_command(&self, id: ClientId) -> MoveCmd {
        self.commands(id).last.cmd
    }

    /// The last command of client `id` has run.
    fn commands_ran(&mut self, id: ClientId) {
        let now = self.milliseconds();
        if let Some(commands) = self.commands_mut(id) {
            commands.ran = now;
        }
    }

    /// What others are told of client `id` when its commands move it.
    pub(crate) fn moved_by_commands(&self, id: ClientId) -> Option<MovedByCommands> {
        let commands = self.commands(id);
        let is_moved = commands.turn == Turn::Now || self.is_quiet();
        is_moved.then(|| {
            let slot = self.server.clients.get(id);
            let held = slot.map_or(0, ClientSlot::oldbuttons);
            let age = self.milliseconds().saturating_sub(commands.ran);
            MovedByCommands {
                holds_jump: held & BUTTON_JUMP != 0,
                age: u8::try_from(age).unwrap_or(u8::MAX),
            }
        })
    }

    /// Nothing is known of the commands of a client that is about to enter.
    pub(crate) fn forget_commands(&mut self, id: ClientId) {
        if let Some(commands) = self.commands_mut(id) {
            *commands = Commands::default();
        }
        self.commands_ran(id);
    }

    /// Whether a client that is no bot of the program's is in the slot.
    pub(crate) fn has_connection(&self, id: ClientId) -> bool {
        let slot = self.server.clients.get(id);
        slot.is_some_and(|slot| slot.kind != SlotKind::Bot)
    }

    /// Whether the program moves its players itself, in `SV_PlayerPhysics`.
    pub(crate) fn has_player_physics(&self) -> bool {
        self.function_named(b"SV_PlayerPhysics") != 0
    }

    /// Whether the program moves its players itself, by their commands.
    pub(crate) fn moves_by_commands(&self) -> bool {
        self.function_named(b"SV_RunClientCommand") != 0
    }

    /// A command that client `id` of a game of Quake's or Hexen II's sends (FTEBI-21.40).
    pub(crate) fn take_command(
        &mut self,
        id: ClientId,
        sent: &UserCmd,
        play: Play,
    ) -> Result<(), RunError> {
        let n = id.edict();
        let now = self.milliseconds();
        let was = self.commands(id);
        let msec = u8::try_from(now.saturating_sub(was.ran).min(LONGEST)).unwrap_or(u8::MAX);
        let moves = self.moves_left(id, [sent.forward, sent.side, sent.up].map(wire_short));
        let cmd = MoveCmd {
            msec,
            angles: sent.angles.map(|angle| move_angle(Game::QuakeWorld, angle)),
            moves,
            buttons: sent.buttons,
            impulse: sent.impulse,
        };
        self.read_hexen2_move(n, sent);
        let is_in_game = (self.server.clients.get(id)).is_some_and(ClientSlot::is_spawned);
        // "mod provides its own movement logic. this forces independance."
        let commands_move =
            self.moves_by_commands() || (!self.has_quake_players() && !self.has_player_physics());
        let turn = match play {
            Play::On if is_in_game && commands_move => Turn::Now,
            Play::On | Play::Stopped => Turn::Waits,
        };
        let server_time = self.command_time();
        if let Some(commands) = self.commands_mut(id) {
            commands.turn = turn;
            commands.last = Command {
                cmd,
                sequence: was.last.sequence.wrapping_add(1),
                server_time,
                light_level: sent.light_level,
            };
        }
        match turn {
            Turn::Now => {
                let role = self.role_of(id);
                self.run_cmd(id, role, cmd, &mut BTreeSet::new())?;
                self.commands_ran(id);
                self.post_run_cmd(id, role)
            }
            Turn::Waits => {
                self.leave_for_frame(id, cmd);
                Ok(())
            }
        }
    }

    /// Keeps of the command `cmd` what the frame that moves the player needs.
    fn leave_for_frame(&mut self, id: ClientId, cmd: MoveCmd) {
        let n = id.edict();
        // A frame that has no time for the player must not lose it.
        if cmd.impulse != 0 {
            self.set_float(n, "impulse", f32::from(cmd.impulse));
        }
        self.press_buttons(n, cmd.buttons);
        if let Some(commands) = self.commands_mut(id) {
            commands.last.cmd.buttons = 0;
        }
    }

    /// Whether the newest command of a QuakeWorld client's packet, `cmd`, runs as it comes.
    pub(super) fn take_packet(&mut self, id: ClientId, cmd: MoveCmd) -> Turn {
        let slot = self.server.clients.get(id);
        let is_bot = slot.is_some_and(|slot| slot.kind == SlotKind::Bot);
        let is_in_game = slot.is_some_and(ClientSlot::is_spawned);
        if self.server.paused {
            if cmd.impulse != 0 {
                self.set_float(id.edict(), "impulse", f32::from(cmd.impulse));
            }
            return Turn::Waits;
        }
        // FTEBI-33.12: a bot's are always run.
        let turn = if is_bot || (is_in_game && !self.has_quake_players()) {
            Turn::Now
        } else {
            Turn::Waits
        };
        let server_time = self.command_time();
        if let Some(commands) = self.commands_mut(id) {
            commands.turn = turn;
            commands.last = Command {
                cmd,
                sequence: commands.last.sequence.wrapping_add(1),
                server_time,
                light_level: 0,
            };
        }
        match turn {
            Turn::Now => {}
            Turn::Waits => {
                self.leave_for_frame(id, cmd);
                let moves = self.moves_left(id, cmd.moves);
                if let Some(commands) = self.commands_mut(id) {
                    commands.last.cmd.moves = moves;
                }
            }
        }
        turn
    }

    /// The end of a QuakeWorld client's packet whose commands have run.
    pub(super) fn end_packet(&mut self, id: ClientId, role: Role) -> Result<(), RunError> {
        self.commands_ran(id);
        if let Some(commands) = self.commands_mut(id) {
            commands.last.cmd.buttons = 0;
        }
        match role {
            Role::Player if self.has_player_physics() && self.has_connection(id) => Ok(()),
            Role::Player | Role::Spectator => self.post_run_cmd(id, role),
        }
    }

    /// The command of no time that ends a player's entry (FTEBI-21.58).
    pub(crate) fn command_at_rest(&mut self, id: ClientId) -> Result<(), RunError> {
        let angles = self.angles(id.edict(), "v_angle");
        let cmd = MoveCmd {
            angles: angles.map(|angle| move_angle(Game::QuakeWorld, angle)),
            ..MoveCmd::default()
        };
        let role = self.role_of(id);
        self.run_cmd(id, role, cmd, &mut BTreeSet::new())?;
        self.post_run_cmd(id, role)?;
        self.commands_ran(id);
        Ok(())
    }

    /// The frame of a player that commands move, when none has come: its last one goes on
    /// (FTEBI-21.45). FTE compares the time since then with -10 as a number without a sign, so that
    /// every time is long enough.
    pub(crate) fn run_idle_player(&mut self, id: ClientId) -> Result<(), RunError> {
        let frametime = self.server.frames.frametime;
        let now = self.milliseconds();
        let commands = self.commands(id);
        let cmd = MoveCmd {
            msec: u8::try_from(now.saturating_sub(commands.ran)).unwrap_or(u8::MAX),
            ..commands.last.cmd
        };
        let role = self.role_of(id);
        self.run_cmd(id, role, cmd, &mut BTreeSet::new())?;
        if let Some(commands) = self.commands_mut(id) {
            commands.last.cmd.impulse = 0;
        }
        self.post_run_cmd(id, role)?;
        self.commands_ran(id);
        self.set_frametime(frametime);
        Ok(())
    }

    /// `host_frametime`, and what the program has of it.
    pub(crate) fn set_frametime(&mut self, frametime: f64) {
        self.server.frames.frametime = frametime;
        self.set_global("frametime", Slot::from_f32(double_to_float(frametime)));
    }

    /// `SV_SetSSQCInputs`: the globals that a program reads a command from (FTEBI-21.41).
    pub(crate) fn set_inputs(&mut self, id: ClientId, cmd: MoveCmd) {
        let Command {
            sequence,
            server_time,
            light_level,
            ..
        } = self.commands(id).last;
        let sequence = int_to_float(i32::try_from(sequence).unwrap_or(i32::MAX));
        let lasts = f32::from(cmd.msec) / double_to_float(MS_PER_SECOND);
        for (name, value) in [
            ("input_sequence", sequence),
            ("input_timelength", lasts),
            ("input_impulse", f32::from(cmd.impulse)),
            ("input_servertime", double_to_float(server_time)),
            ("input_clienttime", 0.0),
            ("input_buttons", f32::from(cmd.buttons)),
            ("input_weapon", 0.0),
            ("input_lightlevel", f32::from(light_level)),
            ("input_cursor_entitynumber", 0.0),
        ] {
            self.set_named_global(name, [Slot::from_f32(value)]);
        }
        for (name, values) in [
            ("input_angles", cmd.angles),
            ("input_movevalues", cmd.moves.map(f32::from)),
            ("input_cursor_screen", Vec3::ZERO.get()),
            ("input_cursor_trace_start", Vec3::ZERO.get()),
            ("input_cursor_trace_endpos", Vec3::ZERO.get()),
        ] {
            self.set_named_global(name, values.map(Slot::from_f32));
        }
        // No player here wears a headset.
        for device in ["head", "left", "right"] {
            for name in ["status", "weapon"] {
                self.set_named_global(&format!("input_{device}_{name}"), [Slot::ZERO]);
            }
            for name in ["origin", "velocity", "angles", "avelocity"] {
                self.set_named_global(
                    &format!("input_{device}_{name}"),
                    Vec3::ZERO.get().map(Slot::from_f32),
                );
            }
        }
    }

    /// `SV_SetEntityButtons`'s own part: the buttons that Quake has no field for (FTEBI-21.42).
    pub(super) fn press_fte_buttons(&mut self, n: usize, bits: u8) {
        let down = |bit: u32| {
            let is_down = u32::from(bits) & (1 << bit) != 0;
            if is_down { 1.0 } else { 0.0 }
        };
        match self.game() {
            Game::QuakeWorld if self.is_on("pr_allowbutton1") => {
                self.set_float(n, "button1", down(2));
            }
            Game::Quake | Game::QuakeWorld | Game::Hexen2 => {}
        }
        for (name, bit) in BUTTONS {
            self.set_progs_field(n, name, Slot::from_f32(down(bit)));
        }
    }

    /// What a command does to the player of a client before it turns its model, whoever moves it
    /// then.
    pub(super) fn wish_to_move(&mut self, id: ClientId, cmd: MoveCmd) {
        let n = id.edict();
        if self.has_connection(id) {
            let moves = Vec3::from(cmd.moves.map(f32::from));
            self.set_progs_vector(n, "movement", moves);
        }
        self.check_velocity(n);
    }

    /// The model of a player as it looks (FTEBI-21.44).
    pub(super) fn face_as_it_moves(&mut self, n: usize) {
        if self.float(n, "health") <= 0.0 || self.float(n, "movetype") == 0.0 {
            return;
        }
        if self.movetype(n) == MoveType::SixDegrees {
            let [pitch, yaw, roll] = self.angles(n, "v_angle");
            let sign = self.server.builtins.engine().mesh_signs().pitch();
            self.set_angles(n, "angles", [pitch * sign, yaw, roll]);
        } else {
            self.show_view(n);
        }
    }

    /// The rest of FTE's `SV_RunCmd` (FTEBI-21.44): a program with `SV_PlayerPhysics` moves its
    /// players itself, and the engine moves every other.
    pub(super) fn run_fte_cmd(
        &mut self,
        id: ClientId,
        role: Role,
        (cmd, frametime): (MoveCmd, f64),
        touched: &mut BTreeSet<usize>,
    ) -> Result<(), RunError> {
        let n = id.edict();
        self.server.frames.frametime = frametime;
        self.wish_to_move(id, cmd);
        self.face_as_it_moves(n);
        let cmd = match role {
            Role::Player => {
                self.set_frametime(frametime);
                if self.has_player_physics() {
                    self.set_time(self.command_time());
                    return self.run_fte_client(id, frametime);
                }
                self.fade_punch(n, frametime);
                self.before_move(n)?;
                self.bots_own(id, cmd)
            }
            Role::Spectator => {
                self.fade_punch(n, frametime);
                cmd
            }
        };
        let moved = self.fte_player_move(id, cmd)?;
        if let Some(slot) = self.server.clients.get_mut(id) {
            slot.set_oldbuttons(moved.oldbuttons);
        }
        self.leave_player(id, cmd, &moved)?;
        match role {
            Role::Player => self.touch_what_it_met(n, &moved, touched),
            Role::Spectator => {
                self.set_vector(n, "velocity", moved.velocity);
                Ok(())
            }
        }
    }

    /// `physicstime`: how far the frames have come, which a command of a QuakeWorld client is ahead
    /// of.
    pub(crate) fn physics_time(&self) -> f64 {
        match self.game() {
            Game::QuakeWorld => self.server.frames.ran_to,
            Game::Quake | Game::Hexen2 => self.clock(),
        }
    }

    /// What a level keeps of the settings that only FTE has (FTEBI-21.60, FTEBI-21.61).
    pub(super) fn level_settings(&self) -> MoveSettings {
        let coordinates = match self.number_when_set("sv_bigcoords") {
            Some(0.0) => Coordinates::Eighths,
            Some(_) => Coordinates::Any,
            None if self.is_spread_out() => Coordinates::Any,
            None => Coordinates::Eighths,
        };
        MoveSettings {
            coordinates,
            ..MoveSettings::of_level(|name| self.number_when_set(name))
        }
    }

    /// Whether an entity is further out than a client can be told of in eighths.
    fn is_spread_out(&self) -> bool {
        let count = self.vm.machine_view().edicts().num_edicts();
        (1..count).any(|n| {
            let place = self.vector(n, "origin").get();
            place.iter().any(|part| part.abs() > FARTHEST)
        })
    }

    /// Runs `function` of the program's, when it has it, with `self` the player and `time` that of
    /// the command.
    fn run_for(&mut self, function: i32, n: usize) -> Result<(), RunError> {
        self.set_time(self.command_time());
        let value = self.value_of(n);
        self.set_global("self", Slot::from_i32(value));
        if function == 0 {
            return Ok(());
        }
        self.run(function)
    }

    /// `WPhys_RunThink` with `now` as the time of the frame.
    fn think_at(&mut self, n: usize, now: f64) -> Result<(), RunError> {
        let frame = self.clock();
        self.server.builtins.engine_mut().clock = now;
        let ran = self.run_think(n, self.server.frames.frametime);
        self.server.builtins.engine_mut().clock = frame;
        ran.map(drop)
    }

    /// `SV_RunFullQCMovement`: the program moves the player itself, when it has
    /// `SV_RunClientCommand` (FTEBI-21.43). Whether it has.
    pub(super) fn run_programs_command(
        &mut self,
        id: ClientId,
        cmd: MoveCmd,
    ) -> Result<bool, RunError> {
        let n = id.edict();
        self.set_progs_field(n, "idealpitch", Slot::ZERO);
        self.set_inputs(id, cmd);
        let mover = self.function_named(b"SV_RunClientCommand");
        if mover == 0 {
            return Ok(false);
        }
        if self.has_connection(id) && self.float(n, "fixangle") == 0.0 {
            self.set_angles(n, "v_angle", cmd.angles);
        }
        let looked = self.angles(n, "v_angle");
        match self.game() {
            Game::Hexen2 => self.set_float(n, "light_level", DUMMY_LIGHT),
            Game::Quake | Game::QuakeWorld => {}
        }
        self.press_buttons(n, cmd.buttons);
        if cmd.impulse != 0 {
            self.set_float(n, "impulse", f32::from(cmd.impulse));
        }
        self.wish_to_move(id, cmd);
        if self.float(n, "health") > 0.0 {
            self.show_view(n);
        }
        self.run_for(self.global("PlayerPreThink").as_i32(), n)?;
        // Its think is by the frame's clock, which that of a player the engine moves is not.
        self.think_at(n, self.physics_time())?;
        let value = self.value_of(n);
        self.set_global("self", Slot::from_i32(value));
        self.run(mover)?;
        if self.float(n, "fixangle") == 0.0 {
            self.turn_client(id, looked, self.angles(n, "v_angle"))?;
        }
        Ok(true)
    }

    /// Tells a client to look `to` when the program or a portal turned its player away `from`
    /// where it looked.
    fn turn_client(&mut self, id: ClientId, from: [f32; 3], to: [f32; 3]) -> Result<(), RunError> {
        if Vec3::from(from) == Vec3::from(to) || !self.has_connection(id) {
            return Ok(());
        }
        self.tell_view(id, to)
    }

    /// `SV_SendFixAngle` for a client that has just entered (FTEBI-21.58): where the program has it
    /// look, which is then done with.
    pub(crate) fn start_view(&mut self, id: ClientId) -> Result<(), RunError> {
        let n = id.edict();
        let turned = self.float(n, "fixangle") != 0.0;
        let angles = self.angles(n, if turned { "angles" } else { "v_angle" });
        self.set_float(n, "fixangle", 0.0);
        if self.has_connection(id) {
            self.tell_view(id, angles)
        } else {
            Ok(())
        }
    }

    /// Tells client `id` to look `to`.
    fn tell_view(&mut self, id: ClientId, to: [f32; 3]) -> Result<(), RunError> {
        let mut wire = to;
        let message = self.message_of(|message| {
            message.write_byte(SVC_SETANGLE);
            for angle in to {
                message.write_angle(angle);
            }
            let protocol = message.protocol();
            wire = to.map(|angle| protocol.wire_angle(angle));
        });
        if let Some(slot) = self.server.clients.get_mut(id) {
            slot.set_angle = Some(wire);
        }
        self.send(id, Delivery::Reliable, &message)
    }

    /// `PlayerPreThink` and the think of a player that a command moves (FTEBI-21.44). A program of
    /// Quake's jumps in it, which the move does itself, so the jump is taken back.
    pub(super) fn before_move(&mut self, n: usize) -> Result<(), RunError> {
        let now = self.command_time();
        let prethink = self.global("PlayerPreThink").as_i32();
        match self.game() {
            Game::QuakeWorld => {
                self.run_for(prethink, n)?;
                return self.think_at(n, now);
            }
            Game::Quake | Game::Hexen2 => {}
        }
        let rising = self.vector(n, "velocity").z();
        let released = |flags: i32| flags & FL_JUMP_RELEASED != 0;
        let could_jump = released(self.flags(n)) && self.flags(n) & FL_ONGROUND != 0;
        let teleport = self.float(n, "teleport_time");
        if f64::from(teleport) > now {
            self.set_flags(n, self.flags(n) | FL_WATERJUMP);
        }
        self.run_for(prethink, n)?;
        let velocity = self.vector(n, "velocity");
        #[expect(
            clippy::float_cmp_const,
            reason = "spec FTEBI-21.44: FTE looks for just 225"
        )]
        let leaves_water = velocity.z() == WATER_JUMP;
        if leaves_water && f64::from(self.float(n, "teleport_time")) > now {
            self.set_vector(n, "velocity", velocity.with_z(rising));
        }
        self.set_flags(n, self.flags(n) & !FL_WATERJUMP);
        self.set_float(n, "teleport_time", teleport);
        if could_jump && !released(self.flags(n)) {
            let velocity = self.vector(n, "velocity");
            self.set_vector(n, "velocity", velocity.with_z(velocity.z() - JUMP_SPEED));
        }
        self.think_at(n, now)
    }

    /// The command of a bot of the program's, whose `PlayerPreThink` says how it moves.
    pub(super) fn bots_own(&self, id: ClientId, cmd: MoveCmd) -> MoveCmd {
        if self.has_connection(id) {
            return cmd;
        }
        let n = id.edict();
        let angle = |angle: f32| {
            let steps = float_to_int(angle * (BOT_STEPS / DEGREES));
            let [low, high, ..] = steps.to_le_bytes();
            let steps = f64::from(i16::from_le_bytes([low, high]));
            double_to_float(steps * (super::DEGREES / super::ANGLE16_STEPS))
        };
        MoveCmd {
            angles: self.angles(n, "v_angle").map(angle),
            moves: self.progs_vector(n, "movement").get().map(wire_short),
            ..cmd
        }
    }

    /// `SV_PMTypeForClient`: how entity `n`, the player of `id` when it is a client's, moves.
    fn kind_of(&mut self, id: Option<ClientId>, n: usize) -> Kind {
        let is_dead = self.float(n, "health") <= 0.0;
        let cvars = &self.server.builtins.engine().cvars;
        if cvars.value("sv_brokenmovetypes").unwrap_or(0.0) != 0.0 {
            return match id.map(|id| self.role_of(id)) {
                Some(Role::Spectator) => match self.game() {
                    Game::QuakeWorld => Kind::OldSpectator,
                    Game::Quake | Game::Hexen2 => Kind::Spectator,
                },
                Some(Role::Player) | None if is_dead => Kind::Dead,
                Some(Role::Player) | None => Kind::Normal,
            };
        }
        if self.has_quake_players() && !self.is_quiet() {
            return Kind::Still;
        }
        match self.movetype(n) {
            MoveType::Noclip => match (id, self.game()) {
                // A client of QuakeWorld's own protocol knows only the old way.
                (None, _) | (Some(_), Game::QuakeWorld) => Kind::OldSpectator,
                (Some(_), Game::Quake | Game::Hexen2) => Kind::Spectator,
            },
            MoveType::WallWalk => Kind::WallWalk,
            MoveType::SixDegrees => Kind::SixDegrees,
            MoveType::Fly | MoveType::FlyWorldOnly => Kind::Fly,
            MoveType::None => Kind::Still,
            _ if id.is_some() && is_dead => Kind::Dead,
            _ => Kind::Normal,
        }
    }

    fn is_quiet(&self) -> bool {
        let cvars = &self.server.builtins.engine().cvars;
        let value = cvars.value("sv_nqplayerphysics").unwrap_or(0.0);
        float_to_int(value) == float_to_int(QUIETLY)
    }

    /// `movevars` for a player with this gravity scale and top speed.
    fn move_vars(&self, (entgravity, maxspeed): (f32, f32)) -> MoveVars {
        MoveVars {
            entgravity,
            maxspeed,
            ..self.server.movevars
        }
    }

    /// Reads the settings that every command of a client reads again. They are then those of
    /// `runstandardplayerphysics` too, which reads none itself (FTEBI-21.46).
    fn read_settings(&mut self) {
        let level = self.server.movevars.settings;
        self.server.movevars.settings = level.with(|name| self.number_when_set(name));
    }

    /// The gravity scale and the top speed of the fields of entity `n`.
    fn own_pace(&self, n: usize) -> (f32, f32) {
        let own = |name: &str, otherwise: f32| {
            let value = self.progs_float(n, name);
            if value == 0.0 { otherwise } else { value }
        };
        let speed = own("maxspeed", self.setting(Setting::MaxSpeed));
        (own("gravity", 1.0), self.hasted(n, speed))
    }

    /// `host_client->entgravity` and `host_client->maxspeed`.
    pub(crate) fn pace(&self, id: ClientId) -> (f32, f32) {
        let slot = self.server.clients.get(id);
        match slot.map(ClientSlot::lifecycle) {
            Some(Lifecycle::QuakeWorld(client)) => (client.entgravity, client.maxspeed),
            Some(Lifecycle::Quake(_) | Lifecycle::Hexen2(_)) | None => self.own_pace(id.edict()),
        }
    }

    /// `speed` times the player's `hasted`, when it has one.
    pub(crate) fn hasted(&self, n: usize, speed: f32) -> f32 {
        let hasted = self.progs_float(n, "hasted");
        if hasted == 0.0 { speed } else { speed * hasted }
    }

    /// The time that `teleport_time` is counted from in a move: a program for QuakeWorld has the
    /// time that is left in it.
    fn jump_clock(&self) -> f64 {
        match self.game() {
            Game::QuakeWorld => 0.0,
            Game::Quake | Game::Hexen2 => self.command_time(),
        }
    }

    /// `safeorigin`, which a program for QuakeWorld does not have.
    fn safe_place(&self, n: usize) -> Option<Vec3> {
        match self.game() {
            Game::QuakeWorld => None,
            Game::Quake | Game::Hexen2 => Some(self.vector(n, "oldorigin")),
        }
    }

    /// `PM_PlayerMove` for entity `n` by the command `cmd` and `vars`, for each part of it that
    /// `parts` gives the length of, with `after` once each is done.
    fn fte_move(
        &mut self,
        n: usize,
        start: Start,
    ) -> Result<PlayerMove<Around<'_, 'm, 'a, 'p>>, RunError> {
        let origin = self.vector(n, "origin");
        let size = Bounds::new(self.vector(n, "mins"), self.vector(n, "maxs"));
        let velocity = self.vector(n, "velocity");
        let waterjumptime =
            double_to_float(f64::from(self.float(n, "teleport_time")) - self.jump_clock());
        let onground = (self.flags(n) & FL_ONGROUND != 0).then_some(0);
        let safe = self.safe_place(n);
        let around = Around::new(self, n, origin)?;
        let mut pm = PlayerMove::new(around, &PmoveGlobals::default());
        pm.vars = start.vars;
        pm.cmd = start.cmd;
        pm.kind = start.kind;
        pm.size = size;
        pm.origin = origin;
        pm.angles = start.angles;
        pm.velocity = velocity;
        pm.down = start.down;
        pm.safe = safe;
        pm.oldbuttons = start.oldbuttons;
        pm.waterjumptime = waterjumptime;
        pm.watertype = CONTENTS_EMPTY;
        pm.onground = onground;
        Ok(pm)
    }

    /// The player's move in FTE, from its entity and its client (FTEBI-21.44).
    pub(super) fn fte_player_move(
        &mut self,
        id: ClientId,
        cmd: MoveCmd,
    ) -> Result<Moved, RunError> {
        let n = id.edict();
        let on_foot = float_to_int(self.progs_float(n, "pmove_flags")) & !PMF_LADDER;
        self.set_progs_field(n, "pmove_flags", Slot::from_f32(int_to_float(on_foot)));
        let kind = self.kind_of(Some(id), n);
        self.read_settings();
        let slot = self.server.clients.get(id);
        let start = Start {
            cmd,
            kind,
            vars: self.move_vars(self.pace(id)),
            angles: self.angles(n, "v_angle"),
            down: self.gravity_way(n),
            oldbuttons: slot.map_or(0, ClientSlot::oldbuttons),
        };
        let mut pm = self.fte_move(n, start)?;
        pm.player_move()?;
        Ok(Moved::from(&pm))
    }

    /// What the move `moved` of the command `cmd` leaves of a player, but for its velocity
    /// (FTEBI-21.44).
    pub(super) fn leave_player(
        &mut self,
        id: ClientId,
        cmd: MoveCmd,
        moved: &Moved,
    ) -> Result<(), RunError> {
        let n = id.edict();
        self.turn_client(id, cmd.angles, moved.angles)?;
        let clock = self.jump_clock();
        match self.game() {
            Game::Quake | Game::Hexen2 if moved.waterjumptime == 0.0 => {}
            Game::Quake | Game::Hexen2 | Game::QuakeWorld => {
                let until = double_to_float(f64::from(moved.waterjumptime) + clock);
                self.set_float(n, "teleport_time", until);
            }
        }
        if moved.oldbuttons & BUTTON_JUMP != 0 && self.is_on("pm_autobunny") {
            // The program must see the button come up, to play the sound of the next jump.
            self.set_flags(n, self.flags(n) | FL_JUMP_RELEASED);
        }
        self.put_player(n, moved);
        if self.float(n, "fixangle") != 0.0 {
            return Ok(());
        }
        let mut view = moved.angles;
        let falls_as_world = self.progs_vector(n, "gravitydir").is_zero();
        if falls_as_world && self.movetype(n) == MoveType::Walk {
            let least = self.number_when_set("minpitch").unwrap_or(MIN_PITCH);
            let most = self.number_when_set("maxpitch").unwrap_or(MAX_PITCH);
            if view[0] < least {
                view[0] = least;
            }
            if view[0] > most {
                view[0] = most;
            }
        }
        self.set_angles(n, "v_angle", view);
        if let Some(angles) = self.angles_on_wall(view, moved.down) {
            self.set_angles(n, "angles", angles);
        }
        Ok(())
    }

    /// The angles of the model of a player that looks along `view` and whose way down is `down`,
    /// when that is not the world's (FTEBI-21.56).
    fn angles_on_wall(&self, view: [f32; 3], down: Vec3) -> Option<[f32; 3]> {
        if down.is_zero() || down == DOWN {
            return None;
        }
        let (view, _, _) = angle_vectors(view);
        let up = -down;
        let (right, _) = view.cross(up).normalize();
        let ahead = up.cross(right);
        let (from, to) = (DVec3::from(ahead), DVec3::from(view - ahead));
        let ahead = from.scaled_add(VIEW_SHARE, to).to_f32();
        let axes = [ahead.get(), (-right).get(), right.cross(ahead).get()];
        let signs = self.server.builtins.engine().mesh_signs();
        Some(Axes::of_directions(axes).mesh_angles(signs))
    }

    /// The touches of a move, each entity's once a command, and the player's own of it
    /// (FTEBI-21.44). A program of Quake's has the speed that it met each thing at, until all have
    /// been touched.
    pub(super) fn touch_what_it_met(
        &mut self,
        n: usize,
        moved: &Moved,
        touched: &mut BTreeSet<usize>,
    ) -> Result<(), RunError> {
        let keeps_speed = match self.game() {
            Game::QuakeWorld => false,
            Game::Quake | Game::Hexen2 => true,
        };
        let mut known = self.vector(n, "velocity");
        if !keeps_speed {
            self.set_vector(n, "velocity", moved.velocity);
        }
        self.link_and_touch(n)?;
        for met in &moved.met {
            self.shove(n, met.ent);
            if !met.touches || !touched.insert(met.ent) {
                continue;
            }
            if self.function(met.ent, "touch") != 0 {
                if keeps_speed && self.vector(n, "velocity") == known {
                    known = met.velocity;
                    self.set_vector(n, "velocity", known);
                }
                self.run_touch(met.ent, n)?;
            }
            if self.function(n, "touch") != 0 && !self.is_free(met.ent) {
                self.run_touch(n, met.ent)?;
            }
        }
        if keeps_speed && self.vector(n, "velocity") == known {
            self.set_vector(n, "velocity", moved.velocity);
        }
        Ok(())
    }

    /// `SVPR_Event_Touch` with no trace: the `touch` of `ent`, which `other` touches.
    fn run_touch(&mut self, ent: usize, other: usize) -> Result<(), RunError> {
        let (old_self, old_other) = (self.global("self"), self.global("other"));
        let (value, by) = (self.value_of(ent), self.value_of(other));
        self.set_global("self", Slot::from_i32(value));
        self.set_global("other", Slot::from_i32(by));
        self.set_time(self.physics_time());
        self.run(self.function(ent, "touch"))?;
        self.set_global("self", old_self);
        self.set_global("other", old_other);
        Ok(())
    }

    /// `sv_pushplayers`: a player that runs into another pushes it.
    fn shove(&mut self, n: usize, other: usize) {
        let cvars = &self.server.builtins.engine().cvars;
        let strength = cvars.value("sv_pushplayers").unwrap_or(0.0);
        if strength == 0.0 || self.client_of(other).is_none() {
            return;
        }
        let (way, _) = (self.vector(other, "origin") - self.vector(n, "origin")).normalize();
        let (going, _) = self.vector(n, "velocity").normalize();
        let velocity = self.vector(other, "velocity");
        let shoved = velocity.scaled_add(strength * going.dot(way), way);
        self.set_vector(other, "velocity", shoved);
    }

    /// `PF_runclientphys`, `runstandardplayerphysics` (FTEBI-21.46): the engine's move of an entity
    /// by the command that the `input_` globals have.
    fn runclientphys(&mut self) -> Result<(), RunError> {
        let n = self.vm.parm_edict(PARM0)?;
        let entity = EdictNumber::new(n);
        if self
            .vm
            .machine_view()
            .is_protected(entity, self.vm.server())
        {
            return self.con_printf(b"runplayerphysics called on read-only entity\n");
        }
        let id = self.client_of(n);
        let number = |call: &Self, name| call.named_global(name).as_f32();
        let vector = |call: &Self, name| call.named_global_vector(name).unwrap_or(Vec3::ZERO);
        let lasts = f64::from(number(self, "input_timelength")) * MS_PER_SECOND + HALF;
        let mut left = u32::try_from(double_to_int(lasts)).unwrap_or(0);
        let angles = vector(self, "input_angles").get();
        let moves = vector(self, "input_movevalues").get();
        let [buttons, ..] = float_to_int(number(self, "input_buttons")).to_le_bytes();
        let flags = float_to_int(self.progs_float(n, "pmove_flags"));
        let start = Start {
            cmd: MoveCmd {
                msec: 0,
                angles: angles.map(|angle| move_angle(Game::QuakeWorld, angle)),
                moves: moves.map(|part| wire_short(part.clamp(-MAX_MOVE, MAX_MOVE))),
                buttons,
                impulse: 0,
            },
            kind: self.kind_of(id, n),
            vars: self.move_vars(self.own_pace(n)),
            angles,
            down: self.progs_vector(n, "gravitydir"),
            oldbuttons: if flags & PMF_JUMP_HELD == 0 {
                0
            } else {
                BUTTON_JUMP
            },
        };
        if let Some(id) = id {
            self.commands_ran(id);
        }
        let clock = self.jump_clock();
        let mut touched = BTreeSet::new();
        let mut pm = self.fte_move(n, start)?;
        while left != 0 {
            let part = left.min(MSEC_CHOP.into());
            left = left.saturating_sub(part);
            pm.cmd.msec = u8::try_from(part).unwrap_or(MSEC_CHOP);
            pm.player_move()?;
            let moved = Moved::from(&pm);
            let on_ladder = pm.on_ladder;
            let call = pm.around.call();
            if let Some(slot) = id.and_then(|id| call.server.clients.get_mut(id)) {
                slot.set_oldbuttons(moved.oldbuttons);
            }
            let held = if moved.oldbuttons & BUTTON_JUMP == 0 {
                0
            } else {
                PMF_JUMP_HELD
            };
            let flags = held | if on_ladder { PMF_LADDER } else { 0 };
            call.set_progs_field(n, "pmove_flags", Slot::from_f32(int_to_float(flags)));
            let until = double_to_float(clock + f64::from(moved.waterjumptime));
            call.set_float(n, "teleport_time", until);
            call.put_player(n, &moved);
            call.set_vector(n, "velocity", moved.velocity);
            call.set_angles(n, "v_angle", moved.angles);
            call.link_and_touch(n)?;
            for Met { ent, .. } in moved.met.iter().filter(|met| met.touches) {
                if call.function(*ent, "touch") != 0 && touched.insert(*ent) {
                    call.run_touch(*ent, n)?;
                }
            }
        }
        Ok(())
    }
}

/// What a move begins with that its entity does not say alone.
#[derive(Clone, Copy)]
struct Start {
    cmd: MoveCmd,
    kind: Kind,
    vars: MoveVars,
    angles: [f32; 3],
    down: Vec3,
    oldbuttons: u8,
}

#[cfg(test)]
mod tests;

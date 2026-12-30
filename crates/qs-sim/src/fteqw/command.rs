// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_user.c, SV_PMTypeForClient, SV_PreRunCmd, SV_RunCmd, SV_PostRunCmd, SVFTE_ExecuteClientMove, SV_SetUpClientEdict
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, SV_SetSSQCInputs, SV_RunFullQCMovement, SV_SetEntityButtons, PF_runclientphys
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_phys.c, World_Physics_Frame

//! What FTEQW does with a command that a client sends (FTEBI-21.40 to 21.45): the program's own
//! `SV_RunClientCommand` moves the player, or the engine does by QuakeWorld's rules, or the
//! command waits for the frame, which moves it by NetQuake's.

use std::collections::BTreeSet;

use qc_progs::Game;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qs_units::Vec3;

use super::contents::{Contents, LeafContents};
use super::physics::After;
use super::pmove::{EdgeLook, Kind, MoveVars, PlayerMove, WallJump};
use crate::HALF;
use crate::clients::{ClientId, ClientSlot, Role, SlotKind};
use crate::physics::MoveType;
use crate::player::{FL_WATERJUMP, MODEL_PITCH, MODEL_ROLL, UserCmd, move_angle, wire_short};
use crate::protocol::SVC_SETANGLE;
use crate::server::{FL_ONGROUND, ServerCall};
use crate::settings::Setting;

/// The milliseconds of a second.
const MS: f64 = 1000.0;
/// The longest command, in milliseconds, that is not run as two.
const LONGEST: u32 = 50;
/// The most milliseconds that the frame moves a player for that sent no command.
const LONGEST_IDLE: u32 = 255;
/// The fewest: a player that has waited less waits for the next frame.
const SHORTEST_IDLE: u32 = 12;
/// The most that a bot of a QuakeWorld program is moved for at once.
const LONGEST_BOT: u32 = 250;
/// `host_frametime` of a command, at most.
const MAX_FRAMETIME: f64 = 0.1;
/// The upward speed that a program gives a player who jumps, which the move does itself.
const JUMP: f32 = 270.0;
/// The one of a player who jumps out of the water.
const WATER_JUMP: f32 = 225.0;
/// `FL_JUMPRELEASED`.
const FL_JUMP_RELEASED: i32 = 1 << 12;
/// `PMF_JUMP_HELD`: the bit of `pmove_flags` of a player who still holds the jump button.
pub(super) const PMF_JUMP_HELD: i32 = 1;
/// How far a player looks up and down, where `minpitch` and `maxpitch` are not set.
const MIN_PITCH: f32 = -70.0;
const MAX_PITCH: f32 = 80.0;
/// The most that `runstandardplayerphysics` reads of a move.
const MAX_MOVE: f32 = 32767.0;
/// The degrees of a turn; the steps of one that a bot's angle is cut to, and those of a command's.
const DEGREES: f32 = 360.0;
const BOT_STEPS: f32 = 65535.0;
const COMMAND_STEPS: f64 = 65536.0;
/// The brightness Hexen II's program is told where the engine does not look.
const DUMMY_LIGHT: f32 = 128.0;
/// How much of where a player looks shows in its model when it does not fall straight down.
const VIEW_SHARE: f64 = 0.333;
/// The edge friction where `pm_edgefriction` is not set, and the like of `pm_watersinkspeed` and
/// `pm_flyfriction`.
const EDGE_FRICTION: f32 = 2.0;
const SINK_SPEED: f32 = 60.0;
const FLY_FRICTION: f32 = 4.0;
/// `sv_nqplayerphysics` 2: players move as NetQuake's do, and are said not to.
const QUIETLY: i32 = 2;
/// `pm_walljump` 2.
const PINBALL: i32 = 2;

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

/// `usercmd_t`: a command as the server keeps it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Command {
    pub(super) cmd: UserCmd,
    /// `sequence`: how many the client has sent.
    sequence: u32,
    /// `msec`: how long it lasts.
    pub(super) msec: u32,
    /// `fservertime`: when the client's frame was, by the server's clock.
    server_time: f64,
}

/// What the server keeps of a client that has sent a command.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Commanded {
    /// `lastcmd`.
    last: Command,
    /// `lastruncmd`: when its last command ran, in milliseconds.
    ran: u32,
    /// `jump_held`: whether the player still holds the button of its last jump.
    pub(super) jump_held: bool,
    /// `isindependant`: whether its commands move its player as they come.
    independent: bool,
}

/// How the player of a client moves, as the others are told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Moved {
    /// `jump_held`.
    pub(super) holds_jump: bool,
    /// How long ago its last command ran, in milliseconds.
    pub(super) age: u8,
}

/// How fast the player of a move may go, and how hard it is pulled down.
pub(super) struct Pace {
    pub(super) top_speed: f32,
    pub(super) pull: f32,
}

/// `pmove.cmd.msec`: how long a move lasts, which is never long.
fn lasting(msec: u32) -> f32 {
    f32::from(u16::try_from(msec).unwrap_or(u16::MAX))
}

/// An angle that a program gives its bot, as a command has it.
fn bot_angle(angle: f32) -> f32 {
    let steps = float_to_int(angle * (BOT_STEPS / DEGREES));
    let [low, high, ..] = steps.to_le_bytes();
    let short = f64::from(i16::from_le_bytes([low, high]));
    double_to_float(short * (f64::from(DEGREES) / COMMAND_STEPS))
}

impl ServerCall<'_, '_, '_> {
    /// How client `id` moves, when its commands move its player, or the server is to say so
    /// (FTENET-3.2).
    pub(super) fn moved_by_commands(&self, id: ClientId) -> Option<Moved> {
        let client = self.server.fteqw.clients.get(&id).copied();
        let client = client.unwrap_or_default();
        (client.independent || self.is_quiet()).then(|| Moved {
            holds_jump: client.jump_held,
            age: u8::try_from(self.milliseconds().saturating_sub(client.ran)).unwrap_or(u8::MAX),
        })
    }

    /// `lastcmd` of a client: one that asks for nothing when it has sent none.
    pub(super) fn last_command(&self, id: ClientId) -> Command {
        let client = self.server.fteqw.clients.get(&id);
        client.map_or_default(|client| client.last)
    }

    fn commanded(&mut self, id: ClientId) -> &mut Commanded {
        self.server.fteqw.clients.entry(id).or_default()
    }

    /// `sv.time` in milliseconds.
    fn milliseconds(&self) -> u32 {
        let ms = self.server.fteqw.time * MS;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "spec FTEBI-21.40: `unsigned int curtime = sv.time*1000`"
        )]
        let whole = ms as u32;
        whole
    }

    /// `SV_SetUpClientEdict`'s end: what a player begins with that a program may change.
    pub(crate) fn set_up_player(&mut self, n: usize) {
        let speed = self.setting(Setting::MaxSpeed);
        self.set_extra(n, "gravity", 1.0);
        self.set_extra(n, "maxspeed", speed);
        self.set_float(n, "movetype", MoveType::Noclip.to_float());
        self.set_float(n, "frags", 0.0);
        if let Some(id) = ClientId::of_edict(n) {
            let ran = self.milliseconds();
            let client = self.commanded(id);
            *client = Commanded {
                ran,
                ..Commanded::default()
            };
        }
    }

    /// The move of a client of a NetQuake or Hexen II program, as FTEQW's client sends it.
    pub(crate) fn move_fteqw(
        &mut self,
        id: ClientId,
        cmd: &UserCmd,
        time: f64,
    ) -> Result<(), RunError> {
        let cmd = UserCmd {
            angles: cmd.angles.map(|angle| move_angle(Game::QuakeWorld, angle)),
            forward: wire_short(cmd.forward),
            side: wire_short(cmd.side),
            up: wire_short(cmd.up),
            ..*cmd
        };
        self.command_fteqw(id, cmd, time)
    }

    /// A command of a client that is in the game, which came before the frame that ends at
    /// `time` (FTEBI-21.40).
    pub(crate) fn command_fteqw(
        &mut self,
        id: ClientId,
        mut cmd: UserCmd,
        time: f64,
    ) -> Result<(), RunError> {
        self.server.fteqw.time = time;
        self.answer_prompt(id, &mut cmd);
        let now = self.milliseconds();
        let independent = !self.is_moved_by_frames(id);
        let n = id.edict();
        self.read_hexen2_move(n, &cmd);
        let client = self.commanded(id);
        let msec = now.saturating_sub(client.ran);
        client.last = Command {
            cmd,
            sequence: client.last.sequence.wrapping_add(1),
            msec,
            server_time: time,
        };
        client.independent = independent;
        let command = client.last;
        if !independent {
            // A frame that has no time for the player must not lose it.
            if cmd.impulse != 0 {
                self.set_float(n, "impulse", f32::from(cmd.impulse));
            }
            self.set_buttons(n, u32::from(cmd.buttons));
            let now = self.milliseconds();
            let client = self.commanded(id);
            client.ran = now;
            client.last.cmd.buttons = 0;
            return Ok(());
        }
        if msec == 0 {
            return Ok(());
        }
        self.run_command(id, command, &mut BTreeSet::new())?;
        self.commanded(id).ran = now;
        self.end_command(id)
    }

    /// The command of no time that ends a player's entry (FTEBI-21.58).
    pub(super) fn command_at_rest(&mut self, id: ClientId) -> Result<(), RunError> {
        let angles = self.angles(id.edict(), "v_angle");
        let cmd = UserCmd {
            angles: angles.map(|angle| move_angle(Game::QuakeWorld, angle)),
            ..UserCmd::default()
        };
        let command = Command {
            cmd,
            ..Command::default()
        };
        self.run_command(id, command, &mut BTreeSet::new())?;
        self.end_command(id)?;
        let now = self.milliseconds();
        self.commanded(id).ran = now;
        Ok(())
    }

    /// `SV_Physics`' moves of the bots of a QuakeWorld program, which come before the frame's
    /// (FTEBI-21.45).
    pub(super) fn run_bots(&mut self) -> Result<(), RunError> {
        let now = self.milliseconds();
        for id in self.server.clients.max().ids() {
            let slot = self.server.clients.get(id);
            let is_bot = slot.is_some_and(|slot| slot.is_spawned() && slot.kind == SlotKind::Bot);
            let waited = now.saturating_sub(self.commanded(id).ran);
            if !is_bot || waited <= SHORTEST_IDLE {
                continue;
            }
            let held = [("button0", 1), ("button2", 2)].map(|(name, bit)| {
                let is_down = self.float(id.edict(), name) != 0.0;
                if is_down { bit } else { 0 }
            });
            let command = Command {
                cmd: UserCmd {
                    buttons: held.into_iter().fold(0, |all, bit| all | bit),
                    ..UserCmd::default()
                },
                msec: waited.min(LONGEST_BOT),
                ..Command::default()
            };
            self.commanded(id).independent = true;
            self.run_command(id, command, &mut BTreeSet::new())?;
            self.end_command(id)?;
            let client = self.commanded(id);
            client.last = command;
            client.ran = now;
        }
        Ok(())
    }

    /// Whether the frame moves the player of a client, and not its commands.
    pub(super) fn is_moved_by_frames(&self, id: ClientId) -> bool {
        let slot = self.server.clients.get(id);
        self.has_quake_players()
            || self.function_named(b"SV_PlayerPhysics") != 0
            || !slot.is_some_and(ClientSlot::is_spawned)
    }

    /// The frame of a client whose commands move its player: when none comes, as for a bot of the
    /// program's, its last one goes on (FTEBI-21.45).
    pub(super) fn run_idle_player(&mut self, id: ClientId) -> Result<(), RunError> {
        let now = self.milliseconds();
        let client = *self.commanded(id);
        let waited = now.saturating_sub(client.ran);
        if client.independent || waited <= SHORTEST_IDLE {
            return Ok(());
        }
        let frametime = self.server.fteqw.frametime;
        let command = Command {
            msec: waited.min(LONGEST_IDLE),
            ..client.last
        };
        self.run_command(id, command, &mut BTreeSet::new())?;
        self.commanded(id).last.cmd.impulse = 0;
        self.end_command(id)?;
        self.commanded(id).ran = now;
        self.set_frametime(frametime);
        Ok(())
    }

    fn set_frametime(&mut self, frametime: f64) {
        self.server.fteqw.frametime = frametime;
        self.set_global("frametime", Slot::from_f32(double_to_float(frametime)));
    }

    /// `SV_SetSSQCInputs`: the globals that a program reads a command from (FTEBI-21.41).
    pub(super) fn set_inputs(&mut self, command: &Command) {
        let Command {
            cmd,
            sequence,
            msec,
            server_time,
        } = command;
        #[expect(
            clippy::cast_precision_loss,
            reason = "spec FTEBI-21.41: both are stored in floats"
        )]
        let (sequence, msec) = (*sequence as f32, *msec as f32);
        let lasts = msec / double_to_float(MS);
        for (name, value) in [
            ("input_sequence", sequence),
            ("input_timelength", lasts),
            ("input_impulse", f32::from(cmd.impulse)),
            ("input_servertime", double_to_float(*server_time)),
            ("input_clienttime", 0.0),
            ("input_buttons", f32::from(cmd.buttons)),
            ("input_weapon", 0.0),
            ("input_lightlevel", f32::from(cmd.light_level)),
            ("input_cursor_entitynumber", 0.0),
        ] {
            self.set_named_global(name, [Slot::from_f32(value)]);
        }
        for (name, values) in [
            ("input_angles", cmd.angles),
            ("input_movevalues", cmd.moves()),
            ("input_cursor_screen", Vec3::ZERO.get()),
            ("input_cursor_trace_start", Vec3::ZERO.get()),
            ("input_cursor_trace_endpos", Vec3::ZERO.get()),
        ] {
            self.set_named_global(name, values.map(Slot::from_f32));
        }
        // No player here wears a headset.
        for device in ["head", "left", "right"] {
            for name in ["status", "weapon"] {
                self.set_named_global(&format!("input_{device}_{name}"), [Slot::from_f32(0.0)]);
            }
            for name in ["origin", "velocity", "angles", "avelocity"] {
                let still = Vec3::ZERO.get().map(Slot::from_f32);
                self.set_named_global(&format!("input_{device}_{name}"), still);
            }
        }
    }

    /// `SV_SetEntityButtons` (FTEBI-21.42).
    fn set_buttons(&mut self, n: usize, bits: u32) {
        let down = |bit: u32| if bits & (1 << bit) == 0 { 0.0 } else { 1.0 };
        self.set_float(n, "button0", down(0));
        self.set_float(n, "button2", down(1));
        match self.game() {
            Game::QuakeWorld if self.is_on("pr_allowbutton1") => {
                self.set_float(n, "button1", down(2));
            }
            Game::Quake | Game::QuakeWorld | Game::Hexen2 => {}
        }
        for (name, bit) in BUTTONS {
            self.set_extra(n, name, down(bit));
        }
    }

    /// What the start of a command does to a player, whoever moves it then.
    fn take_command(&mut self, n: usize, id: ClientId, cmd: &UserCmd) {
        self.set_buttons(n, u32::from(cmd.buttons));
        if cmd.impulse != 0 {
            self.set_float(n, "impulse", f32::from(cmd.impulse));
        }
        if self.has_connection(id) {
            self.set_extra_slots(n, "movement", cmd.moves().map(Slot::from_f32));
        }
        self.bound_velocity(n);
    }

    /// The player's model as it looks, and then its lean, which the turn shows in.
    fn face(&mut self, n: usize) {
        if self.movetype(n) == MoveType::SixDegrees {
            let [pitch, yaw, roll] = self.angles(n, "v_angle");
            self.set_angles(n, "angles", [-pitch, yaw, roll]);
            return;
        }
        let mut angles = self.angles(n, "angles");
        if self.float(n, "fixangle") == 0.0 {
            let [pitch, yaw, _] = self.angles(n, "v_angle");
            angles[0] = -pitch / MODEL_PITCH;
            angles[1] = yaw;
        }
        angles[2] = self.calc_roll(angles, self.vector(n, "velocity")) * MODEL_ROLL;
        self.set_angles(n, "angles", angles);
    }

    /// Runs a function of the program's with `self` the player and `time` that of the frame's end.
    fn run_for(&mut self, name: &str, n: usize) -> Result<(), RunError> {
        self.set_time(self.server.fteqw.time);
        self.run_named(name, n)
    }

    /// `WPhys_RunThink` at the time of a command, which is not the frame's.
    fn think_now(&mut self, n: usize) -> Result<After, RunError> {
        let frame = self.clock();
        let now = self.server.fteqw.time;
        self.server.builtins.engine_mut().clock = now;
        let after = self.think(n);
        self.server.builtins.engine_mut().clock = frame;
        after
    }

    /// `SV_RunFullQCMovement`: the program moves the player itself, when it has
    /// `SV_RunClientCommand` (FTEBI-21.43). Whether it has.
    fn run_programs_command(&mut self, id: ClientId, command: &Command) -> Result<bool, RunError> {
        let n = id.edict();
        self.set_extra(n, "idealpitch", 0.0);
        self.set_inputs(command);
        if self.function_named(b"SV_RunClientCommand") == 0 {
            return Ok(false);
        }
        if self.has_connection(id) && self.float(n, "fixangle") == 0.0 {
            self.set_angles(n, "v_angle", command.cmd.angles);
        }
        let looked = self.angles(n, "v_angle");
        match self.game() {
            Game::Hexen2 => self.set_extra(n, "light_level", DUMMY_LIGHT),
            Game::Quake | Game::QuakeWorld => {}
        }
        self.take_command(n, id, &command.cmd);
        if self.float(n, "health") > 0.0 {
            self.face(n);
        }
        self.run_for("PlayerPreThink", n)?;
        // Its think is by the frame's clock, which an engine-moved player's is not.
        self.think(n)?;
        self.run_named("SV_RunClientCommand", n)?;
        if self.float(n, "fixangle") == 0.0 {
            self.turn_client(id, looked, self.angles(n, "v_angle"));
        }
        Ok(true)
    }

    /// Tells a client to look `to` when the program or a portal turned its player away `from`
    /// where it looked.
    fn turn_client(&mut self, id: ClientId, from: [f32; 3], to: [f32; 3]) {
        if Vec3::from(from) == Vec3::from(to) || !self.has_connection(id) {
            return;
        }
        let Some(slot) = self.server.clients.get_mut(id) else {
            return;
        };
        slot.message.write_byte(SVC_SETANGLE);
        for angle in to {
            slot.message.write_angle(angle);
        }
        let protocol = slot.message.protocol();
        slot.set_angle = Some(to.map(|angle| protocol.wire_angle(angle)));
    }

    /// `SV_RunCmd` (FTEBI-21.44).
    fn run_command(
        &mut self,
        id: ClientId,
        command: Command,
        touched: &mut BTreeSet<usize>,
    ) -> Result<(), RunError> {
        if self.run_programs_command(id, &command)? {
            return Ok(());
        }
        if command.msec > LONGEST {
            let first = command.msec >> 1;
            let half = Command {
                msec: first,
                ..command
            };
            self.run_command(id, half, touched)?;
            let mut rest = Command {
                msec: command.msec.saturating_sub(first),
                ..command
            };
            rest.cmd.impulse = 0;
            return self.run_command(id, rest, touched);
        }
        let n = id.edict();
        let mut cmd = command.cmd;
        let frametime = (f64::from(command.msec) / MS).min(MAX_FRAMETIME);
        self.server.fteqw.frametime = frametime;
        if self.float(n, "fixangle") == 0.0 {
            self.set_angles(n, "v_angle", cmd.angles);
        }
        self.take_command(n, id, &cmd);
        if self.float(n, "health") > 0.0 && self.float(n, "movetype") != 0.0 {
            self.face(n);
        }
        let role = self.role_of(id);
        if role == Role::Player && self.function_named(b"SV_PlayerPhysics") != 0 {
            self.set_frametime(frametime);
            self.set_time(self.server.fteqw.time);
            return self.run_entity_fteqw(n);
        }
        self.fade_punch(n, frametime);
        match role {
            Role::Player => {
                self.set_frametime(frametime);
                self.before_move(n)?;
            }
            Role::Spectator => {}
        }
        if !self.has_connection(id) {
            cmd.angles = self.angles(n, "v_angle").map(bot_angle);
            let movement = self.extra_vector(n, "movement").get();
            let [forward, side, up] = movement.map(|part| int_to_float(float_to_int(part)));
            (cmd.forward, cmd.side, cmd.up) = (forward, side, up);
        }
        self.move_player(id, &Command { cmd, ..command }, touched)
    }

    /// `PlayerPreThink` and the think of a player that a command moves. A program of NetQuake's
    /// jumps in it, which the move does itself, so the jump is taken back.
    fn before_move(&mut self, n: usize) -> Result<(), RunError> {
        let quakeworld = match self.game() {
            Game::QuakeWorld => true,
            Game::Quake | Game::Hexen2 => false,
        };
        let now = self.server.fteqw.time;
        let rising = self.vector(n, "velocity").z();
        let released = |flags: i32| flags & FL_JUMP_RELEASED != 0;
        let could_jump = released(self.flags(n)) && self.flags(n) & FL_ONGROUND != 0;
        let teleport = self.float(n, "teleport_time");
        if !quakeworld && f64::from(teleport) > now {
            self.set_flags(n, self.flags(n) | FL_WATERJUMP);
        }
        self.run_for("PlayerPreThink", n)?;
        if !quakeworld {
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
                self.set_vector(n, "velocity", velocity.with_z(velocity.z() - JUMP));
            }
        }
        self.think_now(n).map(drop)
    }

    /// `SV_PMTypeForClient`: how a player moves.
    fn kind_of(&self, id: Option<ClientId>, n: usize) -> Kind {
        let dead = id.is_some() && self.float(n, "health") <= 0.0;
        if self.setting_named("sv_brokenmovetypes", 0.0) != 0.0 {
            return if self.float(n, "health") <= 0.0 {
                Kind::Dead
            } else {
                Kind::Normal
            };
        }
        if self.has_quake_players() && !self.is_quiet() {
            return Kind::Still;
        }
        match self.movetype(n) {
            MoveType::Noclip if id.is_some() => Kind::Spectator,
            MoveType::Noclip => Kind::OldSpectator,
            MoveType::WallWalk => Kind::WallWalk,
            MoveType::SixDegrees => Kind::SixDegrees,
            MoveType::Fly | MoveType::FlyWorldOnly => Kind::Fly,
            MoveType::None => Kind::Still,
            _ if dead => Kind::Dead,
            _ => Kind::Normal,
        }
    }

    /// `movevars`, for a player of a pace, where `rule` has the settings.
    pub(super) fn move_vars(
        &self,
        Pace { top_speed, pull }: Pace,
        rule: impl Fn(&str) -> Option<f32>,
    ) -> MoveVars {
        let number = |name| rule(name).unwrap_or(0.0);
        let is_set = |name| number(name) != 0.0;
        MoveVars {
            level: self.level_moves(),
            coordinates: self.server.fteqw.coordinates,
            top_speed,
            pull,
            bunny_speed_cap: number("pm_bunnyspeedcap"),
            kt_jump: number("pm_ktjump"),
            sink_speed: rule("pm_watersinkspeed").unwrap_or(SINK_SPEED),
            fly_friction: rule("pm_flyfriction").unwrap_or(FLY_FRICTION),
            edge_friction: rule("pm_edgefriction").unwrap_or(EDGE_FRICTION),
            edge_look: if rule("pm_edgefriction").is_none() {
                EdgeLook::Box
            } else {
                EdgeLook::Line
            },
            wall_jump: match float_to_int(number("pm_walljump")) {
                0 => WallJump::Slides,
                PINBALL => WallJump::Bounces,
                _ => WallJump::Jumps,
            },
            slide_fix: is_set("pm_slidefix"),
            air_step: is_set("pm_airstep"),
            keeps_ground: is_set("pm_pground"),
            step_down: is_set("pm_stepdown"),
            slidy_slopes: is_set("pm_slidyslopes"),
            bunny_friction: is_set("pm_bunnyfriction"),
            auto_bunny: is_set("pm_autobunny"),
        }
    }

    /// The rule `name` for how players move, as the server's settings have it.
    fn own_rule(&self, name: &str) -> Option<f32> {
        (!self.is_unset(name)).then(|| self.setting_named(name, 0.0))
    }

    /// Whether players are moved as NetQuake's and the client is not told so.
    fn is_quiet(&self) -> bool {
        float_to_int(self.setting_named("sv_nqplayerphysics", 0.0)) == QUIETLY
    }

    /// The move of `SV_RunCmd`, and what it does to the player.
    fn move_player(
        &mut self,
        id: ClientId,
        command: &Command,
        touched: &mut BTreeSet<usize>,
    ) -> Result<(), RunError> {
        let n = id.edict();
        let quakeworld = match self.game() {
            Game::QuakeWorld => true,
            Game::Quake | Game::Hexen2 => false,
        };
        let now = double_to_float(self.server.fteqw.time);
        let gravity = self.setting(Setting::Gravity);
        let own = self.extra(n, "gravity") * gravity;
        let pull = if own == 0.0 && !quakeworld {
            gravity
        } else {
            own
        };
        let pace = Pace {
            top_speed: self.top_speed(n),
            pull,
        };
        let teleport = f64::from(self.float(n, "teleport_time"));
        let mut state = PlayerMove {
            kind: self.kind_of(Some(id), n),
            size: self.size_of(n),
            origin: self.vector(n, "origin"),
            velocity: self.vector(n, "velocity"),
            angles: self.angles(n, "v_angle"),
            down: self.gravity_way(n),
            safe: (!quakeworld).then(|| self.vector(n, "oldorigin")),
            on_ground: self.flags(n) & FL_ONGROUND != 0,
            jump_held: self.commanded(id).jump_held,
            water_jump: if quakeworld {
                double_to_float(teleport)
            } else {
                double_to_float(teleport - self.server.fteqw.time)
            },
            ..PlayerMove::new(
                command.cmd,
                lasting(command.msec),
                self.move_vars(pace, |name| self.own_rule(name)),
            )
        };
        let ladder = float_to_int(self.extra(n, "pmove_flags")) & !super::player::PMF_LADDER;
        self.set_extra(n, "pmove_flags", int_to_float(ladder));
        let bodies = self.bodies_near(n, state.origin)?;
        self.play_move(&bodies, &mut state)?;
        if Vec3::from(state.angles) != Vec3::from(command.cmd.angles) {
            self.turn_client(id, command.cmd.angles, state.angles);
        }
        self.commanded(id).jump_held = state.jump_held;
        if quakeworld {
            self.set_float(n, "teleport_time", state.water_jump);
        } else if state.water_jump != 0.0 {
            self.set_float(n, "teleport_time", state.water_jump + now);
        }
        if state.jump_held && state.vars.auto_bunny {
            // The program must see the button come up, to play the sound of the next jump.
            self.set_flags(n, self.flags(n) | FL_JUMP_RELEASED);
        }
        self.put_player(n, &state);
        if self.float(n, "fixangle") == 0.0 {
            self.set_angles(n, "v_angle", state.angles);
            if self.extra_vector(n, "gravitydir").is_zero() && self.movetype(n) == MoveType::Walk {
                let least = self.setting_named("minpitch", MIN_PITCH);
                let most = self.setting_named("maxpitch", MAX_PITCH);
                let [pitch, yaw, roll] = state.angles;
                let pitch = if pitch < least { least } else { pitch };
                let pitch = if pitch > most { most } else { pitch };
                self.set_angles(n, "v_angle", [pitch, yaw, roll]);
            }
            if let Some(angles) = state.model_angles(self.angles(n, "v_angle"), VIEW_SHARE) {
                self.set_angles(n, "angles", angles);
            }
        }
        // A program of NetQuake's has the speed it met things at, until all have been touched.
        let mut met_at = self.vector(n, "velocity");
        if quakeworld {
            self.set_vector(n, "velocity", state.velocity);
        }
        self.link_and_touch(n)?;
        for touch in &state.touched {
            self.shove(n, touch.entity.index());
            if !touch.is_told || !touched.insert(touch.entity.index()) {
                continue;
            }
            if self.function(touch.entity.index(), "touch") != 0 {
                if !quakeworld && self.vector(n, "velocity") == met_at {
                    met_at = touch.velocity;
                    self.set_vector(n, "velocity", met_at);
                }
                self.run_touch(touch.entity.index(), n, None)?;
            }
            if self.function(n, "touch") != 0 && !self.is_free(touch.entity.index()) {
                self.run_touch(n, touch.entity.index(), None)?;
            }
        }
        if !quakeworld && self.vector(n, "velocity") == met_at {
            self.set_vector(n, "velocity", state.velocity);
        }
        Ok(())
    }

    /// `sv_pushplayers`: a player that runs into another pushes it.
    fn shove(&mut self, n: usize, other: usize) {
        let strength = self.setting_named("sv_pushplayers", 0.0);
        if strength == 0.0 || other == 0 || self.player_of(other).is_none() {
            return;
        }
        let (way, _) = (self.vector(other, "origin") - self.vector(n, "origin")).normalize();
        let (going, _) = self.vector(n, "velocity").normalize();
        let velocity = self.vector(other, "velocity");
        let shoved = velocity.scaled_add(strength * going.dot(way), way);
        self.set_vector(other, "velocity", shoved);
    }

    /// Where a move leaves a player, what it stands on and what it is in.
    fn put_player(&mut self, n: usize, state: &PlayerMove) {
        self.set_float(n, "waterlevel", state.water_level);
        let watertype = if state.water.meets(Contents::SOLID) {
            LeafContents::Solid
        } else if state.water.meets(Contents::SKY) {
            LeafContents::Sky
        } else {
            state.water.liquid()
        };
        self.set_float(n, "watertype", watertype.to_float());
        if state.on_ground {
            self.stand_on(n, state.ground);
        } else {
            self.set_flags(n, self.flags(n) & !FL_ONGROUND);
        }
        if let Some(safe) = state.safe {
            self.set_vector(n, "oldorigin", safe);
        }
        self.set_vector(n, "origin", state.origin);
    }

    /// `SV_PostRunCmd`: `PlayerPostThink` and the missile that it made, or `SpectatorThink`.
    fn end_command(&mut self, id: ClientId) -> Result<(), RunError> {
        match self.role_of(id) {
            Role::Player => {
                self.run_for("PlayerPostThink", id.edict())?;
                self.run_new_missile()
            }
            Role::Spectator => self.run_for("SpectatorThink", id.edict()),
        }
    }

    /// `runstandardplayerphysics` (FTEBI-21.46): the engine's move of entity `n`, by the command
    /// that the `input_` globals have.
    pub(super) fn run_players_physics(&mut self, n: usize) -> Result<(), RunError> {
        let id = self.player_of(n);
        let quakeworld = match self.game() {
            Game::QuakeWorld => true,
            Game::Quake | Game::Hexen2 => false,
        };
        let number = |call: &Self, name| call.named_global(name).map_or(0.0, Slot::as_f32);
        let vector = |call: &Self, name| call.named_global_vector(name).unwrap_or(Vec3::ZERO);
        let lasts = f64::from(number(self, "input_timelength") * double_to_float(MS));
        let mut left =
            u32::try_from(float_to_int(double_to_float(lasts + f64::from(HALF)))).unwrap_or(0);
        let angles = vector(self, "input_angles").get();
        let [forward, side, up] = vector(self, "input_movevalues")
            .get()
            .map(|part| int_to_float(float_to_int(part.clamp(-MAX_MOVE, MAX_MOVE))));
        let buttons = float_to_int(number(self, "input_buttons"));
        let [buttons, ..] = buttons.to_le_bytes();
        let cmd = UserCmd {
            angles: angles.map(|angle| move_angle(Game::QuakeWorld, angle)),
            forward,
            side,
            up,
            buttons,
            ..UserCmd::default()
        };
        let time = self.server.fteqw.time;
        let own = |value: f32, otherwise: f32| if value == 0.0 { otherwise } else { value };
        let gravity = self.setting(Setting::Gravity);
        let speed = own(self.extra(n, "maxspeed"), self.setting(Setting::MaxSpeed));
        let speed = self.hasted(n, speed);
        let pace = Pace {
            top_speed: speed,
            pull: gravity * own(self.extra(n, "gravity"), 1.0),
        };
        let flags = float_to_int(self.extra(n, "pmove_flags"));
        let teleport = f64::from(self.float(n, "teleport_time"));
        let mut state = PlayerMove {
            kind: self.kind_of(id, n),
            size: self.size_of(n),
            origin: self.vector(n, "origin"),
            velocity: self.vector(n, "velocity"),
            angles,
            down: self.extra_vector(n, "gravitydir"),
            safe: (!quakeworld).then(|| self.vector(n, "oldorigin")),
            on_ground: self.flags(n) & FL_ONGROUND != 0,
            jump_held: flags & PMF_JUMP_HELD != 0,
            water_jump: double_to_float(if quakeworld {
                teleport
            } else {
                teleport - time
            }),
            ..PlayerMove::new(cmd, 0.0, self.move_vars(pace, |name| self.own_rule(name)))
        };
        let bodies = self.bodies_near(n, state.origin)?;
        if let Some(id) = id {
            let now = self.milliseconds();
            self.commanded(id).ran = now;
        }
        let mut touched = BTreeSet::new();
        while left != 0 {
            let step = left.min(LONGEST);
            state.msec = lasting(step);
            left = left.saturating_sub(step);
            self.play_move(&bodies, &mut state)?;
            if let Some(id) = id {
                self.commanded(id).jump_held = state.jump_held;
            }
            let held = if state.jump_held { PMF_JUMP_HELD } else { 0 };
            let ladder = if state.on_ladder {
                super::player::PMF_LADDER
            } else {
                0
            };
            self.set_extra(n, "pmove_flags", int_to_float(held | ladder));
            let end = if quakeworld { 0.0 } else { time };
            let water_jump = end + f64::from(state.water_jump);
            self.set_float(n, "teleport_time", double_to_float(water_jump));
            self.put_player(n, &state);
            self.set_vector(n, "velocity", state.velocity);
            self.set_angles(n, "v_angle", state.angles);
            self.link_and_touch(n)?;
            for touch in core::mem::take(&mut state.touched) {
                if touch.is_told
                    && self.function(touch.entity.index(), "touch") != 0
                    && touched.insert(touch.entity.index())
                {
                    self.run_touch(touch.entity.index(), n, None)?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
pub(super) mod tests;

// SPDX-License-Identifier: GPL-3.0-or-later

//! How a player moves now (NAV-3.1), and the commands that hold it where it is.
//!
//! Implements NAV-3.1, NAV-3.9 and NAV-4.11.

use qc_progs::Progs;
use qs_sim::{ClientId, CommandTimes, EdictNumber, Motion, PLAYER_FEET, QcValue, UserCmd, World};
use qs_units::Vec3;

use crate::areas::Areas;
use crate::motion::travel::{HOVER_SPEED, MIDDLE_TOLERANCE, RUN_COMMAND_SPEED, START_TOLERANCE};
use crate::moving::edicts::Edicts;

/// `FL_ONGROUND`.
const FL_ONGROUND: f32 = 512.0;
/// The `waterlevel` from which a player swims (PHYS-8.4).
const WAIST_DEEP: f32 = 2.0;
/// The frames of a second of a prediction.
pub(crate) const FRAMES_A_SECOND: f32 = 72.0;
/// The times of a command that the frame runs which it is made in.
pub(crate) const EACH_FRAME: CommandTimes = CommandTimes {
    begins: 0.0,
    lasts: 1.0 / FRAMES_A_SECOND,
};
pub(crate) const SAME_SPEED: f32 = 60.0;
/// Under this speed a player that is not on the ground stands on something all the same.
const STILL_SPEED: f32 = 1.0;
/// The slowest a player is taken to run, to time a move by.
const MIN_RUN_SPEED: f32 = 100.0;
/// How long a player is in the air before something holds it up there, and how long it then steers
/// one way, in seconds (NAV-4.11).
const MAX_FALL_TIME: f64 = 3.0;
const AIR_STEER_TIME: f64 = 4.0;
/// How far round the next way is, in degrees: the eight of the compass in turn, each far from the
/// last.
const AIR_STEER_TURN: f32 = 135.0;
/// How far ahead of its middle a player's box is clear when no wall is within the 24 units that the
/// game looks for one to throw it up at: its half width less, and a little.
const CLEAR_AHEAD: f32 = 9.0;
/// Where a player in water may face, in degrees.
const SWIM_YAWS: [f32; 8] = [0.0, 45.0, 90.0, 135.0, 180.0, 225.0, 270.0, 315.0];

/// What a move is made from: how the player is moving now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Player {
    /// Where it is, [`PLAYER_FEET`] over its feet whatever its game (NAV-3.1).
    pub position: Vec3,
    /// How fast it moves.
    pub velocity: Vec3,
    /// Whether it stands on something.
    pub on_ground: bool,
    /// The entity that it stands on and that moves, by its edict.
    pub platform: Option<EdictNumber>,
    /// The middle of that entity.
    pub platform_position: Option<Vec3>,
    /// Whether it swims: waist deep in a liquid or deeper.
    pub is_swimming: bool,
    /// The numbers the level moves it by.
    pub motion: Motion,
    /// When the command that it makes now is run (NAV-3.4).
    pub command: CommandTimes,
}

impl Player {
    /// Client `id` of `world`, `None` when it has no player.
    #[must_use]
    pub fn of(world: &World, progs: &Progs<'_>, id: ClientId) -> Option<Self> {
        let edicts = Edicts::of(world, progs);
        let me = EdictNumber::new(id.edict());
        let flags = edicts.float(me, "flags")?;
        let on_ground = (flags / FL_ONGROUND).rem_euclid(2.0) >= 1.0;
        let stands_on = match edicts.field(me, "groundentity") {
            Some(QcValue::Entity(under)) => EdictNumber::new(under),
            Some(_) | None => EdictNumber::WORLD,
        };
        let carried_by = Some(stands_on)
            .filter(|&under| on_ground && under != EdictNumber::WORLD && edicts.is_moving(under));
        let raised = edicts.vector(me, "mins")?.z() + PLAYER_FEET;
        let origin = edicts.vector(me, "origin")?;
        Some(Self {
            position: origin.with_z(origin.z() + raised),
            velocity: edicts.vector(me, "velocity")?,
            on_ground,
            platform: carried_by,
            platform_position: carried_by
                .and_then(|entity| edicts.bounds(entity))
                .map(|bounds| bounds.mins().midpoint(bounds.maxs())),
            is_swimming: edicts.float(me, "waterlevel").unwrap_or(0.0) >= WAIST_DEEP,
            motion: world.motion(),
            command: world.command_times(id).unwrap_or(EACH_FRAME),
        })
    }

    /// Whether it flies or falls. One that stands on what is no brush model, as a crate or a
    /// monster, is not on the ground for the game, but does not move either.
    pub(crate) fn is_in_the_air(&self) -> bool {
        !self.on_ground && !self.is_swimming && self.velocity.length() >= STILL_SPEED
    }

    /// The command of a player that waits. One that is carried goes to the middle of what carries
    /// it, as over its edge it may catch on what the entity goes by, and turn it back (NAV-5.7).
    pub(crate) fn wait_command(&self) -> UserCmd {
        self.platform_position
            .map_or_else(UserCmd::default, |middle| self.stand_at_command(middle))
    }

    /// The command of a player that stands at `middle`, and runs there when it is not.
    pub(crate) fn stand_at_command(&self, middle: Vec3) -> UserCmd {
        let way = (middle - self.position).with_z(0.0);
        if way.length() <= MIDDLE_TOLERANCE {
            return UserCmd::default();
        }
        UserCmd {
            angles: [0.0, way.y().atan2(way.x()).to_degrees(), 0.0],
            forward: RUN_COMMAND_SPEED,
            ..UserCmd::default()
        }
    }

    /// Whether it stands or swims about where it is, and does not slide slowly down a slope
    /// (NAV-4.8).
    pub(crate) fn has_stopped(&self) -> bool {
        self.is_at_rest() && (self.is_swimming || self.velocity.z().abs() < STILL_SPEED)
    }

    /// Whether it hardly moves.
    pub(crate) fn is_at_rest(&self) -> bool {
        self.velocity.length() < SAME_SPEED
    }

    /// The command of a player that stands while it thinks: it runs against the way that it still
    /// slides or flies, so as not to go over a ledge, and asks for no more than stops it. In water
    /// it faces away from the walls of the level, as the game throws up one that faces a wall there
    /// (NAV-4.4).
    pub(crate) fn brake_command(&self, areas: &Areas) -> UserCmd {
        if self.is_swimming {
            let is_open = |&yaw: &f32| {
                let (y, x) = yaw.to_radians().sin_cos();
                let ahead = Vec3::new(x, y, 0.0) * CLEAR_AHEAD;
                areas.at(self.position + ahead).is_some()
            };
            let yaw = SWIM_YAWS.into_iter().find(is_open).unwrap_or(0.0);
            return UserCmd {
                angles: [0.0, yaw, 0.0],
                up: HOVER_SPEED,
                ..UserCmd::default()
            };
        }
        if self.is_at_rest() {
            return UserCmd::default();
        }
        let back = (-self.velocity.y()).atan2(-self.velocity.x());
        UserCmd {
            angles: [0.0, back.to_degrees(), 0.0],
            forward: self.speed_to_gain(self.velocity.with_z(0.0).length()),
            ..UserCmd::default()
        }
    }

    /// Where a player that runs on as it does begins its next command.
    pub(crate) fn next_command_position(&self) -> Vec3 {
        self.position + self.velocity.with_z(0.0) * (self.command.begins + self.command.lasts)
    }

    /// Where it comes to rest when it runs against its speed from its next command on.
    pub(crate) fn stopping_position(&self) -> Vec3 {
        let (way, speed) = self.velocity.with_z(0.0).normalize();
        self.next_command_position()
            + way
                * (speed * speed
                    / (2.0 * self.motion.braking(RUN_COMMAND_SPEED).max(MIN_RUN_SPEED)))
    }

    /// Whether a player on the ground is past `start` by its next command, and goes by near it now:
    /// one whose commands last long is never seen at it (NAV-3.7).
    pub(crate) fn passes_start(&self, start: Vec3) -> bool {
        let to = (start - self.position).with_z(0.0);
        let run = (self.next_command_position() - self.position).with_z(0.0);
        let (way, runs) = run.normalize();
        let along = to.dot(way);
        self.on_ground
            && (0.0..=runs).contains(&along)
            && (to - way * along).length() <= START_TOLERANCE
    }

    /// The speed asked for that a player gains `more` by in a command (PHYS-9.7): one that asks for
    /// all it can gains so much that it lands past where it is to, or runs back when it is to stop.
    pub(crate) fn speed_to_gain(&self, more: f32) -> f32 {
        if self.motion.accelerate > 0.0 && self.command.lasts > 0.0 {
            (more / (self.command.lasts * self.motion.accelerate)).min(RUN_COMMAND_SPEED)
        } else {
            RUN_COMMAND_SPEED
        }
    }

    /// How long it takes to run `length` units, in seconds.
    pub(crate) fn run_time(&self, length: f32) -> f32 {
        length / self.motion.run_speed(RUN_COMMAND_SPEED).max(MIN_RUN_SPEED)
    }

    /// How long it takes to run over the floor to `at`, in seconds.
    pub(crate) fn run_time_to(&self, at: Vec3) -> f64 {
        f64::from(self.run_time((at - self.position).with_z(0.0).length()))
    }

    /// How long it takes to fall from here to `height`, 0 when it is never there. The game takes
    /// the whole of what a command falls faster by off before it moves the player.
    pub(crate) fn fall_time_to(&self, height: f32) -> f32 {
        let gravity = self.motion.gravity;
        let up = self.velocity.z() - gravity * self.command.lasts / 2.0;
        let peak = up * up + 2.0 * gravity * (self.position.z() - height);
        if gravity <= 0.0 || peak < 0.0 {
            0.0
        } else {
            (up + peak.sqrt()) / gravity
        }
    }
}

/// What a player does in the air when it steers to nowhere (NAV-4.11).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AirSteering {
    /// The way that it steers, none while it may still fall, and until when.
    yaw: Option<f32>,
    deadline: Option<f64>,
}

impl AirSteering {
    pub(crate) const NEW: Self = Self {
        yaw: None,
        deadline: None,
    };

    /// The command of a player that is still in the air at `now`: `None` while it may still fall.
    pub(crate) fn steer_command(&mut self, now: f64) -> Option<UserCmd> {
        if now >= *self.deadline.get_or_insert(now + MAX_FALL_TIME) {
            self.yaw = Some(self.yaw.map_or(0.0, |yaw| yaw + AIR_STEER_TURN));
            self.deadline = Some(now + AIR_STEER_TIME);
        }
        self.yaw.map(|yaw| UserCmd {
            angles: [0.0, yaw, 0.0],
            forward: RUN_COMMAND_SPEED,
            ..UserCmd::default()
        })
    }
}

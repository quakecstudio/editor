// SPDX-License-Identifier: GPL-3.0-or-later

//! How a player moves now (NAV-3.1), and the commands of a player that waits, stops or falls.
//!
//! Implements NAV-3.1, NAV-3.9, NAV-3.14, NAV-4.11 and NAV-4.26.

use qc_progs::Progs;
use qs_sim::{ClientId, CommandTimes, EdictNumber, Motion, PLAYER_FEET, QcValue, UserCmd, World};
use qs_units::Vec3;

use crate::areas::Areas;
use crate::motion::travel::{HOVER_SPEED, MIDDLE_TOLERANCE, RUN_COMMAND_SPEED, START_TOLERANCE};
use crate::moving::edicts::Edicts;
use crate::moving::scene::{Scene, points_along};
use crate::moving::vitals::Vitals;
use crate::reachability::steps::MAX_FALL;

/// The bit of `flags` for a player on the ground.
const FL_ONGROUND: f32 = 512.0;
/// The `waterlevel` from which a player swims (PHYS-8.4).
const WAIST_DEEP: f32 = 2.0;
/// How many frames of a prediction there are to a second.
pub(crate) const FRAMES_A_SECOND: f32 = 72.0;
/// The times of a command that runs in the frame that it is given in.
pub(crate) const EACH_FRAME: CommandTimes = CommandTimes {
    begins: 0.0,
    lasts: 1.0 / FRAMES_A_SECOND,
};
pub(crate) const SAME_SPEED: f32 = 60.0;
/// A player slower than this stands on something, even when the game does not say that it is on the
/// ground.
const STILL_SPEED: f32 = 1.0;
/// No player is taken to run slower than this, when a move is timed.
const MIN_RUN_SPEED: f32 = 100.0;
/// A player that falls for longer than this is held up in the air by something (NAV-4.11). It then
/// steers one way for the second of these times, and after that another way. Both are in seconds.
pub(crate) const MAX_FALL_TIME: f64 = 3.0;
const AIR_STEER_TIME: f64 = 4.0;
/// How far the player turns for the next way to steer, in degrees. It goes through all eight points
/// of the compass, and each is far from the last.
const AIR_STEER_TURN: f32 = 135.0;
/// The game throws a player in water up when a wall is within 24 units in front of it. No wall is,
/// when the player's origin fits this far ahead: 24 units less half the player's width, and a
/// little more.
const CLEAR_AHEAD: f32 = 9.0;
/// The directions that a player in water may face, in degrees.
const SWIM_YAWS: [f32; 8] = [0.0, 45.0, 90.0, 135.0, 180.0, 225.0, 270.0, 315.0];

/// How a player moves now, which its next command depends on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Player {
    /// Where the player is. This is [`PLAYER_FEET`] over its feet in every game, which is not where
    /// every game has the origin (NAV-3.1).
    pub position: Vec3,
    /// How fast the player moves, in units a second.
    pub velocity: Vec3,
    /// Whether the player stands on something.
    pub on_ground: bool,
    /// The moving entity that the player stands on.
    pub platform: Option<EdictNumber>,
    /// The middle of that entity.
    pub platform_position: Option<Vec3>,
    /// Whether the player swims, which it does when a liquid is waist deep or deeper.
    pub is_swimming: bool,
    /// The speeds and the gravity that the game moves the player by.
    pub motion: Motion,
    /// When the game runs the command that the player gives now (NAV-3.4).
    pub command: CommandTimes,
    /// What keeps the player alive.
    pub(crate) vitals: Vitals,
}

impl Player {
    /// The player of client `id`, `None` when there is none.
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
            vitals: Vitals::of(&edicts, me)?,
        })
    }

    /// Whether the player flies or falls. The game says that a player on a crate or a monster is
    /// not on the ground, but such a player does not move either.
    pub(crate) fn is_in_the_air(&self) -> bool {
        !self.on_ground && !self.is_swimming && self.velocity.length() >= STILL_SPEED
    }

    /// The command of a player that waits. A player on a moving entity goes to its middle. At its
    /// edge the player may catch on something that the entity passes, and turn the entity back
    /// (NAV-5.7).
    pub(crate) fn wait_command(&self) -> UserCmd {
        self.platform_position
            .map_or_else(UserCmd::default, |middle| self.stand_at_command(middle))
    }

    /// The command of a player that stands at `middle`, or runs there first.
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

    /// Whether the player stands still or swims in place. A player that slides slowly down a slope
    /// does not (NAV-4.8).
    pub(crate) fn has_stopped(&self) -> bool {
        self.is_at_rest() && (self.is_swimming || self.velocity.z().abs() < STILL_SPEED)
    }

    /// Whether the player hardly moves.
    pub(crate) fn is_at_rest(&self) -> bool {
        self.velocity.length() < SAME_SPEED
    }

    /// The command that stops a player while it has no move to make (NAV-4.4).
    ///
    /// On land the player runs against its own speed, so as not to slide over an edge, and no
    /// faster than stops it. In water it faces away from the walls, because the game throws up a
    /// player that faces one.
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

    /// Where the player will be when its next command begins, at its speed now.
    pub(crate) fn next_command_position(&self) -> Vec3 {
        self.position + self.velocity.with_z(0.0) * (self.command.begins + self.command.lasts)
    }

    /// Where the player will come to rest, when it runs against its speed from its next command on.
    pub(crate) fn stopping_position(&self) -> Vec3 {
        let (way, speed) = self.velocity.with_z(0.0).normalize();
        self.next_command_position()
            + way * (speed * speed / (2.0 * self.slowing(speed).max(MIN_RUN_SPEED)))
    }

    /// What the player takes off its speed over the floor in a second, when it runs against that. A
    /// player that goes down a slope takes off less, and gravity adds to its speed (NAV-3.14).
    fn slowing(&self, speed: f32) -> f32 {
        let braking = self.motion.braking(RUN_COMMAND_SPEED);
        let falls = (-self.velocity.z()).max(0.0);
        if !self.on_ground || falls <= 0.0 {
            return braking;
        }
        let along = speed.hypot(falls);
        let (level, down) = (speed / along, falls / along);
        level * (braking * level - self.motion.gravity * down)
    }

    /// Whether the player, when it brakes now, still slides over lava, or over a drop of more than
    /// `most` (NAV-3.14, NAV-4.26).
    pub(crate) fn slides_off(&self, scene: &Scene<'_>, most: f32) -> bool {
        let slide = self.stopping_position() - self.position;
        points_along(slide)
            .chain([slide])
            .any(|gone| scene.is_over_a_drop(self.position, self.position + gone, most))
    }

    /// Whether the player, when it brakes now, still slides over lava, which may be under a drop.
    pub(crate) fn slides_into_lava(&self, scene: &Scene<'_>) -> bool {
        self.slides_off(scene, MAX_FALL)
    }

    /// Whether the player, when it brakes now, still slides into the way of a moving entity that
    /// would kill it (NAV-4.16).
    pub(crate) fn slides_into_deadly_path(&self, scene: &Scene<'_>) -> bool {
        let is_deadly = |at: Vec3| scene.is_in_deadly_path(at, self.vitals);
        self.on_ground && is_deadly(self.stopping_position()) && !is_deadly(self.position)
    }

    /// Whether a player on the ground passes near `start` before its next command. A player whose
    /// commands last long may never be seen at the start itself (NAV-3.7).
    pub(crate) fn passes_start(&self, start: Vec3) -> bool {
        let to = (start - self.position).with_z(0.0);
        let run = (self.next_command_position() - self.position).with_z(0.0);
        let (way, runs) = run.normalize();
        let along = to.dot(way);
        self.on_ground
            && (0.0..=runs).contains(&along)
            && (to - way * along).length() <= START_TOLERANCE
    }

    /// The speed to ask for in a command so that the player gains `more` (PHYS-9.7). A player that
    /// asks for full speed may gain too much. It then lands past its goal, or runs back when it
    /// should stop.
    pub(crate) fn speed_to_gain(&self, more: f32) -> f32 {
        if self.motion.accelerate > 0.0 && self.command.lasts > 0.0 {
            (more / (self.command.lasts * self.motion.accelerate)).min(RUN_COMMAND_SPEED)
        } else {
            RUN_COMMAND_SPEED
        }
    }

    /// How long the player takes to run `length` units, in seconds.
    pub(crate) fn run_time(&self, length: f32) -> f32 {
        length / self.motion.run_speed(RUN_COMMAND_SPEED).max(MIN_RUN_SPEED)
    }

    /// How long the player takes to run over the floor to `at`, in seconds.
    pub(crate) fn run_time_to(&self, at: Vec3) -> f64 {
        f64::from(self.run_time((at - self.position).with_z(0.0).length()))
    }

    /// How long the player takes to fall to `height`, in seconds. 0 when it never gets there. The
    /// game adds a command's whole gain in falling speed before it moves the player.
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

/// What a player does that something holds up in the air (NAV-4.11).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AirSteering {
    /// The direction that the player steers in, `None` while it may still be falling. Then the time
    /// at which it turns to the next.
    yaw: Option<f32>,
    deadline: Option<f64>,
}

impl AirSteering {
    pub(crate) const NEW: Self = Self {
        yaw: None,
        deadline: None,
    };

    /// The command of a player in the air at `now`, `None` while the player may still be falling.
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

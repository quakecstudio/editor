// SPDX-License-Identifier: GPL-3.0-or-later

//! How a move is made (NAV-3), and whether it can be: the same routine makes a move for a bot and
//! tries it in a copy of the game. Quake III tries a jump so before it keeps it
//! (`AAS_PredictClientMovement`), with movement code of its own; here it is the game's.
//!
//! Implements NAV-3.

#[cfg(test)]
mod tests;

use qc_progs::Progs;
use qs_sim::{ClientId, CommandTimes, Motion, PLAYER_FEET, QcValue, STEP_HEIGHT, UserCmd, World};
use qs_units::Vec3;

use crate::areas::{Areas, PlaceId};
use crate::movers::{Scene, is_moving, middle_of};
use crate::moves::{Lands, Move, Travel};
use crate::round::Round;

/// `FL_ONGROUND`.
const FL_ONGROUND: f32 = 512.0;
/// The `waterlevel` from which a player swims (PHYS-8.4).
const WAIST_DEEP: f32 = 2.0;
/// The speed a player asks for, more than any game lets it run at.
pub(crate) const RUN: f32 = 400.0;
/// The button a jump holds.
const JUMP: u8 = 2;
/// The frames of a second of a trial.
const FRAMES_A_SECOND: f32 = 72.0;
/// The times of a command that the frame runs which it is made in.
pub(crate) const EACH_FRAME: CommandTimes = CommandTimes {
    begins: 0.0,
    lasts: 1.0 / FRAMES_A_SECOND,
};
/// The most frames of a trial besides those a jump is in the air: over two seconds.
const FRAMES: u16 = 160;
/// Under this many frames, a trial has run one.
const FIRST_FRAME: f32 = 1.5;
/// How many frames in a row a player may stand still before the trial has failed.
const STILL_FRAMES: u16 = 40;
/// How near where a trial began, and how near its speed, a player is for the trial to hold for it.
const SAME_PLACE: f32 = 24.0;
const SAME_SPEED: f32 = 60.0;
/// The most frames of a trial that the player waits in, for a thing to come, to take it along or to let
/// it by: twenty seconds.
const WAITS: f32 = 1440.0;
/// How far a player moves in a frame, at least, not to be still.
const STILL: f32 = 0.2;
/// How far a player goes in a frame at most, unless something sends it.
const SENT: f32 = 60.0;
/// How near a move's start across a player is at it.
const AT_START: f32 = 8.0;
/// How far a thing has gone at most for a player to run off it all the same: a player's height.
const NOT_FAR: f32 = 56.0;
/// How far back from a move's start a player waits for what it goes on to: its width.
const STANDS_BACK: f32 = 32.0;
/// How near its end across a player on the ground stops.
const AT_END: f32 = 6.0;
/// Under this speed a player that is not on the ground stands on something all the same.
const STILL_SPEED: f32 = 1.0;
/// How near the middle of what carries it a player stands.
const NEAR_MIDDLE: f32 = 24.0;
/// The slowest a player is taken to run, to time a move by.
const SLOWEST: f32 = 100.0;
/// How near its end's height a swimmer is at it.
const LEVEL: f32 = 2.0;
/// The speed up that a player asks for to stay at its height in water: id's `SV_WaterMove`
/// (`WinQuake/sv_user.c`) has one that asks for no speed at all sink ("`wishvel[2] -= 60;`").
const HOVERS: f32 = 1.0;
/// How long a player is in the air before something holds it up there, and how long it then steers one way,
/// in seconds (NAV-4.11).
const LONGEST_FALL: f64 = 3.0;
const STEERS: f64 = 4.0;
/// How far round the next way is, in degrees: the eight of the compass in turn, each far from the last.
const TURNS: f32 = 135.0;
/// How near the start of its move a player makes the move from where it is, when something keeps it from
/// the start: a player's width.
const BY_START: f32 = 32.0;
/// How far ahead of its middle a player's box is clear when no wall is within the 24 units that the game
/// looks for one to throw it up at: its half width less, and a little.
const AHEAD: f32 = 9.0;
/// Where a player in water may face, in degrees.
const FACES: [f32; 8] = [0.0, 45.0, 90.0, 135.0, 180.0, 225.0, 270.0, 315.0];

/// What a move is made from: how the player is moving now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mover {
    /// Where it is, [`PLAYER_FEET`] over its feet whatever its game (NAV-3.1).
    pub at: Vec3,
    /// How fast it moves.
    pub velocity: Vec3,
    /// Whether it stands on something.
    pub on_ground: bool,
    /// The thing that it stands on and that moves, by its edict.
    pub carried_by: Option<usize>,
    /// The middle of that thing.
    pub carried_at: Option<Vec3>,
    /// Whether it swims: waist deep in a liquid or deeper.
    pub swims: bool,
    /// The numbers the level moves it by.
    pub motion: Motion,
    /// When the command that it makes now is run (NAV-3.4).
    pub command: CommandTimes,
}

impl Mover {
    /// Client `id` of `world`, `None` when it has no player.
    #[must_use]
    pub fn of(world: &World, progs: &Progs<'_>, id: ClientId) -> Option<Self> {
        let vector = |name| match world.edict_field(progs, id.edict(), name) {
            Some(QcValue::Vector(value)) => Some(Vec3::from_array(value)),
            Some(_) | None => None,
        };
        let flags = match world.edict_field(progs, id.edict(), "flags") {
            Some(QcValue::Float(flags)) => flags,
            Some(_) | None => return None,
        };
        let depth = match world.edict_field(progs, id.edict(), "waterlevel") {
            Some(QcValue::Float(depth)) => depth,
            Some(_) | None => 0.0,
        };
        let on_ground = (flags / FL_ONGROUND).rem_euclid(2.0) >= 1.0;
        let stands_on = match world.edict_field(progs, id.edict(), "groundentity") {
            Some(QcValue::Entity(under)) => under,
            Some(_) | None => 0,
        };
        let carried_by = Some(stands_on)
            .filter(|&under| on_ground && under > 0 && is_moving(world, progs, under));
        let raised = vector("mins")?.z() + PLAYER_FEET;
        let origin = vector("origin")?;
        Some(Self {
            at: origin.with_z(origin.z() + raised),
            velocity: vector("velocity")?,
            on_ground,
            carried_by,
            carried_at: carried_by.and_then(|n| middle_of(world, progs, n)),
            swims: depth >= WAIST_DEEP,
            motion: world.motion(),
            command: world.command_times(id).unwrap_or(EACH_FRAME),
        })
    }

    /// Whether it flies or falls. One that stands on what is no brush model, as a crate or a monster, is
    /// not on the ground for the game, but does not move either.
    pub(crate) fn is_in_the_air(&self) -> bool {
        !self.on_ground && !self.swims && self.velocity.length() >= STILL_SPEED
    }

    /// The command of a player that waits. One that is carried goes to the middle of what carries it, as
    /// over its edge it may catch on what the thing goes by, and turn it back (NAV-5.7).
    pub(crate) fn holds_on(&self) -> UserCmd {
        self.carried_at
            .map_or_else(UserCmd::default, |middle| self.keeps_to(middle))
    }

    /// The command of a player that stands at `middle`, and runs there when it is not.
    pub(crate) fn keeps_to(&self, middle: Vec3) -> UserCmd {
        let way = (middle - self.at).with_z(0.0);
        if way.length() <= NEAR_MIDDLE {
            return UserCmd::default();
        }
        UserCmd {
            angles: [0.0, way.y().atan2(way.x()).to_degrees(), 0.0],
            forward: RUN,
            ..UserCmd::default()
        }
    }

    /// Whether it stands or swims about where it is, and does not slide slowly down a slope (NAV-4.8).
    pub(crate) fn has_stopped(&self) -> bool {
        self.is_at_rest() && (self.swims || self.velocity.z().abs() < STILL_SPEED)
    }

    /// Whether it hardly moves.
    pub(crate) fn is_at_rest(&self) -> bool {
        self.velocity.length() < SAME_SPEED
    }

    /// The command of a player that stands while it thinks: it runs against the way that it still slides,
    /// so as not to slide off a ledge, and asks for no more than stops it. In water it faces away from the walls of the level, as the game
    /// throws up one that faces a wall there (NAV-4.4).
    pub(crate) fn stops(&self, areas: &Areas) -> UserCmd {
        if self.swims {
            let is_open = |&yaw: &f32| {
                let (y, x) = yaw.to_radians().sin_cos();
                let ahead = Vec3::new(x, y, 0.0) * AHEAD;
                areas.at(self.at + ahead).is_some()
            };
            let yaw = FACES.into_iter().find(is_open).unwrap_or(0.0);
            return UserCmd {
                angles: [0.0, yaw, 0.0],
                up: HOVERS,
                ..UserCmd::default()
            };
        }
        if !self.on_ground || self.is_at_rest() {
            return UserCmd::default();
        }
        let back = (-self.velocity.y()).atan2(-self.velocity.x());
        UserCmd {
            angles: [0.0, back.to_degrees(), 0.0],
            forward: self.gains(self.velocity.length()),
            ..UserCmd::default()
        }
    }

    /// Where a player that runs on as it does begins its next command.
    fn at_next_command(&self) -> Vec3 {
        self.at + self.velocity.with_z(0.0) * (self.command.begins + self.command.lasts)
    }

    /// Where it comes to rest when it runs against its speed from its next command on.
    pub(crate) fn slides_to(&self) -> Vec3 {
        let (way, speed) = self.velocity.with_z(0.0).normalize();
        self.at_next_command()
            + way * (speed * speed / (2.0 * self.motion.braking(RUN).max(SLOWEST)))
    }

    /// Whether a player on the ground is past `start` by its next command, and goes by near it now: one
    /// whose commands last long is never seen at it (NAV-3.7).
    fn passes(&self, start: Vec3) -> bool {
        let to = (start - self.at).with_z(0.0);
        let run = (self.at_next_command() - self.at).with_z(0.0);
        let (way, runs) = run.normalize();
        let along = to.dot(way);
        self.on_ground && (0.0..=runs).contains(&along) && (to - way * along).length() <= AT_START
    }

    /// The speed asked for that a player gains `more` by in a command (PHYS-9.7): one that asks for all it can
    /// gains so much that it lands past where it is to, or runs back when it is to stop.
    fn gains(&self, more: f32) -> f32 {
        if self.motion.accelerate > 0.0 && self.command.lasts > 0.0 {
            (more / (self.command.lasts * self.motion.accelerate)).min(RUN)
        } else {
            RUN
        }
    }

    /// How long it takes to run `length` units, in seconds.
    fn runs_for(&self, length: f32) -> f32 {
        length / self.motion.run_speed(RUN).max(SLOWEST)
    }

    /// How long it takes to run over the floor to `at`, in seconds.
    pub(crate) fn runs_to(&self, at: Vec3) -> f64 {
        f64::from(self.runs_for((at - self.at).with_z(0.0).length()))
    }

    /// How long it takes to fall from here to `height`, 0 when it is never there. The game takes the
    /// whole of what a command falls faster by off before it moves the player.
    fn falls_for(&self, height: f32) -> f32 {
        let gravity = self.motion.gravity;
        let up = self.velocity.z() - gravity * self.command.lasts / 2.0;
        let peak = up * up + 2.0 * gravity * (self.at.z() - height);
        if gravity <= 0.0 || peak < 0.0 {
            0.0
        } else {
            (up + peak.sqrt()) / gravity
        }
    }
}

/// What a player does in the air when it steers to nowhere (NAV-4.11).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Floats {
    /// The way that it steers, none while it may still fall, and until when.
    yaw: Option<f32>,
    until: Option<f64>,
}

impl Floats {
    pub(crate) const NEW: Self = Self {
        yaw: None,
        until: None,
    };

    /// The command of a player that is still in the air at `now`: `None` while it may still fall.
    pub(crate) fn steers(&mut self, now: f64) -> Option<UserCmd> {
        if now >= *self.until.get_or_insert(now + LONGEST_FALL) {
            self.yaw = Some(self.yaw.map_or(0.0, |yaw| yaw + TURNS));
            self.until = Some(now + STEERS);
        }
        self.yaw.map(|yaw| UserCmd {
            angles: [0.0, yaw, 0.0],
            forward: RUN,
            ..UserCmd::default()
        })
    }
}

/// A move being made (NAV-3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Making {
    made: Move,
    /// Where on the thing that takes it along the player stands, when it goes to a point on it.
    stand: Option<Vec3>,
    /// Whether the last command held the jump, which the game wants let go before the next.
    holds_jump: bool,
    /// Whether a leap has left the ground.
    leapt: bool,
    /// Whether what the move goes into has sent the player on its way (NAV-6.10).
    is_sent: bool,
    floats: Floats,
    /// Whether the player still goes to the move's start.
    stage: Stage,
    round: Round,
}

/// How far a move being made is (NAV-3.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// The player goes over the floor to the move's start.
    ToStart,
    /// It makes the move.
    Making,
}

/// What a player on the ground stands on, for the move that it makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Footing {
    /// The floor that the move goes to.
    There,
    /// A thing that goes down to that floor already.
    GoingDown,
    /// Anything else, as the floor that it came from.
    Elsewhere,
}

impl Making {
    /// `made`, from its start.
    #[must_use]
    pub const fn new(made: Move) -> Self {
        Self {
            made,
            stand: None,
            holds_jump: false,
            leapt: false,
            is_sent: false,
            floats: Floats::NEW,
            stage: Stage::Making,
            round: Round::NEW,
        }
    }

    /// `made`, from anywhere on the floor that it starts on: the player goes to its start first
    /// (NAV-3.7).
    #[must_use]
    pub const fn from_floor(made: Move) -> Self {
        Self {
            stage: Stage::ToStart,
            ..Self::new(made)
        }
    }

    /// The same, to stand at `stand` on the thing that takes the player there, and not in its middle.
    pub(crate) const fn to_stand_at(self, stand: Option<Vec3>) -> Self {
        Self { stand, ..self }
    }

    /// Where it is to stand on that thing.
    pub(crate) const fn stands_at(&self) -> Option<Vec3> {
        self.stand
    }

    /// The command of a player that something takes along.
    fn holds_on(&self, me: &Mover) -> UserCmd {
        self.stand
            .filter(|_| me.carried_by.is_some())
            .map_or_else(|| me.holds_on(), |stand| me.keeps_to(stand))
    }

    /// The move being made.
    #[must_use]
    pub const fn made(&self) -> &Move {
        &self.made
    }

    /// Whether the player stands and waits now (NAV-5.5): for the thing that it goes on to to come, or
    /// for the one it stands on to take it along.
    fn waits(&self, scene: &Scene<'_>, me: &Mover) -> bool {
        let off = (self.made.start - me.at).with_z(0.0).length();
        match (self.stage, self.made.travel) {
            (_, Travel::Ride) => off <= NEAR_MIDDLE || !scene.is_there(self.made.from),
            (Stage::ToStart, _) => {
                // One that is to leap off a thing goes on over it though it sets off, and any other
                // while that is not far (NAV-5.11).
                let goes_on =
                    self.made.travel == Travel::Leap || scene.is_near(self.made.from, NOT_FAR);
                (!goes_on && !scene.is_there(self.made.from))
                    || (off <= STANDS_BACK + AT_START && self.is_to_come(scene))
            }
            (Stage::Making, _) => false,
        }
    }

    /// Whether the thing that the move goes on to is yet to come. A player drops after one that goes down
    /// there already (NAV-5.13).
    fn is_to_come(&self, scene: &Scene<'_>) -> bool {
        self.made.lands == Lands::AtEnd
            && !scene.is_there(self.made.to)
            && !scene.goes_down_to(self.made.to)
    }

    /// The command of a player that waits for the thing that it goes on to: it stands back from the
    /// start, as from the edge it may touch what sets that off and hold it away (NAV-5.13).
    fn stands_back(&mut self, scene: &Scene<'_>, me: &Mover) -> UserCmd {
        self.holds_jump = false;
        let start = self.made.start;
        let (way, _) = (self.made.end - start).with_z(0.0).normalize();
        let back = start - way * STANDS_BACK;
        let is_floor = !me.swims && scene.place_at(back) == Some(self.made.from);
        let away = (if is_floor { back } else { start } - me.at).with_z(0.0);
        if away.length() <= AT_START {
            return me.stops(scene.areas);
        }
        self.round.command(me, away, || scene.moves_beside(me.at))
    }

    /// The command of the next frame, for the player as `me` has it in `scene` (NAV-3.2 to NAV-3.4).
    pub fn command(&mut self, scene: &Scene<'_>, me: &Mover) -> UserCmd {
        if self.made.travel == Travel::Ride && me.swims {
            return self.boards(me);
        }
        let is_from_there = me.carried_by.is_none() && scene.is_there(self.made.from);
        if self.stage == Stage::ToStart
            && self.made.travel != Travel::Ride
            && is_from_there
            && self.is_to_come(scene)
        {
            return self.stands_back(scene, me);
        }
        if self.waits(scene, me) {
            self.holds_jump = false;
            return self.holds_on(me);
        }
        // What moves takes the player aside, so that it passes the start and is never at it (NAV-5.11).
        let is_leaving = self.made.travel == Travel::Leap && !scene.is_there(self.made.from);
        if is_leaving && self.along(me.at) >= 0.0 {
            self.stage = Stage::Making;
        }
        // What it goes into may hold it up in the air, as a wind.
        if self.is_sent
            && me.is_in_the_air()
            && let Some(command) = self.floats.steers(scene.world.time())
        {
            return command;
        }
        self.runs_to_start(me, || scene.moves_beside(me.at))
            .unwrap_or_else(|| {
                let footing = self.footing(scene, me);
                self.steer(me, footing)
            })
    }

    /// The command of a player that gets on a thing in water: it comes down on to it, and waits at that
    /// height while the thing is away (NAV-5.10).
    fn boards(&self, me: &Mover) -> UserCmd {
        let way = self.made.start - me.at;
        let up = if way.z() < 0.0 {
            -RUN
        } else if way.z() > LEVEL {
            RUN
        } else {
            HOVERS
        };
        UserCmd {
            up,
            ..me.keeps_to(self.made.start)
        }
    }

    /// The command of a player that still goes over the floor to the move's start, `None` at it (NAV-3.7).
    fn runs_to_start(&mut self, me: &Mover, is_let_by: impl FnOnce() -> bool) -> Option<UserCmd> {
        let way = (self.made.start - me.at).with_z(0.0);
        if self.stage == Stage::Making
            || me.swims
            || way.length() <= AT_START
            || me.passes(self.made.start)
        {
            return None;
        }
        self.holds_jump = false;
        let command = self.round.command(me, way, is_let_by);
        // The start may be in a door that is shut now, over the same floor.
        let is_kept_off = self.round.is_held_up() && way.length() <= BY_START;
        (!is_kept_off).then_some(command)
    }

    fn footing(&self, scene: &Scene<'_>, me: &Mover) -> Footing {
        // Near its end it may still be on the floor that it came from, when either is narrow.
        let is_there = || {
            scene
                .place_at(me.at)
                .is_none_or(|place| place == self.made.to)
        };
        if me.carried_by.is_some() && scene.goes_down_to(self.made.to) {
            Footing::GoingDown
        } else if me.on_ground && !self.is_still_on(scene, me) && is_there() {
            Footing::There
        } else {
            Footing::Elsewhere
        }
    }

    /// The command of a player that makes the move from its start, and stands on `footing`.
    fn steer(&mut self, me: &Mover, footing: Footing) -> UserCmd {
        self.stage = Stage::Making;
        let end = self.made.end;
        let way = (end - me.at).with_z(0.0);
        let far = way.length();
        let level = (me.at.z() - end.z()).abs() < STEP_HEIGHT;
        let mut forward = RUN;
        let mut side = 0.0;
        let flies = !me.on_ground && !me.swims;
        // Over the top of a thing that sends it up, it has been sent, and goes no more to that thing.
        self.is_sent |= self.made.lands == Lands::Elsewhere && flies && me.at.z() > end.z();
        if self.is_sent {
            forward = 0.0;
        } else if flies && far > 0.0 {
            // What its speed lacks of the one that brings it to the end as it comes down.
            let falls_for = me.falls_for(end.z());
            if falls_for > 0.0 {
                let lacks = (way * (1.0 / falls_for) - me.velocity).with_z(0.0);
                let (toward, short) = lacks.normalize();
                let (ahead, _) = way.normalize();
                let right = Vec3::new(ahead.y(), -ahead.x(), 0.0);
                let asked = me.gains(short);
                forward = asked * toward.dot(ahead);
                side = asked * toward.dot(right);
            }
        }
        // Until it is off the ground the game may not have read the command that jumps.
        let jumps = me.on_ground
            && !self.is_sent
            && (self.holds_jump
                || match self.made.travel {
                    Travel::Walk
                    | Travel::Fall
                    | Travel::Swim
                    | Travel::ClimbOut
                    | Travel::Ride => false,
                    Travel::Jump => !level,
                    Travel::Leap => {
                        // The next command begins there, over the edge in the air.
                        !self.leapt && self.along(me.at_next_command()) >= self.made.edge
                    }
                });
        match footing {
            Footing::There if !jumps && far < AT_END => forward = 0.0,
            // It stands in the middle of the thing, to be near each way off.
            Footing::GoingDown if !jumps => return self.holds_on(me),
            Footing::There | Footing::GoingDown | Footing::Elsewhere => {}
        }
        self.leapt |= jumps;
        self.holds_jump = jumps;
        // In a liquid it swims up or down to its end's height, and out of it up over the rim.
        let climbs = self.made.travel == Travel::ClimbOut;
        let up = if !me.swims && !climbs {
            0.0
        } else if climbs || me.at.z() < end.z() - LEVEL {
            RUN
        } else if me.at.z() > end.z() + LEVEL {
            -RUN
        } else {
            0.0
        };
        UserCmd {
            angles: [0.0, way.y().atan2(way.x()).to_degrees(), 0.0],
            forward,
            side,
            up,
            buttons: if jumps || up > 0.0 { JUMP } else { 0 },
            ..UserCmd::default()
        }
    }

    /// How far along the move `at` is from its start.
    fn along(&self, at: Vec3) -> f32 {
        let (way, _) = (self.made.end - self.made.start).with_z(0.0).normalize();
        (at - self.made.start).with_z(0.0).dot(way)
    }

    /// Whether the player has made the move: it stands on the floor that the move goes to (NAV-3.5).
    #[must_use]
    pub fn is_made(&self, scene: &Scene<'_>, me: &Mover) -> bool {
        (me.on_ground || me.swims)
            && self.ends_at(scene.place_at(me.at))
            && !self.is_still_on(scene, me)
    }

    /// Whether the player still stands on a thing that it is to get off, though the floor beside that is as
    /// near under it.
    fn is_still_on(&self, scene: &Scene<'_>, me: &Mover) -> bool {
        me.carried_by.is_some() && scene.rests.thing(self.made.to) != me.carried_by
    }

    /// Whether a player that has come to rest at `place` has made the move.
    fn ends_at(&self, place: Option<PlaceId>) -> bool {
        // What sends the player may do so before it is at the move's start.
        let is_making = self.stage == Stage::Making
            || self.made.travel == Travel::Ride
            || self.made.lands == Lands::Elsewhere;
        is_making
            && place == Some(self.made.to)
            // One that leads no one knows where is over when the player is elsewhere.
            && (self.made.lands == Lands::AtEnd || self.made.to != self.made.from)
    }

    /// Makes the rest of the move with client `id` in a copy of the game of `scene`, from where the
    /// player is and as it moves now, and leaves that game as it was (NAV-3.7).
    #[must_use]
    pub fn tried(self, scene: &Scene<'_>, id: ClientId) -> Trial {
        Trying::new(self, scene, scene.world.copy_to_try(), id)
            .map_or(Trial::Untried, |trying| trying.whole(scene))
    }
}

/// A trial under way (NAV-3.6), which may be left and gone on with (NAV-4.4).
#[derive(Clone)]
pub(crate) struct Trying {
    pub(crate) making: Making,
    copy: World,
    id: ClientId,
    /// The player as the trial began, and as it is now in the copy.
    began: Mover,
    me: Mover,
    /// What the trial came to, once it is over.
    pub(crate) came_to: Option<Trial>,
    /// The frames made, and those of them that the player waited in.
    frames: f32,
    waited: f32,
    /// The most frames besides those waited in.
    most: f32,
    /// How many frames in a row the player has stood still.
    still: u16,
    /// Whether something sent the player elsewhere, as a teleporter does.
    is_sent: bool,
}

impl Trying {
    /// The trial of `making` in `copy`, a copy of the game of `scene`, `None` without a player.
    pub(crate) fn new(
        making: Making,
        scene: &Scene<'_>,
        copy: World,
        id: ClientId,
    ) -> Option<Self> {
        let me = Mover::of(&copy, scene.progs, id)?;
        let way = (making.made.start - me.at).with_z(0.0).length() + making.made.across();
        Some(Self {
            making,
            copy,
            id,
            began: me,
            me,
            came_to: None,
            frames: 0.0,
            waited: 0.0,
            most: f32::from(FRAMES) + (me.motion.jump_time() + me.runs_for(way)) * FRAMES_A_SECOND,
            still: 0,
            is_sent: false,
        })
    }

    /// How long the player has been at it, in seconds.
    pub(crate) fn time(&self) -> f64 {
        f64::from(self.frames / FRAMES_A_SECOND)
    }

    /// Whether what the trial says holds for the player as `me` has it: it began from about there and
    /// moving about so (NAV-4.4).
    pub(crate) fn holds_for(&self, me: &Mover) -> bool {
        let is_knocked = self.began.is_at_rest() && !me.is_at_rest();
        (me.at - self.began.at).length() < SAME_PLACE
            && (is_knocked || (me.velocity - self.began.velocity).length() < SAME_SPEED)
    }

    /// Where the player is in the trial now.
    pub(crate) const fn at(&self) -> Vec3 {
        self.me.at
    }

    /// Whether the player was swimming as the trial began.
    pub(crate) const fn began_in_water(&self) -> bool {
        self.began.swims
    }

    /// How the player is as the trial left it, when it has come to rest or was sent there.
    pub(crate) fn ended(&self) -> Option<&Mover> {
        let is_there = (self.me.on_ground || self.me.swims) && self.me.carried_by.is_none();
        (is_there && (self.still > STILL_FRAMES || self.is_sent)).then_some(&self.me)
    }

    /// The game as the trial has it.
    pub(crate) const fn world(&self) -> &World {
        &self.copy
    }

    /// The game as the trial left it.
    pub(crate) fn into_world(self) -> World {
        self.copy
    }

    /// The whole trial.
    fn whole(mut self, scene: &Scene<'_>) -> Trial {
        loop {
            self.goes_on(scene);
            if let Some(trial) = self.came_to {
                return trial;
            }
        }
    }

    /// Makes one frame more. `scene` is the player's own game, for what it knows.
    pub(crate) fn goes_on(&mut self, scene: &Scene<'_>) {
        self.came_to = self.frame(scene);
    }

    /// Makes one frame more, and says what the trial came to when that ended it.
    fn frame(&mut self, scene: &Scene<'_>) -> Option<Trial> {
        if self.frames >= self.most + self.waited {
            return Some(Trial::Missed(self.me.at));
        }
        let progs = scene.progs;
        let now = Scene {
            world: &self.copy,
            ..*scene
        };
        let is_sent_up = self.making.made.lands == Lands::Elsewhere && self.me.is_in_the_air();
        let waits = self.waited < WAITS
            && (self.me.carried_by.is_some()
                || is_sent_up
                || self.making.waits(&now, &self.me)
                || (self.still > 0 && now.moves_beside(self.me.at)));
        let command = self.making.command(&now, &self.me);
        self.copy.set_command(self.id, command);
        let frametime = f64::from(1.0 / FRAMES_A_SECOND);
        if self.copy.frame(progs, frametime).is_err() {
            return Some(Trial::Untried);
        }
        drop(self.copy.take_messages(self.id));
        self.frames += 1.0;
        if waits {
            self.waited += 1.0;
        }
        let Some(me) = Mover::of(&self.copy, progs, self.id) else {
            return Some(Trial::Untried);
        };
        let moved = me.at - self.me.at;
        self.me = me;
        if has_left_level(&mut self.copy, progs, self.id) {
            return Some(Trial::LevelEnd);
        }
        let is_sent_now = moved.with_z(0.0).length() > SENT;
        if is_sent_now {
            // One put in solid, as in a shut door, is back where it was before (PHYS-8.7).
            if self.frames < FIRST_FRAME {
                return Some(Trial::Untried);
            }
            self.is_sent = true;
        }
        let now = Scene {
            world: &self.copy,
            ..*scene
        };
        if self.making.is_made(&now, &me) {
            return Some(Trial::Made(self.frames / FRAMES_A_SECOND));
        }
        // One sent out of water swims in the game's fields until its next frame.
        if self.is_sent && !is_sent_now && (me.on_ground || me.swims) {
            return Some(Trial::Missed(me.at));
        }
        if moved.length() >= STILL {
            self.still = 0;
        } else if !waits {
            self.still = self.still.saturating_add(1);
        }
        (self.still > STILL_FRAMES).then_some(Trial::Missed(me.at))
    }
}

/// What a trial of a move came to (NAV-3.6).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trial {
    /// The player made it, in so many seconds.
    Made(f32),
    /// The player ended here instead.
    Missed(Vec3),
    /// The level ended.
    LevelEnd,
    /// The game did not put the player at the start, or stopped.
    Untried,
}

impl Move {
    /// Tries it with client `id` in a copy of the game of `scene`, which it leaves as it was (NAV-3.6).
    #[must_use]
    pub fn tried(&self, scene: &Scene<'_>, id: ClientId) -> Trial {
        let progs = scene.progs;
        let mut copy = scene.world.copy_to_try();
        let Some(before) = Mover::of(&copy, progs, id) else {
            return Trial::Untried;
        };
        if !self.place(&mut copy, progs, id, &before) {
            return Trial::Untried;
        }
        Trying::new(Making::new(*self), scene, copy, id)
            .map_or(Trial::Untried, |trying| trying.whole(scene))
    }

    /// Puts the player at its start, at rest or, for a leap, at the run it needs; false when the
    /// game does not take it.
    fn place(&self, world: &mut World, progs: &Progs<'_>, id: ClientId, before: &Mover) -> bool {
        let Some(QcValue::Vector([_, _, height])) = world.edict_field(progs, id.edict(), "origin")
        else {
            return false;
        };
        let raised = before.at.z() - height;
        let origin = self.start.with_z(self.start.z() - raised);
        let velocity = match self.travel {
            Travel::Walk
            | Travel::Jump
            | Travel::Fall
            | Travel::Swim
            | Travel::ClimbOut
            | Travel::Ride => Vec3::ZERO,
            Travel::Leap => {
                let (way, _) = (self.end - self.start).with_z(0.0).normalize();
                way * before.motion.run_speed(RUN)
            }
        };
        [("origin", origin), ("velocity", velocity)]
            .into_iter()
            .all(|(field, value)| {
                let value = QcValue::Vector(value.get());
                world
                    .set_field_value(progs, id.edict(), field, &value)
                    .is_ok()
            })
    }
}

/// Whether client `id` has left the level: another is to load, or the intermission holds the
/// player, as id's `execute_changelevel` does ("`other.movetype = MOVETYPE_NONE;`", "`other.solid =
/// SOLID_NOT;`").
pub fn has_left_level(world: &mut World, progs: &Progs<'_>, id: ClientId) -> bool {
    let is_zero = |name| matches!(world.edict_field(progs, id.edict(), name), Some(QcValue::Float(value)) if value.abs() < 1.0);
    (is_zero("movetype") && is_zero("solid")) || world.take_host_command().is_some()
}

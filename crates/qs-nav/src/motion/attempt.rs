// SPDX-License-Identifier: GPL-3.0-or-later

//! How a move is made (NAV-3), and whether it can be: the same routine makes a move for a bot and
//! tries it in a copy of the game. Quake III tries a jump so before it keeps it
//! (`AAS_PredictClientMovement`), with movement code of its own; here it is the game's.
//!
//! Implements NAV-3.

#[cfg(test)]
mod tests;

use qs_sim::{ClientId, STEP_HEIGHT, UserCmd};
use qs_units::Vec3;

use crate::areas::PlaceId;
use crate::motion::player::{AirSteering, Player, SAME_SPEED};
use crate::motion::sidestep::Sidestep;
use crate::motion::trial::{Outcome, Trial};
use crate::moves::leaps::DROP;
use crate::moves::{Lands, Move, Travel};
use crate::moving::scene::Scene;

/// The speed a player asks for, more than any game lets it run at.
pub(crate) const RUN: f32 = 400.0;
/// The button a jump holds.
const JUMP: u8 = 2;
/// How near a move's start across a player is at it.
pub(crate) const AT_START: f32 = 8.0;
/// How far a thing has gone at most for a player to run off it all the same: a player's height.
const NOT_FAR: f32 = 56.0;
/// How far back from a move's start a player waits for what it goes on to: its width.
const STANDS_BACK: f32 = 32.0;
/// How near its end across a player on the ground stops.
const AT_END: f32 = 6.0;
/// How near the middle of what carries it a player stands.
pub(crate) const NEAR_MIDDLE: f32 = 24.0;
/// How near its end's height a swimmer is at it.
const LEVEL: f32 = 2.0;
/// The speed up that a player asks for to stay at its height in water: id's `SV_WaterMove`
/// (`WinQuake/sv_user.c`) has one that asks for no speed at all sink ("`wishvel[2] -= 60;`").
pub(crate) const HOVERS: f32 = 1.0;
/// How near the start of its move a player makes the move from where it is, when something keeps it
/// from the start: a player's width.
const BY_START: f32 = 32.0;

/// How far a player at rest runs until it is about as fast as it goes, under id's `sv_accelerate`.
const RUNS_UP: f32 = 24.0;

/// How deep the floor drops at an edge that a player does not slide over: two steps.
pub(crate) const SLIDES_OFF: f32 = 2.0 * STEP_HEIGHT;

/// A move being made (NAV-3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Attempt {
    pub(crate) planned: Move,
    /// Where on the thing that takes it along the player stands, when it goes to a point on it.
    stand: Option<Vec3>,
    /// Whether the last command held the jump, which the game wants let go before the next.
    holds_jump: bool,
    /// Whether a leap has left the ground.
    leapt: bool,
    /// Whether what the move goes into has sent the player on its way (NAV-6.10).
    is_sent: bool,
    air: AirSteering,
    /// Whether the player still goes to the move's start.
    stage: Stage,
    sidestep: Sidestep,
}

impl Attempt {
    /// `made`, from its start.
    #[must_use]
    pub const fn new(mv: Move) -> Self {
        Self {
            planned: mv,
            stand: None,
            holds_jump: false,
            leapt: false,
            is_sent: false,
            air: AirSteering::NEW,
            stage: Stage::Making,
            sidestep: Sidestep::NEW,
        }
    }

    /// `made`, from anywhere on the floor that it starts on: the player goes to its start first
    /// (NAV-3.7).
    #[must_use]
    pub const fn from_floor(mv: Move) -> Self {
        Self {
            stage: Stage::ToStart,
            ..Self::new(mv)
        }
    }

    /// The same, to stand at `stand` on the thing that takes the player there, and not in its
    /// middle.
    pub(crate) const fn to_stand_at(self, stand: Option<Vec3>) -> Self {
        Self { stand, ..self }
    }

    /// Where it is to stand on that thing.
    pub(crate) const fn stands_at(&self) -> Option<Vec3> {
        self.stand
    }

    /// The command of a player that something takes along.
    fn holds_on(&self, me: &Player) -> UserCmd {
        self.stand
            .filter(|_| me.carried_by.is_some())
            .map_or_else(|| me.holds_on(), |stand| me.keeps_to(stand))
    }

    /// The move being made.
    #[must_use]
    pub const fn planned(&self) -> &Move {
        &self.planned
    }

    /// Whether the player stands and waits now (NAV-5.5): for the thing that it goes on to to come,
    /// or for the one it stands on to take it along.
    pub(crate) fn waits(&self, scene: &Scene<'_>, me: &Player) -> bool {
        let off = (self.planned.start - me.at).with_z(0.0).length();
        match (self.stage, self.planned.travel) {
            (_, Travel::Ride) => off <= NEAR_MIDDLE || !scene.is_there(self.planned.from),
            (Stage::ToStart, _) => {
                // One that is to leap off a thing goes on over it though it sets off, and any other
                // while that is not far (NAV-5.11).
                let goes_on = self.planned.travel == Travel::Leap
                    || scene.is_near(self.planned.from, NOT_FAR);
                (!goes_on && !scene.is_there(self.planned.from))
                    || (off <= STANDS_BACK + AT_START && self.is_to_come(scene))
            }
            (Stage::Making, _) => false,
        }
    }

    /// Whether the thing that the move goes on to is yet to come. A player drops after one that
    /// goes down there already (NAV-5.13).
    fn is_to_come(&self, scene: &Scene<'_>) -> bool {
        self.planned.lands == Lands::AtEnd
            && !scene.is_there(self.planned.to)
            && !scene.goes_down_to(self.planned.to)
    }

    /// Whether the thing that the player waits for is at rest elsewhere, and is not about to set
    /// off (NAV-5.6).
    pub(crate) fn waits_in_vain(&self, scene: &Scene<'_>) -> bool {
        self.stage == Stage::ToStart
            && self.is_to_come(scene)
            && !scene.sets_off_by_itself(self.planned.to)
    }

    /// The command of a player that waits for the thing that it goes on to: it stands back from the
    /// start, as from the edge it may touch what sets that off and hold it away (NAV-5.13).
    fn stands_back(&mut self, scene: &Scene<'_>, me: &Player) -> UserCmd {
        self.holds_jump = false;
        let start = self.planned.start;
        let (way, _) = (self.planned.end - start).with_z(0.0).normalize();
        let back = start - way * STANDS_BACK;
        let is_floor = !me.swims && scene.place_at(back) == Some(self.planned.from);
        let away = (if is_floor { back } else { start } - me.at).with_z(0.0);
        if away.length() <= AT_START {
            return me.stops(scene.areas);
        }
        self.sidestep
            .command(me, away, || scene.moves_beside(me.at))
    }

    /// The command of the next frame, for the player as `me` has it in `scene` (NAV-3.2 to
    /// NAV-3.4).
    pub fn command(&mut self, scene: &Scene<'_>, me: &Player) -> UserCmd {
        if self.planned.travel == Travel::Ride && me.swims {
            return self.boards(me);
        }
        let is_from_there = me.carried_by.is_none() && scene.is_there(self.planned.from);
        if self.stage == Stage::ToStart
            && self.planned.travel != Travel::Ride
            && is_from_there
            && self.is_to_come(scene)
        {
            return self.stands_back(scene, me);
        }
        if self.waits(scene, me) {
            self.holds_jump = false;
            return self.holds_on(me);
        }
        // What moves takes the player aside, so that it passes the start and is never at it
        // (NAV-5.11).
        let is_leaving = self.planned.travel == Travel::Leap && !scene.is_there(self.planned.from);
        if is_leaving && self.along(me.at) >= 0.0 {
            self.stage = Stage::Making;
        }
        // What it goes into may hold it up in the air, as a wind.
        if self.is_sent
            && me.is_in_the_air()
            && let Some(command) = self.air.steers(scene.world.time())
        {
            return command;
        }
        self.runs_to_start(me, || scene.moves_beside(me.at))
            .or_else(|| {
                let slides_off = me.carried_by.is_none()
                    && scene.is_over_a_drop(me.at, me.slides_to(), SLIDES_OFF);
                let stops = self.slides_aside(me) && !slides_off;
                stops.then(|| me.stops(scene.areas))
            })
            .unwrap_or_else(|| {
                let footing = self.footing(scene, me);
                self.steer(me, footing)
            })
    }

    /// The command of a player that gets on a thing in water: it comes down on to it, and waits at
    /// that height while the thing is away (NAV-5.10).
    fn boards(&self, me: &Player) -> UserCmd {
        let way = self.planned.start - me.at;
        let up = if way.z() < 0.0 {
            -RUN
        } else if way.z() > LEVEL {
            RUN
        } else {
            HOVERS
        };
        UserCmd {
            up,
            ..me.keeps_to(self.planned.start)
        }
    }

    /// The command of a player that still goes over the floor to the move's start, `None` at it
    /// (NAV-3.7).
    fn runs_to_start(&mut self, me: &Player, is_let_by: impl FnOnce() -> bool) -> Option<UserCmd> {
        let way = (self.planned.start - me.at).with_z(0.0);
        if self.stage == Stage::Making
            || me.swims
            || way.length() <= AT_START
            || me.passes(self.planned.start)
            || self.is_past_start(me)
        {
            return None;
        }
        self.holds_jump = false;
        let command = self.sidestep.command(me, way, is_let_by);
        // The start may be in a door that is shut now, over the same floor.
        let is_kept_off = self.sidestep.is_held_up() && way.length() <= BY_START;
        (!is_kept_off).then_some(command)
    }

    /// Whether a player at the start of a leap still slides so that it would leave the edge beside
    /// its line, or too slow, and has the run to gain its speed anew once it has stopped: it hardly
    /// gains any in the air (NAV-3.7).
    fn slides_aside(&self, me: &Player) -> bool {
        let (way, _) = (self.planned.end - self.planned.start)
            .with_z(0.0)
            .normalize();
        let across = me.velocity.with_z(0.0);
        self.planned.travel == Travel::Leap
            && self.stage == Stage::ToStart
            && self.planned.edge >= RUNS_UP
            && me.on_ground
            && (across - way * across.dot(way).max(0.0)).length() > SAME_SPEED
    }

    /// Whether a player that walks or drops has gone by the start already, near it: it does not
    /// turn back for it (NAV-3.7).
    fn is_past_start(&self, me: &Player) -> bool {
        let walks = matches!(self.planned.travel, Travel::Walk | Travel::Fall);
        let off = (self.planned.start - me.at).with_z(0.0).length();
        walks && self.planned.lands == Lands::AtEnd && self.along(me.at) >= 0.0 && off <= BY_START
    }

    fn footing(&self, scene: &Scene<'_>, me: &Player) -> Footing {
        // Near its end it may still be on the floor that it came from, when either is narrow.
        let is_there = || {
            scene
                .place_at(me.at)
                .is_none_or(|place| place == self.planned.to)
        };
        if me.carried_by.is_some() && scene.goes_down_to(self.planned.to) {
            Footing::GoingDown
        } else if me.on_ground && !self.is_still_on(scene, me) && is_there() {
            Footing::There
        } else if self.planned.travel == Travel::Leap
            && me.on_ground
            // What carries it is no floor of the level's.
            && me.carried_by.is_none()
            && scene.is_over_a_drop(me.at, me.at_next_command(), DROP)
        {
            Footing::Edge
        } else {
            Footing::Elsewhere
        }
    }

    /// The command of a player that makes the move from its start, and stands on `footing`.
    fn steer(&mut self, me: &Player, footing: Footing) -> UserCmd {
        self.stage = Stage::Making;
        let end = self.planned.end;
        let way = (end - me.at).with_z(0.0);
        let far = way.length();
        let level = (me.at.z() - end.z()).abs() < STEP_HEIGHT;
        let mut forward = RUN;
        let mut side = 0.0;
        let flies = !me.on_ground && !me.swims;
        // Over the top of a thing that sends it up, it has been sent, and goes no more to that
        // thing.
        self.is_sent |= self.planned.lands == Lands::Elsewhere && flies && me.at.z() > end.z();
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
                || match self.planned.travel {
                    Travel::Walk
                    | Travel::Fall
                    | Travel::Swim
                    | Travel::ClimbOut
                    | Travel::Ride => false,
                    Travel::Jump => !level,
                    Travel::Leap => {
                        // The next command begins there, over the edge in the air. Beside its line
                        // the player may come to the edge sooner.
                        let is_far = self.along(me.at_next_command()) >= self.planned.edge;
                        !self.leapt && (is_far || footing == Footing::Edge)
                    }
                });
        match footing {
            Footing::There if !jumps && far < AT_END => forward = 0.0,
            // It stands in the middle of the thing, to be near each way off.
            Footing::GoingDown if !jumps => return self.holds_on(me),
            Footing::There | Footing::GoingDown | Footing::Edge | Footing::Elsewhere => {}
        }
        self.leapt |= jumps;
        self.holds_jump = jumps;
        // In a liquid it swims up or down to its end's height, and out of it up over the rim.
        let climbs = self.planned.travel == Travel::ClimbOut;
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
        let (way, _) = (self.planned.end - self.planned.start)
            .with_z(0.0)
            .normalize();
        (at - self.planned.start).with_z(0.0).dot(way)
    }

    /// Whether the player has made the move: it stands on the floor that the move goes to
    /// (NAV-3.5).
    #[must_use]
    pub fn is_made(&self, scene: &Scene<'_>, me: &Player) -> bool {
        (me.on_ground || me.swims)
            && self.ends_at(self.reaches(scene, me.at))
            && !self.is_still_on(scene, me)
    }

    /// The place at `at`, which is the end of a ride wherever that is on the top of what the player
    /// rides: on its way to the middle it may come to another floor there.
    fn reaches(&self, scene: &Scene<'_>, at: Vec3) -> Option<PlaceId> {
        let place = scene.place_at(at)?;
        let rides_there =
            self.planned.travel == Travel::Ride && scene.things.are_on_one(place, self.planned.to);
        Some(if rides_there { self.planned.to } else { place })
    }

    /// Whether the player still stands on a thing that it is to get off, though the floor beside
    /// that is as near under it.
    fn is_still_on(&self, scene: &Scene<'_>, me: &Player) -> bool {
        me.carried_by.is_some() && scene.things.thing(self.planned.to) != me.carried_by
    }

    /// Whether a player that has come to rest at `place` has made the move.
    fn ends_at(&self, place: Option<PlaceId>) -> bool {
        // What sends the player may do so before it is at the move's start.
        let is_making = self.stage == Stage::Making
            || self.planned.travel == Travel::Ride
            || self.planned.lands == Lands::Elsewhere;
        is_making
            && place == Some(self.planned.to)
            // One that leads no one knows where is over when the player is elsewhere.
            && (self.planned.lands == Lands::AtEnd || self.planned.to != self.planned.from)
    }

    /// Makes the rest of the move with client `id` in a copy of the game of `scene`, from where the
    /// player is and as it moves now, and leaves that game as it was (NAV-3.7).
    #[must_use]
    pub fn tried(self, scene: &Scene<'_>, id: ClientId) -> Outcome {
        Trial::new(self, scene, scene.world.copy_to_try(), id)
            .map_or(Outcome::Untried, |trial| trial.whole(scene))
    }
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
    /// The last of the floor that it came from: its next command begins past that.
    Edge,
    /// Anything else, as the floor that it came from.
    Elsewhere,
}

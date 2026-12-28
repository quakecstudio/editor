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
use crate::motion::prediction::{MovePrediction, PredictionResult};
use crate::motion::sidestep::Sidestep;
use crate::moving::scene::Scene;
use crate::reachability::leaps::MIN_LEAP_DROP;
use crate::reachability::{Landing, Reachability, TravelType};

/// The speed a player asks for, more than any game lets it run at.
pub(crate) const RUN_COMMAND_SPEED: f32 = 400.0;
/// The button a jump holds.
const JUMP_BUTTON: u8 = 2;
/// How near a move's start across a player is at it.
pub(crate) const START_TOLERANCE: f32 = 8.0;
/// How far an entity has gone at most for a player to run off it all the same: a player's height.
const MAX_PLATFORM_TRAVEL: f32 = 56.0;
/// How far back from a move's start a player waits for what it goes on to: its width.
const STAND_BACK_DISTANCE: f32 = 32.0;
/// How near its end across a player on the ground stops.
const END_TOLERANCE: f32 = 6.0;
/// How near the middle of what carries it a player stands.
pub(crate) const MIDDLE_TOLERANCE: f32 = 24.0;
/// How near its end's height a swimmer is at it.
const HEIGHT_TOLERANCE: f32 = 2.0;
/// The speed up that a player asks for to stay at its height in water: id's `SV_WaterMove`
/// (`WinQuake/sv_user.c`) has one that asks for no speed at all sink ("`wishvel[2] -= 60;`").
pub(crate) const HOVER_SPEED: f32 = 1.0;
/// How near the start of its move a player makes the move from where it is, when something keeps it
/// from the start: a player's width.
const START_AREA: f32 = 32.0;

/// How far a player at rest runs until it is about as fast as it goes, under id's `sv_accelerate`.
const RUN_UP_DISTANCE: f32 = 24.0;

/// How deep the floor drops at an edge that a player does not slide over: two steps.
pub(crate) const DEEP_EDGE: f32 = 2.0 * STEP_HEIGHT;

/// A move being made (NAV-3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TravelState {
    pub(crate) reachability: Reachability,
    /// Where on the entity that takes it along the player stands, when it goes to a point on it.
    stand_point: Option<Vec3>,
    /// Whether the last command held the jump, which the game wants let go before the next.
    jump_held: bool,
    /// Whether a leap has left the ground.
    has_left_ground: bool,
    /// Whether what the move goes into has sent the player on its way (NAV-6.10).
    is_teleported: bool,
    air_steering: AirSteering,
    /// Whether the player still goes to the move's start.
    stage: Stage,
    sidestep: Sidestep,
}

impl TravelState {
    /// `made`, from its start.
    #[must_use]
    pub const fn new(reach: Reachability) -> Self {
        Self {
            reachability: reach,
            stand_point: None,
            jump_held: false,
            has_left_ground: false,
            is_teleported: false,
            air_steering: AirSteering::NEW,
            stage: Stage::Travelling,
            sidestep: Sidestep::NEW,
        }
    }

    /// `made`, from anywhere on the floor that it starts on: the player goes to its start first
    /// (NAV-3.7).
    #[must_use]
    pub const fn from_floor(reach: Reachability) -> Self {
        Self {
            stage: Stage::GoingToStart,
            ..Self::new(reach)
        }
    }

    /// The same, to stand at `stand` on the entity that takes the player there, and not in its
    /// middle.
    pub(crate) const fn to_stand_at(self, stand: Option<Vec3>) -> Self {
        Self {
            stand_point: stand,
            ..self
        }
    }

    /// Where it is to stand on that entity.
    pub(crate) const fn stand_point(&self) -> Option<Vec3> {
        self.stand_point
    }

    /// The command of a player that something takes along.
    fn ride_command(&self, me: &Player) -> UserCmd {
        self.stand_point
            .filter(|_| me.platform.is_some())
            .map_or_else(|| me.wait_command(), |stand| me.stand_at_command(stand))
    }

    /// The move being made.
    #[must_use]
    pub const fn planned(&self) -> &Reachability {
        &self.reachability
    }

    /// Whether the player stands and waits now (NAV-5.5): for the entity that it goes on to to
    /// come, or for the one it stands on to take it along.
    pub(crate) fn is_waiting(&self, scene: &Scene<'_>, me: &Player) -> bool {
        let off = (self.reachability.start - me.position).with_z(0.0).length();
        match (self.stage, self.reachability.travel_type) {
            (_, TravelType::Elevator) => {
                off <= MIDDLE_TOLERANCE || !scene.is_there(self.reachability.from)
            }
            (Stage::GoingToStart, _) => {
                // One that is to leap off an entity goes on over it though it sets off, and any
                // other while that is not far (NAV-5.11).
                let goes_on = self.reachability.travel_type == TravelType::Leap
                    || scene.is_near(self.reachability.from, MAX_PLATFORM_TRAVEL);
                (!goes_on && !scene.is_there(self.reachability.from))
                    || (off <= STAND_BACK_DISTANCE + START_TOLERANCE
                        && self.is_destination_away(scene))
            }
            (Stage::Travelling, _) => false,
        }
    }

    /// Whether the entity that the move goes on to is yet to come. A player drops after one that
    /// goes down there already (NAV-5.13).
    fn is_destination_away(&self, scene: &Scene<'_>) -> bool {
        self.reachability.landing == Landing::Destination
            && !scene.is_there(self.reachability.to)
            && !scene.is_descending_to(self.reachability.to)
    }

    /// Whether the entity that the player waits for is at rest elsewhere, and is not about to set
    /// off (NAV-5.6).
    pub(crate) fn is_waiting_in_vain(&self, scene: &Scene<'_>) -> bool {
        self.stage == Stage::GoingToStart
            && self.is_destination_away(scene)
            && !scene.starts_by_itself(self.reachability.to)
    }

    /// The command of a player that waits for the entity that it goes on to: it stands back from
    /// the start, as from the edge it may touch what sets that off and hold it away (NAV-5.13).
    fn stand_back_command(&mut self, scene: &Scene<'_>, me: &Player) -> UserCmd {
        self.jump_held = false;
        let start = self.reachability.start;
        let (way, _) = (self.reachability.end - start).with_z(0.0).normalize();
        let back = start - way * STAND_BACK_DISTANCE;
        let is_floor = !me.is_swimming && scene.place_at(back) == Some(self.reachability.from);
        let away = (if is_floor { back } else { start } - me.position).with_z(0.0);
        if away.length() <= START_TOLERANCE {
            return me.brake_command(scene.areas);
        }
        self.sidestep
            .command(me, away, || scene.has_motion_near(me.position))
    }

    /// The command of the next frame, for the player as `me` has it in `scene` (NAV-3.2 to
    /// NAV-3.4).
    pub fn command(&mut self, scene: &Scene<'_>, me: &Player) -> UserCmd {
        if self.reachability.travel_type == TravelType::Elevator && me.is_swimming {
            return self.board_command(me);
        }
        let is_from_there = me.platform.is_none() && scene.is_there(self.reachability.from);
        if self.stage == Stage::GoingToStart
            && self.reachability.travel_type != TravelType::Elevator
            && is_from_there
            && self.is_destination_away(scene)
        {
            return self.stand_back_command(scene, me);
        }
        if self.is_waiting(scene, me) {
            self.jump_held = false;
            return self.ride_command(me);
        }
        // What moves takes the player aside, so that it passes the start and is never at it
        // (NAV-5.11).
        let is_leaving = self.reachability.travel_type == TravelType::Leap
            && !scene.is_there(self.reachability.from);
        if is_leaving && self.along(me.position) >= 0.0 {
            self.stage = Stage::Travelling;
        }
        // What it goes into may hold it up in the air, as a wind.
        if self.is_teleported
            && me.is_in_the_air()
            && let Some(command) = self.air_steering.steer_command(scene.world.time())
        {
            return command;
        }
        self.run_to_start_command(me, || scene.has_motion_near(me.position))
            .or_else(|| {
                let slides_off = me.platform.is_none()
                    && scene.is_over_a_drop(me.position, me.stopping_position(), DEEP_EDGE);
                let stops = self.is_sliding_aside(me) && !slides_off;
                stops.then(|| me.brake_command(scene.areas))
            })
            .unwrap_or_else(|| {
                let footing = self.footing(scene, me);
                self.steer(me, footing)
            })
    }

    /// The command of a player that gets on an entity in water: it comes down on to it, and waits
    /// at that height while the entity is away (NAV-5.10).
    fn board_command(&self, me: &Player) -> UserCmd {
        let way = self.reachability.start - me.position;
        let up = if way.z() < 0.0 {
            -RUN_COMMAND_SPEED
        } else if way.z() > HEIGHT_TOLERANCE {
            RUN_COMMAND_SPEED
        } else {
            HOVER_SPEED
        };
        UserCmd {
            up,
            ..me.stand_at_command(self.reachability.start)
        }
    }

    /// The command of a player that still goes over the floor to the move's start, `None` at it
    /// (NAV-3.7).
    fn run_to_start_command(
        &mut self,
        me: &Player,
        is_let_by: impl FnOnce() -> bool,
    ) -> Option<UserCmd> {
        let way = (self.reachability.start - me.position).with_z(0.0);
        if self.stage == Stage::Travelling
            || me.is_swimming
            || way.length() <= START_TOLERANCE
            || me.passes_start(self.reachability.start)
            || self.is_past_start(me)
        {
            return None;
        }
        self.jump_held = false;
        let command = self.sidestep.command(me, way, is_let_by);
        // The start may be in a door that is shut now, over the same floor.
        let is_kept_off = self.sidestep.is_held_up() && way.length() <= START_AREA;
        (!is_kept_off).then_some(command)
    }

    /// Whether a player at the start of a leap still slides so that it would leave the edge beside
    /// its line, or too slow, and has the run to gain its speed anew once it has stopped: it hardly
    /// gains any in the air (NAV-3.7).
    fn is_sliding_aside(&self, me: &Player) -> bool {
        let (way, _) = (self.reachability.end - self.reachability.start)
            .with_z(0.0)
            .normalize();
        let across = me.velocity.with_z(0.0);
        self.reachability.travel_type == TravelType::Leap
            && self.stage == Stage::GoingToStart
            && self.reachability.takeoff >= RUN_UP_DISTANCE
            && me.on_ground
            && (across - way * across.dot(way).max(0.0)).length() > SAME_SPEED
    }

    /// Whether a player that walks or drops has gone by the start already, near it: it does not
    /// turn back for it (NAV-3.7).
    fn is_past_start(&self, me: &Player) -> bool {
        let walks = matches!(
            self.reachability.travel_type,
            TravelType::Walk | TravelType::WalkOffLedge
        );
        let off = (self.reachability.start - me.position).with_z(0.0).length();
        walks
            && self.reachability.landing == Landing::Destination
            && self.along(me.position) >= 0.0
            && off <= START_AREA
    }

    fn footing(&self, scene: &Scene<'_>, me: &Player) -> Footing {
        // Near its end it may still be on the floor that it came from, when either is narrow.
        let is_there = || {
            scene
                .place_at(me.position)
                .is_none_or(|place| place == self.reachability.to)
        };
        if me.platform.is_some() && scene.is_descending_to(self.reachability.to) {
            Footing::DescendingPlatform
        } else if me.on_ground && !self.is_still_on(scene, me) && is_there() {
            Footing::Destination
        } else if self.reachability.travel_type == TravelType::Leap
            && me.on_ground
            // What carries it is no floor of the level's.
            && me.platform.is_none()
            && scene.is_over_a_drop(me.position, me.next_command_position(), MIN_LEAP_DROP)
        {
            Footing::DepartureEdge
        } else {
            Footing::Elsewhere
        }
    }

    /// The command of a player that makes the move from its start, and stands on `footing`.
    fn steer(&mut self, me: &Player, footing: Footing) -> UserCmd {
        self.stage = Stage::Travelling;
        let end = self.reachability.end;
        let way = (end - me.position).with_z(0.0);
        let flies = !me.on_ground && !me.is_swimming;
        // A player over the top of the entity that sends it up is on its way, and goes to that
        // entity no more.
        self.is_teleported |=
            self.reachability.landing == Landing::Elsewhere && flies && me.position.z() > end.z();
        let jumps = self.should_jump(me, footing);
        if footing == Footing::DescendingPlatform && !jumps {
            // The player stands in the middle of the entity, to be near each way off.
            return self.ride_command(me);
        }
        self.has_left_ground |= jumps;
        self.jump_held = jumps;
        let stops = footing == Footing::Destination && !jumps && way.length() < END_TOLERANCE;
        let (forward, side) = if self.is_teleported || stops {
            (0.0, 0.0)
        } else if flies {
            self.air_speeds(me)
        } else {
            (RUN_COMMAND_SPEED, 0.0)
        };
        let up = self.swim_speed(me);
        UserCmd {
            angles: [0.0, way.y().atan2(way.x()).to_degrees(), 0.0],
            forward,
            side,
            up,
            buttons: if jumps || up > 0.0 { JUMP_BUTTON } else { 0 },
            ..UserCmd::default()
        }
    }

    /// The speeds, forward and to the right, that a player in the air asks for: what its own speed
    /// lacks of the one that brings it to the move's end as it comes down.
    fn air_speeds(&self, me: &Player) -> (f32, f32) {
        let end = self.reachability.end;
        let way = (end - me.position).with_z(0.0);
        let falls_for = me.fall_time_to(end.z());
        if way.length() <= 0.0 || falls_for <= 0.0 {
            return (RUN_COMMAND_SPEED, 0.0);
        }
        let lacks = (way * (1.0 / falls_for) - me.velocity).with_z(0.0);
        let (toward, short) = lacks.normalize();
        let (ahead, _) = way.normalize();
        let right = Vec3::new(ahead.y(), -ahead.x(), 0.0);
        let asked = me.speed_to_gain(short);
        (asked * toward.dot(ahead), asked * toward.dot(right))
    }

    /// Whether the player holds the jump in this command.
    fn should_jump(&self, me: &Player, footing: Footing) -> bool {
        if !me.on_ground || self.is_teleported {
            return false;
        }
        // The game may not have read the command that jumps until the player is off the ground.
        if self.jump_held {
            return true;
        }
        match self.reachability.travel_type {
            TravelType::Walk
            | TravelType::WalkOffLedge
            | TravelType::Swim
            | TravelType::WaterJump
            | TravelType::Elevator => false,
            TravelType::BarrierJump => {
                (me.position.z() - self.reachability.end.z()).abs() >= STEP_HEIGHT
            }
            TravelType::Leap => {
                // The next command begins there, over the edge in the air. A player beside the line
                // of its leap may come to the edge sooner.
                let is_at_takeoff =
                    self.along(me.next_command_position()) >= self.reachability.takeoff;
                !self.has_left_ground && (is_at_takeoff || footing == Footing::DepartureEdge)
            }
        }
    }

    /// The speed up that the player asks for: in a liquid it swims to the height of the move's end,
    /// and out of a liquid it climbs up over the rim. 0 on land.
    fn swim_speed(&self, me: &Player) -> f32 {
        let end = self.reachability.end;
        if self.reachability.travel_type == TravelType::WaterJump {
            RUN_COMMAND_SPEED
        } else if !me.is_swimming {
            0.0
        } else if me.position.z() < end.z() - HEIGHT_TOLERANCE {
            RUN_COMMAND_SPEED
        } else if me.position.z() > end.z() + HEIGHT_TOLERANCE {
            -RUN_COMMAND_SPEED
        } else {
            0.0
        }
    }

    /// How far along the move `at` is from its start.
    fn along(&self, at: Vec3) -> f32 {
        let (way, _) = (self.reachability.end - self.reachability.start)
            .with_z(0.0)
            .normalize();
        (at - self.reachability.start).with_z(0.0).dot(way)
    }

    /// Whether the player has made the move: it stands on the floor that the move goes to
    /// (NAV-3.5).
    #[must_use]
    pub fn is_made(&self, scene: &Scene<'_>, me: &Player) -> bool {
        (me.on_ground || me.is_swimming)
            && self.ends_at(self.reaches(scene, me.position))
            && !self.is_still_on(scene, me)
    }

    /// The place at `at`, which is the end of a ride wherever that is on the top of what the player
    /// rides: on its way to the middle it may come to another floor there.
    fn reaches(&self, scene: &Scene<'_>, at: Vec3) -> Option<PlaceId> {
        let place = scene.place_at(at)?;
        let rides_there = self.reachability.travel_type == TravelType::Elevator
            && scene.entities.are_on_same_rest(place, self.reachability.to);
        Some(if rides_there {
            self.reachability.to
        } else {
            place
        })
    }

    /// Whether the player still stands on an entity that it is to get off, though the floor beside
    /// that is as near under it.
    fn is_still_on(&self, scene: &Scene<'_>, me: &Player) -> bool {
        me.platform.is_some() && scene.entities.entity_of(self.reachability.to) != me.platform
    }

    /// Whether a player that has come to rest at `place` has made the move.
    fn ends_at(&self, place: Option<PlaceId>) -> bool {
        let reach = &self.reachability;
        // What sends the player may do so before it is at the move's start.
        let is_making = self.stage == Stage::Travelling
            || reach.travel_type == TravelType::Elevator
            || reach.landing == Landing::Elsewhere;
        is_making
            && place == Some(reach.to)
            // One that leads no one knows where is over when the player is elsewhere.
            && (reach.landing == Landing::Destination || reach.to != reach.from)
    }

    /// Makes the rest of the move with client `id` in a copy of the game of `scene`, from where the
    /// player is and as it moves now, and leaves that game as it was (NAV-3.7).
    #[must_use]
    pub fn predict(self, scene: &Scene<'_>, id: ClientId) -> PredictionResult {
        MovePrediction::new(self, scene, scene.world.copy_to_try(), id)
            .map_or(PredictionResult::NotPlaced, |prediction| {
                prediction.run_to_end(scene)
            })
    }
}

/// How far a move being made is (NAV-3.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// The player goes over the floor to the move's start.
    GoingToStart,
    /// It makes the move.
    Travelling,
}

/// What a player on the ground stands on, for the move that it makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Footing {
    /// The floor that the move goes to.
    Destination,
    /// An entity that goes down to that floor already.
    DescendingPlatform,
    /// The last of the floor that it came from: its next command begins past that.
    DepartureEdge,
    /// Anything else, as the floor that it came from.
    Elsewhere,
}

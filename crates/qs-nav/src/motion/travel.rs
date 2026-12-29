// SPDX-License-Identifier: GPL-3.0-or-later

//! A player that makes a move (NAV-3): the command for each frame, and when the move is made. A
//! bot's own move and the prediction of one in a copy of the game both use this.
//!
//! Implements NAV-3.

#[cfg(test)]
mod tests;

use qs_sim::{ClientId, JUMP_SPEED, STEP_HEIGHT, UserCmd};
use qs_units::Vec3;

use crate::areas::PlaceId;
use crate::motion::player::{AirSteering, Player, SAME_SPEED};
use crate::motion::prediction::{MovePrediction, PredictionResult};
use crate::motion::sidestep::Sidestep;
use crate::moving::scene::Scene;
use crate::reachability::leaps::MIN_LEAP_DROP;
use crate::reachability::steps::MAX_FALL;
use crate::reachability::{Landing, Reachability, TravelType};

/// The speed that a player asks for, which is more than any game lets it run at.
pub(crate) const RUN_COMMAND_SPEED: f32 = 400.0;
/// The bit of the buttons for a jump.
const JUMP_BUTTON: u8 = 2;

/// `command` with the jump pressed as well.
pub(crate) const fn jumping(command: UserCmd) -> UserCmd {
    UserCmd {
        buttons: command.buttons | JUMP_BUTTON,
        ..command
    }
}
/// A player this near to a move's start, across, is at the start.
pub(crate) const START_TOLERANCE: f32 = 8.0;
/// A player still runs off an entity that has gone no further than this: a player's height.
const MAX_PLATFORM_TRAVEL: f32 = 56.0;
/// How far back from a move's start a player waits for the entity that it goes on to: a player's
/// width.
const STAND_BACK_DISTANCE: f32 = 32.0;
/// A player on the ground this near to a move's end, across, stops.
const END_TOLERANCE: f32 = 6.0;
/// A player this near to the middle of the entity that carries it stays where it is.
pub(crate) const MIDDLE_TOLERANCE: f32 = 24.0;
/// A swimmer whose height is this near to that of the move's end is there.
const HEIGHT_TOLERANCE: f32 = 2.0;
/// The speed up that keeps a swimming player at its height. In id's `SV_WaterMove`
/// (`WinQuake/sv_user.c`) a player that asks for no speed at all sinks ("`wishvel[2] -= 60;`").
pub(crate) const HOVER_SPEED: f32 = 1.0;
/// A player this near to a move's start may make the move from where it is, when something keeps it
/// off the start: a player's width.
const START_AREA: f32 = 32.0;

/// A player at rest is at about full speed after this distance, under id's `sv_accelerate`.
const RUN_UP_DISTANCE: f32 = 24.0;

/// A leap that would come down further than this before its end is too slow: a player's width.
const SHORT_LEAP_DISTANCE: f32 = 32.0;

/// A player does not slide over an edge where the floor drops by more than this: two steps.
pub(crate) const DEEP_EDGE: f32 = 2.0 * STEP_HEIGHT;

/// A move that a player is making (NAV-3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TravelState {
    pub(crate) reachability: Reachability,
    /// Where the player stands on the entity that carries it. `None` is the entity's middle.
    stand_point: Option<Vec3>,
    /// Whether the last command held the jump button. The game wants the button let go before the
    /// next jump.
    jump_held: bool,
    /// Whether the player has jumped, in a leap.
    has_left_ground: bool,
    /// Whether what the move leads into has sent the player on its way, as a teleporter does
    /// (NAV-6.10).
    is_teleported: bool,
    air_steering: AirSteering,
    /// How far the player has got with the move.
    stage: Stage,
    sidestep: Sidestep,
}

impl TravelState {
    /// The move `reach`, by a player at its start.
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

    /// The move `reach`, by a player anywhere on the floor that the move starts on. The player runs
    /// to the start first (NAV-3.7).
    #[must_use]
    pub const fn from_floor(reach: Reachability) -> Self {
        Self {
            stage: Stage::GoingToStart,
            ..Self::new(reach)
        }
    }

    /// The same, but the player stands at `stand` on the entity that carries it, and not in the
    /// middle.
    pub(crate) const fn to_stand_at(self, stand: Option<Vec3>) -> Self {
        Self {
            stand_point: stand,
            ..self
        }
    }

    /// Where the player is to stand on the entity that carries it.
    pub(crate) const fn stand_point(&self) -> Option<Vec3> {
        self.stand_point
    }

    /// The command of a player on an entity that carries it.
    fn ride_command(&self, me: &Player) -> UserCmd {
        self.stand_point
            .filter(|_| me.platform.is_some())
            .map_or_else(|| me.wait_command(), |stand| me.stand_at_command(stand))
    }

    /// The move that the player is making.
    #[must_use]
    pub const fn planned(&self) -> &Reachability {
        &self.reachability
    }

    /// Whether the player stands and waits now (NAV-5.5). It waits for the entity that it goes on
    /// to, or for the entity under it to carry it.
    pub(crate) fn is_waiting(&self, scene: &Scene<'_>, me: &Player) -> bool {
        let off = (self.reachability.start - me.position).with_z(0.0).length();
        match (self.stage, self.reachability.travel_type) {
            (_, TravelType::Elevator) => {
                off <= MIDDLE_TOLERANCE || !scene.is_there(self.reachability.from)
            }
            (Stage::GoingToStart, _) => {
                // A player that leaps off an entity runs on over it, even when the entity sets off.
                // In any other move the player goes on only while the entity is near (NAV-5.11).
                let goes_on = self.reachability.travel_type == TravelType::Leap
                    || scene.is_near(self.reachability.from, MAX_PLATFORM_TRAVEL);
                (!goes_on && !scene.is_there(self.reachability.from))
                    || (off <= STAND_BACK_DISTANCE + START_TOLERANCE
                        && self.is_destination_away(scene))
            }
            (Stage::Travelling, _) => false,
        }
    }

    /// Whether the entity that the move goes on to is not there yet. An entity that is on its way
    /// down to there counts as there, because the player drops after it (NAV-5.13).
    fn is_destination_away(&self, scene: &Scene<'_>) -> bool {
        self.reachability.landing == Landing::Destination
            && !scene.is_there(self.reachability.to)
            && !scene.is_descending_to(self.reachability.to)
    }

    /// Whether a player on its way to the move's start can no longer run there (NAV-4.18), as when it
    /// was pushed off a ledge. It is at another place than the one that the move starts from, and
    /// more than a step below the start. Quake III's bots drop a move then too (`BotMoveToGoal`).
    pub(crate) fn has_left_floor(&self, scene: &Scene<'_>, me: &Player) -> bool {
        let Reachability { from, start, .. } = self.reachability;
        let is_below = start.z() - me.position.z() > STEP_HEIGHT;
        self.stage == Stage::GoingToStart
            && (me.on_ground || me.is_swimming)
            && me.platform.is_none()
            && scene
                .place_at(me.position)
                .map_or_else(|| !scene.is_there(from), |place| place != from && is_below)
    }

    /// Whether the entity that the player waits for is at rest elsewhere, and nothing is about to
    /// move it (NAV-5.6).
    pub(crate) fn is_waiting_in_vain(&self, scene: &Scene<'_>) -> bool {
        self.stage == Stage::GoingToStart
            && self.is_destination_away(scene)
            && !scene.starts_by_itself(self.reachability.to)
    }

    /// The command of a player that waits for the entity that it goes on to (NAV-5.13). The player
    /// stands back from the start. At the edge it may touch what sets the entity off, and so keep
    /// the entity away.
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
        self.sidestep.command(scene, me, away)
    }

    /// The command for the next frame. `me` is how the player moves now (NAV-3.2 to NAV-3.4).
    pub fn command(&mut self, scene: &Scene<'_>, me: &Player) -> UserCmd {
        // A move may end in such a way when nothing passes there now. The player waits out what is on
        // its way there already (NAV-4.19).
        let is_under = |at| scene.is_about_to_be_crushed(at, me.vitals);
        let end = self.reachability.end;
        let is_blocked = is_under(end);
        let may_go_in = !is_blocked && scene.is_in_deadly_path(end, me.vitals);
        if !may_go_in && me.slides_into_deadly_path(scene) {
            return me.brake_command(scene.areas);
        }
        if self.slides_on_into_lava(scene, me) {
            return me.brake_command(scene.areas);
        }
        if self.reachability.travel_type == TravelType::Elevator && me.is_swimming {
            return self.board_command(me);
        }
        let is_from_there = me.platform.is_none() && scene.is_there(self.reachability.from);
        if self.stage == Stage::GoingToStart
            && self.reachability.travel_type != TravelType::Elevator
            && is_from_there
            && (self.is_destination_away(scene) || (is_blocked && !is_under(me.position)))
        {
            return self.stand_back_command(scene, me);
        }
        if self.is_waiting(scene, me) {
            self.jump_held = false;
            return self.ride_command(me);
        }
        // A moving entity carries the player sideways, so the player may pass the start and never
        // be at it (NAV-5.11).
        let is_leaving = self.reachability.travel_type == TravelType::Leap
            && !scene.is_there(self.reachability.from);
        if is_leaving && self.along(me.position) >= 0.0 {
            self.stage = Stage::Travelling;
        }
        // What the player has gone into may hold it up in the air, as a wind does.
        if self.is_teleported
            && me.is_in_the_air()
            && let Some(command) = self.air_steering.steer_command(scene.world.time())
        {
            return command;
        }
        self.run_to_start_command(scene, me)
            .or_else(|| {
                let slides_off = me.platform.is_none() && me.slides_off(scene, DEEP_EDGE);
                let stops = self.is_sliding_aside(me) && !slides_off;
                stops.then(|| me.brake_command(scene.areas))
            })
            .unwrap_or_else(|| {
                let footing = self.footing(scene, me);
                if self.should_jump(me, footing) && self.falls_short(scene, me) {
                    self.stage = Stage::GoingToStart;
                    return me.brake_command(scene.areas);
                }
                self.steer(me, footing)
            })
    }

    /// The command of a player that gets on an entity from the water (NAV-5.10). The player comes
    /// down on to the entity. While the entity is away, the player waits at that height.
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

    /// The command of a player that runs to the move's start, `None` once it is there (NAV-3.7).
    fn run_to_start_command(&mut self, scene: &Scene<'_>, me: &Player) -> Option<UserCmd> {
        let way = self.way_to_start(me)?;
        self.jump_held = false;
        if self.speed_aside(me) > SAME_SPEED
            && me.on_ground
            && me.platform.is_none()
            && me.slides_into_lava(scene)
        {
            return Some(me.brake_command(scene.areas));
        }
        let command = self.sidestep.command(scene, me, way);
        // The start may be inside a door that is shut now, over the same floor.
        let is_kept_off = self.sidestep.is_held_up() && way.length() <= START_AREA;
        (!is_kept_off).then_some(command)
    }

    /// The way over the floor to the move's start, `None` for a player that has no need to go there
    /// any more.
    fn way_to_start(&self, me: &Player) -> Option<Vec3> {
        let way = (self.reachability.start - me.position).with_z(0.0);
        let is_there = self.stage == Stage::Travelling
            || me.is_swimming
            || way.length() <= START_TOLERANCE
            || me.passes_start(self.reachability.start)
            || self.is_past_start(me);
        (!is_there).then_some(way)
    }

    /// Whether a player at the start of a leap must stop before it runs (NAV-3.7). It must when
    /// both of these hold:
    ///
    /// - It slides sideways or backwards, and so would leave the edge beside its line or too slow.
    ///   In the air it gains hardly any speed.
    /// - The run to the edge is long enough to gain full speed again.
    fn is_sliding_aside(&self, me: &Player) -> bool {
        self.reachability.travel_type == TravelType::Leap
            && self.stage == Stage::GoingToStart
            && self.reachability.takeoff >= RUN_UP_DISTANCE
            && me.on_ground
            && self.speed_aside(me) > SAME_SPEED
    }

    /// How fast the player slides sideways or backwards, off the line from the move's start to its
    /// end.
    fn speed_aside(&self, me: &Player) -> f32 {
        let (way, _) = (self.reachability.end - self.reachability.start)
            .with_z(0.0)
            .normalize();
        let across = me.velocity.with_z(0.0);
        (across - way * across.dot(way).max(0.0)).length()
    }

    /// Whether a player that walks or drops has gone past the start, near to it. It does not turn
    /// back for the start then (NAV-3.7).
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
        // Near the end of the move a player may still be on the floor that it came from, when
        // either is narrow.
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
            // An entity that carries the player is no floor of the level.
            && me.platform.is_none()
            && scene.is_over_a_drop(me.position, me.next_command_position(), MIN_LEAP_DROP)
        {
            Footing::DepartureEdge
        } else {
            Footing::Elsewhere
        }
    }

    /// The command of a player that is past the move's start. `footing` is what the player stands
    /// on.
    fn steer(&mut self, me: &Player, footing: Footing) -> UserCmd {
        self.stage = Stage::Travelling;
        let end = self.reachability.end;
        let way = (end - me.position).with_z(0.0);
        let flies = !me.on_ground && !me.is_swimming;
        // A player higher than the entity that sends it up is on its way. It does not go back to
        // that entity.
        self.is_teleported |=
            self.reachability.landing == Landing::Elsewhere && flies && me.position.z() > end.z();
        let jumps = self.should_jump(me, footing);
        if footing == Footing::DescendingPlatform && !jumps {
            // In the middle of the entity the player is near to every way off.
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

    /// The speeds, forward and to the right, that a player in the air asks for. They make up what
    /// its own speed lacks to bring it to the move's end as it comes down.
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

    /// Whether the player holds the jump button in this command.
    fn should_jump(&self, me: &Player, footing: Footing) -> bool {
        if !me.on_ground || self.is_teleported {
            return false;
        }
        // The game may not read the command that jumps at once. So the button is held until the
        // player is off the ground.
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
                // The next command begins at that position. Later the player would be over the
                // edge, in the air. A player beside the line of its leap may come to the edge
                // sooner.
                let is_at_takeoff =
                    self.along(me.next_command_position()) >= self.reachability.takeoff;
                !self.has_left_ground && (is_at_takeoff || footing == Footing::DepartureEdge)
            }
        }
    }

    /// Whether a leap from here and now would come down over lava, short of its end, and the player
    /// can still stop before the edge (NAV-3.16).
    fn falls_short(&self, scene: &Scene<'_>, me: &Player) -> bool {
        if self.reachability.travel_type != TravelType::Leap
            || self.jump_held
            || me.platform.is_some()
        {
            return false;
        }
        let end = self.reachability.end;
        let jumper = Player {
            velocity: me.velocity.with_z(JUMP_SPEED),
            ..*me
        };
        let flight = me.velocity.with_z(0.0) * jumper.fall_time_to(end.z());
        let (way, distance) = (end - me.position).with_z(0.0).normalize();
        distance - flight.dot(way) > SHORT_LEAP_DISTANCE
            && scene.is_over_a_drop(me.position, me.position + flight, MAX_FALL)
            && !me.slides_into_lava(scene)
    }

    /// The speed up that the player asks for. In a liquid it swims to the height of the move's end.
    /// To climb out over a rim it always goes up. On land this is 0.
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

    /// How far `at` is past the move's start, in the direction of the move.
    fn along(&self, at: Vec3) -> f32 {
        let (way, _) = (self.reachability.end - self.reachability.start)
            .with_z(0.0)
            .normalize();
        (at - self.reachability.start).with_z(0.0).dot(way)
    }

    /// Whether the player has made the move: it stands or swims at the place that the move leads to
    /// (NAV-3.5).
    #[must_use]
    pub fn is_made(&self, scene: &Scene<'_>, me: &Player) -> bool {
        self.has_come_to_end(scene, me) && !self.slides_on_into_lava(scene, me)
    }

    /// Whether the player stands or swims at the place that the move leads to.
    fn has_come_to_end(&self, scene: &Scene<'_>, me: &Player) -> bool {
        (me.on_ground || me.is_swimming)
            && self.ends_at(self.reaches(scene, me.position))
            && !self.is_still_on(scene, me)
    }

    /// Whether the player has come to the place that the move leads to, but slides on into lava from
    /// there even when it brakes (NAV-3.14).
    fn slides_on_into_lava(&self, scene: &Scene<'_>, me: &Player) -> bool {
        self.has_come_to_end(scene, me)
            && me.on_ground
            && me.platform.is_none()
            && me.slides_into_lava(scene)
    }

    /// The place at `at`. On a ride, every floor on top of the entity at its end counts as the end
    /// of the ride, because the player may cross another floor on its way to the middle.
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

    /// Whether the player is still on an entity that it should get off. The floor beside the entity
    /// may be just as near under the player.
    fn is_still_on(&self, scene: &Scene<'_>, me: &Player) -> bool {
        me.platform.is_some() && scene.entities.entity_of(self.reachability.to) != me.platform
    }

    /// Whether a player at `place` has made the move.
    fn ends_at(&self, place: Option<PlaceId>) -> bool {
        let reach = &self.reachability;
        // Something may send the player on before it is at the move's start.
        let is_making = self.stage == Stage::Travelling
            || reach.travel_type == TravelType::Elevator
            || reach.landing == Landing::Elsewhere;
        is_making
            && place == Some(reach.to)
            // A move with the same place at both ends is one that leads nobody knows where. It is
            // made when the player is anywhere else.
            && (reach.landing == Landing::Destination || reach.to != reach.from)
    }

    /// Predicts the rest of the move in a copy of the game of `scene`, from where client `id` is
    /// and moves now (NAV-3.7).
    #[must_use]
    pub fn predict(self, scene: &Scene<'_>, id: ClientId) -> PredictionResult {
        MovePrediction::new(self, scene, scene.world.copy_to_try(), id)
            .map_or(PredictionResult::NotPlaced, |prediction| {
                prediction.run_to_end(scene)
            })
    }
}

/// How far a player has got with a move (NAV-3.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// The player runs over the floor to the move's start.
    GoingToStart,
    /// The player is past the start.
    Travelling,
}

/// What a player stands on while it makes a move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Footing {
    /// The floor that the move leads to.
    Destination,
    /// An entity that is on its way down to that floor.
    DescendingPlatform,
    /// The edge of the floor that the player came from. When the next command begins, the player is
    /// past it.
    DepartureEdge,
    /// Anything else, such as the middle of the floor that the player came from.
    Elsewhere,
}

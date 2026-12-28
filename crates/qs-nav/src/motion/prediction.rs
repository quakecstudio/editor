// SPDX-License-Identifier: GPL-3.0-or-later

//! The prediction of a move in a copy of the game (NAV-3.6). Quake III tries a jump so before it
//! keeps it (`AAS_PredictClientMovement`), with movement code of its own; here it is the game's.
//!
//! Implements NAV-3.6 and NAV-3.7.

use qc_progs::Progs;
use qs_sim::{ClientId, EdictNumber, HostCommand, QcValue, World};
use qs_units::Vec3;

use crate::motion::player::{FRAMES_A_SECOND, Player, SAME_SPEED};
use crate::motion::travel::{RUN_COMMAND_SPEED, TravelState};
use crate::moving::edicts::Edicts;
use crate::moving::scene::Scene;
use crate::reachability::{Landing, Reachability, TravelType};

/// The most frames of a prediction besides those of a run to its end: over two seconds.
const MAX_FRAMES: u16 = 160;
/// Under this many frames, a prediction has run one.
const FIRST_FRAME_LIMIT: f32 = 1.5;
/// How many frames in a row a player may stand still before the prediction has failed.
const MAX_STILL_FRAMES: u16 = 40;
/// How near where a prediction began, and how near its speed, a player is for the prediction to
/// hold for it.
const START_TOLERANCE: f32 = 24.0;
/// The most frames of a prediction that the player waits in, for an entity to come, to take it
/// along or to let it by: twenty seconds.
const MAX_WAIT_FRAMES: f32 = 1440.0;
/// The frames that it waits in for an entity that nothing in the game is about to move: a second.
const IDLE_WAIT_FRAMES: f32 = 72.0;
/// The frames of one flight that are taken off the prediction's: a second, longer than a jump. A
/// player that hops at a ledge too high for it is not to go on so.
const FREE_FLIGHT_FRAMES: f32 = 72.0;
/// The most frames in the air besides those, as in a wind that lets the player down slowly: twenty
/// seconds.
const MAX_EXTRA_FLIGHT_FRAMES: f32 = 1440.0;
/// How far a player moves in a frame, at least, not to be still.
const STILL_DISTANCE: f32 = 0.2;
/// How far a player goes in a frame at most, unless something sends it.
const TELEPORT_DISTANCE: f32 = 60.0;

/// A move being made in a copy of the game, to see where it ends (NAV-3.6). Quake III's
/// `AAS_PredictClientMovement` (`be_aas_move.c`) does the same with a model of the player's
/// physics. One may be left and gone on with (NAV-4.4).
#[derive(Clone)]
pub(crate) struct MovePrediction {
    pub(crate) travel: TravelState,
    world_copy: World,
    id: ClientId,
    /// The player as the prediction began, and as it is now in the copy.
    start: Player,
    me: Player,
    /// What the prediction came to, once it is over.
    pub(crate) result: Option<PredictionResult>,
    /// The frames made, and those of them that the player waited in.
    frames: f32,
    waited_frames: f32,
    /// The frames of the flight that the player is in now, and those over [`FREE_FLIGHT_FRAMES`] of
    /// each.
    flight_frames: f32,
    extra_flight_frames: f32,
    /// The most frames besides those waited in and those aloft.
    max_frames: f32,
    /// How many frames in a row the player has stood still.
    still_frames: u16,
    /// Whether something sent the player elsewhere, as a teleporter does.
    pub(crate) is_teleported: bool,
}

impl MovePrediction {
    /// The prediction of `making` in `copy`, a copy of the game of `scene`, `None` without a
    /// player.
    pub(crate) fn new(
        attempt: TravelState,
        scene: &Scene<'_>,
        copy: World,
        id: ClientId,
    ) -> Option<Self> {
        let me = Player::of(&copy, scene.progs, id)?;
        let way = (attempt.reachability.start - me.position)
            .with_z(0.0)
            .length()
            + attempt.reachability.across();
        Some(Self {
            travel: attempt,
            world_copy: copy,
            id,
            start: me,
            me,
            result: None,
            frames: 0.0,
            waited_frames: 0.0,
            flight_frames: 0.0,
            extra_flight_frames: 0.0,
            max_frames: f32::from(MAX_FRAMES) + me.run_time(way) * FRAMES_A_SECOND,
            still_frames: 0,
            is_teleported: false,
        })
    }

    /// How long the player has been at it, in seconds.
    pub(crate) fn time(&self) -> f64 {
        f64::from(self.frames / FRAMES_A_SECOND)
    }

    /// Whether what the prediction says holds for the player as `me` has it: it began from about
    /// there and moving about so, or it ended the level, which may not wait for the player to stand
    /// still (NAV-4.4).
    pub(crate) fn holds_for(&self, me: &Player) -> bool {
        let is_knocked = self.start.is_at_rest() && !me.is_at_rest();
        (me.position - self.start.position).length() < START_TOLERANCE
            && (is_knocked
                || self.result == Some(PredictionResult::LevelEnd)
                || (me.velocity - self.start.velocity).length() < SAME_SPEED)
    }

    /// Where the player is in the prediction now.
    pub(crate) const fn at(&self) -> Vec3 {
        self.me.position
    }

    /// Whether the player was swimming as the prediction began.
    pub(crate) const fn began_in_water(&self) -> bool {
        self.start.is_swimming
    }

    /// The prediction is of `reach` from now on, which ends where it did, and so it has made it.
    pub(crate) fn set_found(&mut self, reach: Reachability) {
        self.travel.reachability = reach;
        self.result = Some(PredictionResult::Reached(self.frames / FRAMES_A_SECOND));
    }

    /// How the player is as the prediction left it, when it has come to rest or was sent there.
    pub(crate) fn ended(&self) -> Option<&Player> {
        let is_there = (self.me.on_ground || self.me.is_swimming) && self.me.platform.is_none();
        (is_there && (self.still_frames > MAX_STILL_FRAMES || self.is_teleported))
            .then_some(&self.me)
    }

    /// The game as the prediction has it.
    pub(crate) const fn world(&self) -> &World {
        &self.world_copy
    }

    /// The game as the prediction left it.
    pub(crate) fn into_world(self) -> World {
        self.world_copy
    }

    /// The whole prediction.
    pub(crate) fn run_to_end(mut self, scene: &Scene<'_>) -> PredictionResult {
        loop {
            self.run_frame(scene);
            if let Some(outcome) = self.result {
                return outcome;
            }
        }
    }

    /// Makes one frame more. `scene` is the player's own game, for what it knows.
    pub(crate) fn run_frame(&mut self, scene: &Scene<'_>) {
        self.result = self.frame(scene);
    }

    /// Makes one frame more, and says what the prediction came to when that ended it.
    fn frame(&mut self, scene: &Scene<'_>) -> Option<PredictionResult> {
        if self.frames >= self.max_frames + self.waited_frames + self.extra_flight_frames {
            return Some(PredictionResult::EndedAt(self.me.position));
        }
        let progs = scene.progs;
        let now = Scene {
            world: &self.world_copy,
            ..*scene
        };
        if self.waited_frames >= IDLE_WAIT_FRAMES && self.travel.is_waiting_in_vain(&now) {
            return Some(PredictionResult::EndedAt(self.me.position));
        }
        let is_sent_up =
            self.travel.reachability.landing == Landing::Elsewhere && self.me.is_in_the_air();
        let waits = self.waited_frames < MAX_WAIT_FRAMES
            && (self.me.platform.is_some()
                || is_sent_up
                || self.travel.is_waiting(&now, &self.me)
                || (self.still_frames > 0 && now.has_motion_near(self.me.position)));
        let command = self.travel.command(&now, &self.me);
        self.world_copy.set_command(self.id, command);
        let frametime = f64::from(1.0 / FRAMES_A_SECOND);
        if self.world_copy.frame(progs, frametime).is_err() {
            return Some(PredictionResult::GameError);
        }
        drop(self.world_copy.take_messages(self.id));
        self.frames += 1.0;
        self.flight_frames = if self.me.is_in_the_air() {
            self.flight_frames + 1.0
        } else {
            0.0
        };
        if waits {
            self.waited_frames += 1.0;
        } else if self.flight_frames > FREE_FLIGHT_FRAMES
            && self.extra_flight_frames < MAX_EXTRA_FLIGHT_FRAMES
        {
            self.extra_flight_frames += 1.0;
        }
        let Some(me) = Player::of(&self.world_copy, progs, self.id) else {
            return Some(PredictionResult::NotPlaced);
        };
        let moved = me.position - self.me.position;
        self.me = me;
        let asked = self.world_copy.take_host_command();
        if has_left_level(&self.world_copy, progs, self.id, asked.as_ref()) {
            return Some(PredictionResult::LevelEnd);
        }
        let is_sent_now = moved.with_z(0.0).length() > TELEPORT_DISTANCE;
        if is_sent_now {
            // One put in solid, as in a shut door, is back where it was before (PHYS-8.7).
            if self.frames < FIRST_FRAME_LIMIT {
                return Some(PredictionResult::NotPlaced);
            }
            self.is_teleported = true;
        }
        let now = Scene {
            world: &self.world_copy,
            ..*scene
        };
        if self.travel.is_made(&now, &me) {
            return Some(PredictionResult::Reached(self.frames / FRAMES_A_SECOND));
        }
        // One sent out of water swims in the game's fields until its next frame.
        if self.is_teleported && !is_sent_now && (me.on_ground || me.is_swimming) {
            return Some(PredictionResult::EndedAt(me.position));
        }
        if moved.length() >= STILL_DISTANCE {
            self.still_frames = 0;
        } else if !waits && !me.is_in_the_air() {
            self.still_frames = self.still_frames.saturating_add(1);
        }
        (self.still_frames > MAX_STILL_FRAMES).then_some(PredictionResult::EndedAt(me.position))
    }
}

/// Where the prediction of a move ended (NAV-3.6), as Quake III's `aas_clientmove_t` has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PredictionResult {
    /// The player made it, in so many seconds.
    Reached(f32),
    /// The player ended here instead.
    EndedAt(Vec3),
    /// The level ended.
    LevelEnd,
    /// The game stopped with an error.
    GameError,
    /// The game did not put the player at the start.
    NotPlaced,
}

/// Whether client `id` is out of the level that `world` runs, when the game has just asked its host
/// for `asked`: the intermission holds it, as id's `execute_changelevel` does ("`other.movetype =
/// MOVETYPE_NONE;`", "`other.solid = SOLID_NOT;`"), or another level is to load. A level asked for
/// again, as single player does when the player dies (PHYS-10.6), is not left.
#[must_use]
pub fn has_left_level(
    world: &World,
    progs: &Progs<'_>,
    id: ClientId,
    asked: Option<&HostCommand>,
) -> bool {
    let (edicts, me) = (Edicts::of(world, progs), EdictNumber::new(id.edict()));
    let is_held = edicts.is_zero(me, "movetype") && edicts.is_zero(me, "solid");
    let loads_another = asked.is_some_and(|asked| match asked {
        HostCommand::Changelevel { .. }
        | HostCommand::Changelevel2 { .. }
        | HostCommand::Map(_) => true,
        HostCommand::Restart(_)
        | HostCommand::Save(_)
        | HostCommand::Load(_)
        | HostCommand::Quit => false,
    });
    is_held || loads_another
}

impl Reachability {
    /// Tries it with client `id` in a copy of the game of `scene`, which it leaves as it was
    /// (NAV-3.6).
    #[must_use]
    pub fn predict(&self, scene: &Scene<'_>, id: ClientId) -> PredictionResult {
        let progs = scene.progs;
        let mut copy = scene.world.copy_to_try();
        let Some(before) = Player::of(&copy, progs, id) else {
            return PredictionResult::NotPlaced;
        };
        if !self.place(&mut copy, progs, id, &before) {
            return PredictionResult::NotPlaced;
        }
        MovePrediction::new(TravelState::new(*self), scene, copy, id)
            .map_or(PredictionResult::NotPlaced, |prediction| {
                prediction.run_to_end(scene)
            })
    }

    /// Puts the player at its start, at rest or, for a leap, at the run it needs; false when the
    /// game does not take it.
    fn place(&self, world: &mut World, progs: &Progs<'_>, id: ClientId, before: &Player) -> bool {
        let Some(QcValue::Vector([_, _, height])) = world.edict_field(progs, id.edict(), "origin")
        else {
            return false;
        };
        let raised = before.position.z() - height;
        let origin = self.start.with_z(self.start.z() - raised);
        let velocity = match self.travel_type {
            TravelType::Walk
            | TravelType::BarrierJump
            | TravelType::WalkOffLedge
            | TravelType::Swim
            | TravelType::WaterJump
            | TravelType::Elevator => Vec3::ZERO,
            TravelType::Leap => {
                let (way, _) = (self.end - self.start).with_z(0.0).normalize();
                way * before.motion.run_speed(RUN_COMMAND_SPEED)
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

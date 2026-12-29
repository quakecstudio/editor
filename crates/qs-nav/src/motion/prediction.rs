// SPDX-License-Identifier: GPL-3.0-or-later

//! The prediction of a move in a copy of the game (NAV-3.6). Quake III tries a jump the same way
//! before it keeps it (`AAS_PredictClientMovement`), with movement code of its own. Here the game
//! itself moves the player.
//!
//! Implements NAV-3.6, NAV-3.7 and NAV-3.13.

use qc_progs::Progs;
use qs_sim::{ClientId, EdictNumber, HostCommand, QcValue, World};
use qs_units::Vec3;

use crate::areas::water::Harm;
use crate::motion::player::{FRAMES_A_SECOND, Player, SAME_SPEED};
use crate::motion::travel::{RUN_COMMAND_SPEED, TravelState};
use crate::moving::edicts::Edicts;
use crate::moving::scene::Scene;
use crate::reachability::{Landing, Reachability, TravelType};

/// The most frames of a prediction, over two seconds. The time to run the length of the move is
/// added.
const MAX_FRAMES: u16 = 160;
/// A prediction with fewer frames than this is in its first.
const FIRST_FRAME_LIMIT: f32 = 1.5;
/// A player that stands still for more frames in a row than this has failed the move.
const MAX_STILL_FRAMES: u16 = 40;
/// A prediction holds for a player that is no further than this from where the prediction began, in
/// units.
const START_TOLERANCE: f32 = 24.0;
/// The most frames that a player waits in a prediction: twenty seconds. It may wait for an entity
/// to come, to carry it, or to let it by.
const MAX_WAIT_FRAMES: f32 = 1440.0;
/// How long the player waits for an entity that nothing in the game is about to move: a second.
const IDLE_WAIT_FRAMES: f32 = 72.0;
/// A flight of up to this many frames counts as part of the move: a second, longer than a jump. The
/// frames of a longer flight are added to the prediction's time. So a player that hops at a ledge
/// too high for it does not get more time.
const FREE_FLIGHT_FRAMES: f32 = 72.0;
/// The most frames that are added so: twenty seconds. A wind may let a player down slowly.
const MAX_EXTRA_FLIGHT_FRAMES: f32 = 1440.0;
/// A player that moves less than this in a frame stands still.
const STILL_DISTANCE: f32 = 0.2;
/// A player that moves further than this in a frame was sent there, as by a teleporter.
const TELEPORT_DISTANCE: f32 = 60.0;

/// A player that rises faster than this may graze a liquid, in units a second (NAV-3.13).
const RISING_SPEED: f32 = 10.0;

/// A move being made in a copy of the game, to see where the move ends (NAV-3.6). Quake III's
/// `AAS_PredictClientMovement` (`be_aas_move.c`) does this with a model of the player's physics. A
/// prediction may run over several frames of the real game (NAV-4.4).
#[derive(Clone)]
pub(crate) struct MovePrediction {
    pub(crate) travel: TravelState,
    world_copy: World,
    id: ClientId,
    /// The player when the prediction began, and the player now, both in the copy.
    start: Player,
    me: Player,
    /// The worst liquid that the move is meant to go through (NAV-3.13).
    most_harm: Harm,
    /// How the prediction ended, `None` while it runs.
    pub(crate) result: Option<PredictionResult>,
    /// How many frames have run, and in how many of them the player waited.
    frames: f32,
    waited_frames: f32,
    /// How many frames the player has been in the air now, and how many frames of its flights were
    /// over [`FREE_FLIGHT_FRAMES`].
    flight_frames: f32,
    extra_flight_frames: f32,
    /// The most frames, without those that the player waits in and those of long flights.
    max_frames: f32,
    /// How many frames in a row the player has stood still.
    still_frames: u16,
    /// Whether something sent the player elsewhere, as a teleporter does.
    pub(crate) is_teleported: bool,
}

impl MovePrediction {
    /// Begins the prediction of `attempt` in `copy`, a copy of the game of `scene`. `None` when
    /// there is no player.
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
        let Reachability { from, to, .. } = attempt.reachability;
        let most_harm = scene
            .harm(from)
            .max(scene.harm(to))
            .max(scene.areas.harm_at(me.position));
        Some(Self {
            travel: attempt,
            world_copy: copy,
            id,
            start: me,
            me,
            most_harm,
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

    /// How long the move has taken so far, in seconds.
    pub(crate) fn time(&self) -> f64 {
        f64::from(self.frames / FRAMES_A_SECOND)
    }

    /// Whether the prediction still says what will happen to the player as `me` has it (NAV-4.4).
    /// The player must be near where the prediction began. One of these must be true too:
    ///
    /// - the player moves about as fast as it did then;
    /// - the player stood still then, and something has pushed it since;
    /// - the prediction ended the level, which may not wait for the player to stand still.
    pub(crate) fn holds_for(&self, me: &Player) -> bool {
        let is_knocked = self.start.is_at_rest() && !me.is_at_rest();
        (me.position - self.start.position).length() < START_TOLERANCE
            && (is_knocked
                || self.result == Some(PredictionResult::LevelEnd)
                || (me.velocity - self.start.velocity).length() < SAME_SPEED)
    }

    /// Where the player is in the prediction.
    pub(crate) const fn at(&self) -> Vec3 {
        self.me.position
    }

    /// Whether the player was swimming as the prediction began.
    pub(crate) const fn began_in_water(&self) -> bool {
        self.start.is_swimming
    }

    /// Makes this the prediction of `reach`, which leads to where the prediction ended. So the move
    /// counts as made.
    pub(crate) fn set_found(&mut self, reach: Reachability) {
        self.travel.reachability = reach;
        self.result = Some(PredictionResult::Reached(self.frames / FRAMES_A_SECOND));
    }

    /// The player at the end of the prediction, when it has come to rest or was sent there.
    pub(crate) fn ended(&self) -> Option<&Player> {
        let is_there = (self.me.on_ground || self.me.is_swimming) && self.me.platform.is_none();
        (is_there && (self.still_frames > MAX_STILL_FRAMES || self.is_teleported))
            .then_some(&self.me)
    }

    /// The copy of the game.
    pub(crate) const fn world(&self) -> &World {
        &self.world_copy
    }

    /// The copy of the game, as the prediction left it.
    pub(crate) fn into_world(self) -> World {
        self.world_copy
    }

    /// Runs the prediction until it ends.
    pub(crate) fn run_to_end(mut self, scene: &Scene<'_>) -> PredictionResult {
        loop {
            self.run_frame(scene);
            if let Some(outcome) = self.result {
                return outcome;
            }
        }
    }

    /// Runs one more frame. `scene` is the real game, for what the player knows of it.
    pub(crate) fn run_frame(&mut self, scene: &Scene<'_>) {
        self.result = self.frame(scene);
    }

    /// Runs one more frame, and gives how the prediction ended if this frame ended it.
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
            // A player that was put in solid, as in a shut door, is moved back to where it was
            // before (PHYS-8.7).
            if self.frames < FIRST_FRAME_LIMIT {
                return Some(PredictionResult::NotPlaced);
            }
            self.is_teleported = true;
        }
        let now = Scene {
            world: &self.world_copy,
            ..*scene
        };
        if me.velocity.z() <= RISING_SPEED && scene.areas.harm_at(me.position) > self.most_harm {
            return Some(PredictionResult::EndedAt(me.position));
        }
        if self.travel.is_made(&now, &me) {
            return Some(PredictionResult::Reached(self.frames / FRAMES_A_SECOND));
        }
        // The game sets a player's water level in the player's next frame. So the frame in which it
        // was sent does not count.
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

/// How the prediction of a move ended (NAV-3.6). Quake III has `aas_clientmove_t` for this.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PredictionResult {
    /// The player made the move, in this many seconds.
    Reached(f32),
    /// The player came to this point instead.
    EndedAt(Vec3),
    /// The level ended.
    LevelEnd,
    /// The game stopped with an error.
    GameError,
    /// The game did not leave the player at the start of the move.
    NotPlaced,
}

/// Whether client `id` has left the level that `world` runs. `asked` is what the game has just
/// asked of its host. The player has left when one of these is true:
///
/// - The intermission holds it. id's `execute_changelevel` does this with "`other.movetype =
///   MOVETYPE_NONE;`" and "`other.solid = SOLID_NOT;`".
/// - The game asked for another level. It may ask for the same level again, as single player does
///   when the player dies (PHYS-10.6). That is not leaving.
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
    /// Tries the move from its start with client `id`, in a copy of the game of `scene` (NAV-3.6).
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

    /// Puts the player at the start of the move. The player is at rest, or for a leap runs at full
    /// speed. False when the game has no such fields.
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

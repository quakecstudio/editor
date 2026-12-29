// SPDX-License-Identifier: GPL-3.0-or-later

//! The bot that plays a level to check it (BOT-12), in a game of its own.
//!
//! The player is in `god`, as a monster that kills it says nothing of the level (BOT-12.2). But lava and
//! traps must still kill it. So near anything that may harm the player, [`Run::play_frame`] first plays
//! the frame in a copy of the game with no monsters in it and `god` off, and does to the player what
//! that did.
//!
//! `god` keeps a blow from hurting the player, but not from pushing it, as off a ledge into lava. So
//! the frame is also played in a copy in which nothing can hit the player, which says how fast it moves
//! after the frame (BOT-12.13).

use std::collections::BTreeSet;

use qs_nav::{Level, PlaceId, has_left_level};
use qs_sim::collision::Solid;
use qs_sim::{Body, EdictNumber, EditError, HostCommand, QcValue, Skill, World, WorldError};
use qs_units::Vec3;

use super::pits::Pits;
use super::{Coverage, Dangers, Ending, FL_GODMODE, FRAME, GameStop, PlayError, SAME_TRAP, Setup};
use crate::view::{FL_MONSTER, has_flag, standing};
use crate::{DEFAULT_SEED, Mind, Purpose};

/// How long, in seconds, after the player asked for `god` it asks again when it is not in it.
const ASK_AGAIN: f64 = 1.0;
/// How often, in seconds, a snapshot of the game is taken, to go back to before the player left.
const SNAPSHOT_EVERY: f64 = 1.0;
/// How near a trigger is, in units, that a player may touch in the next frame: `sv_maxvelocity`'s 2000 a
/// second go 28 in it.
const NEXT_FRAME: f32 = 28.0;
/// How long, in seconds, a player has air under water, as id's `WaterMove` (`client.qc`) has it.
const BREATH: f64 = 12.0;
/// How often a player may die, or leave the level by chance, and begin again.
const MOST_LIVES: u8 = 10;

/// What came of a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FrameResult {
    /// The player is in the level.
    InLevel,
    /// The player has left it.
    Left,
    /// The level has killed the player.
    Died,
    /// The game asks for the level to be loaded again.
    Restart,
}

/// Whether something near the player may harm it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Surroundings {
    /// The player is in a liquid, or touches a trigger or may in the next frame.
    MayHarm,
    Safe,
}

/// The game and the player's mind at one moment.
#[derive(Clone)]
struct Snapshot {
    world: World,
    mind: Mind,
}

/// One player in a game of its own.
pub(super) struct Run {
    pub(super) world: World,
    pub(super) mind: Mind,
    /// The places that the player has been at since the level began.
    pub(super) visited: BTreeSet<PlaceId>,
    /// The edicts that the player has touched, and those that the game removed as it played.
    touched: BTreeSet<EdictNumber>,
    /// The last two snapshots. The older one is far enough back that the player does not run on into
    /// the exit from it.
    recent: Snapshot,
    older: Snapshot,
    /// When the player last asked for `god`.
    asked_for_god_at: f64,
    /// When the player began, by the game's clock.
    started_at: f64,
}

impl Run {
    /// A player that knows nothing of the level, in the game `world`.
    pub(super) fn new(setup: &Setup<'_>, world: World) -> Self {
        let mind = Mind::new(setup.id, Skill::Hard, DEFAULT_SEED);
        let mind = mind.with_purpose(Purpose::Leave);
        let snapshot = Snapshot {
            world: world.clone(),
            mind: mind.clone(),
        };
        Self {
            started_at: world.time(),
            older: snapshot.clone(),
            recent: snapshot,
            world,
            mind,
            visited: BTreeSet::new(),
            touched: BTreeSet::new(),
            asked_for_god_at: f64::NEG_INFINITY,
        }
    }

    /// How long the player has played.
    pub(super) fn seconds(&self) -> f64 {
        self.world.time() - self.started_at
    }

    /// Counts `seconds` as played.
    pub(super) fn set_seconds(&mut self, seconds: f64) {
        self.started_at = self.world.time() - seconds;
    }

    /// Goes for the way out until the player has left the level, has no way out, or the time is over.
    /// Adds each point where it was trapped or died to `dangers` (BOT-12.10).
    pub(super) fn find_exit(
        &mut self,
        setup: &Setup<'_>,
        dangers: &mut Dangers,
    ) -> Result<Ending, PlayError> {
        let mut stuck_at = Vec::new();
        let mut lives = MOST_LIVES;
        while (setup.keep_playing)(self.seconds()) {
            if self.world.time() - self.recent.world.time() > SNAPSHOT_EVERY {
                let now = self.snapshot();
                self.older = std::mem::replace(&mut self.recent, now);
            }
            let is_over = match self.play_frame(setup)? {
                FrameResult::Left => return Ok(Ending::Left),
                FrameResult::Restart => {
                    self.restart_level(setup);
                    continue;
                }
                FrameResult::Died => {
                    lives = lives.saturating_sub(1);
                    lives == 0
                }
                FrameResult::InLevel if self.mind.is_stuck() => {
                    self.is_stuck_again(setup, &mut stuck_at)
                }
                FrameResult::InLevel => continue,
            };
            dangers.add_trap(self.position(setup));
            if is_over {
                return Ok(Ending::NoWayOut);
            }
            self.restart_level(setup);
        }
        Ok(Ending::OutOfTime)
    }

    /// Goes all over the level until the player has touched each of `missing`, which leave the list as
    /// it does. It begins again when it is stuck, dies or leaves the level (BOT-12.9). It also does when
    /// the game stops, which is added to `dangers` (BOT-12.12).
    pub(super) fn touch_all(
        &mut self,
        setup: &Setup<'_>,
        missing: &mut Vec<EdictNumber>,
        dangers: &mut Dangers,
    ) -> Result<Coverage, PlayError> {
        self.mind.set_purpose(Purpose::SeeAll);
        let mut stuck_at = Vec::new();
        let (mut lives, mut times_left) = (MOST_LIVES, 0_u8);
        // Once the game has stopped, no one knows what the player could have come to had it gone on.
        let mut coverage_when_done = Coverage::All;
        while (setup.keep_playing)(self.seconds()) {
            let result = match self.play_frame(setup) {
                Ok(result) => result,
                Err(PlayError::World(why)) => {
                    dangers.add_stop(self.game_stop(setup, &why));
                    coverage_when_done = Coverage::Part;
                    FrameResult::Died
                }
                Err(why @ (PlayError::Bot(_) | PlayError::Edit(_) | PlayError::Full)) => {
                    return Err(why);
                }
            };
            *missing = self.not_touched(setup, missing);
            if missing.is_empty() {
                return Ok(Coverage::All);
            }
            match result {
                FrameResult::Restart => {}
                FrameResult::Left => {
                    times_left = times_left.saturating_add(1);
                    if times_left == MOST_LIVES {
                        break;
                    }
                }
                FrameResult::Died => {
                    lives = lives.saturating_sub(1);
                    if lives == 0 {
                        return Ok(coverage_when_done);
                    }
                }
                FrameResult::InLevel if self.mind.is_stuck() => {
                    if self.is_stuck_again(setup, &mut stuck_at) {
                        return Ok(coverage_when_done);
                    }
                }
                FrameResult::InLevel => continue,
            }
            self.restart_level(setup);
        }
        Ok(Coverage::Part)
    }

    /// Plays a frame of the game: the player moves, the server runs, and the level harms the player as
    /// it would without `god`.
    pub(super) fn play_frame(&mut self, setup: &Setup<'_>) -> Result<FrameResult, PlayError> {
        let (progs, id) = (setup.progs, setup.id);
        let surroundings = self.look_round(setup);
        let command = setup
            .bots
            .command(&mut self.mind, &mut self.world, progs, FRAME)
            .map_err(PlayError::World)?;
        if let Some(command) = command {
            self.world.set_command(id, command);
        }
        let tried = match surroundings {
            Surroundings::MayHarm => {
                let copy = self.without_foes(setup)?;
                let harmed = setup.player_after_frame(setup.without_god(copy.clone()))?;
                Some((copy, harmed))
            }
            Surroundings::Safe => None,
        };
        let not_hit = self.not_hit(setup)?;
        self.world.frame(progs, FRAME).map_err(PlayError::World)?;
        // No one reads what the game sends or sounds.
        drop(self.world.take_messages(id));
        drop(self.world.take_sounds());
        let asked = self.world.take_host_command();
        if let Some(HostCommand::Restart(_)) = asked {
            return Ok(FrameResult::Restart);
        }
        if has_left_level(&self.world, progs, id, asked.as_ref()) {
            return Ok(FrameResult::Left);
        }
        let mut without_push = setup.player_after_frame(not_hit)?;
        match tried {
            Some((_, None)) => return Ok(FrameResult::Died),
            Some((copy, Some(harmed))) => {
                // What `god` kept from the player is what the level takes. The rest of what happened to
                // it, as what heals it, holds.
                if let Some(me) = setup.player(&self.world)
                    && harmed.health < me.health
                    && let Some(with_god) = setup.player_after_frame(copy)?
                {
                    let health = me.health - (with_god.health - harmed.health);
                    self.set_player(setup, "health", &QcValue::Float(health.max(harmed.health)))?;
                    // A trigger that hurts pushes too. Where a foe stood in the player's way, the
                    // player of the copy without foes is not where this one is.
                    if me.origin == with_god.origin {
                        without_push = Some(with_god);
                    }
                }
            }
            None => {}
        }
        if let Some(without_push) = without_push {
            let velocity = QcValue::Vector(without_push.velocity.get());
            self.set_player(setup, "velocity", &velocity)?;
        }
        Ok(FrameResult::InLevel)
    }

    /// A copy of the game in which nothing can hit the player, so that nothing pushes it (BOT-12.13).
    /// The game itself goes on with a player that can be hit: a trigger that hurts rests after a hit,
    /// and a hit wears armour down.
    fn not_hit(&self, setup: &Setup<'_>) -> Result<World, PlayError> {
        let mut world = self.world.copy_to_try();
        world
            .set_field_value(
                setup.progs,
                setup.id.edict(),
                "takedamage",
                &QcValue::Float(0.0),
            )
            .map_err(PlayError::Edit)?;
        Ok(world)
    }

    /// Sets a field of the player's edict.
    fn set_player(
        &mut self,
        setup: &Setup<'_>,
        field: &str,
        value: &QcValue,
    ) -> Result<(), PlayError> {
        self.world
            .set_field_value(setup.progs, setup.id.edict(), field, value)
            .map_err(PlayError::Edit)
    }

    /// Notes where the player is and what it touches, and has it ask for `god` when it is not in it.
    /// Says whether something there may harm it.
    fn look_round(&mut self, setup: &Setup<'_>) -> Surroundings {
        let bodies = self.world.bodies(setup.progs);
        let Some(me) = bodies.iter().find(|body| body.number == setup.id.edict()) else {
            return Surroundings::Safe;
        };
        let touched = bodies.iter().filter(|body| body.abs.touches(me.abs));
        let near = me.abs.grown(Vec3::splat(NEXT_FRAME));
        let is_near_trigger =
            |body: &Body| Solid::from_float(body.solid) == Solid::Trigger && body.abs.touches(near);
        let surroundings = if me.waterlevel > 0.0 || bodies.iter().any(is_near_trigger) {
            Surroundings::MayHarm
        } else {
            Surroundings::Safe
        };
        self.touched
            .extend(touched.map(|body| EdictNumber::new(body.number)));
        let areas = setup.bots.areas();
        self.visited
            .extend(areas.and_then(|areas| areas.place_at(standing(me))));
        if !has_flag(me, FL_GODMODE) && self.world.time() - self.asked_for_god_at > ASK_AGAIN {
            self.world.client_command(setup.id, "god");
            self.asked_for_god_at = self.world.time();
        }
        surroundings
    }

    /// A copy of the game with no monster or missile in it (BOT-12.11).
    fn without_foes(&self, setup: &Setup<'_>) -> Result<World, PlayError> {
        let mut world = self.world.copy_to_try();
        for body in world.bodies(setup.progs) {
            // A grenade that lies still is no less a missile. What else has a box does no harm.
            let has_box = match Solid::from_float(body.solid) {
                Solid::BBox | Solid::SlideBox => true,
                Solid::Not | Solid::Trigger | Solid::Bsp | Solid::Other(_) => false,
            };
            if body.number != setup.id.edict() && (has_box || has_flag(&body, FL_MONSTER)) {
                world
                    .remove_entity(setup.progs, body.number)
                    .map_err(PlayError::Edit)?;
            }
        }
        // The player does not come up for air as a person does, so that it drowns says nothing of the
        // level. A game that has no such field keeps no such time.
        #[expect(
            clippy::cast_possible_truncation,
            reason = "QuakeC's `time` is a float"
        )]
        let has_air = QcValue::Float((world.time() + BREATH) as f32);
        match world.set_field_value(setup.progs, setup.id.edict(), "air_finished", &has_air) {
            Ok(()) | Err(EditError::NoSuchField(_)) => {}
            Err(why) => return Err(PlayError::Edit(why)),
        }
        Ok(world)
    }

    /// Puts the level back to how it was at first, and the player at its start. The player still knows
    /// what it has seen (BOT-12.6). What the game removed is there again, so the player counts as having
    /// touched that. Where it has been does not lead to the exit, so that is forgotten.
    pub(super) fn restart_level(&mut self, setup: &Setup<'_>) {
        let there: BTreeSet<usize> = self.edicts(setup).collect();
        let bodies = setup.start.bodies(setup.progs);
        let removed = bodies.iter().filter(|body| !there.contains(&body.number));
        self.touched
            .extend(removed.map(|body| EdictNumber::new(body.number)));
        let now = self.world.time();
        self.world = setup.start.clone();
        self.world.set_time(now);
        self.mind.restart_level();
        self.visited.clear();
        self.asked_for_god_at = f64::NEG_INFINITY;
        self.recent = self.snapshot();
        self.older = self.snapshot();
    }

    /// The game and the player's mind as they are now.
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            world: self.world.clone(),
            mind: self.mind.clone(),
        }
    }

    /// Puts the game and the player's mind back to a while before the player left.
    pub(super) fn rewind(&mut self) {
        let Snapshot { world, mind } = self.older.clone();
        self.world = world;
        self.mind = mind;
    }

    /// Adds where the player is stuck now to `stuck_at`, and says whether it was stuck there before.
    fn is_stuck_again(&self, setup: &Setup<'_>, stuck_at: &mut Vec<Vec3>) -> bool {
        let at = self.position(setup);
        let is_again = stuck_at.iter().any(|&was| (was - at).length() < SAME_TRAP);
        stuck_at.push(at);
        is_again
    }

    /// Where the player stands.
    fn position(&self, setup: &Setup<'_>) -> Vec3 {
        let me = setup.player(&self.world);
        me.map_or_default(|me| standing(&me))
    }

    /// The game stopped here, and said `why`.
    pub(super) fn game_stop(&self, setup: &Setup<'_>, why: &WorldError) -> GameStop {
        GameStop {
            at: self.position(setup),
            message: why.to_string(),
        }
    }

    /// The numbers of the edicts in the game.
    fn edicts(&self, setup: &Setup<'_>) -> impl Iterator<Item = usize> {
        let bodies = self.world.bodies(setup.progs);
        bodies.into_iter().map(|body| body.number)
    }

    /// Those of `sought` that are in the game and that the player has not touched (BOT-12.4).
    pub(super) fn not_touched(
        &self,
        setup: &Setup<'_>,
        sought: &[EdictNumber],
    ) -> Vec<EdictNumber> {
        let there: BTreeSet<usize> = self.edicts(setup).collect();
        let is_there = |edict: EdictNumber| there.contains(&edict.index());
        let sought = sought.iter().copied();
        sought
            .filter(|&edict| !self.touched.contains(&edict) && is_there(edict))
            .collect()
    }

    /// Whether a player could touch `edict` from a place that it can get to from its way (BOT-12.9).
    pub(super) fn can_touch(&self, setup: &Setup<'_>, pits: &Pits<'_>, edict: EdictNumber) -> bool {
        let level = Level {
            map: pits.map,
            world: &self.world,
            progs: setup.progs,
            id: setup.id,
        };
        let bodies = self.world.bodies(setup.progs);
        let body = bodies.iter().find(|body| body.number == edict.index());
        let places = body
            .zip(self.mind.navigator())
            .map(|(body, navigator)| navigator.touch_points(level, body.abs));
        places
            .into_iter()
            .flatten()
            .any(|(place, _)| pits.is_reachable(place))
    }
}

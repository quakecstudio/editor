// SPDX-License-Identifier: GPL-3.0-or-later

//! Which entity sets which other in motion, as far as a player has found out (NAV-6.13). The player
//! learns it when it uses something and then a door opens. When that door has shut again and stops
//! the player, the player knows what to use.
//!
//! Implements NAV-6.13, NAV-6.17 and NAV-6.34.

use std::collections::{BTreeMap, BTreeSet};

use qs_sim::EdictNumber;
use qs_units::Vec3;

use crate::areas::PlaceId;
use crate::explore::known_entities::KnownEntities;
use crate::explore::known_entity::{Action, UseState};
use crate::motion::level::Level;
use crate::motion::player::Player;
use crate::moving::scene::Obstruction;
use crate::route::journey::Journey;

/// An entity that sets off within this many seconds after the player has used another is taken to
/// be moved by that one. A button acts only once it is all the way in, and what it fires may have a
/// `delay`. In id's levels that is mostly 1 to 3.
const ACTIVATION_DELAY: f64 = 3.5;
/// An entity that stood still for less than this goes on with the same motion, in seconds.
/// Something in the way may turn a door back again and again.
const MIN_REST_TIME: f64 = 0.5;
/// An entity that the player has used this many times in a row, and that moved nothing, is no
/// longer an activator. After the first time a button may still have been in.
const MAX_FAILED_USES: u8 = 2;
/// The player uses an entity again at most this often because another has undone what it did. id's
/// `e1m7` needs its buttons three times.
const MAX_TIMES_UNDONE: u8 = 3;
/// How long a player waits for an entity that has set off to open a way, in seconds.
pub(crate) const OPENING_WAIT: f64 = 10.0;
/// The player may have run over a trigger when an entity set off. To touch the trigger again it
/// goes this much further than where it was: its own width, as it had only come to the trigger's
/// edge.
const TRIGGER_DEPTH: f32 = 32.0;
/// An entity that another has moved stays there for at most this long before it goes back by
/// itself, in seconds.
const MAX_OPEN_DURATION: f64 = 30.0;
/// An entity that sets off from further than this from its first rest is on its way back there.
/// This is more than an entity moves in a frame.
const RETURN_DISTANCE: f32 = 16.0;

/// One use of an entity by the player, with when it began and ended.
#[derive(Clone, Copy, Debug)]
pub(crate) struct EntityUse {
    pub(crate) entity: EdictNumber,
    pub(crate) action: Action,
    pub(crate) start_time: f64,
    pub(crate) end_time: f64,
}

/// The latest times at which an entity moved.
#[derive(Clone, Copy, Debug)]
struct MotionTimes {
    /// When the entity last set off, and the time before that.
    last_start: f64,
    previous_start: Option<f64>,
    /// When the entity last began to move, even if it had hardly stopped before.
    last_motion: f64,
    /// When the entity last set off for its first rest by itself.
    last_return: Option<f64>,
}

impl MotionTimes {
    /// Whether the entity set off again so soon that it goes to and fro by itself.
    fn goes_to_and_fro(&self) -> bool {
        self.previous_start
            .is_some_and(|before| self.last_start - before < OPENING_WAIT)
    }

    /// Notes that the entity begins to move at `now`. True when it had hardly stopped, so it has
    /// not set off anew.
    fn continues_motion(&mut self, now: f64) -> bool {
        now - std::mem::replace(&mut self.last_motion, now) < MIN_REST_TIME
    }

    /// The first of the two starts that is not before `began`, and that is no return to the first
    /// rest.
    fn first_start_since(self, began: f64) -> Option<f64> {
        self.previous_start
            .into_iter()
            .chain([self.last_start])
            .find(|&at| at >= began && self.last_return != Some(at))
    }
}

/// An entity that moves another when the player uses it (NAV-6.13), as a button that opens a door.
#[derive(Clone, Copy, Debug)]
struct Activator {
    last_use: EntityUse,
    /// When it last moved the other.
    activated_time: f64,
    /// How often in a row the player has used it since then without moving the other.
    failed_uses: u8,
    /// How often a third entity has undone what this one did.
    times_undone: u8,
}

impl Activator {
    /// Whether this is still taken to move the other entity, now that the player has used `over`.
    /// The other last set off at `set_off`.
    fn still_activates(&mut self, over: &EntityUse, set_off: Option<f64>) -> bool {
        if self.last_use.entity == over.entity {
            let has_moved_it = set_off.is_some_and(|at| at >= over.start_time);
            self.failed_uses = if has_moved_it {
                0
            } else {
                self.failed_uses.saturating_add(1)
            };
        }
        self.failed_uses < MAX_FAILED_USES
    }

    /// Whether the other entity still stands where this one moved it, and may go back by itself
    /// soon. The other last set off at `set_off`.
    fn holds_in_place(&self, set_off: Option<f64>, now: f64) -> bool {
        now - self.activated_time < MAX_OPEN_DURATION
            && set_off.is_some_and(|at| at <= self.activated_time)
    }
}

/// Everything that moves one entity (NAV-6.13).
#[derive(Clone, Debug, Default)]
struct Activators(BTreeMap<EdictNumber, Activator>);

impl Activators {
    /// Notes that `used` has moved the entity, which set off at `at`.
    ///
    /// Gives the activator that moved the entity the time before, when that is another. `used` has
    /// undone what that one did, so the player may have to use it again. `None` when this has
    /// happened too often.
    ///
    /// A player may be on a lift or in a teleporter by chance when something moves. So only what
    /// the player pushes or shoots counts, unless nothing else is known to move the entity.
    fn note_activated(&mut self, used: EntityUse, at: f64) -> Option<EdictNumber> {
        let is_by_chance = !matches!(used.action, Action::Push | Action::Shoot);
        if is_by_chance && self.0.keys().any(|&known| known != used.entity) {
            return None;
        }
        let last = self
            .0
            .values()
            .max_by(|a, b| a.activated_time.total_cmp(&b.activated_time));
        let last = last.map(|by| by.last_use.entity);
        let opener = self.0.entry(used.entity).or_insert(Activator {
            last_use: used,
            activated_time: f64::NEG_INFINITY,
            failed_uses: 0,
            times_undone: 0,
        });
        if opener.activated_time >= used.start_time {
            return None;
        }
        opener.activated_time = at;
        let undone = last.filter(|&last| last != used.entity)?;
        let other = self.0.get_mut(&undone)?;
        other.times_undone = other.times_undone.saturating_add(1);
        (other.times_undone <= MAX_TIMES_UNDONE).then_some(undone)
    }

    /// Whether `used` has already moved the entity.
    fn includes(&self, used: &EntityUse) -> bool {
        let by = self.0.get(&used.entity);
        by.is_some_and(|by| by.activated_time >= used.start_time)
    }

    /// Forgets the activators that no longer move the entity, now that the player has used `over`.
    /// False when none is left. The entity last set off at `set_off`.
    fn any_still_activates(&mut self, over: &EntityUse, set_off: Option<f64>) -> bool {
        self.0.retain(|_, by| by.still_activates(over, set_off));
        !self.0.is_empty()
    }
}

/// Where the player was when an entity set off although the player had used nothing. The player may
/// have run over a trigger that nobody sees. `retry_time` is when the player last meant to go back
/// there.
#[derive(Clone, Copy, Debug)]
struct UnexplainedStart {
    player_position: Vec3,
    retry_time: f64,
}

/// What a player has found out about which entity moves which.
#[derive(Clone, Debug, Default)]
pub(crate) struct Activations {
    /// The last entity that the player used.
    last_use: Option<EntityUse>,
    /// What moves each entity.
    activators: BTreeMap<EdictNumber, Activators>,
    /// The entities that moved when the player last looked.
    moving: BTreeSet<EdictNumber>,
    /// Where each entity was when the player last looked.
    origins: BTreeMap<EdictNumber, Vec3>,
    /// When each entity last moved.
    motion_times: BTreeMap<EdictNumber, MotionTimes>,
    /// How long each entity stays away from its first rest before it goes back by itself, in
    /// seconds. A door that shuts after a while does this.
    open_durations: BTreeMap<EdictNumber, f64>,
    /// The entities that set off although the player had used nothing.
    unexplained: BTreeMap<EdictNumber, UnexplainedStart>,
    /// Where the player goes to set off again something that is back in its way.
    return_to: Option<(PlaceId, Vec3)>,
}

impl Activations {
    /// Notes that the player has died. The level may begin again, which puts each entity back where
    /// it was first and sets none off.
    pub(crate) fn note_death(&mut self) {
        self.origins.clear();
    }

    /// The entities that the player pushed or shot, and that moved another entity.
    pub(crate) fn openers(&self) -> BTreeSet<EdictNumber> {
        let by_moved = self.activators.iter();
        by_moved
            .flat_map(|(moved, by)| by.0.values().map(move |by| (moved, by.last_use)))
            .filter(|(moved, used)| {
                used.entity != **moved && matches!(used.action, Action::Push | Action::Shoot)
            })
            .map(|(_, used)| used.entity)
            .collect()
    }

    /// Where the player goes to set off again something that is back in its way.
    pub(crate) const fn return_point(&self) -> Option<(PlaceId, Vec3)> {
        self.return_to
    }

    /// Notes that the player has been at `at`, or could not get there.
    pub(crate) fn note_visited(&mut self, at: Vec3) {
        self.return_to.take_if(|&mut (_, back)| back == at);
    }

    /// Notes the use of an entity, while it goes on or when it is over.
    pub(crate) const fn note_use(&mut self, used: EntityUse) {
        self.last_use = Some(used);
    }

    /// Whether `entity` stands where another entity that the player used has moved it (NAV-6.14).
    pub(crate) fn was_activated_by_player(&self, entity: EdictNumber, now: f64) -> bool {
        let set_off = self
            .motion_times
            .get(&entity)
            .map(|set_off| set_off.last_start);
        self.activators.get(&entity).is_some_and(|by| {
            by.0.values()
                .any(|by| by.last_use.entity != entity && by.holds_in_place(set_off, now))
        })
    }

    /// Whether any entity has set off since `when`.
    pub(crate) fn any_started_since(&self, when: f64) -> bool {
        self.motion_times.values().any(|at| at.last_start >= when)
    }

    /// Whether any entity has set off since `when` that does not go to and fro.
    pub(crate) fn any_started_once_since(&self, when: f64) -> bool {
        let mut starts = self.motion_times.values();
        starts.any(|at| at.last_start >= when && !at.goes_to_and_fro())
    }

    /// Looks which entities have set off, and notes what moved them. When an entity has come back
    /// into the player's way, as a door that has shut again, this has the player use its activator
    /// again (NAV-6.13).
    pub(crate) fn note(
        &mut self,
        level: &Level<'_>,
        journey: &mut Journey,
        me: &Player,
        known_entities: &mut KnownEntities,
    ) {
        let now = level.world.time();
        let scene = level.scene(journey.entities());
        let moving: BTreeSet<EdictNumber> = scene.moving_entities().collect();
        let origins: BTreeMap<EdictNumber, Vec3> = scene.origins().collect();
        // A thing with less than a tenth of a second to go stands still for that long and is then
        // there (NAV-6.34).
        let has_jumped = |entity: &EdictNumber| {
            let before = self.origins.get(entity);
            !moving.contains(entity)
                && !self.moving.contains(entity)
                && before.is_some_and(|before| origins.get(entity) != Some(before))
        };
        let set_off_now: Vec<EdictNumber> = moving
            .difference(&self.moving)
            .chain(origins.keys().filter(|entity| has_jumped(entity)))
            .copied()
            .collect();
        for entity in set_off_now {
            let set_off = self.motion_times.get_mut(&entity);
            if !set_off.is_some_and(|at| at.continues_motion(now)) {
                self.note_started(entity, level, journey, me, known_entities);
            }
        }
        self.moving = moving;
        self.origins = origins;
        if let Some(over) = self
            .last_use
            .take_if(|used| now - used.end_time > ACTIVATION_DELAY)
        {
            // An entity that did not set off this time was moved by something else the time before.
            let set_off = &self.motion_times;
            self.activators.retain(|entity, by| {
                by.any_still_activates(&over, set_off.get(entity).map(|at| at.last_start))
            });
        }
        if let Some(used) = self.last_use {
            self.note_activator(used, journey, known_entities);
        }
        self.reopen_blocking(level, journey, known_entities);
    }

    /// Notes that `entity` sets off now.
    fn note_started(
        &mut self,
        entity: EdictNumber,
        level: &Level<'_>,
        journey: &mut Journey,
        me: &Player,
        known_entities: &mut KnownEntities,
    ) {
        let now = level.world.time();
        // What the entity kept the player from may be open for a while now.
        journey.planner.avoided.note_entity_started(entity, now);
        let before = self
            .motion_times
            .get(&entity)
            .map(|set_off| set_off.last_start);
        let went_home = self.is_returning(level, journey, entity).then_some(now);
        let set_off = MotionTimes {
            last_start: now,
            previous_start: before,
            last_motion: now,
            last_return: went_home.or_else(|| self.motion_times.get(&entity)?.last_return),
        };
        self.motion_times.insert(entity, set_off);
        // An entity that goes back by itself says nothing about what set it off.
        let goes_back = before.is_some_and(|before| now - before < OPENING_WAIT);
        if self.last_use.is_none() && !goes_back {
            let (way, _) = me.velocity.with_z(0.0).normalize();
            let scene = level.scene(journey.entities());
            let at = [TRIGGER_DEPTH, TRIGGER_DEPTH / 2.0]
                .map(|far| me.position + way * far)
                .into_iter()
                .find(|&on| scene.place_at(on).is_some())
                .unwrap_or(me.position);
            self.unexplained.insert(
                entity,
                UnexplainedStart {
                    player_position: at,
                    retry_time: now,
                },
            );
        }
        if let Some(pressed) = known_entities.by_edict.get_mut(&entity)
            && pressed.action == Action::Push
        {
            let is_first = before.is_none() && !pressed.has_worked;
            match pressed.use_state {
                // The player tried this in vain, and now it moves for the first time. The player
                // goes to see (NAV-6.17).
                UseState::Tried | UseState::Retry if is_first => {
                    pressed.use_state = UseState::MovedSince
                }
                // It opens without being pressed, so the player need not press it (NAV-6.3).
                UseState::Untried | UseState::Retry => pressed.use_state = UseState::Tried,
                UseState::Tried | UseState::MovedSince => {}
            }
        }
    }

    /// Notes that the entities that set off since the player began to use `used` were moved by it.
    fn note_activator(
        &mut self,
        used: EntityUse,
        journey: &mut Journey,
        known_entities: &mut KnownEntities,
    ) {
        let set_off = self.motion_times.iter();
        for (&entity, at) in set_off {
            let Some(at) = at.first_start_since(used.start_time) else {
                continue;
            };
            if !self.activators.contains_key(&entity) {
                journey.planner.avoided.note_movable(entity);
            }
            let undone = self
                .activators
                .entry(entity)
                .or_default()
                .note_activated(used, at);
            if let Some(other) = undone.and_then(|other| known_entities.by_edict.get_mut(&other))
                && matches!(other.action, Action::Push | Action::Shoot)
                && other.use_state == UseState::Tried
            {
                other.use_state = UseState::Retry;
            }
            journey.planner.avoided.note_entity_activated(entity, at);
        }
    }

    /// For each entity that stopped the player and is still in the way, has the player do again
    /// what moved it. That is to use its activator, or to go back to where the player was when the
    /// entity set off by an unseen trigger.
    fn reopen_blocking(
        &mut self,
        level: &Level<'_>,
        journey: &Journey,
        known_entities: &mut KnownEntities,
    ) {
        let now = level.world.time();
        let scene = level.scene(journey.entities());
        for (stopper, stop) in journey.planner.avoided.stopped_by(now) {
            let still_blocks = match stop.obstruction {
                Obstruction::InTheWay => scene.entities_touching(stop.position).contains(&stopper),
                Obstruction::Away(place) => !scene.is_there(place),
            };
            if !still_blocks || self.moving.contains(&stopper) {
                continue;
            }
            let Some(moves_it) = self.activators.get(&stopper) else {
                // Nothing that the player used is known to move it, so the player goes back to
                // where it was.
                if let Some(from) = self.unexplained.get_mut(&stopper)
                    && from.retry_time < stop.time
                    && let Some(place) = scene.place_at(from.player_position)
                {
                    from.retry_time = now;
                    self.return_to = Some((place, from.player_position));
                }
                continue;
            };
            let set_off = self.motion_times.get(&stopper).map(|at| at.last_start);
            // An activator that holds the entity in the way is left alone: to use it again changes
            // nothing.
            let others = moves_it.0.values();
            for by in others.filter(|by| !by.holds_in_place(set_off, now)) {
                let opener = by.last_use;
                let Some(entity) = known_entities.by_edict.get_mut(&opener.entity) else {
                    continue;
                };
                if entity.last_used_time > stop.time {
                    continue;
                }
                // The game makes one door of doors that touch (`LinkDoors`, `doors.qc`).
                let bounds = scene.bounds_of(stopper);
                let is_the_same = opener.entity == stopper
                    || bounds.is_some_and(|bounds| bounds.touches(entity.bounds));
                let stopped = scene
                    .place_at(stop.position)
                    .map(|place| (place, stop.position));
                if opener.action == Action::Shoot
                    && is_the_same
                    && entity.aim_from_reachability(stop.from, stopped)
                {
                    continue;
                }
                if opener.entity != stopper {
                    entity.use_state = UseState::Untried;
                }
            }
        }
    }

    /// Whether `entity`, which sets off now, goes back to its first rest by itself (NAV-6.13). It
    /// does when nothing that the player used has moved it, or when it has stood for as long as it
    /// did an earlier time.
    fn is_returning(&mut self, level: &Level<'_>, journey: &Journey, entity: EdictNumber) -> bool {
        let at = level.edicts().vector(entity, "origin");
        let home = journey.entities().initial_origin(entity);
        let is_away = at
            .zip(home)
            .is_some_and(|(at, home)| (at - home).length() > RETURN_DISTANCE);
        let Some(set_off) = self.motion_times.get(&entity).filter(|_| is_away) else {
            return false;
        };
        let stood = level.world.time() - set_off.last_start;
        let is_by_itself = self.last_use.is_none_or(|used| {
            let openers = self.activators.get(&entity);
            openers.is_some_and(|openers| openers.includes(&used))
        });
        let known = self.open_durations.get(&entity).copied();
        if is_by_itself {
            self.open_durations
                .insert(entity, known.map_or(stood, |known| known.min(stood)));
        }
        is_by_itself || known.is_some_and(|known| stood > known - MIN_REST_TIME)
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::indexing_slicing,
        clippy::unwrap_used,
        reason = "test code: a missing entry is a failed test"
    )]

    use super::*;

    // spec NAV-6.13: a lift that a player turns back ten times a second sets off once, and again
    // when it has stood for half a second
    #[test]
    fn what_is_turned_back_again_and_again_goes_on() {
        let mut lift = MotionTimes {
            last_start: 1.0,
            previous_start: None,
            last_motion: 1.0,
            last_return: None,
        };
        assert!(
            [1.1, 1.2, 1.4, 1.8]
                .into_iter()
                .all(|now| lift.continues_motion(now))
        );
        assert!(!lift.continues_motion(2.4));
    }

    // spec NAV-6.13: a hatch that shuts by itself while the player uses something else was not
    // moved by that
    #[test]
    fn an_entity_that_goes_home_by_itself_was_moved_by_nothing() {
        let hatch = MotionTimes {
            last_start: 13.0,
            previous_start: Some(10.0),
            last_motion: 13.0,
            last_return: Some(13.0),
        };
        assert_eq!(hatch.first_start_since(9.0), Some(10.0));
        assert_eq!(hatch.first_start_since(12.0), None);
        let sent_home = MotionTimes {
            last_return: None,
            ..hatch
        };
        assert_eq!(sent_home.first_start_since(12.0), Some(13.0));
    }

    // spec NAV-6.13: a player knows all that moves an entity, and finds out once each time that one
    // of them has undone what another did
    #[test]
    fn all_that_moves_an_entity_is_known() {
        let [sets, fires] = [33, 83].map(EdictNumber::new);
        let used = |edict, began| EntityUse {
            entity: edict,
            action: Action::Push,
            start_time: began,
            end_time: began,
        };
        let mut openers = Activators::default();
        assert_eq!(openers.note_activated(used(sets, 1.0), 1.5), None);
        assert_eq!(openers.note_activated(used(fires, 5.0), 6.0), Some(sets));
        assert_eq!(openers.note_activated(used(fires, 5.0), 6.0), None);
        assert_eq!(openers.note_activated(used(sets, 9.0), 9.5), Some(fires));
        assert_eq!(openers.note_activated(used(sets, 19.0), 19.5), None);
        let took = EntityUse {
            action: Action::PickUp,
            ..used(EdictNumber::new(90), 29.0)
        };
        assert_eq!(openers.note_activated(took, 29.5), None);
        assert!(openers.0.keys().eq(&[sets, fires]));
        let mut unknown = Activators::default();
        unknown.note_activated(took, 29.5);
        assert!(unknown.0.contains_key(&took.entity));
    }

    // spec NAV-6.13: two buttons that each move the same door do not send a player to and fro for
    // ever
    #[test]
    fn what_undoes_each_other_is_used_again_three_times() {
        let mut openers = Activators::default();
        let mut presses = (0_u16..20).map(|n| {
            let began = f64::from(n) * 10.0;
            let used = EntityUse {
                entity: EdictNumber::new(33 + usize::from(n % 2)),
                action: Action::Push,
                start_time: began,
                end_time: began,
            };
            openers.note_activated(used, began + 0.5).is_some()
        });
        assert!(!presses.next().unwrap(), "nothing had moved it before");
        let sent_back = usize::from(MAX_TIMES_UNDONE) * 2;
        assert!(presses.by_ref().take(sent_back).all(|is_undone| is_undone));
        assert!(presses.all(|is_undone| !is_undone));
    }

    // spec NAV-6.13: a stair that a button has raised into the way is not raised again before it
    // has sunk, or has stood there for 30 seconds
    #[test]
    fn what_a_button_has_put_in_the_way_is_left_there() {
        let button = EdictNumber::new(38);
        let used = |began| EntityUse {
            entity: button,
            action: Action::Push,
            start_time: began,
            end_time: began + 0.5,
        };
        let mut openers = Activators::default();
        openers.note_activated(used(1.0), 1.5);
        assert!(openers.0[&button].holds_in_place(Some(1.5), 11.0));
        assert!(
            !openers.0[&button].holds_in_place(Some(11.5), 12.0),
            "it has sunk"
        );
        assert!(!openers.0[&button].holds_in_place(Some(1.5), 31.6));

        openers.note_activated(used(40.0), 40.5);
        assert!(openers.0[&button].holds_in_place(Some(40.5), 50.0));
        openers.note_activated(used(40.0), 43.0);
        assert!(
            !openers.0[&button].holds_in_place(Some(43.0), 44.0),
            "it has gone back at once"
        );
    }

    // spec NAV-6.13: what a player has used twice in a row, and that moved nothing by it, does not
    // move the entity
    #[test]
    fn what_is_used_in_vain_twice_moves_nothing() {
        let used = |edict, began| EntityUse {
            entity: EdictNumber::new(edict),
            action: Action::Push,
            start_time: began,
            end_time: began + 0.5,
        };
        let mut opener = Activator {
            last_use: used(7, 10.0),
            activated_time: 10.2,
            failed_uses: 0,
            times_undone: 0,
        };
        assert!(opener.still_activates(&used(7, 10.0), Some(10.2)));
        // Once may be too soon, and it counts anew when it works again.
        assert!(opener.still_activates(&used(7, 20.0), Some(10.2)));
        assert!(opener.still_activates(&used(7, 30.0), Some(30.0)));
        assert!(opener.still_activates(&used(7, 40.0), Some(30.0)));
        // The use of another entity says nothing about it.
        assert!(opener.still_activates(&used(8, 50.0), Some(30.0)));
        assert!(!opener.still_activates(&used(7, 60.0), Some(30.0)));
    }
}

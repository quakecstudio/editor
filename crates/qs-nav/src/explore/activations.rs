// SPDX-License-Identifier: GPL-3.0-or-later

//! What sets each entity that moves off, as far as a player has found out (NAV-6.13): it used
//! something, and then a door opened. So when a door that has shut again stops it, it knows what to
//! use again.
//!
//! Implements NAV-6.13 and NAV-6.17.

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

/// How long, in seconds, after a player has used an entity another that sets off is moved by it: a
/// button does what it does once it is in, and what it fires may have a `delay`, in id's levels
/// mostly of 1 to 3.
const ACTIVATION_DELAY: f64 = 3.5;
/// How long an entity has to have stood to set off anew, in seconds: one that something in its way
/// turns back again and again goes on moving.
const MIN_REST_TIME: f64 = 0.5;
/// How often in a row a player uses an entity to no end before it is not what moves another: a
/// button may still be in the first time.
const MAX_FAILED_USES: u8 = 2;
/// How often a player uses an entity again because another has undone what it did: id's `e1m7` asks
/// for its buttons three times.
const MAX_TIMES_UNDONE: u8 = 3;
/// How long after an entity set off a player waits for it to open a way, in seconds.
pub(crate) const OPENING_WAIT: f64 = 10.0;
/// How much further on than where a player was as an entity set off it goes to set that off again:
/// its width, as it had only come to the edge of what it touched.
const TRIGGER_DEPTH: f32 = 32.0;
/// How long, in seconds, an entity stays at most where another has moved it before it goes back by
/// itself.
const MAX_OPEN_DURATION: f64 = 30.0;
/// How far an entity is from where it was at rest first when it sets off for there: more than it
/// goes in a frame.
const RETURN_DISTANCE: f32 = 16.0;

/// One use of an entity by the player, from when until when.
#[derive(Clone, Copy, Debug)]
pub(crate) struct EntityUse {
    pub(crate) entity: EdictNumber,
    pub(crate) action: Action,
    pub(crate) start_time: f64,
    pub(crate) end_time: f64,
}

/// When an entity that moves last did so.
#[derive(Clone, Copy, Debug)]
struct MotionTimes {
    /// When it set off last, and the time before.
    last_start: f64,
    previous_start: Option<f64>,
    /// When it last began to move, though it had hardly stopped.
    last_motion: f64,
    /// When it last went back by itself to where it was first.
    last_return: Option<f64>,
}

impl MotionTimes {
    /// Whether the entity, which begins to move at `now`, had hardly stopped and so has not set off
    /// again.
    fn continues_motion(&mut self, now: f64) -> bool {
        now - std::mem::replace(&mut self.last_motion, now) < MIN_REST_TIME
    }

    /// The first of them that is not before `began` and that something else may have set off.
    fn first_start_since(self, began: f64) -> Option<f64> {
        self.previous_start
            .into_iter()
            .chain([self.last_start])
            .find(|&at| at >= began && self.last_return != Some(at))
    }
}

/// An entity that is taken to move another when the player uses it (NAV-6.13), as a button that
/// opens a door.
#[derive(Clone, Copy, Debug)]
struct Activator {
    last_use: EntityUse,
    /// When it last moved the other.
    activated_time: f64,
    /// How often in a row the player has used it since and the other has not moved.
    failed_uses: u8,
    /// How often a third has undone what it did.
    times_undone: u8,
}

impl Activator {
    /// Whether it is still taken to move the entity that set off last at `set_off`, now that the
    /// player has used `over`.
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

    /// Whether the entity that set off last at `set_off` stands where this has moved it, and may go
    /// back from there by itself.
    fn holds_in_place(&self, set_off: Option<f64>, now: f64) -> bool {
        now - self.activated_time < MAX_OPEN_DURATION
            && set_off.is_some_and(|at| at <= self.activated_time)
    }
}

/// The [`Activator`]s of one entity, by their edicts (NAV-6.13).
#[derive(Clone, Debug, Default)]
struct Activators(BTreeMap<EdictNumber, Activator>);

impl Activators {
    /// Notes that `used` has moved the entity, which set off at `at`. Gives the one that had moved
    /// it last when that is another, as `used` has undone what that did, and has not done so too
    /// often. What is neither pressed nor shot moves the entity only when nothing else is known to.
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

    /// Whether any is still taken to move the entity that set off last at `set_off`, now that the
    /// player has used `over`. Those that are not are left out.
    fn any_still_activates(&mut self, over: &EntityUse, set_off: Option<f64>) -> bool {
        self.0.retain(|_, by| by.still_activates(over, set_off));
        !self.0.is_empty()
    }
}

/// An entity set off though the player had used nothing, as when it ran over a trigger that no one
/// sees: where it was then, and when it last meant to go back there.
#[derive(Clone, Copy, Debug)]
struct UnexplainedStart {
    player_position: Vec3,
    retry_time: f64,
}

/// What a player has found out about which entity moves which, by their edicts.
#[derive(Clone, Debug, Default)]
pub(crate) struct Activations {
    /// The player's last use of an entity.
    last_use: Option<EntityUse>,
    /// What moves each entity.
    activators: BTreeMap<EdictNumber, Activators>,
    /// The entities that moved when the player last looked.
    moving: BTreeSet<EdictNumber>,
    /// When each entity that has moved did so.
    motion_times: BTreeMap<EdictNumber, MotionTimes>,
    /// How long, in seconds, each entity is away that goes back by itself to where it was first,
    /// as a door does that shuts after a while.
    open_durations: BTreeMap<EdictNumber, f64>,
    /// The entities that set off though the player had used nothing.
    unexplained: BTreeMap<EdictNumber, UnexplainedStart>,
    /// Where the player goes back to now, to set off again what has come back into its way.
    return_to: Option<(PlaceId, Vec3)>,
}

impl Activations {
    /// Where the player goes back to, to set off again what has come back into its way.
    pub(crate) const fn return_point(&self) -> Option<(PlaceId, Vec3)> {
        self.return_to
    }

    /// The player has been at `at`, or has tried to come there.
    pub(crate) fn note_visited(&mut self, at: Vec3) {
        self.return_to.take_if(|&mut (_, back)| back == at);
    }

    /// The player uses an entity, or has.
    pub(crate) const fn note_use(&mut self, used: EntityUse) {
        self.last_use = Some(used);
    }

    /// Whether `entity` stands where something that the player used has moved it, other than itself
    /// (NAV-6.14).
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

    /// Whether one of the entities that move has set off since `when`.
    pub(crate) fn any_started_since(&self, when: f64) -> bool {
        self.motion_times.values().any(|at| at.last_start >= when)
    }

    /// Notes what the entity that the player used last sets off, and has it use an entity again
    /// when what that moves has stopped it since, as a door that has shut again (NAV-6.13).
    pub(crate) fn note(
        &mut self,
        level: &Level<'_>,
        journey: &mut Journey,
        me: &Player,
        known_entities: &mut KnownEntities,
    ) {
        let now = level.world.time();
        let moving: BTreeSet<EdictNumber> =
            level.scene(journey.entities()).moving_entities().collect();
        let set_off_now: Vec<EdictNumber> = moving.difference(&self.moving).copied().collect();
        for entity in set_off_now {
            let set_off = self.motion_times.get_mut(&entity);
            if !set_off.is_some_and(|at| at.continues_motion(now)) {
                self.note_started(entity, level, journey, me, known_entities);
            }
        }
        self.moving = moving;
        if let Some(over) = self
            .last_use
            .take_if(|used| now - used.end_time > ACTIVATION_DELAY)
        {
            // What it did not set off this time was set off by something else before.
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

    /// The entity `entity` sets off now.
    fn note_started(
        &mut self,
        entity: EdictNumber,
        level: &Level<'_>,
        journey: &mut Journey,
        me: &Player,
        known_entities: &mut KnownEntities,
    ) {
        let now = level.world.time();
        // What it kept the player from may be open for a while now.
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
        // One that goes back by itself says nothing of what set it off.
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
                // What the player tried in vain has opened for the first time: it goes to see
                // (NAV-6.17).
                UseState::Tried | UseState::Retry if is_first => {
                    pressed.use_state = UseState::MovedSince
                }
                // It opens without being pressed (NAV-6.3).
                UseState::Untried | UseState::Retry => pressed.use_state = UseState::Tried,
                UseState::Tried | UseState::MovedSince => {}
            }
        }
    }

    /// What has set off since the player began to use what it has `used` last was moved by that.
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

    /// Has the player use again what moves each entity that stopped it since: for one that it moved
    /// itself the entity that it used then, and for another the place where it was then.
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
                // It goes back to where it was when that opened.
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
            // To use that again would only have it stand in the way again.
            let others = moves_it.0.values();
            for by in others.filter(|by| !by.holds_in_place(set_off, now)) {
                let opener = by.last_use;
                let Some(entity) = known_entities.by_edict.get_mut(&opener.entity) else {
                    continue;
                };
                if entity.last_used_time > stop.time {
                    continue;
                }
                // The game makes one door of those that touch (`LinkDoors`, `doors.qc`).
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

    /// Whether `entity`, which sets off now, goes back by itself to where it was at rest first:
    /// nothing else has moved it, or it has stood as long as it did when nothing else had
    /// (NAV-6.13).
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

// SPDX-License-Identifier: GPL-3.0-or-later

//! What a player tries again when there is nothing new, and when it has tried for long enough
//! (NAV-6.5, NAV-6.7).
//!
//! Implements NAV-6.5 and NAV-6.7.

use std::collections::BTreeSet;

use qs_sim::EdictNumber;
use qs_units::Vec3;

use crate::explore::Goal;
use crate::explore::known_entities::KnownEntities;
use crate::explore::known_entity::{Action, KnownEntity, UseState};
use crate::motion::level::Level;
use crate::moving::scene::EXPLORE_CELL_SIZE;
use crate::route::journey::Journey;

/// A player that tries everything again and learns nothing stops after this long, in seconds.
const STUCK_TIMEOUT: f64 = 120.0;
/// A player whose whole floor is one spot stops after this long, in seconds.
const CONFINED_TIMEOUT: f64 = 30.0;
/// A player that is further than this from a spot has left it, in units. This is a player's width.
const STATIONARY_DISTANCE: f32 = 32.0;

/// What a player tries again when it has found nothing new for a while.
#[derive(Clone, Debug, Default)]
pub(crate) struct Retries {
    /// Whether something has worked since the player last tried again what had not.
    has_news: bool,
    /// Since when the player has learnt nothing new (NAV-6.7).
    stuck_since: Option<f64>,
    /// The spot that the player has not left, and since when.
    stationary_since: Option<(Vec3, f64)>,
    /// The entities that the player uses again for this reason.
    retrying: BTreeSet<EdictNumber>,
}

impl Retries {
    /// Notes that the player is at `at` at `now`.
    pub(crate) fn note_position(&mut self, at: Vec3, now: f64) {
        let is_there = |(was, _): &(Vec3, f64)| (at - *was).length() < STATIONARY_DISTANCE;
        self.stationary_since = self.stationary_since.filter(is_there).or(Some((at, now)));
    }

    /// Notes that something has worked, or that the player has something new.
    pub(crate) const fn note_news(&mut self) {
        self.has_news = true;
        self.stuck_since = None;
    }

    /// Notes that the player has seen a new place.
    pub(crate) const fn note_new_place(&mut self) {
        self.stuck_since = None;
    }

    /// Notes that the player has died and will be somewhere else. It does not go back to what it
    /// was trying again, because it would be trapped there once more.
    pub(crate) fn note_death(&mut self, known_entities: &mut KnownEntities) {
        self.stuck_since = None;
        self.stationary_since = None;
        for edict in std::mem::take(&mut self.retrying) {
            if let Some(entity) = known_entities.by_edict.get_mut(&edict) {
                entity.use_state = UseState::Tried;
            }
        }
    }

    /// Whether the player has something to try again that needs no route: what did nothing before
    /// something else worked, or a teleporter that it has not gone into.
    pub(crate) fn has_retry(&self, known_entities: &KnownEntities, goal: Goal) -> bool {
        self.has_news || self.unentered_teleporter(known_entities, goal).is_some()
    }

    /// Has the player try again what did nothing, once something else has worked (NAV-6.5). A door
    /// may want the key that it has now. False when there is nothing to try.
    pub(crate) fn retry_failed_uses(
        &mut self,
        known_entities: &mut KnownEntities,
        journey: &mut Journey,
    ) -> bool {
        if !std::mem::take(&mut self.has_news) {
            return false;
        }
        self.retrying.clear();
        let mut any = journey.planner.avoided.retry_given_up();
        for entity in known_entities.by_edict.values_mut() {
            let is_vain = entity.use_state == UseState::Tried && !entity.has_worked;
            if is_vain && !entity.has_moved && entity.action != Action::PickUp {
                entity.use_state = UseState::Retry;
                any = true;
            }
        }
        any
    }

    /// Has the player go into each teleporter that it has not gone into. False when there is none.
    pub(crate) fn retry_unentered_teleporters(
        &mut self,
        known_entities: &mut KnownEntities,
        goal: Goal,
    ) -> bool {
        let mut any = false;
        while let Some(edict) = self.unentered_teleporter(known_entities, goal) {
            any = true;
            self.retrying.insert(edict);
            if let Some(entity) = known_entities.by_edict.get_mut(&edict) {
                entity.use_state = UseState::Untried;
            }
        }
        any
    }

    /// A teleporter whose destination the player knows, and that it has not gone into yet
    /// (NAV-6.7). Only a player that may go where it cannot come back from goes in.
    fn unentered_teleporter(
        &self,
        known_entities: &KnownEntities,
        goal: Goal,
    ) -> Option<EdictNumber> {
        let goes_in = matches!(goal, Goal::Exit | Goal::ExploreEverything);
        let is_left = |(edict, entity): &(&EdictNumber, &KnownEntity)| {
            let is_known =
                entity.use_state == UseState::Tried && entity.has_worked && !entity.is_entered;
            entity.action == Action::Enter && is_known && !self.retrying.contains(edict)
        };
        let mut entities = known_entities.by_edict.iter().filter(|_| goes_in);
        entities.find(is_left).map(|(&edict, _)| edict)
    }

    /// Has the player use everything once more that it has used and can still use. False when there
    /// is nothing, or when it has done this for too long and learnt nothing.
    pub(crate) fn retry_everything(
        &mut self,
        known_entities: &mut KnownEntities,
        level: &Level<'_>,
        journey: &mut Journey,
    ) -> bool {
        let now = level.world.time();
        if self.is_out_of_time(now) {
            // A move that is out of routes only for a while may still lead on.
            return journey.planner.avoided.has_temporarily_avoided(now);
        }
        let mut any = journey.planner.avoided.retry_given_up();
        for (&edict, entity) in &mut known_entities.by_edict {
            let is_worth_it = !matches!(entity.action, Action::PickUp | Action::StandOn)
                && !entity.touch_points.is_empty();
            if entity.use_state != UseState::Tried || !is_worth_it || entity.has_moved {
                continue;
            }
            if entity.action.is_done(level, edict) {
                // A secret door that stands open cannot be shot at until it has shut.
                any |= level.edicts().is_active(edict);
            } else {
                any = true;
                entity.use_state = UseState::Retry;
                self.retrying.insert(edict);
            }
        }
        any || journey.planner.avoided.has_temporarily_avoided(now)
    }

    /// Whether the player has learnt nothing new for too long. The time starts at the first call
    /// after something new.
    pub(crate) fn is_out_of_time(&mut self, now: f64) -> bool {
        now - *self.stuck_since.get_or_insert(now) > STUCK_TIMEOUT
    }

    /// Whether the player has tried everything again, and learnt nothing new from that for too long.
    pub(crate) fn has_run_out_of_time(&self, now: f64) -> bool {
        self.stuck_since
            .is_some_and(|since| now - since > STUCK_TIMEOUT)
    }

    /// Whether the player has been in one spot for long, and the floor that has these `points` is
    /// no larger than that spot. Then it can try nothing that is elsewhere (NAV-6.7).
    pub(crate) fn is_confined(&self, points: &[Vec3], now: f64) -> bool {
        self.stationary_since.is_some_and(|(at, since)| {
            let is_by = |&point: &Vec3| (point - at).length() < EXPLORE_CELL_SIZE;
            now - since > CONFINED_TIMEOUT && points.iter().all(is_by)
        })
    }

    /// Whether the player has been in one spot for long (NAV-4.19).
    pub(crate) fn is_stationary(&self, now: f64) -> bool {
        self.stationary_since
            .is_some_and(|(_, since)| now - since > CONFINED_TIMEOUT)
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::indexing_slicing,
        clippy::unwrap_used,
        reason = "test code: a missing entry is a failed test"
    )]

    use qs_units::Bounds;

    use super::*;

    /// A player that has tried a teleporter, the entity 7, which led somewhere when it
    /// `has_worked`.
    fn teleporter(has_worked: bool) -> (Retries, KnownEntities) {
        let mut entity = KnownEntity::new(Action::Enter, Bounds::at(Vec3::ZERO));
        (entity.use_state, entity.has_worked) = (UseState::Tried, has_worked);
        let known_entities = KnownEntities::seen([(EdictNumber::new(7), entity)]);
        (Retries::default(), known_entities)
    }

    // spec NAV-6.7: a player that has been in one spot for 30 seconds gives up on a floor that is
    // no more than that spot, and not in a room that it may go about in
    #[test]
    fn a_player_in_a_pocket_gives_up_sooner() {
        let mut retries = Retries {
            stationary_since: Some((Vec3::ZERO, 10.0)),
            ..Retries::default()
        };
        let pocket = [Vec3::new(40.0, 0.0, 0.0)];
        assert!(!retries.is_confined(&pocket, 40.0));
        assert!(retries.is_confined(&pocket, 40.5));
        assert!(!retries.is_confined(&[pocket[0], Vec3::new(100.0, 0.0, 0.0)], 40.5));
        retries.stationary_since = Some((Vec3::ZERO, 20.0));
        assert!(!retries.is_confined(&pocket, 40.5), "it has moved since");
    }

    // spec NAV-6.7: a player goes once into a teleporter that it knows to lead somewhere, and only
    // when it looks for the way out or for all there is
    #[test]
    fn a_player_goes_once_into_a_teleporter_it_knows() {
        let (mut retries, mut known_entities) = teleporter(true);
        assert!(!retries.retry_unentered_teleporters(&mut known_entities, Goal::Explore));
        assert!(retries.retry_unentered_teleporters(&mut known_entities, Goal::Exit));
        let entity = EdictNumber::new(7);
        assert_ne!(known_entities.by_edict[&entity].use_state, UseState::Tried);
        known_entities.by_edict.get_mut(&entity).unwrap().use_state = UseState::Tried;
        assert!(
            !retries.retry_unentered_teleporters(&mut known_entities, Goal::Exit),
            "once"
        );
        let (mut retries, mut known_entities) = teleporter(false);
        assert!(
            !retries.retry_unentered_teleporters(&mut known_entities, Goal::Exit),
            "leads nowhere"
        );
    }
}

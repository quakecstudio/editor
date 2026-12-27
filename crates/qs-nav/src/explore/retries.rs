// SPDX-License-Identifier: GPL-3.0-or-later

//! What a player with nothing new to do tries again, and when it has tried for long enough
//! (NAV-6.5, NAV-6.7).
//!
//! Implements NAV-6.5 and NAV-6.7.

use std::collections::BTreeSet;

use qs_sim::EdictNumber;
use qs_units::Vec3;

use crate::explore::known_entities::KnownEntities;
use crate::explore::known_entity::{Action, KnownEntity, UseState};
use crate::explore::navigator::{Goal, TrapPolicy};
use crate::motion::level::Level;
use crate::moving::scene::EXPLORE_CELL_SIZE;
use crate::route::journey::Journey;
use crate::route::planner::Planner;

/// How long a player goes on trying what it has tried when it learns nothing by that, in seconds.
const STUCK_TIMEOUT: f64 = 120.0;
/// How long it does so on a floor that is no more than the spot where it stays, in seconds.
const CONFINED_TIMEOUT: f64 = 30.0;
/// How far a player goes from a spot, in units, before it stays there no more: its width.
const STATIONARY_DISTANCE: f32 = 32.0;

/// What a player that has found nothing new for a while tries again.
#[derive(Clone, Debug, Default)]
pub(crate) struct Retries {
    /// Whether something has worked since the player last went back to what did not.
    has_news: bool,
    /// Since when the player tries again what it has tried, having learnt nothing since (NAV-6.7).
    stuck_since: Option<f64>,
    /// Where it has been since when, no further than its width from there.
    stationary_since: Option<(Vec3, f64)>,
    /// The entities that it tries again so, by their edicts.
    retrying: BTreeSet<EdictNumber>,
    /// Whether its search goes into what trapped it before, as nothing else is left. Whatever it
    /// learns may leave it something else (NAV-6.23).
    search_trap_policy: TrapPolicy,
    /// Whether it goes through that to a place that it is sent to. This holds until it begins
    /// again, so that what it learns on the way does not end the way.
    place_trap_policy: TrapPolicy,
}

impl Retries {
    /// The player is at `at` at `now`.
    pub(crate) fn note_position(&mut self, at: Vec3, now: f64) {
        let is_there = |(was, _): &(Vec3, f64)| (at - *was).length() < STATIONARY_DISTANCE;
        self.stationary_since = self.stationary_since.filter(is_there).or(Some((at, now)));
    }

    /// The player has found out that something works, or has something that it had not.
    pub(crate) const fn note_news(&mut self) {
        self.has_news = true;
        self.note_new_place();
    }

    /// The player has seen a place that it had not.
    pub(crate) const fn note_new_place(&mut self) {
        self.stuck_since = None;
        self.search_trap_policy = TrapPolicy::Avoid;
    }

    /// Whether the player goes into what trapped it before, as it goes to `goal` (NAV-6.23).
    pub(crate) const fn trap_policy(&self, goal: Goal) -> TrapPolicy {
        match goal {
            Goal::Exit | Goal::ExploreEverything => self.search_trap_policy,
            Goal::Place(_) | Goal::Explore => self.place_trap_policy,
        }
    }

    /// The player goes into what trapped it before from now on, as it goes to `goal`. One whose
    /// search does so goes through it to a foe too.
    pub(crate) const fn note_enters_traps(&mut self, goal: Goal) {
        // It has what lies there to try now, though it has stood still for long to fight a foe.
        self.stuck_since = None;
        self.stationary_since = None;
        self.place_trap_policy = TrapPolicy::Enter;
        match goal {
            Goal::Exit | Goal::ExploreEverything => self.search_trap_policy = TrapPolicy::Enter,
            Goal::Place(_) | Goal::Explore => {}
        }
    }

    /// The player has died: it is somewhere else, and does not go back to what it tried again where
    /// it was trapped, as it would be trapped once more.
    pub(crate) fn note_death(&mut self, known_entities: &mut KnownEntities) {
        self.stuck_since = None;
        self.search_trap_policy = TrapPolicy::Avoid;
        self.place_trap_policy = TrapPolicy::Avoid;
        self.stationary_since = None;
        for edict in std::mem::take(&mut self.retrying) {
            if let Some(entity) = known_entities.by_edict.get_mut(&edict) {
                entity.use_state = UseState::Tried;
            }
        }
    }

    /// Whether the player has something to try again that needs no route: what did nothing, now
    /// that something else has worked, or a teleporter that it has not gone into.
    pub(crate) fn has_retry(
        &self,
        known_entities: &KnownEntities,
        going: (Goal, TrapPolicy),
        planner: &Planner,
    ) -> bool {
        self.has_news
            || self
                .unentered_teleporter(known_entities, going, planner)
                .is_some()
    }

    /// Has the player go back to what did nothing when it tried it, once something else has worked
    /// since: a door may need the key that it has now (NAV-6.5). False when there is nothing.
    pub(crate) fn retry_failed_uses(
        &mut self,
        known_entities: &mut KnownEntities,
        journey: &mut Journey,
    ) -> bool {
        if !std::mem::take(&mut self.has_news) {
            return false;
        }
        self.retrying.clear();
        let mut any = journey.retry_given_up();
        for entity in known_entities.by_edict.values_mut() {
            let is_vain = entity.use_state == UseState::Tried && !entity.has_worked;
            if is_vain && !entity.has_moved && entity.action != Action::PickUp {
                entity.use_state = UseState::Retry;
                any = true;
            }
        }
        any
    }

    /// Has the player go into each such entity; false when there is none.
    pub(crate) fn retry_unentered_teleporters(
        &mut self,
        known_entities: &mut KnownEntities,
        going: (Goal, TrapPolicy),
        planner: &Planner,
    ) -> bool {
        let mut any = false;
        while let Some(edict) = self.unentered_teleporter(known_entities, going, planner) {
            any = true;
            self.retrying.insert(edict);
            if let Some(entity) = known_entities.by_edict.get_mut(&edict) {
                entity.use_state = UseState::Untried;
            }
        }
        any
    }

    /// An entity that a player on its way to `goal` knows to send it to a place, and that it has
    /// not gone into yet (NAV-6.7). One that leads into what trapped it before it leaves for last
    /// (NAV-6.23).
    fn unentered_teleporter(
        &self,
        known_entities: &KnownEntities,
        (goal, into): (Goal, TrapPolicy),
        planner: &Planner,
    ) -> Option<EdictNumber> {
        let goes_in = matches!(goal, Goal::Exit | Goal::ExploreEverything);
        let is_left = |(edict, entity): &(&EdictNumber, &KnownEntity)| {
            let is_known =
                entity.use_state == UseState::Tried && entity.has_worked && !entity.is_entered;
            entity.action == Action::Enter
                && is_known
                && !self.retrying.contains(edict)
                && (into == TrapPolicy::Enter || !entity.leads_into_a_trap(planner))
        };
        let mut entities = known_entities.by_edict.iter().filter(|_| goes_in);
        entities.find(is_left).map(|(&edict, _)| edict)
    }

    /// Has the player try once more what it has tried and can use now; false when there is nothing,
    /// or when it has done so for long and learnt nothing.
    pub(crate) fn retry_everything(
        &mut self,
        known_entities: &mut KnownEntities,
        level: &Level<'_>,
        journey: &mut Journey,
    ) -> bool {
        let now = level.world.time();
        if self.is_out_of_time(now) {
            // A move kept out of its routes for a time may yet lead on.
            return journey.has_temporarily_avoided(now);
        }
        let mut any = journey.retry_given_up();
        for (&edict, entity) in &mut known_entities.by_edict {
            let is_worth_it = !matches!(entity.action, Action::PickUp | Action::StandOn)
                && !entity.touch_points.is_empty();
            if entity.use_state != UseState::Tried || !is_worth_it || entity.has_moved {
                continue;
            }
            if entity.action.is_done(level, edict) {
                // A secret door that stands open cannot be shot until it has shut.
                any |= level.edicts().is_active(edict);
            } else {
                any = true;
                entity.use_state = UseState::Retry;
                self.retrying.insert(edict);
            }
        }
        any || journey.has_temporarily_avoided(now)
    }

    /// Whether the player has gone on for long with nothing left to do, and learnt nothing.
    pub(crate) fn is_out_of_time(&mut self, now: f64) -> bool {
        now - *self.stuck_since.get_or_insert(now) > STUCK_TIMEOUT
    }

    /// Whether the player has been in one spot for long, on a floor with these `points` that is no
    /// more than that spot: all that it can try is there (NAV-6.7).
    pub(crate) fn is_confined(&self, points: &[Vec3], now: f64) -> bool {
        self.stationary_since.is_some_and(|(at, since)| {
            let is_by = |&point: &Vec3| (point - at).length() < EXPLORE_CELL_SIZE;
            now - since > CONFINED_TIMEOUT && points.iter().all(is_by)
        })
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

    use crate::areas::PlaceId;
    use crate::reachability::{Landing, Reachability, TravelType};

    use super::*;

    /// A player that has tried a teleporter, the entity 7, which led somewhere when it
    /// `has_worked`.
    fn teleporter(has_worked: bool) -> (Retries, KnownEntities) {
        let mut entity = KnownEntity::new(Action::Enter, Bounds::at(Vec3::ZERO));
        (entity.use_state, entity.has_worked) = (UseState::Tried, has_worked);
        let known_entities = KnownEntities::seen([(EdictNumber::new(7), entity)]);
        (Retries::default(), known_entities)
    }

    // spec NAV-6.23: what a player learns ends its search in traps, and not its way through one to
    // a place, which only a new beginning does
    #[test]
    fn what_is_learnt_ends_only_the_search_in_traps() {
        let mut retries = Retries::default();
        let into = |retries: &Retries| {
            [Goal::Exit, Goal::Place(Vec3::ZERO)].map(|goal| retries.trap_policy(goal))
        };
        retries.note_enters_traps(Goal::Place(Vec3::ZERO));
        assert_eq!(into(&retries), [TrapPolicy::Avoid, TrapPolicy::Enter]);
        assert!(!retries.is_out_of_time(0.0) && retries.is_out_of_time(STUCK_TIMEOUT + 1.0));
        retries.note_enters_traps(Goal::Exit);
        assert!(
            !retries.is_out_of_time(STUCK_TIMEOUT + 1.0),
            "it has that to try now"
        );
        assert_eq!(into(&retries), [TrapPolicy::Enter; 2]);
        for learns in [Retries::note_news, Retries::note_new_place] {
            retries.note_enters_traps(Goal::Exit);
            learns(&mut retries);
            assert_eq!(into(&retries), [TrapPolicy::Avoid, TrapPolicy::Enter]);
        }
        retries.note_death(&mut KnownEntities::default());
        assert_eq!(into(&retries), [TrapPolicy::Avoid; 2]);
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
        retries.stationary_since = Some((Vec3::ZERO, 10.0));
        // spec NAV-6.23: it may have stood there to fight a foe
        retries.note_enters_traps(Goal::Exit);
        assert!(!retries.is_confined(&pocket, 40.5), "it has traps to try");
    }

    // spec NAV-6.7: a player goes once into a teleporter that it knows to lead somewhere, and only
    // when it looks for the way out or for all there is
    #[test]
    fn a_player_goes_once_into_a_teleporter_it_knows() {
        let planner = Planner::new([].into());
        let (mut retries, mut known_entities) = teleporter(true);
        assert!(!retries.retry_unentered_teleporters(
            &mut known_entities,
            (Goal::Explore, TrapPolicy::Avoid),
            &planner
        ));
        assert!(retries.retry_unentered_teleporters(
            &mut known_entities,
            (Goal::Exit, TrapPolicy::Avoid),
            &planner
        ));
        let entity = EdictNumber::new(7);
        assert_ne!(known_entities.by_edict[&entity].use_state, UseState::Tried);
        known_entities.by_edict.get_mut(&entity).unwrap().use_state = UseState::Tried;
        assert!(
            !retries.retry_unentered_teleporters(
                &mut known_entities,
                (Goal::Exit, TrapPolicy::Avoid),
                &planner
            ),
            "once"
        );
        let (mut retries, mut known_entities) = teleporter(false);
        assert!(
            !retries.retry_unentered_teleporters(
                &mut known_entities,
                (Goal::Exit, TrapPolicy::Avoid),
                &planner
            ),
            "leads nowhere"
        );
    }

    // spec NAV-6.7, NAV-6.23: a player leaves a teleporter for last that sends it to what trapped
    // it
    #[test]
    fn a_player_leaves_a_teleporter_into_a_trap_for_last() {
        let [hall, pit] = [0, 1].map(|n| PlaceId::numbered(n).unwrap());
        let mut planner = Planner::new([].into());
        let sent = |to| Reachability {
            from: hall,
            to,
            start: Vec3::ZERO,
            end: Vec3::ZERO,
            travel_type: TravelType::Walk,
            takeoff: 0.0,
            landing: Landing::Elsewhere,
        };
        // It has tried it once in vain, and then come to the pit.
        planner.reachabilities.add(sent(hall));
        planner.reachabilities.add(sent(pit));
        let (retries, known_entities) = teleporter(true);
        let has_any = |into, planner: &Planner| {
            retries.has_retry(&known_entities, (Goal::Exit, into), planner)
        };
        assert!(has_any(TrapPolicy::Avoid, &planner));
        planner.note_deadly_place(hall);
        assert!(
            has_any(TrapPolicy::Avoid, &planner),
            "it only stands in a trap"
        );
        planner.note_deadly_place(pit);
        assert!(!has_any(TrapPolicy::Avoid, &planner));
        assert!(has_any(TrapPolicy::Enter, &planner));
    }
}

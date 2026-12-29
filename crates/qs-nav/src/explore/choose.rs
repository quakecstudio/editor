// SPDX-License-Identifier: GPL-3.0-or-later

//! What a player goes to next (NAV-6.2). It is the first of these that the player knows a way to:
//!
//! 1. its goal: the exit, or the place that it was sent to;
//! 2. what has priority: a key that a door needs, a door that the player has the key of, and the
//!    top of an entity that the player has raised (NAV-6.14);
//! 3. what is new: a place that the player has not seen, or an entity that it has not tried;
//! 4. a place that the player has seen and not been to;
//! 5. an entity to try again, those used least first (NAV-6.15);
//! 6. where the player was when something opened that has shut since (NAV-6.13);
//! 7. a part of a floor where the player has not been (NAV-6.6).
//!
//! The player goes through 3 to 7 twice: first without what it has set out for lately, and then
//! with that (NAV-6.22). Before 6 it tries again what did nothing the first time, which needs no
//! route (NAV-6.5).
//!
//! The player goes through 1 to 4 once before all that, by ways that keep out of slime. It goes to
//! 1 and 2 through slime too, before it goes to 3 (NAV-4.17).
//! After all that it goes to look at a place that it has failed to come to (NAV-6.26). Once it has
//! tried everything again too, it goes to one that only lava leads on from (NAV-4.20).
//!
//! A new kind of thing to go to is a new method of [`Search`], at its place in this list.
//!
//! Implements NAV-4.17, NAV-4.20, NAV-4.24, NAV-4.27, NAV-4.28, NAV-6.2, NAV-6.14, NAV-6.15, NAV-6.22, NAV-6.26, NAV-6.33 and NAV-6.35.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use qs_sim::EdictNumber;
use qs_units::Vec3;

use crate::areas::water::Harm;
use crate::areas::{Location, PlaceId};
use crate::explore::Goal;
use crate::explore::activations::OPENING_WAIT;
use crate::explore::known_entity::{Action, KnownEntity, UseState};
use crate::explore::memory::Memory;
use crate::moving::rests::RestHistory;
use crate::moving::scene::Scene;
use crate::route::planner::visits::Visits;
use crate::route::planner::{Choice, Planner, Risk, Route};

/// What a search leaves out. Each leaves out all that is after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Exclude {
    /// What the player has set out for lately (NAV-6.22).
    AvoidedGoals,
    /// Places to look at that the player has failed to come to (NAV-6.26).
    FailedPlaces,
    /// Places to look at that only lava leads on from (NAV-4.20).
    DeadEnds,
    Nothing,
}

/// A search for what a player goes to next, from where it is.
///
/// All the searches of one choice look at the same places from the same spot. So they share them.
#[derive(Clone, Copy)]
struct Search<'a, 'v> {
    memory: &'a Memory,
    /// The places round the player for each risk that a search has taken.
    visits: &'a RefCell<BTreeMap<Risk, Visits<'v>>>,
    knows: &'v dyn Fn(PlaceId) -> bool,
    planner: &'v Planner,
    scene: &'a Scene<'v>,
    here: Location,
    goal: Goal,
    /// What the player is ready to go into on the way to its goal.
    goal_risk: Risk,
    /// What it is ready to go into on the way to all else.
    risk: Risk,
    exclude: Exclude,
}

impl Memory {
    /// The first move of the way to `goal`. When the player knows no way there, the first move of
    /// the way to what may show one (NAV-6.2).
    pub(crate) fn choose(
        &self,
        planner: &Planner,
        scene: &Scene<'_>,
        here: Location,
        goal: Goal,
    ) -> Choice {
        // A player that was sent to a place, or that only explores, stays where it can come back
        // from.
        let (dry, wet) = match goal {
            Goal::Exit | Goal::ExploreEverything => (Risk::NoReturn, Risk::Slime),
            Goal::Place(_) | Goal::Explore => (Risk::Return, Risk::Return),
        };
        let knows = |place| self.seen.has_seen(place);
        let visits = RefCell::default();
        let search = Search {
            memory: self,
            visits: &visits,
            knows: &knows,
            planner,
            scene,
            here,
            goal,
            goal_risk: Risk::Slime,
            risk: wet,
            exclude: Exclude::FailedPlaces,
        };
        let with_failed_places = Search {
            exclude: Exclude::DeadEnds,
            ..search
        };
        let with_dead_ends = Search {
            exclude: Exclude::Nothing,
            ..search
        };
        let has_tried_everything = self.retries.has_run_out_of_time(scene.world.time());
        let without_avoided = Search {
            exclude: Exclude::AvoidedGoals,
            ..search
        };
        let keeps_dry = Search {
            goal_risk: Risk::NoReturn,
            risk: dry,
            ..without_avoided
        };
        let choice = keeps_dry
            .goal_route()
            .or_else(|| search.goal_route())
            .or_else(|| keeps_dry.priority_entity())
            .or_else(|| search.priority_entity())
            .or_else(|| keeps_dry.nearest_unknown())
            .or_else(|| keeps_dry.nearest_unvisited())
            .or_else(|| search.on_through_liquid())
            .or_else(|| keeps_dry.way_out_of_liquid())
            .or_else(|| search.way_out_of_liquid())
            .or_else(|| search.unseen_in_liquid())
            .or_else(|| without_avoided.exploration_choice())
            .or_else(|| search.exploration_choice())
            .or_else(|| with_failed_places.exploration_choice())
            .or_else(|| {
                has_tried_everything
                    .then(|| with_dead_ends.exploration_choice())
                    .flatten()
            })
            .unwrap_or(Choice::NoRoute);
        if search.waits_before_liquid(choice) {
            Choice::Wait
        } else {
            choice
        }
    }

    /// The entity that the player at `at` uses next, of those that it can use from the place
    /// `here`. These come first, in order:
    ///
    /// 1. an exit;
    /// 2. an entity with priority;
    /// 3. a new one;
    /// 4. the one used least;
    /// 5. the nearest.
    pub(crate) fn best_entity_at(
        &self,
        here: PlaceId,
        at: Vec3,
        goal: Goal,
    ) -> Option<(EdictNumber, &KnownEntity)> {
        let known_entities = &self.entities;
        let far = |entity: &KnownEntity| {
            let from = entity.use_points(known_entities.weapon_range).get(&here);
            from.map_or(f32::INFINITY, |&from| (from - at).length())
        };
        known_entities
            .by_edict
            .iter()
            .filter(|(_, entity)| {
                known_entities.is_wanted(entity, goal)
                    && entity
                        .use_points(known_entities.weapon_range)
                        .contains_key(&here)
            })
            .min_by(|(_, a), (_, b)| {
                let rank = |entity: &KnownEntity| {
                    let turn = if entity.is_new() { 0 } else { entity.use_count };
                    (
                        entity.action != Action::Exit,
                        !known_entities.has_priority(entity),
                        !entity.is_new(),
                        turn,
                    )
                };
                rank(a).cmp(&rank(b)).then(far(a).total_cmp(&far(b)))
            })
            .map(|(&edict, entity)| (edict, entity))
    }

    /// Whether a player with the goal `goal` runs over the parts of floors where it has not been,
    /// once nothing else is left (NAV-6.6). A player that was sent to a place does not while
    /// something that has set off may open a way.
    pub(crate) fn explores_floors(&self, goal: Goal, now: f64) -> bool {
        match goal {
            _ if self.activations.return_point().is_some() => true,
            Goal::Exit | Goal::ExploreEverything => true,
            Goal::Place(_) => !self.activations.any_started_since(now - OPENING_WAIT),
            Goal::Explore => false,
        }
    }

    /// The places on top of entities that the player has raised by what it used (NAV-6.14). Left
    /// out are an entity's first rest, and places where the player has stood already.
    fn raised_platforms(&self, scene: &Scene<'_>) -> BTreeSet<PlaceId> {
        let now = scene.world.time();
        let rests = scene.entities.rests.iter();
        rests
            .filter(|rest| {
                let is_first_rest = scene.entities.initial_origin(rest.entity) == Some(rest.origin);
                rest.history == RestHistory::Returned
                    && !is_first_rest
                    && self.activations.was_activated_by_player(rest.entity, now)
            })
            .flat_map(|rest| rest.places().map(|(place, _)| place))
            .filter(|&place| !self.seen.has_visited(place))
            .collect()
    }
}

impl Search<'_, '_> {
    /// 1. The goal itself.
    fn goal_route(&self) -> Option<Choice> {
        let ends = match self.goal {
            Goal::Exit => self.memory.entities.places_to_use(|entity| {
                entity.action == Action::Exit && entity.use_state != UseState::Tried
            }),
            Goal::Place(to) => self.scene.place_at_any_rest(to).into_iter().collect(),
            Goal::Explore | Goal::ExploreEverything => BTreeSet::new(),
        };
        let is_end = |there: Location| {
            let is_kept_off = match self.goal {
                Goal::Place(to) => self.planner.is_run_avoided(self.scene, there, to),
                Goal::Exit | Goal::Explore | Goal::ExploreEverything => false,
            };
            ends.contains(&there.place) && !is_kept_off
        };
        if is_end(self.here) {
            return Some(Choice::Arrived);
        }
        if ends.is_empty() {
            return None;
        }
        self.priority_route_to(self.goal_risk, is_end)
    }

    /// 2. What has priority over all else that the player looks for (NAV-6.14).
    fn priority_entity(&self) -> Option<Choice> {
        let known_entities = &self.memory.entities;
        let mut first = known_entities.places_to_use(|entity| {
            known_entities.is_wanted(entity, self.goal) && known_entities.has_priority(entity)
        });
        // A key in a pit that the player was trapped in waits until the rest is tried (NAV-6.35).
        first.retain(|&place| !self.planner.leads_into_a_trap(self.here.place, place));
        if first.contains(&self.here.place) {
            return Some(Choice::Arrived);
        }
        let mut raised = self.memory.raised_platforms(self.scene);
        raised.retain(|&place| !self.is_last_resort(place));
        if first.is_empty() && raised.is_empty() {
            return None;
        }
        self.priority_route_to(self.risk, |there| {
            first.contains(&there.place) || raised.contains(&there.place)
        })
    }

    /// 3 to 7. What may show the way to the goal. [`Choice::NoRoute`] when the player has something
    /// to try again that needs no route. `None` when nothing is left.
    fn exploration_choice(&self) -> Option<Choice> {
        let choice = self
            .nearest_unknown()
            .or_else(|| self.nearest_unvisited())
            .or_else(|| self.entity_to_retry().map(Choice::to_seen));
        if choice.is_some() {
            return choice;
        }
        let memory = self.memory;
        if memory.retries.has_retry(&memory.entities, self.goal) {
            return Some(Choice::NoRoute);
        }
        if !memory.explores_floors(self.goal, self.now()) {
            return None;
        }
        self.unexplained_start_point()
            .or_else(|| self.unexplored_floor())
            .map(Choice::to_seen)
    }

    /// 3. The nearest place that the player has not seen, or entity that it has not tried.
    fn nearest_unknown(&self) -> Option<Choice> {
        let known_entities = &self.memory.entities;
        let is_new =
            |entity: &KnownEntity| known_entities.is_wanted(entity, self.goal) && entity.is_new();
        if known_entities
            .places_to_use(is_new)
            .contains(&self.here.place)
        {
            return Some(Choice::Arrived);
        }
        let new =
            known_entities.places_to_use(|entity| is_new(entity) && !self.is_excluded(entity));
        self.route_to(|place| {
            new.contains(&place)
                || (!self.memory.seen.has_seen(place) && !self.is_last_resort(place))
        })
    }

    /// 4. A place of the world that the player has seen and not been to.
    fn nearest_unvisited(&self) -> Option<Choice> {
        if !matches!(self.goal, Goal::Exit | Goal::ExploreEverything) {
            return None;
        }
        let seen = &self.memory.seen;
        self.route_to(|place| {
            seen.has_unexplored_points(place)
                && !seen.has_visited(place)
                && self.scene.entities.entity_of(place).is_none()
                && !self.is_last_resort(place)
        })
        .map(Choice::to_seen)
    }

    /// 5. An entity to try again. The one used least comes first, however near another is
    ///    (NAV-6.15).
    fn entity_to_retry(&self) -> Option<Choice> {
        let known_entities = &self.memory.entities;
        let is_again = |entity: &KnownEntity| {
            known_entities.is_wanted(entity, self.goal) && !self.is_excluded(entity)
        };
        let again = known_entities
            .by_edict
            .values()
            .filter(|entity| is_again(entity));
        let turns: BTreeSet<u32> = again.map(|entity| entity.use_count).collect();
        turns.into_iter().find_map(|uses| {
            let turn =
                known_entities.places_to_use(|entity| is_again(entity) && entity.use_count == uses);
            if turn.contains(&self.here.place) {
                return Some(Choice::Arrived);
            }
            self.route_to(|place| turn.contains(&place))
        })
    }

    /// 6. Where the player was when something opened that has shut since and is in its way
    ///    (NAV-6.13).
    fn unexplained_start_point(&self) -> Option<Choice> {
        let (back, _) = self.memory.activations.return_point()?;
        if back == self.here.place {
            return Some(Choice::Arrived);
        }
        self.route_to(|place| place == back)
    }

    /// 7. A part of a floor where the player has not been, on its own floor first (NAV-6.6).
    fn unexplored_floor(&self) -> Option<Choice> {
        let seen = &self.memory.seen;
        if seen.has_unexplored_points(self.here.place) {
            return Some(Choice::Arrived);
        }
        self.route_to(|place| seen.has_unexplored_points(place) && !self.is_last_resort(place))
    }

    fn now(&self) -> f64 {
        self.scene.world.time()
    }

    /// Whether this search leaves `entity` out, because the player has set out for it lately.
    fn is_excluded(&self, entity: &KnownEntity) -> bool {
        let avoids = |place| self.planner.goals.avoids(place, self.now());
        self.exclude == Exclude::AvoidedGoals
            && entity.is_avoided(self.memory.entities.weapon_range, avoids)
    }

    /// Whether this search leaves out `place`, where the player would only look about. The player has
    /// failed to come there, or only lava leads on from there.
    fn is_last_resort(&self, place: PlaceId) -> bool {
        (self.exclude <= Exclude::FailedPlaces && self.planner.avoided.has_given_up_on(place))
            || (self.exclude <= Exclude::DeadEnds
                && self.planner.is_dead_end(self.scene, self.here.place, place))
    }

    /// Whether the player is in slime or in lava.
    fn is_in_harm(&self) -> bool {
        self.scene.harm(self.here.place) != Harm::None
    }

    /// Whether the player goes to look at `place` from where it is. One that is in slime or lava
    /// goes only to what is dry, and to the place that it went in for (NAV-4.24).
    fn may_look_at(&self, place: PlaceId) -> bool {
        !self.is_in_harm()
            || self.scene.harm(place) == Harm::None
            || self.planner.goals.place() == Some(place)
    }

    /// Whether the player stands still rather than follow `choice` (NAV-4.28). The choice would take
    /// it from dry ground into slime or lava only to look about, while something that set off a
    /// short time ago may open a dry way.
    fn waits_before_liquid(&self, choice: Choice) -> bool {
        let Choice::Follow(route) = choice else {
            return false;
        };
        let to = self.planner.reachabilities.get(route.first);
        let now = self.now();
        route.goal_place.is_some()
            && !self.is_in_harm()
            && to.is_some_and(|reach| self.scene.harm(reach.to) != Harm::None)
            && self
                .memory
                .activations
                .any_started_once_since(now - OPENING_WAIT)
            && !self.memory.retries.has_run_out_of_time(now)
    }

    /// The way on to the place that the player went into the slime or the lava for (NAV-4.24). It may lead
    /// by a lift that stands in there.
    fn on_through_liquid(&self) -> Option<Choice> {
        let place = self.planner.goals.place()?;
        if !self.is_in_harm() || self.memory.seen.has_visited(place) {
            return None;
        }
        self.route_to(|there| there == place)
    }

    /// The quickest way out of the slime or the lava that the player is in (NAV-4.24). The player
    /// still goes for the place that it went in for. So the time that it has for that runs on
    /// (NAV-6.22), and it does not go in again and again.
    fn way_out_of_liquid(&self) -> Option<Choice> {
        if !self.is_in_harm() {
            return None;
        }
        let route = self.route(self.risk, |there| {
            self.scene.harm(there.place) == Harm::None
        })?;
        Some(Choice::Follow(Route {
            goal_place: self.planner.goals.place(),
            ..route
        }))
    }

    /// The way to the nearest place that the player has not seen, for one that is in slime or in lava
    /// and knows no way out (NAV-4.27). What it sees from there may be the way out.
    fn unseen_in_liquid(&self) -> Option<Choice> {
        if !self.is_in_harm() {
            return None;
        }
        let seen = &self.memory.seen;
        self.route(self.risk, |there| {
            !seen.has_seen(there.place) && !self.is_last_resort(there.place)
        })
        .map(Choice::Follow)
    }

    /// The route to a place for which `is_wanted` is true, and that this search does not leave out.
    fn route_to(&self, is_wanted: impl Fn(PlaceId) -> bool) -> Option<Choice> {
        let is_goal = |there: Location| {
            is_wanted(there.place)
                && self.may_look_at(there.place)
                && (self.exclude != Exclude::AvoidedGoals
                    || !self.planner.goals.avoids(there.place, self.now()))
        };
        self.route(self.risk, is_goal).map(Choice::Follow)
    }

    /// The route to a place for which `is_wanted` is true. It has priority, so it is not a goal that
    /// the player keeps (NAV-6.33).
    fn priority_route_to(
        &self,
        risk: Risk,
        is_wanted: impl Fn(Location) -> bool,
    ) -> Option<Choice> {
        self.route(risk, is_wanted)
            .map(|route| Choice::Follow(route.without_goal_place()))
    }

    /// The cheapest route to a place for which `is_goal` is true.
    fn route(&self, risk: Risk, is_goal: impl Fn(Location) -> bool) -> Option<Route> {
        let mut by_risk = self.visits.borrow_mut();
        let visits = by_risk.entry(risk).or_insert_with(|| {
            let target = self.planner.target;
            self.planner
                .visits(self.scene, self.here, risk, target, self.knows)
        });
        self.planner.route_by(visits, is_goal)
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a missing entry is a failed test"
    )]

    use std::collections::BTreeMap;

    use qs_units::Bounds;

    use super::*;
    use crate::explore::known_entities::KnownEntities;

    // spec NAV-6.15: of the entities to use from one place the player takes what is new first, then
    // what it has used least, though what it has used more often is nearer
    #[test]
    fn entities_to_use_again_take_turns() {
        let here = PlaceId::numbered(0).unwrap();
        let used = |tried, uses, far| {
            let mut entity = KnownEntity::new(Action::Push, Bounds::at(Vec3::ZERO));
            (entity.use_state, entity.use_count) = (tried, uses);
            entity.touch_points = BTreeMap::from([(here, Vec3::new(far, 0.0, 0.0))]);
            entity
        };
        let [near, further, new] = [1, 2, 3].map(EdictNumber::new);
        let mut memory = Memory::default();
        memory.entities = KnownEntities::seen([
            (near, used(UseState::Retry, 2, 10.0)),
            (further, used(UseState::Retry, 1, 20.0)),
            (new, used(UseState::Untried, 3, 30.0)),
        ]);
        let mut next = || {
            let (edict, _) = memory.best_entity_at(here, Vec3::ZERO, Goal::Exit).unwrap();
            memory.entities.note_use_started(edict);
            memory.entities.by_edict.get_mut(&edict).unwrap().use_state = UseState::Retry;
            edict
        };
        assert_eq!([next(), next(), next()], [new, further, near]);
    }
}

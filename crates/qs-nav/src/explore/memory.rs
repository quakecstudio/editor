// SPDX-License-Identifier: GPL-3.0-or-later

//! All that a player knows of a level (NAV-6.1). Each part of that has its own module. This module
//! has what changes several parts at once.
//!
//! Implements NAV-6.1.

use std::collections::BTreeSet;

use qs_sim::EdictNumber;
use qs_units::Vec3;

use crate::areas::PlaceId;
use crate::explore::Goal;
use crate::explore::activations::Activations;
use crate::explore::explored::{ExploredPlaces, SightLine};
use crate::explore::known_entities::KnownEntities;
use crate::explore::retries::Retries;
use crate::motion::level::Level;
use crate::motion::player::Player;
use crate::moving::rests::MovingEntities;
use crate::route::journey::{Journey, LOOK_INTERVAL};
use crate::route::planner::Planner;

/// What a player knows of a level.
#[derive(Clone, Debug, Default)]
pub(crate) struct Memory {
    pub(crate) seen: ExploredPlaces,
    pub(crate) entities: KnownEntities,
    pub(crate) activations: Activations,
    pub(crate) retries: Retries,
    /// The places that the player could still get to when it gave up (NAV-6.12).
    trapped_in: BTreeSet<PlaceId>,
    /// When the player next looks round.
    next_look_time: f64,
}

impl Memory {
    /// Notes that the player has died (NAV-6.12). It still knows the level, but has lost its items.
    /// It goes last to the places that it was trapped in (NAV-6.35).
    pub(crate) fn note_death(&mut self, planner: &mut Planner) {
        planner.note_trapped_in(&self.trapped_in);
        self.entities.note_death(&self.trapped_in);
        self.retries.note_death(&mut self.entities);
        self.activations.note_death();
    }

    /// Notes that the level has begun again, which has undone what the player did in it (NAV-6.36).
    pub(crate) fn note_restart(&mut self) {
        self.entities
            .use_again(&self.activations.openers(), &self.trapped_in);
    }

    /// Notes that the player has given up, and could still get to `places`.
    pub(crate) fn note_trapped_in(&mut self, places: impl IntoIterator<Item = PlaceId>) {
        self.trapped_in.extend(places);
    }

    /// Notes that the player has been at `at`, or could not get there.
    pub(crate) fn note_visited(&mut self, at: Vec3) {
        self.activations.note_visited(at);
        self.seen.note_visited(at);
    }

    /// Notes which entities set off by what the player did (NAV-6.13).
    pub(crate) fn note_activations(
        &mut self,
        level: &Level<'_>,
        journey: &mut Journey,
        me: &Player,
    ) {
        self.activations
            .note(level, journey, me, &mut self.entities);
    }

    /// Has the player look round in its next frame, without waiting for the time to.
    pub(crate) const fn look_now(&mut self) {
        self.next_look_time = 0.0;
    }

    /// Has the player try again what did nothing before, or go into a teleporter that it has not
    /// gone into. False when there is neither (NAV-6.5, NAV-6.7).
    pub(crate) fn retry_after_news(&mut self, journey: &mut Journey, goal: Goal) -> bool {
        self.retries.retry_failed_uses(&mut self.entities, journey)
            || self
                .retries
                .retry_unentered_teleporters(&mut self.entities, goal)
    }

    /// Has the player try everything once more, or go all over the water that it has only swum
    /// past. False when there is neither (NAV-6.6, NAV-6.7).
    pub(crate) fn retry_everything(&mut self, level: &Level<'_>, journey: &mut Journey) -> bool {
        if self
            .retries
            .retry_everything(&mut self.entities, level, journey)
        {
            return true;
        }
        let has_water = self.seen.explore_water();
        if has_water {
            self.retries.note_new_place();
        }
        has_water
    }

    /// The point of `here` that the player goes to next: where it goes back to set something off,
    /// or else the nearest part where it has not been.
    pub(crate) fn unexplored_point_on(&self, here: PlaceId, at: Vec3) -> Option<Vec3> {
        let back = self
            .activations
            .return_point()
            .filter(|&(place, _)| place == here);
        back.map(|(_, back)| back)
            .or_else(|| self.seen.nearest_unexplored_point(here, at))
    }

    /// Looks round from where the player is (NAV-6.1). Gives the places from which it may use the
    /// entities that it sees for the first time.
    pub(crate) fn look(
        &mut self,
        level: &Level<'_>,
        entities: &MovingEntities,
        me: &Player,
    ) -> Vec<PlaceId> {
        let scene = level.scene(entities);
        let now = level.world.time();
        self.entities.note_ridden(me.platform);
        self.retries.note_position(me.position, now);
        if let Some(here) = scene
            .place_at(me.position)
            .filter(|_| me.on_ground || me.is_swimming)
        {
            if self.seen.note_seen(&scene, here) {
                self.retries.note_new_place();
            }
            self.seen.note_visited_place(here);
            self.note_visited(me.position);
        }
        if now < self.next_look_time {
            return Vec::new();
        }
        self.next_look_time = now + LOOK_INTERVAL;
        if me.is_swimming {
            self.seen
                .note_water_passed(level.map.areas.waters_round(me.position));
        }
        let items = level.edicts().items(EdictNumber::new(level.id.edict()));
        if self.entities.note_items(items, me.position) {
            self.retries.note_news();
        }
        let Some((eye, _)) = level.world.player_view(level.id) else {
            return Vec::new();
        };
        let known: BTreeSet<EdictNumber> = self.entities.by_edict.keys().copied().collect();
        let mut looking = SightLine {
            // A sight line needs a game that it may change, so it gets a copy.
            world: level.world.copy_to_try(),
            progs: level.progs,
            origin: eye,
        };
        if self.seen.look_at_places(level, entities, &mut looking) {
            self.retries.note_new_place();
        }
        for body in level.world.bodies(level.progs) {
            self.entities
                .note_seen(&body, &scene, me.position, &mut looking);
        }
        self.seen.exclude_exit_points(&self.entities, &me.motion);
        if self
            .entities
            .note_points_on_rests(level, entities, self.seen.places())
        {
            self.retries.note_news();
        }
        let known_entities = self.entities.by_edict.iter();
        let new = known_entities.filter(|(edict, _)| !known.contains(edict));
        new.flat_map(|(_, entity)| {
            entity
                .use_points(self.entities.weapon_range)
                .keys()
                .copied()
        })
        .collect()
    }
}

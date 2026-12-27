// SPDX-License-Identifier: GPL-3.0-or-later

//! All that a player knows of a level (NAV-6.1). Each part of it has a module of its own; this one
//! has what changes several of them at once.
//!
//! Implements NAV-6.1.

use std::collections::BTreeSet;

use qs_sim::EdictNumber;
use qs_units::Vec3;

use crate::areas::PlaceId;
use crate::explore::activations::Activations;
use crate::explore::explored::{ExploredPlaces, SightLine};
use crate::explore::known_entities::KnownEntities;
use crate::explore::navigator::Goal;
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
    /// The places that it could still go to where it had no way on (NAV-6.12).
    trapped_in: BTreeSet<PlaceId>,
    /// When it looks about next.
    next_look_time: f64,
}

impl Memory {
    /// The player has died: it knows the level as before, and has lost its items (NAV-6.12). Its
    /// `planner` leaves the places that it was trapped in for last (NAV-6.23).
    pub(crate) fn note_death(&mut self, planner: &mut Planner) {
        planner.note_trapped_in(&self.trapped_in);
        self.entities.note_death(&self.trapped_in);
        self.retries.note_death(&mut self.entities);
    }

    /// The player has no way on, and could still go to `places`.
    pub(crate) fn note_trapped_in(&mut self, places: impl IntoIterator<Item = PlaceId>) {
        self.trapped_in.extend(places);
    }

    /// The player has been at `at`, or has tried to come there.
    pub(crate) fn note_visited(&mut self, at: Vec3) {
        self.activations.note_visited(at);
        self.seen.note_visited(at);
    }

    /// Notes what moves by what the player did (NAV-6.13).
    pub(crate) fn note_activations(
        &mut self,
        level: &Level<'_>,
        journey: &mut Journey,
        me: &Player,
    ) {
        self.activations
            .note(level, journey, me, &mut self.entities);
    }

    /// Has the player look about at its next step, and not when it is time to.
    pub(crate) const fn look_now(&mut self) {
        self.next_look_time = 0.0;
    }

    /// Whether the player takes up again what did nothing, or goes into a teleporter that it has
    /// not gone into; false when there is neither (NAV-6.5, NAV-6.7).
    pub(crate) fn retry_after_news(&mut self, journey: &mut Journey, goal: Goal) -> bool {
        self.retries.retry_failed_uses(&mut self.entities, journey)
            || self
                .retries
                .retry_unentered_teleporters(&mut self.entities, goal)
    }

    /// Whether the player tries once more all that it has tried, or goes over the water that it has
    /// only swum by; false when nothing of either is left (NAV-6.6, NAV-6.7).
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

    /// The point of `here` that the player at `at` goes back to, or the nearest where it has not
    /// been.
    pub(crate) fn unexplored_point_on(&self, here: PlaceId, at: Vec3) -> Option<Vec3> {
        let back = self
            .activations
            .return_point()
            .filter(|&(place, _)| place == here);
        back.map(|(_, back)| back)
            .or_else(|| self.seen.nearest_unexplored_point(here, at))
    }

    /// Looks about from where the player is (NAV-6.1). It has the places that it may use what it
    /// sees for the first time from.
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
            // A line is cast through a game that may change, though this does not.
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
        self.entities
            .note_points_on_rests(level, entities, self.seen.places());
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

// SPDX-License-Identifier: GPL-3.0-or-later

//! All that a player knows of a level (NAV-6.1). Each part of it has a module of its own; this one
//! has what changes several of them at once.
//!
//! Implements NAV-6.1.

use std::collections::BTreeSet;

use qs_sim::EdictNumber;
use qs_units::Vec3;

use crate::areas::PlaceId;
use crate::explore::causes::Causes;
use crate::explore::navigator::{Goal, IntoTraps};
use crate::explore::retries::Retries;
use crate::explore::seen::{Eye, Seen};
use crate::explore::usables::Usables;
use crate::motion::level::Level;
use crate::motion::player::Player;
use crate::moving::rests::MovingThings;
use crate::route::journey::{Journey, LOOKS};

/// What a player knows of a level.
#[derive(Clone, Debug, Default)]
pub(crate) struct Memory {
    pub(crate) seen: Seen,
    pub(crate) usables: Usables,
    pub(crate) causes: Causes,
    pub(crate) retries: Retries,
    /// When it looks about next.
    looks: f64,
}

impl Memory {
    /// The player has died: it knows the level as before, and has lost its items (NAV-6.12). It was
    /// `trapped_in` those places.
    pub(crate) fn note_death(&mut self, trapped_in: &BTreeSet<PlaceId>) {
        self.usables.note_death(trapped_in);
        self.retries.note_death(&mut self.usables);
    }

    /// The player leaves off what it was trying again.
    pub(crate) fn leave_off(&mut self) {
        self.retries.note_death(&mut self.usables);
    }

    /// The player has been at `at`, or has tried to come there.
    pub(crate) fn note_been(&mut self, at: Vec3) {
        self.causes.note_been(at);
        self.seen.note_been(at);
    }

    /// Notes what moves by what the player did (NAV-6.13).
    pub(crate) fn note_causes(&mut self, level: &Level<'_>, journey: &mut Journey, me: &Player) {
        self.causes.note(level, journey, me, &mut self.usables);
    }

    /// Has the player look about at its next step, and not when it is time to.
    pub(crate) const fn look_now(&mut self) {
        self.looks = 0.0;
    }

    /// Whether the player takes up again what did nothing, or goes into a teleporter that it has
    /// not gone into; false when there is neither (NAV-6.5, NAV-6.7).
    pub(crate) fn take_up_some(
        &mut self,
        journey: &mut Journey,
        (goal, into): (Goal, IntoTraps),
    ) -> bool {
        self.retries.take_up_vain(&mut self.usables, journey)
            || self
                .retries
                .take_up_unentered(&mut self.usables, (goal, into), &journey.planner)
    }

    /// Whether the player tries once more all that it has tried, or goes over the water that it has
    /// only swum by; false when nothing of either is left (NAV-6.6, NAV-6.7).
    pub(crate) fn take_up_all(&mut self, level: &Level<'_>, journey: &mut Journey) -> bool {
        if self.retries.take_up_all(&mut self.usables, level, journey) {
            return true;
        }
        let has_water = self.seen.take_up_water();
        if has_water {
            self.retries.note_new_place();
        }
        has_water
    }

    /// The point of `here` that the player at `at` goes back to, or the nearest where it has not
    /// been.
    pub(crate) fn left_on(&self, here: PlaceId, at: Vec3) -> Option<Vec3> {
        let back = self.causes.back_to().filter(|&(place, _)| place == here);
        back.map(|(_, back)| back)
            .or_else(|| self.seen.nearest_left(here, at))
    }

    /// Looks about from where the player is (NAV-6.1). It has the places that it may use what it
    /// sees for the first time from.
    pub(crate) fn look(
        &mut self,
        level: &Level<'_>,
        things: &MovingThings,
        me: &Player,
    ) -> Vec<PlaceId> {
        let scene = level.scene(things);
        let now = level.world.time();
        self.usables.note_ridden(me.carried_by);
        self.retries.note_at(me.at, now);
        if let Some(here) = scene.place_at(me.at).filter(|_| me.on_ground || me.swims) {
            if self.seen.note_seen(&scene, here) {
                self.retries.note_new_place();
            }
            self.seen.note_entered(here);
            self.note_been(me.at);
        }
        if now < self.looks {
            return Vec::new();
        }
        self.looks = now + LOOKS;
        if me.swims {
            self.seen.note_swum_by(level.map.areas.waters_round(me.at));
        }
        let items = level.edicts().items(EdictNumber::new(level.id.edict()));
        if self.usables.note_items(items, me.at) {
            self.retries.note_news();
        }
        let Some((eye, _)) = level.world.player_view(level.id) else {
            return Vec::new();
        };
        let known: BTreeSet<EdictNumber> = self.usables.by_edict.keys().copied().collect();
        let mut looking = Eye {
            // A line is cast through a game that may change, though this does not.
            world: level.world.copy_to_try(),
            progs: level.progs,
            eye,
        };
        if self.seen.look_at_places(level, things, &mut looking) {
            self.retries.note_new_place();
        }
        for body in level.world.bodies(level.progs) {
            self.usables.look_at(&body, &scene, me.at, &mut looking);
        }
        self.seen.keep_off_exits(&self.usables, &me.motion);
        self.usables
            .note_places_on(level, things, self.seen.places());
        let usables = self.usables.by_edict.iter();
        let new = usables.filter(|(edict, _)| !known.contains(edict));
        new.flat_map(|(_, thing)| thing.from(self.usables.reach).keys().copied())
            .collect()
    }
}

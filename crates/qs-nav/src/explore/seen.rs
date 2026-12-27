// SPDX-License-Identifier: GPL-3.0-or-later

//! The places that a player has seen and been to, and the parts of the floors where it has not been
//! (NAV-6.1, NAV-6.6).
//!
//! Implements NAV-6.1 and NAV-6.6.

use std::collections::{BTreeMap, BTreeSet};

use qc_progs::Progs;
use qs_sim::{EdictNumber, Motion, World};
use qs_units::Vec3;

use crate::areas::PlaceId;
use crate::explore::usable::Use;
use crate::explore::usables::Usables;
use crate::motion::attempt::RUN;
use crate::motion::level::Level;
use crate::moving::ground::TOUCHES;
use crate::moving::rests::MovingThings;
use crate::moving::scene::{SQUARE, Scene};

/// The most places a look is cast at.
const CASTS: usize = 256;
/// How far a player sees a place, in units.
const SIGHT: f32 = 2048.0;

/// The places of a level as a player knows them.
#[derive(Clone, Debug, Default)]
pub(crate) struct Seen {
    places: BTreeSet<PlaceId>,
    /// Those of them that it has stood or swum at.
    entered: BTreeSet<PlaceId>,
    /// The squares of the level that it has been in.
    been: BTreeSet<[i32; 3]>,
    /// The points to go to on each place that it has seen to have been all over it, those left.
    left: BTreeMap<PlaceId, Vec<Vec3>>,
    /// Those of the water that it has only swum by (NAV-6.6).
    swum_by: BTreeMap<PlaceId, Vec<Vec3>>,
    /// The places of the water that it goes over after all, or has.
    swum_last: BTreeSet<PlaceId>,
    /// Where among the level's places the next look begins.
    next: usize,
}

impl Seen {
    /// The places that the player has seen.
    pub(crate) const fn places(&self) -> &BTreeSet<PlaceId> {
        &self.places
    }

    /// Whether the player has seen `place`.
    pub(crate) fn has(&self, place: PlaceId) -> bool {
        self.places.contains(&place)
    }

    /// Whether the player has stood or swum at `place`.
    pub(crate) fn has_entered(&self, place: PlaceId) -> bool {
        self.entered.contains(&place)
    }

    /// Whether part of `place` is left where the player has not been.
    pub(crate) fn is_left(&self, place: PlaceId) -> bool {
        self.left.contains_key(&place)
    }

    /// How many squares of the level the player has been in.
    pub(crate) fn squares(&self) -> usize {
        self.been.len()
    }

    /// The player stands or swims at `place`.
    pub(crate) fn note_entered(&mut self, place: PlaceId) {
        self.entered.insert(place);
    }

    /// The player swims by the places `round` it: it has been there, and goes over all of each only
    /// when nothing else is left (NAV-6.6).
    pub(crate) fn note_swum_by(&mut self, round: impl IntoIterator<Item = PlaceId>) {
        for place in round {
            if self.places.contains(&place) && !self.swum_last.contains(&place) {
                self.entered.insert(place);
                self.swum_by.extend(self.left.remove_entry(&place));
            }
        }
    }

    /// The player has seen `place`; false when it had before.
    pub(crate) fn note_seen(&mut self, scene: &Scene<'_>, place: PlaceId) -> bool {
        let is_new = self.places.insert(place);
        if is_new {
            let mut points = scene.points_over(place);
            points.retain(|&point| !self.been.contains(&square(point)));
            if !points.is_empty() {
                self.left.insert(place, points);
            }
        }
        is_new
    }

    /// Looks at the next of the places that the player has not seen; false when it sees none of
    /// them.
    pub(crate) fn look_at_places(
        &mut self,
        level: &Level<'_>,
        things: &MovingThings,
        looking: &mut Eye<'_>,
    ) -> bool {
        let scene = level.scene(things);
        let count = things.end(&level.map.areas);
        let mut casts = 0..CASTS;
        let mut any = false;
        for _ in 0..count {
            let n = self.next;
            self.next = n.saturating_add(1);
            if self.next >= count {
                self.next = 0;
            }
            let Some(place) = PlaceId::numbered(n).filter(|place| !self.places.contains(place))
            else {
                continue;
            };
            let Some(at) = scene
                .middle_of(place)
                .filter(|&at| (at - looking.eye).length() < SIGHT)
            else {
                continue;
            };
            if looking.sees(at, None) {
                any |= self.note_seen(&scene, place);
            }
            if casts.next().is_none() {
                break;
            }
        }
        any
    }

    /// Leaves out the points where the player would touch an exit that it knows, or slide on into
    /// one, as it goes there only to leave (NAV-6.6).
    pub(crate) fn keep_off_exits(&mut self, usables: &Usables, motion: &Motion) {
        let across = TOUCHES + motion.slide(motion.run_speed(RUN));
        let things = usables.by_edict.values();
        for exit in things.filter(|thing| thing.what == Use::Exit) {
            self.left.retain(|_, points| {
                points.retain(|&point| !exit.is_at(point, across));
                !points.is_empty()
            });
        }
    }

    /// The player has been at `at`, or has tried to come there.
    pub(crate) fn note_been(&mut self, at: Vec3) {
        let here = square(at);
        if self.been.insert(here) {
            self.left.retain(|_, points| {
                points.retain(|&point| square(point) != here);
                !points.is_empty()
            });
        }
    }

    /// The point of `here` nearest to `at` in a square where the player has not been.
    pub(crate) fn nearest_left(&self, here: PlaceId, at: Vec3) -> Option<Vec3> {
        let far = |point: &Vec3| (*point - at).length();
        let points = self.left.get(&here)?.iter().copied();
        points.min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// Has the player go over the water that it has only swum by; false when it has none left.
    pub(crate) fn take_up_water(&mut self) -> bool {
        self.swum_by.retain(|_, points| {
            points.retain(|&point| !self.been.contains(&square(point)));
            !points.is_empty()
        });
        if self.swum_by.is_empty() {
            return false;
        }
        self.swum_last.extend(self.swum_by.keys());
        self.left.append(&mut self.swum_by);
        true
    }
}

/// The square of the level that `point` is in.
fn square(point: Vec3) -> [i32; 3] {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a map's coordinates are far inside i32's range"
    )]
    point.get().map(|part| (part / SQUARE).floor() as i32)
}

/// A look about from a player's eye.
pub(crate) struct Eye<'a> {
    pub(crate) world: World,
    pub(crate) progs: &'a Progs<'a>,
    pub(crate) eye: Vec3,
}

impl Eye<'_> {
    /// Whether nothing but `edict` is between the eye and `at`.
    pub(crate) fn sees(&mut self, at: Vec3, edict: Option<EdictNumber>) -> bool {
        self.world
            .sight_line(self.progs, self.eye, at)
            .is_ok_and(|hit| hit.point.is_none() || (edict.is_some() && hit.edict == edict))
    }
}

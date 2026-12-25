// SPDX-License-Identifier: GPL-3.0-or-later

//! The level with some of the things that move in it, each where it stopped (NAV-5.3): where a
//! player fits, what it comes down on, and the moves out over an edge (NAV-2.3).
//!
//! Implements NAV-2.3 and NAV-5.3.

use std::collections::BTreeMap;

use qs_sim::{JUMP_SPEED, Motion, STEP_HEIGHT};
use qs_units::{Bounds, DVec3, Vec3};

use crate::areas::{Areas, EDGE, PlaceId, STANDS_OVER, Shape};
use crate::floor::Edge;
use crate::leaps::Landings;
use crate::moves::{BACK, JUMP_RISE, Lands, Move, Proposed, Travel};
use crate::stops::Stop;

/// How far out over an edge a move goes, in the order tried.
pub(crate) const OUT: [f64; 4] = [2.0, 8.0, 16.0, 24.0];
/// How much further in a jump ends when the floor that it goes to goes on there.
const FURTHER: f64 = 8.0;
/// How far below the height it was sought at a floor is taken for the one by an edge.
const BY_EDGE: f32 = 60.0;
/// How far down a player may fall: the height of a map.
const FALL: f32 = 8192.0;
/// How far over a player that swims beside a thing it may still climb out on to that: what a rim of
/// the world may be over one at the surface (NAV-2.6).
const OUT_OF_WATER: f32 = 64.0;
/// How far over a floor a point is, to be in the area over it.
pub(crate) const OVER: f32 = 0.05;
/// How far apart, in units, the heights are that the room over a jump is looked for at.
const ROOM_STEP: f32 = 8.0;
/// How far across from a thing the floors lie that moves lead on to it from: a running jump's
/// length.
pub(crate) const NEAR: f64 = 300.0;
/// How far across from a thing a floor has a corner that may have an edge as near as that.
const FAR: f64 = 1500.0;
/// How far before its edge, in units, a player jumps off a thing that may be on its way out from
/// under it: as far as a running jump goes with a player's box still on the edge at each end.
const EARLY: f32 = 224.0;
/// How far to the side of a thing's box a player's origin is as it touches it, and a little more.
pub(crate) const TOUCHES: f32 = 20.0;
/// How far under and over a thing's box that origin is as the player touches it.
pub(crate) const UNDER: f32 = 32.0;
pub(crate) const OVER_BOX: f32 = 24.0;
/// How far apart the points round a thing that a player may touch it from are.
const APART: f32 = 12.0;
/// How far apart they are for a thing that those find no point to press from: a button 36 wide that
/// is flush with a wall leaves 4 units.
const APART_CLOSE: f32 = 4.0;
/// The most of those points along one side, and of the close ones: as far along it.
const POINTS: u16 = 24;
const POINTS_CLOSE: u16 = 72;

/// How close the points round a thing are looked for.
#[derive(Clone, Copy, Debug)]
struct Apart {
    units: f32,
    most: u16,
}

impl Apart {
    const WIDE: Self = Self {
        units: APART,
        most: POINTS,
    };
    const CLOSE: Self = Self {
        units: APART_CLOSE,
        most: POINTS_CLOSE,
    };

    /// The points from `low` on, and `high`.
    fn along(self, low: f32, high: f32) -> impl Iterator<Item = f32> {
        (0..=self.most)
            .map(move |n| low + f32::from(n) * self.units)
            .take_while(move |&at| at < high)
            .chain([high])
    }
}

/// The level with some things in it that move, each at a rest (NAV-5.3): where a player fits and
/// what it comes down on.
#[derive(Clone, Debug)]
pub(crate) struct Ground<'a> {
    pub(crate) areas: &'a Areas,
    stops: Vec<(&'a Stop, &'a Shape)>,
}

impl<'a> Ground<'a> {
    /// Where a player falling from `over` to a floor at `height` first swims.
    fn wet_above(&self, over: Vec3, height: f32) -> Option<Vec3> {
        let mut at = over;
        while at.z() > height {
            if self.areas.swims(at) {
                return Some(at);
            }
            at = at.with_z(at.z() - STEP_HEIGHT);
        }
        None
    }

    /// Where a player on `floor` stands, `back` from the point of its edge (NAV-2.2).
    pub(crate) fn stands_by(
        &self,
        floor: PlaceId,
        edge: &Edge,
        back: f64,
        way: DVec3,
    ) -> Option<Vec3> {
        let point = (edge.at - way * back).to_f32();
        // The floor may rise from its edge, and the opening over it may be hardly higher than a
        // player.
        let height = [STEP_HEIGHT / 2.0, 1.0]
            .iter()
            .find_map(|up| self.floor_under(point.with_z(point.z() + up), BY_EDGE))?;
        let start = point.with_z(height + OVER);
        (self.place_at(start) == Some(floor)).then_some(start)
    }

    /// How high a player that jumps from `at` goes at most, under the ceiling there (NAV-2.4).
    pub(crate) fn room_over(&self, at: DVec3, motion: &Motion) -> f64 {
        let peak = JUMP_SPEED * JUMP_SPEED / (2.0 * motion.gravity.max(1.0));
        let stands = at.to_f32().with_z(at.to_f32().z() + OVER);
        let heights = std::iter::successors(Some(0.0_f32), |up| Some(up + ROOM_STEP));
        let mut free = heights
            .take_while(|&up| up < peak)
            .take_while(|&up| self.fits(stands.with_z(stands.z() + up)));
        let last = free.by_ref().last().unwrap_or(0.0);
        let is_clear = self.fits(stands.with_z(stands.z() + peak)) && last + ROOM_STEP >= peak;
        f64::from(if is_clear { peak } else { last })
    }

    /// Proposes the step, the jump or the fall out over `edge` (NAV-2.3).
    pub(crate) fn step_out(&self, floor: PlaceId, edge: &Edge, found: &mut Proposed) {
        let Some(start) = BACK
            .iter()
            .find_map(|&back| self.stands_by(floor, edge, back, edge.out))
        else {
            return;
        };
        for out in OUT {
            let point = (edge.at + edge.out * out).to_f32();
            // As high as it stands, up a step or up a jump: the lowest at which the player fits.
            let Some(over) = [1.0, STEP_HEIGHT, JUMP_RISE]
                .map(|up| point.with_z(point.z() + up))
                .into_iter()
                .find(|&over| self.fits(over))
            else {
                continue;
            };
            let Some(height) = self.floor_under(over, FALL) else {
                continue;
            };
            // One that falls into a liquid swims where it comes to it.
            let wet = self.wet_above(over, height);
            let end = wet.unwrap_or_else(|| over.with_z(height + OVER));
            let Some(to) = self.place_at(end).filter(|&to| to != floor) else {
                continue;
            };
            // On the very edge of a ledge a player that has struck its side slips off again.
            let further = end + (edge.out * FURTHER).to_f32();
            let jumps = Travel::over_edge(end.z() - start.z()) == Some(Travel::Jump);
            let goes_on = wet.is_none() && jumps && self.place_at(further) == Some(to);
            let end = if goes_on { further } else { end };
            let over = [(floor, to, start, end), (to, floor, end, start)];
            for (from, to, start, end) in over {
                if let Some(travel) = Travel::over_edge(end.z() - start.z()) {
                    found.add(Move {
                        from,
                        to,
                        travel,
                        start,
                        end,
                        edge: 0.0,
                        lands: Lands::AtEnd,
                    });
                }
                // Nobody steps back out of a liquid as onto a floor (NAV-2.6).
                if self.areas.swims(end) {
                    if self.areas.floor(floor).is_none() && start.z() - end.z() <= OUT_OF_WATER {
                        found.add(Move {
                            from: to,
                            to: floor,
                            travel: Travel::ClimbOut,
                            start: end,
                            end: start,
                            edge: 0.0,
                            lands: Lands::AtEnd,
                        });
                    }
                    break;
                }
            }
        }
    }

    /// The level `areas` with `rests` in it.
    pub(crate) fn new(areas: &'a Areas, stops: Vec<&'a Stop>) -> Self {
        let stops = stops
            .into_iter()
            .filter_map(|stop| Some((stop, areas.model(stop.model)?)))
            .collect();
        Self { areas, stops }
    }

    /// Whether a player whose origin is at `point` fits there.
    pub(crate) fn fits(&self, point: Vec3) -> bool {
        self.areas.at(point).is_some()
            && !self
                .stops
                .iter()
                .any(|(stop, shape)| self.areas.is_in(shape, stop.origin, point))
    }

    /// The highest thing at most `most` under `point` that a player falling from there stops on.
    fn thing_under(&self, point: Vec3, most: f32) -> Option<(f32, &'a Stop)> {
        self.stops
            .iter()
            .filter_map(|(stop, shape)| {
                let top = self.areas.top_under(shape, stop.origin, point, most)?;
                Some((top, *stop))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// The height at which a player falling from `point` stops, `None` when that is more than
    /// `most` below or it does not fit there.
    pub(crate) fn floor_under(&self, point: Vec3, most: f32) -> Option<f32> {
        if !self.fits(point) {
            return None;
        }
        let world = self.areas.floor_under(point, most);
        let thing = self.thing_under(point, most).map(|(top, _)| top);
        match (world, thing) {
            (Some(world), Some(thing)) => Some(world.max(thing)),
            (world, thing) => world.or(thing),
        }
    }

    /// The place that a player whose origin is at `point` is at, as [`Areas::place_at`] has it for
    /// the world alone.
    pub(crate) fn place_at(&self, point: Vec3) -> Option<PlaceId> {
        let world = || self.areas.place_at(point);
        let under = self.thing_under(point, STANDS_OVER);
        let Some((top, stop)) = under.filter(|_| !self.areas.swims(point)) else {
            return world();
        };
        let lower = self.areas.floor_under(point, STANDS_OVER);
        if lower.is_some_and(|floor| floor > top) {
            return world();
        }
        let at = DVec3::from(point.with_z(top));
        stop.places()
            .map(|(id, floor)| (floor.off(at), id))
            .filter(|&(off, _)| off <= EDGE)
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .map(|(_, id)| id)
    }

    /// Proposes the moves from `rest` to the world, out over the edges of its floors.
    pub(crate) fn leaves(&self, stop: &Stop, motion: &Motion, found: &mut Proposed) {
        for (id, floor) in stop.places() {
            for edge in self.areas.edges_of(floor) {
                self.step_out(id, &edge, found);
                self.areas.landings().leaps(self, id, &edge, motion, found);
            }
        }
    }

    /// Proposes the moves between the world and `rest`, out over the edges of its floors and of the
    /// world's floors near it.
    pub(crate) fn moves_by(&self, stop: &Stop, motion: &Motion, found: &mut Proposed) {
        self.leaves(stop, motion, found);
        let tops = Landings::of(self.areas, stop.places());
        let mut near = Proposed::default();
        for (id, floor) in self.areas.named_floors() {
            if !floor.corners.iter().any(|&corner| stop.is_by(corner, FAR)) {
                continue;
            }
            for edge in floor.edges() {
                if stop.is_by(edge.at, NEAR) {
                    self.step_out(id, &edge, &mut near);
                    tops.leaps(self, id, &edge, motion, &mut near);
                }
            }
        }
        let is_onto = |mv: &Move| stop.places().any(|(id, _)| id == mv.to || id == mv.from);
        for mv in near.into_moves().into_iter().filter(is_onto) {
            found.add(mv);
        }
    }

    /// Proposes, for each walk off `rest` straight on to another floor, a jump that begins well
    /// before the edge, as the thing may be on its way out from under the player by then
    /// (NAV-5.11).
    pub(crate) fn jumps_off(&self, stop: &Stop, walks: &[Move], found: &mut Proposed) {
        for walk in walks.iter().filter(|mv| mv.travel == Travel::Walk) {
            let (way, _) = (walk.end - walk.start).with_z(0.0).normalize();
            let start = walk.start - way * EARLY;
            let is_on = |at: PlaceId| stop.places().any(|(place, _)| place == at);
            if is_on(walk.from) && !is_on(walk.to) && self.place_at(start) == Some(walk.from) {
                found.add(Move {
                    travel: Travel::Leap,
                    start,
                    ..*walk
                });
            }
        }
    }

    /// Proposes the moves from each of `one` and `two` to the other.
    pub(crate) fn moves_between(
        &self,
        one: &Stop,
        two: &Stop,
        motion: &Motion,
        found: &mut Proposed,
    ) {
        let mut near = Proposed::default();
        for (from, to) in [(one, two), (two, one)] {
            let tops = Landings::of(self.areas, to.places());
            for (id, floor) in from.places() {
                for edge in self
                    .areas
                    .edges_of(floor)
                    .iter()
                    .filter(|edge| to.is_by(edge.at, NEAR))
                {
                    self.step_out(id, edge, &mut near);
                    tops.leaps(self, id, edge, motion, &mut near);
                }
            }
        }
        let is_thing = |id: PlaceId| {
            let mut places = one.places().chain(two.places());
            places.any(|(place, _)| place == id)
        };
        for mv in near.into_moves() {
            if is_thing(mv.from) && is_thing(mv.to) {
                found.add(mv);
            }
        }
    }

    /// The places from which a player touches a thing in `bounds`, its origin up to `under` below
    /// that, with the point in each that is nearest to its middle (NAV-6.3).
    pub(crate) fn touched_from(&self, bounds: Bounds, under: f32) -> BTreeMap<PlaceId, Vec3> {
        self.points_round(bounds, under, Apart::WIDE, |_| true)
    }

    /// The same for a thing that is pressed: from where the thing stops the player and not the
    /// world, when any place has such a point. The close points are for the places that the wide
    /// ones find none in (NAV-6.4).
    pub(crate) fn pressed_from(&self, bounds: Bounds, under: f32) -> BTreeMap<PlaceId, Vec3> {
        let is_open = |at: Vec3| self.areas.is_open_into(bounds, at);
        let mut found = self.points_round(bounds, under, Apart::CLOSE, is_open);
        found.extend(self.points_round(bounds, under, Apart::WIDE, is_open));
        if found.is_empty() {
            return self.touched_from(bounds, under);
        }
        found
    }

    /// The points round a thing in `bounds` that a player touches it from and that are `wanted`,
    /// in each place the nearest to its middle.
    fn points_round(
        &self,
        bounds: Bounds,
        under: f32,
        apart: Apart,
        wanted: impl Fn(Vec3) -> bool,
    ) -> BTreeMap<PlaceId, Vec3> {
        let low = bounds.mins() - Vec3::new(TOUCHES, TOUCHES, under);
        let high = bounds.maxs() + Vec3::new(TOUCHES, TOUCHES, OVER_BOX);
        let middle = bounds.mins().midpoint(bounds.maxs());
        // From straight before it, as by its corner a player may miss it.
        let across = |at: Vec3| (at - middle).with_z(0.0).length();
        let heights: Vec<f32> = Apart::WIDE.along(low.z(), high.z()).collect();
        let mut found = BTreeMap::new();
        for x in apart.along(low.x(), high.x()) {
            for y in apart.along(low.y(), high.y()) {
                // From each height, the highest first, as a thing may have more than one floor
                // beside it, and a passage may be low. From all those down to a floor the player
                // falls on to that floor.
                let mut floor = f32::INFINITY;
                for &z in heights.iter().rev() {
                    let over = Vec3::new(x, y, z);
                    if z >= floor || !self.fits(over) {
                        continue;
                    }
                    let Some(height) = self.floor_under(over, z - low.z()) else {
                        break;
                    };
                    floor = height;
                    let at = over.with_z(height);
                    if !wanted(at) {
                        continue;
                    }
                    let Some(place) = self.place_at(at.with_z(height + OVER)) else {
                        continue;
                    };
                    let best = found.entry(place).or_insert(at);
                    if across(at) < across(*best) {
                        *best = at;
                    }
                }
            }
        }
        found
    }
}

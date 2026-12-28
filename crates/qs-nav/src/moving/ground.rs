// SPDX-License-Identifier: GPL-3.0-or-later

//! The level with some of the entities that move in it, each where it stopped (NAV-5.3): where a
//! player fits, what it comes down on, and where it touches an entity from.
//!
//! Implements NAV-5.3.

use std::collections::BTreeMap;

use qs_units::{Bounds, DVec3, Vec3};

use crate::areas::water::Harm;
use crate::areas::{ABOVE_FLOOR, Areas, BrushModel, EDGE_TOLERANCE, FLOOR_DEPTH, PlaceId};
use crate::moving::rests::Rest;

/// How far to the side of an entity's box a player's origin is as it touches it, and a little more.
pub(crate) const TOUCH_MARGIN: f32 = 20.0;
/// How far under and over an entity's box that origin is as the player touches it.
pub(crate) const TOUCH_BELOW: f32 = 32.0;
pub(crate) const TOUCH_ABOVE: f32 = 24.0;
/// How far apart the points round an entity that a player may touch it from are.
const POINT_SPACING: f32 = 12.0;
/// How far apart they are for an entity that is pressed: a button 36 wide that is flush with a wall
/// leaves 4 units.
const CLOSE_POINT_SPACING: f32 = 4.0;
/// The most of those points along one side, and of the close ones: as far along it.
const MAX_POINTS: u16 = 24;
const MAX_CLOSE_POINTS: u16 = 72;

/// How close the points round an entity are looked for.
#[derive(Clone, Copy, Debug)]
struct PointSpacing {
    spacing: f32,
    max_points: u16,
}

impl PointSpacing {
    const WIDE: Self = Self {
        spacing: POINT_SPACING,
        max_points: MAX_POINTS,
    };
    const CLOSE: Self = Self {
        spacing: CLOSE_POINT_SPACING,
        max_points: MAX_CLOSE_POINTS,
    };

    /// The points from `low` on, and `high`.
    fn along(self, low: f32, high: f32) -> impl Iterator<Item = f32> {
        (0..=self.max_points)
            .map(move |n| low + f32::from(n) * self.spacing)
            .take_while(move |&at| at < high)
            .chain([high])
    }
}

/// The level with some entities in it that move, each at a rest (NAV-5.3): where a player fits and
/// what it comes down on.
#[derive(Clone, Debug)]
pub(crate) struct Ground<'a> {
    pub(crate) areas: &'a Areas,
    rests: Vec<(&'a Rest, &'a BrushModel)>,
}

impl<'a> Ground<'a> {
    /// The level `areas` with `rests` in it.
    pub(crate) fn new(areas: &'a Areas, rests: Vec<&'a Rest>) -> Self {
        let rests = rests
            .into_iter()
            .filter_map(|rest| Some((rest, areas.model(rest.model)?)))
            .collect();
        Self { areas, rests }
    }

    /// Whether a player whose origin is at `point` fits there.
    pub(crate) fn fits(&self, point: Vec3) -> bool {
        self.areas.at(point).is_some()
            && !self
                .rests
                .iter()
                .any(|(rest, shape)| self.areas.is_in(shape, rest.origin, point))
    }

    /// The highest entity at most `most` under `point` that a player falling from there stops on.
    fn entity_under(&self, point: Vec3, most: f32) -> Option<(f32, &'a Rest)> {
        self.rests
            .iter()
            .filter_map(|(rest, shape)| {
                let top = self
                    .areas
                    .model_floor_under(shape, rest.origin, point, most)?;
                Some((top, *rest))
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
        let entity = self.entity_under(point, most).map(|(top, _)| top);
        match (world, entity) {
            (Some(world), Some(entity)) => Some(world.max(entity)),
            (world, entity) => world.or(entity),
        }
    }

    /// Whether a player that goes from `from` to `at`, which is in the open, has no floor within
    /// `most` under it there. Lava is a drop however shallow it is, but for one that is in lava
    /// already (NAV-2.7).
    pub(crate) fn is_over_a_drop(&self, from: Vec3, at: Vec3, most: f32) -> bool {
        let kills = |at| self.areas.harm_at(at) == Harm::Kills;
        self.areas.at(at).is_some()
            && self
                .floor_under(at, most)
                .is_none_or(|floor| kills(at.with_z(floor)) && !kills(from))
    }

    /// The place that a player whose origin is at `point` is at, as [`Areas::place_at`] has it for
    /// the world alone.
    pub(crate) fn place_at(&self, point: Vec3) -> Option<PlaceId> {
        let world = || self.areas.place_at(point);
        let under = self.entity_under(point, FLOOR_DEPTH);
        let Some((top, rest)) = under.filter(|_| !self.areas.swims(point)) else {
            return world();
        };
        let lower = self.areas.floor_under(point, FLOOR_DEPTH);
        if lower.is_some_and(|floor| floor > top) {
            return world();
        }
        let at = DVec3::from(point.with_z(top));
        rest.places()
            .map(|(id, floor)| (floor.distance_outside(at), id))
            .filter(|&(off, _)| off <= EDGE_TOLERANCE)
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .map(|(_, id)| id)
    }

    /// The places from which a player touches an entity in `bounds`, its origin up to `under` below
    /// that, with the point in each that is nearest to its middle (NAV-6.3).
    pub(crate) fn touch_points(&self, bounds: Bounds, under: f32) -> BTreeMap<PlaceId, Vec3> {
        self.points_around(bounds, under, PointSpacing::WIDE, |_| true)
    }

    /// The same for an entity that is pressed: from where the entity stops the player and not the
    /// world, when any place has such a point (NAV-6.4).
    pub(crate) fn push_points(&self, bounds: Bounds, under: f32) -> BTreeMap<PlaceId, Vec3> {
        let is_open = |at: Vec3| self.areas.is_open_into(bounds, at);
        let found = self.points_around(bounds, under, PointSpacing::CLOSE, is_open);
        if found.is_empty() {
            return self.touch_points(bounds, under);
        }
        found
    }

    /// The points round an entity in `bounds` that a player touches it from and that are `wanted`,
    /// in each place the nearest to its middle.
    fn points_around(
        &self,
        bounds: Bounds,
        under: f32,
        apart: PointSpacing,
        wanted: impl Fn(Vec3) -> bool,
    ) -> BTreeMap<PlaceId, Vec3> {
        let low = bounds.mins() - Vec3::new(TOUCH_MARGIN, TOUCH_MARGIN, under);
        let high = bounds.maxs() + Vec3::new(TOUCH_MARGIN, TOUCH_MARGIN, TOUCH_ABOVE);
        let middle = bounds.mins().midpoint(bounds.maxs());
        // From straight before it, as by its corner a player may miss it.
        let across = |at: Vec3| (at - middle).with_z(0.0).length();
        let heights: Vec<f32> = PointSpacing::WIDE.along(low.z(), high.z()).collect();
        let mut found = BTreeMap::new();
        for x in apart.along(low.x(), high.x()) {
            for y in apart.along(low.y(), high.y()) {
                // From each height, the highest first, as an entity may have more than one floor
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
                    let Some(place) = self.place_at(at.with_z(height + ABOVE_FLOOR)) else {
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

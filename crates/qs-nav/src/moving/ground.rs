// SPDX-License-Identifier: GPL-3.0-or-later

//! The world with some moving entities added to it, each at one of its rests (NAV-5.3). It answers
//! where a player fits, where a player lands, and from where a player touches an entity.
//!
//! Implements NAV-5.3.

use std::collections::BTreeMap;

use qs_units::{Bounds, DVec3, Vec3};

use crate::areas::water::Harm;
use crate::areas::{ABOVE_FLOOR, Areas, BrushModel, EDGE_TOLERANCE, FLOOR_DEPTH, PlaceId};
use crate::moving::rests::Rest;

/// A player that touches an entity has its origin at most this far to the side of the entity's box.
pub(crate) const TOUCH_MARGIN: f32 = 20.0;
/// A player that touches an entity has its origin at most this far under the entity's box, or over
/// it.
pub(crate) const TOUCH_BELOW: f32 = 32.0;
pub(crate) const TOUCH_ABOVE: f32 = 24.0;
/// How far apart the points round an entity are, from which a player may touch it.
const POINT_SPACING: f32 = 12.0;
/// How far apart the points are round an entity that the player presses. A button 36 units wide
/// that is flush with a wall leaves only 4 units.
const CLOSE_POINT_SPACING: f32 = 4.0;
/// The most points along one side of an entity, first at the wide spacing and then at the close
/// one. Both reach as far.
const MAX_POINTS: u16 = 24;
const MAX_CLOSE_POINTS: u16 = 72;

/// How close together the points round an entity are.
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

    /// The points from `low` to `high`, `high` always among them.
    fn along(self, low: f32, high: f32) -> impl Iterator<Item = f32> {
        (0..=self.max_points)
            .map(move |n| low + f32::from(n) * self.spacing)
            .take_while(move |&at| at < high)
            .chain([high])
    }
}

/// The world with some moving entities added to it, each at one of its rests (NAV-5.3).
#[derive(Clone, Debug)]
pub(crate) struct Ground<'a> {
    pub(crate) areas: &'a Areas,
    rests: Vec<(&'a Rest, &'a BrushModel)>,
}

impl<'a> Ground<'a> {
    /// The world of `areas` with the entities of `rests` added.
    pub(crate) fn new(areas: &'a Areas, rests: Vec<&'a Rest>) -> Self {
        let rests = rests
            .into_iter()
            .filter_map(|rest| Some((rest, areas.model(rest.model)?)))
            .collect();
        Self { areas, rests }
    }

    /// Whether a player whose origin is at `point` is in the open.
    pub(crate) fn fits(&self, point: Vec3) -> bool {
        self.areas.at(point).is_some()
            && !self
                .rests
                .iter()
                .any(|(rest, shape)| self.areas.is_in(shape, rest.origin, point))
    }

    /// The highest entity that a player falling from `point` lands on within `most`, with the
    /// height.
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

    /// The height at which a player that falls from `point` stops. `None` when the player does not
    /// fit at `point`, or falls more than `most`.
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

    /// Whether a player that goes from `from` to `at` has no floor under it within `most`. It does
    /// not come to a point in the world or in an entity, so there is no drop there. Lava counts as no floor, unless the player is in lava already (NAV-2.7).
    pub(crate) fn is_over_a_drop(&self, from: Vec3, at: Vec3, most: f32) -> bool {
        let kills = |at| self.areas.harm_at(at) == Harm::Kills;
        self.fits(at)
            && self
                .floor_under(at, most)
                .is_none_or(|floor| kills(at.with_z(floor)) && !kills(from))
    }

    /// The place of a player whose origin is at `point`. This is [`Areas::place_at`] with the
    /// entities added.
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

    /// The places from which a player touches an entity in `bounds`. Each has the point that is
    /// nearest to the entity's middle (NAV-6.3). The player's origin may be up to `under` below the
    /// entity's box.
    pub(crate) fn touch_points(&self, bounds: Bounds, under: f32) -> BTreeMap<PlaceId, Vec3> {
        self.points_around(bounds, under, PointSpacing::WIDE, |_| true)
    }

    /// The places from which a player presses an entity in `bounds`: those where the entity, and
    /// not the world, stops the player. When there is no such place, these are the
    /// [`Ground::touch_points`] (NAV-6.4).
    pub(crate) fn push_points(&self, bounds: Bounds, under: f32) -> BTreeMap<PlaceId, Vec3> {
        let is_open = |at: Vec3| self.areas.is_open_into(bounds, at);
        let found = self.points_around(bounds, under, PointSpacing::CLOSE, is_open);
        if found.is_empty() {
            return self.touch_points(bounds, under);
        }
        found
    }

    /// The places from which a player touches an entity in `bounds`, each with the nearest point to
    /// the entity's middle for which `wanted` is true.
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
        // The nearest to the middle is straight before the entity. At a corner the player may miss
        // it.
        let across = |at: Vec3| (at - middle).with_z(0.0).length();
        let heights: Vec<f32> = PointSpacing::WIDE.along(low.z(), high.z()).collect();
        let mut found = BTreeMap::new();
        for x in apart.along(low.x(), high.x()) {
            for y in apart.along(low.y(), high.y()) {
                // An entity may have more than one floor beside it, and a passage may be low. So
                // every height is tried, the highest first. All heights down to the next floor lead
                // to that same floor, so they are passed over.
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

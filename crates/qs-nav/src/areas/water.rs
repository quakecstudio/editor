// SPDX-License-Identifier: GPL-3.0-or-later

//! The places in a level's liquids (NAV-1.8). The hull a player moves in does not say where the
//! liquids are, so the world's drawn hull is used for that. In a liquid a player is at a point, not
//! on a floor.
//!
//! Implements NAV-1.8.

use std::collections::HashMap;

use qs_bsp::{Bsp, Node, Plane};
use qs_units::Vec3;

use crate::areas::{Areas, CONTENTS_SOLID, NavError, PlaceId};

/// The contents of a liquid leaf: `CONTENTS_LAVA`, `CONTENTS_SLIME` and `CONTENTS_WATER`.
const LIQUIDS: core::ops::RangeInclusive<i32> = CONTENTS_LAVA..=-3;
const CONTENTS_LAVA: i32 = -5;
const CONTENTS_SLIME: i32 = -4;
/// A liquid is cut into cubes with sides of this many units. Each cube has a place.
const WATER_CUBE_SIZE: f32 = 48.0;
/// From a cube to the next along each axis.
const AXIS_STEPS: [Vec3; 3] = [
    Vec3::new(WATER_CUBE_SIZE, 0.0, 0.0),
    Vec3::new(0.0, WATER_CUBE_SIZE, 0.0),
    Vec3::new(0.0, 0.0, WATER_CUBE_SIZE),
];
/// A cube's place is one of a few points round its middle. These are how far they are from the
/// middle along x and y.
const POINT_OFFSETS: [f32; 3] = [0.0, -16.0, 16.0];
/// How far they are along z. These are closer together, because in a shallow pool a player swims
/// only in a thin layer.
const POINT_HEIGHTS: [f32; 7] = [0.0, -8.0, 8.0, -16.0, 16.0, -23.0, 23.0];
/// Where a player's feet and middle are, from the origin. The player swims when a liquid is 1 over
/// the feet and at the middle (PHYS-8.4).
const FEET: f32 = -23.0;
const MIDDLE: f32 = 4.0;
/// How far apart the points are that are looked at along a swim.
pub(crate) const LIQUID_SAMPLE_STEP: f32 = 4.0;
/// A map with more places in its liquids than this is refused.
const MAX_WATER_PLACES: usize = 200_000;

/// What a liquid does to a player that stands or swims in it (NAV-4.7).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Harm {
    /// The player is in water or in no liquid.
    #[default]
    None,
    /// The player is in slime, which hurts.
    Hurts,
    /// The player is in lava, which soon kills.
    Kills,
}

/// The liquids of a level: the drawn hull that says where they are, and the places in them.
#[derive(Clone, Debug, Default)]
pub(crate) struct Water {
    planes: Vec<Plane>,
    nodes: Vec<Node>,
    contents: Vec<i32>,
    head: i32,
    points: Vec<Vec3>,
    points_by_cube: HashMap<[i32; 3], Vec<usize>>,
}

impl Water {
    /// The drawn hull of `bsp`, with no places found yet.
    pub(crate) fn without_places(bsp: &Bsp<'_>) -> Self {
        Self {
            planes: bsp.planes.clone(),
            nodes: bsp.nodes.clone(),
            contents: bsp.leafs.iter().map(|leaf| leaf.contents).collect(),
            head: bsp.models.first().map_or(-1, |world| world.headnode[0]),
            points: Vec::new(),
            points_by_cube: HashMap::new(),
        }
    }

    /// The contents of the drawn hull at `point`. Solid when the hull is damaged.
    fn contents_at(&self, point: Vec3) -> i32 {
        let mut num = self.head;
        for _ in 0..=self.nodes.len() {
            let Ok(node) = usize::try_from(num) else {
                let leaf = usize::try_from(num.saturating_add(1).unsigned_abs()).ok();
                return leaf
                    .and_then(|leaf| self.contents.get(leaf).copied())
                    .unwrap_or(CONTENTS_SOLID);
            };
            let Some((node, plane)) = self
                .nodes
                .get(node)
                .and_then(|node| Some((node, self.planes.get(node.planenum)?)))
            else {
                break;
            };
            let [front, back] = node.children;
            num = if plane.distance(point.get()) < 0.0 {
                back
            } else {
                front
            };
        }
        CONTENTS_SOLID
    }

    fn is_wet(&self, point: Vec3) -> bool {
        LIQUIDS.contains(&self.contents_at(point))
    }

    /// The places in the cube of `point` and the cubes round it, each with its index among the
    /// points of water.
    pub(crate) fn near(&self, point: Vec3) -> impl Iterator<Item = (usize, Vec3)> {
        round(cube(point))
            .filter_map(|cube| self.points_by_cube.get(&cube))
            .flatten()
            .filter_map(|&n| Some((n, *self.points.get(n)?)))
    }

    /// Makes `point` a place of the cube that it is in.
    fn add(&mut self, point: Vec3) -> Result<(), NavError> {
        let n = self.points.len();
        if n >= MAX_WATER_PLACES {
            return Err(NavError::TooLarge);
        }
        self.points.push(point);
        self.points_by_cube.entry(cube(point)).or_default().push(n);
        Ok(())
    }
}

/// The cube that `point` is in.
fn cube(point: Vec3) -> [i32; 3] {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a map's coordinates are far inside i32's range"
    )]
    point
        .get()
        .map(|part| (part / WATER_CUBE_SIZE).floor() as i32)
}

/// The middle of `cube`.
fn middle_of(cube: [i32; 3]) -> Vec3 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a map's cubes are far inside what a float counts"
    )]
    let middle = cube.map(|part| (part as f32).mul_add(WATER_CUBE_SIZE, WATER_CUBE_SIZE / 2.0));
    Vec3::from_array(middle)
}

/// The cube itself and the 26 cubes round it.
fn round(cube: [i32; 3]) -> impl Iterator<Item = [i32; 3]> {
    let [x, y, z] = cube;
    (-1..=1).flat_map(move |east| {
        (-1..=1).flat_map(move |north| {
            (-1..=1).map(move |up| {
                [
                    x.saturating_add(east),
                    y.saturating_add(north),
                    z.saturating_add(up),
                ]
            })
        })
    })
}

impl Areas {
    /// Whether a player whose origin is at `point` swims there.
    pub(crate) fn swims(&self, point: Vec3) -> bool {
        self.at(point).is_some()
            && [FEET, MIDDLE]
                .iter()
                .all(|up| self.water().is_wet(point.with_z(point.z() + up)))
    }

    /// What a liquid does to a player whose origin is at `point`.
    pub(crate) fn harm_at(&self, point: Vec3) -> Harm {
        match self.water().contents_at(point.with_z(point.z() + FEET)) {
            CONTENTS_LAVA => Harm::Kills,
            CONTENTS_SLIME => Harm::Hurts,
            _ => Harm::None,
        }
    }

    /// The points of the level's liquids that are places (NAV-1.8).
    #[must_use]
    pub fn waters(&self) -> &[Vec3] {
        &self.water().points
    }

    /// Those points, each with its place.
    pub(crate) fn named_waters(&self) -> impl Iterator<Item = (PlaceId, Vec3)> {
        let names = (self.floors().len()..).map_while(PlaceId::numbered);
        names.zip(self.waters().iter().copied())
    }

    /// The place of the point of water with the index `water`.
    pub(crate) fn water_id(&self, water: usize) -> Option<PlaceId> {
        PlaceId::numbered(self.floors().len().checked_add(water)?)
    }

    /// The nearest point of water that a player at `point` swims straight to.
    pub(crate) fn water_at(&self, point: Vec3) -> Option<PlaceId> {
        let near = self.water().near(point);
        let mut near: Vec<(f32, usize, Vec3)> = near
            .map(|(n, place)| ((place - point).length(), n, place))
            .collect();
        // The nearest point is mostly the answer, and looking along a swim is slow, so the nearest
        // is tried first.
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        near.into_iter()
            .find(|&(_, _, place)| self.swims_between(point, place))
            .and_then(|(_, n, _)| self.water_id(n))
    }

    /// The points of water near `point` that a player swims straight to.
    pub(crate) fn waters_round(&self, point: Vec3) -> impl Iterator<Item = PlaceId> {
        let near = self.water().near(point);
        near.filter(move |&(_, place)| self.swims_between(point, place))
            .filter_map(|(n, _)| self.water_id(n))
    }

    /// Whether a player swims straight from `from` to `to`.
    pub(crate) fn swims_between(&self, from: Vec3, to: Vec3) -> bool {
        let way = to - from;
        let length = way.length();
        let mut along = 0.0;
        while along <= length {
            let share = if length > 0.0 { along / length } else { 0.0 };
            if !self.swims(from + way * share) {
                return false;
            }
            along += LIQUID_SAMPLE_STEP;
        }
        self.swims(to)
    }

    /// Finds the places in the liquids of `bsp`: one in each cube where a player swims, and the
    /// points that join two cubes (NAV-1.8).
    pub(crate) fn flood(&mut self, bsp: &Bsp<'_>) -> Result<(), NavError> {
        for leaf in bsp
            .leafs
            .iter()
            .filter(|leaf| LIQUIDS.contains(&leaf.contents))
        {
            let low = cube(Vec3::from_array(leaf.mins));
            let high = cube(Vec3::from_array(leaf.maxs));
            for x in low[0]..=high[0] {
                for y in low[1]..=high[1] {
                    for z in low[2]..=high[2] {
                        self.flood_cube([x, y, z])?;
                    }
                }
            }
        }
        self.join_cubes()
    }

    /// The points of `cube`, of the few that are tried, where a player swims.
    fn swims_in(&self, cube: [i32; 3]) -> impl Iterator<Item = Vec3> {
        let middle = middle_of(cube);
        POINT_OFFSETS
            .iter()
            .flat_map(|&x| POINT_OFFSETS.iter().map(move |&y| (x, y)))
            .flat_map(|(x, y)| POINT_HEIGHTS.iter().map(move |&z| Vec3::new(x, y, z)))
            .map(move |off| middle + off)
            .filter(|&point| self.swims(point))
    }

    /// A player may not be able to swim straight between the places of two cubes side by side, as
    /// through a low passage. This adds the points by which the player gets from one to the other.
    fn join_cubes(&mut self) -> Result<(), NavError> {
        let water = self.water();
        let mut joins = Vec::new();
        for &start in &water.points {
            for across in AXIS_STEPS {
                let places = water
                    .points_by_cube
                    .get(&cube(start + across))
                    .and_then(|places| places.first());
                let Some(&end) = places.and_then(|&n| water.points.get(n)) else {
                    continue;
                };
                if !self.swims_between(start, end) {
                    joins.extend(self.joins(start, end, across));
                }
            }
        }
        joins
            .into_iter()
            .try_for_each(|point| self.water_mut().add(point))
    }

    /// The points by which a player swims from `start` to `end`, the place of the next cube in the
    /// direction `across`. This is one point in either cube, or a point in each that is straight
    /// `across` from the other.
    fn joins(&self, start: Vec3, end: Vec3, across: Vec3) -> Vec<Vec3> {
        let from_start: Vec<Vec3> = self
            .swims_in(cube(start))
            .filter(|&point| self.swims_between(start, point))
            .collect();
        let bend = from_start
            .iter()
            .copied()
            .chain(self.swims_in(cube(end)))
            .find(|&point| self.swims_between(start, point) && self.swims_between(point, end));
        if let Some(bend) = bend {
            return vec![bend];
        }
        from_start
            .into_iter()
            .map(|point| [point, point + across])
            .find(|&[near, far]| self.swims_between(near, far) && self.swims_between(far, end))
            .map_or_else(Vec::new, Vec::from)
    }

    /// Gives `cube` its place, the first point tried where a player swims.
    fn flood_cube(&mut self, cube: [i32; 3]) -> Result<(), NavError> {
        if self.water().points_by_cube.contains_key(&cube) {
            return Ok(());
        }
        let found = self.swims_in(cube).next();
        found.map_or(Ok(()), |point| self.water_mut().add(point))
    }
}

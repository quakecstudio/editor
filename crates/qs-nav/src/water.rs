// SPDX-License-Identifier: GPL-3.0-or-later

//! The places of a level's liquids (NAV-1.8), and the moves through them (NAV-2.6). The hull a
//! player moves in has no liquid, so the world's drawn hull says where it is, and the player is at
//! points of it rather than on floors.
//!
//! Implements NAV-1.8 and NAV-2.6.

use std::collections::HashMap;

use qs_bsp::{Bsp, Node, Plane};
use qs_units::Vec3;

use crate::areas::{Areas, CONTENTS_SOLID, NavError, PlaceId};
use crate::ground::OVER;
use crate::moves::{Lands, Move, Proposed, Travel};

/// `CONTENTS_LAVA`, `CONTENTS_SLIME` and `CONTENTS_WATER`.
const LIQUIDS: core::ops::RangeInclusive<i32> = CONTENTS_LAVA..=-3;
const CONTENTS_LAVA: i32 = -5;
const CONTENTS_SLIME: i32 = -4;
/// The side of the cubes that a liquid has a place in each of.
const CUBE: f32 = 48.0;
/// The way from a cube to the next along each axis.
const NEXT: [Vec3; 3] = [
    Vec3::new(CUBE, 0.0, 0.0),
    Vec3::new(0.0, CUBE, 0.0),
    Vec3::new(0.0, 0.0, CUBE),
];
/// The points of a cube tried for its place, by how far from its middle along each axis.
const OFFSETS: [f32; 3] = [0.0, -16.0, 16.0];
/// The same along the height, closer together, as in a shallow pool a player swims in a thin layer.
const HEIGHTS: [f32; 7] = [0.0, -8.0, 8.0, -16.0, 16.0, -23.0, 23.0];
/// Where a player's feet and its middle are, from its origin: with a liquid 1 over the one and at
/// the other, it swims (PHYS-8.4).
const FEET: f32 = -23.0;
const MIDDLE: f32 = 4.0;
/// How far apart the points of a way through a liquid are that are looked at.
const LOOK: f32 = 4.0;
/// How far a player swims up to the surface from a place that it climbs out from.
const TO_SURFACE: f32 = 64.0;
/// How far across a rim that a player climbs out over is from the place.
const RIMS: [f32; 4] = [24.0, 40.0, 56.0, 72.0];
/// The directions in which a rim is sought.
const WAYS: u16 = 16;
/// How far over a player at the surface a rim is looked for from, the lowest at which the player
/// fits: more than a jump out of the water rises, 31, and a step.
const RIM_RISES: [f32; 3] = [20.0, 40.0, 64.0];
/// How far under a player at the surface the floor past a rim is at most.
const RIM_DROP: f32 = 24.0;
/// The most places of a level's liquids before the map is refused.
const MOST_WATERS: usize = 200_000;

/// What a liquid does to a player that stands or swims in it (NAV-4.7).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Harm {
    /// It is water, or there is none.
    #[default]
    None,
    /// Slime hurts it.
    Hurts,
    /// Lava soon kills it.
    Kills,
}

/// The liquids of a level: the drawn hull that says where they are, and their places.
#[derive(Clone, Debug, Default)]
pub(crate) struct Water {
    planes: Vec<Plane>,
    nodes: Vec<Node>,
    contents: Vec<i32>,
    head: i32,
    points: Vec<Vec3>,
    cubes: HashMap<[i32; 3], Vec<usize>>,
}

impl Water {
    /// The level's drawn hull, no place of its liquids found yet.
    pub(crate) fn none_in(bsp: &Bsp<'_>) -> Self {
        Self {
            planes: bsp.planes.clone(),
            nodes: bsp.nodes.clone(),
            contents: bsp.leafs.iter().map(|leaf| leaf.contents).collect(),
            head: bsp.models.first().map_or(-1, |world| world.headnode[0]),
            points: Vec::new(),
            cubes: HashMap::new(),
        }
    }

    /// What is at `point`, solid where the hull is no tree.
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

    /// The places in the cubes round `point`, by their number.
    fn near(&self, point: Vec3) -> impl Iterator<Item = (usize, Vec3)> {
        round(cube(point))
            .filter_map(|cube| self.cubes.get(&cube))
            .flatten()
            .filter_map(|&n| Some((n, *self.points.get(n)?)))
    }

    /// Makes `point` a place of the cube that it is in.
    fn add(&mut self, point: Vec3) -> Result<(), NavError> {
        let n = self.points.len();
        if n >= MOST_WATERS {
            return Err(NavError::TooLarge);
        }
        self.points.push(point);
        self.cubes.entry(cube(point)).or_default().push(n);
        Ok(())
    }
}

/// The cube that `point` is in.
fn cube(point: Vec3) -> [i32; 3] {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a map's coordinates are far inside i32's range"
    )]
    point.get().map(|part| (part / CUBE).floor() as i32)
}

/// The middle of `cube`.
fn middle_of(cube: [i32; 3]) -> Vec3 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a map's cubes are far inside what a float counts"
    )]
    let middle = cube.map(|part| (part as f32).mul_add(CUBE, CUBE / 2.0));
    Vec3::from_array(middle)
}

/// The cubes round `cube`, itself among them.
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

    /// The points of the level's liquids that are its places (NAV-1.8).
    #[must_use]
    pub fn waters(&self) -> &[Vec3] {
        &self.water().points
    }

    /// The same with the name of each.
    pub(crate) fn named_waters(&self) -> impl Iterator<Item = (PlaceId, Vec3)> {
        let names = (self.floors().len()..).map_while(PlaceId::numbered);
        names.zip(self.waters().iter().copied())
    }

    /// The place of the water numbered `water`, after the floors.
    fn water_id(&self, water: usize) -> Option<PlaceId> {
        PlaceId::numbered(self.floors().len().checked_add(water)?)
    }

    /// The place of the water nearest `point` that a player swims straight to.
    pub(crate) fn water_at(&self, point: Vec3) -> Option<PlaceId> {
        let near = self.water().near(point);
        let mut near: Vec<(f32, usize, Vec3)> = near
            .map(|(n, place)| ((place - point).length(), n, place))
            .collect();
        // The nearest is mostly the one, and a swim takes long to look along.
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        near.into_iter()
            .find(|&(_, _, place)| self.swims_between(point, place))
            .and_then(|(_, n, _)| self.water_id(n))
    }

    /// The places of the water round `point` that a player swims straight to.
    pub(crate) fn waters_round(&self, point: Vec3) -> impl Iterator<Item = PlaceId> {
        let near = self.water().near(point);
        near.filter(move |&(_, place)| self.swims_between(point, place))
            .filter_map(|(n, _)| self.water_id(n))
    }

    /// Whether a player swims straight from one point to the other.
    fn swims_between(&self, from: Vec3, to: Vec3) -> bool {
        let way = to - from;
        let length = way.length();
        let mut along = 0.0;
        while along <= length {
            let share = if length > 0.0 { along / length } else { 0.0 };
            if !self.swims(from + way * share) {
                return false;
            }
            along += LOOK;
        }
        self.swims(to)
    }

    /// Finds the places of the liquids of `bsp`: one in each cube where a player swims, and those
    /// that join two cubes (NAV-1.8).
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

    /// The points of `cube` at which a player swims, of those tried.
    fn swims_in(&self, cube: [i32; 3]) -> impl Iterator<Item = Vec3> {
        let middle = middle_of(cube);
        OFFSETS
            .iter()
            .flat_map(|&x| OFFSETS.iter().map(move |&y| (x, y)))
            .flat_map(|(x, y)| HEIGHTS.iter().map(move |&z| Vec3::new(x, y, z)))
            .map(move |off| middle + off)
            .filter(|&point| self.swims(point))
    }

    /// Gives each two cubes side by side whose places a player does not swim straight between the
    /// places by which it gets from the one to the other, as through a low passage.
    fn join_cubes(&mut self) -> Result<(), NavError> {
        let water = self.water();
        let mut joins = Vec::new();
        for &start in &water.points {
            for across in NEXT {
                let places = water
                    .cubes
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

    /// The points by which a player swims from `start` to `end`, the place of the cube that lies
    /// `across`: one of either cube, or else one of each straight across from the other.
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

    /// Gives `cube` its place, the first of its points at which a player swims.
    fn flood_cube(&mut self, cube: [i32; 3]) -> Result<(), NavError> {
        if self.water().cubes.contains_key(&cube) {
            return Ok(());
        }
        let found = self.swims_in(cube).next();
        found.map_or(Ok(()), |point| self.water_mut().add(point))
    }

    /// Proposes the moves from each place of the water: to those round it, and out over a rim
    /// (NAV-2.6).
    pub(crate) fn swim_out(&self, found: &mut Proposed) {
        for (n, &start) in self.waters().iter().enumerate() {
            let Some(from) = self.water_id(n) else {
                continue;
            };
            for (other, end) in self.water().near(start).filter(|&(other, _)| other != n) {
                let Some(to) = self.water_id(other) else {
                    continue;
                };
                if self.swims_between(start, end) {
                    found.add(Move {
                        from,
                        to,
                        travel: Travel::Swim,
                        start,
                        end,
                        edge: 0.0,
                        lands: Lands::AtEnd,
                    });
                }
            }
            if let Some(surface) = self.surface_over(start) {
                self.climb_out(from, start, surface, found);
            }
        }
    }

    /// The highest at which a player that swims straight up from `start` still swims, when the
    /// surface is near.
    fn surface_over(&self, start: Vec3) -> Option<f32> {
        let mut up = 0.0;
        while up <= TO_SURFACE {
            let next = start.with_z(start.z() + up + LOOK);
            if !self.swims(next) {
                return self.at(next).is_some().then(|| start.z() + up);
            }
            up += LOOK;
        }
        None
    }

    /// Proposes the moves out of the water from `start`, over the rims about it.
    fn climb_out(&self, from: PlaceId, start: Vec3, surface: f32, found: &mut Proposed) {
        for way in 0..WAYS {
            let turn = f32::from(way) / f32::from(WAYS) * core::f32::consts::TAU;
            let toward = Vec3::new(turn.cos(), turn.sin(), 0.0);
            for across in RIMS {
                let past = start + toward * across;
                let over = RIM_RISES
                    .map(|rise| past.with_z(surface + rise))
                    .into_iter()
                    .find(|&over| self.at(over).is_some());
                let landing = over.and_then(|over| {
                    let height = self.floor_under(over, over.z() - surface + RIM_DROP)?;
                    Some((over, height))
                });
                let Some((over, height)) = landing else {
                    continue;
                };
                let end = over.with_z(height + OVER);
                if !self.swims(end)
                    && let Some(to) = self.place_at(end)
                {
                    found.add(Move {
                        from,
                        to,
                        travel: Travel::ClimbOut,
                        start,
                        end,
                        edge: 0.0,
                        lands: Lands::AtEnd,
                    });
                    break;
                }
            }
        }
    }
}

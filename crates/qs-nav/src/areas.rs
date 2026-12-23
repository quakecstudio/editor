// SPDX-License-Identifier: GPL-3.0-or-later

//! The areas of a level (NAV-1). Quake III's `bspc` expands each brush by the player's box, builds
//! a tree of what is left and takes its leaves for areas (`AAS_ExpandMapBrush`, `AAS_CreateAreas`).
//! A Quake map holds that tree already: the hull its player moves in.
//!
//! Implements NAV-1.

#[cfg(test)]
pub(crate) mod tests;

use std::collections::HashMap;

use qs_bsp::{Bsp, ClipNode, Plane};
use qs_units::{Axis, DVec3, Vec3};

use crate::moves::OVER;
use crate::water::Water;

/// The hull a player moves in (`SV_HullForEntity`, WORLD-1.4).
const PLAYER_HULL: usize = 1;
/// `CONTENTS_SOLID`.
const CONTENTS_SOLID: i32 = -2;
/// A floor's normal points up by more than this for a player to stand on it (`SV_FlyMove`,
/// PHYS-7.2).
const STEEPEST: f64 = 0.7;
/// How far from the origin a plane's winding reaches before it is cut: past any map's edge.
const FAR: f64 = 65_536.0;
/// How near a plane a corner is taken to be on it, in units.
const ON_PLANE: f64 = 0.02;
/// The corners of the least winding that has an area.
const CORNERS: usize = 3;
/// How far down a player that stands on a floor may be above it, as on a step's edge.
const STANDS_OVER: f32 = 20.0;
/// How far outside a floor's edge a point is still taken to be over it, in units.
const EDGE: f64 = 1.0;
/// The most pieces the floors are cut into before the map is refused.
const MOST_PIECES: usize = 4_000_000;

/// An area of a level: a leaf of the player's hull that is not solid (NAV-1.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AreaId(u32);

impl AreaId {
    /// Its place among the level's areas, from 0.
    #[must_use]
    pub fn index(self) -> usize {
        usize::try_from(self.0).unwrap_or(usize::MAX)
    }
}

/// A place a player goes between (NAV-1.6): a floor, by its place among [`Areas::floors`], as it walks
/// straight from any point of one to any other; or, numbered after the floors, a point of the water
/// ([`Areas::waters`], NAV-1.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PlaceId(u32);

impl PlaceId {
    /// The place numbered `number`.
    pub(crate) fn numbered(number: usize) -> Option<Self> {
        u32::try_from(number).ok().map(Self)
    }

    /// Its number, from 0.
    #[must_use]
    pub fn index(self) -> usize {
        usize::try_from(self.0).unwrap_or(usize::MAX)
    }
}

/// A floor of an area, where a player's origin is as it stands on it (NAV-1.3).
#[derive(Clone, Debug, PartialEq)]
pub struct Floor {
    /// The area over it.
    pub area: AreaId,
    /// Its corners, in order round it.
    pub corners: Vec<DVec3>,
}

impl Floor {
    /// How far `at` is outside its edges, across, or how far off its plane when that is more; below 0
    /// inside. A point far under or over it is far off.
    fn off(&self, at: DVec3) -> f64 {
        let (Some(&a), Some(&b), Some(&c)) = (
            self.corners.first(),
            self.corners.get(1),
            self.corners.get(2),
        ) else {
            return f64::INFINITY;
        };
        let (normal, _) = (b - a).cross(c - a).normalize();
        let turn = if normal.z() < 0.0 { -1.0 } else { 1.0 };
        let next = self.corners.iter().cycle().skip(1);
        let outside = self
            .corners
            .iter()
            .zip(next)
            .filter_map(|(&from, &to)| {
                let way = (to - from).with(Axis::Z, 0.0);
                let length = way.length();
                let past = at - from;
                (length > ON_PLANE)
                    .then(|| turn * (way.y() * past.x() - way.x() * past.y()) / length)
            })
            .fold(f64::NEG_INFINITY, f64::max);
        let height = normal.dot(at - a).abs();
        if height > EDGE {
            outside.max(height)
        } else {
            outside
        }
    }
}

/// Why a level has no areas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavError {
    /// The map has no model or no player's hull.
    NoHull,
    /// A clipnode names a clipnode or a plane that the map does not have, or one that another names.
    BadNode,
    /// The floors come to more pieces than a map's do.
    TooLarge,
}

impl core::fmt::Display for NavError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::NoHull => "the map has no hull for a player",
            Self::BadNode => "the map's clipnodes are no tree",
            Self::TooLarge => "the map's floors come to too many pieces",
        })
    }
}

impl core::error::Error for NavError {}

/// A side of a clipnode's plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Side {
    Front,
    Back,
}

/// A leaf by the clipnode over it and the side of that it is on; the whole hull is one leaf when it
/// has no clipnode.
type Leaf = Option<(usize, Side)>;

/// The areas of a level, and the tree that says which one a point is in (NAV-1).
#[derive(Clone, Debug)]
pub struct Areas {
    planes: Vec<Plane>,
    nodes: Vec<ClipNode>,
    head: i32,
    areas: HashMap<Leaf, AreaId>,
    floors: Vec<Floor>,
    /// The floors of each area.
    floors_of: HashMap<AreaId, Vec<PlaceId>>,
    water: Water,
}

impl Areas {
    /// The areas of the level `bsp` (NAV-1.1).
    ///
    /// # Errors
    ///
    /// The [`NavError`] that stopped it.
    pub fn of(bsp: &Bsp<'_>) -> Result<Self, NavError> {
        let head = bsp
            .models
            .first()
            .and_then(|world| world.headnode.get(PLAYER_HULL).copied())
            .ok_or(NavError::NoHull)?;
        let mut areas = Self {
            planes: bsp.planes.clone(),
            nodes: bsp.clipnodes.clone(),
            head,
            areas: HashMap::new(),
            floors: Vec::new(),
            floors_of: HashMap::new(),
            water: Water::none_in(bsp),
        };
        areas.cut()?;
        areas.flood(bsp)?;
        Ok(areas)
    }

    /// How many areas the level has.
    #[must_use]
    pub fn len(&self) -> usize {
        self.areas.len()
    }

    /// Whether the level has no area: every point is solid.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.areas.is_empty()
    }

    /// The floors a player stands on (NAV-1.3).
    #[must_use]
    pub fn floors(&self) -> &[Floor] {
        &self.floors
    }

    /// The floors with the name of each.
    pub fn named_floors(&self) -> impl Iterator<Item = (PlaceId, &Floor)> {
        (0..).map(PlaceId).zip(&self.floors)
    }

    /// The floor `id`.
    #[must_use]
    pub fn floor(&self, id: PlaceId) -> Option<&Floor> {
        self.floors.get(id.index())
    }

    /// The floor that a player whose origin is at `point` stands on, or is at most a step over;
    /// `None` in the air and in solid (NAV-1.7). One that swims is at the point of the water nearest it
    /// (NAV-1.8).
    #[must_use]
    pub fn place_at(&self, point: Vec3) -> Option<PlaceId> {
        if self.swims(point) {
            // In a corner of the water with no point near, it may stand on the bottom.
            if let Some(water) = self.water_at(point) {
                return Some(water);
            }
        }
        let height = self.floor_under(point, STANDS_OVER)?;
        // Just over the floor, as a sloped one may have another area over it than `point`'s.
        let near = [
            point,
            point.with_z(height + 1.0),
            point.with_z(height + OVER),
        ];
        let at = DVec3::from(point.with_z(height));
        near.into_iter()
            .filter_map(|over| self.floors_of.get(&self.at(over)?))
            .flatten()
            .filter_map(|&id| Some((self.floor(id)?.off(at), id)))
            .filter(|&(off, _)| off <= EDGE)
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .map(|(_, id)| id)
    }

    /// The area that a player whose origin is at `point` is in, `None` in solid (NAV-1.2).
    #[must_use]
    pub fn at(&self, point: Vec3) -> Option<AreaId> {
        let (mut num, mut leaf) = (self.head, None);
        // The tree was walked whole when it was cut, so no walk down it comes round again.
        while let Ok(node) = usize::try_from(num) {
            let (clip, plane) = self.node(node).ok()?;
            let [front, back] = clip.children;
            let side = if plane.distance(point.get()) < 0.0 {
                Side::Back
            } else {
                Side::Front
            };
            leaf = Some((node, side));
            num = match side {
                Side::Front => front,
                Side::Back => back,
            };
        }
        self.areas.get(&leaf).copied()
    }

    /// The height at which a player falling from `point` stops, `None` when that is more than `most`
    /// below or `point` is in solid (NAV-1.4).
    #[must_use]
    pub fn floor_under(&self, point: Vec3, most: f32) -> Option<f32> {
        self.at(point)?;
        // The spans of the fall still to look down, the highest last.
        let mut spans = vec![(self.head, point.z(), point.z() - most)];
        while let Some((num, top, bottom)) = spans.pop() {
            let Ok(node) = usize::try_from(num) else {
                if num == CONTENTS_SOLID {
                    return Some(top);
                }
                continue;
            };
            let (clip, plane) = self.node(node).ok()?;
            let [front, back] = clip.children;
            let above = plane.distance(point.with_z(top).get());
            let below = plane.distance(point.with_z(bottom).get());
            let (first, then) = if above < 0.0 {
                (back, front)
            } else {
                (front, back)
            };
            if (above < 0.0) == (below < 0.0) {
                spans.push((first, top, bottom));
                continue;
            }
            let middle = top + (bottom - top) * (above / (above - below));
            spans.push((then, middle, bottom));
            spans.push((first, top, middle));
        }
        None
    }

    /// The water of the level.
    pub(crate) const fn water(&self) -> &Water {
        &self.water
    }

    /// The same, to fill.
    pub(crate) const fn water_mut(&mut self) -> &mut Water {
        &mut self.water
    }

    fn node(&self, node: usize) -> Result<(ClipNode, Plane), NavError> {
        let clip = *self.nodes.get(node).ok_or(NavError::BadNode)?;
        let plane = usize::try_from(clip.planenum)
            .ok()
            .and_then(|plane| self.planes.get(plane))
            .ok_or(NavError::BadNode)?;
        Ok((clip, *plane))
    }

    /// Finds the leaves that are not solid, and then the floors.
    fn cut(&mut self) -> Result<(), NavError> {
        let mut seen = vec![false; self.nodes.len()];
        let mut floors = Vec::new();
        // Each clipnode still to look at, with its leaf's name and the cuts over it.
        let mut left: Vec<(i32, Leaf, Vec<Cut>)> = vec![(self.head, None, Vec::new())];
        while let Some((num, leaf, over)) = left.pop() {
            let Ok(node) = usize::try_from(num) else {
                if num != CONTENTS_SOLID {
                    let id = u32::try_from(self.areas.len()).map_err(|_| NavError::TooLarge)?;
                    self.areas.insert(leaf, AreaId(id));
                }
                continue;
            };
            let been = seen.get_mut(node).ok_or(NavError::BadNode)?;
            if std::mem::replace(been, true) {
                return Err(NavError::BadNode);
            }
            let (clip, plane) = self.node(node)?;
            let cut = Cut::of(&plane);
            if cut.normal.z().abs() > STEEPEST {
                floors.push((node, over.clone()));
            }
            let [front, back] = clip.children;
            for (child, side) in [(front, Side::Front), (back, Side::Back)] {
                let mut under = over.clone();
                under.push(cut.facing(side));
                left.push((child, Some((node, side)), under));
            }
        }
        let mut pieces = 0_usize;
        for (node, over) in floors {
            self.floors_on(node, &over, &mut pieces)?;
        }
        Ok(())
    }

    /// The floors on the plane of `node`, whose part of the hull `over` bounds: where an area is
    /// over the plane and solid is under it.
    fn floors_on(&mut self, node: usize, over: &[Cut], pieces: &mut usize) -> Result<(), NavError> {
        let (clip, plane) = self.node(node)?;
        let cut = Cut::of(&plane);
        let Some(face) = over
            .iter()
            .try_fold(cut.winding(), |face, bound| bound.keeps(&face))
        else {
            return Ok(());
        };
        let [front, back] = clip.children;
        let (above, below) = if cut.normal.z() > 0.0 {
            ((front, Side::Front), (back, Side::Back))
        } else {
            ((back, Side::Back), (front, Side::Front))
        };
        for (leaf, contents, piece) in self.leaves_on(above, node, face, pieces)? {
            let Some(&area) = self.areas.get(&leaf).filter(|_| contents != CONTENTS_SOLID) else {
                continue;
            };
            for (_, contents, corners) in self.leaves_on(below, node, piece, pieces)? {
                if contents == CONTENTS_SOLID {
                    let id = u32::try_from(self.floors.len()).map_err(|_| NavError::TooLarge)?;
                    self.floors_of.entry(area).or_default().push(PlaceId(id));
                    self.floors.push(Floor { area, corners });
                }
            }
        }
        Ok(())
    }

    /// The leaves under the child `(num, side)` of `node` that `face` lies in, each with its contents
    /// and its piece of the face.
    fn leaves_on(
        &self,
        (num, side): (i32, Side),
        node: usize,
        face: Vec<DVec3>,
        pieces: &mut usize,
    ) -> Result<Vec<(Leaf, i32, Vec<DVec3>)>, NavError> {
        let mut found = Vec::new();
        let mut left = vec![(num, Some((node, side)), face)];
        while let Some((num, leaf, face)) = left.pop() {
            *pieces = pieces.saturating_add(1);
            if *pieces > MOST_PIECES {
                return Err(NavError::TooLarge);
            }
            let Ok(node) = usize::try_from(num) else {
                found.push((leaf, num, face));
                continue;
            };
            let (clip, plane) = self.node(node)?;
            let cut = Cut::of(&plane);
            let [front, back] = clip.children;
            for (child, side) in [(front, Side::Front), (back, Side::Back)] {
                if let Some(piece) = cut.facing(side).keeps(&face) {
                    left.push((child, Some((node, side)), piece));
                }
            }
        }
        Ok(found)
    }
}

/// A plane that bounds a part of the hull, which is on the side its normal points to.
#[derive(Clone, Copy, Debug)]
struct Cut {
    normal: DVec3,
    distance: f64,
}

impl Cut {
    fn of(plane: &Plane) -> Self {
        Self {
            normal: DVec3::from_array(plane.normal.map(f64::from)),
            distance: f64::from(plane.dist),
        }
    }

    /// The plane with the part it bounds on `side` of it.
    fn facing(self, side: Side) -> Self {
        match side {
            Side::Front => self,
            Side::Back => Self {
                normal: self.normal.map(|part| -part),
                distance: -self.distance,
            },
        }
    }

    fn off(&self, point: DVec3) -> f64 {
        self.normal.dot(point) - self.distance
    }

    /// A square of the plane that reaches [`FAR`] each way.
    fn winding(&self) -> Vec<DVec3> {
        let up = if self.normal.z().abs() < STEEPEST {
            DVec3::new(0.0, 0.0, 1.0)
        } else {
            DVec3::new(1.0, 0.0, 0.0)
        };
        let (across, _) = self.normal.cross(up).normalize();
        let along = self.normal.cross(across);
        let middle = DVec3::splat(0.0).scaled_add(self.distance, self.normal);
        [(-FAR, -FAR), (FAR, -FAR), (FAR, FAR), (-FAR, FAR)]
            .map(|(a, b)| middle.scaled_add(a, across).scaled_add(b, along))
            .to_vec()
    }

    /// The part of `face` on the side the plane bounds, `None` when it has no area there. A face on
    /// the plane itself is on the side it bounds.
    fn keeps(&self, face: &[DVec3]) -> Option<Vec<DVec3>> {
        let offs: Vec<f64> = face.iter().map(|&corner| self.off(corner)).collect();
        if offs.iter().all(|off| off.abs() <= ON_PLANE) {
            return Some(face.to_vec());
        }
        if offs.iter().all(|&off| off <= ON_PLANE) {
            return None;
        }
        let mut kept = Vec::new();
        let next = face.iter().zip(&offs).cycle().skip(1);
        for ((&corner, &off), (&after, &off_after)) in face.iter().zip(&offs).zip(next) {
            if off >= -ON_PLANE {
                kept.push(corner);
            }
            let crosses = (off > ON_PLANE && off_after < -ON_PLANE)
                || (off < -ON_PLANE && off_after > ON_PLANE);
            if crosses {
                let way = after.scaled_add(-1.0, corner);
                kept.push(corner.scaled_add(off / (off - off_after), way));
            }
        }
        (kept.len() >= CORNERS).then_some(kept)
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! The areas of a level (NAV-1). Quake III's `bspc` expands each brush by the player's box, builds
//! a tree of what is left and takes its leaves for areas (`AAS_ExpandMapBrush`, `AAS_CreateAreas`).
//! A Quake map holds that tree already: the hull its player moves in.
//!
//! Implements NAV-1.

#[cfg(test)]
pub(crate) mod tests;

use std::sync::{Arc, OnceLock};

use qs_bsp::{Bsp, ClipNode, Plane};
use qs_sim::Motion;
use qs_units::{Axis, Bounds, DVec3, Vec3};

use crate::moves::{Landings, Move, OVER};
use crate::water::{Harm, Water};

/// The hull a player moves in (`SV_HullForEntity`, WORLD-1.4).
const PLAYER_HULL: usize = 1;
/// `CONTENTS_SOLID`.
pub(crate) const CONTENTS_SOLID: i32 = -2;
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
pub(crate) const STANDS_OVER: f32 = 20.0;
/// How far outside a floor's edge a point is still taken to be over it, in units.
pub(crate) const EDGE: f64 = 1.0;
/// The most squares along a floor.
const MOST_SQUARES: u16 = 128;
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
    pub(crate) fn off(&self, at: DVec3) -> f64 {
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

/// A brush model of the level besides the world, where the map has it (NAV-5.1).
#[derive(Clone, Debug)]
pub(crate) struct Shape {
    /// The root of its player's hull.
    head: i32,
    /// Its floors.
    pub(crate) floors: Vec<Floor>,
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Front,
    Back,
}

/// A leaf by the clipnode over it and the side of that it is on; the whole hull is one leaf when it
/// has no clipnode.
type Leaf = Option<(usize, Side)>;

/// The area that each leaf is, `None` for one that is solid.
#[derive(Clone, Debug, Default)]
struct Leaves {
    /// The leaves under each clipnode, the front one first.
    under: Vec<[Option<AreaId>; 2]>,
    /// The leaf that is a whole hull.
    whole: Option<AreaId>,
    /// How many of them are areas.
    count: usize,
}

impl Leaves {
    /// The leaves of `nodes` clipnodes, none of them an area yet.
    fn of(nodes: usize) -> Self {
        Self {
            under: vec![[None; 2]; nodes],
            ..Self::default()
        }
    }

    fn get(&self, leaf: Leaf) -> Option<AreaId> {
        let Some((node, side)) = leaf else {
            return self.whole;
        };
        let [front, back] = *self.under.get(node)?;
        match side {
            Side::Front => front,
            Side::Back => back,
        }
    }

    /// Makes `leaf` the next area.
    fn add(&mut self, leaf: Leaf) -> Result<(), NavError> {
        let id = u32::try_from(self.count).map_err(|_| NavError::TooLarge)?;
        let place = match leaf {
            None => &mut self.whole,
            Some((node, side)) => {
                let [front, back] = self.under.get_mut(node).ok_or(NavError::BadNode)?;
                match side {
                    Side::Front => front,
                    Side::Back => back,
                }
            }
        };
        *place = Some(AreaId(id));
        self.count = self.count.saturating_add(1);
        Ok(())
    }
}

/// The areas of a level, and the tree that says which one a point is in (NAV-1).
#[derive(Clone, Debug)]
pub struct Areas {
    planes: Vec<Plane>,
    nodes: Vec<ClipNode>,
    head: i32,
    areas: Leaves,
    floors: Vec<Floor>,
    /// The brush models that may move, the world's own left out, by their numbers less 1.
    models: Vec<Shape>,
    /// The floors of each area, by its number.
    floors_of: Vec<Vec<PlaceId>>,
    landings: Landings,
    water: Water,
    /// What a liquid does to a player at each place.
    harms: Vec<Harm>,
    /// The moves of the level for a player that first asked, as those of one level mostly move alike.
    moves: OnceLock<(Motion, Arc<[Move]>)>,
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
            areas: Leaves::of(bsp.clipnodes.len()),
            floors: Vec::new(),
            models: Vec::new(),
            floors_of: Vec::new(),
            landings: Landings::default(),
            water: Water::none_in(bsp),
            harms: Vec::new(),
            moves: OnceLock::new(),
        };
        areas.floors = areas.cut(head)?;
        areas.floors_of = vec![Vec::new(); areas.areas.count];
        for (id, floor) in (0..).map(PlaceId).zip(&areas.floors) {
            if let Some(floors) = areas.floors_of.get_mut(floor.area.index()) {
                floors.push(id);
            }
        }
        areas.landings = Landings::of(&areas, areas.named_floors());
        for model in bsp.models.iter().skip(1) {
            let head = *model.headnode.get(PLAYER_HULL).ok_or(NavError::NoHull)?;
            let floors = areas.cut(head)?;
            areas.models.push(Shape { head, floors });
        }
        areas.flood(bsp)?;
        let floors = areas.floors.iter().map(|floor| floor.middle().to_f32());
        let places = floors.chain(areas.waters().iter().copied());
        areas.harms = places.map(|at| areas.harm_at(at)).collect();
        Ok(areas)
    }

    /// How many areas the level has.
    #[must_use]
    pub fn len(&self) -> usize {
        self.areas.count
    }

    /// Whether the level has no area: every point is solid.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.areas.count == 0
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

    /// The level's floors and points of water, each with a point that a player is at there.
    pub fn middles(&self) -> impl Iterator<Item = (PlaceId, Vec3)> {
        let floors = self.named_floors();
        let floors = floors.map(|(place, floor)| (place, floor.middle().to_f32()));
        floors.chain(self.named_waters())
    }

    /// The points of a grid of squares with sides of `side` that are on the floor `place`; none for one
    /// of the water.
    #[must_use]
    pub fn points_over(&self, place: PlaceId, side: f32) -> Vec<Vec3> {
        let Some(floor) = self.floor(place) else {
            return Vec::new();
        };
        let corners: Vec<Vec3> = floor.corners.iter().map(|corner| corner.to_f32()).collect();
        let Some(bounds) = Bounds::around(&corners) else {
            return Vec::new();
        };
        let along = |low: f32, high: f32| {
            (0..=MOST_SQUARES)
                .map(move |n| ((low / side).floor() + f32::from(n)) * side + side / 2.0)
                .skip_while(move |&at| at < low)
                .take_while(move |&at| at < high)
        };
        let (low, high) = (bounds.mins(), bounds.maxs());
        let mut points = Vec::new();
        for x in along(low.x(), high.x()) {
            for y in along(low.y(), high.y()) {
                let over = Vec3::new(x, y, high.z() + 1.0);
                let height = self.floor_under(over, high.z() - low.z() + 2.0);
                let at = height.map(|height| over.with_z(height));
                points.extend(at.filter(|&at| self.place_at(at) == Some(place)));
            }
        }
        points
    }

    /// What the liquid at `place` does to a player there.
    #[must_use]
    pub fn harm(&self, place: PlaceId) -> Harm {
        self.harms.get(place.index()).copied().unwrap_or_default()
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
            .filter_map(|over| self.floors_of.get(self.at(over)?.index()))
            .flatten()
            .filter_map(|&id| Some((self.floor(id)?.off(at), id)))
            .filter(|&(off, _)| off <= EDGE)
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .map(|(_, id)| id)
    }

    /// The area that a player whose origin is at `point` is in, `None` in solid (NAV-1.2).
    #[must_use]
    pub fn at(&self, point: Vec3) -> Option<AreaId> {
        self.leaf_at(self.head, point)
    }

    /// The brush model `*model` of the level, `None` for the world and for one it does not have.
    pub(crate) fn model(&self, model: usize) -> Option<&Shape> {
        self.models.get(model.checked_sub(1)?)
    }

    /// Whether a player whose origin is at `point` is in the solid of `shape`, which has its own origin
    /// at `origin` (NAV-5.1).
    pub(crate) fn is_in(&self, shape: &Shape, origin: Vec3, point: Vec3) -> bool {
        self.leaf_at(shape.head, point - origin).is_none()
    }

    /// The height at which a player falling from `point` stops on `shape`, as [`Areas::floor_under`]
    /// has it for the world.
    pub(crate) fn top_under(
        &self,
        shape: &Shape,
        origin: Vec3,
        point: Vec3,
        most: f32,
    ) -> Option<f32> {
        self.first_under(shape.head, point - origin, most)
            .map(|height| height + origin.z())
    }

    /// The area under the clipnode `head` that `point` is in, `None` in solid.
    fn leaf_at(&self, head: i32, point: Vec3) -> Option<AreaId> {
        let (mut num, mut leaf) = (head, None);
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
        self.areas.get(leaf)
    }

    /// The height at which a player falling from `point` stops, `None` when that is more than `most`
    /// below or `point` is in solid (NAV-1.4).
    #[must_use]
    pub fn floor_under(&self, point: Vec3, most: f32) -> Option<f32> {
        self.first_under(self.head, point, most)
    }

    /// The height of the first solid under `point` in the tree of `head`.
    fn first_under(&self, head: i32, point: Vec3, most: f32) -> Option<f32> {
        self.leaf_at(head, point)?;
        // The spans of the fall still to look down, the highest last.
        let mut spans = vec![(head, point.z(), point.z() - most)];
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

    /// The moves of [`Areas::moves`] for a player that the level moves by `motion`, worked out once for
    /// all that move alike, in the order of the places they start from.
    pub(crate) fn moves_for(&self, motion: &Motion) -> Arc<[Move]> {
        let of = || Arc::from(self.moves(motion));
        let (known, moves) = self.moves.get_or_init(|| (*motion, of()));
        if known == motion {
            Arc::clone(moves)
        } else {
            of()
        }
    }

    /// Where a leap may land on the world's floors.
    pub(crate) const fn landings(&self) -> &Landings {
        &self.landings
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

    /// Finds the leaves of the tree of `head` that are not solid, and then its floors.
    fn cut(&mut self, head: i32) -> Result<Vec<Floor>, NavError> {
        let mut seen = vec![false; self.nodes.len()];
        let mut floors = Vec::new();
        // Each clipnode still to look at, with its leaf's name and the cuts over it.
        let mut left: Vec<(i32, Leaf, Vec<Cut>)> = vec![(head, None, Vec::new())];
        while let Some((num, leaf, over)) = left.pop() {
            let Ok(node) = usize::try_from(num) else {
                if num != CONTENTS_SOLID {
                    self.areas.add(leaf)?;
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
        let (mut pieces, mut found) = (0_usize, Vec::new());
        for (node, over) in floors {
            self.floors_on(node, &over, &mut pieces, &mut found)?;
        }
        Ok(found)
    }

    /// The floors on the plane of `node`, whose part of the hull `over` bounds: where an area is
    /// over the plane and solid is under it.
    fn floors_on(
        &self,
        node: usize,
        over: &[Cut],
        pieces: &mut usize,
        found: &mut Vec<Floor>,
    ) -> Result<(), NavError> {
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
            let Some(area) = self.areas.get(leaf).filter(|_| contents != CONTENTS_SOLID) else {
                continue;
            };
            for (_, contents, corners) in self.leaves_on(below, node, piece, pieces)? {
                if contents == CONTENTS_SOLID {
                    found.push(Floor { area, corners });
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

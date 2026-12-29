// SPDX-License-Identifier: GPL-3.0-or-later

//! Where a player can be: the level cut into areas, and the floors and points of water in them
//! (NAV-1).
//!
//! Quake III's `bspc` expands each brush by the player's box, builds a tree of what is left and
//! takes the leaves of that tree for areas (`AAS_ExpandMapBrush`, `AAS_CreateAreas`). A Quake map
//! holds such a tree already: the hull its player moves in.
//!
//! Implements NAV-1.

pub(crate) mod floor;
pub(crate) mod landings;
#[cfg(test)]
pub(crate) mod tests;
pub(crate) mod water;

use qs_bsp::{Bsp, ClipNode, Plane};
use qs_sim::STEP_HEIGHT;
use qs_units::{Axis, Bounds, DBounds, DVec3, Vec3};

use crate::areas::floor::Floor;
use crate::areas::landings::Landings;
use crate::areas::water::{Harm, Water};

/// The hull a player moves in (`SV_HullForEntity`, WORLD-1.4).
const PLAYER_HULL: usize = 1;
/// `CONTENTS_SOLID`.
pub(crate) const CONTENTS_SOLID: i32 = -2;
/// A player stands on a floor whose normal points up by more than this (`SV_FlyMove`, PHYS-7.2).
const MIN_FLOOR_NORMAL: f64 = 0.7;
/// How far a plane's winding reaches from the origin before it is cut: past any map's edge.
const WORLD_EXTENT: f64 = 65_536.0;
/// A corner nearer to a plane than this is taken to be on the plane, in units.
pub(crate) const PLANE_TOLERANCE: f64 = 0.02;
/// A winding with fewer corners has no area.
const MIN_CORNERS: usize = 3;
/// How far over a floor a player may be and still stand on it, as at the edge of a step.
pub(crate) const FLOOR_DEPTH: f32 = 20.0;
/// A point no further outside a floor's edge than this is still over the floor, in units.
pub(crate) const EDGE_TOLERANCE: f64 = 1.0;
/// How far over a floor a point is taken, so that the point is in the area over the floor.
pub(crate) const ABOVE_FLOOR: f32 = 0.05;
/// How far to the side of an entity's box the player's origin is once the player has run into the
/// entity. This is half the player's box, less a unit or two.
const CONTACT_INSET: f32 = 14.0;
/// The most squares along one side of a floor.
const MAX_FLOOR_SQUARES: u16 = 128;
/// A map whose floors are cut into more pieces than this is refused.
const MAX_PIECES: usize = 4_000_000;

/// An area of a level: a leaf of the player's hull that is not solid (NAV-1.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AreaId(u32);

impl AreaId {
    /// The number of the area, from 0.
    #[must_use]
    pub fn index(self) -> usize {
        usize::try_from(self.0).unwrap_or(usize::MAX)
    }
}

/// A place that a player goes between (NAV-1.6). There are two kinds:
///
/// - A floor. A player walks straight from any point of a floor to any other. Its number is its
///   index in [`Areas::floors`].
/// - A point of the water ([`Areas::waters`], NAV-1.8). These are numbered after the floors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PlaceId(u32);

impl PlaceId {
    /// The place numbered `number`.
    pub(crate) fn numbered(number: usize) -> Option<Self> {
        u32::try_from(number).ok().map(Self)
    }

    /// The number of the place, from 0.
    #[must_use]
    pub fn index(self) -> usize {
        usize::try_from(self.0).unwrap_or(usize::MAX)
    }
}

/// A point of the level, and the place at that point.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Location {
    pub(crate) place: PlaceId,
    pub(crate) point: Vec3,
}

/// Whether the straight line from `from` to `to` goes through `bounds`.
pub(crate) fn goes_through(from: Vec3, to: Vec3, bounds: Bounds) -> bool {
    let low = (bounds.mins() - from).get();
    let high = (bounds.maxs() - from).get();
    let way = (to - from).get();
    // The part of the way, from 0 to 1, that is between the sides of `bounds`.
    let mut part = [0.0_f32, 1.0];
    for ((low, high), way) in low.into_iter().zip(high).zip(way) {
        if way.abs() < f32::EPSILON {
            if low >= 0.0 || high <= 0.0 {
                return false;
            }
            continue;
        }
        let [one, other] = [low / way, high / way];
        part = [part[0].max(one.min(other)), part[1].min(one.max(other))];
    }
    part[0] < part[1]
}

/// The origin of a player that touches a box is at most this far outside it along each axis: half the
/// player's width, and its height over and under the origin, whichever is more, with a unit to spare.
const PLAYER_REACH: Vec3 = Vec3::new(17.0, 17.0, 33.0);

/// A brush model of the level other than the world, at the position the map gives it (NAV-5.1).
#[derive(Clone, Debug)]
pub(crate) struct BrushModel {
    /// The root of the hull that a player moves in.
    root: i32,
    /// The floors of the model.
    pub(crate) floors: Vec<Floor>,
    /// A box round all the points where the origin of a player inside the model can be.
    pub(crate) reach: Bounds,
}

impl BrushModel {
    /// How far a player at `point`, from the model's origin, is across from the nearest side of the
    /// model. 0 when the player is beside it, or when the model has no floor.
    pub(crate) fn distance_out(&self, point: Vec3) -> f32 {
        let floors = self.floors.iter();
        let corners: Vec<DVec3> = floors.flat_map(|floor| floor.corners.clone()).collect();
        let Some(bounds) = DBounds::around(&corners) else {
            return 0.0;
        };
        let (low, high) = (bounds.mins().to_f32(), bounds.maxs().to_f32());
        let sides = [Axis::X, Axis::Y]
            .into_iter()
            .flat_map(|axis| [point[axis] - low[axis], high[axis] - point[axis]]);
        sides.fold(f32::INFINITY, f32::min).max(0.0)
    }
}

/// Why a level has no areas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavError {
    /// The map has no model or no player's hull.
    NoHull,
    /// One of these is wrong with a clipnode:
    ///
    /// - It names a clipnode or a plane that the map does not have.
    /// - It names a clipnode that another one names too.
    BadNode,
    /// The floors are cut into too many pieces to be a map.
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

/// A leaf, named by the clipnode over it and the side of that clipnode it is on. `None` is a hull
/// with no clipnode, which is one leaf.
type Leaf = Option<(usize, Side)>;

/// Which area each leaf is: `None` for a solid leaf.
#[derive(Clone, Debug, Default)]
struct Leaves {
    /// The two leaves under each clipnode, the front one first.
    under: Vec<[Option<AreaId>; 2]>,
    /// The leaf of a hull with no clipnode.
    whole: Option<AreaId>,
    /// How many leaves are areas.
    count: usize,
}

impl Leaves {
    /// Room for the leaves of `nodes` clipnodes, none of which is an area yet.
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

/// The areas of a level, and the tree that says which area a point is in (NAV-1).
#[derive(Clone, Debug)]
pub struct Areas {
    planes: Vec<Plane>,
    nodes: Vec<ClipNode>,
    head: i32,
    areas: Leaves,
    floors: Vec<Floor>,
    /// The brush models of the level other than the world. Model `*n` is at index `n - 1`.
    models: Vec<BrushModel>,
    /// The floors of each area, by the area's number.
    floors_of: Vec<Vec<PlaceId>>,
    landings: Landings,
    water: Water,
    /// What a liquid does to a player at each place, by the place's number.
    harms: Vec<Harm>,
}

impl Areas {
    /// Cuts the level `bsp` into areas (NAV-1.1).
    ///
    /// # Errors
    ///
    /// The [`NavError`] that says why the level has no areas.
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
            water: Water::without_places(bsp),
            harms: Vec::new(),
        };
        areas.floors = areas.cut_hull(head)?;
        areas.floors_of = vec![Vec::new(); areas.areas.count];
        for (id, floor) in (0..).map(PlaceId).zip(&areas.floors) {
            if let Some(floors) = areas.floors_of.get_mut(floor.area.index()) {
                floors.push(id);
            }
        }
        areas.landings = Landings::of(areas.named_floors());
        for model in bsp.models.iter().skip(1) {
            let head = *model.headnode.get(PLAYER_HULL).ok_or(NavError::NoHull)?;
            let floors = areas.cut_hull(head)?;
            let bounds = Bounds::new(Vec3::from(model.mins), Vec3::from(model.maxs));
            areas.models.push(BrushModel {
                root: head,
                floors,
                reach: bounds.grown(PLAYER_REACH),
            });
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

    /// Whether the level has no area, because every point is solid.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.areas.count == 0
    }

    /// The floors a player stands on (NAV-1.3).
    #[must_use]
    pub fn floors(&self) -> &[Floor] {
        &self.floors
    }

    /// The floors, each with its place.
    pub fn named_floors(&self) -> impl Iterator<Item = (PlaceId, &Floor)> {
        (0..).map(PlaceId).zip(&self.floors)
    }

    /// The floor that is the place `id`, `None` for a place in the water.
    #[must_use]
    pub fn floor(&self, id: PlaceId) -> Option<&Floor> {
        self.floors.get(id.index())
    }

    /// Every floor and every point of water, each with one point where a player is at that place.
    pub fn middles(&self) -> impl Iterator<Item = (PlaceId, Vec3)> {
        let floors = self.named_floors();
        let floors = floors.map(|(place, floor)| (place, floor.middle().to_f32()));
        floors.chain(self.named_waters())
    }

    /// One point on the floor `place` for each square of a grid whose squares have sides of `side`.
    /// A place in the water has none.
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
            (0..=MAX_FLOOR_SQUARES)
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

    /// The place of a player whose origin is at `point`:
    ///
    /// - the nearest point of water, when the player swims (NAV-1.8);
    /// - the floor that the player stands on or is at most a step over (NAV-1.7);
    /// - `None` in the air and in solid.
    #[must_use]
    pub fn place_at(&self, point: Vec3) -> Option<PlaceId> {
        if self.swims(point) {
            // In a corner of the water no place may be near, but the player may stand on the
            // bottom.
            if let Some(water) = self.water_at(point) {
                return Some(water);
            }
        }
        let height = self.floor_under(point, FLOOR_DEPTH)?;
        // A sloped floor may have another area over it than the one `point` is in, so points just
        // over the floor are looked up too.
        let near = [
            point,
            point.with_z(height + 1.0),
            point.with_z(height + ABOVE_FLOOR),
        ];
        let at = DVec3::from(point.with_z(height));
        near.into_iter()
            .filter_map(|over| self.floors_of.get(self.at(over)?.index()))
            .flatten()
            .filter_map(|&id| Some((self.floor(id)?.distance_outside(at), id)))
            .filter(|&(off, _)| off <= EDGE_TOLERANCE)
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .map(|(_, id)| id)
    }

    /// The area of a player whose origin is at `point`, `None` in solid (NAV-1.2).
    #[must_use]
    pub fn at(&self, point: Vec3) -> Option<AreaId> {
        self.leaf_at(self.head, point)
    }

    /// Whether the entity in `bounds`, and not the world, stops a player that runs from `at`
    /// straight at the entity (NAV-6.4).
    ///
    /// Beside an entity that is flush with a wall, the wall stops the player and the game never
    /// tells the entity. A step does not count as a wall.
    pub(crate) fn is_open_into(&self, bounds: Bounds, at: Vec3) -> bool {
        let around = Vec3::new(CONTACT_INSET, CONTACT_INSET, 0.0);
        let into = at.max(bounds.mins() - around).min(bounds.maxs() + around);
        let over = [ABOVE_FLOOR, STEP_HEIGHT + ABOVE_FLOOR];
        let mut points = over.map(|up| into.with_z(at.z() + up)).into_iter();
        points.any(|point| self.at(point).is_some())
    }

    /// The brush model `*model`, `None` for the world and for a model that the level does not have.
    pub(crate) fn model(&self, model: usize) -> Option<&BrushModel> {
        self.models.get(model.checked_sub(1)?)
    }

    /// Whether a player whose origin is at `point` is inside `shape`, when the model's origin is at
    /// `origin` (NAV-5.1).
    pub(crate) fn is_in(&self, shape: &BrushModel, origin: Vec3, point: Vec3) -> bool {
        self.leaf_at(shape.root, point - origin).is_none()
    }

    /// The height at which a player that falls from `point` stops on `shape`. This is
    /// [`Areas::floor_under`] for one model instead of the world.
    pub(crate) fn model_floor_under(
        &self,
        shape: &BrushModel,
        origin: Vec3,
        point: Vec3,
        most: f32,
    ) -> Option<f32> {
        self.first_solid_under(shape.root, point - origin, most)
            .map(|height| height + origin.z())
    }

    /// The area that `point` is in, in the tree under the clipnode `head`. `None` in solid.
    fn leaf_at(&self, head: i32, point: Vec3) -> Option<AreaId> {
        let (mut num, mut leaf) = (head, None);
        // `cut_hull` refused a tree that names a clipnode twice, so this walk down ends.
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

    /// The height at which a player that falls from `point` stops (NAV-1.4). `None` when `point` is
    /// in solid, or when the player falls more than `most`.
    #[must_use]
    pub fn floor_under(&self, point: Vec3, most: f32) -> Option<f32> {
        self.first_solid_under(self.head, point, most)
    }

    /// The height of the first solid under `point`, in the tree under the clipnode `head`.
    fn first_solid_under(&self, head: i32, point: Vec3, most: f32) -> Option<f32> {
        self.leaf_at(head, point)?;
        // The parts of the fall still to look at, the highest last.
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

    /// The points of the world's floors that a leap may land on.
    pub(crate) const fn landings(&self) -> &Landings {
        &self.landings
    }

    /// The water of the level.
    pub(crate) const fn water(&self) -> &Water {
        &self.water
    }

    /// The water of the level, to fill.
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

    /// Makes an area of each leaf under the clipnode `head` that is not solid, and gives the floors
    /// of those areas.
    fn cut_hull(&mut self, head: i32) -> Result<Vec<Floor>, NavError> {
        let mut seen = vec![false; self.nodes.len()];
        let mut floors = Vec::new();
        // The clipnodes still to look at. Each has its name as a leaf, and the planes that bound
        // its part of the hull.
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
            if cut.normal.z().abs() > MIN_FLOOR_NORMAL {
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

    /// Adds the floors that lie on the plane of `node` to `found`. A floor is where an area is over
    /// the plane and solid is under the plane. `over` bounds the part of the hull that `node`
    /// divides.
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
            .try_fold(cut.winding(), |face, bound| bound.clip(&face))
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

    /// Cuts `face` by the tree under one child of `node`. Each piece comes with the leaf that it
    /// lies in and the contents of that leaf.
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
            if *pieces > MAX_PIECES {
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
                if let Some(piece) = cut.facing(side).clip(&face) {
                    left.push((child, Some((node, side)), piece));
                }
            }
        }
        Ok(found)
    }
}

/// A plane that bounds a part of the hull. The part is on the side that the normal points to.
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

    /// The same plane, turned so that the part it bounds is on `side`.
    fn facing(self, side: Side) -> Self {
        match side {
            Side::Front => self,
            Side::Back => Self {
                normal: self.normal.map(|part| -part),
                distance: -self.distance,
            },
        }
    }

    fn distance_to(&self, point: DVec3) -> f64 {
        self.normal.dot(point) - self.distance
    }

    /// A square of the plane that reaches [`WORLD_EXTENT`] each way.
    fn winding(&self) -> Vec<DVec3> {
        let up = if self.normal.z().abs() < MIN_FLOOR_NORMAL {
            DVec3::new(0.0, 0.0, 1.0)
        } else {
            DVec3::new(1.0, 0.0, 0.0)
        };
        let (across, _) = self.normal.cross(up).normalize();
        let along = self.normal.cross(across);
        let middle = DVec3::splat(0.0).scaled_add(self.distance, self.normal);
        [
            (-WORLD_EXTENT, -WORLD_EXTENT),
            (WORLD_EXTENT, -WORLD_EXTENT),
            (WORLD_EXTENT, WORLD_EXTENT),
            (-WORLD_EXTENT, WORLD_EXTENT),
        ]
        .map(|(a, b)| middle.scaled_add(a, across).scaled_add(b, along))
        .to_vec()
    }

    /// The part of `face` on the side that the plane bounds, `None` when nothing is left. A face
    /// that lies on the plane is kept whole.
    fn clip(&self, face: &[DVec3]) -> Option<Vec<DVec3>> {
        let offs: Vec<f64> = face
            .iter()
            .map(|&corner| self.distance_to(corner))
            .collect();
        if offs.iter().all(|off| off.abs() <= PLANE_TOLERANCE) {
            return Some(face.to_vec());
        }
        if offs.iter().all(|&off| off <= PLANE_TOLERANCE) {
            return None;
        }
        let mut kept = Vec::new();
        let next = face.iter().zip(&offs).cycle().skip(1);
        for ((&corner, &off), (&after, &off_after)) in face.iter().zip(&offs).zip(next) {
            if off >= -PLANE_TOLERANCE {
                kept.push(corner);
            }
            let crosses = (off > PLANE_TOLERANCE && off_after < -PLANE_TOLERANCE)
                || (off < -PLANE_TOLERANCE && off_after > PLANE_TOLERANCE);
            if crosses {
                let way = after.scaled_add(-1.0, corner);
                kept.push(corner.scaled_add(off / (off - off_after), way));
            }
        }
        (kept.len() >= MIN_CORNERS).then_some(kept)
    }
}

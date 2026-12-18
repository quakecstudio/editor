// SPDX-License-Identifier: GPL-3.0-or-later

//! The solid brushes of a map, as a box placed in it meets them (START-3.3, START-4): whether a
//! player's or an entity's box is in solid, and the nearest place out of it.

use qs_map::{Brush, Entity, MapFile};

use crate::Placement;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The brush entities whose brushes are not solid: `func_illusionary` and the extended
/// dialect's `func_detail_illusionary` (START-3.3).
const NOT_SOLID: [&[u8]; 2] = [b"func_illusionary", b"func_detail_illusionary"];
/// The classname prefix of the brush entities whose brushes are solid, `func_group` and
/// `func_detail` among them (START-3.3).
const SOLID_PREFIX: &[u8] = b"func_";
/// The axes of a box.
const BOX_AXES: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
/// How far up a box in solid is looked for room, then down, a unit at a time (START-3.3,
/// START-4.2).
pub const ROOM_SEARCH: u8 = 64;
/// How far from a place another is looked for, in each of eight directions (START-3.2,
/// START-4.2).
pub const STEP_ASIDE: f64 = 64.0;
/// The eight directions a place beside another is looked for in: east, west, north, south,
/// then the diagonals (START-3.2).
pub const ASIDE: [[f64; 2]; 8] = [
    [1.0, 0.0],
    [-1.0, 0.0],
    [0.0, 1.0],
    [0.0, -1.0],
    [1.0, 1.0],
    [-1.0, 1.0],
    [1.0, -1.0],
    [-1.0, -1.0],
];

/// A box's eight corners.
fn corners([lo, hi]: [[f64; 3]; 2]) -> [[f64; 3]; 8] {
    let [lx, ly, lz] = lo;
    let [hx, hy, hz] = hi;
    [
        [lx, ly, lz],
        [hx, ly, lz],
        [lx, hy, lz],
        [hx, hy, lz],
        [lx, ly, hz],
        [hx, ly, hz],
        [lx, hy, hz],
        [hx, hy, hz],
    ]
}

fn dot([a, b, c]: [f64; 3], [x, y, z]: [f64; 3]) -> f64 {
    a * x + b * y + c * z
}

/// The least and greatest of `points` along `axis`.
fn span(points: &[[f64; 3]], axis: [f64; 3]) -> [f64; 2] {
    points
        .iter()
        .map(|&point| dot(point, axis))
        .fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], at| {
            [lo.min(at), hi.max(at)]
        })
}

/// A solid brush (START-3.3): its corners, and the axes a box is apart from it along when it
/// is: the box's, the brush's faces' normals and each brush edge crossed with each box axis.
struct Solid {
    corners: Vec<[f64; 3]>,
    axes: Vec<[f64; 3]>,
}

impl Solid {
    /// `brush` as a box meets it: none for one with no volume, or a liquid, whose faces'
    /// textures all start with `*`.
    fn of(brush: &Brush) -> Option<Self> {
        if !brush.is_valid()
            || brush
                .faces
                .iter()
                .all(|face| face.texture().starts_with(b"*"))
        {
            return None;
        }
        let corners = brush.vertices();
        if corners.is_empty() {
            return None;
        }
        let mut axes: Vec<[f64; 3]> = BOX_AXES.to_vec();
        axes.extend(
            brush
                .faces
                .iter()
                .filter_map(qs_map::Face::plane)
                .map(|plane| plane.normal),
        );
        for polygon in brush.polygons() {
            let next = polygon.iter().cycle().skip(1);
            for (&[fx, fy, fz], &[tx, ty, tz]) in polygon.iter().zip(next) {
                let [ex, ey, ez] = [tx - fx, ty - fy, tz - fz];
                for [ax, ay, az] in BOX_AXES {
                    let cross = [ey * az - ez * ay, ez * ax - ex * az, ex * ay - ey * ax];
                    if dot(cross, cross) > f64::EPSILON {
                        axes.push(cross);
                    }
                }
            }
        }
        Some(Self { corners, axes })
    }

    /// Whether `area`, a box, shares a volume with the brush: along no axis are the two apart
    /// or only touching.
    fn holds(&self, area: [[f64; 3]; 2]) -> bool {
        let area = corners(area);
        self.axes.iter().all(|&axis| {
            let [a_lo, a_hi] = span(&self.corners, axis);
            let [b_lo, b_hi] = span(&area, axis);
            a_lo < b_hi && b_lo < a_hi
        })
    }
}

/// Whether `entity`'s brushes are solid: the world's and a `func_` brush entity's, but for the
/// illusionary ones (START-3.3).
fn solid_entity(entity: &Entity) -> bool {
    let Some(classname) = entity.classname() else {
        return false;
    };
    classname == b"worldspawn"
        || (classname.starts_with(SOLID_PREFIX) && !NOT_SOLID.contains(&classname))
}

/// A box at a point: its least and greatest corner from the point, as a class's `/*QUAKED*/`
/// size gives them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxSize([[f64; 3]; 2]);

impl BoxSize {
    /// The box from `min` to `max` around a point.
    #[must_use]
    pub const fn new(min: [f64; 3], max: [f64; 3]) -> Self {
        Self([min, max])
    }

    /// The box of a class, `size` as its `/*QUAKED*/` comment gives it, around the origin a
    /// map gives the entity: moved by `shift`, how far the class's spawn function moves its
    /// origin (START-4.1), as id's `info_teleport_destination` is raised 27 units. A static
    /// class's is its origin alone, as nothing of it stays in the world to be stuck (START-4.4).
    #[must_use]
    pub fn of_class(
        [min, max]: [[f32; 3]; 2],
        shift: Option<[f32; 3]>,
        placement: Placement,
    ) -> Self {
        let [min, max] = match placement {
            Placement::Live => [min, max],
            Placement::Static => [[0.0; 3]; 2],
        };
        let [dx, dy, dz] = shift.unwrap_or_default().map(f64::from);
        let moved = |corner: [f32; 3]| {
            let [x, y, z] = corner.map(f64::from);
            [x + dx, y + dy, z + dz]
        };
        Self([moved(min), moved(max)])
    }

    /// The box at `origin`.
    #[must_use]
    pub fn at(self, [x, y, z]: [f64; 3]) -> [[f64; 3]; 2] {
        let [[lx, ly, lz], [hx, hy, hz]] = self.0;
        [[x + lx, y + ly, z + lz], [x + hx, y + hy, z + hz]]
    }
}

/// An entity whose box is in solid (START-4.1), and the nearest place out of it (START-4.2).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct InSolid {
    /// What is wrong.
    pub message: String,
    /// The nearest origin where its box is out of solid, when one is near.
    pub free: Option<[f64; 3]>,
}

/// The solid brushes of a map (START-3.3).
pub struct Solids(Vec<Solid>);

impl Solids {
    /// The solid brushes of `map`.
    #[must_use]
    pub fn of(map: &MapFile) -> Self {
        Self(
            map.entities
                .iter()
                .filter(|entity| solid_entity(entity))
                .flat_map(Entity::brushes)
                .filter_map(Solid::of)
                .collect(),
        )
    }

    /// Whether `area`, a box, shares a volume with a solid brush; boxes that only touch share
    /// none.
    #[must_use]
    pub fn hold(&self, area: [[f64; 3]; 2]) -> bool {
        self.0.iter().any(|solid| solid.holds(area))
    }

    /// The nearest place out of solid for a box of `size` at `origin`: the nearest height
    /// within [`ROOM_SEARCH`] units, above first, then the first of the [`ASIDE`] places
    /// [`STEP_ASIDE`] away (START-4.2).
    #[must_use]
    pub fn free_near(&self, size: BoxSize, origin: [f64; 3]) -> Option<[f64; 3]> {
        let [x, y, z] = origin;
        let heights = (1..=ROOM_SEARCH)
            .map(|n| z + f64::from(n))
            .chain((1..=ROOM_SEARCH).map(|n| z - f64::from(n)))
            .map(|at| [x, y, at]);
        let aside = ASIDE
            .iter()
            .map(|[dx, dy]| [x + dx * STEP_ASIDE, y + dy * STEP_ASIDE, z]);
        heights.chain(aside).find(|&at| !self.hold(size.at(at)))
    }

    /// Whether an entity of `classname`, whose class's box is `size`, is in solid at `origin`
    /// (START-4.1), with the nearest place out of it (START-4.2).
    #[must_use]
    pub fn in_solid(&self, classname: &str, size: BoxSize, origin: [f64; 3]) -> Option<InSolid> {
        if !self.hold(size.at(origin)) {
            return None;
        }
        let free = self.free_near(size, origin);
        let way_out = free.map_or_else(
            || format!("no place within {ROOM_SEARCH} units of it is out of solid"),
            |[x, y, z]| format!("the nearest place out of solid is {x} {y} {z}"),
        );
        Some(InSolid {
            message: format!(
                "this {classname}'s box is in a solid brush: the game spawns it where the map \
                 puts it, so it is stuck there, and drawn dark, as the light inside a brush is \
                 none; {way_out}"
            ),
            free,
        })
    }
}

#[cfg(test)]
mod tests;

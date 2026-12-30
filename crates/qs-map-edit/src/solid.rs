// SPDX-License-Identifier: GPL-3.0-or-later

//! The solid brushes of a map, as a box placed in it meets them (START-3.3, START-4): whether a
//! player's or an entity's box is in solid, and the nearest place out of it.

use std::fmt;

use qs_map::{Brush, Entity, MapFile};
use qs_units::{Bounds, DBounds, DVec3, Vec3};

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
const BOX_AXES: [DVec3; 3] = [
    DVec3::new(1.0, 0.0, 0.0),
    DVec3::new(0.0, 1.0, 0.0),
    DVec3::new(0.0, 0.0, 1.0),
];
/// How far up a box in solid is looked for room, then down, a unit at a time (START-3.3,
/// START-4.6).
pub const ROOM_SEARCH: u8 = 64;
/// How far from a start another place is looked for, in each of eight directions (START-3.6).
pub const STEP_ASIDE: f64 = 64.0;
/// How far apart the places across are that an entity in solid is moved to, a grid of the map
/// editor's (START-4.6).
const ACROSS_STEP: f64 = 8.0;
/// How many of them there are in each direction, which reach 64 units (START-4.6).
const ACROSS_STEPS: u8 = 8;
/// The eight directions a place beside another is looked for in: east, west, north, south,
/// then the diagonals (START-3.6).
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

/// The least and greatest of `points` along `axis`.
fn span(points: &[DVec3], axis: DVec3) -> [f64; 2] {
    points
        .iter()
        .map(|&point| point.dot(axis))
        .fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], at| {
            [lo.min(at), hi.max(at)]
        })
}

/// A solid brush (START-3.3): its corners, and the axes a box is apart from it along when it
/// is: the box's, the brush's faces' normals and each brush edge crossed with each box axis.
struct Solid {
    corners: Vec<DVec3>,
    axes: Vec<DVec3>,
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
        let mut axes: Vec<DVec3> = BOX_AXES.to_vec();
        axes.extend(
            brush
                .faces
                .iter()
                .filter_map(qs_map::Face::plane)
                .map(|plane| plane.normal),
        );
        for polygon in brush.polygons() {
            let next = polygon.iter().cycle().skip(1);
            for (&from, &to) in polygon.iter().zip(next) {
                let edge = to - from;
                for axis in BOX_AXES {
                    let cross = edge.cross(axis);
                    if cross.dot(cross) > f64::EPSILON {
                        axes.push(cross);
                    }
                }
            }
        }
        Some(Self { corners, axes })
    }

    /// Whether `area`, a box, shares a volume with the brush: along no axis are the two apart
    /// or only touching.
    fn holds(&self, area: DBounds) -> bool {
        let [lx, ly, lz] = area.mins().get();
        let [hx, hy, hz] = area.maxs().get();
        let area = [
            DVec3::new(lx, ly, lz),
            DVec3::new(hx, ly, lz),
            DVec3::new(lx, hy, lz),
            DVec3::new(hx, hy, lz),
            DVec3::new(lx, ly, hz),
            DVec3::new(hx, ly, hz),
            DVec3::new(lx, hy, hz),
            DVec3::new(hx, hy, hz),
        ];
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

/// id1's `VEC_HULL_MIN` and `VEC_HULL_MAX` (`defs.qc`), a player of Quake's from its middle.
const QUAKE_PLAYER: DBounds = DBounds::new(
    DVec3::new(-16.0, -16.0, -24.0),
    DVec3::new(16.0, 16.0, 32.0),
);
/// A player of Hexen II's, from its feet (START-1.4).
const HEXEN2_PLAYER: DBounds =
    DBounds::new(DVec3::new(-16.0, -16.0, 0.0), DVec3::new(16.0, 16.0, 56.0));

/// The box of a game's player, standing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlayerBox {
    /// Quake's and QuakeWorld's, `VEC_HULL_MIN` and `VEC_HULL_MAX` in id1's `defs.qc`
    /// (START-1.3).
    #[default]
    Quake,
    /// Hexen II's, whose origin is at its feet (START-1.4).
    Hexen2,
}

impl PlayerBox {
    /// The box around the player's origin.
    #[must_use]
    pub const fn bounds(self) -> DBounds {
        match self {
            Self::Quake => QUAKE_PLAYER,
            Self::Hexen2 => HEXEN2_PLAYER,
        }
    }
}

impl fmt::Display for PlayerBox {
    /// The box as `setsize` takes it: `'-16 -16 -24' to '16 16 32'`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [lx, ly, lz] = self.bounds().mins().get();
        let [hx, hy, hz] = self.bounds().maxs().get();
        write!(f, "'{lx} {ly} {lz}' to '{hx} {hy} {hz}'")
    }
}

/// The box that must be out of solid around the origin a map gives an entity of a class.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClassBox {
    /// The box, from the origin.
    bounds: DBounds,
    /// Whose box it is.
    placement: Placement,
}

impl ClassBox {
    /// The box of a class whose `/*QUAKED*/` comment gives `size`: `None` with no size, unless the
    /// class is where a player arrives.
    ///
    /// - A class that stays in the world has the box of its comment (START-4.1).
    /// - A static class has its origin alone, as nothing of it stays to be stuck (START-4.4). So
    ///   has one that moves as a point (START-4.8).
    /// - A class where a player arrives has the player's box (START-4.5).
    ///
    /// It is moved by `shift`, how far the class's spawn function moves its origin (START-4.3).
    #[must_use]
    pub fn new(size: Option<Bounds>, shift: Option<Vec3>, placement: Placement) -> Option<Self> {
        let bounds = match (placement, size) {
            (Placement::Arrival(player), _) => player.bounds(),
            (Placement::Live, Some(size)) => {
                DBounds::new(DVec3::from(size.mins()), DVec3::from(size.maxs()))
            }
            (Placement::Static | Placement::Point, Some(_)) => {
                DBounds::new(DVec3::ZERO, DVec3::ZERO)
            }
            (Placement::Live | Placement::Static | Placement::Point, None) => return None,
        };
        Some(Self {
            bounds: bounds.moved(DVec3::from(shift.unwrap_or_default())),
            placement,
        })
    }

    /// The box at `origin`.
    #[must_use]
    pub fn at(self, origin: DVec3) -> DBounds {
        self.bounds.moved(origin)
    }

    /// What the game does with an entity of `classname` whose box is in solid.
    fn harm(self, classname: &str) -> String {
        match self.placement {
            Placement::Live | Placement::Static | Placement::Point => format!(
                "this {classname}'s box is in a solid brush: the game spawns it where the map \
                 puts it, so it is stuck there, and drawn dark, as the light inside a brush is \
                 none"
            ),
            Placement::Arrival(player) => format!(
                "a player arriving at this {classname} is in a solid brush: `teleport_touch` puts \
                 the player there with the box {player}, and the engine's `SV_CheckStuck` puts a \
                 player who is stuck back where they came from"
            ),
        }
    }
}

/// An entity whose box is in solid (START-4.1), and the nearest place out of it (START-4.6).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct InSolid {
    /// What is wrong.
    pub message: String,
    /// The nearest origin where its box is out of solid, when one is near.
    pub free: Option<DVec3>,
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
    pub fn hold(&self, area: DBounds) -> bool {
        self.0.iter().any(|solid| solid.holds(area))
    }

    /// The nearest place out of solid for a box of `size` at `origin`: the nearest height
    /// within [`ROOM_SEARCH`] units, above first, then the nearest place across, in the directions
    /// of [`ASIDE`] and [`ACROSS_STEP`] units at a time (START-4.6).
    #[must_use]
    pub fn free_near(&self, size: ClassBox, origin: DVec3) -> Option<DVec3> {
        let [x, y, z] = origin.get();
        let heights = (1..=ROOM_SEARCH)
            .map(|n| z + f64::from(n))
            .chain((1..=ROOM_SEARCH).map(|n| z - f64::from(n)))
            .map(|at| DVec3::new(x, y, at));
        let across = (1..=ACROSS_STEPS)
            .map(|n| f64::from(n) * ACROSS_STEP)
            .flat_map(|by| ASIDE.map(|[dx, dy]| DVec3::new(x + dx * by, y + dy * by, z)));
        heights.chain(across).find(|&at| !self.hold(size.at(at)))
    }

    /// Whether an entity of `classname`, whose class's box is `size`, is in solid at `origin`
    /// (START-4.1), with the nearest place out of it (START-4.6).
    #[must_use]
    pub fn in_solid(&self, classname: &str, size: ClassBox, origin: DVec3) -> Option<InSolid> {
        if !self.hold(size.at(origin)) {
            return None;
        }
        let free = self.free_near(size, origin);
        let way_out = free.map_or_else(
            || format!("no place within {ROOM_SEARCH} units of it is out of solid"),
            |at| {
                let [x, y, z] = at.get();
                format!("the nearest place out of solid is {x} {y} {z}")
            },
        );
        Some(InSolid {
            message: format!("{}; {way_out}", size.harm(classname)),
            free,
        })
    }
}

#[cfg(test)]
mod tests;

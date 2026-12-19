// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997  Id Software, Inc.
// Copyright (C) 1997       Greg Lewis
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: qbsp/map.cc, add_plane, find_plane_nonfatal, add_or_find_plane, GetIntersection
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: qbsp/qbsp.cc, normalize, epsilonEqual
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: include/common/qvec.hh, normalizeInPlace

//! Double-precision vectors, planes, bounds and the plane table, as ericw-tools' qbsp keeps
//! them in `qvec3d`, `qplane3d`, `aabb3d` and `mapdata_t::planes` (QBSP-15.1 to QBSP-15.4).

use std::collections::HashMap;

use qs_units::{Axis, DBounds, DVec3};

/// Half, by which `find_plane_nonfatal` halves each epsilon.
const HALF: f64 = 0.5;

/// `NORMAL_EPSILON`: how far two planes' normals may differ and be one plane (`mathlib.hh`).
pub(crate) const NORMAL_EPSILON: f64 = 0.000_001;
/// `DIST_EPSILON`: how far two planes' distances may differ and be one plane (`mathlib.hh`).
pub(crate) const DIST_EPSILON: f64 = 0.0001;

/// For each axis, the next two, `(a + 1) % 3` and `(a + 2) % 3`.
pub(crate) const fn next_two(axis: Axis) -> (Axis, Axis) {
    match axis {
        Axis::X => (Axis::Y, Axis::Z),
        Axis::Y => (Axis::Z, Axis::X),
        Axis::Z => (Axis::X, Axis::Y),
    }
}

/// How near a plane a point is on it in the brush checks, qbsp's `-epsilon` option's default.
pub(crate) const POINT_EPSILON: f64 = 0.0001;

/// A plane: its normal and its distance from the origin along it, `qplane3d`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Plane {
    pub(crate) normal: DVec3,
    pub(crate) dist: f64,
}

impl Plane {
    /// How far `p` is in front of the plane, `distance_to`.
    pub(crate) fn distance_to(&self, p: DVec3) -> f64 {
        self.normal.dot(p) - self.dist
    }

    /// The plane facing the other way, `-plane`.
    pub(crate) fn flipped(self) -> Self {
        Self {
            normal: self.normal * -1.0,
            dist: -self.dist,
        }
    }

    /// The point where it meets `p2` and `p3`, `GetIntersection` (QBSP-15.19); `None` when the
    /// three normals' triple product is exactly 0.
    pub(crate) fn intersection(self, p2: Self, p3: Self) -> Option<DVec3> {
        let denom = self.normal.dot(p2.normal.cross(p3.normal));
        if denom == 0.0 {
            return None;
        }
        let sum = p2.normal.cross(p3.normal) * self.dist
            - p3.normal.cross(self.normal) * -p2.dist
            - self.normal.cross(p2.normal) * -p3.dist;
        Some(sum / denom)
    }
}

/// A plane's type, `plane_type_t`: axial along x, y or z, or nearest to one of them
/// (QBSP-15.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum PlaneType {
    X,
    Y,
    Z,
    AnyX,
    AnyY,
    AnyZ,
}

impl PlaneType {
    /// The axis the type is along or nearest to.
    pub(crate) const fn axis(self) -> Axis {
        match self {
            Self::X | Self::AnyX => Axis::X,
            Self::Y | Self::AnyY => Axis::Y,
            Self::Z | Self::AnyZ => Axis::Z,
        }
    }

    /// Whether the plane is along an axis.
    pub(crate) const fn is_axial(self) -> bool {
        matches!(self, Self::X | Self::Y | Self::Z)
    }
}

/// Whether the normal leans toward its axis's negative side, a [`BspPlane`]'s flip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Facing {
    /// As given.
    AsGiven,
    /// Turned to face its axis's positive side.
    Positive,
}

/// The axial types, each with its unit normal.
const AXIAL: [(PlaneType, DVec3); 3] = [
    (PlaneType::X, DVec3::new(1.0, 0.0, 0.0)),
    (PlaneType::Y, DVec3::new(0.0, 1.0, 0.0)),
    (PlaneType::Z, DVec3::new(0.0, 0.0, 1.0)),
];

/// A plane with its type, `qbsp_plane_t`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BspPlane {
    plane: Plane,
    kind: PlaneType,
}

impl BspPlane {
    /// `plane` normalized as `qbsp_plane_t::normalize` does (QBSP-15.1): a normal with a
    /// component exactly 1 or -1 is that axis alone; any other is typed by its largest
    /// component, x before y before z on ties; with [`Facing::Positive`] a plane facing its
    /// axis's negative side is turned; whether it was turned.
    pub(crate) fn new(plane: Plane, facing: Facing) -> (Self, bool) {
        let flip = facing == Facing::Positive;
        for (component, (kind, unit)) in plane.normal.get().into_iter().zip(AXIAL) {
            #[expect(
                clippy::float_cmp,
                reason = "spec QBSP-15.1: `plane.normal[i] == 1.0` exactly"
            )]
            let (positive, negative) = (component == 1.0, component == -1.0);
            if positive || negative {
                let turned = negative && flip;
                let (normal, dist) = if positive || turned {
                    (unit, if turned { -plane.dist } else { plane.dist })
                } else {
                    (unit * -1.0, plane.dist)
                };
                return (
                    Self {
                        plane: Plane { normal, dist },
                        kind,
                    },
                    turned,
                );
            }
        }
        let [ax, ay, az] = plane.normal.get().map(f64::abs);
        let (nearest, kind) = if ax >= ay && ax >= az {
            (plane.normal.x(), PlaneType::AnyX)
        } else if ay >= ax && ay >= az {
            (plane.normal.y(), PlaneType::AnyY)
        } else {
            (plane.normal.z(), PlaneType::AnyZ)
        };
        if flip && nearest < 0.0 {
            return (
                Self {
                    plane: plane.flipped(),
                    kind,
                },
                true,
            );
        }
        (Self { plane, kind }, false)
    }

    /// The plane.
    pub(crate) const fn plane(&self) -> Plane {
        self.plane
    }

    /// Its type.
    pub(crate) const fn kind(&self) -> PlaneType {
        self.kind
    }

    /// Whether `other` is the same plane within [`NORMAL_EPSILON`] and [`DIST_EPSILON`],
    /// `qv::epsilonEqual` (QBSP-15.14): two axial planes only when of one type and facing one
    /// way, their distances within epsilon; any other pair when the distances and each normal
    /// component are.
    pub(crate) fn epsilon_equal(&self, other: &Self) -> bool {
        let near = |a: f64, b: f64, epsilon: f64| (a - b).abs() <= epsilon;
        if self.kind.is_axial() && other.kind.is_axial() {
            let axis = self.kind.axis();
            #[expect(
                clippy::float_cmp,
                reason = "spec QBSP-15.14: axial planes are equal with the same normal component"
            )]
            let same_way = self.plane.normal[axis] == other.plane.normal[axis];
            return self.kind == other.kind
                && same_way
                && near(self.plane.dist, other.plane.dist, DIST_EPSILON);
        }
        near(self.plane.dist, other.plane.dist, DIST_EPSILON)
            && self
                .plane
                .normal
                .get()
                .into_iter()
                .zip(other.plane.normal.get())
                .all(|(a, b)| near(a, b, NORMAL_EPSILON))
    }
}

/// The empty box, `aabb3d`'s default: its minimum the largest value and its maximum the
/// smallest, so any point widens it.
pub(crate) const NO_BOUNDS: DBounds = DBounds::new(DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));

/// A plane's number in the [`Planes`] table; its opposite is the number with the lowest bit
/// flipped (`planenum ^ 1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct PlaneNum(usize);

impl PlaneNum {
    /// The plane at `index` of the table.
    pub(crate) const fn new(index: usize) -> Self {
        Self(index)
    }

    /// Its place in the table.
    pub(crate) const fn get(self) -> usize {
        self.0
    }

    /// The plane of the pair facing its axis's positive side, `planenum & ~1`.
    pub(crate) const fn positive(self) -> Self {
        Self(self.0 & !1)
    }

    /// The opposite plane, `planenum ^ 1`.
    pub(crate) const fn opposite(self) -> Self {
        Self(self.0 ^ 1)
    }
}

/// The plane table, `mapdata_t::planes`: each plane with its opposite next to it, the one facing
/// its axis's positive side first, and the planes found again within [`NORMAL_EPSILON`] and
/// [`DIST_EPSILON`] (QBSP-15.2, QBSP-15.3).
#[derive(Debug, Default)]
pub(crate) struct Planes {
    planes: Vec<BspPlane>,
    /// The table's planes by their distance in [`DIST_EPSILON`] cells, standing in for the
    /// spatial hash `find_intersection` searches.
    cells: HashMap<i64, Vec<usize>>,
}

impl Planes {
    /// The plane `num`.
    pub(crate) fn get(&self, num: PlaneNum) -> Option<&BspPlane> {
        self.planes.get(num.get())
    }

    /// The cell of a distance.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a distance within the world's extent, in DIST_EPSILON cells, fits an i64"
    )]
    fn cell(dist: f64) -> i64 {
        (dist / DIST_EPSILON).floor() as i64
    }

    /// The plane of the table within half [`NORMAL_EPSILON`] of `plane`'s normal in each
    /// component and half [`DIST_EPSILON`] of its distance, `find_plane_nonfatal`
    /// (QBSP-15.3); the first added when several are.
    pub(crate) fn find(&self, plane: Plane) -> Option<PlaneNum> {
        let (half_normal, half_dist) = (NORMAL_EPSILON * HALF, DIST_EPSILON * HALF);
        let mut best: Option<usize> = None;
        let near = Self::cell(plane.dist);
        for cell in [near.saturating_sub(1), near, near.saturating_add(1)] {
            for &index in self.cells.get(&cell).into_iter().flatten() {
                let Some(candidate) = self.planes.get(index) else {
                    continue;
                };
                let c = candidate.plane;
                let inside = c
                    .normal
                    .get()
                    .into_iter()
                    .zip(plane.normal.get())
                    .all(|(a, b)| (a - b).abs() <= half_normal)
                    && (c.dist - plane.dist).abs() <= half_dist;
                if inside && best.is_none_or(|b| index < b) {
                    best = Some(index);
                }
            }
        }
        best.map(PlaneNum::new)
    }

    /// `plane`'s number, added with its opposite when the table has no plane within epsilon of
    /// it, `add_or_find_plane` (QBSP-15.2, QBSP-15.3).
    pub(crate) fn add_or_find(&mut self, plane: Plane) -> PlaneNum {
        if let Some(found) = self.find(plane) {
            return found;
        }
        let (positive, _) = BspPlane::new(plane, Facing::AsGiven);
        let negative = BspPlane::new(plane.flipped(), Facing::AsGiven).0;
        let first = self.planes.len();
        // The pair's first plane faces its axis's positive side; `plane` is whichever it is.
        let second = first.saturating_add(1);
        let leans_negative = positive.plane.normal[positive.kind.axis()] < 0.0;
        let (front, back, given) = if leans_negative {
            (negative, positive, second)
        } else {
            (positive, negative, first)
        };
        for (index, bsp) in [(first, front), (second, back)] {
            self.planes.push(bsp);
            self.cells
                .entry(Self::cell(bsp.plane.dist))
                .or_default()
                .push(index);
        }
        PlaneNum::new(given)
    }
}

#[cfg(test)]
mod tests;

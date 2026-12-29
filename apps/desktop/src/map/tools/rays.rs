// SPDX-License-Identifier: GPL-3.0-or-later

//! Rays from the pointer into the map: where they meet a plane, and points on the grid.

use qs_layout::MapGrid;
use qs_units::{Axis, Bounds, DVec3, Vec3};

/// The smallest ray component counted as crossing a plane rather than running along it.
pub(super) const ALONG_PLANE: f32 = 1e-6;

/// A ray in map space: where it starts and its direction.
pub(crate) type Ray = (Vec3, Vec3);

/// Where `ray` meets the horizontal plane at height `z`, ahead of its start.
pub(super) fn at_height((start, direction): Ray, z: f32) -> Option<Vec3> {
    if direction.z().abs() < ALONG_PLANE {
        return None;
    }
    let t = (z - start.z()) / direction.z();
    (t > 0.0).then(|| (start + direction * t).with_z(z))
}

/// `point`, a grid point of a map, as drawn.
pub(super) fn single_point(point: DVec3) -> Vec3 {
    point.to_f32()
}

/// The axis `ray` runs most along: the one the plane facing it most squarely is across.
/// From above that is z, the ground; in a 2D view it is the view's own axis.
pub(super) fn facing((_, direction): Ray) -> Axis {
    let [x, y, z] = direction.map(f32::abs).get();
    if z >= x && z >= y {
        Axis::Z
    } else if y >= x {
        Axis::Y
    } else {
        Axis::X
    }
}

/// The upright axis, x or y, `ray` runs most along: the upright plane across it faces the
/// camera most squarely.
pub(super) fn upright_facing((_, direction): Ray) -> Axis {
    let [x, y, _] = direction.map(f32::abs).get();
    if x >= y { Axis::X } else { Axis::Y }
}

/// Where `ray` meets the plane across `axis` through `through`, ahead of its start.
pub(super) fn meets(axis: Axis, (start, direction): Ray, through: Vec3) -> Option<Vec3> {
    let d = direction[axis];
    if d.abs() < ALONG_PLANE {
        return None;
    }
    let t = (through[axis] - start[axis]) / d;
    (t > 0.0).then(|| start + direction * t)
}

/// `point` on `grid`, as the commands snap it.
pub(super) fn snapped(point: Vec3, grid: MapGrid) -> DVec3 {
    DVec3::from_array(point.get().map(|c| grid.snap(f64::from(c))))
}

/// `point` on the grid, for drawing.
pub(super) fn snapped_f32(point: Vec3, grid: MapGrid) -> Vec3 {
    snapped(point, grid).to_f32()
}

/// The box from `a` to `b` on the ground, `height` tall.
pub(super) fn ground_box(a: Vec3, b: Vec3, height: f32) -> Bounds {
    Bounds::new(a.min(b).with_z(a.z()), a.max(b).with_z(a.z() + height))
}

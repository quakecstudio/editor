// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_rmain.c, R_SetupGL
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/mathlib.c, Matrix4x4_CM_Projection_Offset, Matrix4x4_CM_Orthographic, Matrix4x4_CM_ModelViewMatrixFromAxis

//! From where a scene is seen, and where on the screen each of its places is (FTEMAT-11).

use qs_sim::angle_vectors;
use qs_sim::client_program::{Lens, Rect, Screen, View};
use qs_units::{Axis, Vec3};

use super::batches::Reach;
use crate::camera::multiply;
use crate::gpu;

/// A matrix, column by column.
pub(crate) type Matrix = [[f32; 4]; 4];

/// How a scene is seen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SceneView {
    pub(super) eye: Vec3,
    pub(super) forward: Vec3,
    pub(super) right: Vec3,
    pub(super) up: Vec3,
    /// From the map to the clip space of the whole screen.
    pub(super) clip: Matrix,
    /// The same for what is in the player's hand, which is nearer than all else.
    pub(super) hand: Matrix,
    /// The part of the screen that it is on, in shares of it.
    pub(super) area: Rect,
}

/// `m_projection_view`: the depths of what is in the hand are the nearest third.
const HAND_DEPTHS: f32 = 0.333;
const HALF: f32 = 0.5;

/// `Matrix4x4_CM_Projection_Offset`: what is seen `fov` degrees across and down, from `nearest` to
/// `farthest`, with depths from 0 to 1.
fn perspective(fov: [f32; 2], [nearest, farthest]: [f32; 2]) -> Matrix {
    /// `epsilon`: how far from 1 the depth of the farthest things stays in a view without an end.
    const SHORT_OF_ALL: f32 = 1.0 / 4_194_304.0;
    let [x, y] = fov.map(|angle| 1.0 / (angle / 2.0).to_radians().tan());
    let (scale, start) = if farthest <= nearest {
        (SHORT_OF_ALL - 1.0, (SHORT_OF_ALL - 1.0) * nearest)
    } else {
        let depth = nearest - farthest;
        (farthest / depth, farthest * nearest / depth)
    };
    [
        [x, 0.0, 0.0, 0.0],
        [0.0, y, 0.0, 0.0],
        [0.0, 0.0, scale, -1.0],
        [0.0, 0.0, start, 0.0],
    ]
}

/// `Matrix4x4_CM_Orthographic`: `size` units across and down.
fn orthographic([across, down]: [f32; 2], [nearest, farthest]: [f32; 2]) -> Matrix {
    /// How far is seen when the program does not say.
    const USUAL_FARTHEST: f32 = 9999.0;
    let farthest = if farthest == 0.0 {
        USUAL_FARTHEST
    } else {
        farthest
    };
    let depth = nearest - farthest;
    [
        [2.0 / across, 0.0, 0.0, 0.0],
        [0.0, 2.0 / down, 0.0, 0.0],
        [0.0, 0.0, 1.0 / depth, 0.0],
        [0.0, 0.0, nearest / depth, 1.0],
    ]
}

/// Moves what `matrix` puts on the whole screen onto `area` of it.
fn onto(area: Rect, matrix: Matrix) -> Matrix {
    let ([left, top], [width, height]) = (area.corner, area.size);
    let across = 2.0 * left + width - 1.0;
    let down = 1.0 - 2.0 * top - height;
    matrix.map(|[x, y, z, w]| [x * width + across * w, y * height + down * w, z, w])
}

impl SceneView {
    /// The view that a program asks for on `screen`.
    pub(super) fn of_program(view: &View, screen: &Screen) -> Self {
        let (forward, right, up) = angle_vectors(view.angles);
        let depths = [view.nearest, view.farthest];
        let projection = |fov: [f32; 2]| match view.lens {
            Lens::Perspective => {
                let mut matrix = perspective(fov, depths);
                let [_, _, [x, y, _, _], _] = &mut matrix;
                let [across, down] = view.offset;
                *x += across;
                *y += down;
                matrix
            }
            Lens::Orthographic => orthographic(fov, depths),
        };
        let hand = match view.lens {
            Lens::Perspective => view.fov.weapon,
            Lens::Orthographic => view.fov.across,
        };
        let [width, height] = screen.size;
        let share = |[across, down]: [f32; 2]| [across / width, down / height];
        let area = Rect {
            corner: share(view.laid_out.corner),
            size: share(view.laid_out.size),
        };
        let from_eye = seen_from(view.origin, [forward, right, up]);
        Self {
            eye: view.origin,
            forward,
            right,
            up,
            clip: onto(area, multiply(&projection(view.fov.across), &from_eye)),
            hand: onto(area, multiply(&in_hand(projection(hand)), &from_eye)),
            area,
        }
    }

    /// The client's own `view`, which looks along `angles`.
    pub(crate) fn of_client(view: &gpu::View, angles: [f32; 3]) -> Self {
        let (forward, right, up) = angle_vectors(angles);
        let area = view.place.share();
        let clip = onto(area, view.clip_from_world);
        Self {
            eye: view.eye,
            forward,
            right,
            up,
            clip,
            hand: in_hand(clip),
            area,
        }
    }

    /// Where `place` is in clip space.
    pub(super) fn clip_of(&self, place: Vec3, reach: Reach) -> [f32; 4] {
        let matrix = match reach {
            Reach::Map => &self.clip,
            Reach::Hand => &self.hand,
        };
        let [x, y, z, w] = matrix;
        let axes = x.iter().zip(y).zip(z).zip(w);
        let mut clip = [0.0; 4];
        for (to, (((x, y), z), w)) in clip.iter_mut().zip(axes) {
            *to = x * place.x() + y * place.y() + z * place.z() + w;
        }
        clip
    }

    /// Has the map drawn as it is seen here.
    pub(crate) fn show(&self, view: &mut gpu::View) {
        view.clip_from_world = self.clip;
        view.eye = self.eye;
        view.place = gpu::ViewPlace::Part(self.area);
    }
}

/// `Matrix4x4_CM_ModelViewMatrixFromAxis`: right, up and backwards from `eye`.
fn seen_from(eye: Vec3, [forward, right, up]: [Vec3; 3]) -> Matrix {
    let [x, y, z] = Axis::ALL.map(|axis| [right[axis], up[axis], -forward[axis], 0.0]);
    [
        x,
        y,
        z,
        [-right.dot(eye), -up.dot(eye), forward.dot(eye), 1.0],
    ]
}

/// `R_SetupGL`: "`bias the viewmodel depth range to a third`".
///
/// FTE's depths are from -1 to 1. Half of its sum of a third of the depth and -0.666 on the last
/// column is, for depths from 0 to 1, what is worked out here.
fn in_hand(matrix: Matrix) -> Matrix {
    let mut near = matrix.map(|[x, y, z, w]| {
        let squeezed = HAND_DEPTHS * z + (1.0 - HAND_DEPTHS) * HALF * w;
        [x, y, squeezed, w]
    });
    let [_, _, _, [_, _, z, _]] = &mut near;
    *z -= HAND_DEPTHS;
    near
}

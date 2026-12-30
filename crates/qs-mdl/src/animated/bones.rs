// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/mathlib.c, R_ConcatTransforms, Matrix3x4_Invert, Matrix3x4_Invert_Simple, GenMatrixPosQuat4Scale
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/com_mesh.c, GenMatrixPosQuat3Scale, Alias_ConvertBoneData

//! Bones and the matrices that place them (FTEMDL-1).

use qs_units::{Axis, Vec3};

use crate::mdl::make::single;

/// `MAX_BONES`: the most bones a model has.
pub const MAX_BONES: usize = 256;

/// Where a bone is and how it is turned: three rows of three numbers and a distance.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BoneMatrix(pub [[f32; 4]; 3]);

impl BoneMatrix {
    /// How many numbers a program sees of one.
    pub const LENGTH: usize = 12;

    /// The matrix that changes nothing.
    pub const IDENTITY: Self = Self([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ]);

    /// The matrix whose first three columns and place are these.
    #[must_use]
    pub fn from_columns(columns: [Vec3; 3], place: Vec3) -> Self {
        let [x, y, z] = columns.map(Vec3::get);
        let place = place.get();
        Self([0, 1, 2].map(|row: usize| [x, y, z, place].map(|part| at(part, row))))
    }

    /// Its first three columns.
    #[must_use]
    pub fn columns(&self) -> [Vec3; 3] {
        let Self([x, y, z]) = *self;
        let column = |n: usize| Vec3::new(at(x, n), at(y, n), at(z, n));
        [column(0), column(1), column(2)]
    }

    /// Its last column: where it is.
    #[must_use]
    pub fn place(&self) -> Vec3 {
        let Self([[.., x], [.., y], [.., z]]) = *self;
        Vec3::new(x, y, z)
    }

    /// `R_ConcatTransforms`: `inner`, which is told from this one.
    #[must_use]
    pub fn times(&self, inner: &Self) -> Self {
        let Self([x, y, z]) = *inner;
        Self(self.0.map(|[a, b, c, place]| {
            let sum = |n: usize| a * at(x, n) + b * at(y, n) + c * at(z, n);
            let [.., inner_x] = x;
            let [.., inner_y] = y;
            let [.., inner_z] = z;
            [
                sum(0),
                sum(1),
                sum(2),
                a * inner_x + b * inner_y + c * inner_z + place,
            ]
        }))
    }

    /// `Matrix3x4_Invert`, for one whose columns may differ in length. FTE measures a column again
    /// for each part of it, after it has changed the parts before (FTEMDL-1.5).
    #[must_use]
    pub fn inverse(&self) -> Self {
        let place = self.place();
        Self(self.columns().map(|column| {
            let mut row = column;
            for axis in [Axis::X, Axis::Y, Axis::Z] {
                row[axis] *= 1.0 / row.dot(row);
            }
            let [x, y, z] = row.get();
            [x, y, z, -row.dot(place)]
        }))
    }

    /// `Matrix3x4_Invert_Simple`, for one that is as large on every axis.
    #[must_use]
    pub fn even_inverse(&self) -> Self {
        let Self([[a, b, c, _], ..]) = *self;
        let scale = 1.0 / f64::from(a * a + b * b + c * c);
        let [x, y, z] = self.place().get();
        Self(self.columns().map(|column| {
            let [a, b, c] = column.get().map(|part| single(f64::from(part) * scale));
            [a, b, c, -(a * x + b * y + c * z)]
        }))
    }

    /// `GenMatrixPosQuat4Scale`: at `place`, turned by a quaternion.
    #[must_use]
    pub fn turned(place: Vec3, quaternion: [f32; 4], scale: Vec3) -> Self {
        let [qx, qy, qz, qw] = quaternion;
        let (x2, y2, z2) = (qx + qx, qy + qy, qz + qz);
        let (xx, xy, xz) = (qx * x2, qx * y2, qx * z2);
        let (yy, yz, zz) = (qy * y2, qy * z2, qz * z2);
        let (xw, yw, zw) = (qw * x2, qw * y2, qw * z2);
        Self::from_columns(
            [
                Vec3::new(1.0 - (yy + zz), xy + zw, xz - yw) * scale[Axis::X],
                Vec3::new(xy - zw, 1.0 - (xx + zz), yz + xw) * scale[Axis::Y],
                Vec3::new(xz + yw, yz - xw, 1.0 - (xx + yy)) * scale[Axis::Z],
            ],
            place,
        )
    }

    /// `GenMatrixPosQuat3Scale`: the quaternion's last part is told from the others.
    #[must_use]
    pub fn turned_by_three(place: Vec3, quaternion: Vec3, scale: Vec3) -> Self {
        let left = 1.0 - quaternion.dot(quaternion);
        let w = if left < 0.0 {
            0.0
        } else {
            -single(f64::from(left).sqrt())
        };
        let [x, y, z] = quaternion.get();
        Self::turned(place, [x, y, z, w], scale)
    }

    /// Every number times `weight`.
    #[must_use]
    pub fn weighed(&self, weight: f32) -> Self {
        Self(self.0.map(|row| row.map(|part| part * weight)))
    }

    /// Every number with `other`'s added to it.
    #[must_use]
    pub fn plus(&self, other: &Self) -> Self {
        let mut sum = *self;
        for (row, more) in sum.0.iter_mut().zip(other.0) {
            for (part, more) in row.iter_mut().zip(more) {
                *part += more;
            }
        }
        sum
    }

    /// A point moved by the matrix.
    #[must_use]
    pub fn moved(&self, point: Vec3) -> Vec3 {
        self.rotated(point) + self.place()
    }

    /// A direction turned by the matrix.
    #[must_use]
    pub fn rotated(&self, direction: Vec3) -> Vec3 {
        let [x, y, z] = direction.get();
        Vec3::from(self.0.map(|[a, b, c, _]| x * a + y * b + z * c))
    }
}

/// A number of a row or column, and 0 past its end.
fn at<const N: usize>(numbers: [f32; N], n: usize) -> f32 {
    numbers.get(n).copied().unwrap_or_default()
}

/// What a bone's matrix is told from, `skeltype_t`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BoneSpace {
    /// From the bone's parent, `SKEL_RELATIVE`.
    #[default]
    Relative,
    /// From the model, `SKEL_ABSOLUTE`.
    Absolute,
}

/// One bone of a model, `galiasbone_t`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bone {
    pub name: Vec<u8>,
    /// The bone that carries this one.
    pub parent: Option<usize>,
    /// What takes a vertex from where it is in the base pose to where the bone is.
    pub inverse: BoneMatrix,
}

impl Bone {
    /// The `n`th bone of a model. Its parent is a bone before it.
    pub(super) fn new(name: &[u8], parent: i32, n: usize) -> Self {
        Self {
            name: super::shortened(name),
            parent: usize::try_from(parent).ok().filter(|parent| *parent < n),
            inverse: BoneMatrix::IDENTITY,
        }
    }
}

/// The matrices of a model's bones, first to last.
pub type Pose = Vec<BoneMatrix>;

/// A model's bones.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Skeleton(pub Vec<Bone>);

impl Skeleton {
    /// `Alias_ConvertBoneData`: a pose told from the model.
    #[must_use]
    pub fn absolute(&self, pose: &[BoneMatrix], space: BoneSpace) -> Pose {
        match space {
            BoneSpace::Absolute => pose.to_vec(),
            BoneSpace::Relative => {
                let mut absolute = Pose::with_capacity(pose.len());
                for (matrix, bone) in pose.iter().zip(&self.0) {
                    let parent = bone.parent.and_then(|parent| absolute.get(parent));
                    absolute.push(parent.map_or(*matrix, |parent| parent.times(matrix)));
                }
                absolute
            }
        }
    }

    /// `Alias_ConvertBoneData`: a pose told from each bone's parent.
    #[must_use]
    pub fn relative(&self, pose: &[BoneMatrix], space: BoneSpace) -> Pose {
        match space {
            BoneSpace::Relative => pose.to_vec(),
            BoneSpace::Absolute => pose
                .iter()
                .zip(&self.0)
                .map(|(matrix, bone)| {
                    let parent = bone.parent.and_then(|parent| pose.get(parent));
                    parent.map_or(*matrix, |parent| parent.even_inverse().times(matrix))
                })
                .collect(),
        }
    }

    /// `SKEL_INVERSE_ABSOLUTE`: what moves the vertices of the base pose to `pose`.
    #[must_use]
    pub fn skinning(&self, pose: &[BoneMatrix], space: BoneSpace) -> Pose {
        self.absolute(pose, space)
            .iter()
            .zip(&self.0)
            .map(|(matrix, bone)| matrix.times(&bone.inverse))
            .collect()
    }

    /// Finds what each bone's vertices are told from, when the base pose is `base`.
    pub(super) fn set_base(&mut self, base: &[BoneMatrix]) {
        for (bone, matrix) in self.0.iter_mut().zip(base) {
            bone.inverse = matrix.even_inverse();
        }
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997  Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: light/light.cc, WriteNormals
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: include/common/qvec.hh, Snap

//! `-wrnormals`' `FACENORMALS` lump (LIGHT-18.17): every corner's normal, tangent and
//! bitangent, each kept once in a table and given as its place in it.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use qs_bsp::Face;

use crate::extended::phong::Smoothing;
use crate::{AXES, Vec3};

/// `NORMAL_EPSILON`: how near 1 or -1 a component is for `qv::Snap` to make the vector that
/// axis.
const NORMAL_EPSILON: f64 = 0.000_001;

/// A vector as `std::set<qvec3f>` orders it: component by component, 0 and -0 one value.
#[derive(Clone, Copy, Debug)]
struct Ordered(Vec3);

impl Ordered {
    /// `qv::Snap`: a vector with a component within [`NORMAL_EPSILON`] of 1 or -1, the first
    /// such, as that axis exactly.
    fn snapped(normal: Vec3) -> Self {
        for (axis, &v) in normal.iter().enumerate() {
            for unit in [1.0_f32, -1.0] {
                if (f64::from(v) - f64::from(unit)).abs() < NORMAL_EPSILON {
                    let mut out = [0.0; AXES];
                    if let Some(slot) = out.get_mut(axis) {
                        *slot = unit;
                    }
                    return Self(out);
                }
            }
        }
        Self(normal)
    }
}

impl PartialEq for Ordered {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Ordered {}

impl PartialOrd for Ordered {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Ordered {
    /// `qvec`'s defaulted `<=>`: the first component that differs decides; two floats neither
    /// less than the other, 0 and -0, are the same.
    fn cmp(&self, other: &Self) -> Ordering {
        for (a, b) in self.0.iter().zip(&other.0) {
            match a.partial_cmp(b) {
                Some(Ordering::Equal) | None => {}
                Some(order) => return order,
            }
        }
        Ordering::Equal
    }
}

impl Smoothing {
    /// `WriteNormals`: the `FACENORMALS` lump of `faces`: the count of distinct snapped
    /// vectors, each as three floats in order, then for every corner of every face its
    /// normal's, tangent's and bitangent's places among them; a face with too few corners
    /// to have normals gives each of its corners nothing (LIGHT-18.17).
    pub(crate) fn face_normals(&self, faces: &[Face]) -> Vec<u8> {
        let mut corners: Vec<[Ordered; 3]> = Vec::new();
        for (index, face) in faces.iter().enumerate() {
            let shape = self.shapes.get(index);
            for corner in 0..face.numedges {
                let normal = shape
                    .and_then(|shape| shape.normals.get(corner))
                    .copied()
                    .unwrap_or_default();
                let [tangent, bitangent] = shape
                    .and_then(|shape| shape.tangents.get(corner))
                    .copied()
                    .unwrap_or_default();
                corners.push([normal, tangent, bitangent].map(Ordered::snapped));
            }
        }
        // The first of two vectors the set holds as one is the one kept.
        let mut unique: BTreeMap<Ordered, Vec3> = BTreeMap::new();
        for vector in corners.iter().flatten() {
            unique.entry(*vector).or_insert(vector.0);
        }
        let count = u32::try_from(unique.len()).unwrap_or(u32::MAX);
        let mut lump = count.to_le_bytes().to_vec();
        let mut places = BTreeMap::new();
        for (place, (key, vector)) in unique.iter().enumerate() {
            for component in vector {
                lump.extend_from_slice(&component.to_le_bytes());
            }
            places.insert(*key, u32::try_from(place).unwrap_or(u32::MAX));
        }
        for vector in corners.iter().flatten() {
            let place = places.get(vector).copied().unwrap_or_default();
            lump.extend_from_slice(&place.to_le_bytes());
        }
        lump
    }
}

#[cfg(test)]
mod tests;

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! Tests of the brushes that a program adds.

#![expect(clippy::unwrap_used, reason = "test code: a failure is a panic")]

use qs_units::{Bounds, Vec3};

use super::patches::{Grid, PatchPoint, Pieces};
use super::{AddedBrushes, BrushId, Contents, Face, FacePlane, LeftOut, NotClosed};

fn face([x, y, z]: [f32; 3], dist: f32) -> Face {
    Face {
        plane: FacePlane {
            normal: Vec3::new(x, y, z),
            dist,
        },
        ..Face::default()
    }
}

fn cube(low: f32, high: f32) -> Vec<Face> {
    vec![
        face([1.0, 0.0, 0.0], high),
        face([-1.0, 0.0, 0.0], -low),
        face([0.0, 1.0, 0.0], high),
        face([0.0, -1.0, 0.0], -low),
        face([0.0, 0.0, 1.0], high),
        face([0.0, 0.0, -1.0], -low),
    ]
}

fn add(brushes: &mut AddedBrushes, low: f32, high: f32) -> BrushId {
    let made = brushes.insert(Contents::SOLID, cube(low, high), &mut Vec::new());
    made.unwrap().id
}

// spec FTEBI-45.2: a brush has the box of its corners, and the faces that it does not need are
// left out.
#[test]
fn a_brush_keeps_the_faces_that_it_needs() {
    let mut brushes = AddedBrushes::default();
    let mut faces = cube(8.0, 24.0);
    faces.push(face([1.0, 0.0, 0.0], 24.0));
    faces.push(face([0.0, 0.0, 1.0], 90.0));
    let mut told = Vec::new();
    let brush = brushes.insert(Contents::SOLID, faces, &mut told).unwrap();
    assert_eq!(
        brush.bounds,
        Bounds::new(Vec3::splat(8.0), Vec3::splat(24.0))
    );
    assert_eq!(told, [LeftOut::Duplicate, LeftOut::Redundant]);
}

// spec FTEBI-45.2: three faces do not close a brush.
#[test]
fn an_open_brush_is_not_added() {
    let mut brushes = AddedBrushes::default();
    let mut faces = cube(8.0, 24.0);
    faces.truncate(3);
    let made = brushes.insert(Contents::SOLID, faces, &mut Vec::new());
    assert_eq!(made.map(|brush| brush.id), Err(NotClosed));
    assert!(brushes.list.is_empty());
}

// spec FTEBI-45.2: no brush has the number of one before it, and the numbers start again only
// after 24 bits, where the ones in use are passed over.
#[test]
fn a_number_is_used_once() {
    let mut brushes = AddedBrushes::default();
    let first = add(&mut brushes, 0.0, 8.0);
    brushes.remove(first).unwrap();
    assert_eq!(add(&mut brushes, 0.0, 8.0), BrushId(2));
    brushes.last_id = 0x0100_0001;
    assert_eq!(add(&mut brushes, 0.0, 8.0), BrushId(3));
}

// spec FTEBI-45.3: the last brush takes the place of one that is removed.
#[test]
fn the_last_brush_fills_the_gap() {
    let mut brushes = AddedBrushes::default();
    let ids = [0.0, 8.0, 16.0].map(|low| add(&mut brushes, low, low + 4.0));
    let [first, second, third] = ids;
    brushes.remove(first).unwrap();
    let left: Vec<BrushId> = brushes.list.iter().map(|brush| brush.id).collect();
    assert_eq!(left, [third, second]);
    assert_eq!(brushes.remove(first), None);
}

// spec FTEBI-45.9: a point is in a brush up to its faces.
#[test]
fn a_point_is_in_a_brush_up_to_its_faces() {
    let mut brushes = AddedBrushes::default();
    add(&mut brushes, 0.0, 8.0);
    let at = |x: f32| brushes.contents(Vec3::new(x, 4.0, 4.0));
    assert_eq!(at(8.0), Contents::SOLID);
    assert_eq!(at(8.5), Contents::EMPTY);
}

fn point(x: f32, z: f32) -> PatchPoint {
    [x, 0.0, z, 1.0, 1.0, 1.0, 1.0, x, 0.0]
}

/// A patch whose rows are all one curve of this height.
fn arch(height: f32) -> Grid {
    let row = [point(0.0, 0.0), point(64.0, height), point(128.0, 0.0)];
    Grid {
        width: 3,
        height: 3,
        points: [row; 3].concat(),
    }
}

// spec FTEBI-45.8: the higher a curve is, the more it is halved, and `r_subdivisions` says how far
// from it a straight line may be.
#[test]
fn a_curve_is_halved_until_it_is_smooth() {
    let smooth = Pieces([-1, -1]);
    let width = |height: f32, coarseness: f32| arch(height).mesh(smooth, coarseness).unwrap().width;
    assert_eq!(width(0.0, 2.0), 2);
    assert!(width(64.0, 2.0) > width(8.0, 2.0));
    assert!(width(64.0, 1.0) > width(64.0, 15.0));
    // The setting is kept from 1 to 15.
    assert_eq!(width(64.0, 0.0), width(64.0, 1.0));
    assert_eq!(width(64.0, 99.0), width(64.0, 15.0));
}

// spec FTEBI-45.8: a mesh of more corners than ours works out is not made.
#[test]
fn a_mesh_of_too_many_corners_is_not_made() {
    let mesh = arch(8.0).mesh(Pieces([i16::MAX, i16::MAX]), 2.0);
    assert_eq!(mesh, None);
}

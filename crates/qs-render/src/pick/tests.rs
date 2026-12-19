// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use super::{intersect, transform};
use crate::camera::Camera;
use crate::camera::Degrees;
use crate::look::Look;
use crate::mesh::tests::{MapSpec, bsp, palette, samples};
use crate::mesh::{MapMesh, MeshBuilder, Placement};
use qs_units::Vec3;

/// The test map's one face, 64 by 32 in the z = 0 plane, as the world, and the same face
/// again as a second model placed 10 units up.
fn two_floors() -> MapMesh {
    let lighting = samples(&[50]);
    let world = bsp(&MapSpec::default(), &lighting);
    let palette = palette();
    let mut builder = MeshBuilder::new(&palette, Look::GlQuake);
    let raised = Placement {
        origin: Vec3::new(0.0, 0.0, 10.0),
        ..Placement::WORLD
    };
    builder.add(&world, &[Placement::WORLD, raised]).unwrap();
    builder.finish()
}

const DOWN: Vec3 = Vec3::new(0.0, 0.0, -1.0);

#[test]
fn a_ray_hits_the_nearest_surface_where_it_is_drawn() {
    let mesh = two_floors();
    let hit = mesh.pick(Vec3::new(16.0, 8.0, 100.0), DOWN, &[]).unwrap();
    assert_eq!(hit.model.get(), 1, "the raised floor is nearer");
    assert_eq!(hit.texture.get(), 0);
    assert_eq!(hit.distance, 90.0);
    assert_eq!(hit.point, Vec3::new(16.0, 8.0, 10.0));
    assert_eq!(hit.triangle % 3, 0);
    // From below, the world's floor is nearer, hit from its back.
    let from_below = mesh
        .pick(Vec3::new(16.0, 8.0, -5.0), Vec3::new(0.0, 0.0, 1.0), &[])
        .unwrap();
    assert_eq!((from_below.model.get(), from_below.distance), (0, 5.0));
    // Matrices given for this frame place the models: the second moved out of the way.
    let moved = Placement {
        origin: Vec3::new(500.0, 0.0, 10.0),
        ..Placement::WORLD
    };
    let now = [Placement::WORLD.matrix(), moved.matrix()];
    let hit = mesh.pick(Vec3::new(16.0, 8.0, 100.0), DOWN, &now).unwrap();
    assert_eq!((hit.model.get(), hit.distance), (0, 100.0));
    let hit = mesh.pick(Vec3::new(516.0, 8.0, 100.0), DOWN, &now).unwrap();
    assert_eq!(hit.model.get(), 1);
}

#[test]
fn a_ray_that_misses_or_points_away_hits_nothing() {
    let mesh = two_floors();
    assert_eq!(
        mesh.pick(Vec3::new(100.0, 8.0, 100.0), DOWN, &[]),
        None,
        "beside the floor"
    );
    assert_eq!(
        mesh.pick(Vec3::new(16.0, 8.0, 100.0), Vec3::new(0.0, 0.0, 1.0), &[]),
        None,
        "away"
    );
    assert_eq!(
        mesh.pick(Vec3::new(16.0, 8.0, 5.0), Vec3::new(1.0, 0.0, 0.0), &[]),
        None,
        "along it"
    );
    let empty = MeshBuilder::new(&palette(), Look::GlQuake).finish();
    assert_eq!(empty.pick(Vec3::ZERO, DOWN, &[]), None);
}

#[test]
fn a_triangle_is_hit_inside_and_on_its_edges_only() {
    let triangle = [
        Vec3::ZERO,
        Vec3::new(10.0, 0.0, 0.0),
        Vec3::new(0.0, 10.0, 0.0),
    ];
    let at = |x: f32, y: f32| intersect(Vec3::new(x, y, 1.0), DOWN, triangle);
    assert_eq!(at(1.0, 1.0), Some(1.0));
    assert_eq!(at(0.0, 0.0), Some(1.0), "a corner");
    assert_eq!(at(5.0, 5.0), Some(1.0), "the long edge");
    assert_eq!(at(-1.0, 1.0), None, "left of it");
    assert_eq!(at(1.0, -1.0), None, "below it");
    assert_eq!(at(6.0, 6.0), None, "past the long edge");
    assert_eq!(
        intersect(Vec3::new(1.0, 1.0, 0.0), DOWN, triangle),
        None,
        "on it, not in front"
    );
}

#[test]
fn the_camera_ray_goes_through_the_point_of_the_image() {
    // A narrower view: the edge of the image is 30 degrees off the centre.
    let mut narrow = Camera::new(Vec3::ZERO, Degrees::new(0.0));
    narrow.fov_x = Degrees::new(60.0);
    let (_, edge) = narrow.ray(1.0, [1.0, 0.0]);
    let angle = edge.y().atan2(edge.x()).to_degrees();
    assert!((angle + 30.0).abs() < 1e-3, "{angle}");
    let camera = Camera::new(Vec3::new(1.0, 2.0, 3.0), Degrees::new(0.0));
    let (origin, centre) = camera.ray(1.0, [0.0, 0.0]);
    assert_eq!(origin, Vec3::new(1.0, 2.0, 3.0));
    assert_eq!(centre, Vec3::new(1.0, 0.0, 0.0), "straight ahead at yaw 0");
    // fov 90: the right edge is 45 degrees right, which is -y in Quake's axes.
    let (_, right) = camera.ray(1.0, [1.0, 0.0]);
    let half = std::f32::consts::FRAC_1_SQRT_2;
    assert!(
        (right.x() - half).abs() < 1e-6 && (right.y() + half).abs() < 1e-6,
        "{right:?}"
    );
    // A wide image is as wide but less tall: the top edge of a 2:1 image is less steep.
    let (_, top) = camera.ray(2.0, [0.0, 1.0]);
    assert!(top.z() > 0.0 && top.z() < half, "{top:?}");
    assert!((top.dot(top) - 1.0).abs() < 1e-6, "a unit vector");
}

#[test]
fn a_tie_goes_to_the_surface_drawn_first() {
    let lighting = samples(&[50]);
    let world = bsp(&MapSpec::default(), &lighting);
    let palette = palette();
    let mut builder = MeshBuilder::new(&palette, Look::GlQuake);
    builder
        .add(&world, &[Placement::WORLD, Placement::WORLD])
        .unwrap();
    let mesh = builder.finish();
    let hit = mesh.pick(Vec3::new(16.0, 8.0, 100.0), DOWN, &[]).unwrap();
    assert_eq!(
        hit.model.get(),
        0,
        "the world, before the entity in the same place"
    );
}

#[test]
fn a_slanted_ray_hits_where_it_crosses() {
    let mesh = two_floors();
    // From (0, 0, 20) towards (20, 10, 0): it crosses z = 10 half way, at (10, 5).
    let length = (20.0_f32 * 20.0 + 10.0 * 10.0 + 20.0 * 20.0).sqrt();
    let direction = Vec3::new(20.0 / length, 10.0 / length, -20.0 / length);
    let hit = mesh
        .pick(Vec3::new(0.0, 0.0, 20.0), direction, &[])
        .unwrap();
    assert_eq!(hit.model.get(), 1);
    let [x, y, z] = hit.point.get();
    assert!((x - 10.0).abs() < 1e-4 && (y - 5.0).abs() < 1e-4 && (z - 10.0).abs() < 1e-4);
}

#[test]
fn transform_moves_a_point_by_a_column_major_matrix() {
    // A column-major matrix: x to y, y to z, z to x, then moved by (10, 20, 30).
    let matrix = [
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [1.0, 0.0, 0.0, 0.0],
        [10.0, 20.0, 30.0, 1.0],
    ];
    assert_eq!(
        transform(&matrix, [1.0, 2.0, 3.0]),
        Vec3::new(13.0, 21.0, 32.0)
    );
}

#[test]
fn a_ray_along_a_triangle_misses_it() {
    let triangle = [
        Vec3::ZERO,
        Vec3::new(10.0, 0.0, 0.0),
        Vec3::new(0.0, 10.0, 0.0),
    ];
    assert_eq!(
        intersect(
            Vec3::new(-1.0, 1.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            triangle
        ),
        None
    );
    assert_eq!(
        intersect(
            Vec3::new(1.0, 1.0, 1.0),
            Vec3::new(0.0, 0.0, -1.0),
            triangle
        ),
        Some(1.0)
    );
}

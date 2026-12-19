// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use super::{KeepOn, ON_EPSILON, Part, Winding};
use crate::extended::vec::Plane;
use qs_units::DVec3;

fn square(z: f64) -> Winding {
    Winding::new(vec![
        DVec3::new(0.0, 0.0, z),
        DVec3::new(4.0, 0.0, z),
        DVec3::new(4.0, 4.0, z),
        DVec3::new(0.0, 4.0, z),
    ])
}

// spec QBSP-15.5: the area is the fan's half cross products summed; the centre is the mean point
#[test]
fn area_and_centre() {
    let w = square(1.0);
    assert_eq!(w.area(), 16.0);
    assert_eq!(w.center(), DVec3::new(2.0, 2.0, 1.0));
    assert_eq!(Winding::default().area(), 0.0);
    let b = w.bounds();
    assert_eq!(
        (b.mins(), b.maxs()),
        (DVec3::new(0.0, 0.0, 1.0), DVec3::new(4.0, 4.0, 1.0))
    );
    assert_eq!((w.len(), w.is_empty()), (4, false));
}

// spec QBSP-15.7: a plane's winding is a square of the extent each way, from the plane's point
// nearest the origin, in the corners' order; a winding's plane is its first three points'
#[test]
fn a_plane_gives_its_square() {
    let floor = Plane {
        normal: DVec3::new(0.0, 0.0, 1.0),
        dist: 8.0,
    };
    let w = Winding::from_plane(floor, 100.0).unwrap();
    // Up is x for a plane nearest z; right is up x normal, (0, -1, 0).
    assert_eq!(
        w.points(),
        [
            DVec3::new(100.0, 100.0, 8.0),
            DVec3::new(100.0, -100.0, 8.0),
            DVec3::new(-100.0, -100.0, 8.0),
            DVec3::new(-100.0, 100.0, 8.0)
        ]
    );
    let own = w.plane().unwrap();
    assert_eq!((own.normal, own.dist), (DVec3::new(0.0, 0.0, 1.0), 8.0));
    let wall = Plane {
        normal: DVec3::new(1.0, 0.0, 0.0),
        dist: 0.0,
    };
    let w = Winding::from_plane(wall, 10.0).unwrap();
    assert!(w.points().iter().all(|p| p.x() == 0.0));
    assert_eq!(w.area(), 400.0);
    let tilted = Plane {
        normal: DVec3::new(1.0, 2.0, 3.0).normalize().0,
        dist: 5.0,
    };
    let w = Winding::from_plane(tilted, 50.0).unwrap();
    assert!(
        w.points()
            .iter()
            .all(|p| tilted.distance_to(*p).abs() < 1e-9)
    );
    assert!(Winding::default().plane().is_none());
}

// spec QBSP-15.8: a winding across a plane is cut into both parts, an axial crossing exactly at
// the plane's distance; one wholly on a side stays whole; one on the plane goes behind unless
// kept on; a point on the plane goes to both
#[test]
fn clipping_cuts_at_the_plane() {
    let w = square(0.0);
    let x2 = Plane {
        normal: DVec3::new(1.0, 0.0, 0.0),
        dist: 2.0,
    };
    let (front, back) = w.clip(x2, ON_EPSILON, KeepOn::No);
    let (front, back) = (front.unwrap(), back.unwrap());
    assert!(front.points().iter().all(|p| p.x() >= 2.0));
    assert!(back.points().iter().all(|p| p.x() <= 2.0));
    assert_eq!(front.area() + back.area(), 16.0);
    assert!(front.points().contains(&DVec3::new(2.0, 0.0, 0.0)));
    let counts = w.counts(x2, ON_EPSILON);
    assert_eq!((counts.front, counts.back, counts.on), (2, 2, 0));
    assert_eq!(
        w.clone().clipped(x2, ON_EPSILON, KeepOn::No, Part::Front),
        Some(front)
    );
    assert_eq!(
        w.clone().clipped(x2, ON_EPSILON, KeepOn::No, Part::Back),
        Some(back)
    );
    let far = Plane {
        normal: DVec3::new(1.0, 0.0, 0.0),
        dist: 10.0,
    };
    assert_eq!(w.clip(far, ON_EPSILON, KeepOn::No), (None, Some(w.clone())));
    assert_eq!(
        w.clip(far.flipped(), ON_EPSILON, KeepOn::No),
        (Some(w.clone()), None)
    );
    let own = Plane {
        normal: DVec3::new(0.0, 0.0, 1.0),
        dist: 0.0,
    };
    assert_eq!(w.clip(own, ON_EPSILON, KeepOn::No), (None, Some(w.clone())));
    assert_eq!(
        w.clip(own, ON_EPSILON, KeepOn::Front),
        (Some(w.clone()), None)
    );
    let n = DVec3::new(1.0, 1.0, 0.0).normalize().0;
    let diagonal = Plane {
        normal: n,
        dist: n.x() * 4.0,
    };
    let (front, back) = w.clip(diagonal, ON_EPSILON, KeepOn::No);
    assert_eq!((front.unwrap().len(), back.unwrap().len()), (3, 3));
}

// spec QBSP-15.8: a point exactly `on_epsilon` from the plane, in front or behind, is on it
#[test]
fn a_point_at_the_epsilon_is_on_the_plane() {
    let w = Winding::new(vec![
        DVec3::new(2.5, 0.0, 0.0),
        DVec3::new(1.5, 0.0, 0.0),
        DVec3::new(2.0, 1.0, 0.0),
    ]);
    let x2 = Plane {
        normal: DVec3::new(1.0, 0.0, 0.0),
        dist: 2.0,
    };
    let counts = w.counts(x2, 0.5);
    assert_eq!((counts.front, counts.back, counts.on), (0, 0, 3));
}

// spec QBSP-15.8: the edge from the last point back to the first is cut too, its crossing point
// in both parts after the last point
#[test]
fn the_closing_edge_is_cut() {
    let w = Winding::new(vec![
        DVec3::new(0.0, 0.0, 0.0),
        DVec3::new(0.0, 4.0, 0.0),
        DVec3::new(4.0, 0.0, 0.0),
    ]);
    let x2 = Plane {
        normal: DVec3::new(1.0, 0.0, 0.0),
        dist: 2.0,
    };
    let (front, back) = w.clip(x2, ON_EPSILON, KeepOn::No);
    let (front, back) = (front.unwrap(), back.unwrap());
    assert_eq!(
        front.points(),
        [
            DVec3::new(2.0, 2.0, 0.0),
            DVec3::new(4.0, 0.0, 0.0),
            DVec3::new(2.0, 0.0, 0.0)
        ]
    );
    assert_eq!(
        back.points(),
        [
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(0.0, 4.0, 0.0),
            DVec3::new(2.0, 2.0, 0.0),
            DVec3::new(2.0, 0.0, 0.0)
        ]
    );
}

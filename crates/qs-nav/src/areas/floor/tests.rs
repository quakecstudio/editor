// SPDX-License-Identifier: GPL-3.0-or-later

//! Where a player gets on and off an entity. Moves made in a game are tested in `qs-tests`,
//! `navigation`.

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use qs_units::DVec3;

use crate::areas::floor::Floor;
use crate::areas::tests::{areas, cuboid, slab};

// spec NAV-5.2, NAV-5.4: of the top of an entity that goes far into the walls beside a doorway 40
// wide, a player gets on and off, and stands, only in the 8 units of the doorway where it fits
#[test]
fn an_entity_in_a_doorway_is_used_where_a_player_fits() {
    let level = areas(vec![
        slab(-256.0, 256.0, 0.0),
        cuboid([0.0, -256.0, 0.0], [32.0, 40.0, 200.0]),
        cuboid([0.0, 80.0, 0.0], [32.0, 256.0, 200.0]),
    ]);
    let corners = [
        [-16.0, -112.0],
        [48.0, -112.0],
        [48.0, 112.0],
        [-16.0, 112.0],
    ];
    let top = Floor {
        area: level.floors().first().unwrap().area,
        corners: corners.map(|[x, y]| DVec3::new(x, y, 40.0)).to_vec(),
    };
    let in_doorway = |at: DVec3| at.y() >= 56.0 && at.y() <= 64.0;
    let across: Vec<DVec3> = level.edges_of(&top).iter().map(|edge| edge.point).collect();
    assert!(!across.is_empty());
    assert!(across.iter().all(|&at| in_doorway(at)), "{across:?}");
    assert!(in_doorway(level.stand_point_on(&top).unwrap()));
    let in_wall = corners.map(|[x, y]| DVec3::new(x.clamp(0.0, 32.0), y.min(20.0), 40.0));
    let walled = Floor {
        corners: in_wall.to_vec(),
        ..top
    };
    assert_eq!(level.stand_point_on(&walled), None);
}

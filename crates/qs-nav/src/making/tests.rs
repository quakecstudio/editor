// SPDX-License-Identifier: GPL-3.0-or-later

//! The commands a move is made with, for a player put where each test wants it. The moves made in
//! a game are tested in `qs-tests`, `navigation`.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use std::collections::BTreeSet;

use qs_sim::Motion;
use qs_units::Vec3;

use super::{JUMP, Making, Mover};
use crate::areas::tests::{areas, slab};
use crate::moves::{Move, Travel};

/// A move of `travel` east from the start, up by `rise`, in a level that has such floors.
fn east(travel: Travel, rise: f32) -> Move {
    let level = areas(vec![slab(-256.0, 0.0, 0.0), slab(0.0, 256.0, 16.0)]);
    let floors = level.moves(&Motion::DECLARED)[0];
    Move {
        travel,
        start: Vec3::ZERO,
        end: Vec3::new(100.0, 0.0, rise),
        edge: 40.0,
        ..floors
    }
}

fn mover(at: [f32; 3], velocity: [f32; 3], on_ground: bool) -> Mover {
    Mover {
        at: Vec3::from_array(at),
        velocity: Vec3::from_array(velocity),
        on_ground,
        swims: false,
        motion: Motion::DECLARED,
    }
}

// spec NAV-3.3: in the air over the end's height it runs on while its speed brings it down by the end,
// and back when that would carry it more than 8 past; one that has yet to rise to a ledge runs on
#[test]
fn a_player_in_the_air_runs_back_when_it_would_fly_past() {
    let mut making = Making::new(east(Travel::Leap, 0.0));
    // From 64 up it falls for 0.4 seconds.
    let mut runs = |speed: f32, height: f32| {
        let me = mover([0.0, 0.0, height], [speed, 0.0, 0.0], false);
        making.command(&me).forward
    };
    assert!(runs(200.0, 64.0) > 0.0, "80 along of 100");
    assert!(runs(260.0, 64.0) > 0.0, "104 along: no more than 8 past");
    assert!(runs(320.0, 64.0) < 0.0, "128 along");
    assert!(runs(320.0, -40.0) > 0.0, "still under it");
}

// spec NAV-3.4: a jump is pressed on the ground under a ledge, not in two frames in a row nor in the
// air nor once up; a leap is pressed at the edge, and once
#[test]
fn a_jump_is_let_go_before_it_is_pressed_again() {
    let pressed = |making: &mut Making, at: [f32; 3], on_ground: bool| {
        making.command(&mover(at, [0.0; 3], on_ground)).buttons == JUMP
    };
    let mut jump = Making::new(east(Travel::Jump, 40.0));
    let under = [90.0, 0.0, 0.0];
    let presses = [(); 4].map(|()| pressed(&mut jump, under, true));
    assert_eq!(presses, [true, false, true, false]);
    assert!(!pressed(&mut jump, under, false), "in the air");
    assert!(!pressed(&mut jump, [90.0, 0.0, 40.0], true), "up");
    let mut leap = Making::new(east(Travel::Leap, 0.0));
    assert!(!pressed(&mut leap, [30.0, 0.0, 0.0], true), "short of it");
    assert!(pressed(&mut leap, [41.0, 0.0, 0.0], true), "at the edge");
    assert!(!pressed(&mut leap, [42.0, 0.0, 0.0], true));
    assert!(!pressed(&mut leap, [43.0, 0.0, 0.0], true), "once");
}

// spec NAV-3.2, NAV-3.5, NAV-3.7: a player goes to the start of a move over the floor it is on, then
// faces the end and runs; the move is made once it stands on the floor it goes to, not in the air over
// it nor by its edge
#[test]
fn a_move_is_made_on_the_floor_it_goes_to() {
    let level = areas(vec![slab(-256.0, 0.0, 0.0), slab(0.0, 256.0, 16.0)]);
    let up = |made: &&Move| made.end.z() > made.start.z() + 1.0;
    let step = level.moves(&Motion::DECLARED).iter().find(up).copied();
    let step = step.unwrap();
    let mut making = Making::from_floor(step);
    let [x, y, z] = step.start.get();
    let command = making.command(&mover([x, y - 50.0, z], [0.0; 3], true));
    assert!((command.angles[1] - 90.0).abs() < 0.01, "to the start");
    let command = making.command(&mover([x, y, z], [0.0; 3], true));
    assert!(command.angles[1].abs() < 0.01 && command.forward > 0.0);
    let end = step.end;
    let on = |x: f32, z: f32, on_ground: bool| {
        making.is_made(&level, &mover([x, y, z], [0.0; 3], on_ground))
    };
    assert!(on(end.x(), end.z(), true));
    assert!(on(end.x() + 60.0, end.z(), true), "anywhere on it");
    assert!(!on(end.x(), end.z(), false), "in the air");
    assert!(!on(x, z, true), "still on the first");
}

// spec NAV-2.5: between two floors there is one move of each way, the shortest
#[test]
fn there_is_one_move_of_each_way_between_two_floors() {
    let level = areas(vec![slab(-256.0, 0.0, 0.0), slab(120.0, 256.0, 0.0)]);
    let moves = level.moves(&Motion::DECLARED);
    let kinds: BTreeSet<_> = moves
        .iter()
        .map(|made| (made.from, made.to, made.travel))
        .collect();
    assert_eq!(kinds.len(), moves.len());
    let leaps = moves.iter().filter(|made| made.travel == Travel::Leap);
    let level_leaps = leaps.filter(|made| (made.end.z() - made.start.z()).abs() < 1.0);
    let shortest = level_leaps.map(Move::across).reduce(f32::min).unwrap();
    // The pit is 88 across between where the player's middle leaves one floor and comes to the other.
    assert!(shortest > 88.0 && shortest < 180.0, "{shortest}");
}

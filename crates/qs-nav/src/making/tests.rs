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
use crate::moves::{Move, Travel, proposed};

/// A move of `travel` east from the start, up by `rise`, in a level that has such floors.
fn east(travel: Travel, rise: f32) -> Move {
    let level = areas(vec![slab(-256.0, 0.0, 0.0), slab(0.0, 256.0, 16.0)]);
    let floors = proposed(&level, &Motion::DECLARED)[0];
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

// spec NAV-3.2, NAV-3.5: it faces the end and runs, and lets go within 3 of it at its height, by when
// the move is made; it is not made in the air
#[test]
fn a_player_lets_go_at_the_end() {
    let mut walk = Making::new(east(Travel::Walk, 0.0));
    let command = walk.command(&mover([100.0, -50.0, 0.0], [0.0; 3], true));
    assert!((command.angles[1] - 90.0).abs() < 0.01 && command.forward > 0.0);
    let there = mover([98.0, 0.0, 0.0], [0.0; 3], true);
    assert!(walk.command(&there).forward.abs() < 0.01);
    assert!(walk.is_made(&there));
    assert!(!walk.is_made(&mover([98.0, 0.0, 0.0], [0.0; 3], false)));
    assert!(!walk.is_made(&mover([80.0, 0.0, 0.0], [0.0; 3], true)));
    assert!(!walk.is_made(&mover([98.0, 0.0, 13.0], [0.0; 3], true)));
}

// spec NAV-2.5: between two floors there is one move of each way, the shortest
#[test]
fn there_is_one_move_of_each_way_between_two_floors() {
    let level = areas(vec![slab(-256.0, 0.0, 0.0), slab(120.0, 256.0, 0.0)]);
    let moves = proposed(&level, &Motion::DECLARED);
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

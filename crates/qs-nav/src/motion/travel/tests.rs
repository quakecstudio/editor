// SPDX-License-Identifier: GPL-3.0-or-later

//! The commands a move is made with, for a player put where each test wants it. The moves made in
//! a game are tested in `qs-tests`, `navigation`.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use std::collections::BTreeMap;

use qs_sim::{EdictNumber, Motion};
use qs_units::Vec3;

use super::{Footing, JUMP_BUTTON, Player, TravelState};
use crate::areas::tests::{areas, cuboid, slab};
use crate::motion::player::EACH_FRAME;
use crate::reachability::{Reachability, TravelType};

/// A move of `travel` east from the start, up by `rise`, in a level that has such floors.
fn east(travel: TravelType, rise: f32) -> Reachability {
    let level = areas(vec![slab(-256.0, 0.0, 0.0), slab(0.0, 256.0, 16.0)]);
    let floors = level.reachabilities(&Motion::DECLARED)[0];
    Reachability {
        travel_type: travel,
        start: Vec3::ZERO,
        end: Vec3::new(100.0, 0.0, rise),
        takeoff: 40.0,
        ..floors
    }
}

fn mover(at: [f32; 3], velocity: [f32; 3], on_ground: bool) -> Player {
    Player {
        position: Vec3::from_array(at),
        velocity: Vec3::from_array(velocity),
        on_ground,
        platform: None,
        platform_position: None,
        is_swimming: false,
        motion: Motion::DECLARED,
        command: EACH_FRAME,
    }
}

// spec NAV-4.4: a player that has no move to make yet runs against its slide until it is slow
#[test]
fn a_player_that_thinks_stops() {
    let level = areas(vec![slab(-256.0, 0.0, 0.0), slab(0.0, 256.0, 16.0)]);
    let sliding = mover([0.0; 3], [0.0, 320.0, 0.0], true).brake_command(&level);
    assert!((sliding.angles[1] + 90.0).abs() < 0.01 && sliding.forward > 0.0);
    let slow = mover([0.0; 3], [0.0, 50.0, 0.0], true).brake_command(&level);
    assert_eq!(slow, qs_sim::UserCmd::default());
}

// spec NAV-4.11: a player that flies runs against the way that it goes across, however fast it
// falls
#[test]
fn a_player_that_flies_goes_against_its_flight() {
    let level = areas(vec![slab(-256.0, 256.0, 0.0)]);
    let [slow, fast] = [0.0, -600.0].map(|down| {
        let me = mover([0.0; 3], [30.0, 0.0, down], false);
        me.brake_command(&level)
    });
    assert_eq!(slow, qs_sim::UserCmd::default(), "it hardly flies");
    assert!((fast.angles[1].abs() - 180.0).abs() < 0.01 && fast.forward > 0.0);
    assert!(fast.forward < 320.0, "{}", fast.forward);
}

// spec NAV-4.4: a player that thinks in water faces where no wall is near
#[test]
fn a_player_in_water_faces_away_from_a_wall() {
    let level = areas(vec![
        slab(-256.0, 256.0, 0.0),
        cuboid([40.0, -256.0, 0.0], [60.0, 256.0, 256.0]),
    ]);
    let yaw = |x: f32| {
        let mut me = mover([x, 0.0, 100.0], [0.0; 3], false);
        me.is_swimming = true;
        me.brake_command(&level).angles[1]
    };
    assert!(yaw(0.0).abs() < 1.0, "the wall is far off");
    assert!((yaw(20.0) - 90.0).abs() < 1.0, "{}", yaw(20.0));
}

// spec NAV-3.3: in the air over the end's height it runs on while its speed brings it down by the
// end, and back when that would carry it past, by no more than takes off what is too much; one that
// has yet to rise to a ledge runs on
#[test]
fn a_player_in_the_air_runs_back_when_it_would_fly_past() {
    let mut attempt = TravelState::new(east(TravelType::Leap, 0.0));
    // From 64 up it falls for 0.4 seconds.
    let mut runs = |speed: f32, height: f32| {
        let me = mover([0.0, 0.0, height], [speed, 0.0, 0.0], false);
        attempt.steer(&me, Footing::Elsewhere).forward
    };
    assert!(runs(200.0, 64.0) > 0.0, "80 along of 100");
    // It falls 0.393 seconds, as the first frame takes its whole share of the gravity. So it is 5.6
    // a second too fast, and a frame at 10 times what it asks for takes that off with 40.
    let back = runs(260.0, 64.0);
    assert!((back + 40.3).abs() < 1.0, "{back}");
    let back = runs(500.0, 64.0);
    assert!(
        (back + 400.0).abs() < 1.0,
        "200 along, as fast as it can: {back}"
    );
    assert!(runs(320.0, -40.0) > 0.0, "still under it");
}

// spec NAV-3.4: a jump is held on the ground under a ledge until the player is off it, and pressed
// neither in the air nor once up; a leap is pressed in the last frame before the edge, and once
#[test]
fn a_jump_is_held_until_the_player_is_off_the_ground() {
    let pressed = |attempt: &mut TravelState, at: [f32; 3], on_ground: bool| {
        attempt
            .steer(&mover(at, [0.0; 3], on_ground), Footing::Elsewhere)
            .buttons
            == JUMP_BUTTON
    };
    let mut jump = TravelState::new(east(TravelType::BarrierJump, 40.0));
    let under = [90.0, 0.0, 0.0];
    assert!([(); 4].map(|()| pressed(&mut jump, under, true)) == [true; 4]);
    assert!(!pressed(&mut jump, under, false), "in the air");
    assert!(!pressed(&mut jump, [90.0, 0.0, 40.0], true), "up");
    let mut leap = TravelState::new(east(TravelType::Leap, 0.0));
    assert!(!pressed(&mut leap, [30.0, 0.0, 0.0], true), "short of it");
    assert!(pressed(&mut leap, [41.0, 0.0, 0.0], true), "at the edge");
    assert!(pressed(&mut leap, [42.0, 0.0, 0.0], true), "not off it yet");
    assert!(!pressed(&mut leap, [46.0, 0.0, 8.0], false), "in the air");
    assert!(!pressed(&mut leap, [50.0, 0.0, 0.0], true), "once");
    // At 288 a second it runs 4 in a frame.
    let runs = |x: f32| {
        let mut leap = TravelState::new(east(TravelType::Leap, 0.0));
        let me = mover([x, 0.0, 0.0], [288.0, 0.0, 0.0], true);
        leap.steer(&me, Footing::Elsewhere).buttons == JUMP_BUTTON
    };
    assert!(!runs(35.0), "a frame more on the ground");
    assert!(runs(37.0), "the last one");
    let mut aside = TravelState::new(east(TravelType::Leap, 0.0));
    let me = mover([20.0, 6.0, 0.0], [288.0, 0.0, 0.0], true);
    let command = aside.steer(&me, Footing::DepartureEdge);
    assert!(
        command.buttons == JUMP_BUTTON,
        "the floor ends sooner there"
    );
}

// spec NAV-3.7: a player at the start of a leap stops first when it slides to a side or back, and
// runs on when it slides the way that it leaps; it runs on too when it is to walk
#[test]
fn a_leap_begins_with_no_slide_aside() {
    let slides = |travel, velocity| {
        let attempt = TravelState::from_floor(east(travel, 0.0));
        attempt.is_sliding_aside(&mover([0.0; 3], velocity, true))
    };
    assert!(slides(TravelType::Leap, [100.0, 61.0, 0.0]));
    assert!(slides(TravelType::Leap, [-61.0, 0.0, 0.0]));
    assert!(!slides(TravelType::Leap, [320.0, 59.0, 0.0]));
    assert!(!slides(TravelType::Walk, [0.0, 320.0, 0.0]));
    let mut short = east(TravelType::Leap, 0.0);
    short.takeoff = 23.0;
    let me = mover([0.0; 3], [0.0, 320.0, 0.0], true);
    assert!(
        !TravelState::from_floor(short).is_sliding_aside(&me),
        "no run-up"
    );
    let mut begun = TravelState::from_floor(east(TravelType::Leap, 0.0));
    begun.stage = super::Stage::Travelling;
    assert!(!begun.is_sliding_aside(&mover([0.0; 3], [0.0, 320.0, 0.0], true)));
}

// spec NAV-3.2, NAV-3.5, NAV-3.7: a player goes to the start of a move over the floor it is on,
// then faces the end and runs; the move is made once it stands on the floor it goes to, not in the
// air over it nor by its edge
#[test]
fn a_move_is_made_on_the_floor_it_goes_to() {
    let level = areas(vec![slab(-256.0, 0.0, 0.0), slab(0.0, 256.0, 16.0)]);
    let up = |reach: &&Reachability| reach.end.z() > reach.start.z() + 1.0;
    let step = level
        .reachabilities(&Motion::DECLARED)
        .iter()
        .find(up)
        .copied();
    let step = step.unwrap();
    let mut attempt = TravelState::from_floor(step);
    let [x, y, z] = step.start.get();
    let short = mover([x, y - 50.0, z], [0.0; 3], true);
    let command = attempt.run_to_start_command(&short, || false).unwrap();
    assert!((command.angles[1] - 90.0).abs() < 0.01, "to the start");
    let there = mover([x, y, z], [0.0; 3], true);
    assert_eq!(attempt.run_to_start_command(&there, || false), None);
    let command = attempt.steer(&there, Footing::Elsewhere);
    assert!(command.angles[1].abs() < 0.01 && command.forward > 0.0);
    let end = step.end;
    let on = |x: f32, z: f32| attempt.ends_at(level.place_at(Vec3::new(x, y, z)));
    assert!(on(end.x(), end.z()));
    assert!(on(end.x() + 60.0, end.z()), "anywhere on it");
    assert!(!on(end.x(), end.z() + 30.0), "in the air");
    assert!(!on(x, z), "still on the first");
}

// spec NAV-2.5: between two floors there are at most three moves of each way, the shortest, and
// none starts by another
#[test]
fn there_are_three_moves_of_each_way_between_two_floors() {
    let level = areas(vec![slab(-256.0, 0.0, 0.0), slab(120.0, 256.0, 0.0)]);
    let reachabilities = level.reachabilities(&Motion::DECLARED);
    let mut kinds: BTreeMap<_, Vec<Reachability>> = BTreeMap::new();
    for reach in reachabilities {
        let kind = (reach.from, reach.to, reach.travel_type);
        kinds.entry(kind).or_default().push(reach);
    }
    assert!(kinds.values().any(|kind| kind.len() == 3));
    for kind in kinds.values() {
        assert!(kind.len() <= 3, "{kind:?}");
        for (n, one) in kind.iter().enumerate() {
            let apart = |other: &Reachability| (one.start - other.start).length() >= 16.0;
            assert!(kind.iter().skip(n + 1).all(apart), "{kind:?}");
        }
    }
    let leaps = kinds.values().flatten().filter(|reach| {
        reach.travel_type == TravelType::Leap && (reach.end.z() - reach.start.z()).abs() < 1.0
    });
    let shortest = leaps.map(Reachability::across).reduce(f32::min).unwrap();
    // The pit is 88 across between where the player's middle leaves one floor and comes to the
    // other.
    assert!(shortest > 88.0 && shortest < 180.0, "{shortest}");
}

// spec NAV-2.3: a floor 40 wide between walls meets the middle of one 512 wide, between two of the
// points that moves are proposed from on the wide one's edge, and a player goes both ways
#[test]
fn a_narrow_way_is_proposed_both_in_and_out() {
    // The player's middle has 8 to go along, from y 4 to 12, past the wide floor's points at 0 and
    // 48.
    let level = areas(vec![
        slab(-256.0, 0.0, 0.0),
        cuboid([0.0, -256.0, -256.0], [256.0, -12.0, 256.0]),
        cuboid([0.0, 28.0, -256.0], [256.0, 256.0, 256.0]),
        cuboid([0.0, -12.0, -256.0], [256.0, 28.0, 8.0]),
    ]);
    let (wide, narrow) = (
        level.place_at(Vec3::new(-100.0, 0.0, 25.0)).unwrap(),
        level.place_at(Vec3::new(100.0, 8.0, 33.0)).unwrap(),
    );
    assert_ne!(wide, narrow);
    let reachabilities = level.reachabilities(&Motion::DECLARED);
    let goes = |from, to| {
        let mut ways = reachabilities.iter().map(|reach| (reach.from, reach.to));
        ways.any(|way| way == (from, to))
    };
    assert!(goes(narrow, wide), "out");
    assert!(goes(wide, narrow), "in");
}

// spec NAV-3.9: near the end of its move a player stops once it is on the floor that the move goes
// to, and runs on while it is still on the one it came from
#[test]
fn a_player_stops_on_the_floor_it_goes_to_and_not_short_of_it() {
    let reach = east(TravelType::Walk, 0.0);
    let near = mover([96.0, 0.0, 0.0], [0.0; 3], true);
    let runs = |footing| TravelState::new(reach).steer(&near, footing).forward;
    assert!(runs(Footing::Elsewhere) > 0.0);
    assert!(runs(Footing::Destination).abs() < 1.0);
}

// spec NAV-3.7: a player that has gone by the start of a walk, near it, does not turn back for it;
// one that has yet to come there, is far aside of it, or is to run at a leap, does
#[test]
fn a_player_does_not_turn_back_for_a_start_that_it_has_passed() {
    let goes_there = |travel, at: [f32; 3]| {
        let mut attempt = TravelState::from_floor(east(travel, 0.0));
        let me = mover(at, [0.0; 3], true);
        attempt.run_to_start_command(&me, || false).is_some()
    };
    assert!(!goes_there(TravelType::Walk, [20.0, 10.0, 0.0]));
    assert!(!goes_there(TravelType::WalkOffLedge, [20.0, 10.0, 0.0]));
    assert!(
        goes_there(TravelType::Walk, [-20.0, 10.0, 0.0]),
        "short of it"
    );
    assert!(goes_there(TravelType::Walk, [20.0, 40.0, 0.0]), "far aside");
    assert!(
        goes_there(TravelType::Leap, [20.0, 10.0, 0.0]),
        "a run at it"
    );
}

// spec NAV-5.7: a player that something carries goes to the middle of it, and stands there; one
// that nothing carries stands where it is
#[test]
fn a_carried_player_goes_to_the_middle_of_what_carries_it() {
    let carried = |x: f32| Player {
        platform: Some(EdictNumber::new(5)),
        platform_position: Some(Vec3::new(64.0, 0.0, -90.0)),
        ..mover([x, 0.0, 0.0], [0.0; 3], true)
    };
    let command = carried(130.0).wait_command();
    assert!(command.forward > 0.0 && (command.angles[1].abs() - 180.0).abs() < 0.1);
    assert!(carried(70.0).wait_command().forward.abs() < 1.0);
    let alone = mover([130.0, 0.0, 0.0], [0.0; 3], true);
    assert!(alone.wait_command().forward.abs() < 1.0);
}

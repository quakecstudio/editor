// SPDX-License-Identifier: GPL-3.0-or-later

//! How high a ledge a player gets onto with a jump (L-77): id's `PlayerJump`, as
//! `water_escape.rs` ports it, whose
//! `self.velocity_z = self.velocity_z + 270` lifts a player on the ground, run in `qs-sim` on
//! ledges compiled by `qs-map-bsp` at each height, the player running into the ledge with jump
//! held; and how wide a gap a running jump clears, the player running at it and jumping at its
//! edge. The playability check of a map (`qs_map_gen::playable`) takes a player's jump as
//! [`qs_map_gen::playable::JUMP`] and [`qs_map_gen::playable::LEAP`].

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use qs_units::{DBounds, DVec3};
use std::rc::Rc;

use qc_progs::Progs;
use qs_bsp::{Bsp, BspLoader};
use qs_map::{Brush, Item, MapFile};
use qs_map_gen::playable::{JUMP, Jumps, LEAP};
use qs_sim::{LoadOptions, UserCmd, World};

use crate::shape_stairs::{EYE, FRAME};
use crate::water_escape::{progs, surface};

/// How far ahead of the player start the ledge's face is: just past the player's box, 16
/// across from its origin.
const FACE: f64 = 17.0;
/// How long the player has to get onto the ledge: three seconds of frames.
const FRAMES: usize = 216;
/// The frames the jump is released for first, so that `PlayerPreThink` sets
/// `FL_JUMPRELEASED` and `PlayerJump` takes the press after it.
const RELEASED: usize = 2;
/// The heights of ledge tried, every unit.
const LEDGES: std::ops::RangeInclusive<u32> = 30..=60;

/// A floor with a ledge `height` high across it, its face [`FACE`] east of the player start.
fn ledge(height: f64) -> Vec<u8> {
    let mut file = MapFile::parse(
        b"{\n\"classname\" \"worldspawn\"\n}\n\
          {\n\"classname\" \"info_player_start\"\n\"origin\" \"0 0 24\"\n}\n",
    )
    .unwrap();
    let rock = surface("rock");
    let cuboid = |min: [f64; 3], max: [f64; 3]| {
        Brush::cuboid(
            DBounds::new(DVec3::from_array(min), DVec3::from_array(max)),
            &rock,
        )
        .unwrap()
    };
    let brushes = [
        cuboid([-256.0, -128.0, -16.0], [256.0, 128.0, 0.0]),
        cuboid([FACE, -128.0, 0.0], [256.0, 128.0, height]),
    ];
    file.entities[0]
        .items
        .extend(brushes.into_iter().map(Item::Brush));
    file.to_bytes()
}

/// Whether a player against a ledge `height` high, running into it with jump held, stands on
/// it within [`FRAMES`].
fn jumps_onto(height: f64) -> bool {
    let compiled = qs_map_bsp::Compiler::default()
        .compile(&ledge(height), None)
        .unwrap();
    let bytes: &'static [u8] = Box::leak(compiled.bsp.into_boxed_slice());
    let bsp = Bsp::read(bytes, BspLoader::default()).unwrap();
    let progs_bytes = progs();
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut world = World::load(
        &progs,
        "ledge",
        &bsp,
        Rc::new(|_: &str| None),
        LoadOptions::default(),
    )
    .unwrap();
    world.settle(&progs).unwrap();
    world.connect(&progs).unwrap();
    let run = UserCmd {
        forward: 320.0,
        ..UserCmd::default()
    };
    // On the ledge the origin is 24 above its top and the eye 22 above that.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the ledges are whole units"
    )]
    let on_top = (height as f32) + 24.0 + EYE - 1.0;
    for frame in 0..FRAMES {
        let buttons = if frame < RELEASED { 0 } else { 2 };
        world.set_command(qs_sim::ClientId::FIRST, UserCmd { buttons, ..run });
        world.frame(&progs, FRAME).unwrap();
        let (eye, _) = world.player_view(qs_sim::ClientId::FIRST).unwrap();
        if f64::from(eye.x()) > FACE + 16.0 && eye.z() > on_top {
            return true;
        }
    }
    false
}

// No spec statement: L-77, a jump (PlayerJump's 270 up, under sv_gravity 800, PHYS-8) takes
// a player onto a ledge up to JUMP high and not onto one a unit higher, and onto every ledge
// lower
#[test]
fn a_jump_gets_onto_a_ledge_up_to_jump_and_not_higher() {
    let climbed: Vec<u32> = LEDGES.filter(|&h| jumps_onto(f64::from(h))).collect();
    let highest = climbed.iter().copied().max().unwrap();
    assert_eq!(
        f64::from(highest),
        f64::from(JUMP),
        "ledges climbed: {climbed:?}"
    );
    let lowest = *LEDGES.start();
    assert_eq!(
        climbed,
        (lowest..=highest).collect::<Vec<_>>(),
        "every lower ledge is climbed too"
    );
}

/// How far back from a gap's edge the player starts, to be running at full speed there.
const RUN_UP: f64 = 256.0;
/// The widths of gap tried, every 4 units.
const GAPS: std::ops::RangeInclusive<u32> = 32..=64;
const GAP_STEP: f64 = 4.0;

/// A floor with a gap `width` wide across it, a pit below, its near edge at x 0, the player
/// start [`RUN_UP`] back from it and its far side `rise` higher, or lower when `rise` is below 0.
/// A `lintel`, when there is one, is a wall 4 thick over the gap from its first height up, its far
/// face its second short of the far side.
fn gap(width: f64, rise: f64, lintel: Option<(f64, f64)>) -> Vec<u8> {
    let mut file = MapFile::parse(
        format!(
            "{{\n\"classname\" \"worldspawn\"\n}}\n\
             {{\n\"classname\" \"info_player_start\"\n\"origin\" \"{} 0 24\"\n}}\n",
            -RUN_UP
        )
        .as_bytes(),
    )
    .unwrap();
    let rock = surface("rock");
    let cuboid = |min: [f64; 3], max: [f64; 3]| {
        Brush::cuboid(
            DBounds::new(DVec3::from_array(min), DVec3::from_array(max)),
            &rock,
        )
        .unwrap()
    };
    let brushes = [
        cuboid([-512.0, -128.0, -528.0], [512.0 + width, 128.0, -512.0]),
        cuboid([-512.0, -128.0, -16.0], [0.0, 128.0, 0.0]),
        cuboid(
            [width, -128.0, rise.min(0.0) - 16.0],
            [512.0 + width, 128.0, rise],
        ),
    ];
    file.entities[0]
        .items
        .extend(brushes.into_iter().map(Item::Brush));
    if let Some((lintel, short)) = lintel {
        let wall = cuboid(
            [width - short - 4.0, -128.0, lintel],
            [width - short, 128.0, 512.0],
        );
        file.entities[0].items.push(Item::Brush(wall));
    }
    file.to_bytes()
}

/// Whether a player running at a gap `width` wide, and jumping as its box's middle reaches the
/// edge, lands on the far side, `rise` higher.
fn leaps(width: f64, rise: f32) -> bool {
    leaps_from(width, rise, None, 16.0)
}

/// Whether a player running at a gap `width` wide, with a `lintel` over its far side, and jumping
/// once its middle is past x `jump_at`, lands on the far side, `rise` higher.
fn leaps_from(width: f64, rise: f32, lintel: Option<(f64, f64)>, jump_at: f64) -> bool {
    let compiled = qs_map_bsp::Compiler::default()
        .compile(&gap(width, f64::from(rise), lintel), None)
        .unwrap();
    let bytes: &'static [u8] = Box::leak(compiled.bsp.into_boxed_slice());
    let bsp = Bsp::read(bytes, BspLoader::default()).unwrap();
    let progs_bytes = progs();
    let progs = Progs::read(&progs_bytes).unwrap();
    let mut world = World::load(
        &progs,
        "gap",
        &bsp,
        Rc::new(|_: &str| None),
        LoadOptions::default(),
    )
    .unwrap();
    world.settle(&progs).unwrap();
    world.connect(&progs).unwrap();
    for _ in 0..FRAMES {
        let (eye, _) = world.player_view(qs_sim::ClientId::FIRST).unwrap();
        // Jump from the last moment the box still stands on the edge, its back 16 short of it,
        // or from `jump_at`.
        let buttons = if f64::from(eye.x()) >= jump_at - GAP_STEP {
            2
        } else {
            0
        };
        world.set_command(
            qs_sim::ClientId::FIRST,
            UserCmd {
                forward: 320.0,
                buttons,
                ..UserCmd::default()
            },
        );
        world.frame(&progs, FRAME).unwrap();
        let (eye, _) = world.player_view(qs_sim::ClientId::FIRST).unwrap();
        if f64::from(eye.x()) > width + 16.0 && eye.z() > rise + 24.0 + EYE - 1.0 {
            return true;
        }
        if eye.z() < rise.min(0.0) {
            return false;
        }
    }
    false
}

// No spec statement: L-77, a running jump (PlayerJump's 270 up at sv_maxspeed 320, under
// sv_gravity 800, PHYS-9.2, PHYS-6.4) clears a gap up to LEAP wide and not one wider
#[test]
fn a_running_jump_clears_a_gap_up_to_leap_and_not_wider() {
    let cleared: Vec<u32> = GAPS
        .filter(|&g| leaps(f64::from(g) * GAP_STEP, 0.0))
        .collect();
    let widest = cleared.iter().copied().max().unwrap();
    assert_eq!(
        f64::from(widest) * GAP_STEP,
        f64::from(LEAP),
        "gaps cleared: {cleared:?}"
    );
    assert_eq!(
        cleared,
        (*GAPS.start()..=widest).collect::<Vec<_>>(),
        "every narrower gap is cleared too"
    );
}

// spec BOT-2.4: a running jump clears a gap as wide as `Jumps::onto` says onto a far side 8 to 40
// higher, and not one 8 wider; none is leapt onto a ledge higher than a jump gets onto
#[test]
fn a_running_jump_onto_higher_ground_clears_less() {
    assert_eq!(Jumps::measured(JUMP).onto(0.0), Some(LEAP));
    assert_eq!(Jumps::measured(JUMP).onto(JUMP + 1.0), None);
    for rise in [8.0, 16.0, 24.0, 32.0, 40.0] {
        let widest = f64::from(Jumps::measured(JUMP).onto(rise).unwrap());
        let cleared = (widest / GAP_STEP).floor() * GAP_STEP;
        assert!(leaps(cleared, rise), "{rise} up: {cleared}");
        assert!(!leaps(cleared + 8.0, rise), "{rise} up: {cleared} and 8");
    }
}

// spec BOT-2.30: a running jump clears a gap as wide as `Jumps::onto` says onto a far side 40 to 200
// lower, wider than LEAP, and not one 8 wider
#[test]
fn a_running_jump_onto_lower_ground_clears_more() {
    for rise in [-40.0, -100.0, -200.0] {
        let widest = f64::from(Jumps::measured(JUMP).onto(rise).unwrap());
        assert!(widest > f64::from(LEAP), "{rise} down: {widest}");
        let cleared = (widest / GAP_STEP).floor() * GAP_STEP;
        assert!(leaps(cleared, rise), "{rise} down: {cleared}");
        assert!(!leaps(cleared + 8.0, rise), "{rise} down: {cleared} and 8");
    }
}

// spec BOT-2.34: a running jump across a gap 148 wide, under a lintel 91 above the floor whose face
// is 24 short of the far side, meets the lintel and falls short when the player jumps at the edge,
// and passes under it on the way down when the player jumps 48 or 64 before the edge
#[test]
fn a_running_jump_comes_down_under_a_lintel_when_jumped_before_the_edge() {
    let lintel = Some((91.0, 24.0));
    assert!(leaps_from(148.0, 0.0, None, 16.0), "no lintel");
    assert!(!leaps_from(148.0, 0.0, lintel, 16.0), "jumped at the edge");
    assert!(leaps_from(148.0, 0.0, lintel, -48.0), "jumped 48 before it");
    assert!(leaps_from(148.0, 0.0, lintel, -64.0), "jumped 64 before it");
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! Hexen II's player moves (H2-17), run on Hexen II's progs.

#![expect(
    clippy::float_cmp_const,
    reason = "test code: the flags are compared exactly"
)]

use qc_edict::system::SystemDefs;
use qc_progs::H2_PROGS_V112_CRC;
use qs_bsp::BspFormat;

use super::hexen2::{H2_BUILTINS, hexen2_ledge};
use super::{P, PLAYER_SIZE, Running, compile_hexen2, compile_hexen2_as, ledge_over, moved};
use crate::fixtures::MapSpec;
use crate::{LoadOptions, UserCmd};

/// A Hexen II progs' `FL2_CROUCHED`.
const CROUCHED: f32 = 4096.0;

/// `cvar_set` at Hexen II's number.
const CVAR_SET: &str = "void(string var, string val) cvar_set = #72;\n";

/// A Hexen II player on `spec` from `progs`' source: `put` runs in PutClientInServer after
/// its size, and `post` in PlayerPostThink.
fn hexen2_mover(spec: &MapSpec, progs: Progs, put: &str, post: &str) -> Running {
    let source = format!(
        "{H2_BUILTINS}{CVAR_SET}void() PutClientInServer = {{ self.health = 100; \
         self.solid = 3; {PLAYER_SIZE} {put} }};\n\
         void() PlayerPostThink = {{ {post} }};\n"
    );
    let bytes = match progs {
        Progs::V111 => compile_hexen2(&source),
        Progs::V112 => compile_hexen2_as(SystemDefs::HEXEN2_V112, H2_PROGS_V112_CRC, &source),
    };
    let mut run = super::running_from(spec, bytes, "", Vec::new(), LoadOptions::default());
    run.connect();
    run
}

/// Which release's progs a test runs.
#[derive(Clone, Copy)]
enum Progs {
    V111,
    V112,
}

fn cmd(forward: f32, side: f32, up: f32) -> UserCmd {
    UserCmd {
        forward,
        side,
        up,
        ..UserCmd::default()
    }
}

// spec H2-17.9: a Hexen II move's angles are rounded to the nearest of 256 steps, not cut to
// whole degrees and then the step below as Quake's are
#[test]
fn hexen2_rounds_the_view_angles() {
    let mut run = hexen2_mover(&hexen2_ledge(), Progs::V111, "", "");
    let turned = UserCmd {
        angles: [6.6, -6.6, 100.7],
        ..UserCmd::default()
    };
    let w = moved(&mut run, turned, 1, 0.1);
    assert_eq!(w.vector(P, "v_angle"), [7.031_25, -7.031_25, 101.25]);
}

// spec H2-17.6: the third button sets FL2_CROUCHED in flags2 and clears it when released,
// keeping the other bits; the move's light level is the player's; a selected inventory slot is
// set once, and a move with none leaves the field
#[test]
fn hexen2_reads_crouch_light_and_inventory() {
    let mut run = hexen2_mover(
        &hexen2_ledge(),
        Progs::V111,
        "self.movetype = 5; self.flags2 = 1; setorigin(self, '0 0 100');",
        "self.frags = self.inventory; self.inventory = 0;",
    );
    let crouch = UserCmd {
        buttons: 4,
        light_level: 77,
        inventory: Some(3),
        ..UserCmd::default()
    };
    let w = moved(&mut run, crouch, 1, 0.1);
    assert_eq!(w.float(P, "flags2"), 1.0 + CROUCHED);
    assert_eq!(w.float(P, "light_level"), 77.0);
    assert_eq!(w.float(P, "frags"), 3.0);
    run.frames(1, 0.1).unwrap();
    assert_eq!(run.world.float(P, "frags"), 0.0, "the slot is set once");
    let w = moved(&mut run, crouch, 1, 0.1);
    assert_eq!(w.float(P, "flags2"), 1.0 + CROUCHED, "a crouch held stays");
    let w = moved(&mut run, UserCmd::default(), 1, 0.1);
    assert_eq!(w.float(P, "flags2"), 1.0);
    assert_eq!(w.float(P, "light_level"), 0.0);
}

// spec H2-17.1: a noclipping player moves the alternate way while sv_altnoclip is set, its
// default, and through the air move when it is 0
// spec H2-17.2: the alternate noclip's velocity is the forward and side moves and twice the
// up move, scaled to sv_maxspeed when longer
#[test]
fn hexen2_noclips_as_quake_ii_does() {
    let noclip = |more: &str, cmd: UserCmd| {
        let put = format!("self.movetype = 8; setorigin(self, '0 0 100'); {more}");
        let mut run = hexen2_mover(&hexen2_ledge(), Progs::V111, &put, "");
        moved(&mut run, cmd, 1, 0.1).vector(P, "velocity")
    };
    assert_eq!(noclip("", cmd(100.0, 50.0, 30.0)), [100.0, -50.0, 60.0]);
    let [x, y, z] = noclip("", cmd(600.0, 0.0, 300.0));
    let scale = 640.0 / 600.0_f32.hypot(600.0);
    assert!((x - 600.0 * scale).abs() < 1e-3, "{x}");
    assert_eq!(y, 0.0);
    assert!((z - 600.0 * scale).abs() < 1e-3, "{z}");
    assert_eq!(
        noclip("cvar_set(\"sv_altnoclip\", \"0\");", cmd(100.0, 50.0, 30.0)),
        [100.0, -50.0, 30.0],
        "the old noclip takes the up move once"
    );
}

// spec H2-17.3: a flying player swims without the drift or the 0.7 scale: its whole wish,
// with the water friction of the velocity it has
#[test]
fn hexen2_flies_at_full_speed() {
    let fly = |velocity: &str, cmd: UserCmd| {
        let put =
            format!("self.movetype = 5; setorigin(self, '0 0 100'); self.velocity = '{velocity}';");
        let mut run = hexen2_mover(&hexen2_ledge(), Progs::V111, &put, "");
        moved(&mut run, cmd, 1, 0.1).vector(P, "velocity")
    };
    assert_eq!(fly("0 0 0", cmd(100.0, 0.0, 0.0))[0], 100.0);
    let [x, y, z] = fly("0 0 0", cmd(100.0, 50.0, 30.0));
    assert!(
        (x - 100.0).abs() < 1e-3 && (y + 50.0).abs() < 1e-3,
        "{x} {y}"
    );
    assert!(
        (z - 27.0).abs() < 1e-3,
        "the side and up moves, then the hover: {z}"
    );
    assert!((fly("50 0 0", UserCmd::default())[0] - 30.0).abs() < 1e-3);
}

// spec H2-17.4: the Demoness swims at half the wish, a class but the Paladin at 0.7, and the
// Paladin by level, at full speed past level 8
#[test]
fn hexen2_swims_by_class_and_level() {
    let swim = |class: f32, level: f32| {
        let put = format!(
            "self.movetype = 5; setorigin(self, '0 0 100'); self.playerclass = {class}; \
             self.level = {level};"
        );
        let post = "self.frags = self.velocity_x; self.velocity = '0 0 0'; self.waterlevel = 3;";
        let mut run = hexen2_mover(&hexen2_ledge(), Progs::V111, &put, post);
        moved(&mut run, cmd(100.0, 0.0, 0.0), 2, 0.1).float(P, "frags")
    };
    let cases = [
        (5.0, 1.0, 50.0),
        (2.0, 1.0, 70.0),
        (1.0, 0.0, 100.0),
        (1.0, 1.0, 75.0),
        (1.0, 2.0, 80.0),
        (1.0, 3.0, 85.0),
        (1.0, 4.0, 85.0),
        (1.0, 5.0, 90.0),
        (1.0, 6.0, 90.0),
        (1.0, 7.0, 95.0),
        (1.0, 8.0, 95.0),
        (1.0, 9.0, 100.0),
        (1.0, 1.5, 100.0),
    ];
    for (class, level, want) in cases {
        let got = swim(class, level);
        assert!(
            (got - want).abs() < 1e-3,
            "class {class} level {level}: {got}"
        );
    }
}

// spec H2-17.5: ground friction is times the player's friction field, which a progs that is
// not 1.12's has set to 1 first; the edge is traced with hull 0 whatever the player's hull
#[test]
fn hexen2_friction_reads_the_players_field() {
    let speed = |spec: &MapSpec, progs: Progs, origin: &str, more: &str| {
        let put = format!(
            "self.movetype = 3; setorigin(self, '{origin}'); self.velocity = '200 0 0'; \
             self.flags = 512; {more}"
        );
        let post = "self.frags = self.friction;";
        let mut run = hexen2_mover(spec, progs, &put, post);
        let w = moved(&mut run, UserCmd::default(), 1, 0.1);
        (w.vector(P, "velocity")[0], w.float(P, "frags"))
    };
    let floor = "0 0 24.03125";
    let (v, friction) = speed(&hexen2_ledge(), Progs::V111, floor, "self.friction = 0.5;");
    assert!((v - 120.0).abs() < 1e-3, "{v}");
    assert_eq!(friction, 1.0);
    let (v, friction) = speed(&hexen2_ledge(), Progs::V112, floor, "self.friction = 0.5;");
    assert!((v - 160.0).abs() < 1e-3, "{v}");
    assert_eq!(friction, 0.5);
    let (v, _) = speed(&hexen2_ledge(), Progs::V112, floor, "");
    assert_eq!(v, 200.0, "1.12's friction field starts at 0");
    let pit = MapSpec {
        format: BspFormat::Hexen2,
        ..ledge_over(100.0)
    };
    let (v, _) = speed(&pit, Progs::V111, "90 0 24.03125", "self.hull = 2;");
    assert!((v - 40.0).abs() < 1e-3, "{v}");
}

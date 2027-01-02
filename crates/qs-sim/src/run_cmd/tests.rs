// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::cast_possible_truncation,
    clippy::unwrap_used,
    reason = "test code: the expected angle is a double stored as a float, as id's C stores it, \
              and a failed unwrap is a failed test"
)]

use qc_progs::{Game, Progs, ReadOptions};

use super::MoveCmd;
use crate::World;
use crate::clients::Lifecycle;
use crate::player::UserCmd;
use crate::world::quakeworld::tests::{first, quake_world_progs_with, settled, sign_on};

/// The player.
const P: usize = 1;

/// One frame at 72 a second, as the oracle's client measures it.
const TIC: f64 = 1.0 / 72.0;

fn walking() -> UserCmd {
    UserCmd {
        angles: [10.0, 90.5, 0.0],
        forward: 203.0,
        side: -1000.0,
        up: 2.0,
        buttons: 3,
        impulse: 9,
        ..UserCmd::default()
    }
}

// spec QW-11.1: the client's first two moves of a level are empty and keep the impulse waiting
#[test]
fn the_first_two_moves_are_empty() {
    let mut cmd = walking();
    for moves in [1, 2] {
        assert_eq!(MoveCmd::sent(&mut cmd, TIC, moves), MoveCmd::default());
    }
    assert_eq!(cmd.impulse, 9);
}

// spec QW-11.1: a move carries the frame in whole milliseconds, cut to 0.2 seconds, the moves
// in MakeChar's steps and the impulse once
#[test]
fn a_move_carries_the_frame_and_the_steps() {
    let mut cmd = walking();
    let sent = MoveCmd::sent(&mut cmd, TIC, 3);
    assert_eq!(sent.msec, 13);
    assert_eq!(sent.moves, [200, -508, 0]);
    assert_eq!((sent.buttons, sent.impulse), (3, 9));
    assert_eq!(cmd.impulse, 0);
    assert_eq!(MoveCmd::sent(&mut cmd, TIC, 4).impulse, 0);
    assert_eq!(MoveCmd::sent(&mut cmd, 0.5, 5).msec, 200);
    let mut back = UserCmd {
        forward: -203.0,
        side: 1000.0,
        ..walking()
    };
    assert_eq!(MoveCmd::sent(&mut back, TIC, 3).moves, [-204, 508, 0]);
}

// spec QW-11.1: the client keeps its angles to 16-bit steps, `& 65535` keeping 270 degrees
#[test]
fn angles_are_kept_to_16_bit_steps() {
    let mut cmd = UserCmd {
        angles: [10.0, 270.0, -0.001],
        ..UserCmd::default()
    };
    let sent = MoveCmd::sent(&mut cmd, TIC, 3);
    let step = 360.0 / 65536.0;
    assert_eq!(sent.angles[0], (f64::from(1820) * step) as f32);
    assert_eq!(sent.angles[1], 270.0);
    assert_eq!(sent.angles[2], 0.0);
}

/// A program whose player stands on the floor, and touches a box in front of it.
const PLAYER: &str = "void(entity e, vector min, vector max) setsize = #4;\n\
    void(entity e, vector o) setorigin = #2;\n\
    entity() spawn = #14;\n\
    void() touched = { self.frags = self.frags + 1; other.frags = self.frags; };\n\
    void() PutClientInServer = { local entity box; self.health = 100; self.solid = 3; \
    self.movetype = 3; self.view_ofs = '0 0 22'; setsize(self, '-16 -16 -24', '16 16 32'); \
    setorigin(self, '0 0 24'); box = spawn(); box.solid = 2; box.touch = touched; \
    setsize(box, '-16 -16 -16', '16 16 16'); setorigin(box, '100 0 30'); };\n";

/// What `look` finds in a world of QuakeWorld's own after its player, made ready by `ready`, has
/// sent `cmd` so many times.
fn sent<T>(
    (cmd, times): (MoveCmd, usize),
    ready: impl FnOnce(&mut World),
    look: impl FnOnce(&World) -> T,
) -> T {
    let bytes = quake_world_progs_with("", PLAYER);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 1);
    sign_on(&mut world, &progs, first(), "\\name\\a");
    ready(&mut world);
    world.with_call(&progs, |call| {
        for _ in 0..times {
            call.client_move(first(), [cmd; 3], 0).unwrap();
        }
    });
    look(&world)
}

fn ahead(speed: i16) -> MoveCmd {
    MoveCmd {
        msec: 20,
        moves: [speed, 0, 0],
        ..MoveCmd::default()
    }
}

// spec QW-11.2: a command moves the player as far as its client's own top speed allows
#[test]
fn a_command_moves_its_player() {
    let after = |most: f32| {
        let ready = |world: &mut World| {
            let slot = world.server.clients.get_mut(first()).unwrap();
            if let Lifecycle::QuakeWorld(client) = slot.lifecycle_mut() {
                client.maxspeed = most;
            }
        };
        sent((ahead(-400), 40), ready, |world| {
            (
                -world.vector(P, "origin")[0],
                -world.vector(P, "velocity")[0],
            )
        })
    };
    let (slow, its_speed) = after(50.0);
    assert!((its_speed - 50.0).abs() < 5.0, "{its_speed}");
    let (fast, its_speed) = after(200.0);
    assert!((its_speed - 200.0).abs() < 20.0, "{its_speed}");
    assert!(slow > 10.0 && fast > slow + 50.0, "{slow} {fast}");
}

// spec QW-11.2: what a player meets is touched, once a packet
#[test]
fn what_a_player_meets_is_touched() {
    let touches = |times| sent((ahead(400), times), |_| {}, |world| world.float(P, "frags"));
    assert_eq!(touches(1), 0.0);
    let many = touches(30);
    assert!((2.0..30.0).contains(&many), "{many}");
}

// spec QW-11.2: a third of the pitch and four times the roll are shown of where a player that is
// alive looks, unless the program has said how it stands
#[test]
fn a_players_model_leans() {
    let shown = |health: f32, fixangle: f32| {
        let ready = |world: &mut World| {
            world.set_float_field(P, "health", health);
            world.set_float_field(P, "fixangle", fixangle);
            // To the right of a player that looks along y.
            world.set_float_field(P, "velocity", 100.0);
        };
        let cmd = MoveCmd {
            angles: [30.0, 90.0, 0.0],
            ..ahead(0)
        };
        sent((cmd, 1), ready, |world| {
            (world.vector(P, "angles"), world.vector(P, "v_angle"))
        })
    };
    let is_near = |found: [f32; 3], wanted: [f32; 3]| {
        let apart = found.into_iter().zip(wanted).map(|(a, b)| (a - b).abs());
        assert!(apart.sum::<f32>() < 0.01, "{found:?} for {wanted:?}");
    };
    let (angles, looks) = shown(100.0, 0.0);
    is_near(angles, [-10.0, 90.0, 4.0]);
    is_near(looks, [30.0, 90.0, 0.0]);
    for health in [0.0, -5.0] {
        let (angles, looks) = shown(health, 0.0);
        is_near(angles, [0.0; 3]);
        is_near(looks, [30.0, 90.0, 0.0]);
    }
    // It stands along x still, so nothing of its speed is to the side.
    is_near(shown(100.0, 1.0).0, [0.0; 3]);
}

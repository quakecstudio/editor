// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::cast_possible_truncation,
    reason = "test code: the expected angle is a double stored as a float, as id's C stores it"
)]

use super::MoveCmd;
use crate::client::UserCmd;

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

// spec QW-11.1: the angles go to 16-bit steps and arrive as a signed short's
#[test]
fn angles_arrive_in_16_bit_steps() {
    let mut cmd = UserCmd {
        angles: [10.0, 270.0, -0.001],
        ..UserCmd::default()
    };
    let sent = MoveCmd::sent(&mut cmd, TIC, 3);
    let step = 360.0 / 65536.0;
    assert_eq!(sent.angles[0], (f64::from(1820) * step) as f32);
    // 270 degrees is past a short's top: it arrives as -90
    assert_eq!(sent.angles[1], -90.0);
    assert_eq!(sent.angles[2], 0.0);
}

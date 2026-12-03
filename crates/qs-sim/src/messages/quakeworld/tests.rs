// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Baseline, EntityState, Vis};
use crate::fixtures::{CONTENTS_EMPTY, CONTENTS_SOLID};
use crate::pmove::MoveCmd;

/// Two leaves either side of the plane x = 0, leaf `front` in front and leaf 2 behind, each
/// seeing only itself.
fn two_rooms(front: i32) -> Vis {
    Vis {
        nodes: vec![(0, [front, -3])],
        planes: vec![([1.0, 0.0, 0.0], 0.0)],
        leafs: vec![CONTENTS_SOLID, CONTENTS_EMPTY, CONTENTS_EMPTY],
        pvs: vec![vec![0xff], vec![0b01], vec![0b10]],
        phs: Vec::new(),
        row: 1,
    }
}

// spec QW-13.4: a leaf's PHS is its PVS row with the PVS row of every leaf it sees OR-ed in,
// bit j standing for leaf j + 1 and a leaf past the last passed over
#[test]
fn the_phs_adds_what_each_visible_leaf_sees() {
    let mut vis = Vis {
        pvs: vec![vec![0b0000_0001], vec![0b0000_0010], vec![0b1000_0100]],
        ..two_rooms(-2)
    };
    vis.calc_phs();
    // Leaf 0 sees leaf 1, whose row is 0b10.
    // Leaf 1 sees leaf 2, whose row is 0b1000_0100.
    // Leaf 2 sees leaf 3, which is past the last (bit 2), and leaf 8 (bit 7), past it too.
    assert_eq!(
        vis.phs,
        [vec![0b0000_0011], vec![0b1000_0110], vec![0b1000_0100]]
    );
}

// spec QW-13.4: a client is in a row when its leaf's bit is set; a client in leaf 0 reads the
// byte before the row, the last of the row before it, and before row 0 the hunk header's 0
#[test]
fn a_client_in_leaf_zero_reads_the_byte_before_the_row() {
    let vis = two_rooms(-2);
    assert!(vis.sees(&[0b01], None, [10.0, 0.0, 0.0]));
    assert!(!vis.sees(&[0b10], None, [10.0, 0.0, 0.0]));
    assert!(vis.sees(&[0b10], None, [-10.0, 0.0, 0.0]));
    let leaf_zero = two_rooms(-1);
    let point = [10.0, 0.0, 0.0];
    assert!(leaf_zero.sees(&[0], Some(&[0, 0b1000_0000]), point));
    assert!(!leaf_zero.sees(&[0xff], Some(&[0b1000_0000, 0x7f]), point));
    assert!(!leaf_zero.sees(&[0xff], None, point));
}

// spec QW-13.6: a command from `nullcmd` is its bits and `msec`, two bytes for each angle and
// move not 0 and one for buttons and impulse
#[test]
fn a_command_writes_what_differs_from_nothing() {
    assert_eq!(MoveCmd::default().delta_bytes(), 2);
    let cmd = MoveCmd {
        msec: 13,
        angles: [0.0, 90.0, 0.0],
        moves: [200, 0, -4],
        ..MoveCmd::default()
    };
    assert_eq!(cmd.delta_bytes(), 2 + 2 + 2 + 2);
    let buttons = MoveCmd {
        buttons: 1,
        impulse: 9,
        ..MoveCmd::default()
    };
    assert_eq!(buttons.delta_bytes(), 2 + 1 + 1);
}

// spec QW-13.6: an entity's delta from its baseline is 2 bytes, a byte of low bits when angle 1
// or 3, the model, colormap, skin or effects differs, a byte for each of those and the frame,
// 2 for each axis more than 0.1 away and 1 for each angle that differs
#[test]
fn a_delta_writes_what_moved_from_the_baseline() {
    let base = Baseline {
        origin: [1.0, 2.0, 3.0],
        modelindex: 5,
        ..Baseline::default()
    };
    let same = EntityState {
        origin: base.origin,
        modelindex: 5,
        ..EntityState::default()
    };
    assert_eq!(same.delta_bytes(&base), 2);
    let near = EntityState {
        origin: [1.0625, 2.0, 2.9375],
        ..same
    };
    assert_eq!(near.delta_bytes(&base), 2, "less than 0.1 away is not sent");
    let moved = EntityState {
        origin: [1.125, 2.0, 3.0],
        ..same
    };
    assert_eq!(moved.delta_bytes(&base), 4);
    let turned = EntityState {
        angles: [0.0, 45.0, 0.0],
        frame: 3,
        ..same
    };
    assert_eq!(
        turned.delta_bytes(&base),
        2 + 1 + 1,
        "angle 2 and the frame are high bits"
    );
    for low in [
        EntityState {
            angles: [45.0, 0.0, 0.0],
            ..same
        },
        EntityState {
            angles: [0.0, 0.0, 45.0],
            ..same
        },
        EntityState {
            modelindex: 6,
            ..same
        },
        EntityState {
            colormap: 1,
            ..same
        },
        EntityState { skin: 1, ..same },
        EntityState { effects: 1, ..same },
    ] {
        assert_eq!(low.delta_bytes(&base), 2 + 1 + 1, "{low:?}");
    }
}

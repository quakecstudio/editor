// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Baseline, EntityState, Send, Vis};
use crate::clients::connection::Msg;
use crate::fixtures::{CONTENTS_EMPTY, CONTENTS_SOLID};
use crate::messages::Pvs;
use crate::pmove::MoveCmd;
use qs_units::Vec3;

/// Two leaves either side of the plane x = 0, leaf `front` in front and leaf 2 behind, each
/// seeing only itself.
fn two_rooms(front: i32) -> Vis {
    Vis {
        nodes: vec![(0, [front, -3])],
        planes: vec![(Vec3::new(1.0, 0.0, 0.0), 0.0)],
        leafs: vec![CONTENTS_SOLID, CONTENTS_EMPTY, CONTENTS_EMPTY],
        pvs: Pvs::of_rows(&[vec![0xff], vec![0b01], vec![0b10]]),
        phs: Vec::new(),
        row: 1,
    }
}

// spec QW-13.4: a leaf's PHS is its PVS row with the PVS row of every leaf it sees OR-ed in,
// bit j standing for leaf j + 1 and a leaf past the last passed over
#[test]
fn the_phs_adds_what_each_visible_leaf_sees() {
    let mut vis = Vis {
        pvs: Pvs::of_rows(&[vec![0b0000_0001], vec![0b0000_0010], vec![0b1000_0100]]),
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
    assert!(vis.sees(&[0b01], None, Vec3::new(10.0, 0.0, 0.0)));
    assert!(!vis.sees(&[0b10], None, Vec3::new(10.0, 0.0, 0.0)));
    assert!(vis.sees(&[0b10], None, Vec3::new(-10.0, 0.0, 0.0)));
    let leaf_zero = two_rooms(-1);
    let point = [10.0, 0.0, 0.0];
    assert!(leaf_zero.sees(&[0], Some(&[0, 0b1000_0000]), Vec3::from(point)));
    assert!(!leaf_zero.sees(&[0xff], Some(&[0b1000_0000, 0x7f]), Vec3::from(point)));
    assert!(!leaf_zero.sees(&[0xff], None, Vec3::from(point)));
}

/// `cmd`'s delta from `nullcmd`.
fn cmd_bytes(cmd: MoveCmd) -> Vec<u8> {
    let mut buf = Vec::new();
    cmd.write_delta(&MoveCmd::default(), &mut buf);
    buf
}

// spec QW-13.6: another player's last command is sent from `nullcmd`
// spec QW-11.5: a command from `nullcmd` is its bits, each angle that differs in 16 bits, each
// move a short, the buttons and impulse a byte, then `msec`
#[test]
fn a_command_writes_what_differs_from_nothing() {
    assert_eq!(cmd_bytes(MoveCmd::default()), [0, 0]);
    let cmd = MoveCmd {
        msec: 13,
        angles: [0.0, 90.0, 0.0],
        moves: [200, 0, -4],
        ..MoveCmd::default()
    };
    // CM_ANGLE2 | CM_FORWARD | CM_UP, 90 degrees as 16384, 200, -4, then msec.
    assert_eq!(cmd_bytes(cmd), [0x94, 0x00, 0x40, 200, 0, 0xfc, 0xff, 13]);
    let buttons = MoveCmd {
        buttons: 1,
        impulse: 9,
        ..MoveCmd::default()
    };
    assert_eq!(cmd_bytes(buttons), [0x60, 1, 9, 0]);
}

/// Edict 40's delta from `base`, forced as a new entity's is.
fn delta(to: EntityState, base: &Baseline) -> Vec<u8> {
    to.write_delta(&EntityState::of_baseline(40, base), Send::Always)
        .map_or_default(Msg::into_bytes)
}

// spec QW-13.14: an entity's delta is its number with the high bits, a byte of low bits when
// angle 1 or 3, the model, colormap, skin or effects differs, then the model, frame, colormap,
// skin and effects that differ, then each axis's coordinate more than 0.1 away and angle that
// differs; nothing when none does and the write is not forced
#[test]
fn a_delta_writes_what_moved_from_the_baseline() {
    let base = Baseline {
        origin: [1.0, 2.0, 3.0],
        modelindex: 5,
        ..Baseline::default()
    };
    let same = EntityState {
        number: 40,
        origin: base.origin,
        modelindex: 5,
        ..EntityState::default()
    };
    assert_eq!(delta(same, &base), [40, 0]);
    assert_eq!(
        same.write_delta(&EntityState::of_baseline(40, &base), Send::IfChanged),
        None
    );
    let near = EntityState {
        origin: [1.0625, 2.0, 2.9375],
        ..same
    };
    assert_eq!(
        delta(near, &base),
        [40, 0],
        "less than 0.1 away is not sent"
    );
    let moved = EntityState {
        origin: [1.125, 2.0, 3.0],
        ..same
    };
    // U_ORIGIN1, then 1.125 in eighths.
    assert_eq!(delta(moved, &base), [40, 0x02, 9, 0]);
    let turned = EntityState {
        angles: [0.0, 45.0, 0.0],
        frame: 3,
        ..same
    };
    // U_ANGLE2 | U_FRAME are high bits: the frame, then 45 degrees as 32.
    assert_eq!(delta(turned, &base), [40, 0x30, 3, 32]);
    for (low, bits, value) in [
        (
            EntityState {
                angles: [45.0, 0.0, 0.0],
                ..same
            },
            0x01,
            32,
        ),
        (
            EntityState {
                angles: [0.0, 0.0, 45.0],
                ..same
            },
            0x02,
            32,
        ),
        (
            EntityState {
                modelindex: 6,
                ..same
            },
            0x04,
            6,
        ),
        (
            EntityState {
                colormap: 1,
                ..same
            },
            0x08,
            1,
        ),
        (EntityState { skin: 2, ..same }, 0x10, 2),
        (EntityState { effects: 4, ..same }, 0x20, 4),
    ] {
        assert_eq!(delta(low, &base), [40, 0x80, bits, value], "{low:?}");
    }
}

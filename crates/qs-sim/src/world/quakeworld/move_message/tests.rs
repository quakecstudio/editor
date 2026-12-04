// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    reason = "test code: a failed read or index is a failed test; the bytes are 0 to 255"
)]

use super::{ClientMove, ClientReader, MoveMessage, NO_LOSS, block_sequence_crc_byte};
use crate::pmove::MoveCmd;

/// `b[i] = (byte)(i*7+1)`, the bytes the vectors were taken over.
fn base() -> Vec<u8> {
    (0..80_u32).map(|i| (i * 7 + 1) as u8).collect()
}

// spec QW-11.5: the check byte is the low byte of the CRC of at most 60 bytes and four of
// chktbl at the sequence modulo 1020, the first and third with the sequence's two low bytes;
// the table is 0 from byte 512 on. Vectors from id's COM_BlockSequenceCRCByte and CRC_Block
// at the pinned commit, built and run locally.
#[test]
fn the_check_byte_matches_ids() {
    let base = base();
    let vectors: [(u32, [u8; 4]); 9] = [
        (0, [224, 7, 189, 189]),
        (1, [226, 5, 191, 191]),
        (255, [213, 50, 136, 136]),
        (256, [111, 136, 50, 50]),
        (511, [141, 106, 208, 208]),
        (600, [90, 189, 7, 7]),
        (1019, [193, 38, 156, 156]),
        (1020, [204, 43, 145, 145]),
        (70000, [247, 16, 170, 170]),
    ];
    for (sequence, expected) in vectors {
        let got = [0, 5, 60, 80].map(|len| block_sequence_crc_byte(&base[..len], sequence));
        assert_eq!(got, expected, "sequence {sequence}");
    }
}

fn walking() -> MoveCmd {
    MoveCmd {
        msec: 13,
        angles: [10.0, 270.0, 0.0],
        moves: [200, -508, 0],
        buttons: 3,
        impulse: 9,
    }
}

// spec QW-11.5: a command is written as the bits of what differs from the one before, each
// such angle and move in two bytes, the buttons and impulse in one, then msec
#[test]
fn a_command_writes_what_differs_from_the_one_before() {
    let still = MoveCmd {
        msec: 13,
        ..MoveCmd::default()
    };
    let message = MoveMessage::write([MoveCmd::default(), still, walking()], 7, NO_LOSS);
    let bytes = &message.0;
    assert_eq!(bytes[0], 3, "clc_move");
    assert_eq!(bytes[2], 0, "no loss");
    // The first from nullcmd: no bits, msec 0; the second: no bits, msec 13.
    assert_eq!(bytes[3..7], [0, 0, 0, 13]);
    // The third: angles 1 and 2 (CM_ANGLE1 | CM_ANGLE2), forward and side, buttons, impulse.
    assert_eq!(bytes[7], 0b1110_1101);
    // 10 degrees is 1820.4 steps, sent as 1820.
    assert_eq!(bytes[8..10], 1820_u16.to_le_bytes());
    // 270 degrees is 49152 steps, sent as its low 16 bits.
    assert_eq!(bytes[10..12], 49152_u16.to_le_bytes());
    assert_eq!(bytes[12..14], 200_i16.to_le_bytes());
    assert_eq!(bytes[14..16], (-508_i16).to_le_bytes());
    assert_eq!(bytes[16..], [3, 9, 13]);
    assert_eq!(message.bytes().len(), 19);
    assert_eq!(bytes[1], block_sequence_crc_byte(&bytes[2..], 7));
}

// spec QW-11.5: the server reads the three commands each over the one before, an angle as a
// signed short's steps, and takes the check byte of the same bytes again
#[test]
fn the_server_reads_the_commands_and_the_same_check() {
    let first = MoveCmd {
        msec: 11,
        moves: [100, 0, 0],
        ..MoveCmd::default()
    };
    let message = MoveMessage::write([first, first, walking()], 41, NO_LOSS);
    let read = message.read(41).unwrap();
    // 270 degrees arrives as -90, past a short's top.
    let arrived = MoveCmd {
        angles: [(f64::from(1820) * 360.0 / 65536.0) as f32, -90.0, 0.0],
        ..walking()
    };
    assert_eq!(
        read,
        ClientMove {
            checksum: message.0[1],
            lossage: 0,
            cmds: [first, first, arrived],
            calculated: message.0[1],
        }
    );
}

// spec QW-11.5: a check byte taken with another sequence, or over bytes changed on the way,
// differs from the one sent
#[test]
fn a_changed_message_or_sequence_fails_the_check() {
    let message = MoveMessage::write(
        [MoveCmd::default(), MoveCmd::default(), walking()],
        41,
        NO_LOSS,
    );
    let read = message.read(42).unwrap();
    assert_ne!(read.calculated, read.checksum);
    let mut changed = message;
    changed.0[17] ^= 1;
    let read = changed.read(41).unwrap();
    assert_ne!(read.calculated, read.checksum);
    assert_eq!(read.cmds[2].impulse, 8);
}

// spec QW-11.8: a move cut short reads -1 for each byte past its end, as `MSG_ReadByte` returns,
// so every bit of a command is set, and its check byte covers only the bytes there were
#[test]
fn a_message_cut_short_reads_minus_one_past_its_end() {
    let message = MoveMessage::write(
        [MoveCmd::default(), MoveCmd::default(), walking()],
        1,
        NO_LOSS,
    );
    let cut = MoveMessage(message.0[..3].to_vec());
    let read = cut.read(1).unwrap();
    let minus_one = MoveCmd {
        angles: [(-360.0 / 65536.0) as f32; 3],
        moves: [-1; 3],
        buttons: 255,
        impulse: 255,
        msec: 255,
    };
    assert_eq!(read.cmds, [minus_one; 3]);
    assert_eq!(read.checksum, message.0[1]);
    assert_eq!(read.lossage, 0);
    assert_eq!(
        read.calculated,
        block_sequence_crc_byte(&message.0[2..3], 1)
    );
    let empty = MoveMessage(vec![3]).read(1).unwrap();
    assert_eq!((empty.checksum, empty.lossage), (255, 255));
    let mut other = message;
    other.0[0] = 4;
    assert_eq!(other.read(1), None);
    assert_eq!(MoveMessage(Vec::new()).read(1), None);
}

// spec QW-11.8: `MSG_ReadString` stops at a NUL, a byte 255 or the end, at most 2047 bytes;
// `MSG_ReadCoord` is a short's eighths; a read past the end sets `msg_badread`
#[test]
fn the_reader_reads_as_msg_read() {
    let mut reader = ClientReader::new(b"ab\0cd\xffe\x08\x00\xf8\xff");
    assert_eq!(reader.string(), b"ab");
    assert_eq!(reader.string(), b"cd");
    assert_eq!(reader.byte(), Some(b'e'));
    assert_eq!(reader.coord(), 1.0);
    assert_eq!(reader.coord(), -1.0);
    assert!(!reader.badread());
    assert_eq!(reader.count(), 11);
    assert_eq!(reader.string(), b"");
    assert!(reader.badread());
    assert_eq!(reader.short(), -1);
    assert_eq!(reader.count(), 11);
    let long = vec![b'x'; 3000];
    let mut reader = ClientReader::new(&long);
    assert_eq!(reader.string().len(), 2047);
    assert_eq!(reader.count(), 2047);
    reader.skip(5000);
    assert_eq!(reader.byte(), None);
}

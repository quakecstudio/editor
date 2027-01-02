// SPDX-License-Identifier: GPL-3.0-or-later

//! How many bytes the parts of a message about the entities take. What a client reads of them is
//! tested in `qs-client`.

use qc_edict::EdictNumber;

use crate::messages::{Message, Overflow};
use crate::protocol::fteqw::SolidSize;
use crate::protocol::fteqw::changes::Gone;

fn message() -> Message {
    Message::new(64, Overflow::Fatal)
}

// spec FTENET-1.4: an entity's number has two bytes, or three from number 16384 up
#[test]
fn a_number_has_two_bytes_or_three() {
    for (number, gone, bytes) in [
        (1, Gone::No, vec![1, 0]),
        (0, Gone::Yes, vec![0, 0x80]),
        (0x3fff, Gone::Yes, vec![0xff, 0xbf]),
        (0x4000, Gone::No, vec![0, 0x40, 1]),
        (0x3f_ffff, Gone::Yes, vec![0xff, 0xff, 0xff]),
    ] {
        let mut message = message();
        message.write_delta_entity(EdictNumber::new(number), gone);
        assert_eq!(message.bytes(), bytes, "{number:#x}");
    }
}

// spec FTENET-1.5: a solid's size takes one byte, three or five, whichever loses nothing
#[test]
fn a_size_takes_the_bytes_it_needs() {
    let size = |solid| {
        let mut message = message();
        message.write_solid(SolidSize::new(solid));
        message.len()
    };
    assert_eq!([0, 31, 0x8020_1810, 0x8040_1820].map(size), [1; 4]);
    // 8 to a side, 16 down, 24 up.
    assert_eq!(size(0x8018_1008), 3);
    // 24 below its origin.
    assert_eq!(size(0x7fe8_1008), 3);
    // A side of 9, and a top too far up or down for the short form.
    assert_eq!([0x8018_1009, 0x8200_1008, 0x7f00_1008].map(size), [5; 3]);
}

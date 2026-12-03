// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::indexing_slicing,
    reason = "test code: a failed index is a failed test"
)]

use super::block_checksum;

// The vectors are id's `Com_BlockChecksum` (`QW/client/md4.c` at bf4ac424, built with
// `-D__alpha__` so `UINT4` is 32 bits, as on the original x86 build) of each input.

// spec QW-7.5: Com_BlockChecksum is the MD4 digest's four words exclusive-ored
#[test]
fn texts_checksum_as_ids_md4_does() {
    for (text, expected) in [
        ("", 3_338_027_191),
        ("a", 720_146_015),
        ("abc", 1_570_836_014),
        ("message digest", 618_399_556),
        ("abcdefghijklmnopqrstuvwxyz", 929_550_956),
        (
            "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789",
            2_995_355_577,
        ),
        (
            "12345678901234567890123456789012345678901234567890123456789012345678901234567890",
            3_854_692_780,
        ),
    ] {
        assert_eq!(block_checksum(text.as_bytes()), expected, "{text:?}");
    }
}

// spec QW-7.5: the padding takes one block for a rest of up to 55 bytes and two from 56, at
// each length around the block's edges
#[test]
fn lengths_around_the_blocks_checksum_as_ids_md4_does() {
    let bytes: Vec<u8> = (0..1000_u32)
        .map(|n| u8::try_from((n * 7 + 3) % 256).unwrap_or(0))
        .collect();
    for (len, expected) in [
        (55, 2_233_418_574),
        (56, 1_115_727_540),
        (63, 2_096_111_374),
        (64, 833_382_256),
        (65, 1_679_056_259),
        (119, 1_225_117_774),
        (120, 436_942_516),
        (128, 556_743_873),
        (1000, 3_049_532_863),
    ] {
        assert_eq!(block_checksum(&bytes[..len]), expected, "{len}");
    }
}

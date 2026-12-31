// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1990-2, RSA Data Security, Inc. All rights reserved.
// Copyright (C) 1991-2, RSA Data Security, Inc. Created 1991.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/md4.c, MD4Init, MD4Update, MD4Final, MD4Transform, Encode, Decode, Com_BlockChecksum
//
// Derived from the RSA Data Security, Inc. MD4 Message-Digest Algorithm. id's file carries
// RSA's notice, kept here as it requires: "License to copy and use this software is granted
// provided that it is identified as the RSA Data Security, Inc. MD4 Message-Digest Algorithm
// in all material mentioning or referencing this software or this function. License is also
// granted to make and use derivative works provided that such works are identified as derived
// from the RSA Data Security, Inc. MD4 Message-Digest Algorithm in all material mentioning or
// referencing the derived work. RSA Data Security, Inc. makes no representations concerning
// either the merchantability of this software or the suitability of this software for any
// particular purpose. It is provided as is without express or implied warranty of any kind.
// These notices must be retained in any copies of any part of this documentation and/or
// software."

//! `Com_BlockChecksum`, QuakeWorld's map checksum (`docs/spec/quakeworld.md`, QW-7.5): the MD4
//! digest of a block, derived from the RSA Data Security, Inc. MD4 Message-Digest Algorithm,
//! its four words exclusive-ored.

/// MD4's block, in bytes.
const BLOCK: usize = 64;
/// Where the bit count goes in the last block, `Pad out to 56 mod 64`.
const LENGTH_AT: usize = 56;
/// A word's bytes, `Decode`'s `j += 4`.
const WORD_BYTES: usize = 4;
/// The words of a block, `UINT4 x[16]`: [`BLOCK`] bytes of [`WORD_BYTES`] each.
const WORDS: usize = 16;
/// The bit count's bytes.
const LENGTH_BYTES: usize = 8;
/// Bits in a byte, `((UINT4)inputLen << 3)`.
const BITS_PER_BYTE: u64 = 8;
/// The first padding byte, `PADDING[0]`.
const PAD_START: u8 = 0x80;
/// `MD4Init`'s magic initialization constants.
const INIT: [u32; 4] = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
/// What `GG` and `HH` add: none for round 1, `0x5a827999` and `0x6ed9eba1`.
const ROUND_ADD: [u32; 3] = [0, 0x5a82_7999, 0x6ed9_eba1];
/// `S11` to `S34`, each round's rotations, used in turn.
const SHIFTS: [[u32; 4]; 3] = [[3, 7, 11, 19], [3, 5, 9, 13], [3, 9, 11, 15]];
/// The word of the block each step of each round reads, `x[ 0]` to `x[15]` as `MD4Transform`
/// lists them.
const ORDER: [[usize; WORDS]; 3] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [0, 4, 8, 12, 1, 5, 9, 13, 2, 6, 10, 14, 3, 7, 11, 15],
    [0, 8, 4, 12, 2, 10, 6, 14, 1, 9, 5, 13, 3, 11, 7, 15],
];

/// `F`, `G` and `H`, the basic MD4 functions of rounds 1, 2 and 3.
const ROUND_FUNCTIONS: [fn(u32, u32, u32) -> u32; 3] = [
    |x, y, z| (x & y) | (!x & z),
    |x, y, z| (x & y) | (x & z) | (y & z),
    |x, y, z| x ^ y ^ z,
];

/// The MD4 state, `MD4_CTX`'s `state`.
struct Md4([u32; 4]);

impl Md4 {
    /// `MD4Transform`: the state moved on by one 64-byte block, its words little-endian,
    /// `Decode`.
    fn transform(&mut self, block: &[u8; BLOCK]) {
        let mut x = [0_u32; WORDS];
        for (word, &bytes) in x.iter_mut().zip(block.as_chunks::<WORD_BYTES>().0) {
            *word = u32::from_le_bytes(bytes);
        }
        let mut v = self.0;
        for ((order, shifts), (function, add)) in ORDER
            .iter()
            .zip(&SHIFTS)
            .zip(ROUND_FUNCTIONS.iter().zip(ROUND_ADD))
        {
            for (&k, &s) in order.iter().zip(shifts.iter().cycle()) {
                let [a, b, c, d] = v;
                let word = x.get(k).copied().unwrap_or(0);
                // `(a) += F ((b), (c), (d)) + (x) [+ constant]; (a) = ROTATE_LEFT ((a), (s));`,
                // then the next step's a, b, c and d are this one's d, a, b and c.
                let a = a
                    .wrapping_add(function(b, c, d))
                    .wrapping_add(word)
                    .wrapping_add(add)
                    .rotate_left(s);
                v = [d, a, b, c];
            }
        }
        for (state, v) in self.0.iter_mut().zip(v) {
            *state = state.wrapping_add(v);
        }
    }
}

/// `Com_BlockChecksum (buffer, length)` (QW-7.5): the MD4 digest of `data`, `MD4Init`,
/// `MD4Update` and `MD4Final`, its four little-endian words exclusive-ored, `val = digest[0] ^
/// digest[1] ^ digest[2] ^ digest[3];`.
#[must_use]
pub fn block_checksum(data: &[u8]) -> u32 {
    let mut md4 = Md4(INIT);
    let (blocks, rest) = data.as_chunks::<BLOCK>();
    for block in blocks {
        md4.transform(block);
    }
    // `MD4Final`: the rest, `0x80`, zeros to 56 mod 64 and the length in bits, little-endian,
    // modulo 2^64.
    let mut tail = [0_u8; BLOCK * 2];
    let end = if rest.len() < LENGTH_AT {
        BLOCK
    } else {
        BLOCK * 2
    };
    let bits = u64::try_from(data.len())
        .unwrap_or(u64::MAX)
        .wrapping_mul(BITS_PER_BYTE);
    for (byte, value) in tail
        .iter_mut()
        .zip(rest.iter().copied().chain(core::iter::once(PAD_START)))
    {
        *byte = value;
    }
    if let Some(length) = tail.get_mut(end.saturating_sub(LENGTH_BYTES)..end) {
        length.copy_from_slice(&bits.to_le_bytes());
    }
    for block in tail.get(..end).unwrap_or_default().as_chunks::<BLOCK>().0 {
        md4.transform(block);
    }
    let [a, b, c, d] = md4.0;
    a ^ b ^ c ^ d
}

#[cfg(test)]
mod tests;

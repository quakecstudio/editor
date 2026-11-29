// SPDX-License-Identifier: GPL-3.0-or-later

//! What every reader of id's little-endian formats (progs.dat, PAK, WAD2, BSP, MDL) shares:
//! fixed-size reads from a file's bytes ([`read_array`]) and id's 16-bit CRC ([`crc`]).

pub mod crc;

/// The `N` bytes at `offset`, or `None` past the end of `bytes`.
#[must_use]
pub fn read_array<const N: usize>(bytes: &[u8], offset: usize) -> Option<[u8; N]> {
    bytes.get(offset..offset.checked_add(N)?)?.try_into().ok()
}

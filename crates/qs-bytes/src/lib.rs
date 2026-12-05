// SPDX-License-Identifier: GPL-3.0-or-later

//! What every reader of id's little-endian formats (progs.dat, PAK, WAD2, BSP, MDL) shares:
//! fixed-size reads from a file's bytes ([`read_array`]) and id's 16-bit CRC ([`crc`]); and C's
//! reading of a number from text ([`atof`]), which both the engine's builtins and FTEQCC call.

pub mod atof;
pub mod crc;

/// The `N` bytes at `offset`, or `None` past the end of `bytes`.
#[must_use]
pub fn read_array<const N: usize>(bytes: &[u8], offset: usize) -> Option<[u8; N]> {
    bytes.get(offset..offset.checked_add(N)?)?.try_into().ok()
}

/// Whether `byte` is whitespace to C's `isspace` in the C locale: space, tab, LF, VT, FF or CR.
/// `strtol`, `atof` and `sscanf` pass over these first. `u8::is_ascii_whitespace` leaves out VT.
#[must_use]
pub const fn is_c_space(byte: u8) -> bool {
    /// Vertical tab, `\v`.
    const VT: u8 = 0x0b;
    /// Form feed, `\f`.
    const FF: u8 = 0x0c;
    matches!(byte, b' ' | b'\t' | b'\n' | VT | FF | b'\r')
}

#[cfg(test)]
mod tests {
    use super::{is_c_space, read_array};

    #[test]
    fn c_space_is_the_six_bytes_of_isspace() {
        for byte in 0..=u8::MAX {
            let want = matches!(byte, 9..=13 | 32);
            assert_eq!(is_c_space(byte), want, "{byte}");
        }
    }

    #[test]
    fn read_array_is_none_past_the_end() {
        assert_eq!(read_array::<2>(&[1, 2, 3], 1), Some([2, 3]));
        assert_eq!(read_array::<2>(&[1, 2, 3], 2), None);
        assert_eq!(read_array::<2>(&[1, 2, 3], usize::MAX), None);
        assert_eq!(read_array::<0>(&[], 0), Some([]));
    }
}

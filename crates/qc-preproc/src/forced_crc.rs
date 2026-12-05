// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_PR_Precompiler
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qccmain.c, QCC_PR_WriteProgdefs

//! `ForcedCRC`, the progs definitions CRC a module sets in place of the one its definitions give
//! (FTEF-12.5, FTEF-35.3). Ported from FTEQCC's behaviour under ADR-0017's clean-port policy.

/// `int ForcedCRC`: 0, the CRC the definitions give, until `#forcecrc`, `#pragma forcecrc` or
/// reacc's `CodeSys` sets it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ForcedCrc(i32);

impl ForcedCrc {
    /// `ForcedCRC = value`.
    #[must_use]
    pub const fn new(value: i32) -> Self {
        Self(value)
    }

    /// Whether a CRC is forced: `if (ForcedCRC)`.
    #[must_use]
    pub const fn is_set(self) -> bool {
        self.0 != 0
    }

    /// The CRC the header holds when it is set: `crc = ForcedCRC;`, `crc` the `unsigned short`
    /// `QCC_PR_WriteProgdefs` returns, so its low 16 bits.
    #[must_use]
    pub fn crc(self) -> Option<u16> {
        // `(unsigned short)ForcedCRC`: the low 16 bits, as C's conversion to an unsigned type.
        let [low, high, _, _] = self.0.to_le_bytes();
        self.is_set().then(|| u16::from_le_bytes([low, high]))
    }
}

#[cfg(test)]
mod tests {
    use super::ForcedCrc;

    // spec FTEF-12.5: the forced CRC is the header's, its low 16 bits; 0 forces none.
    #[test]
    fn the_header_holds_the_low_bits() {
        assert_eq!(ForcedCrc::default().crc(), None);
        assert_eq!(ForcedCrc::new(5).crc(), Some(5));
        assert_eq!(ForcedCrc::new(0x0001_2345).crc(), Some(0x2345));
        assert_eq!(ForcedCrc::new(-1).crc(), Some(0xffff));
        assert_eq!(ForcedCrc::new(0x0001_0000).crc(), Some(0));
    }
}

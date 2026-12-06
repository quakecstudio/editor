// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qccmain.c, QCC_ImportProgs

//! The files a `#merge` or a `#datafile` reads into the build (FTEF-14.93, FTEF-14.94), and the
//! check `QCC_ImportProgs` makes of a merged progs's version before it reads its tables.

use core::fmt;

use qc_progs::{
    PROGS_FTE_SECONDARY16, PROGS_FTE_SECONDARY32, PROGS_VERSION, PROGS_VERSION_FTE, Progs,
    ReadError, ReadOptions,
};

/// The bytes of a progs's first word, its `version`.
const VERSION_SIZE: usize = 4;

/// A file a `#merge` or a `#datafile` reads into the build (FTEF-14.93, FTEF-14.94).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct BuildFile {
    /// The name the directive gives it, which a `#datafile`'s place in the output keeps.
    pub name: Vec<u8>,
    /// Its bytes.
    pub bytes: Vec<u8>,
}

/// Which of `WriteSourceFiles`' files a file FTEQCC keeps for the zip after the progs is,
/// `qcc_cachedsourcefile_t`'s `type` (FTEF-14.94, FTEF-21.40).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileKind {
    /// `FT_CODE`: a source file `QCC_LoadFile` read, written only with `embedsrc` or the
    /// `ftedebug` target.
    Code,
    /// `FT_DATA`: a file a `#datafile` added, always written.
    Data,
}

/// Why `QCC_ImportProgs` takes no tables from a merged progs (FTEF-14.93).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergeRefusal {
    /// A version FTEQCC does not merge: "Unsupported version: NAME".
    Unsupported,
    /// FTE's 32-bit layout: "32bit versions not supported: NAME".
    ThirtyTwoBit,
    /// A progs of a version FTEQCC merges whose tables do not load, which FTEQCC reads past
    /// their ends; this profile refuses it (FTEF-14.93).
    Unreadable(ReadError),
}

impl BuildFile {
    /// `QCC_ImportProgs`'s check of the progs this `#merge` read: version 6, or version 7 in the
    /// 16-bit layout with no compressed block and no type table, is merged; version 7 in the
    /// 32-bit layout with neither is refused after its strings and functions are read; any other
    /// is refused (FTEF-14.93).
    ///
    /// # Errors
    ///
    /// The [`MergeRefusal`] for a progs FTEQCC does not merge, or that does not load.
    pub fn merged_progs(&self) -> Result<Progs<'_>, MergeRefusal> {
        let version = self
            .bytes
            .first_chunk::<VERSION_SIZE>()
            .map(|word| i32::from_le_bytes(*word));
        if version != Some(PROGS_VERSION) && version != Some(PROGS_VERSION_FTE) {
            return Err(MergeRefusal::Unsupported);
        }
        // `QCC_ImportProgs` reads no header CRC.
        let progs = Progs::read_with(&self.bytes, ReadOptions::UNCHECKED)
            .map_err(MergeRefusal::Unreadable)?;
        let Some(fte) = progs.fte_header() else {
            return Ok(progs);
        };
        // `prog->version == 7 && prog->secondaryversion == ... && !prog->blockscompressed &&
        // !prog->numtypes`
        if fte.blockscompressed != 0 || fte.numtypes != 0 {
            return Err(MergeRefusal::Unsupported);
        }
        match fte.secondaryversion {
            PROGS_FTE_SECONDARY16 => Ok(progs),
            PROGS_FTE_SECONDARY32 => Err(MergeRefusal::ThirtyTwoBit),
            _ => Err(MergeRefusal::Unsupported),
        }
    }
}

impl MergeRefusal {
    /// FTEQCC's message for it, of the progs named `name`.
    #[must_use]
    pub fn message(&self, name: &str) -> String {
        match self {
            Self::Unsupported => format!("Unsupported version: {name}"),
            Self::ThirtyTwoBit => format!("32bit versions not supported: {name}"),
            Self::Unreadable(error) => format!("Corrupt progs: {name}: {error}"),
        }
    }
}

impl fmt::Display for MergeRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("unsupported version"),
            Self::ThirtyTwoBit => f.write_str("32-bit layout"),
            Self::Unreadable(error) => write!(f, "{error}"),
        }
    }
}

impl core::error::Error for MergeRefusal {}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        clippy::indexing_slicing,
        clippy::unwrap_in_result,
        reason = "test code: a failed write is a failed test"
    )]

    use qc_progs::{Format, ProgsFile, write};

    use super::{BuildFile, MergeRefusal};

    /// The bytes of `progs`, as a `#merge` reads them.
    fn merged(progs: &ProgsFile) -> Result<(), MergeRefusal> {
        let file = BuildFile {
            name: b"m.dat".to_vec(),
            bytes: write(progs).unwrap(),
        };
        file.merged_progs().map(|_| ())
    }

    // spec FTEF-14.93: version 6, and version 7 in the 16-bit layout with no compressed block or
    // type table, are merged, with no check of the header's CRC
    #[test]
    fn merges_version_6_and_the_16_bit_layout() {
        assert_eq!(merged(&ProgsFile::default()), Ok(()));
        let crc = ProgsFile {
            crc: 0,
            ..ProgsFile::default()
        };
        assert_eq!(merged(&crc), Ok(()));
        let fte = ProgsFile {
            format: Format::Fte16,
            ..ProgsFile::default()
        };
        assert_eq!(merged(&fte), Ok(()));
    }

    // spec FTEF-14.93: the 32-bit layout is "32bit versions not supported", a type table or any
    // other version "Unsupported version"
    #[test]
    fn refuses_what_qcc_import_progs_refuses() {
        let wide = ProgsFile {
            format: Format::Fte32,
            ..ProgsFile::default()
        };
        assert_eq!(merged(&wide), Err(MergeRefusal::ThirtyTwoBit));
        let mut typed = ProgsFile {
            format: Format::Fte16,
            ..ProgsFile::default()
        };
        typed.fte.numtypes = 1;
        assert_eq!(merged(&typed), Err(MergeRefusal::Unsupported));
        let mut five = write(&ProgsFile::default()).unwrap();
        five[0] = 5;
        let file = BuildFile {
            name: Vec::new(),
            bytes: five,
        };
        assert_eq!(file.merged_progs().err(), Some(MergeRefusal::Unsupported));
        let short = BuildFile {
            name: Vec::new(),
            bytes: vec![6, 0, 0],
        };
        assert_eq!(short.merged_progs().err(), Some(MergeRefusal::Unsupported));
        assert_eq!(
            MergeRefusal::Unsupported.message("m.dat"),
            "Unsupported version: m.dat"
        );
        assert_eq!(
            MergeRefusal::ThirtyTwoBit.message("m.dat"),
            "32bit versions not supported: m.dat"
        );
        assert_eq!(MergeRefusal::Unsupported.to_string(), "unsupported version");
        assert_eq!(MergeRefusal::ThirtyTwoBit.to_string(), "32-bit layout");
    }

    // spec FTEF-14.93: a progs of a merged version whose tables do not lie within the file is
    // refused as "Corrupt progs"
    #[test]
    fn refuses_a_progs_that_does_not_load() {
        let mut bytes = write(&ProgsFile::default()).unwrap();
        bytes.truncate(8);
        let file = BuildFile {
            name: Vec::new(),
            bytes,
        };
        let refusal = file.merged_progs().err().unwrap();
        assert!(
            matches!(refusal, MergeRefusal::Unreadable(_)),
            "{refusal:?}"
        );
        assert!(
            refusal
                .message("m.dat")
                .starts_with("Corrupt progs: m.dat: ")
        );
        assert_eq!(
            refusal.message("m.dat"),
            format!("Corrupt progs: m.dat: {refusal}")
        );
    }
}

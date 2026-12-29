// SPDX-License-Identifier: GPL-3.0-or-later

//! Why a `progs.dat` is refused.

use core::fmt;

use crate::TableId;
use crate::records::PROGS_VERSION;

/// Where a string reference that failed PROGS-15.3 or PROGS-15.4 was.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StringSite {
    /// `s_name` of global definition `index`.
    GlobalDefName(usize),
    /// `s_name` of field definition `index`.
    FieldDefName(usize),
    /// `s_name` of function `index`.
    FunctionName(usize),
    /// `s_file` of function `index`.
    FunctionFile(usize),
}

impl fmt::Display for StringSite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::GlobalDefName(index) => write!(f, "the name of global definition {index}"),
            Self::FieldDefName(index) => write!(f, "the name of field definition {index}"),
            Self::FunctionName(index) => write!(f, "the name of function {index}"),
            Self::FunctionFile(index) => write!(f, "the file name of function {index}"),
        }
    }
}

/// Why a file was rejected, in the order PROGS-15.5 checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReadError {
    /// The file is shorter than its header (PROGS-15.1, PROGS-21.9).
    TooShort {
        /// Bytes in the file.
        len: usize,
        /// Bytes in the header.
        needed: usize,
    },
    /// `version` is neither 6 (PROGS-3.1) nor FTEQCC's 7 (PROGS-19).
    WrongVersion {
        /// The stored version.
        version: i32,
    },
    /// `crc` is not the game's: 5927 for Quake (PROGS-3.2), 54730 for QuakeWorld (QW-1.2), one
    /// of Hexen II's three (H2-1.1).
    HeaderCrc {
        /// The stored CRC.
        crc: i32,
    },
    /// A version 7 `secondaryversion` other than FTE's 16-bit or 32-bit layout or uHexen2's
    /// (PROGS-19.6).
    UnsupportedFteLayout {
        /// The stored `secondaryversion`.
        secondaryversion: i32,
    },
    /// A version 7 file with compressed tables (PROGS-21.4).
    Compressed {
        /// The stored `blockscompressed`.
        blockscompressed: u32,
    },
    /// A table's offset or count is negative, or it ends past the end of the file
    /// (PROGS-15.2).
    TableOutOfBounds {
        /// The table.
        table: TableId,
    },
    /// A field definition has `DEF_SAVEGLOBAL` set (PROGS-3.4).
    FieldDefSaveGlobal {
        /// The field definition's index.
        index: usize,
    },
    /// A string reference is negative or not less than `numstrings` (PROGS-15.3).
    StringOutOfRange {
        /// Where the reference is.
        site: StringSite,
        /// The reference.
        offset: i32,
    },
    /// A string reference reaches the end of the string table without a NUL (PROGS-15.4).
    UnterminatedString {
        /// Where the reference is.
        site: StringSite,
        /// The reference.
        offset: i32,
    },
    /// A function has more than 8 parameters (PROGS-15.6).
    TooManyParms {
        /// The function's index.
        index: usize,
        /// Its `numparms`.
        numparms: i32,
    },
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooShort { len, needed } => {
                write!(
                    f,
                    "progs.dat is {len} bytes, shorter than its {needed}-byte header"
                )
            }
            Self::WrongVersion { version } => write!(
                f,
                "progs.dat has wrong version number ({version} should be {PROGS_VERSION})"
            ),
            Self::HeaderCrc { .. } => {
                f.write_str("progs.dat system vars have been modified, progdefs.h is out of date")
            }
            Self::UnsupportedFteLayout { secondaryversion } => write!(
                f,
                "progs.dat version 7 layout {secondaryversion:#010x} is not FTE's 16-bit or \
                 32-bit layout or uHexen2's"
            ),
            Self::Compressed { blockscompressed } => write!(
                f,
                "progs.dat has compressed tables (blockscompressed {blockscompressed:#x})"
            ),
            Self::TableOutOfBounds { table } => {
                write!(f, "progs.dat {table} table lies outside the file")
            }
            Self::FieldDefSaveGlobal { .. } => {
                f.write_str("PR_LoadProgs: pr_fielddefs[i].type & DEF_SAVEGLOBAL")
            }
            Self::StringOutOfRange { site, offset } => {
                write!(f, "progs.dat {site} is {offset}, outside the string table")
            }
            Self::UnterminatedString { site, offset } => write!(
                f,
                "progs.dat {site} at {offset} runs to the end of the string table without a NUL"
            ),
            Self::TooManyParms { index, numparms } => write!(
                f,
                "progs.dat function {index} has {numparms} parameters, more than 8"
            ),
        }
    }
}

impl core::error::Error for ReadError {}

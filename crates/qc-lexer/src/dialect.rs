// SPDX-License-Identifier: GPL-3.0-or-later

//! The dialects of QuakeC, and which bytes each one reads as white space or as part of a name.

/// The QuakeC dialect the lexer and parser accept.
///
/// [`Dialect::Vanilla`] is id's QuakeC as `docs/spec/language.md` records it; the lexer's
/// output for it is byte for byte what [`lex`] produces. [`Dialect::Fteqcc`] adds the
/// FTEQCC subset the Quake rerelease uses (`docs/spec/dialect-fteqcc-rerelease.md`,
/// FTE-5 to FTE-8 at the lexical level). [`Dialect::Gmqcc`] is GMQCC's QuakeC, which comes
/// later (COMP-3); at the lexical level it is treated as [`Dialect::Fteqcc`] for now.
///
/// This mirrors `qc_project::Dialect`, which deserialises it from a project file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Dialect {
    /// id's QuakeC, as id's `qcc` accepts it.
    #[default]
    Vanilla,
    /// FTEQCC's QuakeC (the rerelease subset in the MVP).
    Fteqcc,
    /// GMQCC's QuakeC.
    Gmqcc,
}

impl Dialect {
    /// Whether this dialect lexes and parses the FTEQCC extensions (FTE-1 to FTE-22).
    ///
    /// Vanilla does not; every other dialect does, since GMQCC is a superset of the FTEQCC
    /// subset the rerelease uses (COMP-3).
    #[must_use]
    pub const fn has_fteqcc_extensions(self) -> bool {
        matches!(self, Self::Fteqcc | Self::Gmqcc)
    }

    /// The dialect a literal written in this dialect is read again in, as an FTEQCC literal
    /// with every escape: GMQCC's, which reads digraphs and trigraphs (GMQ-29), else FTEQCC's.
    #[must_use]
    pub const fn extended_lexing(self) -> Self {
        match self {
            Self::Gmqcc => Self::Gmqcc,
            Self::Vanilla | Self::Fteqcc => Self::Fteqcc,
        }
    }

    /// Whether this dialect's lexer reads `b` as white space between tokens: under the vanilla
    /// dialect every byte `<= ' '` as a signed `char` ([`is_whitespace`], QC-1.3, QC-2.1);
    /// under an FTEQCC dialect only FTEQCC's `qcc_iswhite` bytes, a space, CR, LF, tab or VT
    /// (FTEF-13.15), so another control byte is "Unknown punctuation" and a byte of 0x80 or
    /// more starts a name (FTEF-13.16).
    #[must_use]
    pub const fn is_whitespace(self, b: u8) -> bool {
        if self.has_fteqcc_extensions() {
            is_fteqcc_whitespace(b)
        } else {
            is_whitespace(b)
        }
    }
}

/// FTEQCC's `qcc_iswhite`: a space, CR, LF, tab or vertical tab (FTEF-13.15).
#[must_use]
pub const fn is_fteqcc_whitespace(b: u8) -> bool {
    matches!(b, b' ' | b'\r' | b'\n' | b'\t' | 0x0b)
}

/// Whitespace as `qcc` sees it: every byte `<= ' '` as a signed `char`, so 0x01 to 0x20 and
/// 0x80 to 0xFF (QC-1.3, QC-2.1).
#[must_use]
pub const fn is_whitespace(b: u8) -> bool {
    b <= b' ' || b >= 0x80
}

/// Whether `b` may start a name: an ASCII letter or `_` (QC-3.1).
#[must_use]
pub const fn is_name_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

/// Whether `b` may follow the first byte of a name: an ASCII letter, a digit or `_` (QC-3.1).
#[must_use]
pub const fn is_name_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

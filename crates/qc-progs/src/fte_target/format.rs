// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_OPCodeSetTarget

//! The output formats FTEQCC can write, and the names `#pragma TARGET` gives them.

use super::Revision;

/// An output format of `targets[]` (`qcc_targetformat_t`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TargetFormat {
    /// `QCF_STANDARD`, the default.
    #[default]
    Standard,
    /// `QCF_QSS`.
    Qss,
    /// `QCF_HEXEN2`.
    Hexen2,
    /// `QCF_UHEXEN2`.
    Uhexen2,
    /// `QCF_KK7`.
    Kk7,
    /// `QCF_FTE`.
    Fte,
    /// `QCF_FTEH2`.
    Fteh2,
    /// `QCF_FTEDEBUG`.
    FteDebug,
    /// `QCF_DARKPLACES`.
    Darkplaces,
    /// `QCF_QTEST`.
    Qtest,
}

impl TargetFormat {
    /// Whether `QCC_PR_DummyDef` takes it for Hexen II's, under which a definition named `float`
    /// leaves the keyword on: `QCF_HEXEN2` or `QCF_UHEXEN2` (FTEF-20.4).
    #[must_use]
    pub const fn keeps_float(self) -> bool {
        matches!(self, Self::Hexen2 | Self::Uhexen2)
    }

    /// Whether it targets Hexen II's engine, FTEQCC's `qcc_targetformat_ishexen2`:
    /// `QCF_HEXEN2`, `QCF_UHEXEN2` or `QCF_FTEH2`, for which `QCC_SetDefaultProperties` turns
    /// on `thinktime`, `until` and `loop` (FTEF-20.3).
    #[must_use]
    pub const fn targets_hexen2_engine(self) -> bool {
        match self {
            Self::Hexen2 | Self::Uhexen2 | Self::Fteh2 => true,
            Self::Standard
            | Self::Qss
            | Self::Kk7
            | Self::Fte
            | Self::FteDebug
            | Self::Darkplaces
            | Self::Qtest => false,
        }
    }

    /// Whether `random()`'s opcodes leave their value in the return global, "hexen2 requires
    /// the output be def_ret": `QCF_HEXEN2` and `QCF_UHEXEN2` (FTEF-27.23).
    #[must_use]
    pub const fn random_into_return(self) -> bool {
        match self {
            Self::Hexen2 | Self::Uhexen2 => true,
            Self::Standard
            | Self::Qss
            | Self::Kk7
            | Self::Fte
            | Self::Fteh2
            | Self::FteDebug
            | Self::Darkplaces
            | Self::Qtest => false,
        }
    }

    /// Whether it writes the sources into the program, as `ftedebug`'s `debugtarget` does
    /// (`sourceaswell |= flag_embedsrc;`, FTEF-21.40).
    #[must_use]
    pub const fn embeds_sources(self) -> bool {
        match self {
            Self::FteDebug => true,
            Self::Standard
            | Self::Qss
            | Self::Hexen2
            | Self::Uhexen2
            | Self::Kk7
            | Self::Fte
            | Self::Fteh2
            | Self::Darkplaces
            | Self::Qtest => false,
        }
    }

    /// The `flag_undefwordsize` `QCC_OPCodeSetTarget` sets for it, `true` only for
    /// `QCF_DARKPLACES`: `flag_undefwordsize = false; ... case QCF_DARKPLACES: flag_undefwordsize
    /// = true;` (FTEF-22.4).
    #[must_use]
    pub const fn undefined_word_size(self) -> bool {
        matches!(self, Self::Darkplaces)
    }

    /// Whether `QCC_PR_FinishCompilation` lets a function be `extern` under it: `QCF_FTE`,
    /// `QCF_FTEDEBUG` or `QCF_FTEH2` (`if (qcc_targetformat == QCF_FTE || qcc_targetformat ==
    /// QCF_FTEDEBUG || qcc_targetformat == QCF_FTEH2) externokay = true;`, FTEF-22.5).
    #[must_use]
    pub const fn supports_extern(self) -> bool {
        matches!(self, Self::Fte | Self::FteDebug | Self::Fteh2)
    }

    /// The highest revision of the format (`QCTARGVER_*_MAX`); a format with none has only
    /// [`Revision::NONE`].
    #[must_use]
    pub const fn max_revision(self) -> Revision {
        match self {
            Self::Fte | Self::Fteh2 | Self::FteDebug => Revision::FTE_MAX,
            Self::Darkplaces => Revision::DP_MAX,
            Self::Qss | Self::Standard | Self::Hexen2 | Self::Uhexen2 | Self::Kk7 | Self::Qtest => {
                Revision::NONE
            }
        }
    }

    /// Whether `QCC_WriteData` writes version 7 for it in the 16-bit layout:
    /// `progs.version = PROG_EXTENDEDVERSION;` under `QCF_FTE`, `QCF_FTEH2`, `QCF_FTEDEBUG` and
    /// `QCF_QSS` (FTE-24.3); DarkPlaces' stays version 6.
    #[must_use]
    pub const fn writes_version_7(self) -> bool {
        matches!(self, Self::Fte | Self::Fteh2 | Self::FteDebug | Self::Qss)
    }
}

/// `targets[]`: each name `#pragma TARGET` matches in any case, its format and its default
/// revision.
pub const TARGETS: [(&str, TargetFormat, Revision); 21] = [
    ("standard", TargetFormat::Standard, Revision::NONE),
    ("vanilla", TargetFormat::Standard, Revision::NONE),
    ("q1", TargetFormat::Standard, Revision::NONE),
    ("id", TargetFormat::Standard, Revision::NONE),
    ("quakec", TargetFormat::Standard, Revision::NONE),
    ("qs", TargetFormat::Standard, Revision::NONE),
    ("qss", TargetFormat::Qss, Revision::NONE),
    ("hexen2", TargetFormat::Hexen2, Revision::NONE),
    ("h2", TargetFormat::Hexen2, Revision::NONE),
    ("uhexen2", TargetFormat::Uhexen2, Revision::NONE),
    ("kkqwsv", TargetFormat::Kk7, Revision::NONE),
    ("kk7", TargetFormat::Kk7, Revision::NONE),
    ("version7", TargetFormat::Kk7, Revision::NONE),
    ("fte", TargetFormat::Fte, Revision::FTE_DEFAULT),
    ("fteh2", TargetFormat::Fteh2, Revision::FTE_DEFAULT),
    ("ftedebug", TargetFormat::FteDebug, Revision::FTE_DEFAULT),
    ("debug", TargetFormat::FteDebug, Revision::FTE_DEFAULT),
    ("quake2c", TargetFormat::Fte, Revision::FTE_BYTES),
    ("darkplaces", TargetFormat::Darkplaces, Revision::DP_DEFAULT),
    ("dp", TargetFormat::Darkplaces, Revision::DP_DEFAULT),
    ("qtest", TargetFormat::Qtest, Revision::NONE),
];

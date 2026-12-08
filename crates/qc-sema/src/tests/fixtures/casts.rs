// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! The flags and the target the semantic model's casts and conversions read
//! (`docs/spec/dialect-fteqcc.md` FTEF-22), and the pointer casts of FTEF-19.31. Each program is
//! also a case of the cast family of `cargo xtask oracles builtins`, which compares the outcome
//! with the pinned FTEQCC.

use qc_diag::Code;

use crate::tests::codes_with;

/// The codes of [`analysed`] with no option.
pub(in crate::tests) fn codes(source: &str) -> Vec<Code> {
    codes_with(source, &[])
}

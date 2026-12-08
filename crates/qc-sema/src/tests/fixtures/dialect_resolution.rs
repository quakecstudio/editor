// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! Resolution under the FTEQCC profile where FTEQCC differs from vanilla
//! (`docs/spec/dialect-fteqcc-rerelease.md`, FTE-15.4, FTE-17, FTE-18, FTE-19, FTE-21 and
//! FTE-22), each checked against the vanilla resolution of the same source.

use qc_diag::Code;

use crate::resolve::ModuleIndex;

/// The error codes of an index, warnings left out.
pub(in crate::tests) fn error_codes(index: &ModuleIndex) -> Vec<Code> {
    index
        .diagnostics
        .iter()
        .filter(|d| d.diagnostic.code.is_error())
        .map(|d| d.diagnostic.code)
        .collect()
}

/// The codes of every diagnostic of an index.
pub(in crate::tests) fn all_codes(index: &ModuleIndex) -> Vec<Code> {
    index
        .diagnostics
        .iter()
        .map(|d| d.diagnostic.code)
        .collect()
}

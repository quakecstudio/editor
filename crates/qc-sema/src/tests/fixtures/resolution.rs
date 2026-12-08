// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! Resolution and diagnostics tests (QC-11, QC-12, QC-13.6; QCD-3, QCD-4.1, QCD-7.3).

use qc_diag::Code;

use crate::tests::index_of;

/// The codes of the diagnostics an index reports, in order.
pub(in crate::tests) fn resolved_codes(source: &str) -> Vec<Code> {
    index_of(source)
        .diagnostics
        .iter()
        .map(|d| d.diagnostic.code)
        .collect()
}

/// The messages of the "Unknown value" errors of a vanilla module of one file.
pub(in crate::tests) fn unknown_values(source: &str) -> Vec<String> {
    index_of(source)
        .diagnostics
        .iter()
        .filter(|d| d.diagnostic.code == Code::E0301)
        .map(|d| d.diagnostic.message.clone())
        .collect()
}

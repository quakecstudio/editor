// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! Resolution of the FTEQCC dialect binding forms
//! (`docs/spec/dialect-fteqcc-rerelease.md`): `const`/`var`/`nosave` globals, `enum` names,
//! `typedef` type names, `for`-loop locals and the new expression forms resolve with no
//! error under the FTEQCC profile (P2-03).

use crate::tests::fte_index_of;

/// The diagnostics of resolving `source` under the FTEQCC dialect.
pub(in crate::tests) fn fte_errors(source: &str) -> Vec<String> {
    fte_index_of(source)
        .diagnostics
        .iter()
        .map(|d| format!("{} {}", d.diagnostic.code.as_str(), d.diagnostic.message))
        .collect()
}

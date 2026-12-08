// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! Definitions as id's `PR_ParseDefs` and `PR_GetDef` and FTEQCC's `QCC_PR_ParseDefs` and
//! `QCC_PR_GetDef` make them: initialiser types and casts, constness, parameters, array sizes,
//! typedefs, enums and the redeclaration rules (QC-11, QC-13, FTEF-19). Each program here is
//! also a case of the definitions family of `cargo xtask oracles builtins`, which compares the
//! outcome with id's qcc and the pinned FTEQCC.

use qc_diag::Code;

use crate::resolve::ModuleIndex;
use crate::tests::{fte_index_of, index_of};

/// Every diagnostic of `index`, as its code and message.
pub(in crate::tests) fn diagnostics(index: &ModuleIndex) -> Vec<(Code, String)> {
    index
        .diagnostics
        .iter()
        .map(|d| (d.diagnostic.code, d.diagnostic.message.clone()))
        .collect()
}

/// The codes of `index`'s diagnostics, in order.
pub(in crate::tests) fn index_codes(index: &ModuleIndex) -> Vec<Code> {
    index
        .diagnostics
        .iter()
        .map(|d| d.diagnostic.code)
        .collect()
}

/// The codes of the diagnostics of the vanilla program `source`.
pub(in crate::tests) fn vanilla_codes(source: &str) -> Vec<Code> {
    index_codes(&index_of(source))
}

/// The codes of the diagnostics of the FTEQCC program `source`.
pub(in crate::tests) fn fte_codes(source: &str) -> Vec<Code> {
    index_codes(&fte_index_of(source))
}

/// The diagnostics, as code and message, of the FTEQCC program `source`.
pub(in crate::tests) fn fte_messages(source: &str) -> Vec<(Code, String)> {
    diagnostics(&fte_index_of(source))
}

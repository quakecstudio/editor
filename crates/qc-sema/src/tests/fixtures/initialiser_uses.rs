// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! Name uses outside function bodies and in FTEQCC member access (P2-34): a file-level
//! initialiser (FTE-10.2), a parameter's default value (FTE-18.2) and the selector of a
//! member access (FTE-9, FTE-13, FTE-14) are references, and unknown when they resolve to
//! nothing.

use qc_diag::Code;

use crate::resolve::ModuleIndex;
use crate::symbol::DefId;

/// The definition named `name`, the first if there are several.
pub(in crate::tests) fn def_named(index: &ModuleIndex, name: &str) -> DefId {
    DefId::new(index.defs.iter().position(|d| d.name == name).unwrap())
}

/// The number of references to the definition named `name`.
pub(in crate::tests) fn refs_to(index: &ModuleIndex, name: &str) -> usize {
    index.references(def_named(index, name), false).len()
}

/// The names reported as unknown values, in order.
pub(in crate::tests) fn unknown(index: &ModuleIndex) -> Vec<String> {
    index
        .diagnostics
        .iter()
        .filter(|d| d.diagnostic.code == Code::E0301)
        .map(|d| d.diagnostic.message.clone())
        .collect()
}

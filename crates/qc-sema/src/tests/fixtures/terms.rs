// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! The terms FTEQCC reads before an operator: the prefix operators, truth tests, `?:`, casts,
//! the vector constructor, `sizeof` and `_length` (`docs/spec/dialect-fteqcc.md` FTEF-30). Each
//! case's diagnostics are the pinned FTEQCC's on the standard target (2026-10-27); a warning its
//! settings make an error is `E0125` (F313).

use qc_diag::Code;

use crate::tests::diags;

pub(in crate::tests) fn term_body(statement: &str) -> Vec<(Code, String)> {
    diags(&format!(
        "const float k = 3; entity world;\nvoid() g = {{ local float a; local vector v; \
         local string s; local entity e; local int i; {statement} }};\n"
    ))
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! Calls as FTEQCC checks them (`docs/spec/dialect-fteqcc.md` FTEF-32). Each case's
//! diagnostics are the pinned FTEQCC's on the standard target (2026-10-27); a warning its
//! settings make an error is `E0125` (F313).

use qc_diag::Code;

use crate::tests::diags;

pub(in crate::tests) const DEFS: &str = "entity self; .void() think; float() random = #7; void(float x) f1 = {}; \
                    void(float x, float y = 2) d = {}; void(float x, optional float y) o = {}; \
                    void(...) va = {}; void() vf = {}; float(float x) ff = { return x; };\n";

pub(in crate::tests) fn body(statement: &str) -> Vec<(Code, String)> {
    diags(&format!(
        "{DEFS}void() g = {{ local float a; local string s; local int i; {statement} }};\n"
    ))
}

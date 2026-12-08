// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! The types of FTEQCC's operators, from the opcode each is given (`docs/spec/dialect-fteqcc.md`
//! FTEF-23).

use qc_diag::Code;

pub(in crate::tests) fn one_pair(code: Code, message: &str) -> (Code, String) {
    (code, message.to_owned())
}

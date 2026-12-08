// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! Definitions, functions, literals and layout: QC-11.6, QC-11.10, QC-11.11, QC-13.3 to
//! QC-13.11, QC-20, QC-21 and QC-27.12.

use crate::tests::string;

/// The global definitions named `name`, as (type bits, offset).
pub(in crate::tests) fn defs_named(p: &qc_progs::ProgsFile, name: &str) -> Vec<(u32, u32)> {
    p.global_defs
        .iter()
        .filter(|d| string(p, d.s_name) == name)
        .map(|d| (d.type_bits, d.ofs))
        .collect()
}

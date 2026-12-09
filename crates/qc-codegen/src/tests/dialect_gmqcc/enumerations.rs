// SPDX-License-Identifier: GPL-3.0-or-later

//! GMQ-31 Enumerations: the tests that pin `docs/spec/dialect-gmqcc.md`, section GMQ-31.

use qc_progs::ProgsFile;

use crate::tests::{global, gmq_std_progs, words};

/// The value of each float constant `names` names in `out`.
fn values(out: &ProgsFile, names: &[&str]) -> Vec<f32> {
    names
        .iter()
        .map(|name| f32::from_bits(words(out, global(out, name), 1)[0]))
        .collect()
}

// spec GMQ-31.1: the names count from 0, a value may name its own item, which holds the count,
// and the count goes on from a written value
#[test]
fn an_enum_counts_on_from_each_value() {
    let out = gmq_std_progs(
        "enum { __ = (__ - 1), A = (__ + 1), B, C };\nenum { D = C + B, E, };\nenum { };\n",
    );
    assert_eq!(
        values(&out, &["__", "A", "B", "C", "D", "E"]),
        [-1.0, 0.0, 1.0, 2.0, 3.0, 4.0]
    );
}

// spec GMQ-31.2: `: flag` doubles from 2, and on from a written value plus one
#[test]
fn a_flag_enum_doubles() {
    let out = gmq_std_progs("enum : flag { F1, F2, F3 = 5, F4 };\n");
    assert_eq!(
        values(&out, &["F1", "F2", "F3", "F4"]),
        [2.0, 4.0, 5.0, 12.0]
    );
}

// spec GMQ-31.2: `: reverse` numbers the names down to 0, a written value included
#[test]
fn a_reverse_enum_counts_down() {
    let out = gmq_std_progs("enum : reverse { R1, R2 = 7, R3, R4 };\n");
    assert_eq!(
        values(&out, &["R1", "R2", "R3", "R4"]),
        [3.0, 2.0, 1.0, 0.0]
    );
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! QC-8 Frame macros and $ commands: the tests that pin `docs/spec/language.md`, section QC-8.

use qc_syntax::Dialect;

use crate::tests::fixtures::expansion::rendered;

// spec QC-8.5: a frame macro reference is rendered as its frame number, and every other float
// literal as written.
#[test]
fn rendering_writes_a_frame_reference_as_its_number() {
    assert_eq!(
        rendered(
            "$frame stand walk\nfloat f = $walk;\nfloat g = 1.50;\n",
            Dialect::Vanilla
        ),
        "float f = 1 ;\nfloat g = 1.50;"
    );
}

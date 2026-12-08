// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-13 Further tokens: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-13.

use qc_diag::Code;

use crate::tests::fixtures::dialect_builtins::fte_analysis_errors;

// spec FTEF-13.7: a prefixed string is a string, after `:` and joined after `#` and a string
#[test]
fn prefixed_strings_are_read_as_strings() {
    for source in [
        "void() f = :u8\"ex_a\";\n",
        "void() f = #\"ex_\" u8\"a\";\n",
        "void() f = #\"ex_\" L\"a\";\n",
        "void() f = :R\"x(ex_a)x\";\n",
    ] {
        assert_eq!(fte_analysis_errors(source), [], "{source:?}");
    }
    assert_eq!(
        fte_analysis_errors("void() f = #u8\"ex_a\";\n"),
        [Code::E0209]
    );
}

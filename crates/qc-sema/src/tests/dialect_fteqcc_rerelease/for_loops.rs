// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-2 for loops: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-2.

use crate::tests::fixtures::dialect::fte_errors;

// spec FTE-2.2: a `for`-loop local declared in the init clause resolves in the loop.
#[test]
fn for_loop_local_resolves() {
    let source = "float n, sum;\n\
                  void() f = { for (float i = 0; i < n; i++) sum = sum + i; };\n";
    assert_eq!(fte_errors(source), Vec::<String>::new());
}

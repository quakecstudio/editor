// SPDX-License-Identifier: GPL-3.0-or-later

//! QC-6 String literals: the tests that pin `docs/spec/language.md`, section QC-6.

use crate::tests::fixtures::tree::{node, typed_body};
use crate::tests::index_of;

// spec QC-6.2: a vanilla string literal's node holds the bytes the lexer reads, escapes read.
#[test]
fn a_vanilla_string_literal_is_its_bytes() {
    let index = index_of("string s;\nvoid() t = { s = \"a\\nb\"; };\n");
    let tree = typed_body(&index, "t").tree();
    let assign = node(tree, node(tree, tree.statements()[0]).children[0]);
    let literal = node(tree, assign.children[1]);
    assert_eq!(literal.typed.string.as_deref(), Some(&b"a\nb"[..]));
    assert_eq!(literal.typed.constant, None);
}

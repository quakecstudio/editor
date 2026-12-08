// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-5 Increment and decrement operators: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-5.

use crate::tests::fixtures::tree::{node, typed_body};
use crate::tests::fte_index_of;
use crate::tree::{Expr, Kind, Step};

// spec FTE-5.1: `g++` and `g--` are postfix expressions, each its own step.
// spec FTEF-30.11: `_length` is an intrinsic, not a call.
#[test]
fn postfix_steps_and_length_are_their_own_kinds() {
    let index =
        fte_index_of("float g; float arr[3];\nvoid() t = { g++; g--; g = _length(arr); };\n");
    let tree = typed_body(&index, "t").tree();
    let first = |i: usize| node(tree, node(tree, tree.statements()[i]).children[0]);
    assert_eq!(first(0).kind, Kind::Expr(Expr::Postfix(Step::Increment)));
    assert_eq!(first(1).kind, Kind::Expr(Expr::Postfix(Step::Decrement)));
    let length = node(tree, first(2).children[1]);
    assert_eq!(length.kind, Kind::Expr(Expr::Length));
}

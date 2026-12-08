// SPDX-License-Identifier: GPL-3.0-or-later

//! QC-4 Float literals: the tests that pin `docs/spec/language.md`, section QC-4.

use crate::tests::fixtures::tree::{node, typed_body, value};
use crate::tests::index_of;
use crate::tree::ConstType;

// spec QC-4.1: a vanilla float literal is the constant `atof` of its text gives.
#[test]
fn a_vanilla_literal_is_its_constant() {
    let index = index_of("float g; vector v;\nvoid() t = { g = 1.5; v = '1 2 3'; };\n");
    let tree = typed_body(&index, "t").tree();
    let assigned = |i: usize| {
        let assign = node(tree, node(tree, tree.statements()[i]).children[0]);
        node(tree, assign.children[1]).typed.constant
    };
    assert_eq!(
        value(assigned(0)),
        Some((ConstType::Float, [1.5f32.to_bits(), 0, 0]))
    );
    assert_eq!(
        value(assigned(1)),
        Some((ConstType::Vector, [1f32, 2f32, 3f32].map(f32::to_bits)))
    );
}

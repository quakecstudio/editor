// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! The typed tree of a body (ADR-0032): each statement and expression the check read, nested as
//! written, with the type and the opcode the check gave it.

use crate::tree::{ConstType, Constant, Kind, Node, NodeId, Tree};
use crate::{DefId, ModuleIndex, TypedBody};

/// The checked body of `name` in `index`.
pub(in crate::tests) fn typed_body<'i>(index: &'i ModuleIndex, name: &str) -> &'i TypedBody {
    let id = index
        .defs
        .iter()
        .position(|d| d.name == name)
        .map(DefId::new)
        .unwrap();
    &index.bodies[&id]
}

/// The node `id` of `tree`.
pub(in crate::tests) fn node(tree: &Tree, id: NodeId) -> &Node {
    tree.node(id).unwrap()
}

/// The kinds of the children of `parent`.
pub(in crate::tests) fn kinds(tree: &Tree, parent: &Node) -> Vec<Kind> {
    parent
        .children
        .iter()
        .map(|&child| node(tree, child).kind)
        .collect()
}

pub(in crate::tests) const PROGRAM: &str = "float g, h; entity e; .float f;\n\
    void() t = { local float i; g = h + 1; if (g) e.f = g * 2; while (h < 3) h = h + 1; \
    return; };\n";

/// The definition `name` of `index`.
pub(in crate::tests) fn def(index: &ModuleIndex, name: &str) -> Option<DefId> {
    index
        .defs
        .iter()
        .position(|d| d.name == name)
        .map(DefId::new)
}

/// The type and words of `constant`.
pub(in crate::tests) fn value(constant: Option<Constant>) -> Option<(ConstType, [u32; 3])> {
    constant.map(|c| (c.const_type(), c.words()))
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! The typed tree of a body (ADR-0032): each statement and expression the check read, nested as
//! written, with the type and the opcode the check gave it.

#![expect(
    clippy::indexing_slicing,
    reason = "test code: indexes are checked by the test"
)]

use qc_progs::Op;

use super::{fte_index_of, index_of};
use crate::tree::{BinaryOp, Expr, Kind, Node, NodeId, Step, Stmt, Tree};
use crate::{DefId, ModuleIndex, SimpleType, Type, TypedBody};

/// The checked body of `name` in `index`.
fn body<'i>(index: &'i ModuleIndex, name: &str) -> &'i TypedBody {
    let id = index
        .defs
        .iter()
        .position(|d| d.name == name)
        .map(DefId::new)
        .unwrap();
    &index.bodies[&id]
}

/// The node `id` of `tree`.
fn node(tree: &Tree, id: NodeId) -> &Node {
    tree.node(id).unwrap()
}

/// The kinds of the children of `parent`.
fn kinds(tree: &Tree, parent: &Node) -> Vec<Kind> {
    parent
        .children
        .iter()
        .map(|&child| node(tree, child).kind)
        .collect()
}

const PROGRAM: &str = "float g, h; entity e; .float f;\n\
    void() t = { local float i; g = h + 1; if (g) e.f = g * 2; while (h < 3) h = h + 1; \
    return; };\n";

#[test]
fn an_fteqcc_body_is_its_statements_and_their_expressions() {
    let index = fte_index_of(PROGRAM);
    let t = body(&index, "t");
    let tree = t.tree();
    let statements: Vec<Kind> = tree
        .statements()
        .iter()
        .map(|&id| node(tree, id).kind)
        .collect();
    assert_eq!(
        statements,
        [
            Kind::Stmt(Stmt::Local),
            Kind::Stmt(Stmt::Expr),
            Kind::Stmt(Stmt::If),
            Kind::Stmt(Stmt::While),
            Kind::Stmt(Stmt::Return),
        ]
    );
    // `g = h + 1;`: the assignment, its target and its value, and the sum's operands.
    let assign = node(tree, node(tree, tree.statements()[1]).children[0]);
    assert_eq!(assign.kind, Kind::Expr(Expr::Assign(BinaryOp::Assign)));
    assert_eq!(
        kinds(tree, assign),
        [
            Kind::Expr(Expr::Name),
            Kind::Expr(Expr::Binary(Some(BinaryOp::Add)))
        ]
    );
    let sum = node(tree, assign.children[1]);
    assert_eq!(
        kinds(tree, sum),
        [Kind::Expr(Expr::Name), Kind::Expr(Expr::Literal)]
    );
    assert_eq!(sum.typed.ty, Some(Type::Simple(SimpleType::Float)));
    assert_eq!(sum.typed.opcode, Some(Op::AddF));
    // A name has the definition it resolves to; a literal its constant.
    let h = node(tree, sum.children[0]);
    let h_def = index
        .defs
        .iter()
        .position(|d| d.name == "h")
        .map(DefId::new);
    assert_eq!(h.typed.def, h_def);
    assert!(node(tree, sum.children[1]).typed.constant.is_some());
    // `if (g) e.f = g * 2;`: the condition, then the statement it guards.
    let if_ = node(tree, tree.statements()[2]);
    assert_eq!(
        kinds(tree, if_),
        [Kind::Expr(Expr::Name), Kind::Stmt(Stmt::Expr)]
    );
}

#[test]
fn a_vanilla_body_is_its_statements_and_their_expressions() {
    let index = index_of(PROGRAM);
    let t = body(&index, "t");
    let tree = t.tree();
    assert_eq!(tree.statements().len(), 5);
    let assign = node(tree, node(tree, tree.statements()[1]).children[0]);
    assert_eq!(assign.kind, Kind::Expr(Expr::Assign(BinaryOp::Assign)));
    let sum = node(tree, assign.children[1]);
    assert_eq!(sum.kind, Kind::Expr(Expr::Binary(Some(BinaryOp::Add))));
    assert_eq!(sum.typed.opcode, Some(Op::AddF));
    let h = node(tree, sum.children[0]);
    let h_def = index
        .defs
        .iter()
        .position(|d| d.name == "h")
        .map(DefId::new);
    assert_eq!((h.kind, h.typed.def), (Kind::Expr(Expr::Name), h_def));
}

#[test]
fn postfix_steps_and_length_are_their_own_kinds() {
    let index =
        fte_index_of("float g; float arr[3];\nvoid() t = { g++; g--; g = _length(arr); };\n");
    let tree = body(&index, "t").tree();
    let first = |i: usize| node(tree, node(tree, tree.statements()[i]).children[0]);
    assert_eq!(first(0).kind, Kind::Expr(Expr::Postfix(Step::Increment)));
    assert_eq!(first(1).kind, Kind::Expr(Expr::Postfix(Step::Decrement)));
    let length = node(tree, first(2).children[1]);
    assert_eq!(length.kind, Kind::Expr(Expr::Length));
}

#[test]
fn a_state_header_is_the_first_statement() {
    let source = "void() th;\nvoid() t = [1, th] { };\n";
    for index in [index_of(source), fte_index_of(source)] {
        let tree = body(&index, "t").tree();
        assert_eq!(
            node(tree, tree.statements()[0]).kind,
            Kind::Stmt(Stmt::State)
        );
    }
}

#[test]
fn an_expression_a_fatal_error_ended_has_no_type() {
    // A call of a float is the fatal error "not a function" (FTEF-23.6): the call and the
    // assignment it is in end with no type, while what was read before it keeps its own.
    let index = fte_index_of("float g, h;\nvoid() t = { g = h(1); };\n");
    let tree = body(&index, "t").tree();
    let assign = node(tree, node(tree, tree.statements()[0]).children[0]);
    assert_eq!(assign.kind, Kind::Expr(Expr::Assign(BinaryOp::Assign)));
    assert_eq!(assign.typed.ty, None);
    let call = node(tree, assign.children[1]);
    assert_eq!((call.kind, &call.typed.ty), (Kind::Expr(Expr::Call), &None));
    let target = node(tree, assign.children[0]);
    assert_eq!(target.typed.ty, Some(Type::Simple(SimpleType::Float)));
}

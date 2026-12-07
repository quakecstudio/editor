// SPDX-License-Identifier: GPL-3.0-or-later

//! The typed tree of a body (ADR-0032): each statement and expression the check read, nested as
//! written, with the type and the opcode the check gave it.

#![expect(
    clippy::indexing_slicing,
    reason = "test code: indexes are checked by the test"
)]

use qc_progs::Op;

use super::{ModuleSpec, fte_index_of, index_of, resolve};
use crate::tree::{
    BinaryOp, Builder, ConstType, Constant, Context, Expr, IfTest, Init, Kind, Node, NodeId,
    Outcome, Step, Stmt, Tree, Typed,
};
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

/// The definition `name` of `index`.
fn def(index: &ModuleIndex, name: &str) -> Option<DefId> {
    index
        .defs
        .iter()
        .position(|d| d.name == name)
        .map(DefId::new)
}

/// The type and words of `constant`.
fn value(constant: Option<Constant>) -> Option<(ConstType, [u32; 3])> {
    constant.map(|c| (c.const_type(), c.words()))
}

const FLOAT: Type = Type::Simple(SimpleType::Float);

// spec FTEF-34.2: `if`, `if not` and `if !` are told apart, the last two acting when the
// condition fails.
#[test]
fn an_if_records_how_it_tests_its_condition() {
    let index =
        fte_index_of("float g;\nvoid() t = { if (g) g = 1; if not (g) g = 2; if !(g) g = 3; };\n");
    let t = body(&index, "t");
    let tree = t.tree();
    let tests: Vec<(IfTest, Outcome)> = tree
        .statements()
        .iter()
        .filter_map(|&id| match node(tree, id).kind {
            Kind::Stmt(Stmt::If(test)) => Some((test, test.outcome())),
            _ => None,
        })
        .collect();
    assert_eq!(
        tests,
        [
            (IfTest::Holds, Outcome::Holds),
            (IfTest::Not, Outcome::Fails),
            (IfTest::Bang, Outcome::Fails),
        ]
    );
}

// spec FTEF-23.4: each operator is a node with the opcode `QCC_PR_ChooseOpcode` took.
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
            Kind::Stmt(Stmt::If(IfTest::Holds)),
            Kind::Stmt(Stmt::While(Outcome::Holds)),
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

// spec QC-16.1: each operator is a node with the opcode of its row of the table.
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

// spec QC-4.1: a vanilla float literal is the constant `atof` of its text gives.
#[test]
fn a_vanilla_literal_is_its_constant() {
    let index = index_of("float g; vector v;\nvoid() t = { g = 1.5; v = '1 2 3'; };\n");
    let tree = body(&index, "t").tree();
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

// spec FTE-5.1: `g++` and `g--` are postfix expressions, each its own step.
// spec FTEF-30.11: `_length` is an intrinsic, not a call.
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

// spec QC-13.6: `[frame, next]` is the body's first statement, of its frame and its think.
#[test]
fn a_state_header_is_the_first_statement() {
    let source = "void() th;\nvoid() t = [1, th] { };\n";
    for index in [index_of(source), fte_index_of(source)] {
        let tree = body(&index, "t").tree();
        let state = node(tree, tree.statements()[0]);
        assert_eq!(state.kind, Kind::Stmt(Stmt::State));
        assert_eq!(
            kinds(tree, state),
            [Kind::Expr(Expr::Literal), Kind::Expr(Expr::Name)]
        );
        let frame = node(tree, state.children[0]);
        assert_eq!(frame.typed.ty, Some(FLOAT));
        assert_eq!(
            value(frame.typed.constant),
            Some((ConstType::Float, [1f32.to_bits(), 0, 0]))
        );
        let think = node(tree, state.children[1]);
        assert_eq!(think.typed.def, def(&index, "th"));
        assert!(matches!(think.typed.ty, Some(Type::Function(_))));
    }
}

// spec FTEF-23.6: a fatal error stops the check of its statement, so what it ended has no type.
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

// spec GMQ-22.3: an element picked inside `e.( )` is the field its index names, unless reading
// the index ended the statement.
#[test]
fn a_picked_field_has_no_type_when_its_index_failed() {
    let index = resolve(&ModuleSpec {
        files: &[".float fs[2]; entity e; float g, h;\n\
                  void() t = { g = e.(fs[0]); g = e.(fs[h(1)]); };\n"],
        dialect: qc_syntax::Dialect::Gmqcc,
    });
    let tree = body(&index, "t").tree();
    let selector = |i: usize| {
        let assign = node(tree, node(tree, tree.statements()[i]).children[0]);
        let member = node(tree, assign.children[1]);
        let paren = node(tree, member.children[1]);
        let index = node(tree, paren.children[0]);
        (
            paren.kind,
            paren.typed.ty.clone(),
            index.kind,
            index.typed.ty.clone(),
        )
    };
    let field = Some(Type::Field(FLOAT.into()));
    let (paren, paren_ty, index_kind, index_ty) = selector(0);
    assert_eq!(
        (paren, index_kind),
        (Kind::Expr(Expr::Paren), Kind::Expr(Expr::Index))
    );
    assert_eq!((&paren_ty, &index_ty), (&field, &field));
    let (_, paren_ty, _, index_ty) = selector(1);
    assert_eq!((paren_ty, index_ty), (None, None));
}

// spec FTEF-23.4: the type at a span is the last expression closed there with one, the outer
// of two that share it.
#[test]
fn the_type_at_a_span_is_the_outer_expressions() {
    let mut builder = Builder::default();
    let span = qc_diag::Span::new(4, 9);
    let typed = |ty: Type| Typed {
        ty: Some(ty),
        ..Typed::default()
    };
    let outer = builder.open();
    builder.leaf(Kind::Expr(Expr::Name), span, typed(FLOAT));
    builder.close(
        outer,
        Kind::Expr(Expr::Cast),
        span,
        typed(Type::Simple(SimpleType::String)),
    );
    // An outer expression a fatal error left with no type keeps its operand's.
    let untyped = qc_diag::Span::new(10, 12);
    let outer = builder.open();
    builder.leaf(Kind::Expr(Expr::Name), untyped, typed(FLOAT));
    builder.close(outer, Kind::Expr(Expr::Cast), untyped, Typed::default());
    let tree = builder.finish(Context::default());
    assert_eq!(tree.type_at(span), Some(&Type::Simple(SimpleType::String)));
    assert_eq!(tree.type_at(untyped), Some(&FLOAT));
    assert_eq!(tree.type_at(qc_diag::Span::new(0, 1)), None);
}

// spec FTEF-23.6: a node opened and never closed gives its children to the node around it, so
// each node closed keeps its own parent.
#[test]
fn a_node_left_open_gives_its_children_to_its_parent() {
    let mut builder = Builder::default();
    let span = qc_diag::Span::new(0, 1);
    let statement = builder.open();
    let _abandoned = builder.open();
    builder.leaf(Kind::Expr(Expr::Name), span, Typed::default());
    builder.close(statement, Kind::Stmt(Stmt::Expr), span, Typed::default());
    let next = builder.open();
    builder.close(next, Kind::Stmt(Stmt::Empty), span, Typed::default());
    let tree = builder.finish(Context::default());
    assert_eq!(tree.statements().len(), 2);
    let first = node(&tree, tree.statements()[0]);
    assert_eq!(kinds(&tree, first), [Kind::Expr(Expr::Name)]);
}

// spec QC-11.10: each local a statement declares is a node with its definition and how it is
// initialised.
#[test]
fn a_vanilla_local_statement_is_its_declarators() {
    let index = index_of("void() t = { local float a = 2, b; };\n");
    let tree = body(&index, "t").tree();
    let local = node(tree, tree.statements()[0]);
    assert_eq!(local.kind, Kind::Stmt(Stmt::Local));
    assert_eq!(
        kinds(tree, local),
        [Kind::Local(Init::Value), Kind::Local(Init::Absent)]
    );
    let declared: Vec<_> = local
        .children
        .iter()
        .map(|&id| node(tree, id).typed.clone())
        .map(|typed| (typed.def.is_some(), typed.ty))
        .collect();
    assert_eq!(declared, [(true, Some(FLOAT)), (true, Some(FLOAT))]);
}

// spec QC-6.2: a vanilla string literal's node holds the bytes the lexer reads, escapes read.
#[test]
fn a_vanilla_string_literal_is_its_bytes() {
    let index = index_of("string s;\nvoid() t = { s = \"a\\nb\"; };\n");
    let tree = body(&index, "t").tree();
    let assign = node(tree, node(tree, tree.statements()[0]).children[0]);
    let literal = node(tree, assign.children[1]);
    assert_eq!(literal.typed.string.as_deref(), Some(&b"a\nb"[..]));
    assert_eq!(literal.typed.constant, None);
}

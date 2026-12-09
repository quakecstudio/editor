// SPDX-License-Identifier: GPL-3.0-or-later

//! GMQCC's operators and their priorities (`docs/spec/dialect-gmqcc.md`, GMQ-24).

use super::sexpr;
use crate::ast;
use crate::{Code, Dialect, parse_with};

/// The expression statement `stmt`, parsed in a body under `dialect`, as an s-expression.
fn expr_in(dialect: Dialect, stmt: &str) -> String {
    let source = format!("float a, b, c;\nvoid() f = {{\n\t{stmt}\n}};\n");
    let parsed = parse_with(source.as_bytes(), dialect);
    assert_eq!(
        parsed.errors().map(|d| d.code).collect::<Vec<Code>>(),
        Vec::<Code>::new(),
        "{source}"
    );
    let file = parsed.tree().unwrap();
    let body = file
        .declarations()
        .filter_map(|d| d.declarators().next())
        .find_map(|d| d.initializer());
    let Some(ast::Initializer::Body(body)) = body else {
        panic!("f has no body");
    };
    match body.block().unwrap().statements().next().unwrap() {
        ast::Stmt::Expr(expr) => sexpr(&expr.expr().unwrap()),
        other => panic!("not an expression statement: {other:?}"),
    }
}

fn gmq(stmt: &str) -> String {
    expr_in(Dialect::Gmqcc, stmt)
}

// spec GMQ-24.1: under GMQCC the bitwise operators bind more loosely than the comparisons, as in
// C, where FTEQCC's QuakeC priorities put them with `*`
#[test]
fn bitwise_operators_bind_more_loosely_than_comparisons() {
    assert_eq!(gmq("a & b == c;"), "(& a (== b c))");
    assert_eq!(gmq("a | b ^ c & a;"), "(| a (^ b (& c a)))");
    assert_eq!(gmq("a & b * c;"), "(& a (* b c))");
    assert_eq!(expr_in(Dialect::Fteqcc, "a & b == c;"), "(== (& a b) c)");
}

// spec GMQ-24.1: `<=>` is a relational operator, tighter than `==`
#[test]
fn spaceship_is_relational() {
    assert_eq!(gmq("a == b <=> c;"), "(== a (<=> b c))");
    assert_eq!(gmq("a <=> b < c;"), "(< (<=> a b) c)");
}

// spec GMQ-24.2: `**` is one token, the power operator, with no warning
#[test]
fn star_star_is_the_power_operator() {
    assert_eq!(gmq("a = b ** c;"), "(= a (** b c))");
    let source = "float a, b;\nvoid() f = { a = a ** b; };\n";
    let parsed = parse_with(source.as_bytes(), Dialect::Gmqcc);
    assert!(
        parsed.diagnostics().is_empty(),
        "{:?}",
        parsed.diagnostics()
    );
}

// spec GMQ-24.3: `**` is right-associative and as tight as a prefix operator, so `-a ** b` is
// `-(a ** b)`; `*` stays left-associative and looser than the prefix operators
#[test]
fn power_is_right_associative_and_takes_a_prefix_operand() {
    assert_eq!(gmq("a ** b ** c;"), "(** a (** b c))");
    assert_eq!(gmq("-a ** b;"), "(unary Some(Neg) (** a b))");
    assert_eq!(gmq("!a ** b;"), "(! (** a b))");
    assert_eq!(gmq("-a * b;"), "(* (unary Some(Neg) a) b)");
    assert_eq!(gmq("a * b ** c;"), "(* a (** b c))");
    assert_eq!(gmq("a - b - c;"), "(- (- a b) c)");
}

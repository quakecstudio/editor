// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-23 Operators as FTEQCC types them: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-23.

use qc_diag::{Code, Span};
use qc_progs::Op;

use crate::tests;
use crate::tests::fixtures::operators::one_pair;
use crate::tests::fixtures::tree::{PROGRAM, kinds, node, typed_body};
use crate::tests::recorded::{PreludeCase, Table, table};
use crate::tests::{FLOAT, diags, fte_index_of};
use crate::tree::{BinaryOp, Builder, Context, Expr, IfTest, Kind, Outcome, Stmt, Typed};
use crate::{DefId, SimpleType, Type};

// spec FTEF-23.7: a comparison's value is a `__bfloat`, `_Bool` an `int`
// spec FTEF-19.55: a float or an integer cast to a vector is multiplied by `'1 1 1'`
// spec FTEF-26.11: a logical not of a constant folds before any emulation
#[test]
fn truth_values_and_vector_casts() {
    let messages = |pragma: &str, statement: &str| -> Vec<String> {
        diags(&format!(
            "{pragma}\n_Bool b; string s; vector v; float f; int i; float arr[1]; float x; \
             entity world;\nvoid() g = {{ {statement} }};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    let fte = "#pragma target fte";
    assert_eq!(
        messages(fte, "s = (f == 1);"),
        ["Cannot cast from __bfloat to string"]
    );
    assert_eq!(
        messages(fte, "s = b;"),
        ["Implicit cast from __int32 to string"]
    );
    assert_eq!(
        messages("", "v = i;"),
        [
            "Implicit cast from __int32 to vector",
            "itof emulation: denormals are unsafe i"
        ]
    );
    assert_eq!(
        messages("", "local vector lv = i;"),
        [
            "Implicit cast from __int32 to vector",
            "itof emulation: denormals are unsafe i"
        ]
    );
    assert_eq!(messages("", "if (!1i) f = 1;"), Vec::<String>::new());
    for (statement, index) in [
        ("x = arr[(!0i) + 3i];", 4),
        ("x = arr[(!'0 1 0') + 3];", 3),
        ("x = arr[(!0.0) + 3];", 4),
    ] {
        let found = messages(fte, statement);
        let bounds = format!("(constant) array index out of bounds (0 <= {index} < 1)");
        assert!(found.contains(&bounds), "{statement}: {found:?}");
    }
}

// spec FTEF-23.8: booleans are one type, cast to by their logical truth
#[test]
fn casts_to_booleans_take_the_logical_truth() {
    let messages = |source: &str| -> Vec<String> {
        diags(&format!("{source}\n"))
            .into_iter()
            .map(|(_, message)| message)
            .collect()
    };
    let ftoi = "ftoi emulation: denormals are unsafe";
    assert!(messages("__bint b; __bfloat b;").is_empty());
    assert_eq!(
        messages("_Bool b; int b;"),
        ["Type mismatch on redeclaration of b. __int32, should be __bint"]
    );
    assert_eq!(
        messages("int b; _Bool b;"),
        ["Type mismatch on redeclaration of b. __bint, should be __int32"]
    );
    assert!(messages("void() g = { local __bint c = 1.5; };").is_empty());
    assert_eq!(
        messages("float f; void() g = { local _Bool c = f; };"),
        [ftoi]
    );
    assert_eq!(
        messages("string s; void() g = { local __bint c; c = s; };"),
        [ftoi, ftoi]
    );
    assert_eq!(
        messages("float f; void() g = { local _Bool c; c = (_Bool)f; };"),
        [ftoi, ftoi, ftoi]
    );
    assert!(messages("float f; void() g = { local __bfloat c; c = f; };").is_empty());
}

// spec FTEF-23.10: a value made a boolean is always its truth, a boolean's too
// spec FTEF-26.12: a function's definition is emitted and emulated as a variable is
#[test]
fn a_boolean_is_always_a_truth() {
    let found = |statement: &str| -> usize {
        diags(&format!(
            "_Bool b; int i; void() fn = {{}}; entity e1; vector v; __int64 l; __uint64 ul; \
             __double d; string s;\nvoid() g = {{ {statement} }};\n"
        ))
        .iter()
        .filter(|(_, m)| m.as_str() == "ftoi emulation: denormals are unsafe")
        .count()
    };
    assert_eq!(found("b = b;"), 2);
    assert_eq!(found("b = i;"), 2);
    assert_eq!(found("b = (_Bool)i;"), 3);
    assert_eq!(found("b = (_Bool)fn;"), 3);
    // Each basic type's comparison with zero, emulated or refused on the id target.
    for three in [
        "b = (_Bool)e1;",
        "b = (_Bool)v;",
        "b = (_Bool)l;",
        "b = (_Bool)s;",
    ] {
        assert_eq!(found(three), 3, "{three}");
    }
    assert_eq!(found("b = (_Bool)ul;"), 2);
    assert_eq!(found("b = (_Bool)d;"), 2);
}

// spec FTEF-23.11: under `lax` a `void` made a boolean warns "cast to boolean" and is `OP_NE_F`
#[test]
fn a_lax_void_made_a_boolean() {
    let found: Vec<String> = diags(
        "#pragma flag enable lax\n_Bool bb; void() vf = {};\nvoid() g = { bb = (_Bool)vf(); };\n",
    )
    .into_iter()
    .map(|(_, m)| m)
    .collect();
    assert_eq!(found.first().map(String::as_str), Some("cast to boolean"));
    assert_eq!(found.len(), 4, "{found:?}");
}

// spec FTEF-23.9: an operand converted to the opcode's type is of that type, so a null constant
// compared with a string, entity or field is no type mismatch; FreeCS compares its strings and
// entities with `__NULL__` so, over a thousand times
#[test]
fn null_constants_compare_with_any_type() {
    let found = |statement: &str| -> Vec<String> {
        diags(&format!(
            "#pragma target fte\nstring s; entity e; float x; .float fl;\nvoid() f = {{ {statement} }};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    for quiet in [
        "if (s == __NULL__) x = 1;",
        "if (s != __NULL__) x = 1;",
        "if (e == __NULL__) x = 1;",
        "if (e == 0i) x = 1;",
        "if (s == 0) x = 1;",
        "if (fl == 0) x = 1;",
        "if (x == 1i) x = 1;",
    ] {
        assert!(found(quiet).is_empty(), "{quiet}: {:?}", found(quiet));
    }
}

/// A function body around `statements`, with locals of each basic type.
fn operator_body(statements: &str) -> String {
    format!(
        "void() f = {{ local float a; local vector v; local string s; local entity e; \
         local int i; {statements} }};\n"
    )
}

// spec FTEF-23.4: operands an opcode of the spelling takes are no error, with the conversions
// FTEQCC makes
#[test]
fn operands_an_opcode_takes() {
    for statement in [
        "a = a + a;",
        "v = v + v;",
        "a = v * v;",
        "v = a * v;",
        "a = a && s;",
    ] {
        assert_eq!(diags(&operator_body(statement)), [], "{statement}");
    }
    // The integer and string opcodes are the FTE target's (FTEF-12).
    for statement in ["i = i + i;", "a = a + i;", "s = s + a;"] {
        let fte = format!("#pragma target fte\n{}", operator_body(statement));
        assert_eq!(diags(&fte), [], "{statement}");
    }
}

// spec FTEF-23.4: E0302 "type mismatch for OP (A and B)" when no opcode of the spelling takes
// the operands, and the first is used, its cast of the operands then refused
// spec QCD-4.2: under FTEQCC the mismatch names the operands' types
// spec FTEF-23.6: a refused cast ends the statement's checks, and the next statement is checked
#[test]
fn operands_no_opcode_takes() {
    assert_eq!(
        diags(&operator_body("a = s * a;")),
        [
            one_pair(Code::E0302, "type mismatch for * (string and float)"),
            one_pair(Code::E0213, "Cannot cast from string to float"),
        ]
    );
    assert_eq!(
        diags(&operator_body("a = e + s;")),
        [
            one_pair(Code::E0302, "type mismatch for + (entity and string)"),
            one_pair(Code::E0213, "Cannot cast from entity to float"),
        ]
    );
    assert_eq!(diags(&operator_body("a = e + s; a = s * a;")).len(), 4);
}

// spec FTEF-23.1: the row used after a mismatch is the spelling's first in table order, as
// glibc's qsort leaves it: EQ_F and NE_F for == and !=, LT_F for <, not macOS's EQ_FLD or NE_D
#[test]
fn a_mismatch_uses_the_first_row_in_table_order() {
    for operator in ["==", "!=", "<"] {
        assert_eq!(
            diags(&operator_body(&format!("a = a {operator} s;"))),
            [
                one_pair(
                    Code::E0302,
                    &format!("type mismatch for {operator} (float and string)")
                ),
                one_pair(Code::E0213, "Cannot cast from string to float"),
            ]
        );
    }
}

// spec FTEF-23.5: a conversion costing 100 or more warns, the left operand's first, and the
// cast that follows is made or refused as an initialiser's
// spec QCD-7.74: W0232 "Implicit conversion from A to B"
#[test]
fn costly_conversions_warn() {
    assert_eq!(
        diags(&operator_body("a = v < v;")),
        [
            one_pair(Code::W0232, "Implicit conversion from vector to float"),
            one_pair(Code::E0213, "Cannot cast from vector to float"),
        ]
    );
}

// spec FTEF-23.4: with `lax` on the mismatch is the warning W0231, and the cast a lax one
// spec QCD-7.73: W0231 "type mismatch for OP (A and B)" under `lax`
#[test]
fn lax_makes_the_mismatch_a_warning() {
    let source = format!("#pragma flag enable lax\n{}", operator_body("a = s * a;"));
    assert_eq!(
        diags(&source),
        [
            one_pair(Code::W0231, "type mismatch for * (string and float)"),
            one_pair(Code::W0229, "Implicit lax cast from string to float"),
        ]
    );
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_1_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&OPERATORS.rows()[0..250]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_2_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&OPERATORS.rows()[250..500]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_3_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&OPERATORS.rows()[500..750]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_4_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&OPERATORS.rows()[750..1000]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_5_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&OPERATORS.rows()[1000..1250]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_6_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&OPERATORS.rows()[1250..1500]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_7_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&OPERATORS.rows()[1500..1750]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_8_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&OPERATORS.rows()[1750..2000]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_9_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&OPERATORS.rows()[2000..2250]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_10_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&OPERATORS.rows()[2250..2500]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_11_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&OPERATORS.rows()[2500..2750]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_12_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&OPERATORS.rows()[2750..3000]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_13_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&OPERATORS.rows()[3000..3250]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_14_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&OPERATORS.rows()[3250..3500]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_15_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&OPERATORS.rows()[3500..3750]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_16_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&OPERATORS.rows()[3750..4000]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_17_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&OPERATORS.rows()[4000..]);
}

/// Compound assignments and binary operators between every pair of basic types, on the
/// standard and FTE targets: the pinned FTEQCC's diagnostics for each.
const OPERATORS: Table = table!("operators.jsonl");

// spec FTEF-23.4: each operator is a node with the opcode `QCC_PR_ChooseOpcode` took.
#[test]
fn an_fteqcc_body_is_its_statements_and_their_expressions() {
    let index = fte_index_of(PROGRAM);
    let t = typed_body(&index, "t");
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

// spec FTEF-23.6: a fatal error stops the check of its statement, so what it ended has no type.
#[test]
fn an_expression_a_fatal_error_ended_has_no_type() {
    // A call of a float is the fatal error "not a function" (FTEF-23.6): the call and the
    // assignment it is in end with no type, while what was read before it keeps its own.
    let index = fte_index_of("float g, h;\nvoid() t = { g = h(1); };\n");
    let tree = typed_body(&index, "t").tree();
    let assign = node(tree, node(tree, tree.statements()[0]).children[0]);
    assert_eq!(assign.kind, Kind::Expr(Expr::Assign(BinaryOp::Assign)));
    assert_eq!(assign.typed.ty, None);
    let call = node(tree, assign.children[1]);
    assert_eq!((call.kind, &call.typed.ty), (Kind::Expr(Expr::Call), &None));
    let target = node(tree, assign.children[0]);
    assert_eq!(target.typed.ty, Some(Type::Simple(SimpleType::Float)));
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

// spec FTEF-23.4: the typed tree keeps the opcode `QCC_PR_ChooseOpcode` picks for each binary
// operator, on the operator's node, the row FTEQCC chose even when the target emulates it
#[test]
fn a_checked_body_keeps_its_operators_opcodes() {
    use qc_progs::Op;
    let source = "float a; vector v; void() g = { a = a + 1; v = v * a; v = v / a; a = a < 2; };";
    let index = tests::fte_index_of(source);
    let g = index
        .defs
        .iter()
        .position(|d| d.name == "g")
        .map(DefId::new)
        .unwrap();
    let tree = index.bodies[&g].tree();
    let at = |text: &str| {
        let start = source.find(text).unwrap();
        let span = Span::new(start, start + text.len());
        let mut open: Vec<_> = tree.statements().to_vec();
        while let Some(node) = open.pop().and_then(|id| tree.node(id)) {
            if node.span == span {
                return node.typed.opcode;
            }
            open.extend(node.children.iter().copied());
        }
        None
    };
    assert_eq!(at("a + 1"), Some(Op::AddF), "ADD_F");
    assert_eq!(at("v * a"), Some(Op::MulVf), "MUL_VF");
    assert_eq!(
        at("v / a"),
        Some(Op::DivVf),
        "DIV_VF, emulated on the id target"
    );
    assert_eq!(at("a < 2"), Some(Op::LtF), "LT_F");
    assert_eq!(
        at("a = a + 1"),
        Some(Op::StoreF),
        "an assignment keeps the store of its target's type"
    );
}

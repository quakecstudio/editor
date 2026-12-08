// SPDX-License-Identifier: GPL-3.0-or-later

//! QC-13 Function definitions: the tests that pin `docs/spec/language.md`, section QC-13.

use qc_diag::Code;

use crate::symbol::DefKind;
use crate::tests::fixtures::definitions::vanilla_codes;
use crate::tests::fixtures::resolution::unknown_values;
use crate::tests::fixtures::tree::{def, kinds, node, typed_body, value};
use crate::tests::{FLOAT, fte_index_of, index_of, module_index_of};
use crate::tree::{ConstType, Expr, Kind, Stmt};
use crate::ty::Type;

// spec QC-13.5: a parameter whose global lies below the one before it is "bad parm order";
// a vector and its `_x` component share their word
// spec QCD-5.4: the error is E0404 "bad parm order", at the parameter
#[test]
fn parameters_below_the_one_before_are_bad_parm_order() {
    for source in [
        "float b;\nfloat a;\nvoid(float a, float b) g = {};\n",
        "float a;\nvoid(float b, float a) g = {};\n",
        "float a;\nvoid(vector b, float a) g = {};\n",
        "vector v;\nvoid(float v_y, float v_x) g = {};\n",
    ] {
        let found = vanilla_codes(source);
        assert!(found.contains(&Code::E0404), "{source:?}: {found:?}");
    }
    for source in [
        "float a;\nfloat b;\nvoid(float a, float b) g = {};\n",
        "void(float a, float a) g = {};\n",
        "vector v;\nvoid(float v_x, vector v) g = {};\n",
        "vector v;\nvoid(vector v, float v_x) g = {};\n",
        "vector v;\nvoid(float v_x, float v_y) g = {};\n",
    ] {
        let found = vanilla_codes(source);
        assert!(!found.contains(&Code::E0404), "{source:?}: {found:?}");
    }
    let index = index_of("float b;\nfloat a;\nvoid(float a, float b) g = {};\n");
    let bad = index
        .diagnostics
        .iter()
        .find(|d| d.diagnostic.code == Code::E0404)
        .unwrap();
    assert_eq!(bad.diagnostic.message, "bad parm order");
    assert_eq!(
        bad.diagnostic.span.start,
        "float b;\nfloat a;\nvoid(float a, float ".len()
    );
}

// spec QC-13.5: a vector parameter whose global lies below the one before is bad parm order
#[test]
fn a_vector_parameter_below_the_one_before() {
    assert!(
        vanilla_codes("vector a;\nfloat b;\nvoid(float b, vector a) g = {};\n")
            .contains(&Code::E0404)
    );
}

// spec QC-13.6, QC-12.6: a state header declares the next-think name on the spot as a global
// void() if new.
#[test]
fn next_think_name_is_declared_void_function() {
    let source = "$frame s1\nvoid() th1 = [$s1, th2] { };\nvoid() th2 = {};";
    let index = module_index_of(&[source]);
    let th2 = index.defs.iter().find(|d| d.name == "th2").unwrap();
    assert_eq!(th2.kind, DefKind::Function);
    assert_eq!(th2.owner, None);
    assert_eq!(th2.ty, Type::void_function());
    assert_eq!(th2.location.span.start, source.find("th2").unwrap());
    // th2 is defined by its own body, so no "not defined" error.
    assert!(
        index
            .diagnostics
            .iter()
            .all(|d| d.diagnostic.code != Code::E0211)
    );
}

// spec QC-13.6, QC-11.8: a next-think name never defined is reported as undefined.
#[test]
fn undefined_next_think_is_reported() {
    let index = index_of("$frame s1\nvoid() th1 = [$s1, th3] { };");
    assert!(
        index
            .diagnostics
            .iter()
            .any(|d| d.diagnostic.code == Code::E0211)
    );
}

// spec QC-13.6, QCD-3.5: a next-think name that exists with another type is a type
// mismatch.
#[test]
fn next_think_type_mismatch_is_e0205() {
    let index = index_of("float th3;\n$frame s1\nvoid() th1 = [$s1, th3] { };");
    assert!(
        index
            .diagnostics
            .iter()
            .any(|d| d.diagnostic.code == Code::E0205)
    );
}

// spec QC-13.11: a parameter of function type writes its parameters' names over the body's
#[test]
fn a_function_parameter_renames_the_body_parameters() {
    assert_eq!(
        unknown_values("float r;\nvoid(float b, void(float q) cb) f = { r = b; r = q; cb(r); };\n"),
        ["Unknown value \"b\""]
    );
}

// spec QC-13.6: `[frame, next]` is the body's first statement, of its frame and its think.
#[test]
fn a_state_header_is_the_first_statement() {
    let source = "void() th;\nvoid() t = [1, th] { };\n";
    for index in [index_of(source), fte_index_of(source)] {
        let tree = typed_body(&index, "t").tree();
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

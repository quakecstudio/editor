// SPDX-License-Identifier: GPL-3.0-or-later

//! QC-10 Types: the tests that pin `docs/spec/language.md`, section QC-10.

use std::path::PathBuf;
use std::rc::Rc;

use qc_diag::Code;
use qc_preproc::CommandLine;
use qc_syntax::{Dialect, QC_MAX_NESTING};

use crate::db::Db;
use crate::expand::ModuleInput;
use crate::symbol::{DefId, FileId};
use crate::tests;
use crate::tests::{FILE, d, index_of};
use crate::ty::{
    FROM_AST_CALLS, FunctionType, ParamLabels, SimpleType, Type, TypeContext, VarargCount,
    VarargFloats,
};

// spec QC-10.10: function types compare structurally with parameter names excluded, also
// when a parameter is itself a function, so a prototype and a body naming them differently
// declare one function
#[test]
fn reviewer_nested_function_types_compare_without_names() {
    let source = "void(void(float x) cb, .float fl) run;\n\
                  void(void(float y) other, .float g) run = { };";
    let index = index_of(source);
    assert!(index.diagnostics.is_empty(), "{:?}", index.diagnostics);
    let run: Vec<_> = index.defs.iter().filter(|d| d.name == "run").collect();
    assert_eq!(run.len(), 1);
    let Type::Function(func) = &run[0].ty else {
        panic!("run is not a function: {:?}", run[0].ty);
    };
    assert!(matches!(&func.params[0], Type::Function(inner)
        if inner.params == [Type::Simple(SimpleType::Float)]));
    assert_eq!(
        func.params[1],
        Type::Field(Rc::new(Type::Simple(SimpleType::Float)))
    );
}

/// `void(void(...void(float p0) p1...) p{depth-1}) run`, the innermost parameter typed `inner`
/// and every parameter named with `prefix`.
fn nested_prototype(depth: usize, prefix: &str, inner: &str) -> String {
    let mut ty = format!("void({inner} {prefix}0)");
    for level in 1..depth {
        ty = format!("void({ty} {prefix}{level})");
    }
    format!("{ty} run")
}

// spec QC-10.10: function types nested 200 deep compare by their parameter types at every
// level, names excluded: a prototype and a body naming every parameter differently are one
// function, and a body whose innermost parameter has another type is a mismatch
#[test]
fn reviewer_deeply_nested_function_types_compare_at_every_level() {
    let depth = 200;
    let same = format!(
        "{};\n{} = {{ }};",
        nested_prototype(depth, "a", "float"),
        nested_prototype(depth, "b", "float")
    );
    let index = index_of(&same);
    assert!(index.diagnostics.is_empty(), "{:?}", index.diagnostics);
    assert_eq!(index.defs.iter().filter(|d| d.name == "run").count(), 1);
    let other = format!(
        "{};\n{} = {{ }};",
        nested_prototype(depth, "a", "float"),
        nested_prototype(depth, "b", "vector")
    );
    assert!(!index_of(&other).diagnostics.is_empty());
}

/// Lowers the type of the first file-level declaration in `source`.
fn first_decl_type(source: &str) -> Type {
    let parse = qc_syntax::parse(source.as_bytes());
    let tree = parse.tree().expect("a tree");
    let decl = tree.declarations().next().expect("a declaration");
    let ty = decl.ty().expect("a type");
    Type::from_ast(&ty, &|_| TypeContext::default())
}

// spec QC-10.1: the five simple types; a vector is three floats, the rest one word.
#[test]
fn simple_types_lower() {
    assert_eq!(first_decl_type("float a;"), Type::Simple(SimpleType::Float));
    assert_eq!(
        first_decl_type("vector a;"),
        Type::Simple(SimpleType::Vector)
    );
    assert_eq!(
        first_decl_type("string a;"),
        Type::Simple(SimpleType::String)
    );
    assert_eq!(
        first_decl_type("entity a;"),
        Type::Simple(SimpleType::Entity)
    );
    assert_eq!(first_decl_type("void a;"), Type::Simple(SimpleType::Void));
}

// spec QC-10.1: a vector occupies three words, every other type one.
#[test]
fn word_sizes() {
    assert_eq!(Type::Simple(SimpleType::Vector).word_size(), 3);
    assert_eq!(Type::Simple(SimpleType::Float).word_size(), 1);
    assert_eq!(Type::Simple(SimpleType::String).word_size(), 1);
    assert_eq!(Type::Unknown.word_size(), 1);
}

// spec QC-10.7: a variable of type void may be declared and occupies one word.
#[test]
fn void_variable_has_one_word() {
    assert_eq!(first_decl_type("void x;").word_size(), 1);
}

// spec QC-10.2: `.T` is a field type, and field types nest (`..float`).
#[test]
fn field_types_nest() {
    assert_eq!(
        first_decl_type(".float f;"),
        Type::Field(Rc::new(Type::Simple(SimpleType::Float)))
    );
    assert_eq!(
        first_decl_type("..float ff;"),
        Type::Field(Rc::new(Type::Field(Rc::new(Type::Simple(
            SimpleType::Float
        )))))
    );
}

// spec QC-10.3: a function type has a return type and parameter types; names are not part
// of the type.
#[test]
fn function_type_lowers() {
    let ty = first_decl_type("void(float p, vector q) f;");
    assert_eq!(
        ty,
        Type::Function(Rc::new(FunctionType {
            ret: Type::Simple(SimpleType::Void),
            params: vec![
                Type::Simple(SimpleType::Float),
                Type::Simple(SimpleType::Vector),
            ],
            variadic: false,
            labels: ParamLabels::default(),
            varargs: VarargFloats::Floats,
            count: VarargCount::Uncounted,
        }))
    );
}

// spec QC-10.10: two function types are equal when return type, parameter count and
// parameter types match; parameter names do not matter.
#[test]
fn function_types_equal_ignoring_param_names() {
    let a = first_decl_type("void(float p) f;");
    let b = first_decl_type("void(float q) g;");
    assert_eq!(a, b);
}

// spec QC-10.10: a different parameter type makes a different type.
#[test]
fn function_types_differ_by_param_type() {
    let a = first_decl_type("void(float p) f;");
    let b = first_decl_type("void(entity p) g;");
    assert_ne!(a, b);
}

// spec QC-10.4: `(...)` is a variadic function type.
#[test]
fn variadic_function_type() {
    let ty = first_decl_type("void(...) f;");
    match ty {
        Type::Function(fty) => {
            assert!(fty.variadic);
            assert!(fty.params.is_empty());
        }
        _ => panic!("expected a function type"),
    }
}

// spec QC-10.3: a parameter type may itself be a field type.
#[test]
fn parameter_may_be_field_type() {
    let ty = first_decl_type("void(.float p) f;");
    match ty {
        Type::Function(fty) => {
            assert_eq!(
                fty.params,
                vec![Type::Field(Rc::new(Type::Simple(SimpleType::Float)))]
            );
        }
        _ => panic!("expected a function type"),
    }
}

// spec QC-10.1: the keyword spelling round-trips through SimpleType::as_str.
#[test]
fn simple_type_spelling() {
    assert_eq!(SimpleType::Float.as_str(), "float");
    assert_eq!(SimpleType::Vector.as_str(), "vector");
    assert_eq!(SimpleType::Entity.as_str(), "entity");
}

/// The `Type::from_ast` calls that resolving the one-file module `source` in `dialect` takes.
fn from_ast_calls(source: &str, dialect: Dialect) -> usize {
    let mut db = Db::new();
    db.set_dialect(dialect);
    db.set_file_text(FileId::new(0), source.as_bytes().to_vec());
    FROM_AST_CALLS.with(|calls| calls.set(0));
    let _index = db.module_index(&[FileId::new(0)]);
    FROM_AST_CALLS.with(std::cell::Cell::get)
}

/// `void(void(...void f;`: `depth` unclosed `void(`, as a line being typed.
fn unclosed(depth: usize) -> String {
    format!("{}void f;\n", "void(".repeat(depth))
}

/// `void(void(void() a1) a2) f;`: a function type whose parameter is a function type, `depth`
/// levels deep.
fn nested(depth: usize) -> String {
    let mut ty = "void()".to_owned();
    for level in 1..depth {
        ty = format!("void({ty} a{level})");
    }
    format!("{ty} f;\n")
}

// spec QC-10.3: a function type's parameter types are lowered once each, so resolving a
// function type nested QC_MAX_NESTING deep, written whole or left unclosed, takes work linear
// in the depth: at most four calls a level, and doubling the depth at most doubles the calls,
// with a few to spare. The depths double from 8, so lowering that is not linear fails at a
// small depth rather than running for long.
#[test]
fn nested_function_types_lower_in_linear_time() {
    for dialect in [Dialect::Vanilla, Dialect::Fteqcc] {
        for shape in [unclosed, nested] {
            let mut depth = 8;
            let mut previous: Option<usize> = None;
            while depth <= QC_MAX_NESTING {
                let calls = from_ast_calls(&shape(depth), dialect);
                assert!(
                    (depth..=4 * depth).contains(&calls),
                    "{dialect:?}: {calls} calls at depth {depth}"
                );
                if let Some(previous) = previous {
                    assert!(calls <= 2 * previous + 8, "{dialect:?}: {calls} at {depth}");
                }
                previous = Some(calls);
                depth *= 2;
            }
        }
    }
}

// The checker says whether its tree records the whole body: not one with braces whose parts
// are designated and positional both, which it does not lay out
#[test]
fn a_typed_body_says_whether_its_tree_is_complete() {
    let body = |source: &str| {
        let index = tests::fte_index_of(source);
        let t = index
            .defs
            .iter()
            .position(|d| d.name == "t")
            .map(DefId::new)
            .unwrap();
        index.bodies[&t].omitted()
    };
    assert_eq!(body("float k; void() t = { k = random(); };"), None);
    assert_eq!(body("void() t = { local float(float x) g = #1; };"), None);
    assert_eq!(body("void() t = { local void() f = { }; };"), None);
    assert_eq!(body("void() t = { float a[2] = { 1, 2 }; };"), None);
    assert_eq!(body("void() t = { const float a[2] = { 1, 2 }; };"), None);
    assert_eq!(body("void() t = { vector v = { 1, 2, 3 }; };"), None);
    assert_eq!(
        body("struct P { float a; float b; };\nvoid() t = { struct P p = { .a = 1, 2 }; };"),
        Some(crate::Omission::Braces)
    );
}

// spec QC-10.10: a variadic function type is never the same as another, so redeclaring a
// variadic function is a mismatch and such an argument matches no parameter
#[test]
fn variadic_types_are_never_the_same() {
    let analyze = |source: &str| -> Vec<(Code, String)> {
        let mut db = Db::new();
        db.set_dialect(Dialect::Vanilla);
        db.set_file(FILE, PathBuf::from("t.qc"), source.as_bytes().to_vec());
        db.analyze_module(&ModuleInput {
            compiled: vec![FILE],
            command_line: CommandLine::new::<&str>(&[]),
            ..ModuleInput::default()
        })
        .diagnostics()
        .map(|d| (d.diagnostic.code, d.diagnostic.message.clone()))
        .filter(|(code, _)| *code != Code::E0211)
        .collect()
    };
    assert_eq!(
        analyze("float(...) va;\nfloat(...) va;\n"),
        [d(Code::E0205, "Type mismatch on redeclaration of va")]
    );
    assert_eq!(
        analyze("void(void(...) f) vh;\nvoid(void(...) f) vh;\n"),
        [d(Code::E0205, "Type mismatch on redeclaration of vh")]
    );
    assert_eq!(analyze("void() vc;\nvoid() vc = {};\n"), []);
    assert_eq!(
        analyze("void(...) va = {};\nvoid(void(...) f) h = {};\nvoid() g = { h(va); };\n"),
        [d(Code::E0306, "type mismatch on parm 0")]
    );
}

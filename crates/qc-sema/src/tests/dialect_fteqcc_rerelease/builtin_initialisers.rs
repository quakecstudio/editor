// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-23 Builtin initialisers, read end to end: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-23.

use std::path::PathBuf;

use qc_diag::Code;
use qc_syntax::Dialect;

use crate::db::Db;
use crate::expand::ModuleInput;
use crate::symbol::FileId;
use crate::tests::fixtures::dialect_builtins::{fte_analysis_errors, fte_errors};
use crate::tests::fixtures::reviewer::fte_module_errors;

// spec FTE-23.16: a number a macro gives a function after `#` is FTEQCC's "Cannot cast"
#[test]
fn a_macro_number_for_a_function_cannot_be_cast() {
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    db.set_file(
        FileId::new(0),
        PathBuf::from("t.qc"),
        b"#define N 5\nvoid() f = #N;\n".to_vec(),
    );
    let analysis = db.analyze_module(&ModuleInput {
        compiled: vec![FileId::new(0)],
        ..ModuleInput::default()
    });
    let found: Vec<String> = analysis
        .diagnostics()
        .map(|d| d.diagnostic.message.clone())
        .collect();
    // The function it would have been is left with no body.
    assert_eq!(
        found,
        ["Cannot cast from float to void()", "function f has no body"]
    );
}

// spec FTE-23.17: a second builtin initialiser is the same value only when it has the number
// and engine name of the first, the definition's own name standing in for none, so a
// different engine name is E0363 though the number is the same
#[test]
fn builtins_compare_by_number_and_engine_name() {
    for (first, second, redeclared) in [
        ("#0:ex_a", "#0:ex_b", true),
        ("#5:ex_a", "#5:ex_b", true),
        ("#5", "#5:ex_a", true),
        ("#5:ex_a", "#5", true),
        ("#0", "#0:ex_a", true),
        ("#5:ex_a", "#6:ex_a", true),
        ("#5:ex_a", ":ex_a", true),
        (":ex_a", ":ex_b", true),
        // FTE-23.6: names compare byte for byte and end at a NUL.
        ("#\"\\bab\"", "#\"\\bcd\"", true),
        ("#\"ab\\x00cd\"", ":ab", false),
        ("#5", "#5:f", false),
        ("#5:f", "#5", false),
        ("#0", ":f", false),
        ("#0", "#\"f\"", false),
        ("#-0", "#0i", false),
        ("#5", "#5.0", false),
        ("#5:ex_a", ":5:ex_a", false),
        (":ex_a", ":\"ex_a\"", false),
        ("#0:ex_a", ":ex_a", false),
        ("#\"ex_a\"", ":ex_a", false),
        (":\"ex_\" \"a\"", "#0:ex_a", false),
        ("#\"\"", "#0", false),
        ("#\"\":ex_a", ":ex_a", false),
    ] {
        let source = format!("void() f = {first};\nvoid() f = {second};\n");
        let expected = if redeclared {
            vec![Code::E0363]
        } else {
            vec![]
        };
        assert_eq!(fte_errors(&source), expected, "{source}");
    }
}

// spec FTE-23.17: FTEQCC reuses the builtin function it made first with a number and engine
// name, so after another definition bound by the same ones, initialising `f` again with its own
// is E0363; a function it made after `f`'s does not matter
#[test]
fn the_first_function_with_a_number_and_name_is_the_one_reused() {
    for (source, redeclared) in [
        (
            "void() g = #5:ex_a;\nvoid() f = #5:ex_a;\nvoid() f = #5:ex_a;\n",
            true,
        ),
        (
            "void() g = :ex_a;\nvoid() f = #0:ex_a;\nvoid() f = :ex_a;\n",
            true,
        ),
        ("void() g = #5:f;\nvoid() f = #5;\nvoid() f = #5;\n", true),
        (
            "void() f = #5:ex_a;\nvoid() g = #5:ex_a;\nvoid() f = #5:ex_a;\n",
            false,
        ),
        ("void() g = #5;\nvoid() f = #5;\nvoid() f = #5;\n", false),
        (
            "void() g = #5:ex_b;\nvoid() f = #5:ex_a;\nvoid() f = #5:ex_a;\n",
            false,
        ),
    ] {
        let expected = if redeclared {
            vec![Code::E0363]
        } else {
            vec![]
        };
        assert_eq!(fte_errors(source), expected, "{source}");
    }
}

// spec FTE-23.17: a redeclaration FTEQCC reuses no function for makes one, which a later
// redeclaration by the same number and name does not reuse either: each is E0363
#[test]
fn a_mismatched_redeclaration_makes_its_own_function() {
    let source = "void() f = #5;\nvoid() f = #6;\nvoid() g = #6:f;\nvoid() g = #6:f;\n";
    assert_eq!(fte_errors(source), [Code::E0363, Code::E0363]);
}

// spec FTE-23.10: read as the compiler reads it, a `#` before a macro is the macro's expansion,
// and before a name that is no macro E0209
// spec FTEF-19.31: a number a macro gives a function cannot be cast to it, and a string can
#[test]
fn a_hash_before_a_macro_reads_its_expansion() {
    assert_eq!(
        fte_analysis_errors("#define N 5\nvoid() f = #N;\n"),
        [Code::E0213, Code::E0211]
    );
    for source in [
        "#define N \"ex_a\"\nvoid() f = #N;\n",
        "#define N ex_a\nvoid() f = :N;\n",
        "#define M(x) x\nvoid() f = #M(\"ex_a\");\n",
    ] {
        assert_eq!(fte_analysis_errors(source), [], "{source:?}");
    }
    assert_eq!(fte_analysis_errors("void() f = #N;\n"), [Code::E0209]);
    assert_eq!(
        fte_analysis_errors("#define N 5\nvoid() f = # N;\n"),
        [Code::E0209]
    );
}

// spec FTE-23.17: FTEQCC reuses the first function made with a number and engine name across
// the whole program, so after `g = #5:ex_a` in the first file, `f` given `#5:ex_a` twice in the
// second is E0363 there, as the pinned FTEQCC reports "incompatible redeclaration" at b.qc:2
#[test]
fn reviewer_the_reused_builtin_function_is_found_across_files() {
    let first = "void() g = #5:ex_a;\n";
    let second = "void() f = #5:ex_a;\nvoid() f = #5:ex_a;\n";
    assert_eq!(
        fte_module_errors(&[first, second], false),
        [(1, qc_diag::Code::E0363)]
    );
    assert!(fte_module_errors(&[second], false).is_empty());
}

// spec FTE-23.17: a builtin's number and engine name are compared after macro expansion, as the
// pinned FTEQCC compiles each of these with no error; a macro that gives a different number
// is still E0363
#[test]
fn reviewer_builtins_compare_after_macro_expansion() {
    for (source, redeclared) in [
        (
            "#define EN ex_a\nvoid() f = #5:EN;\nvoid() f = #5:ex_a;\n",
            false,
        ),
        ("#define N 5\nvoid() f = :N;\nvoid() f = #5;\n", false),
        (
            "#define EN ex_a\nvoid() f = :EN;\nvoid() f = :ex_a;\n",
            false,
        ),
        ("#define f h\nvoid() f = #5;\nvoid() h = #5:h;\n", false),
        ("#define NEG -5\nvoid() f = #5;\nvoid() f = :NEG;\n", true),
    ] {
        let expected = if redeclared {
            vec![(0, qc_diag::Code::E0363)]
        } else {
            vec![]
        };
        assert_eq!(fte_module_errors(&[source], false), expected, "{source}");
    }
}

// spec FTE-23.17: the definitions of one declaration make their functions left to right, so
// after `f = #5:ex_a, g = #5:ex_a` initialising `g` again with `#5:ex_a` finds `f`'s function
// and is E0363, while a second `f` is not; the pinned FTEQCC agrees on both
#[test]
fn reviewer_one_declaration_makes_its_functions_in_order() {
    for (source, redeclared) in [
        (
            "void() f = #5:ex_a, g = #5:ex_a;\nvoid() g = #5:ex_a;\n",
            true,
        ),
        (
            "void() f = #5:ex_a, g = #5:ex_a;\nvoid() f = #5:ex_a;\n",
            false,
        ),
        (
            "void() f = #5:ex_a;\nvoid() f = #5:ex_a, g = #5:ex_a;\n",
            false,
        ),
        ("var void() f = #5;\nvar void() f = #5;\n", false),
        ("const void() f = #5;\nvoid() f = #5;\n", false),
    ] {
        let expected = if redeclared {
            vec![(0, qc_diag::Code::E0363)]
        } else {
            vec![]
        };
        assert_eq!(fte_module_errors(&[source], false), expected, "{source}");
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-15 Declarations: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-15.

use qc_diag::Code;
use qc_preproc::CommandLine;
use qc_syntax::Dialect;

use crate::symbol::DefKind;
use crate::tests::fixtures::dialect_builtins::fte_analysis_errors;
use crate::tests::fixtures::dialect_full::defs_named;
use crate::tests::fixtures::expansion::expansion_module;
use crate::tests::fixtures::type_declarations::declared_errors;
use crate::tests::{diags, errors, fte_index_of, messages};

// spec FTEF-15.10: a parameter's written struct, union or enum is its type
#[test]
fn a_parameter_writes_its_type() {
    let messages = |source: &str| -> Vec<String> {
        diags(&format!("#pragma target fte\n{source}\n"))
            .into_iter()
            .map(|(_, message)| message)
            .collect()
    };
    assert_eq!(
        messages("void(union { float a; vector v; } u) f = {}; float x; void() g = { x = f; };"),
        ["Cannot cast from void(union <union> u) to float"]
    );
    assert_eq!(
        messages("void(enum { EA } e) f = { local string s = e; };"),
        ["Cannot cast from float to string"]
    );
    assert_eq!(
        messages("void(struct S1 { float a; } s) f = { s.a = \"x\"; };"),
        ["Cannot cast from string to float"]
    );
}

// spec FTEF-15.7: a name of 254 bytes after `#number:` is taken and one of 255 is too long
#[test]
fn fteqcc_names_after_a_builtin_number_are_up_to_254_bytes() {
    let long = format!("void() f = #5:{};\n", "n".repeat(255));
    assert_eq!(fte_analysis_errors(&long), [Code::E0202]);
    let short = format!("void() f = #5:{};\n", "n".repeat(254));
    assert_eq!(fte_analysis_errors(&short), []);
}

// spec FTEF-15.5: `wrap`, `weak` and `accumulate` definitions may be given again, `extern` has
// its body elsewhere, and a `var` function is a variable.
#[test]
fn redefinable_external_and_variable_functions() {
    let index = fte_index_of(
        "void() a = { };\n__wrap void() a = { prior(); };\n\
         __weak void() w = { };\nvoid() w = { };\n\
         __accumulate void() c = { };\n__accumulate void() c = { };\n\
         extern void() e;\nvar void() v;\n\
         void() user = { e(); v(); };\n",
    );
    assert_eq!(errors(&index), Vec::<Code>::new(), "{:?}", messages(&index));
    let v = defs_named(&index, "v")[0];
    assert_eq!(index.defs[v.index()].kind, DefKind::Global);
    let twice = fte_index_of("void() a = { };\nvoid() a = { };\n");
    assert_eq!(errors(&twice), [Code::E0216, Code::E0363]);
    // FTEF-19.57: a body after a wrap is one more body for the function.
    let after_wrap =
        fte_index_of("void() a = { };\n__wrap void() a = { prior(); };\nvoid() a = { };\n");
    assert_eq!(errors(&after_wrap), [Code::E0216, Code::E0363]);
}

// spec FTEF-15.12: the name after `...`, `...count` or `string...count`, is the variadic
// arguments' count, a `float` local of the body; a `type ...` is no parameter
#[test]
fn the_name_after_an_ellipsis_is_the_argument_count() {
    let text = "void f(float a, ...count) { float n = count; };\n\
                void g(float a, string...cmdargc) { float n = cmdargc; string s = ...(0, string); };\n\
                void h() { g(1, \"x\", \"y\"); f(2); };\n";
    let (mut db, mut input) = expansion_module(&[("a.qc", text)], &["a.qc"], Dialect::Gmqcc);
    input.command_line = CommandLine::new(&["-std=gmqcc"]);
    let analysis = db.analyze_module(&input);
    let codes: Vec<_> = analysis.diagnostics().map(|d| d.diagnostic.code).collect();
    assert_eq!(codes, Vec::<Code>::new());
    let count = analysis
        .index
        .defs()
        .iter()
        .find(|d| d.name == "cmdargc")
        .unwrap();
    assert_eq!(count.kind, DefKind::Local);
}

// spec FTEF-15.3, FTEF-16.9: a pointer to a function as a parameter, and any type in a `for`
// initialiser
#[test]
fn a_function_pointer_parameter_and_a_for_initialiser_type() {
    for source in [
        "void(void() *a) h = #6;",
        "void(float(float) *a) h = #6;",
        "void() g = { for (accessor A : float i; ; ) { break; } };",
        "void() g = { for (enumflags E { A } i; ; ) { break; } };",
        "enum { A }(float) h = #6;",
        "void() g = { local float x = (class float)0; };",
    ] {
        assert_eq!(declared_errors(source, &[]), [], "{source}");
    }
}

// spec FTEF-15.5: a `var` of a function type named through a typedef holds a function and
// defines none
#[test]
fn a_var_of_a_typedef_function_type_needs_no_body() {
    assert_eq!(declared_errors("typedef void() fn; var fn x;", &[]), []);
}

// spec FTEF-15.9: with `qcfuncs` off `(name)` after a function type is a QC parameter list, which
// leaves the typedef no name
#[test]
fn a_parenthesised_name_needs_qcfuncs() {
    assert_eq!(
        declared_errors("typedef void() (fn); fn g;", &[]),
        [Code::E0211]
    );
    assert!(!declared_errors("#pragma flag disable qcfuncs\ntypedef void() (fn);", &[]).is_empty());
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! GMQ-33 Intrinsics: the tests that pin `docs/spec/dialect-gmqcc.md`, section GMQ-33.

use std::rc::Rc;

use qc_diag::Code;
use qc_preproc::CommandLine;
use qc_syntax::Dialect;

use crate::ModuleAnalysis;
use crate::intrinsic::{Intrinsic, Spelling};
use crate::tests::fixtures::expansion::expansion_module;

/// `text` as `a.qc` under `-std=gmqcc`, analysed, with the files the module was given.
fn analysis(text: &str) -> (Rc<ModuleAnalysis>, usize) {
    let (mut db, mut input) = expansion_module(&[("a.qc", text)], &["a.qc"], Dialect::Gmqcc);
    input.command_line = CommandLine::new(&["-std=gmqcc"]);
    (db.analyze_module(&input), input.compiled.len())
}

/// The diagnostics of `text`, each code and message.
fn diagnostics(text: &str) -> Vec<(Code, String)> {
    analysis(text)
        .0
        .diagnostics()
        .map(|d| (d.diagnostic.code, d.diagnostic.message.clone()))
        .collect()
}

// spec GMQ-33.1: a module that names an intrinsic is compiled with the files that make it, one
// before its files and one after; a module that names none is compiled as it is
#[test]
fn an_intrinsic_named_adds_its_files() {
    let (named, given) = analysis("float x;\nvoid f() { x = __builtin_exp(x); };\n");
    assert_eq!(named.compiled.len(), given + 2);
    assert_eq!(
        diagnostics("float x;\nvoid f() { x = __builtin_exp(x); };\n"),
        []
    );
    let (none, given) = analysis("float x;\nvoid f() { x = x * 2; };\n");
    assert_eq!(none.compiled.len(), given);
}

// spec GMQ-33.1: what an intrinsic's code calls is the program's builtin of that name first, so
// `pow` with a builtin `sqrt` and no `fabs` is made with the intrinsic `fabs`
#[test]
fn an_intrinsic_calls_the_program_s_builtins_first() {
    let text = "float sqrt(float x) = #13;\nfloat x;\nvoid f() { x = __builtin_pow(x, x); };\n";
    assert_eq!(diagnostics(text), []);
    let (analysis, given) = analysis(text);
    assert_eq!(analysis.compiled.len(), given + 2);
}

// spec GMQ-33.2: an intrinsic's alias, when no definition has the name, is the intrinsic with
// "using implicitly defined builtin"; its name is it with no warning, and a name no
// intrinsic has is unknown
// spec QCD-7.118: W0323 "using implicitly defined builtin `__builtin_NAME' for `NAME'"
#[test]
fn an_alias_names_the_intrinsic_with_a_warning() {
    let alias = diagnostics("float x;\nvoid f() { x = exp(x); x = logb(x); };\n");
    assert_eq!(
        alias,
        [
            (
                Code::W0323,
                "using implicitly defined builtin `__builtin_exp' for `exp'".to_owned()
            ),
            (
                Code::W0323,
                "using implicitly defined builtin `__builtin_logb' for `logb'".to_owned()
            ),
        ]
    );
    assert_eq!(
        diagnostics("float x;\nvoid f() { x = __builtin_exp(x); };\n"),
        []
    );
    let own = diagnostics("float exp(float y) = #99;\nfloat x;\nvoid f() { x = exp(x); };\n");
    assert_eq!(own, []);
    let unknown = diagnostics("float x;\nvoid f() { x = __builtin_nope(x); };\n");
    assert!(
        unknown.iter().any(|(code, _)| *code == Code::E0301),
        "{unknown:?}"
    );
}

// spec GMQ-33.2: `lshift`, `rshift`, `epsilon`, `nan`, `inf` and `ln` have no alias, and `logb`
// is `log2`'s function
#[test]
fn some_intrinsics_have_no_alias() {
    for name in ["lshift", "rshift", "epsilon", "nan", "inf", "ln"] {
        assert_eq!(Intrinsic::called(name), None, "{name}");
        let named = Intrinsic::called(&format!("__builtin_{name}"));
        assert!(
            named.is_some_and(|(_, spelling)| spelling == Spelling::Name),
            "{name}"
        );
    }
    assert_eq!(
        Intrinsic::called("logb"),
        Some((Intrinsic::Log2, Spelling::Alias))
    );
    assert_eq!(
        Intrinsic::called("__builtin_logb"),
        Some((Intrinsic::Log2, Spelling::Name))
    );
    assert_eq!(
        Intrinsic::called("pow"),
        Some((Intrinsic::Pow, Spelling::Alias))
    );
}

// spec GMQ-33.3: C's math of constant arguments, as many as the table gives; the `log`s, `ln`
// and the shifts are not folded
#[test]
fn an_intrinsic_of_constants_folds() {
    assert_eq!(Intrinsic::Pow.fold(&[2.0, 3.0]), Some(8.0));
    assert_eq!(Intrinsic::Mod.fold(&[-7.0, 3.0]), Some(-1.0));
    assert_eq!(Intrinsic::Fabs.fold(&[-2.5]), Some(2.5));
    assert_eq!(Intrinsic::Epsilon.fold(&[]), Some(f32::EPSILON));
    assert_eq!(Intrinsic::Inf.fold(&[]), Some(f32::INFINITY));
    assert!(Intrinsic::Nan.fold(&[]).is_some_and(f32::is_nan));
    assert_eq!(Intrinsic::Isnan.fold(&[f32::NAN]), Some(1.0));
    assert_eq!(Intrinsic::Isinf.fold(&[f32::NEG_INFINITY]), Some(1.0));
    assert_eq!(Intrinsic::Isfinite.fold(&[f32::INFINITY]), Some(0.0));
    assert_eq!(
        Intrinsic::Isnormal.fold(&[f32::MIN_POSITIVE / 2.0]),
        Some(0.0)
    );
    assert_eq!(Intrinsic::Signbit.fold(&[-0.0]), Some(1.0));
    assert_eq!(Intrinsic::Signbit.fold(&[0.0]), Some(0.0));
    assert_eq!(Intrinsic::Exp.fold(&[0.0]), Some(1.0));
    assert_eq!(Intrinsic::Exp2.fold(&[3.0]), Some(8.0));
    assert_eq!(Intrinsic::Expm1.fold(&[0.0]), Some(0.0));
    assert_eq!(Intrinsic::Acosh.fold(&[1.0]), Some(0.0));
    assert_eq!(Intrinsic::Asinh.fold(&[0.0]), Some(0.0));
    assert_eq!(Intrinsic::Atanh.fold(&[0.0]), Some(0.0));
    assert_eq!(Intrinsic::Atanh.fold(&[1.0]), Some(f32::INFINITY));
    for unfolded in [Intrinsic::Log, Intrinsic::Log10, Intrinsic::Log2] {
        assert_eq!(unfolded.fold(&[8.0]), None);
    }
    for unfolded in [Intrinsic::Lshift, Intrinsic::Rshift, Intrinsic::Ln] {
        assert_eq!(unfolded.fold(&[8.0, 2.0]), None);
    }
    assert_eq!(Intrinsic::Pow.fold(&[2.0]), None);
    assert_eq!(Intrinsic::Exp.fold(&[1.0, 2.0]), None);
}

// spec GMQ-33.4: a call in an intrinsic's code that finds no function is "need function"
// spec QCD-4.87: E0383 "need function `NAME', compiler depends on it for `__builtin_FROM'"
#[test]
fn an_intrinsic_needs_its_functions() {
    let missing = diagnostics("float x;\nvoid f() { x = x ** 2; };\n");
    assert_eq!(
        missing,
        [(
            Code::E0383,
            "need function `sqrt', compiler depends on it for `__builtin_pow'".to_owned()
        )]
    );
    let shift = diagnostics("float x;\nvoid f() { x = __builtin_lshift(x, 1); };\n");
    let messages: Vec<&str> = shift.iter().map(|(_, m)| m.as_str()).collect();
    assert_eq!(
        messages,
        [
            "need function `floor', compiler depends on it for `__builtin_lshift'",
            "need function `sqrt', compiler depends on it for `__builtin_pow'",
        ]
    );
}

// spec GMQ-33.8: naming `atanh` fails to generate it, whatever it is called with, its end
// reached where it is first named
// spec QCD-4.92: E0384 "failed to generate function NAME"
#[test]
fn atanh_fails_to_generate() {
    let text = "float x;\nvoid f() { x = __builtin_atanh(0); };\nfloat g() { };\n";
    let reached = "control reaches end of non-void function (`__builtin_atanh`) via entry";
    assert_eq!(
        diagnostics(text),
        [
            (Code::E0385, reached.to_owned()),
            (
                Code::E0384,
                "failed to generate function __builtin_atanh".to_owned()
            )
        ]
    );
    let (mut db, mut input) = expansion_module(&[("a.qc", text)], &["a.qc"], Dialect::Gmqcc);
    input.command_line = CommandLine::new(&["-std=gmqcc", "-Wno-error"]);
    let warned: Vec<_> = db
        .analyze_module(&input)
        .diagnostics()
        .map(|d| (d.diagnostic.code, d.diagnostic.message.clone()))
        .collect();
    let g = "control reaches end of non-void function (`g`) via entry";
    assert_eq!(
        warned,
        [
            (Code::W0324, reached.to_owned()),
            (Code::W0324, g.to_owned())
        ]
    );
}

// spec GMQ-33.6: `__builtin_debug_typestring` takes exactly one argument
#[test]
fn debug_typestring_takes_one_argument() {
    let text = "string s;\nvoid f() { s = __builtin_debug_typestring(1, 2); };\n";
    assert_eq!(
        diagnostics(text),
        [(
            Code::E0204,
            "intrinsic __builtin_debug_typestring requires exactly 1 parameter".to_owned()
        )]
    );
}

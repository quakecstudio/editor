// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-33 Builtin argument checks: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-33.

use std::path::PathBuf;

use qc_diag::Code;
use qc_preproc::CommandLine;
use qc_syntax::Dialect;

use crate::db::Db;
use crate::expand::ModuleInput;
use crate::tests::recorded::{SourceCase, Table, table};
use crate::tests::{FILE, diags};

fn builtin_diags(statement: &str) -> Vec<(Code, String)> {
    let source = format!(
        "const string FMT = \"%s\"; const float VF_ORIGIN = 11; .float fl;\n\
         string(string fmt, ...) sprintf = #627; float(string n) cvar = #45;\n\
         void(float p, ...) setviewprop = #300;\n\
         void(float n, float t, .__variant f) addstat = #232;\n\
         void(string ev, string types, ...) sendevent = #359;\n\
         void() g = {{ local float a; local vector v; local string s; local entity e; \
         local int i; {statement} }};\n"
    );
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    db.set_file(FILE, PathBuf::from("t.qc"), source.into_bytes());
    let analysis = db.analyze_module(&ModuleInput {
        compiled: vec![FILE],
        command_line: CommandLine::new::<&str>(&[]),
        ..ModuleInput::default()
    });
    analysis
        .diagnostics()
        .map(|d| (d.diagnostic.code, d.diagnostic.message.clone()))
        .collect()
}

fn format(message: &str) -> (Code, String) {
    (Code::W0254, format!("sprintf: {message}"))
}

fn argument(message: &str) -> (Code, String) {
    (Code::W0255, message.to_owned())
}

// spec FTEF-33.1: each directive's argument is checked against its conversion, floats by
// default and integers for `%i`, `%p` and the `l` modifier
// spec QCD-7.96: W0254 for a format string's warnings
#[test]
fn format_conversions() {
    for quiet in [
        "s = sprintf(\"%d\", a);",
        "s = sprintf(\"%i\", i);",
        "s = sprintf(\"%f %s\", a, s);",
        "s = sprintf(\"%v\", v);",
        "s = sprintf(\"%.*f\", a, a);",
        "s = sprintf(\"%5.2f\", a);",
        "s = sprintf(\"%2$s %1$f\", a, s);",
        "s = sprintf(\"%i\", e);",
    ] {
        assert_eq!(builtin_diags(quiet), [], "{quiet}");
    }
    let cases: [(&str, &[&str]); 7] = [
        (
            "s = sprintf(\"%s\", a);",
            &["%s requires string at arg 2 (got float)"],
        ),
        (
            "s = sprintf(\"%g\", s);",
            &["%g requires float at arg 2 (got string)"],
        ),
        (
            "s = sprintf(\"%v\", a);",
            &["%v requires vector at arg 2 (got float)"],
        ),
        (
            "s = sprintf(\"%x\", i);",
            &["%x requires float at arg 2 (got __int32)"],
        ),
        (
            "s = sprintf(\"%lx\", a);",
            &[
                "%lx requires int at arg 2 (got float)",
                "%lx requires int at arg 2 (got float)",
            ],
        ),
        (
            "s = sprintf(FMT, a);",
            &["%s requires string at arg 2 (got float)"],
        ),
        (
            "s = sprintf(\"%d %d\", a);",
            &["%d requires float at arg 3 (got void)"],
        ),
    ];
    for (statement, messages) in cases {
        let expected: Vec<_> = messages.iter().map(|m| format(m)).collect();
        assert_eq!(builtin_diags(statement), expected, "{statement}");
    }
}

// spec FTEF-33.1: a surplus argument, a bad directive, a `*` that is no float and a
// placeholder length modifier warn
#[test]
fn format_strings() {
    let cases: [(&str, &[&str]); 6] = [
        (
            "s = sprintf(\"%d\", a, a);",
            &["surplus trailing float argument(s) for format \"%d\""],
        ),
        (
            "s = sprintf(\"%%\", a);",
            &["surplus trailing float argument(s) for format \"%%\""],
        ),
        ("s = sprintf(\"%q\", a);", &["invalid format string: %q"]),
        ("s = sprintf(\"%\", a);", &["invalid format string: %"]),
        (
            "s = sprintf(\"%*f\", s, a);",
            &["width modifier requires float at arg 2"],
        ),
        (
            "s = sprintf(\"%zd\", i);",
            &[
                "length modifier z is a placeholder",
                "%zd requires float at arg 2 (got __int32)",
            ],
        ),
    ];
    for (statement, messages) in cases {
        let expected: Vec<_> = messages.iter().map(|m| format(m)).collect();
        assert_eq!(builtin_diags(statement), expected, "{statement}");
    }
}

// spec FTEF-33.2: `cvar`'s deprecated names, `setviewprop`'s property types and unknown
// properties, and `sendevent`'s type list
// spec QCD-7.97: W0255 for a builtin's argument check
#[test]
fn builtin_arguments() {
    for quiet in [
        "setviewprop(VF_ORIGIN, v);",
        "addstat(10, 2, fl);",
        "sendevent(\"ev\", \"fsv\", a, s, v);",
    ] {
        assert_eq!(builtin_diags(quiet), [], "{quiet}");
    }
    let deprecated = "cvar: cvar(\"vid_conwidth\") is deprecated and is likely to give some \
                      hacky value to work around old API usage which does not necessarily \
                      reflect the actual cvar value. Use getviewprop(VF_SCREENVSIZE) for the \
                      screen's virtual use, or use ftos+cvar_string to read the actual value of \
                      the cvar, or cast to variant to mute this warning.";
    let cases = [
        ("a = cvar(\"vid_conwidth\");", deprecated),
        (
            "setviewprop(VF_ORIGIN, a);",
            "setviewprop(VF_ORIGIN, ...): expected vector, got float",
        ),
        ("setviewprop(999, v);", "setviewprop: unknown argument 999"),
        (
            "sendevent(\"ev\", \"ff\", a);",
            "sendevent: arg type list longer than args",
        ),
        (
            "sendevent(\"ev\", \"fx\", a, a);",
            "sendevent: 'x' is not a recognised arg type",
        ),
        (
            "sendevent(\"ev\", \"s\", a);",
            "sendevent: 's' specified, but was passed float",
        ),
    ];
    for (statement, message) in cases {
        assert_eq!(builtin_diags(statement), [argument(message)], "{statement}");
    }
}

/// The definitions every case of [`FORMAT_CASES`] reads.
const FORMAT_DEFS: &str = "string(string fmt, ...) sprintf = #627; void(string evname, string argtypes, ...) sendevent = #359; void(float num, float type, .__variant fld) clientstat = #232; void(float num, float type, .__variant fld) addstat = #232; float(string s) cvar = #45; float f; int i; __uint u; __int64 l; __uint64 ul; __double d; vector v; string s; entity e; .float ff; .vector fv; .string fs; .int fi; .entity fe; string r;";

/// `sprintf` format strings, `sendevent` type lists, `clientstat` and `addstat` type numbers and
/// `cvar` names against arguments of each type, on the FTE target: the pinned FTEQCC's warnings
/// for each (2026-10-28).
const FORMAT_CASES: Table = table!("builtin_formats.jsonl");

// spec FTEF-33.1: each format string's directives against the arguments, as FTEQCC checks them
// spec FTEF-33.2: each event type list and stat type number against the arguments
// spec FTEF-19.54: `__int`, `__uint` and the core types' `__` names are types of their own names
#[test]
fn every_builtin_argument_check_is_fteqccs() {
    for case in FORMAT_CASES.rows::<SourceCase>() {
        case.check(|statement| {
            format!("#pragma target fte\n{FORMAT_DEFS}\nvoid() g = {{ {statement} }};\n")
        });
    }
}

// spec FTEF-33.2: `addstat`'s constant type number must be the field's basic type
// (`QCC_VerifyArgs_MatchingFieldType`), read from the argument as passed, so a field converted to
// a `.void` parameter is refused first and a variadic one is checked
#[test]
fn addstat_type_numbers_match_their_fields() {
    let found = |decl: &str, call: &str| -> Vec<String> {
        diags(&format!(
            "#pragma target fte\n{decl}\n.float fh; .string fs; float x;\nvoid() f = {{ {call} }};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    let variadic = "void(float num, float type, ...) addstat = #232;";
    assert_eq!(
        found(variadic, "addstat(32, 1, fh);"),
        ["addstat: indicated type ev_string does not match passed field type .float"]
    );
    assert_eq!(
        found(variadic, "addstat(32, 2i, fs);"),
        ["addstat: indicated type ev_float does not match passed field type .string"]
    );
    assert_eq!(
        found(variadic, "addstat(32, 99, fs);"),
        ["addstat: indicated type 99 is not a basic type"]
    );
    assert!(found(variadic, "addstat(32, 2, fh);").is_empty());
    assert!(found(variadic, "addstat(32, x, fs);").is_empty());
    let typed = "void(float num, float type, .void fld) addstat = #232;";
    assert_eq!(
        found(typed, "addstat(32, 1, fh);"),
        ["Cannot cast from .float to .void"]
    );
}

// spec FTEF-33.1: a format is a constant string's whole text, its adjacent literals joined, as
// FreeCS builds its shader formats across line continuations
#[test]
fn a_format_constant_is_every_literal_it_joins() {
    let found = |defs: &str| -> Vec<String> {
        diags(&format!(
            "#pragma target fte\nstring(string fmt, ...) sprintf = #627;\n{defs}\n\
             void() f = {{ local string q = sprintf(F, \"a\", 1); }};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    assert!(found("const string F = \"{\\n\" \\\n \"%s %f\\n\" \\\n \"}\";").is_empty());
    assert_eq!(
        found("const string F = \"a\" \"%s\";"),
        ["sprintf: surplus trailing float argument(s) for format \"a%s\""]
    );
    // Two spellings of one value redeclare the constant with no error.
    assert_eq!(
        found("const string F = \"a\" \"%s\"; const string F = \"a%s\";"),
        ["sprintf: surplus trailing float argument(s) for format \"a%s\""]
    );
}

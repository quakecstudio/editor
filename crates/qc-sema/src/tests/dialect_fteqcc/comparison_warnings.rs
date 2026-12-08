// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-28 The warnings of an emitted comparison: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-28.

use qc_diag::Code;

use crate::tests::diags;

fn body(statement: &str) -> String {
    format!(
        "#pragma warning enable F319\nconst float k = 3;\nfloat() ff = {{ return 1; }};\n\
         void() vf = {{ }};\n.float fl; .vector fv;\n\
         void() g = {{ local float a; local float b; local string s; local entity e; \
         {statement} }};\n"
    )
}

fn warned(statement: &str) -> Vec<String> {
    diags(&body(statement))
        .into_iter()
        .map(|(code, message)| {
            assert_eq!(code, Code::W0239);
            message
        })
        .collect()
}

// spec FTEF-28.4: the same operand on both sides of && and ||
// spec QCD-7.81: W0239 for the constant-comparison warnings
#[test]
fn the_same_operand() {
    assert_eq!(
        warned("a = (a && a);"),
        ["Parameter offsets for && are the same"]
    );
    assert_eq!(warned("a = (a || a);"), ["Parameters for || are the same"]);
}

// spec FTEF-28.4: a constant operand of ||, two constants or the same operand of a comparison
// other than a float equality, make the result constant; types `typecmp_lax` tells apart do not
#[test]
fn constant_results() {
    let constant = ["Result of comparison is constant"];
    for case in [
        "a = (a || k);",
        "a = (s == s);",
        "a = (e == e);",
        "a = (a < a);",
        "a = (\"x\" == \"y\");",
        "a = (ff == ff);",
    ] {
        assert_eq!(warned(case), constant, "{case}");
    }
    for quiet in [
        "a = (a == a);",
        "a = (a == b);",
        "a = (k == k);",
        "a = (ff != vf);",
        "a = (fl == fv);",
    ] {
        assert_eq!(warned(quiet), Vec::<String>::new(), "{quiet}");
    }
}

// spec FTEF-28.3: a comparison never warns of a type mismatch, F307 on, whatever its types
#[test]
fn a_comparison_warns_of_no_type_mismatch() {
    let found = |statement: &str| {
        diags(&format!(
            "#pragma warning enable F307\n.float fl; .vector fv; void() vf = {{}}; \
             float() ff = {{ return 1; }}; __uint u; float *p; entity e, f;\n\
             void() g = {{ local float a; {statement} }};\n"
        ))
    };
    for statement in [
        "a = (e == f);",
        "a = !u;",
        "a = !p;",
        "a = (fl == fv);",
        "a = (ff != vf);",
    ] {
        assert_eq!(found(statement), [], "{statement}");
    }
}

// spec FTEF-28.4: functions and fields are constant symbols, compared with no warning when
// `typecmp_lax` tells their types apart; a null constant takes the row's type, and a case value
// keeps its own
#[test]
fn functions_and_fields_are_constants() {
    let found = |statement: &str| -> Vec<String> {
        diags(&format!(
            "void() fn = {{}}; void() fn2 = {{}}; float() ff = {{ return 1; }}; .float fl, fl2; \
             .vector fv; .int fi; float q;\nvoid() g = {{ {statement} }};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    for constant in [
        "q = fn == fn2;",
        "q = fl == fl2;",
        "q = fn == 0;",
        "q = fn == 0i;",
    ] {
        assert_eq!(
            found(constant),
            ["Result of comparison is constant"],
            "{constant}"
        );
    }
    for quiet in [
        "q = ff != fn;",
        "q = fl == fv;",
        "q = fl == fi;",
        "q = ff == 0;",
        "q = fl == 0;",
        "switch (ff) { case 1i: break; }",
    ] {
        assert!(found(quiet).is_empty(), "{quiet}");
    }
}

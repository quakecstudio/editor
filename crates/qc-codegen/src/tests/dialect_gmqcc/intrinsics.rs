// SPDX-License-Identifier: GPL-3.0-or-later

//! GMQ-33 Intrinsics: the tests that pin `docs/spec/dialect-gmqcc.md`, section GMQ-33.

use qc_progs::ProgsFile;

use crate::tests::{body, compile_with, gmq_std_progs, immediate, immediate_string, string};

/// Whether `progs` has a function with code named `name`.
fn has_function(progs: &ProgsFile, name: &str) -> bool {
    progs
        .functions
        .iter()
        .any(|f| f.first_statement > 0 && string(progs, f.s_name) == name)
}

// spec GMQ-33.1: an intrinsic named is a function of the program, with each it calls; one not
// named is not
#[test]
fn an_intrinsic_named_is_a_function() {
    let out = gmq_std_progs("float x;\nvoid f() { x = __builtin_log(x); };\n");
    for made in [
        "__builtin_log",
        "__builtin_ln",
        "__builtin_epsilon",
        "__builtin_nan",
    ] {
        assert!(has_function(&out, made), "{made}");
    }
    assert!(!has_function(&out, "__builtin_exp"));
    let none = gmq_std_progs("float x;\nvoid f() { x = x * 2; };\n");
    assert!(
        !none
            .functions
            .iter()
            .any(|f| string(&none, f.s_name).starts_with("__builtin_"))
    );
}

// spec GMQ-33.2: an alias calls the intrinsic's function
#[test]
fn an_alias_calls_the_intrinsic() {
    let out = gmq_std_progs("float x;\nvoid f() { x = exp(x); };\n");
    assert!(has_function(&out, "__builtin_exp"));
    assert!(body(&out, "f").len() > 2);
}

// spec GMQ-33.3: a call of constants is the constant C's math gives, an intrinsic of none
// always so; one of a variable is a call
#[test]
fn a_call_of_constants_is_folded() {
    let out = gmq_std_progs(
        "float floor(float f) = #37;\nfloat x, y, z;\nvoid f() { x = __builtin_mod(7.5, 2); \
         y = __builtin_epsilon(); z = __builtin_fabs(-2); };\n",
    );
    immediate(&out, 1.5);
    immediate(&out, f32::EPSILON);
    immediate(&out, 2.0);
    let calls = body(&out, "f")
        .iter()
        .filter(|s| (51..=59).contains(&s.op))
        .count();
    assert_eq!(calls, 0);
}

// spec GMQ-33.6: `__builtin_debug_typestring` is the string of its argument's type
#[test]
fn debug_typestring_is_the_type_s_string() {
    let out = gmq_std_progs(
        "string s;\n.float health;\nfloat a[3];\nvoid main() {\n\
         s = __builtin_debug_typestring(1);\n\
         s = __builtin_debug_typestring(main);\n\
         s = __builtin_debug_typestring('1 2 3');\n\
         s = __builtin_debug_typestring(health);\n\
         s = __builtin_debug_typestring(a);\n\
         s = __builtin_debug_typestring(__builtin_debug_typestring);\n};\n",
    );
    for text in ["float", "void()", "vector", ".float", "float[3]"] {
        immediate_string(&out, text);
    }
}

// spec GMQ-33.8: `atanh`'s end reached fails it under `-std=gmqcc`; as a warning, the program is
// written with its function, and the one it calls
#[test]
fn atanh_is_written_when_its_end_only_warns() {
    let text = "float x;\nvoid f() { x = __builtin_atanh(x); };\n";
    let files = [("t.qc", text)];
    let failed = compile_with(qc_sema::Dialect::Gmqcc, &files, &["-std=gmqcc"]);
    assert!(failed.is_err());
    for args in [
        ["-std=gmqcc", "-Wno-error"],
        ["-std=gmqcc", "-Wno-missing-return-values"],
    ] {
        let written = compile_with(qc_sema::Dialect::Gmqcc, &files, &args);
        let Ok(written) = written else {
            panic!("{args:?}: {written:?}");
        };
        assert!(has_function(&written.progs, "__builtin_atanh"), "{args:?}");
        assert!(has_function(&written.progs, "__builtin_log"), "{args:?}");
    }
}

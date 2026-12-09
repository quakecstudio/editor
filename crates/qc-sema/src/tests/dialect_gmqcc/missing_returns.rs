// SPDX-License-Identifier: GPL-3.0-or-later

//! GMQ-34 Code generation's checks: the tests that pin `docs/spec/dialect-gmqcc.md`, section
//! GMQ-34. Each case's result is GMQCC's at the pinned commit, `void main() { }` first.

use qc_diag::Code;
use qc_preproc::CommandLine;
use qc_syntax::Dialect;

use crate::tests::fixtures::expansion::expansion_module;

/// The diagnostics of `text` after `void main() { }`, as `a.qc` compiled with `-std=gmqcc` and
/// then `args`, each code and message.
fn compiled(text: &str, args: &[&str]) -> Vec<(Code, String)> {
    let text = format!("void main() {{ }}\n{text}\n");
    let (mut db, mut input) = expansion_module(&[("a.qc", &text)], &["a.qc"], Dialect::Gmqcc);
    let mut line = vec!["-std=gmqcc"];
    line.extend_from_slice(args);
    input.command_line = CommandLine::new(&line);
    db.analyze_module(&input)
        .diagnostics()
        .map(|d| (d.diagnostic.code, d.diagnostic.message.clone()))
        .collect()
}

/// [`compiled`] with no more arguments.
fn diagnostics(text: &str) -> Vec<(Code, String)> {
    compiled(text, &[])
}

/// The error "control reaches end of non-void function (`f`) via LABEL" and the failure it
/// makes.
fn fails(label: &str) -> Vec<(Code, String)> {
    vec![
        reached(Code::E0385, label),
        (Code::E0384, "failed to generate function f".to_owned()),
    ]
}

/// "control reaches end of non-void function (`f`) via LABEL" as `code`.
fn reached(code: Code, label: &str) -> (Code, String) {
    (
        code,
        format!("control reaches end of non-void function (`f`) via {label}"),
    )
}

/// "unreachable statement" as `code`.
fn unreachable(code: Code) -> (Code, String) {
    (code, "unreachable statement".to_owned())
}

// spec GMQ-34.2: a function that returns a value whose end its first block reaches is the error
// "control reaches end of non-void function (`NAME`) via entry", and fails to generate
// spec QCD-4.89: E0385 "control reaches end of non-void function (`NAME`) via LABEL"
// spec QCD-4.92: E0384 "failed to generate function NAME"
#[test]
fn the_first_block_reaching_the_end_fails() {
    assert_eq!(diagnostics("float f() { }"), fails("entry"));
    assert_eq!(diagnostics("float f() = { };"), fails("entry"));
    assert_eq!(
        diagnostics("void g() { } float f() { g(); }"),
        fails("entry")
    );
    assert_eq!(diagnostics("void f() { }"), []);
}

// spec GMQ-34.2: a block that ends with a return, or a `return =`, gives the end its value
#[test]
fn a_return_or_a_return_assignment_ends_the_function() {
    assert_eq!(diagnostics("float f() { return 1; }"), []);
    let set = compiled(
        "float f(float a) { return = a; }",
        &["-freturn-assignments"],
    );
    assert_eq!(set, []);
}

// spec GMQ-34.3: an `if` makes a block of each branch and one after them, which reaches the end
// unless both branches are there and both end
#[test]
fn an_if_reaches_its_end_unless_both_branches_end() {
    assert_eq!(
        diagnostics("float f(float x) { if (x) return 1; }"),
        fails("")
    );
    assert_eq!(
        diagnostics("float f(float x) { if (x) return 1; else { } }"),
        fails("")
    );
    let both = "float f(float x) { if (x) return 1; else return 2; }";
    assert_eq!(diagnostics(both), []);
}

// spec GMQ-34.3: a constant condition is folded only with `-Oconst-fold-dce`, which `-O2` and
// above and `-Oall` turn on: then the branch it takes is made in the block before, or nothing
#[test]
fn a_constant_condition_folds_from_o2() {
    let once = "float f(float x) { if (1) return 1; }";
    assert_eq!(diagnostics(once), fails(""));
    assert_eq!(compiled(once, &["-O1"]), fails(""));
    for folding in [
        &["-O2"][..],
        &["-O", "3"],
        &["-Oall"],
        &["-Oconst-fold-dce"],
        &["-Ono-const-fold-dce", "-O3"],
    ] {
        assert_eq!(compiled(once, folding), [], "{folding:?}");
    }
    for kept in [&["-O2", "-Ono-const-fold-dce"][..], &["-O3", "-O0"]] {
        assert_eq!(compiled(once, kept), fails(""), "{kept:?}");
    }
    let never = "float f(float x) { if (0) return 1; }";
    assert_eq!(compiled(never, &["-O2"]), fails("entry"));
    let other = "float f(float x) { if (0) return 1; else return 2; }";
    assert_eq!(compiled(other, &["-O2"]), []);
}

// spec GMQ-34.4: `?:` and, with `-fshort-logic` or `-fperl-logic`, `&&` and `||` end in a block
// of their own, which the end names with nothing; a folded `?:` makes none
#[test]
fn logic_and_conditional_values_end_in_a_block_of_their_own() {
    assert_eq!(diagnostics("float f(float a) { a && a; }"), fails(""));
    assert_eq!(diagnostics("float f(float a) { a || a; }"), fails(""));
    let plain = "float f(float a) { a && a; }";
    assert_eq!(compiled(plain, &["-fno-short-logic"]), fails("entry"));
    let perl = ["-fno-short-logic", "-fperl-logic"];
    assert_eq!(compiled(plain, &perl), fails(""));
    let chosen = "float f(float a) { float b = a ? 1 : 2; }";
    assert_eq!(diagnostics(chosen), fails(""));
    let folded = "float f(float a) { float b = 1 ? a : 2; }";
    assert_eq!(compiled(folded, &["-O2"]), fails("entry"));
}

// spec GMQ-34.5: the block after a loop reaches the end when a condition, constant or not,
// before or after the body, or a `break` jumps to it
#[test]
fn a_loop_reaches_its_end_through_a_condition_or_a_break() {
    for reached in [
        "float f() { while (1) { } }",
        "float f() { while (1) { return 1; } }",
        "float f(float x) { while (x) { return 1; } }",
        "float f() { do { } while (1); }",
        "float f(float a) { do { return 1; } while (a); }",
        "float f() { while (1) { break; } }",
        "float f(float a) { for (;;) { if (a) break; } }",
        "float f(float a) { while (a) { if (a) continue; return 1; } }",
    ] {
        assert_eq!(diagnostics(reached), fails(""), "{reached}");
    }
    assert_eq!(diagnostics("float f() { for (;;) { } }"), []);
}

// spec GMQ-34.5: a switch with no case makes no block; the block after one reaches the end from a
// `break`, a last case or a default that does not end, and the last test when there is no
// default
#[test]
fn a_switch_reaches_its_end_unless_every_way_ends() {
    assert_eq!(
        diagnostics("float f(float a) { switch (a) { } }"),
        fails("entry")
    );
    for reached in [
        "float f(float a) { switch (a) { case 1: return 1; } }",
        "float f(float a) { switch (a) { default: return 2; case 1: a = 1; } }",
        "float f(float a) { switch (a) { case 1: break; default: return 2; } }",
    ] {
        assert_eq!(diagnostics(reached), fails(""), "{reached}");
    }
    for ended in [
        "float f(float a) { switch (a) { case 1: return 1; default: return 2; } }",
        "float f(float a) { switch (a) { case 1: return 1; default: return 2; case 2: return 3; } }",
    ] {
        assert_eq!(diagnostics(ended), [], "{ended}");
    }
}

// spec GMQ-34.5: a label starts a block named as it is, which a `goto` or the code before it
// jumps to; a `goto` ends its block
#[test]
fn a_label_s_block_is_named_after_it() {
    assert_eq!(
        diagnostics("float f(float a) {\n goto x;\n { :x a = 1; }\n}"),
        fails("x")
    );
    assert_eq!(diagnostics("float f() { :a goto a; }"), []);
    let jumped = "float f(float a) {\n if (a) { goto x; }\n return 1;\n :x return 2;\n}";
    assert_eq!(diagnostics(jumped), []);
    let unreached = "float f(float a) {\n goto x;\n return 1;\n :x\n}";
    assert_eq!(
        diagnostics(unreached),
        [
            unreachable(Code::W0326),
            reached(Code::E0385, "x"),
            (Code::E0384, "failed to generate function f".to_owned()),
        ]
    );
}

// spec GMQ-34.6: `return;` in a function that returns a value, before any `return =`, is "return
// without value", an error under `-std=gmqcc` that stops the code being generated
// spec QCD-4.90: E0386 "return without value"
#[test]
fn a_return_without_value_is_an_error() {
    let message = || (Code::E0386, "return without value".to_owned());
    assert_eq!(diagnostics("float f() { return; }"), [message()]);
    assert_eq!(diagnostics("float f() { return; return 1; }"), [message()]);
    let twice = "float g() { return; }\nfloat h() { return; }\nfloat f() { }";
    assert_eq!(diagnostics(twice), [message(), message()]);
    let assignments = ["-freturn-assignments"];
    let after = "float f(float a) { return = a; return; }";
    assert_eq!(compiled(after, &assignments), []);
    let before = "float f(float a) { return; return = a; }";
    assert_eq!(compiled(before, &assignments), [message()]);
}

// spec GMQ-34.6: with the warning no error it is the warning, and the code is generated
// spec QCD-7.120: W0325 "return without value"
#[test]
fn a_return_without_value_warns_with_no_error() {
    let warned = compiled("float f() { return; }", &["-Wno-error"]);
    assert_eq!(warned, [(Code::W0325, "return without value".to_owned())]);
    assert_eq!(
        compiled("float f() { return; }", &["-Wno-missing-return-values"]),
        []
    );
}

// spec GMQ-34.7: a statement after its block ends that starts no label is "unreachable
// statement", a warning, and is made of nothing; a local with no value, a `const` local with
// a constant value, a `static` local, `;` and a block of none of them are no statements
// spec QCD-7.121: W0326 "unreachable statement"
#[test]
fn a_statement_after_the_end_is_unreachable() {
    let one = [unreachable(Code::W0326)];
    assert_eq!(diagnostics("float f() { return 1; float y = 2; }"), one);
    assert_eq!(
        diagnostics("float f() {\n return 1;\n float y = 2, z = 3;\n}"),
        [unreachable(Code::W0326), unreachable(Code::W0326),]
    );
    let stored = "float f(float a) { return 1; const float x = a; }";
    assert_eq!(diagnostics(stored), one);
    let ended = "float f(float x) { if (x) return 1; else return 2; return 3; }";
    assert_eq!(diagnostics(ended), one);
    for none in [
        "float f(float a) {\n return 1;\n float y;\n}",
        "float f(float a) {\n return 1;\n { }\n}",
        "float f(float a) {\n return 1;\n { float q; }\n}",
        "float f() { return 1; const float x = 1; }",
        "float f() { return 1; const float x = 1 + 2; }",
        "float f() { return 1; static float x = 1; }",
    ] {
        assert_eq!(diagnostics(none), [], "{none}");
    }
    let skipped = "float f(float a) {\n return 1;\n if (a) return 2;\n a = 3;\n}";
    assert_eq!(
        diagnostics(skipped),
        [unreachable(Code::W0326), unreachable(Code::W0326)]
    );
}

// spec GMQ-34.7: `-Werror-unreachable-code` makes it an error, which fails the function
// spec QCD-4.91: E0387 "unreachable statement"
#[test]
fn an_unreachable_statement_as_an_error_fails() {
    let text = "float f() { return 1; f(); }";
    assert_eq!(
        compiled(text, &["-Werror"]),
        [
            unreachable(Code::E0387),
            (Code::E0384, "failed to generate function f".to_owned()),
        ]
    );
    let goes_on = ["-Werror-unreachable-code", "-fno-bail-on-werror"];
    assert_eq!(compiled(text, &goes_on), [unreachable(Code::E0387)]);
    assert_eq!(compiled(text, &["-Wno-unreachable-code"]), []);
}

// spec GMQ-34.1: the functions are generated in the order they are defined, and the first that
// fails stops the rest; with no error before, none is generated
#[test]
fn the_first_failure_stops_generation() {
    let order =
        "float g() { return 1; g(); }\nfloat h() { return 1; h(); }\nfloat f() { }\nfloat k() { }";
    assert_eq!(
        diagnostics(order),
        [
            unreachable(Code::W0326),
            unreachable(Code::W0326),
            reached(Code::E0385, "entry"),
            (Code::E0384, "failed to generate function f".to_owned()),
        ]
    );
    let erred = "float g() { return; }\nfloat f() { }";
    assert_eq!(
        diagnostics(erred),
        [(Code::E0386, "return without value".to_owned())]
    );
}

// spec GMQ-34.1: the command line's options are read in order: `-std=gmqcc` makes missing return
// values an error, `-Wno-error` and `-Wno-error-NAME` a warning, `-Werror` and `-Werror-NAME`
// an error again, `-Wnone` turns every warning off and `-Wall` and `-WNAME` on, and
// `-fno-bail-on-werror` reports each error and goes on
// spec QCD-7.119: W0324 "control reaches end of non-void function (`NAME`) via LABEL"
#[test]
fn the_command_line_sets_how_the_end_is_reported() {
    let text = "float f() { }";
    let warned = [reached(Code::W0324, "entry")];
    assert_eq!(compiled(text, &["-Wno-error"]), warned);
    let named = ["-Werror", "-Wno-error-missing-return-values"];
    assert_eq!(compiled(text, &named), warned);
    assert_eq!(compiled(text, &["-Wno-error", "-Werror"]), fails("entry"));
    assert_eq!(compiled(text, &["-Wno-missing-return-values"]), []);
    assert_eq!(compiled(text, &["-Wnone"]), []);
    assert_eq!(compiled(text, &["-Wnone", "-Wall"]), fails("entry"));
    let on = ["-Wnone", "-Wmissing-return-values"];
    assert_eq!(compiled(text, &on), fails("entry"));
    assert_eq!(compiled(text, &["-std=fteqcc"]), fails("entry"));
    let both = "float f() { }\nfloat h() { }";
    let errors = [reached(Code::E0385, "entry"), {
        let (code, message) = reached(Code::E0385, "entry");
        (code, message.replace("`f`", "`h`"))
    }];
    assert_eq!(compiled(both, &["-fno-bail-on-werror"]), errors);
    let again = ["-fno-bail-on-werror", "-fbail-on-werror"];
    assert_eq!(compiled(text, &again), fails("entry"));
}

// spec GMQ-34.1: with the warning a warning the code is generated, and the functions after it
// are too
#[test]
fn a_warning_generates_on() {
    let text = "float f() { }\nfloat g() { return 1; g(); }";
    assert_eq!(
        compiled(text, &["-Wno-error"]),
        [reached(Code::W0324, "entry"), unreachable(Code::W0326)]
    );
}

// spec GMQ-34.2: an `[[accumulate]]` body goes on from the end of the body before it, and a
// `return =` in either gives the end its value
#[test]
fn an_accumulated_body_goes_on_from_the_one_before() {
    let returned = "float g;\nfloat f(float a) { return 1; }\n\
        [[accumulate]] float f(float a) { g = a; }";
    assert_eq!(diagnostics(returned), [unreachable(Code::W0326)]);
    let later = "float g;\nfloat f(float a) { g = a; }\n\
        [[accumulate]] float f(float a) { return 1; }";
    assert_eq!(diagnostics(later), []);
    let branch = "float g;\nfloat f(float a) { if (a) return 2; }\n\
        [[accumulate]] float f(float a) { g = a; }";
    assert_eq!(diagnostics(branch), fails(""));
}

// spec GMQ-34.6: a `return =` in an earlier body of the function an `[[accumulate]]` body adds to
// counts, as Xonotic's mutator hooks have it
#[test]
fn an_earlier_body_s_return_assignment_counts() {
    let assignments = ["-freturn-assignments"];
    let assigned = "float a;\nfloat f() { return = 0; }\n\
        [[accumulate]] float f() { if (a) return; a = 1; }";
    assert_eq!(compiled(assigned, &assignments), []);
    let unassigned = "float a;\nfloat f() { a = 2; }\n\
        [[accumulate]] float f() { if (a) return; a = 1; }";
    assert_eq!(
        compiled(unassigned, &assignments),
        [(Code::E0386, "return without value".to_owned())]
    );
}

// spec GMQ-34.5: a label no jump goes to, after its block ended, does not reach the end
#[test]
fn a_label_nothing_jumps_to_is_not_reached() {
    assert_eq!(diagnostics("float f() { return 1; :x }"), []);
}

// spec GMQ-34.7: `;` after the end is no statement
#[test]
fn an_empty_statement_after_the_end_is_none() {
    assert_eq!(diagnostics("float f() { return 1;\n ;\n}"), []);
}

// spec GMQ-34.1: a "return without value" that goes on, with `-fno-bail-on-werror`, is no error
// that stops generation
#[test]
fn a_return_without_value_that_goes_on_generates() {
    let text = "float g() { return; }\nfloat f() { }";
    assert_eq!(
        compiled(text, &["-fno-bail-on-werror"]),
        [
            (Code::E0386, "return without value".to_owned()),
            reached(Code::E0385, "entry"),
        ]
    );
}

// spec GMQ-34.1: an `[[accumulate]]` body's unreachable statement is reported in its own file
#[test]
fn an_accumulated_body_reports_in_its_own_file() {
    let first = "void main() { }\nfloat x;\nfloat f() { return 1; }\nfloat g() { return 2; }\n";
    let second = "[[accumulate]] float f() { x = 1; }\n";
    let (mut db, mut input) = expansion_module(
        &[("a.qc", first), ("b.qc", second)],
        &["a.qc", "b.qc"],
        Dialect::Gmqcc,
    );
    input.command_line = CommandLine::new(&["-std=gmqcc"]);
    let found: Vec<_> = db
        .analyze_module(&input)
        .diagnostics()
        .map(|d| (d.file, d.diagnostic.code))
        .collect();
    assert_eq!(found, [(crate::FileId::new(1), Code::W0326)]);
}

// spec GMQ-34.8: `-debug`, `-dump` and `-dumpfin` leave a block named as it is without them
#[test]
fn the_dump_options_leave_the_names() {
    for option in ["-debug", "-dump", "-dumpfin"] {
        let entry = compiled("float f() { }", &[option]);
        assert_eq!(entry, fails("entry"), "{option}");
        let merged = compiled("float f(float a) { if (a) return 1; }", &[option]);
        assert_eq!(merged, fails(""), "{option}");
    }
}

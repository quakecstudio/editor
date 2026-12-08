// SPDX-License-Identifier: GPL-3.0-or-later

//! QCD-6 Errors this compiler adds: the tests that pin `docs/spec/language-diagnostics.md`, section QCD-6.

use std::fmt::Write as _;

use crate::CompileError;
use crate::tests::compile_source;
use crate::tests::fixtures::reacc::reacc;

// spec QCD-6.12: a global or field past what a definition's 16-bit offset holds is E0512 at its
// declaration, naming it, and nothing is written; the program without it is written
#[test]
fn a_definition_past_the_format_is_e0512_at_its_declaration() {
    // Each float and field takes a global, and a field's global is at least as many slots as
    // its field, so the globals' limit is the one a program passes.
    for (declare, count, kind) in [
        ("float g{n};", 65_600_usize, "globals"),
        (".vector g{n};", 16_400, "globals"),
    ] {
        let program = |count: usize| {
            let mut source = String::new();
            for n in 1..=count {
                _ = writeln!(source, "{}", declare.replace("{n}", &n.to_string()));
            }
            source
        };
        let source = program(count);
        let Err(crate::CompileError::Diagnostics(found)) = compile_source(&source) else {
            panic!("{kind}: E0512 expected");
        };
        let [refused] = found.as_slice() else {
            panic!("{kind}: one diagnostic: {found:?}");
        };
        assert_eq!(refused.diagnostic.code, qc_diag::Code::E0512, "{kind}");
        let message = &refused.diagnostic.message;
        let prefix = format!("too many {kind} for progs.dat: g");
        let named = message
            .strip_prefix(&prefix)
            .and_then(|rest| rest.split(' ').next())
            .unwrap_or_else(|| panic!("{kind}: {message}"));
        let n: usize = named.parse().unwrap();
        let at = source
            .match_indices(&format!(" g{n}"))
            .map(|(at, _)| at + 1)
            .find(|&at| {
                !source
                    .as_bytes()
                    .get(at + 1 + named.len())
                    .is_some_and(u8::is_ascii_digit)
            })
            .unwrap();
        assert_eq!(
            refused.diagnostic.span,
            qc_diag::Span::new(at, at + 1 + named.len()),
            "{kind}"
        );
        if declare.starts_with("float") {
            let fits = compile_source(&program(n - 1)).unwrap();
            assert!(qc_progs::write(&fits.progs).is_ok(), "{kind}");
        }
    }
}

// spec QCD-6.12: a literal past the format, which names no declaration, is E0512 at the source
// statement that uses it: the writer meets the statement's operand before the definition
#[test]
fn a_literal_past_the_format_is_e0512_at_its_statement() {
    let mut source = String::from("void() f;\n");
    for n in 1..=65_520 {
        _ = writeln!(source, "float g{n};");
    }
    let body = "void() f = { g1 = 7.5; };\n";
    source.push_str(body);
    let Err(crate::CompileError::Diagnostics(found)) = compile_source(&source) else {
        panic!("E0512 expected");
    };
    let [refused] = found.as_slice() else {
        panic!("one diagnostic: {found:?}");
    };
    assert_eq!(refused.diagnostic.code, qc_diag::Code::E0512);
    let statement = source.len() - body.len() + "void() f = { ".len();
    assert_eq!(
        refused.diagnostic.span.start, statement,
        "{}",
        refused.diagnostic.message
    );
}

// spec QCD-6.13: an error of reacc's syntax is `E0513`
#[test]
fn reacc_errors_are_e0513() {
    for source in [
        "var a : float;\n",
        "void function f(); { }\n",
        "CodeSys 1;\nCodeSys 2;\n",
    ] {
        let Err(CompileError::Diagnostics(found)) = reacc(source) else {
            panic!("{source:?} compiled");
        };
        assert!(
            found
                .iter()
                .any(|d| d.diagnostic.code == qc_diag::Code::E0513),
            "{source:?}: {found:?}"
        );
    }
}

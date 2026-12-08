// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-12 The remaining #pragma directives: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-12.

use std::path::PathBuf;

use qc_diag::Code;
use qc_preproc::CommandLine;
use qc_project::FileGraph;
use qc_syntax::Dialect;

use crate::db::{Db, ModuleAnalysis};
use crate::expand::ModuleInput;
use crate::symbol::FileId;
use crate::tests::fixtures::dialect_statements::{analysis_errors, listed_analysis};
use crate::tests::fixtures::expansion::{analysis_codes, expansion_module};
use crate::tests::fixtures::passes::{
    errors_with, module_codes_with, passes_errors, passes_module,
};
use crate::tests::{FILE, d, errors, fte_index_of};

// spec FTEF-12.6: `#pragma noref 1` marks the definitions after it, across files, until
// `#pragma noref 0`.
// spec FTEF-17.8: a `noref` definition may be initialised again with another value.
#[test]
fn noref_allows_reinitialisation() {
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    let files = [
        (
            "ext.qc",
            "#pragma noref 1\nstring() info = #626;\n#pragma noref 0\nfloat() plain = #1;\n",
        ),
        ("mod.qc", "string() info = #0;\nfloat() plain = #2;\n"),
    ];
    for (index, (name, text)) in files.iter().enumerate() {
        db.set_file(
            FileId::new(index),
            PathBuf::from(name),
            text.as_bytes().to_vec(),
        );
    }
    let input = ModuleInput {
        prelude: Vec::new(),
        compiled: vec![FileId::new(0), FileId::new(1)],
        ..ModuleInput::default()
    };
    let analysis = db.analyze_module(&input);
    let codes: Vec<_> = analysis.diagnostics().map(|d| d.diagnostic.code).collect();
    assert_eq!(codes, [Code::E0363], "only the plain builtin is redeclared");
    let noref = fte_index_of("noref float x = 1;\nfloat x = 2;\n");
    assert_eq!(errors(&noref), Vec::<Code>::new());
}

/// The diagnostics of an analysis with code `code`, as `file:start message`.
fn analysis_with(analysis: &ModuleAnalysis, code: Code) -> Vec<String> {
    analysis
        .diagnostics()
        .filter(|d| d.diagnostic.code == code)
        .map(|d| {
            let span = d.diagnostic.span;
            format!("{}:{} {}", d.file.index(), span.start, d.diagnostic.message)
        })
        .collect()
}

// spec FTEF-12.18: `#pragma autoproto` anywhere in a compiled file reads the module with
// autoprototyping and never warns, `#pragma autoproto 0` without it, and a list-form
// `progs.src`'s pragma, which the graph reads, sets the flag before the first file
#[test]
fn autoproto_pragma_turns_autoprototyping_on() {
    let later_use = ("b.qc", "void() a = { later(); };\nvoid() later = {};\n");
    // Without autoprototyping `later` is used before it is declared.
    let plain = listed_analysis(&[("a.qc", "float x;\n"), later_use], None);
    assert_eq!(analysis_errors(&plain), [Code::E0301]);
    let pragma = listed_analysis(
        &[("a.qc", "#pragma autoproto\nfloat x;\n"), later_use],
        None,
    );
    assert_eq!(analysis_errors(&pragma), Vec::<Code>::new());
    // After a definition the pragma is taken all the same, with no warning, in the file or in
    // a later one.
    for files in [
        [("a.qc", "float x;\n#pragma autoproto\n"), later_use],
        [("a.qc", "float x;\n"), ("c.qc", "#pragma autoproto\n")],
    ] {
        let late = listed_analysis(&files, None);
        assert_eq!(analysis_errors(&late), Vec::<Code>::new());
        assert!(analysis_with(&late, Code::W0108).is_empty());
    }
    let late_file = listed_analysis(
        &[
            ("a.qc", "float x;\n"),
            ("c.qc", "#pragma autoproto\n"),
            later_use,
        ],
        None,
    );
    assert_eq!(analysis_errors(&late_file), Vec::<Code>::new());
    // A list-form `progs.src`'s pragma, which the graph reads, holds for the module, and the
    // last `#pragma autoproto 0` of a compiled file turns it off again.
    let listed = listed_analysis(&[("a.qc", "float x;\n"), later_use], Some(true));
    assert_eq!(analysis_errors(&listed), Vec::<Code>::new());
    let off = listed_analysis(
        &[("a.qc", "#pragma autoproto 0\nfloat x;\n"), later_use],
        Some(true),
    );
    assert_eq!(analysis_errors(&off), [Code::E0301]);
    let listed_off = listed_analysis(&[("a.qc", "float x;\n"), later_use], Some(false));
    assert_eq!(analysis_errors(&listed_off), [Code::E0301]);
}

// spec FTEF-12.18: the `#pragma autoproto` setting the graph read from a list-form
// `progs.src` is the module input's.
#[test]
fn module_input_keeps_the_graph_autoproto() {
    for autoproto in [None, Some(true), Some(false)] {
        let graph = FileGraph {
            autoproto,
            ..FileGraph::default()
        };
        assert_eq!(ModuleInput::from_graph(&graph).autoproto, autoproto);
    }
}

// spec FTEF-12.12: a compiled file's expansion is parsed with the flags FTEQCC's lexer read, a
// `#pragma flag` holding from the token after it, and parsed again when only the flags change
#[test]
fn an_expansion_is_parsed_with_the_lexer_s_flags() {
    let source = "#pragma flag enable qccx\nstring s = \"a\":\"b\";\nfloat x = %5;\n";
    let files = [("t.qc", source)];
    let (mut db, input) = expansion_module(&files, &["t.qc"], Dialect::Fteqcc);
    let analysis = db.analyze_module(&input);
    // `%5` is F313's "denormalized immediate", an error by default, and nothing else is.
    assert_eq!(
        analysis_codes(&analysis),
        [Code::E0125],
        "{:?}",
        analysis.syntax
    );
    let plain = "string s = \"a\":\"b\";\n";
    let (mut db, input) = expansion_module(&[("t.qc", plain)], &["t.qc"], Dialect::Fteqcc);
    assert!(!db.analyze_module(&input).syntax.is_empty());
    // The same rendered text under other flags is parsed again, not served from the cache.
    db.set_file(
        FileId::new(0),
        PathBuf::from("t.qc"),
        format!("#pragma flag enable qccx\n{plain}").into_bytes(),
    );
    assert!(db.analyze_module(&input).syntax.is_empty());
}

// spec FTEF-12.12: a flag change holds from the token after the pragma, with built-in constants'
// values among the tokens before it
#[test]
fn lexer_flags_hold_from_the_right_token() {
    let source = concat!(
        "float x = __LINE__;\nstring f = __FILE__;\n",
        "#pragma flag enable qccx\n",
        "string s = \"a\":\"b\";\n",
    );
    let (mut db, input) = expansion_module(&[("t.qc", source)], &["t.qc"], Dialect::Fteqcc);
    let analysis = db.analyze_module(&input);
    assert!(analysis.syntax.is_empty(), "{:?}", analysis.syntax);
}

/// The codes of the errors of the files `files`.
fn module_errors(files: &[&str]) -> Vec<Code> {
    passes_module(files, &[])
        .into_iter()
        .map(|(code, _)| code)
        .filter(|code| code.is_error())
        .collect()
}

/// A function that uses a name defined after it.
const USES_LATER: &str = "void() k = { h(); };\nvoid() h = {};\n";

/// The options under which a warning is an error.
const WERROR: [&str; 2] = ["-Werror", "-Wno-Q208"];

// spec FTEF-12.18: `numpr_globals` is `RESERVED_OFS` for the whole parse, so a `#pragma
// autoproto` after any definition is taken, with no warning
#[test]
fn the_pragma_is_taken_after_definitions() {
    for before in [
        "void() f = #5;\n",
        "float x;\n",
        "typedef float t;\n",
        "float x = 5;\nvoid() g = #6;\nenum { A, B };\n",
    ] {
        let source = format!("{before}#pragma autoproto\n{USES_LATER}");
        assert_eq!(module_codes_with(&source, &[]), [], "{source:?}");
    }
    assert_eq!(passes_errors(USES_LATER), [Code::E0301]);
}

// spec FTEF-12.18: the last `#pragma autoproto` of the first pass decides whether a second
// pass follows, a number other than 0, or none, turning it on
#[test]
fn the_last_pragma_decides() {
    for pragmas in [
        "#pragma autoproto\n",
        "#pragma autoproto 1\n",
        "#pragma autoproto 7\n",
        "#pragma autoproto 0\n#pragma autoproto\n",
    ] {
        let source = format!("{pragmas}{USES_LATER}");
        assert_eq!(passes_errors(&source), [], "{source:?}");
    }
    for pragmas in [
        "#pragma autoproto 0\n",
        "#pragma autoproto\n#pragma autoproto 0\n",
    ] {
        let source = format!("{pragmas}{USES_LATER}");
        assert_eq!(passes_errors(&source), [Code::E0301], "{source:?}");
    }
}

// spec FTEF-12.18: `-Fautoproto` starts the flag on, and a pragma of the first pass changes it
// from where it stands
#[test]
fn the_command_line_starts_the_flag() {
    assert_eq!(errors_with(USES_LATER, &["-Fautoproto"]), []);
    // `-Fautoproto` and a last `#pragma autoproto 0`: one pass, whose functions were skipped.
    let off = format!("{USES_LATER}#pragma autoproto 0\n");
    assert_eq!(
        errors_with(&off, &["-Fautoproto"]),
        [Code::E0211, Code::E0211]
    );
    let off_first = format!("#pragma autoproto 0\n{USES_LATER}");
    assert_eq!(errors_with(&off_first, &["-Fautoproto"]), [Code::E0301]);
    // And on again after a `0`.
    let on_again = format!("#pragma autoproto 0\n#pragma autoproto 1\n{USES_LATER}");
    assert_eq!(errors_with(&on_again, &[]), []);
}

// spec FTEF-12.18: the pragma stands in the first pass wherever a file of the module puts it
#[test]
fn the_pragma_holds_across_files() {
    let later = "void() a = { later(); };\nvoid() later = {};\n";
    assert_eq!(module_errors(&["float x;\n", later]), [Code::E0301]);
    assert_eq!(module_errors(&["float x;\n#pragma autoproto\n", later]), []);
    assert_eq!(
        module_errors(&["float x;\n", "#pragma autoproto\n", later]),
        []
    );
    assert_eq!(
        module_errors(&["#pragma autoproto\n", "#pragma autoproto 0\n", later]),
        [Code::E0301]
    );
    // The functions of the first file are read before the pragma of the second.
    assert_eq!(
        module_errors(&[
            "void() a = { later(); };\n",
            "#pragma autoproto\n",
            "void() later = {};\n"
        ]),
        [Code::E0301, Code::E0216, Code::E0363]
    );
}

// spec FTEF-12.18, QCD-7.72: a pragma after a definition is no warning, `W0108` being
// unreachable
#[test]
fn no_pragma_is_a_warning() {
    let source = format!("float x;\n#pragma autoproto\n{USES_LATER}#pragma autoproto\n");
    assert!(!module_codes_with(&source, &[]).contains(&Code::W0108));
    assert!(!module_codes_with(&source, &["-Fautoproto"]).contains(&Code::W0108));
}

// spec FTEF-12.19: what stands before the pragma is compiled in full by the first pass, so a
// name it uses must be defined before it, and its function bodies are given again by the second
#[test]
fn what_precedes_the_pragma_is_compiled_in_full() {
    // `h` is used before it is defined, with `autoprototype` off.
    // FTEQCC gives "redeclaration of function body" and "incompatible redeclaration" for a body
    // given again.
    assert_eq!(
        passes_errors(&format!("{USES_LATER}#pragma autoproto\n")),
        [
            Code::E0301,
            Code::E0216,
            Code::E0363,
            Code::E0216,
            Code::E0363
        ]
    );
    assert_eq!(
        passes_errors("void() g = {};\n#pragma autoproto\n"),
        [Code::E0216, Code::E0363]
    );
    assert_eq!(
        passes_errors("void() g = {};\nvoid() k = { g(); };\n#pragma autoproto\n"),
        [Code::E0216, Code::E0363, Code::E0216, Code::E0363]
    );
    // A prototype, a builtin and a value are compared, not redeclared.
    assert_eq!(
        passes_errors("void() g;\n#pragma autoproto\nvoid() g = {};\n"),
        []
    );
    assert_eq!(
        passes_errors("void() g = #5;\n#pragma autoproto\nvoid() g = #5;\n"),
        []
    );
    assert_eq!(
        passes_errors("float x = 5;\n#pragma autoproto\nfloat x = 5;\n"),
        []
    );
    assert_eq!(
        passes_errors("float x = 5;\n#pragma autoproto\nfloat x = 6;\n"),
        [Code::E0363]
    );
    assert_eq!(
        passes_errors("void() h = {};\n#pragma autoproto\nvoid() k = { h(); };\n"),
        [Code::E0216, Code::E0363]
    );
}

// spec FTEF-12.19: a declaration read with `autoprototype` on is made, and its initialiser is
// skipped, its constness the written `=` decides
#[test]
fn what_follows_the_pragma_is_declared_and_skipped() {
    assert_eq!(
        passes_errors("#pragma autoproto\nfloat x = 5;\nfloat y = x;\n"),
        []
    );
    assert_eq!(
        passes_errors("#pragma autoproto\nvoid() g = { later(); };\nvoid() later = {};\n"),
        []
    );
    // The skipped body is read by the second pass, which finds what is wrong with it.
    assert_eq!(
        passes_errors("#pragma autoproto\nvoid() g = { nothing(); };\n"),
        [Code::E0301]
    );
    // With no second pass the bodies it skipped are not defined.
    assert_eq!(
        passes_errors("#pragma autoproto\nvoid() k = {};\n#pragma autoproto 0\n"),
        [Code::E0211]
    );
    assert_eq!(
        passes_errors(
            "#pragma autoproto\nvoid() k = {};\nfloat x = 5;\n#pragma autoproto 0\nvoid() m = {};\n"
        ),
        [Code::E0211]
    );
    // A default value is not initialised in the first pass, where nothing is, and the second
    // pass finds it so before the constant it names is defined.
    assert_eq!(
        passes_errors("#pragma autoproto\nvoid(float a = c) g = {};\nconst float c = 5;\n"),
        [Code::E0218, Code::E0211]
    );
}

// spec FTEF-12.20: the flags the first pass ends with are the second pass's from its first
// token, and the first pass reads with the ones it began with
#[test]
fn the_second_pass_starts_with_the_flags_the_first_ended_with() {
    // `assumevar` at the end: x is redeclared as non-constant, and y is no error.
    let assumevar =
        "#pragma autoproto\nfloat x = 5;\nfloat y = x;\n#pragma flag enable assumevar\n";
    assert_eq!(passes_errors(assumevar), []);
    assert_eq!(
        module_codes_with(assumevar, &[]),
        [Code::W0212, Code::W0212]
    );
    // `assumevar` on at the start and off at the end: the second pass starts with it off.
    assert_eq!(
        passes_errors(
            "#pragma flag enable assumevar\n#pragma autoproto\nfloat x = 5;\nfloat y = x;\n#pragma flag disable assumevar\n"
        ),
        [Code::E0214]
    );
    // `assumeint` at the end: the enum's names are integers in the second pass.
    assert_eq!(
        passes_errors(
            "#pragma autoproto\nenum { A, B };\nstring s = B;\n#pragma flag enable assumeint\n"
        ),
        []
    );
    assert_eq!(
        passes_errors("enum { A, B };\nstring s = B;\n"),
        [Code::E0213]
    );
    // `attributes` at the end is the second pass's: the first pass reads `[[` as it began.
    assert_eq!(
        passes_errors(
            "#pragma autoproto\n[[eraseable]] float x;\n#pragma flag enable attributes\n"
        ),
        [Code::E0203]
    );
    assert_eq!(
        passes_errors("#pragma flag enable attributes\n[[eraseable]] float x;\n"),
        []
    );
    // `qcfuncs` off at the end: `\9` is a bad character code from the first token.
    assert_eq!(
        passes_errors("#pragma autoproto\nstring s = \"\\9\";\n#pragma flag disable qcfuncs\n"),
        [Code::E0103]
    );
    assert_eq!(passes_errors("string s = \"\\9\";\n"), []);
}

// spec FTEF-12.20: the keywords and the operator priorities carry into the second pass, the
// warning settings are the command line's again
#[test]
fn keywords_priorities_and_settings_in_the_second_pass() {
    // A keyword turned off at the end is off from the second pass's first token.
    let for_loop = "void() g = { for (;;) {} };\n";
    assert_eq!(
        passes_errors(&format!("{for_loop}#pragma keyword disable for\n")),
        []
    );
    assert!(
        !passes_errors(&format!(
            "#pragma autoproto\n{for_loop}#pragma keyword disable for\n"
        ))
        .is_empty()
    );
    // `cpriority` set by a pragma at the end gives the second pass C's priorities, so `!a == b`
    // is `(!a) == b` and warns of nothing; the first pass reads QuakeC's.
    let probe = "float a, b;\nfloat() h = { return !a == b; };\n";
    assert_eq!(
        errors_with(
            &format!("#pragma autoproto\n{probe}#pragma flag enable cpriority\n"),
            &WERROR
        ),
        []
    );
    assert!(!errors_with(&format!("#pragma autoproto\n{probe}"), &WERROR).is_empty());
    // A `#pragma warning disable` of the first pass is not the second's.
    let redeclared = "float x;\nfloat x = 5;\nfloat() h = { return x; };\n";
    assert_eq!(
        errors_with(
            &format!("#pragma autoproto\n{redeclared}#pragma warning disable F329\n"),
            &WERROR
        ),
        errors_with(&format!("#pragma autoproto\n{redeclared}"), &WERROR)
    );
}

// spec FTEF-12.19: the index holds each definition and reference once, though two passes read
// the declaration, and a single pass that prototypes skips the parse errors of what it skips
#[test]
fn the_index_holds_each_declaration_once() {
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    let source = "float x = 5;\n#pragma autoproto\nenum { A, B };\nfloat y = x;\nvoid() f = {};\n";
    db.set_file(
        FileId::new(0),
        PathBuf::from("t.qc"),
        source.as_bytes().to_vec(),
    );
    let analysis = db.analyze_module(&ModuleInput {
        compiled: vec![FileId::new(0)],
        ..ModuleInput::default()
    });
    let named = |name: &str| {
        analysis
            .index
            .defs
            .iter()
            .filter(|d| d.name == name)
            .count()
    };
    assert_eq!(named("A"), 1);
    assert_eq!(named("y"), 1);
    let uses_of_x = analysis
        .index
        .refs
        .iter()
        .filter(|r| {
            analysis
                .index
                .defs
                .get(r.def.index())
                .is_some_and(|d| d.name == "x")
        })
        .count();
    assert_eq!(uses_of_x, 1);
    // `g`'s body is skipped by the only pass, which ends with the flag off.
    assert_eq!(
        passes_errors("#pragma autoproto\nvoid() g = { nothing( };\n#pragma autoproto 0\n"),
        [Code::E0211]
    );
}

// spec FTEF-12.19: what the first pass compiled in full leaves nothing of its locals behind, and
// what both passes report is reported once
#[test]
fn the_first_pass_leaves_only_its_declarations() {
    assert_eq!(
        passes_errors("void() g = { const float n = 1; };\n#pragma autoproto\nfloat z = 2;\n"),
        [Code::E0216, Code::E0363]
    );
    // A global a body made is cut off with it and made again by the second pass.
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    let source = "void() g = { local float autocvar_x = 1; };\n#pragma autoproto\nfloat y;\n";
    db.set_file(
        FileId::new(0),
        PathBuf::from("t.qc"),
        source.as_bytes().to_vec(),
    );
    let analysis = db.analyze_module(&ModuleInput {
        compiled: vec![FileId::new(0)],
        ..ModuleInput::default()
    });
    let named = analysis
        .index
        .defs
        .iter()
        .filter(|d| d.name == "autocvar_x")
        .count();
    assert_eq!(named, 1);
    let twice = module_codes_with("float x = \"a\";\n#pragma autoproto\n", &[]);
    let once = module_codes_with("float x = \"a\";\n", &[]);
    assert_eq!(twice.len(), once.len(), "{twice:?} {once:?}");
}

// spec FTEF-12.19: a lexical error only the first pass meets, whose flags differ from the
// second's, is reported once, and one an `extern` block lexes otherwise is the parser's
#[test]
fn a_first_pass_lexical_error_is_kept() {
    assert_eq!(
        passes_errors(
            "#pragma flag disable qcfuncs\n#pragma autoproto\nstring s = \"\\9\";\nfloat x;\n\
             #pragma flag enable qcfuncs\nfloat y;\n"
        ),
        [Code::E0103]
    );
    assert_eq!(
        passes_errors(
            "#pragma flag disable qcfuncs\n#pragma autoproto\nextern \"QC\" { string s = \"\\9\"; }\n\
             float x;\n#pragma flag enable qcfuncs\nfloat y;\n"
        ),
        []
    );
}

fn autoproto_diags(source: &str, autoproto: bool) -> Vec<(Code, String)> {
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    db.set_file(FILE, PathBuf::from("t.qc"), source.as_bytes().to_vec());
    let analysis = db.analyze_module(&ModuleInput {
        compiled: vec![FILE],
        command_line: CommandLine::new::<&str>(&[]),
        autoproto: autoproto.then_some(true),
        ..ModuleInput::default()
    });
    analysis
        .diagnostics()
        .map(|d| (d.diagnostic.code, d.diagnostic.message.clone()))
        .collect()
}

// spec FTEF-12.22: autoprototyping's first pass gives a parameter no default that names a
// definition, which that pass does not initialise; a literal default stays, and so does one
// naming a field declared before, which the pass gives its offset
#[test]
fn autoprototyping_drops_named_defaults() {
    let too_few = d(
        Code::W0253,
        "too few parameters on call to f, b will be UNDEFINED",
    );
    for source in [
        "const float K = 1; void(float x, float b = K) f = {}; void() g = { f(1); };\n",
        "void() g = { f(1); }; const float K = 1; void(float x, float b = K) f = {};\n",
    ] {
        assert_eq!(
            autoproto_diags(source, true),
            std::slice::from_ref(&too_few),
            "{source}"
        );
        assert_eq!(
            autoproto_diags(source, false).len(),
            usize::from(source.starts_with("void() g")),
            "{source}"
        );
    }
    assert_eq!(
        autoproto_diags(
            "void(float x, float b = 1) f = {}; void() g = { f(1); };\n",
            true
        ),
        []
    );
    assert_eq!(
        autoproto_diags(
            ".float fl; void(float x, .float b = fl) f = {}; void() g = { f(1); };\n",
            true
        ),
        []
    );
}

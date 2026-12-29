// SPDX-License-Identifier: GPL-3.0-or-later

//! QC-9 Preprocessor: the tests that pin `docs/spec/language.md`, section QC-9.

use std::path::PathBuf;

use proptest::prelude::*;
use qc_diag::{Code, Span};
use qc_syntax::Dialect;

use crate::db::Db;
use crate::expand::{ModuleInput, OriginMap};
use crate::lower::lower_file;
use crate::symbol::{FileId, Location};
use crate::tests::fixtures::expansion::{DEFS, analysis_codes, expansion_module, rendered};
use crate::tests::fixtures::properties::{
    analysis_inside, db_of, dialect, files, fragment, ids, index_inside, input,
};

/// The text a location covers in the database.
fn text_at(db: &Db, at: Location) -> String {
    String::from_utf8_lossy(&db.file_text(at.file)[at.span.range()]).into_owned()
}

const USES: &str = "void() f =\n{\n\tINHIBIT_COOP\n\tx = 1;\n};\n";

const OTHER: &str = "void() g = { x = 2; };\n";

// spec QC-9.7: a file that uses a macro as a statement resolves from its expansion, and a
// name the macro body uses is a reference at the span of the macro use in the source.
#[test]
fn a_macro_used_as_a_statement_resolves_at_the_use() {
    let files = [("defs.qc", DEFS), ("uses.qc", USES)];
    let (mut db, input) = expansion_module(&files, &["defs.qc", "uses.qc"], Dialect::Fteqcc);
    let analysis = db.analyze_module(&input);
    assert!(
        analysis_codes(&analysis).is_empty(),
        "{:?}",
        analysis_codes(&analysis)
    );
    let index = &analysis.index;
    let coop = index.defs.iter().position(|d| d.name == "coop").unwrap();
    let uses: Vec<_> = index
        .refs
        .iter()
        .filter(|r| r.def.index() == coop)
        .map(|r| r.location)
        .collect();
    assert_eq!(uses.len(), 1);
    assert_eq!(uses[0].file, FileId::new(1));
    assert_eq!(text_at(&db, uses[0]), "INHIBIT_COOP");
    // An ordinary token is at its own span.
    let x = index.defs.iter().position(|d| d.name == "x").unwrap();
    let x_use = index
        .refs
        .iter()
        .find(|r| r.def.index() == x)
        .unwrap()
        .location;
    assert_eq!(x_use.file, FileId::new(1));
    assert_eq!(x_use.span.start, USES.find("x = 1").unwrap());
    assert_eq!(text_at(&db, x_use), "x");
}

// spec QC-9.7: the same files resolved as written, with no preprocessor, have errors, so
// reading the expansion is what makes them resolve.
#[test]
fn the_files_as_written_do_not_resolve() {
    let files = [
        ("defs.qc", DEFS),
        ("uses.qc", "void() f = { INHIBIT_COOP; };\n"),
    ];
    let (mut db, input) = expansion_module(&files, &["defs.qc", "uses.qc"], Dialect::Fteqcc);
    let c = analysis_codes(&db.analyze_module(&input));
    assert!(!c.iter().any(|code| code.is_error()), "{c:?}");
    // As written, uses.qc calls `INHIBIT_COOP`, which only the macro defines, so resolving
    // the files without the preprocessor reports the name as unknown.
    let ids = [FileId::new(0), FileId::new(1)];
    let index = db.module_index(&ids);
    let unknown: Vec<String> = index
        .diagnostics
        .iter()
        .filter(|d| d.diagnostic.code.is_error() && d.file == FileId::new(1))
        .map(|d| d.diagnostic.message.clone())
        .collect();
    assert!(
        unknown.iter().any(|m| m.contains("INHIBIT_COOP")),
        "{unknown:?}"
    );
}

// spec QC-9.7: a semantic diagnostic on a name from a macro body is at the macro use.
#[test]
fn a_diagnostic_from_a_macro_body_is_at_the_use() {
    let files = [
        ("defs.qc", "#define BAD missing = 1;\n"),
        ("uses.qc", "void() f = { BAD };\n"),
    ];
    let (mut db, input) = expansion_module(&files, &["defs.qc", "uses.qc"], Dialect::Fteqcc);
    let analysis = db.analyze_module(&input);
    let unknown: Vec<_> = analysis
        .diagnostics()
        .filter(|d| d.diagnostic.code == Code::E0301)
        .collect();
    assert_eq!(unknown.len(), 1);
    let at = Location {
        file: unknown[0].file,
        span: unknown[0].diagnostic.span,
    };
    assert_eq!(at.file, FileId::new(1));
    assert_eq!(text_at(&db, at), "BAD");
}

// spec QC-9.7: a parse error in a file's expansion is reported at the source span it came
// from, in the file it is in.
#[test]
fn a_parse_error_is_at_its_source_span() {
    let files = [("bad.qc", "float a;\nvoid() f = { a = ; };\n")];
    let (mut db, input) = expansion_module(&files, &["bad.qc"], Dialect::Fteqcc);
    let analysis = db.analyze_module(&input);
    let errors: Vec<_> = analysis
        .syntax
        .iter()
        .filter(|d| d.diagnostic.code.is_error())
        .collect();
    assert!(!errors.is_empty());
    let source = files[0].1;
    for d in errors {
        assert_eq!(d.file, FileId::new(0));
        assert!(d.diagnostic.span.start >= source.find("a = ;").unwrap());
        assert!(d.diagnostic.span.end <= source.len());
    }
}

// spec QC-9.2: a definition in an included file is at its span in the included file, which
// the database finds by path; the include is not compiled on its own.
#[test]
fn an_included_definition_is_in_the_included_file() {
    let files = [
        (
            "main.qc",
            "#include \"inc.qh\"\nvoid() f = { common = 1; };\n",
        ),
        ("inc.qh", "float common;\n"),
    ];
    let (mut db, input) = expansion_module(&files, &["main.qc"], Dialect::Fteqcc);
    let analysis = db.analyze_module(&input);
    assert!(
        analysis_codes(&analysis).is_empty(),
        "{:?}",
        analysis_codes(&analysis)
    );
    let common = analysis
        .index
        .defs
        .iter()
        .find(|d| d.name == "common")
        .unwrap();
    assert_eq!(common.location.file, FileId::new(1));
    assert_eq!(text_at(&db, common.location), "common");
}

// spec QC-9.11: an include the database has no file for is an error at the directive, in the
// file that holds it.
#[test]
fn an_include_the_database_lacks_is_an_error() {
    let files = [("main.qc", "#include \"gone.qh\"\nfloat a;\n")];
    let (mut db, input) = expansion_module(&files, &["main.qc"], Dialect::Fteqcc);
    let analysis = db.analyze_module(&input);
    let d = analysis
        .syntax
        .iter()
        .find(|d| d.diagnostic.code == Code::E0111)
        .unwrap();
    assert_eq!(d.file, FileId::new(0));
    assert_eq!(d.diagnostic.span.start, 0);
}

// spec QC-9.20: under the vanilla dialect an include only an include directory holds is read
// from there, and one beside the including file is preferred to it.
#[test]
fn a_vanilla_include_is_found_in_the_include_directories() {
    let files = [
        (
            "src/main.qc",
            "#include \"inc.qh\"\nvoid() f = { common = 1; };\n",
        ),
        ("lib/inc.qh", "float common;\n"),
    ];
    let (mut db, mut input) = expansion_module(&files, &["src/main.qc"], Dialect::Vanilla);
    input.include_dirs = vec![PathBuf::from("lib")];
    let analysis = db.analyze_module(&input);
    assert!(
        analysis_codes(&analysis).is_empty(),
        "{:?}",
        analysis_codes(&analysis)
    );
    let beside = [
        files[0],
        ("src/inc.qh", "float common;\n"),
        ("lib/inc.qh", "float other;\n"),
    ];
    let (mut db, mut input) = expansion_module(&beside, &["src/main.qc"], Dialect::Vanilla);
    input.include_dirs = vec![PathBuf::from("lib")];
    let analysis = db.analyze_module(&input);
    assert!(
        analysis_codes(&analysis).is_empty(),
        "{:?}",
        analysis_codes(&analysis)
    );
    let common = analysis
        .index
        .defs
        .iter()
        .find(|d| d.name == "common")
        .unwrap();
    assert_eq!(common.location.file, FileId::new(1));
    assert!(analysis.index.defs.iter().all(|d| d.name != "other"));
}

// spec QC-9.6: the side of a conditional the build does not take is not parsed, so code in it
// is neither a definition nor an error.
#[test]
fn an_untaken_conditional_side_is_dropped() {
    let files = [(
        "a.qc",
        "#ifdef NOPE\nthis is not QuakeC\nfloat hidden;\n#else\nfloat shown;\n#endif\n",
    )];
    let (mut db, input) = expansion_module(&files, &["a.qc"], Dialect::Fteqcc);
    let analysis = db.analyze_module(&input);
    assert!(
        analysis_codes(&analysis).is_empty(),
        "{:?}",
        analysis_codes(&analysis)
    );
    let names: Vec<_> = analysis
        .index
        .defs
        .iter()
        .map(|d| d.name.as_str())
        .collect();
    assert_eq!(names, ["shown"]);
}

// spec QC-9.8: the macros of the prelude, the source-form `progs.src` (PRJ-4.4), are defined
// for the compiled files, and the prelude's own tokens are not compiled.
#[test]
fn the_prelude_defines_macros_and_is_not_compiled() {
    let files = [
        ("progs.src", "#define FLAG\nfloat not_compiled;\n"),
        ("a.qc", "#ifdef FLAG\nfloat seen;\n#endif\n"),
    ];
    let (mut db, mut input) = expansion_module(&files, &["a.qc"], Dialect::Fteqcc);
    input.prelude.push(FileId::new(0));
    let analysis = db.analyze_module(&input);
    let names: Vec<_> = analysis
        .index
        .defs
        .iter()
        .map(|d| d.name.as_str())
        .collect();
    assert_eq!(names, ["seen"]);
}

/// The three-file module of the incremental tests, analysed once so every cache is full.
fn seeded() -> (Db, ModuleInput) {
    let files = [("defs.qc", DEFS), ("uses.qc", USES), ("other.qc", OTHER)];
    let (mut db, input) =
        expansion_module(&files, &["defs.qc", "uses.qc", "other.qc"], Dialect::Fteqcc);
    db.analyze_module(&input);
    (db, input)
}

// spec QC-9.2: a file included more than once has an id for each, and its definitions are in the
// file with the lowest, whose text is the one read
#[test]
fn a_file_with_several_ids_is_read_as_the_lowest() {
    let mut db = Db::new();
    let main = "#include \"list.inc\"\nvoid() f = { edited = 1; };\n";
    db.set_file(FileId::new(0), PathBuf::from("main.qc"), main.into());
    db.set_file(
        FileId::new(1),
        PathBuf::from("list.inc"),
        "float edited;\n".into(),
    );
    for id in 2..16 {
        db.set_file(
            FileId::new(id),
            PathBuf::from("list.inc"),
            "float old;\n".into(),
        );
    }
    let input = ModuleInput {
        compiled: vec![FileId::new(0)],
        ..ModuleInput::default()
    };
    let analysis = db.analyze_module(&input);
    assert!(
        analysis_codes(&analysis).is_empty(),
        "{:?}",
        analysis_codes(&analysis)
    );
    let (_, edited) = analysis
        .index
        .definitions()
        .find(|(_, def)| def.name == "edited")
        .unwrap();
    assert_eq!(edited.location.file, FileId::new(1));
}

// spec QC-9.7: editing a macro's definition re-parses and re-lowers the file that uses it
// and no other: the defining file's expansion and the other file's are unchanged.
#[test]
fn editing_a_macro_reparses_only_its_users() {
    let (mut db, input) = seeded();
    let before = db.counts();
    let edited = DEFS.replace("if (coop) return;", "if (coop) { return; }");
    db.set_file(
        FileId::new(0),
        PathBuf::from("defs.qc"),
        edited.into_bytes(),
    );
    let analysis = db.analyze_module(&input);
    let after = db.counts();
    assert!(
        analysis_codes(&analysis).is_empty(),
        "{:?}",
        analysis_codes(&analysis)
    );
    assert_eq!(after.preprocess - before.preprocess, 1);
    assert_eq!(after.parse - before.parse, 1);
    assert_eq!(after.lower - before.lower, 1);
    assert_eq!(after.module_index - before.module_index, 1);
}

// spec QC-9.7: editing a file that defines no macro re-parses only that file.
#[test]
fn editing_a_plain_file_reparses_only_it() {
    let (mut db, input) = seeded();
    let before = db.counts();
    let edited = OTHER.replace("x = 2", "x = 3");
    db.set_file(
        FileId::new(2),
        PathBuf::from("other.qc"),
        edited.into_bytes(),
    );
    db.analyze_module(&input);
    let after = db.counts();
    assert_eq!(after.parse - before.parse, 1);
    assert_eq!(after.lower - before.lower, 1);
}

// spec QC-9.7: asking again with nothing changed runs nothing, and asking with another input
// preprocesses again.
#[test]
fn an_unchanged_module_is_served_from_cache() {
    let (mut db, input) = seeded();
    let before = db.counts();
    db.analyze_module(&input);
    assert_eq!(db.counts(), before);
    let fewer = ModuleInput {
        prelude: Vec::new(),
        compiled: input.compiled[..2].to_vec(),
        ..ModuleInput::default()
    };
    db.analyze_module(&fewer);
    let after = db.counts();
    assert_eq!(after.preprocess - before.preprocess, 1);
    assert_eq!(after.parse, before.parse);
}

// spec QC-9.7: changing the dialect or autoprototyping re-analyses the module.
#[test]
fn a_profile_change_reanalyses() {
    let (mut db, input) = seeded();
    let before = db.counts();
    db.set_autoproto(true);
    db.analyze_module(&input);
    let after = db.counts();
    assert_eq!(after.preprocess - before.preprocess, 1);
    assert_eq!(after.parse, before.parse);
    db.set_dialect(Dialect::Vanilla);
    db.analyze_module(&input);
    assert_eq!(db.counts().parse - after.parse, 3);
}

// spec QC-9.7: a span of the rendered text maps to the source span of the token it starts in,
// through the token it ends in when both are in one file, and to nothing before any token.
#[test]
fn origin_maps_locate_spans() {
    let a = FileId::new(0);
    let b = FileId::new(1);
    let map = OriginMap::from_origins(vec![
        (
            2,
            Location {
                file: a,
                span: Span::new(10, 13),
            },
        ),
        (
            6,
            Location {
                file: a,
                span: Span::new(20, 21),
            },
        ),
        (
            8,
            Location {
                file: b,
                span: Span::new(0, 4),
            },
        ),
    ]);
    assert_eq!(map.locate(Span::new(0, 1)), None);
    assert_eq!(OriginMap::default().locate(Span::new(0, 0)), None);
    let one = map.locate(Span::new(2, 5)).unwrap();
    assert_eq!((one.file, one.span), (a, Span::new(10, 13)));
    let empty = map.locate(Span::new(3, 3)).unwrap();
    assert_eq!(empty.span, Span::new(10, 13));
    let two = map.locate(Span::new(2, 7)).unwrap();
    assert_eq!(two.span, Span::new(10, 21));
    let across = map.locate(Span::new(6, 9)).unwrap();
    assert_eq!((across.file, across.span), (a, Span::new(20, 21)));
}

// spec QC-9.7: a span that ends in an earlier source position than it starts (a macro use
// before the macro's own tokens) keeps the first token's origin.
#[test]
fn origin_maps_keep_the_first_origin_out_of_order() {
    let a = FileId::new(0);
    let map = OriginMap::from_origins(vec![
        (
            0,
            Location {
                file: a,
                span: Span::new(30, 32),
            },
        ),
        (
            3,
            Location {
                file: a,
                span: Span::new(5, 6),
            },
        ),
    ]);
    let at = map.locate(Span::new(0, 4)).unwrap();
    assert_eq!(at.span, Span::new(30, 32));
}

// spec QC-9.7: a file is rendered a line for each source line its tokens came from, with a
// token that starts its line indented kept indented and tokens that touch in the source kept
// touching, so the parser's line-start recovery (QCD-1.4) sees the source's lines.
#[test]
fn rendering_keeps_lines_and_indentation() {
    assert_eq!(
        rendered("float x;\n  float y;\nfloat z;\n", Dialect::Vanilla),
        "float x;\n float y;\nfloat z;"
    );
}

// spec QC-9.16: an expansion keeps its macro body's spacing; under FTEQCC an argument touches
// the body token its parameter touches; tokens from two macros, or a macro's and the text
// around it, stay apart
#[test]
fn rendering_keeps_a_macro_body_s_spacing() {
    for (text, want) in [
        (
            "#define LABEL done:\nvoid() f = { LABEL };\nvoid() g = { done: };\n",
            "void() f = { done: };\nvoid() g = { done: };",
        ),
        ("#define B #5\nvoid() f = B;\n", "void() f = #5 ;"),
        ("#define B #  5\nvoid() f = B;\n", "void() f = # 5 ;"),
        (
            "#define M(a) a:\nvoid() f = { M(lbl) };\n",
            "void() f = { lbl: };",
        ),
        (
            "#define M(a) a :\nvoid() f = { M(lbl) };\n",
            "void() f = { lbl : };",
        ),
        (
            "#define M lbl/**/:\nvoid() f = { M };\n",
            "void() f = { lbl: };",
        ),
        ("#define M(a) #a\nvoid() f = M(5);\n", "void() f = \"5\" ;"),
        ("#define M(a) -a\nvoid() f = #M(5);\n", "void() f = -5 ;"),
        ("#define M(a) a\nvoid() f = M(#5);\n", "void() f = #5 ;"),
        (
            "#define H #\n#define F 5\nvoid() f = H F;\n",
            "void() f = # 5 ;",
        ),
        ("#define B #\nvoid() f = B5;\n", "void() f = B5;"),
    ] {
        assert_eq!(rendered(text, Dialect::Fteqcc), want, "{text:?}");
    }
}

// spec QC-9.7: the declarations of a compiled file are those of its expansion, kept from the
// last analysis, and there are none before one
#[test]
fn the_expansion_s_declarations_are_kept() {
    let files = [("a.qc", "#define D float x;\nD\n")];
    let (mut db, input) = expansion_module(&files, &["a.qc"], Dialect::Fteqcc);
    assert!(db.expanded_decls(FileId::new(0)).is_none());
    db.analyze_module(&input);
    let names: Vec<_> = db
        .expanded_decls(FileId::new(0))
        .unwrap()
        .decls
        .iter()
        .map(|decl| decl.name.clone())
        .collect();
    assert_eq!(names, ["x"]);
    assert!(db.expanded_decls(FileId::new(1)).is_none());
}

// spec QC-9.16: a builtin initialiser or a label a macro makes reads as the same text written
// in the file would: the FTEQCC `#` before its number (FTE-23.1), a `-` before a digit
// (FTE-23.4), a label's `:` (FTEF-18.23); a body that writes them apart is read apart
#[test]
fn rules_on_touching_tokens_read_a_macro_s_tokens_as_written() {
    let binding = |text: &str| {
        let rendered = rendered(text, Dialect::Fteqcc);
        let parse = qc_syntax::parse_preprocessed(rendered.as_bytes(), Dialect::Fteqcc);
        let errors: Vec<Code> = parse.errors().map(|d| d.code).collect();
        let function = lower_file(&parse, Dialect::Fteqcc, crate::FileId::new(0))
            .decls
            .into_iter()
            .find(|decl| decl.name == "f")
            .and_then(|decl| decl.literal().cloned())
            .and_then(|literal| literal.builtin_function("f"))
            .map(|function| (function.number.get(), function.name));
        (errors, function)
    };
    let bound = |number: i32, name: &str| (vec![], Some((number, name.to_owned())));
    assert_eq!(binding("#define B #5\nvoid() f = B;\n"), bound(5, "f"));
    assert_eq!(binding("#define B #-5\nvoid() f = B;\n"), bound(-5, "f"));
    assert_eq!(
        binding("#define B #\"ex_a\"\nvoid() f = B;\n"),
        bound(0, "ex_a")
    );
    assert_eq!(
        binding("#define B #5:ex_a\nvoid() f = B;\n"),
        bound(5, "ex_a")
    );
    assert_eq!(binding("#define B # 5\nvoid() f = B;\n").0, [Code::E0209]);
    assert_eq!(binding("#define B #- 5\nvoid() f = B;\n").0, [Code::E0209]);
    let files = [("a.qc", "#define L lbl:\nvoid() f = { L goto lbl; };\n")];
    let (mut db, input) = expansion_module(&files, &["a.qc"], Dialect::Fteqcc);
    let analysis = db.analyze_module(&input);
    assert!(
        analysis.diagnostics().next().is_none(),
        "{:?}",
        analysis_codes(&analysis)
    );
}

// spec QC-9.16: through `Db::analyze_module` under FTEQCC, `#define L(x) x:` then `L(lbl)` used
// as a statement is a label (FTEF-18.23), as are `L(lbl )`, a variadic `V(lbl)` and a body
// with a comment before its `:`; with the `:` apart in the body, after `L(lbl/**/)`, after
// `V(lbl )` or with an empty expansion before the `:` it is not
#[test]
fn an_argument_against_a_body_token_reads_as_written_there() {
    let errors = |text: &str| {
        let files = [("a.qc", text)];
        let (mut db, input) = expansion_module(&files, &["a.qc"], Dialect::Fteqcc);
        analysis_codes(&db.analyze_module(&input))
    };
    let label = |define: &str, use_: &str| {
        errors(&format!("{define}\nvoid() f = {{ {use_} goto lbl; }};\n"))
    };
    for (define, use_) in [
        ("#define L(x) x:", "L(lbl)"),
        ("#define L(x) x:", "L(lbl )"),
        ("#define L(x) x/**/:", "L(lbl)"),
        ("#define L(x,y) x y:", "L(,lbl)"),
        ("#define V(...) __VA_ARGS__:", "V(lbl)"),
    ] {
        assert_eq!(label(define, use_), [], "{define} {use_}");
    }
    for (define, use_) in [
        ("#define L(x) x :", "L(lbl)"),
        ("#define L(x) x:", "L(lbl/**/)"),
        ("#define L(x,y) x y:", "L(lbl,)"),
        ("#define V(...) __VA_ARGS__:", "V(lbl )"),
        ("#define E\n#define L lbl E:", "L"),
        ("#define F(a) a\n#define L lbl F():", "L"),
    ] {
        assert!(
            label(define, use_).contains(&Code::E0301),
            "{define} {use_}"
        );
    }
}

/// The code, message and source text of every diagnostic of `text` compiled alone in
/// `dialect`.
fn diagnostics_of(text: &str, dialect: Dialect) -> Vec<(Code, String, String)> {
    let files = [("a.qc", text)];
    let (mut db, input) = expansion_module(&files, &["a.qc"], dialect);
    let analysis = db.analyze_module(&input);
    analysis
        .diagnostics()
        .map(|d| {
            let at = Location {
                file: d.file,
                span: d.diagnostic.span,
            };
            (
                d.diagnostic.code,
                d.diagnostic.message.clone(),
                text_at(&db, at),
            )
        })
        .collect()
}

/// A program's first diagnostic, its code and the source text it covers; `None` for none.
type FirstError = Option<(Code, &'static str)>;

/// A `#` first on its line of the preprocessor's output, each program's first diagnostic in
/// the vanilla and FTEQCC profiles (code and source text), and what id's `qcc` and the pinned
/// FTEQCC report for it (the oracles `cargo xtask oracles build` makes, run on 2026-10-20).
const HASH_FIRST_ON_ITS_LINE: [(&str, FirstError, FirstError); 6] = [
    // qcc: `"#" is not a type`; FTEQCC: "Explicit precompiler usage when not defined foo".
    (
        "/* c */#foo\nvoid() f = #5;\n",
        Some((Code::E0203, "#")),
        Some((Code::E0203, "#")),
    ),
    // qcc: "Bad builtin immediate"; FTEQCC: "Explicit precompiler usage when not defined foo".
    (
        "void() f =\n/* c */#foo;\n",
        Some((Code::E0209, "foo")),
        Some((Code::E0209, "foo")),
    ),
    // Both compile it, with builtin 5.
    ("void() f =\n/* c */#5;\n", None, None),
    // Later in a file, and after a comment that spans lines. qcc: `"#" is not a type`; FTEQCC:
    // "Explicit precompiler usage when not defined foo".
    (
        "float x;\n/* c */#foo\n",
        Some((Code::E0203, "#")),
        Some((Code::E0203, "#")),
    ),
    (
        "/* a\nb */ #foo\n",
        Some((Code::E0203, "#")),
        Some((Code::E0203, "#")),
    ),
    // A `#` a macro's body writes first on a line of the output. FTEQCC: "Explicit precompiler
    // usage when not defined unknown"; id's `qcc` has no macros (QC-9), so the vanilla row is
    // this project's own rule.
    (
        "#define H #\nH foo\n",
        Some((Code::E0203, "H")),
        Some((Code::E0203, "H")),
    ),
];

// spec QC-9.19: a `#` the preprocessor leaves first on its line of the output, after a comment
// at the line's start or from a macro's body, is the `#` token the parser reads, never a
// directive line it drops: both profiles refuse `/* c */#foo` and `void() f =` before
// `/* c */#foo;`, as id's `qcc` and the pinned FTEQCC do, and take `/* c */#5;`, and the
// preprocessor reports nothing of its own (FTEF-14.52)
#[test]
fn a_hash_first_on_its_line_of_the_output_is_code() {
    for (text, vanilla, fteqcc) in HASH_FIRST_ON_ITS_LINE {
        for (dialect, expected) in [(Dialect::Vanilla, vanilla), (Dialect::Fteqcc, fteqcc)] {
            let found = diagnostics_of(text, dialect);
            assert!(
                found.iter().all(|(code, _, _)| *code != Code::E0121),
                "{text:?} {dialect:?}: {found:?}"
            );
            let first = found.first().map(|(code, _, at)| (*code, at.as_str()));
            assert_eq!(first, expected, "{text:?} {dialect:?}: {found:?}");
        }
    }
}

// spec QC-9.19: under FTEQCC an included file's first line is read with no spaces skipped, so
// ` #define N 5` there is no directive (FTEF-14.52) and its `#` is code the parser refuses, as
// the pinned FTEQCC does ("Explicit precompiler usage when not defined define")
#[test]
fn an_indented_hash_on_an_included_file_s_first_line_is_code() {
    let files = [
        ("a.qc", "#include \"b.qc\"\nfloat x;\n"),
        ("b.qc", " #define N 5\n"),
    ];
    let (mut db, input) = expansion_module(&files, &["a.qc"], Dialect::Fteqcc);
    let analysis = db.analyze_module(&input);
    let found: Vec<(Code, FileId, String)> = analysis
        .diagnostics()
        .map(|d| {
            let at = Location {
                file: d.file,
                span: d.diagnostic.span,
            };
            (d.diagnostic.code, d.file, text_at(&db, at))
        })
        .collect();
    assert_eq!(
        found.first(),
        Some(&(Code::E0203, FileId::new(1), "#".to_owned())),
        "{found:?}"
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    // spec QC-9.7: every definition, reference and diagnostic is at a span of a source file,
    // whether the files are resolved as written or through the preprocessor, in either profile.
    #[test]
    fn every_location_is_inside_its_file(files in files(), dialect in dialect()) {
        let mut db = db_of(&files, dialect);
        index_inside(&files, &db.module_index(&ids(&files)))?;
        analysis_inside(&files, &db.analyze_module(&input(&files)))?;
    }

    // spec QC-9.7: any bytes, not only QuakeC's shape, keep every location inside its file.
    #[test]
    fn any_bytes_keep_locations_inside(
        bytes in proptest::collection::vec(any::<u8>(), 0..256),
        dialect in dialect(),
    ) {
        let files = [String::from_utf8_lossy(&bytes).into_owned()];
        let mut db = db_of(&files, dialect);
        index_inside(&files, &db.module_index(&ids(&files)))?;
        analysis_inside(&files, &db.analyze_module(&input(&files)))?;
    }

    // spec QC-12.5: re-resolving after an edit to one file gives the index and analysis that
    // resolving the edited files from scratch gives.
    #[test]
    fn an_edit_then_re_resolution_equals_a_fresh_one(
        files in files(),
        edit in proptest::collection::vec(fragment(), 0..40),
        which in 0usize..3,
        dialect in dialect(),
    ) {
        let which = which.checked_rem(files.len()).unwrap();
        let mut db = db_of(&files, dialect);
        let _ = db.module_index(&ids(&files));
        let _ = db.analyze_module(&input(&files));
        let mut edited = files;
        edited[which] = edit.join(" ");
        db.set_file(
            FileId::new(which),
            PathBuf::from(format!("f{which}.qc")),
            edited[which].as_bytes().to_vec(),
        );
        let mut fresh = db_of(&edited, dialect);
        prop_assert_eq!(db.module_index(&ids(&edited)), fresh.module_index(&ids(&edited)));
        prop_assert_eq!(
            db.analyze_module(&input(&edited)),
            fresh.analyze_module(&input(&edited))
        );
    }
}

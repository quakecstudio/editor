// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-22 Name resolution: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-22.

use qc_diag::Code;
use qc_syntax::Dialect;

use crate::db::Db;
use crate::resolve::ModuleIndex;
use crate::symbol::{DefKind, FileId};
use crate::tests::fixtures::dialect_resolution::{all_codes, error_codes};
use crate::tests::fixtures::expansion::{analysis_codes, expansion_module};
use crate::tests::fixtures::reviewer::fte_module_errors;
use crate::tests::{fte_index_of, index_of};

/// Resolves several files under the FTEQCC dialect, with or without autoprototyping.
fn fte_module(files: &[&str], autoproto: bool) -> ModuleIndex {
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    db.set_autoproto(autoproto);
    let ids: Vec<FileId> = files
        .iter()
        .enumerate()
        .map(|(index, text)| {
            let id = FileId::new(index);
            db.set_file_text(id, text.as_bytes().to_vec());
            id
        })
        .collect();
    ModuleIndex::clone(&db.module_index(&ids))
}

// spec FTE-22.1: a parameter or local shadows a global of the same name, whatever its type,
// and a use in the body is the function's own.
#[test]
fn locals_shadow_globals() {
    let source = "void() light = { };\n\
                  void(vector org, float light) launch = { if (light) org_x = 0; };\n";
    let index = fte_index_of(source);
    assert_eq!(all_codes(&index), Vec::<Code>::new());
    let param = index
        .defs
        .iter()
        .position(|d| d.name == "light" && d.kind == DefKind::Param)
        .unwrap();
    let use_of_light = index
        .refs
        .iter()
        .find(|r| index.defs[r.def.index()].name == "light")
        .unwrap();
    assert_eq!(use_of_light.def.index(), param);
    // Vanilla reuses the global, so another type is a type mismatch (QC-12.3).
    assert_eq!(error_codes(&index_of(source)), [Code::E0205]);
    // A second declaration in one function is still that definition, or a mismatch.
    let twice = fte_index_of("void() f = { local float x; local string x; };\n");
    assert_eq!(error_codes(&twice), [Code::E0205]);
    let same = fte_index_of("void() f = { local float x; local float x; x = 1; };\n");
    assert_eq!(error_codes(&same), Vec::<Code>::new());
}

// spec FTE-22.6: a constant initialised twice with the same value is accepted; another
// constant is "incompatible redeclaration", and a value that is no constant is not compared.
// spec QCD-4.64: "incompatible redeclaration" is `E0363`.
// spec FTEF-17.10: so is an initialiser written differently, and a body is never equal.
#[test]
fn equal_reinitialisation_is_accepted() {
    let index = fte_index_of(
        "float SIGIL_E1 = 1;\nfloat SIGIL_E1 = 1.0;\nstring S = \"a\";\nstring S = \"a\";\n\
         vector V = '1 2 3';\nvector V = '1 2 3';\n",
    );
    assert_eq!(all_codes(&index), Vec::<Code>::new());
    assert_eq!(
        error_codes(&fte_index_of("float A = 1;\nfloat A = 2;\n")),
        [Code::E0363]
    );
    // FTEF-19.58: a constant's name gives its value.
    assert_eq!(
        error_codes(&fte_index_of("float A = 1;\nfloat B = 1;\nfloat A = B;\n")),
        Vec::<Code>::new()
    );
    assert_eq!(
        error_codes(&fte_index_of("float A = 1;\nfloat B = 2;\nfloat A = B;\n")),
        [Code::E0363]
    );
    assert_eq!(
        error_codes(&fte_index_of("float x;\nfloat A = 1;\nfloat A = x;\n")),
        [Code::E0214]
    );
    assert_eq!(
        error_codes(&fte_index_of("void() f = { };\nvoid() f = { };\n")),
        [Code::E0216, Code::E0363]
    );
    assert_eq!(
        error_codes(&index_of("float A = 1;\nfloat A = 1;")),
        [Code::E0206]
    );
}

// spec FTE-22.3: with autoprototyping a body sees every top-level declaration of the module,
// later files included; without it a later declaration is unknown, as in vanilla.
#[test]
fn autoprototyping_sees_later_declarations() {
    let files = [
        "float out;\nvoid() f = { out = CORPSE_FLAG_A; OrbCheckAttack(); };\n",
        "const float CORPSE_FLAG_A = 1;\nvoid() OrbCheckAttack = { };\n",
    ];
    let index = fte_module(&files, true);
    assert_eq!(all_codes(&index), Vec::<Code>::new());
    let without = fte_module(&files, false);
    assert_eq!(error_codes(&without), [Code::E0301, Code::E0301]);
    // Autoprototyping changes only the module index: switching it re-resolves.
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    for (index, text) in files.iter().enumerate() {
        db.set_file_text(FileId::new(index), text.as_bytes().to_vec());
    }
    let ids = [FileId::new(0), FileId::new(1)];
    assert_eq!(error_codes(&db.module_index(&ids)).len(), 2);
    db.set_autoproto(true);
    assert!(error_codes(&db.module_index(&ids)).is_empty());
    let counts = db.counts();
    assert_eq!(counts.parse, 2);
    assert_eq!(counts.module_index, 2);
}

// spec FTE-22.4: with autoprototyping the module is preprocessed twice, so a frame macro a
// later file defines is known to an earlier one.
#[test]
fn autoprototyping_preprocesses_twice() {
    let files = [
        ("a.qc", "float out;\nvoid() f = { out = $LATER; };\n"),
        ("b.qc", "$frame LATER\n"),
    ];
    let (mut db, input) = expansion_module(&files, &["a.qc", "b.qc"], Dialect::Fteqcc);
    let without = db.analyze_module(&input);
    assert!(analysis_codes(&without).contains(&Code::E0106));
    db.set_autoproto(true);
    let with = db.analyze_module(&input);
    // FTEF-18.29: the frame is the first pass's, so the use is stale, a warning.
    assert_eq!(analysis_codes(&with), [Code::W0105]);
}

// spec FTE-22.3: autoprototyping reads the program twice, but a builtin is compared as in one
// reading (FTE-23.17): the pinned FTEQCC with `-Fautoproto` reports "incompatible
// redeclaration" for exactly the second and fourth of these
#[test]
fn reviewer_autoprototyping_compares_builtins_as_one_reading() {
    for (source, redeclared) in [
        ("void() g = #5:ex_a;\nvoid() f = #5:ex_a;\n", false),
        ("void() f = #5:ex_a;\nvoid() f = #5:ex_b;\n", true),
        ("void() f = #5;\nvoid() g = #5:f;\n", false),
        (
            "void() g = #5:ex_a;\nvoid() f = #5:ex_a;\nvoid() f = #5:ex_a;\n",
            true,
        ),
        ("void() f = :ex_a;\nvoid() f = #0:ex_a;\n", false),
    ] {
        let expected = if redeclared {
            vec![(0, qc_diag::Code::E0363)]
        } else {
            vec![]
        };
        assert_eq!(fte_module_errors(&[source], true), expected, "{source}");
    }
}

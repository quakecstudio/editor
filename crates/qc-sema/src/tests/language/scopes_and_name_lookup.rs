// SPDX-License-Identifier: GPL-3.0-or-later

//! QC-12 Scopes and name lookup: the tests that pin `docs/spec/language.md`, section QC-12.

use std::fmt::Write as _;

use qc_diag::Code;
use qc_syntax::Dialect;

use crate::lower::lower_file;
use crate::resolve::{ResolveOptions, resolve_module};
use crate::symbol::{DefId, DefKind, FileId};
use crate::tests;
use crate::tests::fixtures::resolution::unknown_values;
use crate::tests::{fte_index_of, index_of, module_index_of, nth_offset};

// spec QC-12.5: go-to-definition from a use jumps to the definition's name.
#[test]
fn goto_definition_from_use() {
    let source = "float health;\nvoid() f = { health = 1; };";
    let index = index_of(source);
    // The use of `health` is its second occurrence.
    let use_offset = nth_offset(source, "health", 1);
    let (_, location) = index
        .definition_at(FileId::new(0), use_offset)
        .expect("a definition");
    // It jumps to the declaration, the first occurrence.
    assert_eq!(location.span.start, nth_offset(source, "health", 0));
}

// spec QC-12.2: go-to-definition from a definition's own name resolves to itself.
#[test]
fn goto_definition_from_declaration() {
    let source = "float health;";
    let index = index_of(source);
    let decl_offset = nth_offset(source, "health", 0);
    let (def, location) = index
        .definition_at(FileId::new(0), decl_offset)
        .expect("a definition");
    assert_eq!(index.def(def).unwrap().name, "health");
    assert_eq!(location.span.start, decl_offset);
}

// spec QC-12.5: find-references lists every use of a definition.
#[test]
fn find_references_lists_all_uses() {
    let source = "float n;\nvoid() f = { n = 1; n = n + 1; };";
    let index = index_of(source);
    let decl_offset = nth_offset(source, "n", 0);
    let (def, _) = index
        .definition_at(FileId::new(0), decl_offset)
        .expect("a definition");
    // Uses of n in the body: `n = 1`, `n = n + 1` -> three uses.
    let without_decl = index.references(def, false);
    assert_eq!(without_decl.len(), 3);
    // With the declaration, four locations, the declaration first.
    let with_decl = index.references(def, true);
    assert_eq!(with_decl.len(), 4);
    assert_eq!(with_decl[0].span.start, decl_offset);
}

// spec QC-12.4: find-references does not confuse same-named locals of two functions.
#[test]
fn find_references_respects_function_scope() {
    let source = "void() f = { local float t; t = 1; };\nvoid() g = { local float t; t = 2; };";
    let index = index_of(source);
    // The `t` of f: the name in its `local float t;`. Search from after "float " to avoid
    // the `t` inside the word "float".
    let f_local_decl = nth_offset(source, "local float t", 0) + "local float ".len();
    let (f_def, _) = index
        .definition_at(FileId::new(0), f_local_decl)
        .expect("f's t");
    let f_refs = index.references(f_def, false);
    // Only f's body uses t once (`t = 1`), which must be before g's local declaration.
    assert_eq!(f_refs.len(), 1);
    assert!(f_refs[0].span.start < nth_offset(source, "local float t", 1));
}

// spec QC-12.3: a use of a name that a local reused resolves to the global.
#[test]
fn use_of_reused_global_resolves_to_global() {
    let source = "float x;\nvoid() f = { local float x; x = 1; };";
    let index = index_of(source);
    let decl_offset = nth_offset(source, "x", 0);
    let (global_def, _) = index
        .definition_at(FileId::new(0), decl_offset)
        .expect("the global x");
    // The use `x = 1` resolves to the same global.
    let use_offset = nth_offset(source, "x", 2);
    let (used_def, _) = index
        .definition_at(FileId::new(0), use_offset)
        .expect("the use of x");
    assert_eq!(used_def, global_def);
}

// A position that is on no symbol returns nothing, without panicking.
#[test]
fn position_on_no_symbol() {
    let source = "float health;";
    let index = index_of(source);
    // Offset 0 is on `float`, not a name; and far past the end is nothing.
    assert!(
        index
            .definition_at(FileId::new(0), source.len() + 100)
            .is_none()
    );
}

// spec QC-12.5: a name covers every byte from its first to its last, and not the byte after
// it, nor a keyword before it, nor a position in another file of the module.
#[test]
fn a_name_covers_exactly_its_own_bytes() {
    let source = "float health;\nvoid() f = { health = 1; };";
    let index = tests::module_index_of(&[source, "float other;"]);
    let decl = nth_offset(source, "health", 0);
    let use_ = nth_offset(source, "health", 1);
    for offset in [decl, decl + 3, decl + 5, use_ + 3, use_ + 5] {
        let (def, _) = index
            .definition_at(FileId::new(0), offset)
            .expect("on health");
        assert_eq!(index.def(def).unwrap().name, "health", "at {offset}");
    }
    for offset in [0, decl + 6, use_ + 6] {
        assert!(
            index.definition_at(FileId::new(0), offset).is_none(),
            "at {offset}"
        );
    }
    assert!(index.definition_at(FileId::new(1), use_).is_none());
    let (other, _) = index.definition_at(FileId::new(1), 6).expect("on other");
    assert_eq!(index.def(other).unwrap().name, "other");
    assert!(index.references(DefId::new(99), true).is_empty());
}

// spec QC-12.1, QC-12.2: two scopes; the definition list is in declaration order and a
// parameter or local of a function belongs to that function.
#[test]
fn params_and_locals_belong_to_their_function() {
    let index = index_of("void(float p) f = { local float l; };");
    let func = index.defs.iter().position(|d| d.name == "f").unwrap();
    let param = index.defs.iter().find(|d| d.name == "p").unwrap();
    let local = index.defs.iter().find(|d| d.name == "l").unwrap();
    assert_eq!(param.kind, DefKind::Param);
    assert_eq!(local.kind, DefKind::Local);
    assert_eq!(param.owner, Some(DefId::new(func)));
    assert_eq!(local.owner, Some(DefId::new(func)));
}

// spec QC-12.3, QCD-7.3: a local that names a global declared before it reuses the global
// and warns; it does not create a new definition.
#[test]
fn local_reuses_earlier_global() {
    let source = "float x;\nvoid() f = { local float x; x = 1; };";
    let index = index_of(source);
    // No new definition named x inside f: only the one global x.
    let xs: Vec<_> = index.defs.iter().filter(|d| d.name == "x").collect();
    assert_eq!(xs.len(), 1);
    assert_eq!(xs[0].kind, DefKind::Global);
    // The warning is raised.
    assert!(
        index
            .diagnostics
            .iter()
            .any(|d| d.diagnostic.code == Code::W0201)
    );
}

// spec QC-12.3: a parameter that names an earlier global reuses it.
#[test]
fn parameter_reuses_earlier_global() {
    let index = index_of("float x;\nvoid(float x) f = { x = 1; };");
    let xs: Vec<_> = index.defs.iter().filter(|d| d.name == "x").collect();
    assert_eq!(xs.len(), 1);
    assert_eq!(xs[0].kind, DefKind::Global);
}

// spec QC-12.4: a local of one function is invisible to another; two functions may use the
// same local name independently.
#[test]
fn locals_are_private_to_their_function() {
    let source = "void() f = { local float t; t = 1; };\nvoid() g = { local float t; t = 2; };";
    let index = index_of(source);
    let ts: Vec<_> = index.defs.iter().filter(|d| d.name == "t").collect();
    assert_eq!(ts.len(), 2);
    assert!(ts.iter().all(|d| d.kind == DefKind::Local));
    // No diagnostics: each `t` resolves to its own function's local.
    assert!(index.diagnostics.is_empty());
}

// spec QC-12.5, QCD-4.1: a name with no definition in scope is "Unknown value".
#[test]
fn unknown_name_is_e0301() {
    let index = index_of("void() f = { zz = 1; };");
    assert!(
        index
            .diagnostics
            .iter()
            .any(|d| d.diagnostic.code == Code::E0301)
    );
}

// spec QC-12.5: a function body sees only definitions made before it; a global declared
// after a function is not visible inside it.
#[test]
fn body_sees_only_earlier_definitions() {
    // `later` is declared after f, so f cannot see it.
    let index = index_of("void() f = { later = 1; };\nfloat later;");
    assert!(
        index
            .diagnostics
            .iter()
            .any(|d| d.diagnostic.code == Code::E0301)
    );
}

// spec QC-12.5: a global declared before a function is visible in it.
#[test]
fn body_sees_earlier_global() {
    let index = index_of("float early;\nvoid() f = { early = 1; };");
    assert!(index.diagnostics.is_empty());
}

// spec QC-12.5: every part of an `if`, `if`-`else`, `while` and `do`-`while` statement and a
// `return` value names values, resolved in source order.
#[test]
fn statement_parts_are_resolved() {
    assert_eq!(
        unknown_values(
            "float() f = {\n\tif (u1) u2 = 1; else u3 = 1;\n\twhile (u4) u5 = 2;\n\
             \tdo u6 = 3; while (u7);\n\tif (u8) return u9;\n\treturn;\n};\n"
        ),
        ["u1", "u2", "u3", "u4", "u5", "u6", "u7", "u8", "u9"]
            .map(|name| format!("Unknown value \"{name}\""))
    );
}

// spec QC-12.5: in vanilla the name after `.` is a name used as a value, so a field name with
// no definition is "Unknown value", even one FTEQCC would read as a vector member.
#[test]
fn a_vanilla_field_selector_is_a_value() {
    assert_eq!(
        unknown_values("entity e;\nvoid() f = { e.x = 1; };\n"),
        ["Unknown value \"x\""]
    );
}

// spec QC-12.5: in vanilla `autocvar` is an ordinary name, so every argument of a call of it
// is a value that must be defined.
#[test]
fn a_vanilla_autocvar_call_resolves_every_argument() {
    assert_eq!(
        unknown_values(
            "float(float a, float b) autocvar = #1;\nvoid() f = { autocvar(nope, 1); };\n"
        ),
        ["Unknown value \"nope\""]
    );
}

// spec QC-12.5: resolution follows the dialect it is asked for: under vanilla a scoped name
// lowered from FTEQCC source is looked up by its name alone, so `super::` excuses nothing.
#[test]
fn vanilla_resolution_reads_a_scoped_name_as_its_name() {
    let parse = qc_syntax::parse_with(b"void() f = { super::nothing(); };\n", Dialect::Fteqcc);
    let lowered = lower_file(&parse, Dialect::Fteqcc, crate::FileId::new(0));
    let index = resolve_module(&[lowered], ResolveOptions::default());
    let messages: Vec<_> = index
        .diagnostics
        .iter()
        .map(|d| d.diagnostic.message.as_str())
        .collect();
    assert_eq!(messages, ["Unknown value \"super::nothing\""]);
}

// spec QC-12.5: go-to-definition covers a use's bytes `[start, end)`: the first and last byte
// of the name hit, the byte before and the byte after do not
#[test]
fn reviewer_goto_definition_covers_exactly_the_name() {
    let source = "float health;\nvoid() f = { health = 1; };";
    let index = index_of(source);
    let start = nth_offset(source, "health", 1);
    let end = start + "health".len();
    let decl = nth_offset(source, "health", 0);
    for offset in [start, end - 1] {
        let (_, location) = index.definition_at(FileId::new(0), offset).unwrap();
        assert_eq!(location.span.start, decl, "{offset}");
    }
    assert!(index.definition_at(FileId::new(0), start - 1).is_none());
    assert!(index.definition_at(FileId::new(0), end).is_none());
}

// spec QC-12.5: a position is looked up in its own file only: the same offset in another
// file of the module does not hit a use or a definition of the first
#[test]
fn reviewer_goto_definition_is_per_file() {
    let first = "float health;\nvoid() f = { health = 1; };";
    let second = "void() g = { };";
    let index = module_index_of(&[first, second]);
    let offset = nth_offset(first, "health", 1);
    assert!(index.definition_at(FileId::new(0), offset).is_some());
    assert!(index.definition_at(FileId::new(1), offset).is_none());
}

// spec QC-12.1: a function with 2000 locals resolves each use to its own local, with no
// diagnostic, under both profiles
#[test]
fn reviewer_many_locals_each_resolve_to_their_own() {
    let n = 2000;
    let mut body = String::new();
    for i in 0..n {
        _ = writeln!(body, "local float l{i};");
    }
    for i in 0..n {
        _ = writeln!(body, "l{i} = {i};");
    }
    let source = format!("void() f = {{\n{body}}};\n");
    for index in [index_of(&source), fte_index_of(&source)] {
        assert!(index.diagnostics.is_empty(), "{:?}", index.diagnostics);
        for i in [0, 1000, n - 1] {
            let name = format!("l{i}");
            let use_at = nth_offset(&source, &format!("{name} ="), 0);
            let (def, _) = index.definition_at(FileId::new(0), use_at).unwrap();
            assert_eq!(index.def(def).unwrap().name, name);
        }
    }
}

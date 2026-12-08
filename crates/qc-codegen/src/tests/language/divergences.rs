// SPDX-License-Identifier: GPL-3.0-or-later

//! QC-27 Divergences from id's qcc: the tests that pin `docs/spec/language.md`, section QC-27.

use std::path::PathBuf;

use qc_sema::{Db, FileId, ModuleInput};

use crate::compile_module;
use crate::ir::{Effect, Name, StatementIndex};
use crate::tests::fixtures::body_statements::Module;
use crate::tests::string;

// spec QC-27.11, QC-11.10, QC-18.6: a vanilla body leaves an earlier field load as it is
// before a plain name's assignment, initialises a local once as a global is, and reads a call's
// value from the return global
#[test]
fn a_vanilla_body_keeps_qcc_quirks_it_follows() {
    let source = "entity e; .float fl; float a; float() g; \
        void() t = { e.fl; a = 2; };\
        void() u = { local float x = 1; a = x; };\
        void() w = { a = g() + g(); };";
    let index = Module::vanilla(source);
    let def = |name: &str| index.id(name);
    let t = &index.code(def("t"));
    assert_eq!(
        t.statements().iter().map(|s| s.op).collect::<Vec<_>>(),
        [
            qc_progs::Op::LoadF,
            qc_progs::Op::StoreF,
            qc_progs::Op::Done
        ]
    );
    let u = &index.code(def("u"));
    assert!(
        u.effects()
            .iter()
            .any(|(_, effect)| matches!(effect, Effect::Constant(_)))
    );
    let w = &index.code(def("w"));
    let add = w
        .statements()
        .iter()
        .find(|s| s.op == qc_progs::Op::AddF)
        .unwrap();
    assert_eq!((add.a, add.b), (Some(Name::Return), Some(Name::Return)));
}

// spec QC-27.19: each generated statement is recorded at the source statement the compiler was
// reading, the body's `DONE` at the last one, and a state header before any at none (the
// function's name)
#[test]
fn a_generated_body_records_each_statements_origin() {
    let source = "float k; void() n; void() t = [1, n] { k = 1;\n  k = k * 2; };";
    let index = Module::fteqcc(source);
    let t = index.id("t");
    let body = &index.code(t);
    let first = source.find("k = 1").unwrap();
    let second = source.find("k = k * 2").unwrap();
    let origins: Vec<_> = (0_u32..)
        .take(body.statements().len())
        .map(|i| body.origin(StatementIndex::new(i)))
        .collect();
    assert_eq!(origins, [None, Some(first), Some(second), Some(second)]);
}

// spec QC-27.19: every statement has the line of the source statement it was emitted for, a
// LNO-3.1: a statement from an included file has the line in that file, counted from that
// file's own text, not the including file's; statements from the two files interleave.
#[test]
fn an_included_files_statements_map_to_its_own_lines() {
    let mut db = Db::new();
    db.set_dialect(qc_syntax::Dialect::Fteqcc);
    let main = "#include \"defs.qc\"\nvoid() h =\n{\n\ta = 2;\n};\n";
    let defs = "float a;\n\nvoid() f =\n{\n\ta = 1;\n\n\ta = 3;\n};\n";
    for (i, (name, text)) in [("t.qc", main), ("defs.qc", defs)].into_iter().enumerate() {
        db.set_file(
            FileId::new(i),
            PathBuf::from(name),
            text.as_bytes().to_vec(),
        );
    }
    let input = ModuleInput {
        compiled: vec![FileId::new(0)],
        ..ModuleInput::default()
    };
    let compiled = compile_module(&mut db, &input, |_| "t.qc".to_owned()).unwrap();
    let p = &compiled.progs;
    let lno = &compiled.lno;
    let first = |name: &str| {
        let f = p
            .functions
            .iter()
            .find(|f| string(p, f.s_name) == name)
            .unwrap();
        usize::try_from(f.first_statement).unwrap()
    };
    let f = first("f");
    assert_eq!(&lno.lines[f..f + 3], [5, 7, 7], "defs.qc's own lines");
    let h = first("h");
    assert_eq!(&lno.lines[h..h + 2], [4, 4], "t.qc's own lines");
}

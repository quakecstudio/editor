// SPDX-License-Identifier: GPL-3.0-or-later

//! Reacc's syntax under FTEQCC's `-Facc` (FTEF-35): each program was compiled with the pinned
//! FTEQCC (`fteqcc -Tid -Facc`), and its progs read as these tests read ours.

use std::path::PathBuf;

use qc_preproc::CommandLine;
use qc_progs::ProgsFile;
use qc_sema::{Db, FileId, ModuleInput};

use super::{body, function, global, st, string, words};
use crate::{CompileError, Compiled, compile_module};
use qc_progs::opcode::Opcode;

/// `t.qc` compiled under the FTEQCC profile with `-Facc`.
fn reacc(source: &str) -> Result<Compiled, CompileError> {
    let mut db = Db::new();
    db.set_dialect(qc_syntax::Dialect::Fteqcc);
    db.set_file(
        FileId::new(0),
        PathBuf::from("t.qc"),
        source.as_bytes().to_vec(),
    );
    let input = ModuleInput {
        compiled: vec![FileId::new(0)],
        command_line: CommandLine::new(&["-Facc"]),
        ..ModuleInput::default()
    };
    compile_module(&mut db, &input, |_| "t.qc".to_owned())
}

/// The messages of a reacc program that must fail.
fn messages(source: &str) -> Vec<String> {
    match reacc(source) {
        Ok(_) => panic!("{source:?} compiled"),
        Err(CompileError::Diagnostics(diagnostics)) => diagnostics
            .into_iter()
            .filter(|d| d.diagnostic.code.severity() == qc_diag::Severity::Error)
            .map(|d| d.diagnostic.message)
            .collect(),
        Err(other) => panic!("{other:?}"),
    }
}

/// The type bits of the global definition `name`, `DEF_SAVEGLOBAL` included.
fn gdef_type(progs: &ProgsFile, name: &str) -> u32 {
    progs
        .global_defs
        .iter()
        .find(|d| string(progs, d.s_name) == name)
        .map_or_else(|| panic!("no global {name}"), |d| d.type_bits)
}

/// The field definition named `name`'s type bits, if the progs writes one.
fn fdef_type(progs: &ProgsFile, name: &str) -> Option<u32> {
    progs
        .field_defs
        .iter()
        .find(|d| string(progs, d.s_name) == name)
        .map(|d| d.type_bits)
}

/// `DEF_SAVEGLOBAL`.
const SAVED: u32 = 1 << 15;

/// The progs of a reacc program that must compile.
fn progs(source: &str) -> ProgsFile {
    match reacc(source) {
        Ok(compiled) => compiled.progs,
        Err(error) => panic!("{source:?}: {error:?}"),
    }
}

// spec FTEF-35.2: under `acc` a `|` in a string is a line break, written with no mask
#[test]
fn a_pipe_in_a_string_is_a_line_break() {
    let out = progs("string s = \"a|b\";\nvoid() f = {};\n");
    assert!(out.strings.windows(4).any(|w| w == b"a\nb\0"));
    let plain = super::fte_progs("string s = \"a|b\";\nvoid() f = {};\n");
    assert!(plain.strings.windows(4).any(|w| w == b"a|b\0"));
}

// spec FTEF-35.4: a `var` block's lines are saved globals of the type each word names, a
// `real`'s and a `vector`'s numbers their words; a `function` block's names are `void()`s
#[test]
fn a_var_block_defines_globals() {
    let out = progs(
        "void() main = {};\nvar a : real = 3;\nvar v : vector = [1 2 3];\no : object;\n\
         s : string;\np : pfunc; system;\nfunction f1;\nf2;\n",
    );
    // Each read from the pinned FTEQCC's progs of the same source.
    assert_eq!(gdef_type(&out, "a"), SAVED | 2);
    assert_eq!(gdef_type(&out, "v"), SAVED | 3);
    assert_eq!(gdef_type(&out, "o"), SAVED | 4);
    assert_eq!(gdef_type(&out, "s"), SAVED | 1);
    assert_eq!(gdef_type(&out, "p"), SAVED | 6);
    assert_eq!(gdef_type(&out, "f1"), SAVED | 6);
    assert_eq!(gdef_type(&out, "f2"), SAVED | 6);
    assert_eq!(words(&out, global(&out, "a"), 1), [3.0f32.to_bits()]);
    let v = [1.0f32, 2.0, 3.0].map(f32::to_bits);
    assert_eq!(words(&out, global(&out, "v"), 3), v);
}

// spec FTEF-35.4: a line of a `var` block whose type is no reacc word is "Bad type"; a value
// that is no number is refused (FTEF-35.10)
#[test]
fn a_var_line_needs_a_reacc_type() {
    assert!(messages("var a : float;\n").iter().any(|m| m == "Bad type"));
    assert!(
        messages("var a : real = b;\n")
            .iter()
            .any(|m| m.contains("is no number"))
    );
}

// spec FTEF-35.5: `objdata` defines `end_sys_globals`, and its lines are fields; `var` or
// `objdata` after it defines `end_sys_fields`
#[test]
fn objdata_defines_fields() {
    let out = progs(
        "void() main = {};\nobjdata\nfl : real;\nfv : vector;\nvar b : string;\n\
         void() g = { b = \"x\"; };\n",
    );
    assert_eq!(fdef_type(&out, "fl"), Some(2));
    assert_eq!(fdef_type(&out, "fv"), Some(3));
    assert_eq!(gdef_type(&out, "fl") & !SAVED, 5);
    assert_eq!(gdef_type(&out, "end_sys_globals") & !SAVED, 0);
    assert_eq!(gdef_type(&out, "end_sys_fields") & !SAVED, 0);
    assert_eq!(gdef_type(&out, "b") & !SAVED, 1);
    let order: Vec<String> = out
        .global_defs
        .iter()
        .map(|d| string(&out, d.s_name))
        .filter(|n| n.starts_with("end_sys") || n == "fl" || n == "b")
        .collect();
    assert_eq!(order, ["end_sys_globals", "fl", "end_sys_fields", "b"]);
}

// spec FTEF-35.3: `CodeSys N;` forces the header's CRC; a second is "progs crc was already
// specified - only one is allowed"
#[test]
fn code_sys_forces_the_crc() {
    let out = progs("CodeSys 4660;\nvoid() main = {};\n");
    assert_eq!(out.crc, 4660);
    let twice = messages("CodeSys 1;\nCodeSys 2;\nvoid() main = {};\n");
    assert_eq!(
        twice,
        ["progs crc was already specified - only one is allowed"]
    );
}

// spec FTEF-12.5: `#forcecrc` and `#pragma forcecrc` set the CRC whatever it was, so a
// `CodeSys` after either is refused
#[test]
fn forcecrc_forces_the_crc() {
    assert_eq!(progs("#forcecrc 77\nvoid() main = {};\n").crc, 77);
    assert_eq!(progs("#pragma forcecrc 78\nvoid() main = {};\n").crc, 78);
    assert_eq!(
        progs("#pragma forcecrc 1\n#forcecrc 79\nvoid() main = {};\n").crc,
        79
    );
    assert_eq!(
        messages("#forcecrc 3\nCodeSys 4;\nvoid() main = {};\n"),
        ["progs crc was already specified - only one is allowed"]
    );
    assert_eq!(progs("#forcecrc 0\nCodeSys 9;\nvoid() main = {};\n").crc, 9);
    // 0 forces nothing.
    let plain = super::fte_progs("void() main = {};\n");
    assert_eq!(progs("#forcecrc 0\nvoid() main = {};\n").crc, plain.crc);
}

// spec FTEF-35.7: `TYPE function NAME(params);` then `#N` or `:N` is builtin N, and `external
// N;` a record whose first statement is N; each record has no parameters or locals, and its
// definition, of the base type and not saved, holds the number of records after its own
#[test]
fn a_reacc_function_is_a_record() {
    let out = progs(
        "void() main;\nfloat function bt(x : float; y : vector); #7\n\
         void function ex(); external 12;\nstring function co(...); :3\n\
         void function ii(arg; vect; z : void); #4i\n\
         void() main = { local float q; q = bt; };\n",
    );
    // Read from the pinned FTEQCC's progs of the same source.
    let bt = function(&out, "bt");
    assert_eq!(
        (bt.first_statement, bt.parm_start, bt.locals, bt.numparms),
        (-7, 0, 0, 0)
    );
    assert_eq!(function(&out, "ex").first_statement, 12);
    assert_eq!(function(&out, "co").first_statement, -3);
    assert_eq!(function(&out, "ii").first_statement, -4);
    assert_eq!(gdef_type(&out, "bt"), 2);
    let record = out
        .functions
        .iter()
        .position(|f| string(&out, f.s_name) == "bt")
        .unwrap();
    assert_eq!(
        words(&out, global(&out, "bt"), 1),
        [u32::try_from(record + 1).unwrap()]
    );
}

// spec FTEF-35.10: a reacc function with a body is refused; a builtin number that is not whole
// is "Bad builtin immediate"
#[test]
fn a_reacc_function_needs_a_number() {
    assert!(
        messages("void function f(); { }\n")
            .iter()
            .any(|m| m.contains("body is not read"))
    );
    for bad in [
        "void function f(); #1.5\n",
        "void function f(); external 3i;\n",
    ] {
        assert!(
            messages(bad).iter().any(|m| m == "Bad builtin immediate"),
            "{bad}"
        );
    }
}

// spec FTEF-35.6: a reacc type word no type has the name of gives its type and is read again,
// as the definition's name
#[test]
fn a_reacc_type_word_names_its_definition() {
    let out = progs("REAL, b;\nvoid() main = { REAL = 4; b = 2; };\n");
    assert_eq!(gdef_type(&out, "REAL"), SAVED | 2);
    assert_eq!(gdef_type(&out, "b"), SAVED | 2);
    // `if (flag_acc && !stricmp("Void", name)) type = type_void;`
    let out = progs("VOID, c;\nvoid() main = {};\n");
    assert_eq!(gdef_type(&out, "VOID"), SAVED);
    assert_eq!(gdef_type(&out, "c"), SAVED);
    // So `Void function` is `void Void`, and `function` the next name.
    let errors = messages("Void function f(); #1\n");
    assert!(
        errors.iter().any(|m| m == "\"(\" - not a name"),
        "{errors:?}"
    );
}

// spec FTEF-35.8: `exit;` is an `OP_DONE`
#[test]
fn exit_is_done() {
    let out = progs("void() main = { exit; };\n");
    let start = usize::try_from(function(&out, "main").first_statement).unwrap();
    let done = st(Opcode::Done, 0, 0, 0);
    assert_eq!(out.statements[start..start + 2], [done, done]);
    // With `acc` off `exit` is a name.
    let off = super::errors_fteqcc("void() main = { exit; };\n");
    assert!(off.iter().any(|m| m.contains("exit")), "{off:?}");
}

// spec FTEF-35.9: a vector's components under `acc` are three terms, commas between them
// optional
#[test]
fn a_vector_is_three_terms() {
    let out = progs("vector q;\nvoid() main = { q = [1, 2 3]; };\n");
    let main = body(&out, "main");
    assert_eq!(main.len(), 2);
    assert_eq!(main[0].op, u32::from(Opcode::StoreV.number()));
}

// spec FTEF-35.9: only the commas after the first two terms are read, so one after the third
// is "expected ], found ," (the pinned FTEQCC's message for the same source)
#[test]
fn a_comma_after_a_vectors_third_term_is_refused() {
    let errors = messages("vector q;\nvoid() main = { q = [1 2 3,]; };\n");
    assert_eq!(errors, ["expected ], found ,"]);
}

// spec FTEF-35.5: an `objdata` line takes no value, so `=` after its type is "expected ;,
// found =" (the pinned FTEQCC's message for the same source)
#[test]
fn an_objdata_line_takes_no_value() {
    let errors = messages("void() main = {};\nobjdata\nfl : real = 3;\n");
    assert_eq!(errors, ["expected ;, found ="]);
}

// spec FTEF-35.4: after an error in a `var` line, the missing `]` or the `;` after `system`,
// FTEQCC reads on to the `;`, so the error is the line's only one (the pinned FTEQCC's
// messages for the same sources)
#[test]
fn a_var_lines_error_is_its_only_one() {
    let errors = messages("void() main = {};\nvar v : vector = [1 2 3 4];\nfloat y;\n");
    assert_eq!(errors, ["expected ], found 4"]);
    let errors = messages("void() main = {};\nvar p : pfunc; system = 3;\nfloat z;\n");
    assert_eq!(errors, ["expected ;, found ="]);
}

// spec FTEF-35.6: with `acc` off a reacc type word is no type; after another definition it is
// still the word after the type that names the definition
#[test]
fn a_reacc_type_word_needs_acc() {
    assert!(!super::errors_fteqcc("REAL, b;\nvoid() main = {};\n").is_empty());
    let out = progs("float x;\nREAL, b;\nvoid() main = { x = 1; REAL = 4; b = 2; };\n");
    assert_eq!(gdef_type(&out, "REAL"), SAVED | 2);
    assert_eq!(gdef_type(&out, "b"), SAVED | 2);
}

// spec FTEF-35.4: a body's definition reads `CodeSys` and `objdata` as a file-level one does;
// `objdata` there makes the next file-level line a field, and writes no `end_sys_globals`
// record (each read from the pinned FTEQCC's progs of the same source)
#[test]
fn a_bodys_definition_reads_the_reacc_words() {
    let out = progs("void() main = { local objdata float x; x = 1; };\nfl : real;\n");
    assert_eq!(fdef_type(&out, "fl"), Some(2));
    assert_eq!(gdef_type(&out, "fl") & !SAVED, 5);
    assert_eq!(gdef_type(&out, "x"), 2);
    assert!(
        out.global_defs
            .iter()
            .all(|d| string(&out, d.s_name) != "end_sys_globals")
    );
    assert_eq!(progs("void() main = { local CodeSys 7; };\n").crc, 7);
    // `if (!pr_scope)`: a block's line is read only at file level, so in a body it is a
    // definition whose type is its name, refused (FTEQCC's message is "\"fl\" is not a type").
    assert!(!messages("void() main = { local objdata fl : real; };\n").is_empty());
}

// spec FTEF-35.1: with `acc` off, `__function` is reacc's `function`, and `__exit` its `exit`
#[test]
fn underscored_reacc_keywords_need_no_acc() {
    let out = super::fte_progs("float __function f(); #3\nvoid() main = { __exit; };\n");
    assert_eq!(function(&out, "f").first_statement, -3);
    let start = usize::try_from(function(&out, "main").first_statement).unwrap();
    let done = st(Opcode::Done, 0, 0, 0);
    assert_eq!(out.statements[start..start + 2], [done, done]);
}

/// The files `files`, in order, compiled under the FTEQCC profile with `-Facc`.
fn reacc_files(files: &[(&str, &str)]) -> ProgsFile {
    let mut db = Db::new();
    db.set_dialect(qc_syntax::Dialect::Fteqcc);
    let mut compiled = Vec::new();
    for (index, (name, text)) in files.iter().enumerate() {
        let id = FileId::new(index);
        db.set_file(id, PathBuf::from(name), text.as_bytes().to_vec());
        compiled.push(id);
    }
    let input = ModuleInput {
        compiled,
        command_line: CommandLine::new(&["-Facc"]),
        ..ModuleInput::default()
    };
    match compile_module(&mut db, &input, |id| files[id.index()].0.to_owned()) {
        Ok(compiled) => compiled.progs,
        Err(error) => panic!("{error:?}"),
    }
}

// spec FTEF-35.4: the block holds into the next file, from the start of the module
#[test]
fn a_block_holds_into_the_next_file() {
    let out = reacc_files(&[
        ("a.qc", "objdata\nfl : real;\n"),
        ("b.qc", "fm : vector;\nvoid() main = {};\n"),
    ]);
    assert_eq!(fdef_type(&out, "fl"), Some(2));
    assert_eq!(fdef_type(&out, "fm"), Some(3));
}

// spec FTEF-35.7: after `typedef` a reacc function defines nothing and its `;` ends it, so a
// builtin number after it starts the next definition
#[test]
fn a_typedef_reads_only_the_header() {
    let out = progs("typedef float function tf(x : float);\nvoid() main = {};\n");
    assert!(out.functions.iter().all(|f| string(&out, f.s_name) != "tf"));
    assert!(
        out.global_defs
            .iter()
            .all(|d| string(&out, d.s_name) != "tf")
    );
    assert_eq!(
        messages("typedef float function tf(); #5\nvoid() main = {};\n"),
        ["\"#\" is not a type"]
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

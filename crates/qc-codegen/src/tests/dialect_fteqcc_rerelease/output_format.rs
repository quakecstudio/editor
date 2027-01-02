// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-24 The output format: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-24.

use qc_progs::opcode::Opcode;
use qc_progs::{ProgsFile, Statement};
use qc_types::Slot;

use crate::tests::{body, compile_fteqcc, fte_progs, global};
use crate::write::{Fte32Reason, wrap_short_operands};

// spec FTE-24.1: more than 65530 globals make FTEQCC's program the 32-bit layout
#[test]
fn a_program_of_many_globals_is_32_bit() {
    let p = fte_progs("float big[65531];\nvoid() t = {};\n");
    assert_eq!(p.format, qc_progs::Format::Fte32);
    assert!(qc_progs::write(&p).is_ok());
    assert_eq!(fte_progs("void() t = {};\n").format, qc_progs::Format::V6);
}

// spec FTE-24.2: a global past 32767 in a version 6 program is its operand's low 16 bits
#[test]
fn a_global_past_32767_is_its_low_bits_in_version_6() {
    let p = fte_progs("float big[40000];\nfloat x;\nvoid() t = { x = 1; };\n");
    assert_eq!(p.format, qc_progs::Format::V6);
    let x = global(&p, "x");
    assert!(x > 0x8000);
    let store = body(&p, "t")[0];
    assert_eq!(store.b, x.wrapping_sub(0x1_0000));
    assert!(qc_progs::write(&p).is_ok());
}

// spec FTE-24.3: an FTE target writes version 7 in the 16-bit layout, an opcode beyond id's by its
// FTE number; the standard target keeps version 6
#[test]
fn an_fte_target_writes_version_7_with_fte_opcodes() {
    let fte = compile_fteqcc("#pragma target fte\nint a;\nvoid() f = { a = 2; };\n").unwrap();
    assert_eq!(fte.progs.format, qc_progs::Format::Fte16);
    let store_i = u32::try_from(qc_progs::Op::StoreI.number()).unwrap();
    assert!(fte.progs.statements.iter().any(|s| s.op == store_i));
    let standard = compile_fteqcc("float a;\nvoid() f = { a = 2; };\n").unwrap();
    assert_eq!(standard.progs.format, qc_progs::Format::V6);
}

// spec FTE-24.7: the `extern` functions a statement reads, or that are `__used`, are named in the
// file, in the order they are first declared
#[test]
fn an_fte_program_names_the_extern_functions_it_uses() {
    let source = "#pragma target fte\n\
        extern void(float x) called;\nextern void(float x) never;\n\
        __used extern void(float x) forced;\nextern float(string s) taken;\n\
        extern void() dropped;\nextern void() unreached;\nextern void(float x) initial;\n\
        var void(float x) g = initial;\nvoid() own = {};\n\
        void() f = { float(string s) t; t = taken; t(\"a\"); called(1); own(); g(1);\n\
        if (0) dropped(); return; unreached(); };\n";
    let fte = compile_fteqcc(source).unwrap().progs;
    let names = ["called", "forced", "taken", "unreached"].map(|n| n.as_bytes().to_vec());
    assert_eq!(fte.fte.bodyless_functions, names);
    let bytes = qc_progs::write(&fte).unwrap();
    let read = qc_progs::Progs::read_with(&bytes, qc_progs::ReadOptions::UNCHECKED).unwrap();
    assert!(
        read.bodyless_functions()
            .eq(names.iter().map(Vec::as_slice))
    );
}

fn with_statement(statement: Statement) -> ProgsFile {
    ProgsFile {
        statements: vec![Statement::default(), statement],
        ..ProgsFile::default()
    }
}

// spec FTE-24.1: FTEQCC writes the 32-bit layout for more than 65530 globals or a GOTO past
// 0x7fff, and tests no IF's offset
#[test]
fn a_big_program_takes_the_32_bit_layout() {
    let goto = u32::from(Opcode::Goto.number());
    let if_op = u32::from(Opcode::If.number());
    let jump = |op, a, b| with_statement(Statement { op, a, b, c: 0 });
    assert_eq!(Fte32Reason::of(&jump(goto, 0x7fff, 0)), None);
    assert_eq!(Fte32Reason::of(&jump(goto, -0x7fff, 0)), None);
    assert_eq!(
        Fte32Reason::of(&jump(goto, 0x8000, 0)),
        Some(Fte32Reason::BigJump(1))
    );
    assert_eq!(
        Fte32Reason::of(&jump(goto, -0x8000, 0)),
        Some(Fte32Reason::BigJump(1))
    );
    assert_eq!(Fte32Reason::of(&jump(if_op, 0x8000, 0x8000)), None);
    let mut globals = ProgsFile {
        globals: vec![Slot::from_bits(0); 65530],
        ..ProgsFile::default()
    };
    assert_eq!(Fte32Reason::of(&globals), None);
    globals.globals.push(Slot::from_bits(0));
    assert_eq!(Fte32Reason::of(&globals), Some(Fte32Reason::Globals));
}

// spec FTE-24.2: a version 6 operand from 32768 to 65535 is written as its low 16 bits
#[test]
fn a_global_past_32767_is_written_as_its_low_bits() {
    let mut p = with_statement(Statement {
        op: 1,
        a: 0x7fff,
        b: 0x8000,
        c: 0xffff,
    });
    wrap_short_operands(&mut p);
    assert_eq!(
        (p.statements[1].a, p.statements[1].b, p.statements[1].c),
        (0x7fff, -0x8000, -1)
    );
    let mut negative = with_statement(Statement {
        op: 1,
        a: -5,
        b: 0x1_0000,
        c: 0,
    });
    wrap_short_operands(&mut negative);
    assert_eq!(
        (negative.statements[1].a, negative.statements[1].b),
        (-5, 0x1_0000)
    );
    assert!(qc_progs::write(&p).is_ok());
}

// spec FTE-24.5: uHexen2's target always writes uHexen2's layout and Hexen II's past 65530
// globals; Hexen II's otherwise keeps version 6
#[test]
fn hexen2_targets_write_uhexen2_s_layout() {
    let small = "float a;\nvoid() f = { a = 2; };\n";
    let uhexen2 = compile_fteqcc(&format!("#pragma target uhexen2\n{small}")).unwrap();
    assert_eq!(uhexen2.progs.format, qc_progs::Format::Uhexen2);
    let bytes = qc_progs::write(&uhexen2.progs).unwrap();
    let read = qc_progs::Progs::read_with(&bytes, qc_progs::ReadOptions::UNCHECKED).unwrap();
    assert_eq!(read.format(), qc_progs::Format::Uhexen2);
    let hexen2 = compile_fteqcc(&format!("#pragma target hexen2\n{small}")).unwrap();
    assert_eq!(hexen2.progs.format, qc_progs::Format::V6);
    let many = "#pragma target hexen2\nfloat big[65531];\nvoid() t = {};\n";
    assert_eq!(
        compile_fteqcc(many).unwrap().progs.format,
        qc_progs::Format::Uhexen2
    );
}

// spec FTE-24.6: on the Hexen II formats `progdefs.h` opens with HCC's comment, which its CRC
// covers; on any other with qcc's
#[test]
fn hexen2_targets_write_hcc_s_progdefs() {
    let small = "float a;\nvoid end_sys_globals;\nvoid end_sys_fields;\n";
    let opening = |target: &str| {
        let compiled = compile_fteqcc(&format!("{target}{small}")).unwrap();
        let comment = compiled
            .progdefs
            .lines()
            .nth(1)
            .unwrap_or_default()
            .to_owned();
        (comment, compiled.crc)
    };
    let hcc = "/* generated by hcc, do not modify */";
    let qcc = "/* file generated by qcc, do not modify */";
    for target in ["hexen2", "uhexen2", "fteh2"] {
        assert_eq!(
            opening(&format!("#pragma target {target}\n")).0,
            hcc,
            "{target}"
        );
    }
    for target in ["#pragma target fte\n", ""] {
        assert_eq!(opening(target).0, qcc, "{target:?}");
    }
    assert_ne!(opening("#pragma target hexen2\n").1, opening("").1);
}

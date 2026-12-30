// SPDX-License-Identifier: GPL-3.0-or-later

//! QC-25 Program output: the tests that pin `docs/spec/language.md`, section QC-25.

use qc_progs::{Def, Function, Statement};
use qs_bytes::crc::crc_block;

use crate::AsmError;
use crate::asm::fixed;
use crate::tests::{compile_files, compile_fteqcc, compile_source, global, progs, string};

/// The source the listings were made from.
const SOURCE: &str = r#"entity self;
.float frame;
.vector origin;
float end_sys_globals;
.float end_sys_fields;
string s;
vector v;
void() other = {};
float(float x) g = { local float y; y = x * 2; if (y) return y + 1; return 0; };
void() main = {
	s = "hi\n\"there\"";
	v = '1 2 3';
	self.frame = 3;
	v = self.origin;
	while (v_x < 4) v_x = v_x + 1;
	g(5);
	other = main;
};
void() other2 = {};
"#;

// spec QC-25.8: each statement of the function, its number, line and id's name of its opcode,
// then its operands by the definition last made at each offset, a constant by its value, up to
// its `DONE`; the line is the `.lno`'s
#[test]
fn a_listing_matches_ids() {
    let compiled = compile_source(SOURCE).unwrap();
    assert_eq!(
        compiled.print_function("main").unwrap(),
        r#"Statements for main:
   9 :   11 : STORE_S    50("hi\n\"there\"") 36(s)            
  10 :   12 : STORE_V    51('  1.0   2.0   3.0') 37(v_x)          
  11 :   13 : ADDRESS    28(self)         29(frame)        54(???)          
  12 :   13 : STOREP_F   55(  3.0)        54(???)          
  13 :   14 : INDIRECT   28(self)         30(origin)       56(???)          
  14 :   14 : STORE_V    56(???)          37(v_x)          
  15 :   15 : LT         37(v_x)          59(  4.0)        60(???)          
  16 :   15 : IFNOT      60(???)          branch 4
  17 :   15 : ADD_F      37(v_x)          46(  1.0)        61(???)          
  18 :   15 : STORE_F    61(???)          37(v_x)          
  19 :   15 : GOTO       branch -4
  20 :   16 : STORE_V    62(  5.0)        4(temp)          
  21 :   16 : CALL1      41(g)            
  22 :   17 : STORE_FNC  49(main)         40(other)        
  23 :   17 : DONE       
"#
    );
    assert_eq!(
        compiled.print_function("g").unwrap(),
        r#"Statements for g:
   2 :    9 : MUL_F      42(x)            44(  2.0)        45(???)          
   3 :    9 : STORE_F    45(???)          43(y)            
   4 :    9 : IFNOT      43(y)            branch 3
   5 :    9 : ADD_F      43(y)            46(  1.0)        47(???)          
   6 :    9 : RETURN     47(???)          
   7 :    9 : RETURN     48(  0.0)        
   8 :    9 : DONE       
"#
    );
}

// spec QC-25.8: an opcode FTEQCC adds has the name of FTEQCC's table, `pr_opcodes[]`
#[test]
fn a_listing_names_ftes_opcodes() {
    let source = "#pragma target fte\nint whole;\nvoid(int n) main = { whole = n + n; };\n";
    let listing = compile_fteqcc(source)
        .unwrap()
        .print_function("main")
        .unwrap();
    assert!(listing.contains(" : ADD_I "), "{listing}");
}

// spec QC-25.8: a name no function has is `Error`, "No function names"
#[test]
fn an_unknown_name_is_an_error() {
    let compiled = compile_source(SOURCE).unwrap();
    let error = compiled.print_function("nothing").unwrap_err();
    assert_eq!(error, AsmError::NoFunction("nothing".to_owned()));
    assert_eq!(error.to_string(), r#"No function names "nothing""#);
}

// spec QC-25.8: a string constant is quoted with its line feeds and quotes escaped, and cut with
// `...` once more than 60 bytes are written, its opening quote counted, even at its end; id's
// `DONE` is on the line of the `}` (7), the `.lno`'s on 6
#[test]
fn a_long_string_is_cut_as_ids() {
    let source = r#"string s;
.float fl;
void() main = {
	s = "0123456789012345678901234567890123456789012345678901234567890123456789";
	s = "\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n";
	s = "012345678901234567890123456789012345678901234567890123456789";
};
"#;
    let compiled = compile_source(source).unwrap();
    assert_eq!(
        compiled.print_function("main").unwrap(),
        r#"Statements for main:
   1 :    4 : STORE_S    31("012345678901234567890123456789012345678901234567890123456789...") 28(s)            
   2 :    5 : STORE_S    32("\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n...") 28(s)            
   3 :    6 : STORE_S    33("012345678901234567890123456789012345678901234567890123456789...") 28(s)            
   4 :    6 : DONE       
"#
    );
}

// spec QC-25.8: a string's byte from 0x80 up is one character of the listing, Latin-1, and is
// padded as one byte: the source's UTF-8 `\xc3\xa9\xc3\xa9` is four bytes, so id's `qcc -asm
// main` pads `31("...")` with seven spaces
#[test]
fn a_latin1_string_is_padded_by_its_bytes() {
    let source = "string s;\n.float fl;\nvoid() main = {\n\ts = \"\u{e9}\u{e9}\";\n};\n";
    let compiled = compile_source(source).unwrap();
    let listing = compiled.print_function("main").unwrap();
    let store = listing.lines().nth(1).unwrap();
    assert_eq!(
        store,
        "   1 :    4 : STORE_S    31(\"\u{c3}\u{a9}\u{c3}\u{a9}\")       28(s)            "
    );
}

// spec QC-25.8: a float's value is `%5.1f` as glibc prints it, a NaN `nan` or `-nan` and an
// infinity `inf` or `-inf`
#[test]
fn a_nan_is_printed_as_c_prints_it() {
    assert_eq!(fixed(f32::NAN), "  nan");
    assert_eq!(fixed(-f32::NAN), " -nan");
    assert_eq!(fixed(f32::INFINITY), "  inf");
    assert_eq!(fixed(f32::NEG_INFINITY), " -inf");
    assert_eq!(fixed(2.25), "  2.2");
}

// spec QC-25.1: statement 0, function 0, global and field definition 0 and string 0 are
// placeholders.
#[test]
fn every_table_starts_with_a_placeholder() {
    let p = progs(".float fl;\nvoid() f = {};\n");
    assert_eq!(p.statements[0], Statement::default());
    assert_eq!(p.functions[0], Function::default());
    assert_eq!(p.global_defs[0], Def::default());
    assert_eq!(p.field_defs[0], Def::default());
    assert_eq!(p.strings[0], 0);
    let bytes = qc_progs::write(&p).unwrap();
    assert_eq!(&bytes[..4], &6_i32.to_le_bytes(), "version 6");
}

// spec QC-25.2: functions are numbered in the order their definitions end, from 1; a
// prototype makes none.
#[test]
fn functions_are_numbered_as_their_definitions_end() {
    let p = progs("void() b;\nvoid() a = { b(); };\nvoid() b = {};\nvoid() c = #3;\n");
    let names: Vec<String> = p.functions[1..]
        .iter()
        .map(|f| string(&p, f.s_name))
        .collect();
    assert_eq!(names, ["a", "b", "c"]);
    let b = usize::try_from(global(&p, "b")).unwrap();
    assert_eq!(
        p.globals[b].bits(),
        2,
        "b's global holds its function number"
    );
}

// spec QC-25.3: one global definition per definition in the order made, parameters, locals,
// components and literals included, temporaries not; a field is also in the field table, with
// the type it holds.
#[test]
fn the_definition_tables() {
    let p = progs(".vector fv;\nfloat a;\nvoid(float x) f = { local float y; a = x + 1; };\n");
    let names: Vec<String> = p.global_defs[1..]
        .iter()
        .map(|d| string(&p, d.s_name))
        .collect();
    assert_eq!(
        names,
        [
            "fv",
            "fv_x",
            "fv_y",
            "fv_z",
            "a",
            "f",
            "x",
            "y",
            "IMMEDIATE"
        ]
    );
    let fields: Vec<(String, u32, u32)> = p.field_defs[1..]
        .iter()
        .map(|d| (string(&p, d.s_name), d.type_bits, d.ofs))
        .collect();
    assert_eq!(
        fields,
        [
            ("fv".to_owned(), 3, 0),
            ("fv_x".to_owned(), 2, 0),
            ("fv_y".to_owned(), 2, 1),
            ("fv_z".to_owned(), 2, 2)
        ]
    );
    assert_eq!(
        p.global_defs[1].type_bits, 5,
        "a field's global is of type field"
    );
}

// spec QC-25.4: strings are appended as met, never shared: the file's name, the literals, each
// function's name when its definition ends; then each definition's name, a field's twice; the
// table is padded to a multiple of 4.
#[test]
fn the_string_table_in_order() {
    let compiled = compile_source(".float fl;\nstring s;\nvoid() f = { s = \"lit\"; };\n").unwrap();
    let p = compiled.progs;
    let text: Vec<&[u8]> = p.strings.split(|&b| b == 0).collect();
    assert_eq!(
        &text[..9],
        [
            &b""[..],
            b"t.qc",
            b"lit",
            b"f",
            b"fl",
            b"fl",
            b"s",
            b"f",
            b"IMMEDIATE"
        ]
    );
    assert_eq!(p.strings.len() % 4, 0);
}

// spec QC-25.4, QC-27.17: each file's name is copied when it starts, as `progs.src` lists it.
#[test]
fn each_file_records_its_name() {
    let p = compile_files(&[
        ("a.qc", "void() f = {};\n"),
        ("sub/b.qc", "void() g = {};\n"),
    ])
    .unwrap()
    .progs;
    let file = |name: &str| {
        let f = p
            .functions
            .iter()
            .find(|f| string(&p, f.s_name) == name)
            .unwrap();
        string(&p, f.s_file)
    };
    assert_eq!(file("f"), "a.qc");
    assert_eq!(file("g"), "sub/b.qc");
}

// spec QC-25.5, QC-25.6: progdefs.h declares the globals before `end_sys_globals` and the
// fields before `end_sys_fields`, typed; the header CRC is the CRC of that text before its
// `#define` line.
#[test]
fn progdefs_and_its_crc() {
    let compiled = compile_source(
        "float time;\nvector origin;\nentity self;\nstring mapname;\nvoid() main;\n\
         float end_sys_globals;\n.float health;\n.vector angles;\n.string model;\n\
         .void() think;\n.float end_sys_fields;\n.float other;\nvoid() main = {};\n",
    )
    .unwrap();
    let want = "\n/* file generated by qcc, do not modify */\n\ntypedef struct\n{\tint\tpad[28];\n\
                \tfloat\ttime;\n\tvec3_t\torigin;\n\tint\tself;\n\tstring_t\tmapname;\n\
                \tfunc_t\tmain;\n} globalvars_t;\n\ntypedef struct\n{\n\tfloat\thealth;\n\
                \tvec3_t\tangles;\n\tstring_t\tmodel;\n\tfunc_t\tthink;\n} entvars_t;\n\n";
    assert_eq!(
        compiled.progdefs,
        format!(
            "{want}#define PROGHEADER_CRC {}\n",
            crc_block(want.as_bytes())
        )
    );
    assert_eq!(compiled.crc, crc_block(want.as_bytes()));
    assert_eq!(compiled.progs.crc, i32::from(compiled.crc));
}

// spec QC-25.7, QC-27.13: a vector literal before `end_sys_globals` has no components, and
// progdefs.h skips none after it, where id's qcc skips the next three definitions.
#[test]
fn a_vector_literal_skips_no_definitions() {
    let compiled =
        compile_source("vector v;\nvoid() f = { v = '1 2 3'; };\nfloat x, y, z;\n").unwrap();
    assert!(
        compiled
            .progdefs
            .contains("\tvec3_t\tv;\n\tfunc_t\tf;\n\tvec3_t\tIMMEDIATE;\n")
    );
    assert!(
        compiled
            .progdefs
            .contains("\tfloat\tx;\n\tfloat\ty;\n\tfloat\tz;\n")
    );
}

// state header's and an empty body's the line of the function's name; statement 0 has none;
// the map's counts are the progs'
#[test]
fn every_statement_maps_to_its_source_line() {
    let source =
        "float a;\nvoid() g;\nvoid() f = [1, g]\n{\n\ta = 1;\n\n\tg();\n};\nvoid() g = {};\n";
    let compiled = compile_source(source).unwrap();
    let p = &compiled.progs;
    let lno = &compiled.lno;
    assert_eq!(lno.lines.len(), p.statements.len());
    assert_eq!(lno.lines[0], 0);
    assert!(
        lno.lines[1..].iter().all(|&line| line > 0),
        "{:?}",
        lno.lines
    );
    let first = |name: &str| {
        let f = p
            .functions
            .iter()
            .find(|f| string(p, f.s_name) == name)
            .unwrap();
        usize::try_from(f.first_statement).unwrap()
    };
    let f = first("f");
    // `STATE`, then `a = 1;` on line 5, then the call on line 7 and the `DONE` after it.
    assert_eq!(&lno.lines[f..f + 4], [3, 5, 7, 7]);
    assert_eq!(
        lno.lines[first("g")],
        9,
        "an empty body's DONE is on the name's line"
    );
    let bytes = qc_progs::write(p).unwrap();
    let unchecked = qc_progs::ReadOptions::UNCHECKED;
    let header = *qc_progs::Progs::read_with(&bytes, unchecked)
        .unwrap()
        .header();
    assert_eq!(lno.matches_header(&header), Ok(()));
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! `qcc -asm NAME`'s listing of a function (QC-25.8). Each expected text is the pinned id
//! `qcc`'s, `qcc -asm main g` over the same source, byte for byte but for the line of two
//! statements: id's is the lexer's line when it made them, the next token's for the loop's
//! `GOTO` (16) and the function's `DONE` (18), where this listing gives the `.lno`'s.

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed compile is the test failing"
)]

use super::compile_source;
use crate::AsmError;
use crate::asm::fixed;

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

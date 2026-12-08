// SPDX-License-Identifier: GPL-3.0-or-later

//! Constant arithmetic as FTEQCC folds it (`docs/spec/dialect-fteqcc.md` FTEF-26). Each case's
//! diagnostics are the pinned FTEQCC's (2026-10-27), with F332 turned on so its division
//! warnings show.

use std::path::PathBuf;

use qc_diag::Code;
use qc_preproc::CommandLine;
use qc_syntax::Dialect;

use crate::check::constant::Constant;
use crate::check::fold::c_g;
use crate::db::Db;
use crate::expand::ModuleInput;
use crate::symbol::FileId;

use super::recorded::{Fold, OneSidedFold, SourceCase, Table, table};

const FILE: FileId = FileId::new(0);

fn diags(source: &str) -> Vec<(Code, String)> {
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    db.set_file(FILE, PathBuf::from("t.qc"), source.as_bytes().to_vec());
    let analysis = db.analyze_module(&ModuleInput {
        compiled: vec![FILE],
        command_line: CommandLine::new::<&str>(&[]),
        ..ModuleInput::default()
    });
    analysis
        .diagnostics()
        .map(|d| (d.diagnostic.code, d.diagnostic.message.clone()))
        .collect()
}

fn body(statements: &str) -> String {
    format!(
        "#pragma warning enable F332\nvoid() g = {{ local float a; local int i; {statements} }};\n"
    )
}

fn one(code: Code, message: &str) -> Vec<(Code, String)> {
    vec![(code, message.to_owned())]
}

// spec FTEF-26.2: a float division of two constants by 0 is "Division of %g by 0"
// spec QCD-7.75: W0233 for a division by 0 folding meets
#[test]
fn constant_division_by_zero() {
    assert_eq!(
        diags(&body("a = 1 / 0;")),
        one(Code::W0233, "Division of 1 by 0")
    );
    assert_eq!(
        diags(&body("a = 2.5 / 0;")),
        one(Code::W0233, "Division of 2.5 by 0")
    );
}

// spec FTEF-26.2: an integer division by a constant 0, and INT_MIN by -1
#[test]
fn integer_division_warnings() {
    let source = "#pragma target fte\n#pragma warning enable F332\n\
                  void() g = { local int i; i = 5i / 0i; i = 0x80000000i / -1i; i = i + 0i; };\n";
    assert_eq!(
        diags(source),
        [
            (Code::W0233, "Division by constant 0".to_owned()),
            (Code::W0233, "Signed overflow on division by -1".to_owned()),
        ]
    );
}

// spec FTEF-26.4: a division of a variable by a constant 0 is "Division by 0"
#[test]
fn variable_division_by_zero() {
    assert_eq!(
        diags(&body("a = a / 0;")),
        one(Code::W0233, "Division by 0")
    );
}

// spec FTEF-26.13: an array's `length` is its size, a constant that folds: the pinned FTEQCC
// warns of the division by `names.length - 2` (2026-10-29)
#[test]
fn an_array_length_folds() {
    let source = "#pragma warning enable F332\nstring names[] = { \"a\", \"b\" };\n\
                  void() g = { local float a; a = a / (names.length - 2); };\n";
    assert_eq!(diags(source), one(Code::W0233, "Division by 0"));
}

// spec FTEF-26.2: a bitwise operand that is no whole number is truncated, with a warning
// spec QCD-7.76: W0234 for a constant folding converts with a loss
#[test]
fn bitwise_operands_are_truncated() {
    assert_eq!(
        diags(&body("a = 3.5 & 1;")),
        one(
            Code::W0234,
            "Constant float operand 3.500000 will be truncated to 3"
        )
    );
    assert_eq!(
        diags(&body("a = 7 | 2.25;")),
        one(
            Code::W0234,
            "Constant float operand 2.250000 will be truncated to 2"
        )
    );
}

// spec FTEF-26.3: `&&` of two constants folds with no warning
#[test]
fn logic_of_constants_folds_quietly() {
    assert_eq!(diags(&body("a = 1 && 0;")), []);
}

// spec FTEF-26.1: a number literal's value, held to its type, the digits wrapping
#[test]
fn literal_values() {
    let flags = qc_lexer::LexFlags::default();
    assert_eq!(Constant::of_number("5i", flags), Constant::int(5));
    assert_eq!(
        Constant::of_number("0x80000000i", flags),
        Constant::int(i32::MIN)
    );
    assert_eq!(Constant::of_number("-3i", flags), Constant::int(-3));
    assert_eq!(Constant::of_number("2.5", flags), Constant::float(2.5));
    assert_eq!(Constant::of_number("7", flags), Constant::float(7.0));
    assert_eq!(Constant::of_number("10u", flags), Constant::uint(10));
    assert_eq!(Constant::of_number("3l", flags), Constant::int64(3));
}

// spec FTEF-26.2: C's %g, six significant digits
#[test]
fn c_g_prints_like_c() {
    assert_eq!(c_g(1.0), "1");
    assert_eq!(c_g(2.5), "2.5");
    assert_eq!(c_g(0.0001), "0.0001");
    assert_eq!(c_g(0.00001), "1e-05");
    assert_eq!(c_g(1_234_567.0), "1.23457e+06");
    assert_eq!(c_g(100_000.0), "100000");
    assert_eq!(c_g(f64::INFINITY), "inf");
    assert_eq!(c_g(f64::NEG_INFINITY), "-inf");
    assert_eq!(c_g(-0.00001), "-1e-05");
    assert_eq!(c_g(1e20), "1e+20");
}

// spec FTEF-26.13: an initialised global is a constant whose value folds, unless it is `var`
#[test]
fn initialised_globals_fold() {
    let source = "#pragma warning enable F332\nconst float zero = 0;\nfloat notconst = 0;\n\
                  var float v = 0;\n\
                  void() g = { local float a; a = 1 / zero; a = 1 / notconst; a = 1 / v; };\n";
    assert_eq!(
        diags(source),
        [
            (Code::W0233, "Division of 1 by 0".to_owned()),
            (Code::W0233, "Division of 1 by 0".to_owned()),
        ]
    );
}

// spec FTEF-26.3: the 64-bit and double conversions of a constant fold, warning of a fraction
// lost or bits a float cannot hold; a whole value folds with no warning
#[test]
fn wide_conversions_fold() {
    let cases = [
        (
            "__int64 x; void() g = { x = 1.5; };\n",
            "Numerical overflow. 1.500000 will be rounded to 1",
        ),
        (
            "__uint64 x; void() g = { x = -1.5; };\n",
            "Numerical overflow. -1.500000 will be rounded to 0",
        ),
        (
            "float f; void() g = { f = 16777217l; };\n",
            "Numerical truncation of 0x1000001 to 0x1000000.",
        ),
        (
            "__double d; void() g = { d = 9007199254740993l; };\n",
            "Numerical truncation of 0x20000000000001 to 0x20000000000000.",
        ),
    ];
    for (source, message) in cases {
        assert_eq!(
            diags(source),
            [(Code::W0234, message.to_owned())],
            "{source}"
        );
    }
    assert_eq!(diags("__int64 x; void() g = { x = 1; };\n"), []);
    assert_eq!(diags("__uint64 x; void() g = { x = 1; };\n"), []);
}

/// Every opcode `QCC_PR_StatementFlags` folds with both operands constant, as an index of an
/// array of one, whose bounds warning prints the folded value (`QCC_Eval_Int`, FTEF-31.8),
/// with the diagnostics the pinned FTEQCC gives for each (2026-10-27): each opcode with its
/// operands one way, the other, a zero right operand and a second pair.
const FOLDS: Table = table!("folds.jsonl");

// spec FTEF-26.2: each opcode with both operands constant folds to C's result of its operands
// spec FTEF-26.3: and warns of a division by 0 or an overflow as FTEQCC does
// spec FTEF-26.6: an unsigned division by 0 folds to 0, and a remainder by 0 folds through its
// emulation
// spec FTEF-31.8: a constant index is `QCC_Eval_Int` of it, its low word
// spec FTEF-31.9: a constant vector's component at a constant index is a constant
#[test]
fn every_folded_opcode_gives_fteqccs_value() {
    for fold in FOLDS.rows::<Fold>() {
        fold.check(|expr| {
            format!(
                "#pragma target fte\nfloat arr[1]; float x;\nvoid() g = {{ x = arr[{expr}]; }};\n"
            )
        });
    }
}

/// Every opcode `QCC_PR_StatementFlags` folds with one operand constant, as a global's
/// initialiser, where an opcode left to emit is "Unable to generate statements at global scope"
/// and a folded constant initialises: the pinned FTEQCC's diagnostics for each (2026-10-27).
const ONE_SIDED: Table = table!("one_sided_folds.jsonl");

// spec FTEF-26.3: with one operand constant, the opcodes that fold to it, to the other operand
// or to a constant do so, and the others are emitted
// spec FTEF-34.9: an opcode left at global scope is "Unable to generate statements at global
// scope"
#[test]
fn every_one_sided_fold_is_fteqccs() {
    for fold in ONE_SIDED.rows::<OneSidedFold>() {
        fold.check(|ty, expr| {
            let ty = ty.keyword();
            format!("#pragma target fte\nfloat f; int i; __uint u; vector v; {ty} y = {expr};\n")
        });
    }
}

// spec FTEF-26.7: a folded float to int is `QCC_MakeIntConst` of a `long long`, truncated with a
// warning when it does not fit
// spec FTEF-26.2: an overflow prints its float as C's `%f`, `nan` for a NaN
#[test]
fn a_float_made_an_int_is_truncated_to_32_bits() {
    let messages = |statement: &str| -> Vec<String> {
        diags(&format!("int i; void() g = {{ {statement} }};\n"))
            .into_iter()
            .map(|(_, message)| message)
            .collect()
    };
    assert_eq!(
        messages("i = 1i / 0;"),
        [
            "Numerical overflow. inf will be rounded to 2147483647",
            "Constant int operand 9223372036854775807 will be truncated to -1",
        ]
    );
    assert_eq!(
        messages("i = -1i / 0;"),
        [
            "Numerical overflow. -inf will be rounded to -2147483648",
            "Constant int operand 9223372036854775808 will be truncated to 0",
        ]
    );
    assert_eq!(
        messages("i = 0i / 0.0;"),
        ["Numerical overflow. nan will be rounded to 0"]
    );
}

// spec FTEF-26.8: a 64-bit constant made an int keeps its low word, warning of the truncation;
// under `ILP32` in the body an `l` literal is already 32 bits
#[test]
fn a_64_bit_constant_made_an_int_is_truncated() {
    let messages = |prefix: &str, statement: &str| -> Vec<String> {
        diags(&format!("{prefix}int i; void() g = {{ {statement} }};\n"))
            .into_iter()
            .map(|(_, message)| message)
            .collect()
    };
    assert_eq!(
        messages("", "i = 5000000000l;"),
        ["Numerical truncation of 12a05f200 to 0x2a05f200."]
    );
    assert_eq!(
        messages("", "i = -5000000000l;"),
        ["Numerical truncation of fffffffed5fa0e00 to 0xd5fa0e00."]
    );
    assert_eq!(
        messages("", "i = 4294967296l;"),
        ["Numerical truncation of 100000000 to 0."]
    );
    assert_eq!(messages("", "i = -1l;"), Vec::<String>::new());
    assert_eq!(
        messages("#pragma flag enable ILP32\n", "i = 5000000000l;"),
        ["numerical overflow"]
    );
}

// spec FTEF-18.12: `sizeof` of a name reads it as a type when one has the name
#[test]
fn sizeof_a_type_name() {
    let index = |source: &str| -> Vec<String> {
        diags(&format!(
            "#pragma target fte\n{source} float arr[1]; void() g = {{ arr[sizeof(T)] = 1; }};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    assert_eq!(
        index("typedef vector T;"),
        ["(constant) array index out of bounds (0 <= 12 < 1)"]
    );
    assert_eq!(
        index("struct T { float a; vector b; };"),
        ["(constant) array index out of bounds (0 <= 16 < 1)"]
    );
    // A type written with its keyword names no value.
    assert_eq!(
        diags(
            "#pragma target fte\nstruct S { float a; }; S *p; void *q; float arr[1]; void() g = { \
             p = (struct S *)q; arr[sizeof(struct S)] = 1; };\n"
        )
        .into_iter()
        .map(|(_, message)| message)
        .collect::<Vec<_>>(),
        ["(constant) array index out of bounds (0 <= 4 < 1)"]
    );
}

// spec FTEF-19.52: an item of an enum of an integer base is a constant of that type, a float
// value converted with the conversion's warnings
#[test]
fn integer_enum_items_are_constants() {
    let messages = |source: &str| -> Vec<String> {
        diags(&format!(
            "#pragma target fte\n{source} float arr[1]; void() g = {{ arr[X] = 1; }};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    assert_eq!(
        messages("enum E2 : int { C2 = 2, X };"),
        ["(constant) array index out of bounds (0 <= 3 < 1)"]
    );
    assert_eq!(
        messages("enum E5 : int { F = 2.5, X };"),
        [
            "Numerical overflow. 2.500000 will be rounded to 2",
            "(constant) array index out of bounds (0 <= 3 < 1)"
        ]
    );
    assert_eq!(
        messages("enum E6 : __uint32 { X = 5 };"),
        ["(constant) array index out of bounds (0 <= 5 < 1)"]
    );
    assert_eq!(
        messages("enum E3 : __uint32 { X = -1.5 };"),
        ["Numerical overflow. -1.500000 will be rounded to 0"]
    );
}

/// Constant expressions whose value the folding of one opcode feeds to the next, read as an
/// index: the pinned FTEQCC's diagnostics for each on the FTE target (2026-10-27).
const CHAINS: Table = table!("chained_folds.jsonl");

// spec FTEF-26.2: each fold gives C's value, which the next opcode folds in turn
// spec FTEF-26.3: the conversions of a constant fold, warning as FTEQCC does
// spec FTEF-26.9: two constant doubles fold as C computes them
// spec FTEF-26.10: a constant operand an opcode converts is the constant its conversion gives
#[test]
fn chained_folds_give_fteqccs_values() {
    for chain in CHAINS.rows::<SourceCase>() {
        chain.check(|expr| {
            format!(
                "#pragma target fte\nfloat arr[1]; float x;\nvoid() g = {{ x = arr[{expr}]; }};\n"
            )
        });
    }
}

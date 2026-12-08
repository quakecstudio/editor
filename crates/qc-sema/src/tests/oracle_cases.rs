// SPDX-License-Identifier: GPL-3.0-or-later

//! Programs compiled by the pinned FTEQCC (fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e)
//! and its diagnostics for each, which the FTEQCC profile reports alike (2026-10-28).

use super::recorded::{PreludeCase, PreludeId, Preludes, Table, table};

/// Each case after its prelude, read from [`PRELUDES`].
fn check(cases: &[PreludeCase]) {
    let preludes = Preludes::load(PRELUDES);
    for case in cases {
        case.check(&preludes);
    }
}

// spec FTEF-34.1: a statement is checked as `QCC_PR_ParseStatement` checks it
// spec FTEF-34.3: a switch's cases are checked against its operand
// spec FTEF-30.21: a condition is tested as `QCC_Generate_OP_IFNOT` tests it
#[test]
fn statements_1_are_reported_as_fteqcc_reports_them() {
    check(&STATEMENTS.rows()[0..250]);
}

// spec FTEF-34.1: a statement is checked as `QCC_PR_ParseStatement` checks it
// spec FTEF-34.3: a switch's cases are checked against its operand
// spec FTEF-30.21: a condition is tested as `QCC_Generate_OP_IFNOT` tests it
#[test]
fn statements_2_are_reported_as_fteqcc_reports_them() {
    check(&STATEMENTS.rows()[250..]);
}

// spec FTEF-30.4: `-e`, `++e` and `--e` of each type
// spec FTEF-30.5: `*e` of each type
#[test]
fn terms_are_reported_as_fteqcc_reports_them() {
    check(&TERMS.rows());
}

// spec FTEF-30.1: a test of a value of each type
// spec FTEF-30.7: a vector constructor of each type
// spec FTEF-30.11: a cast between each pair of types
#[test]
fn unary_and_casts_1_are_reported_as_fteqcc_reports_them() {
    check(&UNARY_AND_CASTS.rows()[0..250]);
}

// spec FTEF-30.1: a test of a value of each type
// spec FTEF-30.7: a vector constructor of each type
// spec FTEF-30.11: a cast between each pair of types
#[test]
fn unary_and_casts_2_are_reported_as_fteqcc_reports_them() {
    check(&UNARY_AND_CASTS.rows()[250..500]);
}

// spec FTEF-30.1: a test of a value of each type
// spec FTEF-30.7: a vector constructor of each type
// spec FTEF-30.11: a cast between each pair of types
#[test]
fn unary_and_casts_3_are_reported_as_fteqcc_reports_them() {
    check(&UNARY_AND_CASTS.rows()[500..]);
}

// spec FTEF-30.5: under `qccx` a float or integer dereferenced is an entity; under `qcfuncs` a
// function is no pointer
#[test]
fn qccx_and_qcfuncs_1_are_reported_as_fteqcc_reports_them() {
    check(&QCCX_AND_QCFUNCS.rows()[0..250]);
}

// spec FTEF-30.5: under `qccx` a float or integer dereferenced is an entity; under `qcfuncs` a
// function is no pointer
#[test]
fn qccx_and_qcfuncs_2_are_reported_as_fteqcc_reports_them() {
    check(&QCCX_AND_QCFUNCS.rows()[250..]);
}

// spec FTEF-29.7: a store checks its value's type against the target's by `typecmp_lax`
// spec FTEF-28.3: a comparison of operands of different types warns of no type mismatch
#[test]
fn assignments_1_are_reported_as_fteqcc_reports_them() {
    check(&ASSIGNMENTS.rows()[0..250]);
}

// spec FTEF-29.7: a store checks its value's type against the target's by `typecmp_lax`
// spec FTEF-28.3: a comparison of operands of different types warns of no type mismatch
#[test]
fn assignments_2_are_reported_as_fteqcc_reports_them() {
    check(&ASSIGNMENTS.rows()[250..500]);
}

// spec FTEF-29.7: a store checks its value's type against the target's by `typecmp_lax`
// spec FTEF-28.3: a comparison of operands of different types warns of no type mismatch
#[test]
fn assignments_3_are_reported_as_fteqcc_reports_them() {
    check(&ASSIGNMENTS.rows()[500..750]);
}

// spec FTEF-29.7: a store checks its value's type against the target's by `typecmp_lax`
// spec FTEF-28.3: a comparison of operands of different types warns of no type mismatch
#[test]
fn assignments_4_are_reported_as_fteqcc_reports_them() {
    check(&ASSIGNMENTS.rows()[750..]);
}

// spec FTEF-26.9: two constant doubles, 64-bit shifts and `OP_BITEXTEND_*` fold
#[test]
fn folds_on_fte_6614_are_reported_as_fteqcc_reports_them() {
    check(&FOLDS_ON_FTE_6614.rows());
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_1_are_reported_as_fteqcc_reports_them() {
    check(&OPERATORS.rows()[0..250]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_2_are_reported_as_fteqcc_reports_them() {
    check(&OPERATORS.rows()[250..500]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_3_are_reported_as_fteqcc_reports_them() {
    check(&OPERATORS.rows()[500..750]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_4_are_reported_as_fteqcc_reports_them() {
    check(&OPERATORS.rows()[750..1000]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_5_are_reported_as_fteqcc_reports_them() {
    check(&OPERATORS.rows()[1000..1250]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_6_are_reported_as_fteqcc_reports_them() {
    check(&OPERATORS.rows()[1250..1500]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_7_are_reported_as_fteqcc_reports_them() {
    check(&OPERATORS.rows()[1500..1750]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_8_are_reported_as_fteqcc_reports_them() {
    check(&OPERATORS.rows()[1750..2000]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_9_are_reported_as_fteqcc_reports_them() {
    check(&OPERATORS.rows()[2000..2250]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_10_are_reported_as_fteqcc_reports_them() {
    check(&OPERATORS.rows()[2250..2500]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_11_are_reported_as_fteqcc_reports_them() {
    check(&OPERATORS.rows()[2500..2750]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_12_are_reported_as_fteqcc_reports_them() {
    check(&OPERATORS.rows()[2750..3000]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_13_are_reported_as_fteqcc_reports_them() {
    check(&OPERATORS.rows()[3000..3250]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_14_are_reported_as_fteqcc_reports_them() {
    check(&OPERATORS.rows()[3250..3500]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_15_are_reported_as_fteqcc_reports_them() {
    check(&OPERATORS.rows()[3500..3750]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_16_are_reported_as_fteqcc_reports_them() {
    check(&OPERATORS.rows()[3750..4000]);
}

// spec FTEF-23.1: an operator's type is the type of the opcode it picks for its operands
// spec FTEF-29.4: a compound assignment is its operator's opcode, then the store
// spec FTEF-27.2: an opcode the target lacks is emulated
#[test]
fn operators_17_are_reported_as_fteqcc_reports_them() {
    check(&OPERATORS.rows()[4000..]);
}

// spec FTEF-31.5: a string's character is stored by `OP_STOREP_C` or `OP_STOREP_I8`
#[test]
fn characters_1_are_reported_as_fteqcc_reports_them() {
    check(&CHARACTERS.rows()[0..250]);
}

// spec FTEF-31.5: a string's character is stored by `OP_STOREP_C` or `OP_STOREP_I8`
#[test]
fn characters_2_are_reported_as_fteqcc_reports_them() {
    check(&CHARACTERS.rows()[250..]);
}

// spec FTEF-30.3: a conditional's arms are stored and compared as `QCC_PR_ParseTernary` does
// spec FTEF-30.1: `~` of a value of each type
#[test]
fn conditionals_1_are_reported_as_fteqcc_reports_them() {
    check(&CONDITIONALS.rows()[0..250]);
}

// spec FTEF-30.3: a conditional's arms are stored and compared as `QCC_PR_ParseTernary` does
// spec FTEF-30.1: `~` of a value of each type
#[test]
fn conditionals_2_are_reported_as_fteqcc_reports_them() {
    check(&CONDITIONALS.rows()[250..500]);
}

// spec FTEF-30.3: a conditional's arms are stored and compared as `QCC_PR_ParseTernary` does
// spec FTEF-30.1: `~` of a value of each type
#[test]
fn conditionals_3_are_reported_as_fteqcc_reports_them() {
    check(&CONDITIONALS.rows()[500..750]);
}

// spec FTEF-30.3: a conditional's arms are stored and compared as `QCC_PR_ParseTernary` does
// spec FTEF-30.1: `~` of a value of each type
#[test]
fn conditionals_4_are_reported_as_fteqcc_reports_them() {
    check(&CONDITIONALS.rows()[750..]);
}

// spec FTEF-34.6: the finished function's missing returns and unreachable code
// spec FTEF-21.24: a stripped arm's breaks and continues are forgotten
#[test]
fn control_flow_1_are_reported_as_fteqcc_reports_them() {
    check(&CONTROL_FLOW.rows()[0..250]);
}

// spec FTEF-34.6: the finished function's missing returns and unreachable code
// spec FTEF-21.24: a stripped arm's breaks and continues are forgotten
#[test]
fn control_flow_2_are_reported_as_fteqcc_reports_them() {
    check(&CONTROL_FLOW.rows()[250..500]);
}

// spec FTEF-34.6: the finished function's missing returns and unreachable code
// spec FTEF-21.24: a stripped arm's breaks and continues are forgotten
#[test]
fn control_flow_3_are_reported_as_fteqcc_reports_them() {
    check(&CONTROL_FLOW.rows()[500..750]);
}

// spec FTEF-34.6: the finished function's missing returns and unreachable code
// spec FTEF-21.24: a stripped arm's breaks and continues are forgotten
#[test]
fn control_flow_4_are_reported_as_fteqcc_reports_them() {
    check(&CONTROL_FLOW.rows()[750..1000]);
}

// spec FTEF-34.6: the finished function's missing returns and unreachable code
// spec FTEF-21.24: a stripped arm's breaks and continues are forgotten
#[test]
fn control_flow_5_are_reported_as_fteqcc_reports_them() {
    check(&CONTROL_FLOW.rows()[1000..1250]);
}

// spec FTEF-34.6: the finished function's missing returns and unreachable code
// spec FTEF-21.24: a stripped arm's breaks and continues are forgotten
#[test]
fn control_flow_6_are_reported_as_fteqcc_reports_them() {
    check(&CONTROL_FLOW.rows()[1250..1500]);
}

// spec FTEF-34.6: the finished function's missing returns and unreachable code
// spec FTEF-21.24: a stripped arm's breaks and continues are forgotten
#[test]
fn control_flow_7_are_reported_as_fteqcc_reports_them() {
    check(&CONTROL_FLOW.rows()[1500..1750]);
}

// spec FTEF-34.6: the finished function's missing returns and unreachable code
// spec FTEF-21.24: a stripped arm's breaks and continues are forgotten
#[test]
fn control_flow_8_are_reported_as_fteqcc_reports_them() {
    check(&CONTROL_FLOW.rows()[1750..2000]);
}

// spec FTEF-34.6: the finished function's missing returns and unreachable code
// spec FTEF-21.24: a stripped arm's breaks and continues are forgotten
#[test]
fn control_flow_9_are_reported_as_fteqcc_reports_them() {
    check(&CONTROL_FLOW.rows()[2000..2250]);
}

// spec FTEF-34.6: the finished function's missing returns and unreachable code
// spec FTEF-21.24: a stripped arm's breaks and continues are forgotten
#[test]
fn control_flow_10_are_reported_as_fteqcc_reports_them() {
    check(&CONTROL_FLOW.rows()[2250..]);
}

// spec FTEF-2.8: a registered type name is a type, any other word is not
#[test]
fn c_type_words_are_reported_as_fteqcc_reports_them() {
    check(&C_TYPE_WORDS.rows());
}

// spec FTEF-27.2: an opcode the target lacks is emulated
// spec FTEF-34.9: a statement at global scope cannot be generated
#[test]
fn emulations_are_reported_as_fteqcc_reports_them() {
    check(&EMULATIONS.rows());
}

/// The prelude of a function `size`, which an accessor's body calls.
const SIZE_FUNCTION: PreludeId = PreludeId::new(272);

/// The programs' lines before their last, shared by the cases.
const PRELUDES: Table = table!("preludes.jsonl");

/// Returns, conditions, loops, switches, `thinktime` and expression statements, on the standard
/// and FTE targets: the pinned FTEQCC's diagnostics for each.
const STATEMENTS: Table = table!("statements.jsonl");

/// Unary terms of every basic type on the standard and FTE targets: the pinned FTEQCC's diagnostics for each.
const TERMS: Table = table!("terms.jsonl");

/// Negation, steps, dereference, logical not, `sizeof`, `.length`, vectors, `@`, the
/// conditional and casts of every basic type, on the standard and FTE targets, with `qccx` and
/// `qcfuncs`: the pinned FTEQCC's diagnostics for each.
const UNARY_AND_CASTS: Table = table!("unary_and_casts.jsonl");

/// The same terms under `qccx` and `qcfuncs`: the pinned FTEQCC's diagnostics for each.
const QCCX_AND_QCFUNCS: Table = table!("qccx_and_qcfuncs.jsonl");

/// Stores and comparisons between pointers, fields, functions, classes, entities, structs and
/// unions: the pinned FTEQCC's diagnostics for each.
const ASSIGNMENTS: Table = table!("assignments.jsonl");

/// Constant expressions folded on the newest FTE target, which has every opcode they use: the pinned FTEQCC's diagnostics for each.
const FOLDS_ON_FTE_6614: Table = table!("folds_on_fte_6614.jsonl");

/// Compound assignments and binary operators between every pair of basic types, on the
/// standard and FTE targets: the pinned FTEQCC's diagnostics for each.
const OPERATORS: Table = table!("operators.jsonl");

/// A string's characters read, stored and updated on the standard, FTE, newest FTE, Hexen II
/// and DarkPlaces targets: the pinned FTEQCC's diagnostics for each.
const CHARACTERS: Table = table!("characters.jsonl");

/// Conditionals between every pair of basic types, a condition of each and `~` of each, on the
/// standard and FTE targets: the pinned FTEQCC's diagnostics for each.
const CONDITIONALS: Table = table!("conditionals.jsonl");

/// Returns, breaks, continues, gotos and labels in nested loops, switches and conditions, with
/// and without a return after them: the pinned FTEQCC's diagnostics for each.
const CONTROL_FLOW: Table = table!("control_flow.jsonl");

/// C type words and opcode names written where a type stands: the pinned FTEQCC's diagnostics for each.
const C_TYPE_WORDS: Table = table!("c_type_words.jsonl");

/// Opcodes the standard target emulates, at global scope and in a body: the pinned FTEQCC's diagnostics for each.
const EMULATIONS: Table = table!("emulations.jsonl");

// spec FTEF-20.16: an accessor's `get`, `set` and `inline` are exact names, so a `__` spelling
// ends its body, and `enum`'s `class` is the strict enum's
#[test]
fn accessor_and_enum_class_words_are_reported_as_fteqcc_reports_them() {
    check(&[
        PreludeCase::new(
            SIZE_FUNCTION,
            "accessor buf : float { __get float len = size; };",
            &["expected }, found __get"],
        ),
        PreludeCase::new(
            SIZE_FUNCTION,
            "accessor buf : float { __set float len = size; };",
            &["expected }, found __set"],
        ),
        PreludeCase::new(
            SIZE_FUNCTION,
            "accessor buf : float { __inline get float len = size; };",
            &["expected }, found __inline"],
        ),
        PreludeCase::new(SIZE_FUNCTION, "enum class X : float { A };", &[]),
    ]);
}

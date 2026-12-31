// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! The vectors of `docs/spec/vectors/fte-vm/` in `qc-vm`, and what no vector can record because
//! FTE's own code goes wrong there (FTEVM-18).

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use std::collections::BTreeSet;
use std::path::PathBuf;

use qc_progs::Op;
use qc_types::Slot;

use super::generate::{Style, generate};
use super::vectors::{Malformed, VECTORS, Vector, parse, record};
use super::{Difference, Place, Program, value_text};

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(VECTORS)
}

fn text(file: &str) -> String {
    std::fs::read_to_string(folder().join(file)).unwrap()
}

/// Runs every vector of `file` in each of its formats.
fn check(file: &str) {
    let vectors = parse(&text(file)).unwrap();
    assert!(!vectors.is_empty(), "{file}");
    for vector in vectors {
        assert!(!vector.expect.is_empty(), "{} has no answer", vector.name);
        for program in &vector.programs {
            assert_eq!(
                program.run().unwrap().lines(),
                vector.expect,
                "{}",
                vector.name
            );
        }
    }
}

/// The lines of the program of a vector that `body` describes, in 32-bit statements.
fn lines(body: &str) -> Vec<String> {
    let text = format!("== inline\nformat: 32\n{body}");
    let vector = parse(&text).unwrap().remove(0);
    vector.programs[0].run().unwrap().lines()
}

// spec FTEVM-3.1, FTEVM-3.2: FTEQCC's numbers and names, and the ones that are no opcode
// spec FTEVM-3.3, FTEVM-3.4: an operand past the globals, and a switch's jump past them
// spec FTEVM-3.5, FTEVM-3.6: a call that carries its arguments, and a random number's result slot
// spec FTEVM-3.7, FTEVM-3.8, FTEVM-3.9: numbers of two slots, the zeros after the globals, and
// overlapping vectors
// spec FTEVM-4.1, FTEVM-4.2: pointer globals, and the globals that say what runs the program
#[test]
fn programs_load_as_in_fte() {
    check("program.txt");
}

// spec FTEVM-6.1, FTEVM-6.2: floats and vectors
// spec FTEVM-6.3, FTEVM-6.4, FTEVM-6.5, FTEVM-6.6: whole numbers, and with floats and strings
// spec FTEVM-6.7, FTEVM-6.8, FTEVM-6.9: bits, shifts and bit fields
#[test]
fn arithmetic_is_fte_s() {
    check("arith.txt");
}

// spec FTEVM-7.1, FTEVM-7.2, FTEVM-7.3: longs, their shifts, and doubles
// spec FTEVM-7.4, FTEVM-7.5, FTEVM-7.6, FTEVM-7.7: one kind of number to another
#[test]
fn wide_numbers_are_fte_s() {
    check("wide.txt");
}

// spec FTEVM-5.1, FTEVM-5.2: what a string value names, and one that names nothing
// spec FTEVM-8.1, FTEVM-8.2, FTEVM-8.3, FTEVM-8.4: truth, and what a comparison writes
// spec FTEVM-8.5, FTEVM-8.6, FTEVM-8.7: functions, entities and strings
// spec FTEVM-17.2: a warning, after which the program carries on
#[test]
fn comparisons_are_fte_s() {
    check("compare.txt");
}

// spec FTEVM-9.1, FTEVM-9.2, FTEVM-9.3: copies, conversions and changes in place
#[test]
fn stores_are_fte_s() {
    check("store.txt");
}

// spec FTEVM-2.7: an entity value is a number
// spec FTEVM-10.1, FTEVM-10.2, FTEVM-10.3: loads and stores, and an entity or field there is none of
// spec FTEVM-10.4, FTEVM-10.5: the read-only world, and a field's address
#[test]
fn entity_fields_are_fte_s() {
    check("fields.txt");
}

// spec FTEVM-2.1, FTEVM-2.2, FTEVM-2.3, FTEVM-2.4, FTEVM-2.5: what a pointer reaches
// spec FTEVM-11.1, FTEVM-11.2, FTEVM-11.3: loads, and from a temporary string
// spec FTEVM-11.4, FTEVM-11.5, FTEVM-11.6, FTEVM-11.7: loads out of bounds
// spec FTEVM-12.1, FTEVM-12.2, FTEVM-12.3, FTEVM-12.4: stores, and to a temporary string
// spec FTEVM-12.5, FTEVM-12.6, FTEVM-12.7: stores out of bounds, and changes in place
#[test]
fn pointers_are_fte_s() {
    check("pointers.txt");
}

// spec FTEVM-13.1, FTEVM-13.2, FTEVM-13.3: addresses, and arrays of globals
// spec FTEVM-13.4, FTEVM-13.5, FTEVM-13.6: globals by number, and Hexen II's arrays
// spec FTEVM-13.7, FTEVM-13.8, FTEVM-13.9: the opcode FTE lacks, bounds, and pushed memory
// spec FTEVM-17.1, FTEVM-17.3: an error ends the program and names the function and the global
#[test]
fn arrays_are_fte_s() {
    check("arrays.txt");
}

// spec FTEVM-14.1, FTEVM-14.2, FTEVM-14.3: jumps
// spec FTEVM-14.4, FTEVM-14.5, FTEVM-14.6, FTEVM-14.7: switches
// spec FTEVM-15.1, FTEVM-15.2, FTEVM-15.3, FTEVM-15.4: runs, calls and builtins
// spec FTEVM-15.5, FTEVM-15.6: entering and leaving a function
#[test]
fn jumps_and_calls_are_fte_s() {
    check("flow.txt");
}

// spec FTEVM-16.1, FTEVM-16.2, FTEVM-16.3, FTEVM-16.4: frames and think times
// spec FTEVM-16.5, FTEVM-16.6: random numbers
#[test]
fn frames_and_random_numbers_are_fte_s() {
    check("frames.txt");
}

/// Every vector of every file.
fn every_vector() -> Vec<Vector> {
    let mut names: Vec<String> = std::fs::read_dir(folder())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".txt"))
        .collect();
    names.sort();
    assert_eq!(names.len(), 10, "each file has a test above: {names:?}");
    names
        .iter()
        .flat_map(|name| parse(&text(name)).unwrap())
        .collect()
}

// spec FTEVM-3.1: each of the 216 opcodes past id's is in a vector
#[test]
fn every_opcode_has_a_vector() {
    let used: BTreeSet<Op> = every_vector()
        .iter()
        .flat_map(|vector| &vector.programs[0].file.statements)
        .filter_map(|st| Op::from_number(st.op))
        .collect();
    let missing: Vec<&str> = Op::ALL
        .into_iter()
        .filter(|op| (Op::MulstoreF..=Op::ConvFu64).contains(op) && !used.contains(op))
        .map(Op::name)
        .collect();
    assert!(missing.is_empty(), "{missing:?}");
}

#[test]
fn a_vector_names_the_statements_it_pins() {
    for vector in every_vector() {
        assert!(!vector.spec.is_empty(), "{}", vector.name);
        assert!(
            vector.spec.iter().all(|id| id.starts_with("FTEVM-")),
            "{}: {:?}",
            vector.name,
            vector.spec
        );
    }
}

// spec FTEVM-15.5: the 1025th function on the call stack
#[test]
fn the_call_stack_has_an_end() {
    let lines = lines("globals: 100=i1\ncode:\n  CALL0 100\n  DONE\n");
    let calls = lines.iter().filter(|line| *line == "1 CALL0").count();
    assert_eq!(calls, 1023, "the function that runs is the first");
    assert_eq!(lines.last().unwrap(), "error 1 \"Stack Overflow in f1\"");
}

// spec FTEVM-5.4: of two strings that are none, a comparison warns of b
// spec FTEVM-14.5: and a case of the switch's value
#[test]
fn a_statement_warns_of_the_string_it_reads_first() {
    let globals = "globals: 100=0x80000005 101=0xc0000006\n";
    for (code, warning) in [
        ("  EQ_S 100 101 110\n", "invalid static string c0000006"),
        ("  NE_S 100 101 110\n", "invalid static string c0000006"),
        (
            "  SWITCH_S 100 1\n  CASE 101 1\n",
            "invalid temp string 80000005",
        ),
    ] {
        let lines = lines(&format!("{globals}code:\n{code}  DONE\n"));
        assert_eq!(
            lines.last().unwrap(),
            &format!("warning \"{warning}\""),
            "{code}"
        );
    }
}

// spec FTEVM-18.8: a load of a slot reads zeros after the text of a new temporary string
#[test]
fn a_temporary_string_ends_in_zeros() {
    let lines = lines(
        "strings: \"E\"\nglobals: 100=i2 101=i22 110=5\nfunctions:\n  1: first=1\n  \
         2: builtin=3\ncode:\n  STORE_S 101 4\n  CALL1 100\n  LOADP_I 1 0 110\n  DONE\n",
    );
    assert_eq!(lines[3], "3 LOADP_I 110=i69");
}

// spec FTEVM-18.1: the allocator's bytes before an entity's fields read as 0 and keep nothing
#[test]
fn the_allocator_s_bytes_are_not_there() {
    let lines = lines(
        "globals: 100=e1 102=i-1 103=i5 110=5\ncode:\n  FLDADDRESS 100 101 109\n  \
         STOREP_I 103 109 102\n  LOADP_I 109 102 110\n  DONE\n",
    );
    assert_eq!(
        lines[2..],
        ["2 STOREP_I", "3 LOADP_I 110=0", "4 DONE", "exit"]
    );
}

// spec FTEVM-18.2: a negative field number, and one that is too large for FTE's check
#[test]
fn a_field_number_must_be_one() {
    for field in ["i-1", "i1073741824", "i2147483647", "i-2147483648"] {
        let lines = lines(&format!(
            "globals: 100=e1 101={field} 110=5\ncode:\n  LOADF_F 100 101 110\n  \
             STOREF_F 100 101 110\n  DONE\n"
        ));
        assert_eq!(
            lines[1..4],
            ["1 LOADF_F 110=0", "2 STOREF_F", "3 DONE"],
            "{field}"
        );
        let number = field.trim_start_matches('i');
        assert_eq!(
            lines[5..],
            [
                format!("warning \"OP_LOAD references invalid field {number} in f1\""),
                format!("warning \"OP_STOREF_? references invalid field {number} in f1\""),
            ]
        );
    }
}

// spec FTEVM-18.3: the divisions x86 has no answer for
#[test]
fn a_long_division_may_have_no_answer() {
    for (op, a, b) in [
        ("DIV_I64", "l1", "l0"),
        ("DIV_U64", "l1", "l0"),
        ("DIV_I64", "l-9223372036854775808", "l-1"),
    ] {
        let lines = lines(&format!(
            "globals: 100={a} 102={b}\ncode:\n  {op} 100 102 110\n  DONE\n"
        ));
        assert_eq!(
            lines[1], "error 1 \"64-bit division has no result\"",
            "{op} {a}"
        );
    }
    assert_eq!(
        lines("globals: 100=l-9223372036854775808 102=l-1\ncode:\n  DIV_U64 100 102 110\n  DONE\n")
            [1],
        "1 DIV_U64"
    );
}

// spec FTEVM-18.4: no statement after the last, and no global outside the memory; the local stack
// follows the zeros after the globals
#[test]
fn the_program_has_an_end() {
    assert_eq!(
        lines("code:\n  GOTO 1\n")[2],
        "error 2 \"statement index 2 out of range\""
    );
    assert_eq!(
        lines("globals: 100=1 101=2 102=3\ncode:\n  STORE_V 100 129\n  STORE_V 129 104\n  DONE\n")
            [2],
        "2 STORE_V 104=1 105=2 106=3"
    );
    assert_eq!(
        lines("globals: 99=1000000000 100=i2000000000\ncode:\n  FETCH_GBL_F 101 99 120\n  DONE\n")
            [1],
        "error 1 \"global slot 1000000101 out of range\""
    );
}

// spec FTEVM-18.5: a breakpoint's bit makes no opcode
#[test]
fn a_breakpoint_is_a_bad_opcode() {
    assert_eq!(
        lines("code:\n  32881 100 101\n")[1],
        "error 1 \"Bad opcode 32881\""
    );
}

// spec FTEVM-18.6: the function after the last
#[test]
fn the_function_after_the_last_is_none() {
    assert_eq!(
        lines("globals: 100=i2\ncode:\n  CALL0 100\n")[1],
        "error 1 \"OP_CALL references invalid function in f1\""
    );
}

#[test]
fn a_line_the_readme_does_not_describe_is_malformed() {
    for (text, line) in [
        ("spec: FTEVM-1.1", 1),
        ("== a\nnonsense: 1", 2),
        ("== a\nno key", 2),
        ("== a\n  DONE", 2),
        ("== a\ncode:\n  NO_SUCH_OP", 3),
        ("== a\ncode:\n  DONE 1 2 3 4", 3),
        ("== a\ncode:\n  DONE x", 3),
        ("== a\nformat: 7", 2),
        ("== a\nserver: up", 2),
        ("== a\nglobals: 100", 2),
        ("== a\nglobals: 128=1", 2),
        ("== a\nglobals: 100=what", 2),
        ("== a\nfields: e1.110=1", 2),
        ("== a\nfields: 1.10=1", 2),
        ("== a\nstrings: \"a", 2),
        ("== a\nstrings: \"\\xzz\"", 2),
        ("== a\ndefs: 100=thing:a", 2),
        ("== a\nfunctions:\n  1: last=2", 3),
    ] {
        let bad = text.lines().last().unwrap().to_owned();
        assert_eq!(
            parse(text).unwrap_err(),
            Malformed { line, text: bad },
            "{text}"
        );
    }
}

#[test]
fn recording_replaces_only_the_answers() {
    let text =
        "# note\n== a\ncode:\n  DONE\nexpect:\n  old\n  older\n\n== b\ncode:\n  DONE\nexpect:\n";
    let recorded = record(text, &[vec!["new".to_owned()], vec!["other".to_owned()]]);
    assert_eq!(
        recorded,
        "# note\n== a\ncode:\n  DONE\nexpect:\n  new\n\n== b\ncode:\n  DONE\nexpect:\n  other\n"
    );
}

#[test]
fn a_value_is_written_in_its_shortest_form() {
    for (bits, text) in [
        (0, "0"),
        (5, "i5"),
        (0xFFFF_FFFF, "i-1"),
        (0x3FC0_0000, "1.5"),
        (0x7FC0_0001, "nan"),
        (0x8000_0000, "0x80000000"),
        (0x3F03_8D07, "0x3f038d07"),
    ] {
        assert_eq!(value_text(bits), text);
    }
}

/// The program of an inline vector.
fn program(body: &str) -> Program {
    parse(&format!("== inline\nformat: 32\n{body}"))
        .unwrap()
        .remove(0)
        .programs
        .remove(0)
}

#[test]
fn a_difference_says_where_the_runs_part() {
    let run = |value: &str, code: &str| {
        program(&format!("globals: 100={value}\ncode:\n{code}  DONE\n"))
            .run()
            .unwrap()
    };
    let store = "  STORE_F 100 101\n";
    let one = run("1", store);
    assert_eq!(one.differs(&one), None);
    assert_eq!(
        one.differs(&run("2", store)),
        Some(Difference::Value(
            1,
            Place::Global(101),
            Some(Slot::from_f32(1.0).bits()),
            Some(Slot::from_f32(2.0).bits())
        ))
    );
    assert_eq!(one.differs(&run("1", "")), Some(Difference::Record(1)));
    // Two NaNs with other bits are one answer, and nothing after them is compared.
    let nan = run("nan", store);
    assert_eq!(nan.differs(&run("0xffc00001", store)), None);
    let (mut warned, quiet) = (one.clone(), one);
    warned.warnings.push("a line".to_owned());
    assert_eq!(warned.differs(&quiet), Some(Difference::Warnings));
}

#[test]
fn a_seed_makes_one_program() {
    for style in [Style::Sound, Style::Wild] {
        let (once, again) = (generate(7, style), generate(7, style));
        assert_eq!(once.progs().unwrap(), again.progs().unwrap());
        assert_eq!(once.init(), again.init());
        assert_ne!(once.progs().unwrap(), generate(8, style).progs().unwrap());
    }
}

/// How many seeds [`random_programs_reach_the_opcodes`] tries.
const SEEDS: u64 = 60;

#[test]
fn random_programs_reach_the_opcodes() {
    let mut used = BTreeSet::new();
    for seed in 0..SEEDS {
        for style in [Style::Sound, Style::Wild] {
            let program = generate(seed, style);
            program
                .run()
                .unwrap_or_else(|error| panic!("seed {seed}: {error}"));
            used.extend(
                program
                    .file
                    .statements
                    .iter()
                    .filter_map(|st| Op::from_number(st.op)),
            );
        }
    }
    // The two numbers that are no opcode, and the one FTE does not implement, only end a program.
    let missing: Vec<&str> = Op::ALL
        .into_iter()
        .filter(|op| {
            *op <= Op::ConvFu64
                && !used.contains(op)
                && !matches!(op, Op::Unused | Op::Pop | Op::Gaddress)
        })
        .map(Op::name)
        .collect();
    assert!(missing.is_empty(), "{missing:?}");
}

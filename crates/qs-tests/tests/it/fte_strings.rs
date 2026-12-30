// SPDX-License-Identifier: GPL-3.0-or-later

//! When FTEQW frees the temporary strings its builtins make (FTEVM-20).

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use qc_builtins::engine_state::EngineStrings;
use qc_edict::EdictCapacity;
use qc_progs::limits::LIMIT_MAX_EDICTS;
use qc_progs::{OpcodeSet, Progs, ReadOptions};
use qc_types::Slot;
use qc_vm::{Machine, StringValue};

use crate::shape_stairs::progs;

/// The numbers a program first has room for.
const ROOM: usize = 1024;
const HALF: usize = 512;
/// A global slot that no system global has: the first parameter's.
const PARAMETER: i32 = 4;

/// The values of `count` new strings.
fn add(strings: &mut EngineStrings, count: usize) -> Vec<i32> {
    (0..count)
        .map(|_| strings.set_temp(b"x".to_vec()))
        .collect()
}

/// Those of `values` that still have a text.
fn left(strings: &EngineStrings, values: &[i32]) -> Vec<i32> {
    let has_text = |value: &i32| strings.text(*value).is_some();
    values.iter().copied().filter(has_text).collect()
}

// spec FTEVM-20.2: strings are freed once half the numbers have one and the last number given is
// in the second half, and then all but those a word of the program's memory has the value of
// spec FTEVM-20.1: a freed number is given again, the first free one after the last one given
#[test]
fn unnamed_temporary_strings_are_freed() {
    let bytes = progs();
    let progs = Progs::read_with(&bytes, ReadOptions::UNCHECKED).unwrap();
    let capacity = EdictCapacity::at_least_ids(LIMIT_MAX_EDICTS);
    let mut machine = Machine::with_opcodes(&progs, 1, capacity, OpcodeSet::Fteqw).unwrap();
    let mut strings = EngineStrings::for_opcodes(OpcodeSet::Fteqw);

    let first = add(&mut strings, HALF);
    strings.collect(&machine);
    assert_eq!(
        left(&strings, &first).len(),
        HALF,
        "still in the first half"
    );

    machine
        .set_global(PARAMETER, Slot::from_i32(first[7]))
        .unwrap();
    let next = add(&mut strings, 1);
    strings.collect(&machine);
    assert_eq!(left(&strings, &first), [first[7]]);
    assert_eq!(left(&strings, &next).len(), 0);

    // The numbers after the last one given, then those free from 0 on, but not the one named.
    let again = add(&mut strings, ROOM - 1);
    assert_eq!(again[0], next[0]);
    assert_eq!(again[ROOM - HALF], first[0]);
    assert!(!again.contains(&first[7]));
    // Every number has a string, so the room grows.
    let more = add(&mut strings, 1);
    assert_eq!(StringValue::number(more[0]), Some(1024));
}

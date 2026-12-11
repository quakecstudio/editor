// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

use super::*;

/// The pieces' short and full names, as strings.
fn names(text: &str) -> Vec<(String, String)> {
    let parsed = PuzzleNames::parse(text.as_bytes());
    parsed
        .short_names()
        .map(|short| {
            let full = parsed.find(short).unwrap_or_default();
            (
                String::from_utf8_lossy(short).into_owned(),
                String::from_utf8_lossy(full).into_owned(),
            )
        })
        .collect()
}

fn pair(short: &str, full: &str) -> (String, String) {
    (short.to_owned(), full.to_owned())
}

// spec H2-23.7: a short name, spaces and a full name each line, the full name's trailing
// spaces cut, after the first line's count.
#[test]
fn each_line_names_a_piece() {
    assert_eq!(
        names("2\r\nkey1 Ancient Key  \t\r\n\r\n  gem\t Blue Gem\n"),
        [pair("key1", "Ancient Key"), pair("gem", "Blue Gem")]
    );
}

// spec H2-23.7: a line with no space, or no word after it, names nothing.
#[test]
fn a_line_without_a_full_name_is_skipped() {
    assert_eq!(
        names("3\nlonely\nshort   \nkey Key\n"),
        [pair("key", "Key")]
    );
}

// spec H2-23.7: it reads while it has read no more than the count, one past it.
#[test]
fn it_reads_one_line_past_the_count() {
    assert_eq!(
        names("1\na A\nb B\nc C\n"),
        [pair("a", "A"), pair("b", "B")]
    );
}

// spec H2-23.7: a count below 1, a file of one line or a NUL ends the names.
#[test]
fn a_bad_count_or_end_reads_nothing() {
    assert!(names("0\na A\n").is_empty());
    assert!(names("x\na A\n").is_empty());
    assert!(names("2").is_empty());
    assert!(names("2\n \n").is_empty());
    assert_eq!(names("2\na A\0\nb B\n"), [pair("a", "A")]);
    assert_eq!(
        names("2\na A"),
        [pair("a", "A")],
        "the last line needs no newline"
    );
}

// spec H2-23.7: the count is held to 256.
#[test]
fn the_count_is_held_to_256() {
    let text: String = core::iter::once("9999\n".to_owned())
        .chain((0..300).map(|n| format!("p{n} Piece\n")))
        .collect();
    assert_eq!(names(&text).len(), 257);
}

// spec H2-23.7: CL_FindPuzzleString matches the short name case aside.
#[test]
fn finding_ignores_case() {
    let parsed = PuzzleNames::parse(b"1\nKey1 Ancient Key\n");
    assert_eq!(parsed.find(b"kEY1"), Some(&b"Ancient Key"[..]));
    assert_eq!(parsed.find(b"key2"), None);
}

// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::string_slice,
    clippy::panic,
    reason = "test code: a failed unwrap or index is a failed test; the numbers are the spec's"
)]

use proptest::prelude::*;

use super::{WrappedLine, com_advance_line_wrapped, com_word_length, com_word_wrap, q_isspace};

/// The vectors recorded from QuakeSpasm's own functions
/// (`docs/spec/vectors/rerelease/README.md`).
const VECTORS: &str = include_str!("../../../../docs/spec/vectors/rerelease/word-wrap.tsv");

/// The bytes of a vector's escaped field: `\n`, `\t`, `\\` and `\xNN`.
fn unescape(field: &str) -> Vec<u8> {
    let bytes = field.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'\\' {
            out.push(bytes[i]);
            i += 1;
            continue;
        }
        match bytes[i + 1] {
            b'n' => out.push(b'\n'),
            b't' => out.push(b'\t'),
            b'\\' => out.push(b'\\'),
            b'x' => {
                out.push(u8::from_str_radix(&field[i + 2..i + 4], 16).unwrap());
                i += 2;
            }
            other => panic!("unknown escape \\{}", char::from(other)),
        }
        i += 2;
    }
    out
}

// spec RRE-5.3, RRE-5.4: every vector recorded from QuakeSpasm's COM_WordWrap at the pinned
// commit gives the bytes QuakeSpasm left
#[test]
fn the_recorded_vectors_wrap_as_quakespasm_wrapped_them() {
    let mut checked = 0;
    for row in VECTORS.lines() {
        let fields: Vec<&str> = row.split('\t').collect();
        let [name, maxcols, dstsize, input, output] = fields[..] else {
            panic!("a vector has five fields: {row}");
        };
        let maxcols: i32 = maxcols.parse().unwrap();
        let wrapped = com_word_wrap(
            &unescape(input),
            dstsize.parse().unwrap(),
            usize::try_from(maxcols).ok(),
        );
        assert_eq!(wrapped, unescape(output), "{name}");
        checked += 1;
    }
    assert_eq!(checked, 34);
}

// spec RRE-5.3: q_isspace is a space, tab, newline, carriage return, form feed or vertical
// tab, and nothing else
#[test]
fn the_six_spaces() {
    let spaces: Vec<u8> = (0..=u8::MAX).filter(|&c| q_isspace(c)).collect();
    assert_eq!(spaces, [b'\t', b'\n', 0x0b, 0x0c, b'\r', b' ']);
}

// spec RRE-5.3: a word runs to the first space or the end
#[test]
fn a_word_ends_at_a_space_or_the_end() {
    assert_eq!(com_word_length(b""), 0);
    assert_eq!(com_word_length(b" ab"), 0);
    assert_eq!(com_word_length(b"ab cd"), 2);
    assert_eq!(com_word_length(b"ab\tcd"), 2);
    assert_eq!(com_word_length(b"abcd"), 4);
}

// spec RRE-5.3: a line ends at a newline, which is used up; before the word that would pass
// the limit, with the space before it kept; at the limit inside a word longer than it; and a
// space right after a full line is used up
#[test]
fn a_line_ends_where_quakespasm_ends_it() {
    let line = |text: &[u8], max| com_advance_line_wrapped(text, max);
    let taken = |len, consumed| WrappedLine { len, consumed };
    assert_eq!(line(b"ab\ncd", 5), taken(2, 3), "a newline");
    assert_eq!(line(b"\ncd", 5), taken(0, 1), "an empty line");
    assert_eq!(
        line(b"ab cdef", 5),
        taken(3, 3),
        "the next word does not fit"
    );
    assert_eq!(line(b"ab cd", 5), taken(5, 5), "the text ends at the limit");
    assert_eq!(line(b"abcdefg", 5), taken(5, 5), "a word past the limit");
    assert_eq!(
        line(b"a bcdefgh", 5),
        taken(5, 5),
        "a long word after a short"
    );
    assert_eq!(
        line(b"abcde fg", 5),
        taken(5, 6),
        "a space after a full line"
    );
    assert_eq!(
        line(b"abcde\nfg", 5),
        taken(5, 6),
        "a newline after a full line"
    );
    assert_eq!(
        line(b"abcdefg", 4),
        taken(4, 4),
        "one under the word's length"
    );
    assert_eq!(line(b"abcd", 4), taken(4, 4), "a word of the limit");
    assert_eq!(line(b"ab", 5), taken(2, 2), "the text ends first");
    assert_eq!(line(b"     x", 3), taken(3, 4), "spaces to the limit");
}

// spec RRE-5.4: no columns, or none above zero, is a copy cut to the room; a size of zero
// leaves nothing; the newline between lines is left out when the room is short by one
#[test]
fn the_copy_and_the_room() {
    assert_eq!(com_word_wrap(b"abcdefgh", 6, None), b"abcde");
    assert_eq!(com_word_wrap(b"abcdefgh", 6, Some(0)), b"abcde");
    assert_eq!(com_word_wrap(b"abc", 9, None), b"abc");
    assert_eq!(com_word_wrap(b"abc", 0, None), b"");
    assert_eq!(com_word_wrap(b"abc", 0, Some(2)), b"");
    assert_eq!(com_word_wrap(b"abc", 1, Some(2)), b"");
    assert_eq!(com_word_wrap(b"ab cd ef", 9, Some(2)), b"ab\ncd\nef");
    // Room for 5: "ab", a newline, "cd", then no newline since `ofs + 1 < dstsize` fails.
    assert_eq!(com_word_wrap(b"ab cd ef", 6, Some(2)), b"ab\ncd");
    assert_eq!(com_word_wrap(b"ab cd ef", 7, Some(2)), b"ab\ncde");
    assert_eq!(com_word_wrap(b"ab cd ef", 8, Some(2)), b"ab\ncd\ne");
}

proptest! {
    // spec RRE-5.4: the wrap keeps at most the room, and with the room to spare no line is
    // longer than the columns and the bytes that are not spaces are the text's, in order
    #[test]
    fn wrapped_text_keeps_its_words(
        text in proptest::collection::vec(prop_oneof![Just(b' '), Just(b'\n'), 97_u8..103], 0..200),
        columns in 1_usize..50,
        room in 0_usize..300,
    ) {
        let cut = com_word_wrap(&text, room, Some(columns));
        prop_assert!(cut.len() <= room.saturating_sub(1));
        let whole = com_word_wrap(&text, text.len() * 2 + 2, Some(columns));
        for line in whole.split(|&c| c == b'\n') {
            prop_assert!(line.len() <= columns);
        }
        let words = |bytes: &[u8]| -> Vec<u8> {
            bytes.iter().copied().filter(|&c| !q_isspace(c)).collect()
        };
        prop_assert_eq!(words(&whole), words(&text));
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use super::{
    Bytes, FIRST_HANDLE, Files, LONGEST_BUFFER_LINE, LONGEST_FILE, LONGEST_LINE, Line, MOST_OPEN,
    Mode, NoFile, OpenFile, clean_path, lines,
};

fn file(mode: Mode, bytes: &[u8]) -> OpenFile {
    OpenFile::new(b"data/a".to_vec(), mode, Bytes::Ours(bytes.to_vec()))
}

// spec FTEBI-11.3: 256 files at most, and a closed one's handle is given again
#[test]
fn handles_are_given_again() {
    let mut files = Files::default();
    for _ in 0..MOST_OPEN {
        assert!(files.has_room());
        files.open(file(Mode::Read, b""));
    }
    assert!(!files.has_room());
    let last = FIRST_HANDLE + 255.0;
    assert_eq!(files.close(last), Ok(file(Mode::Read, b"")));
    assert_eq!(files.get(last), Err(NoFile::Closed));
    assert_eq!(files.get(last + 1.0), Err(NoFile::OutOfRange));
    assert_eq!(files.get(FIRST_HANDLE - 1.0), Err(NoFile::OutOfRange));
    assert_eq!(files.open(file(Mode::Read, b"")).to_bits(), last.to_bits());
    assert_eq!(files.close_all().len(), MOST_OPEN);
    assert_eq!(files.get(last), Err(NoFile::Closed));
}

// spec FTEBI-11.4: a line's end, and the byte that finds no room
#[test]
fn a_long_line_loses_a_byte() {
    let text = [&vec![b'a'; LONGEST_LINE][..], b"bcd"].concat();
    let mut open = file(Mode::Read, &text);
    assert_eq!(open.line(), Line::Text(vec![b'a'; LONGEST_LINE]));
    assert_eq!(open.line(), Line::Text(b"cd".to_vec()));
    assert_eq!(open.line(), Line::End);
    // A 0 needs two bytes, so it ends a line one byte sooner.
    for (size, line) in [
        (LONGEST_LINE - 1, LONGEST_LINE - 1),
        (LONGEST_LINE - 2, LONGEST_LINE),
    ] {
        let text = [&vec![b'a'; size][..], b"\0b"].concat();
        let read = match file(Mode::Read, &text).line() {
            Line::Text(read) => read.len(),
            Line::End | Line::Address(_) => 0,
        };
        assert_eq!(read, line, "{size}");
    }
}

// spec FTEBI-11.4: a line of `fgets` has 4095 bytes at most
// spec FTEBI-11.12: and one of `buf_loadfile` 8191
#[test]
fn the_longest_lines() {
    let text = vec![b'a'; 10_000];
    assert_eq!(file(Mode::Read, &text).line(), Line::Text(vec![b'a'; 4095]));
    assert_eq!(lines(&text).first().map(Vec::len), Some(8191));
}

// spec FTEBI-11.7: a file is told of when closing it would write it
#[test]
fn some_modes_write() {
    let modes = [0, 1, 2, 3, 4, 5, 6].map(|number| Mode::from_parm(number).unwrap());
    let written = modes.map(|mode| file(mode, b"").is_written());
    assert_eq!(written, [false, true, true, false, false, false, true]);
}

// spec FTEBI-11.9: a file does not grow past the most it may have
#[test]
fn a_file_has_a_largest_size() {
    let mut open = file(Mode::Write, b"");
    open.at = LONGEST_FILE;
    assert_eq!(open.write(b"a"), (0, None));
    assert_eq!((open.at, open.len), (LONGEST_FILE, 0));
    open.resize(LONGEST_FILE + 1);
    assert_eq!(open.len, 0);
    let mut read = file(Mode::Read, b"abc");
    read.resize(5);
    assert_eq!(read.len, 3);
    read.at = 7;
    assert_eq!(read.read(1), Some(Vec::new()));
}

// spec FTEBI-11.12: a line's `\r` goes, but not at the file's end; a long line is two
#[test]
fn a_buffers_lines() {
    let text = |parts: &[&[u8]]| parts.iter().map(|part| part.to_vec()).collect::<Vec<_>>();
    assert_eq!(lines(b""), text(&[]));
    assert_eq!(lines(b"a\r\n\nb\0c\nd\r"), text(&[b"a", b"", b"b", b"d\r"]));
    assert_eq!(lines(b"a\n"), text(&[b"a"]));
    let long = vec![b'a'; LONGEST_BUFFER_LINE + 1];
    let sizes: Vec<usize> = lines(&long).iter().map(Vec::len).collect();
    assert_eq!(sizes, [LONGEST_BUFFER_LINE, 1]);
}

// spec FTEBI-11.8: a path in the game, with one `/` between its folders
#[test]
fn a_path_is_cleaned() {
    let clean = |name: &[u8]| clean_path(name);
    assert_eq!(clean(b"a\\b//c"), Some(b"a/b/c".to_vec()));
    assert_eq!(clean(b"maps/"), Some(b"maps/".to_vec()));
    for refused in [
        &b""[..],
        b"/a",
        b"\\a",
        b"a:b",
        b"a/../b",
        b"./a",
        b"a/.b",
        b"a/ .b",
        b"a/ ",
    ] {
        assert_eq!(clean(refused), None, "{refused:?}");
    }
}

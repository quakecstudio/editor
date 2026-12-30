// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! What each key does to the line, and the lines that were typed before.

use qs_bytes::unicode::Encoding;

use super::{
    BACKSPACE, DELETE, END, Edited, HOME, InputLine, KeyBinds, KeyNumber, LEFT, RIGHT,
    with_pictures,
};
use crate::fteqw::client_program::Clipboard;

const NO_KEY: KeyNumber = KeyNumber::new(0);
const CTRL: KeyNumber = KeyNumber::LEFT_CTRL;
const ALT: KeyNumber = KeyNumber::LEFT_ALT;

fn line_of(text: &str) -> InputLine {
    let mut line = InputLine::default();
    line.insert(text.as_bytes());
    line
}

/// The line with `|` at its cursor.
fn shown(line: &InputLine) -> String {
    let (before, after) = line.text().split_at(line.cursor());
    let [before, after] = [before, after].map(String::from_utf8_lossy);
    format!("{before}|{after}")
}

/// What `text` becomes with its cursor at the end, by `keys`, while `held` are down.
fn edited(text: &str, held: &[KeyNumber], keys: &[KeyNumber]) -> String {
    let mut binds = KeyBinds::default();
    for key in held {
        binds.press(*key);
    }
    let mut line = line_of(text);
    for key in keys {
        line.edit((*key, 0), &binds, Encoding::Quake);
    }
    shown(&line)
}

fn typed(held: &[KeyNumber], character: char) -> String {
    let mut binds = KeyBinds::default();
    for key in held {
        binds.press(*key);
    }
    let mut line = InputLine::default();
    line.edit((NO_KEY, u32::from(character)), &binds, Encoding::Quake);
    String::from_utf8_lossy(line.text()).into_owned()
}

// spec CSM-28.9: the arrows, home, end, delete and backspace, and whole words with ctrl
#[test]
fn keys_move_the_cursor_and_delete() {
    let [left, right, delete] = [LEFT[0], RIGHT[0], DELETE[0]];
    assert_eq!(edited("abc", &[], &[left]), "ab|c");
    assert_eq!(edited("abc", &[], &[HOME[0], right]), "a|bc");
    assert_eq!(edited("abc", &[], &[HOME[1], END[1]]), "abc|");
    // At the end the right arrow types a space, and delete goes back.
    assert_eq!(edited("abc", &[], &[right]), "abc |");
    assert_eq!(edited("abc", &[], &[delete]), "ab|");
    assert_eq!(edited("abc", &[], &[left, delete]), "ab|");
    assert_eq!(edited("abc", &[], &[left, BACKSPACE]), "a|c");
    assert_eq!(edited("", &[], &[BACKSPACE, left]), "|");
    assert_eq!(edited("one two ", &[CTRL], &[left]), "one |two ");
    assert_eq!(edited("one two", &[CTRL], &[HOME[0], right]), "one |two");
    assert_eq!(
        edited("a\u{e9}\u{263a}", &[], &[left, BACKSPACE]),
        "a|\u{263a}"
    );
}

// spec CSM-28.9: the cursor passes a link as one character, unless alt is held
#[test]
fn a_link_is_one_character() {
    let link = "a^[text\\key\\v^]b";
    let left = LEFT[0];
    assert_eq!(edited(link, &[], &[left, left]), "a|^[text\\key\\v^]b");
    assert_eq!(edited(link, &[], &[left, BACKSPACE]), "a|b");
    assert_eq!(
        edited(link, &[], &[left, left, RIGHT[0]]),
        "a^[text\\key\\v^]|b"
    );
    assert_eq!(edited(link, &[ALT], &[left, left]), "a^[text\\key\\v^|]b");
    // The second of two `^` marks nothing.
    assert_eq!(edited("a^^]", &[], &[left]), "a^^|]");
}

// spec CSM-28.9: with ctrl or alt a key types one of Quake's own characters
#[test]
fn ctrl_and_alt_type_quakes_characters() {
    assert_eq!(typed(&[], 'a'), "a");
    assert_eq!(typed(&[CTRL], '3'), "\u{e015}");
    assert_eq!(typed(&[CTRL], '['), "\u{e010}");
    assert_eq!(typed(&[ALT], 'a'), "\u{e0e1}");
    assert_eq!(typed(&[], '\u{1}'), "\u{e083}");
    assert_eq!(typed(&[], '\u{0}'), "");
}

// spec CSM-28.9: ctrl with C, V, X and U
#[test]
fn ctrl_copies_pastes_and_clears() {
    let mut binds = KeyBinds::default();
    binds.press(CTRL);
    let mut line = line_of("ab");
    let key = |line: &mut InputLine, character: char| {
        line.edit((NO_KEY, u32::from(character)), &binds, Encoding::Quake)
    };
    assert_eq!(key(&mut line, 'c'), Edited::Copy);
    assert_eq!(key(&mut line, 'V'), Edited::Paste(Clipboard::Copied));
    assert_eq!(key(&mut line, 'x'), Edited::Cut(b"ab".to_vec()));
    assert_eq!(shown(&line), "|");
    line.insert(b"x\ny\r");
    assert_eq!(shown(&line), "x;y |");
    assert_eq!(key(&mut line, 'u'), Edited::Taken);
    assert_eq!(shown(&line), "|");
}

// spec CSM-28.10: the lines typed before come back, the empty ones not, and are kept in a file
#[test]
fn typed_lines_are_remembered() {
    let mut line = InputLine::default();
    line.load(b"one\r\ntwo\n\nthree\n");
    line.look_back();
    assert_eq!(shown(&line), "three|");
    line.look_back();
    assert_eq!(shown(&line), "two|");
    line.look_forward();
    assert_eq!(shown(&line), "three|");
    line.look_forward();
    assert_eq!(shown(&line), "|");
    line.insert(b"four");
    line.enter();
    assert_eq!(line.history(), b"one\ntwo\nthree\nfour\n");
    let mut line = InputLine::default();
    line.look_back();
    assert_eq!(shown(&line), "|");
}

// spec CSM-28.10: a name that no picture has stays as it is typed
#[test]
fn short_names_are_replaced() {
    let table = [(b":a:".to_vec(), b"<A>".to_vec())];
    assert_eq!(with_pictures(b"x:a::b:a:", &table), b"x<A>:b<A>");
    assert_eq!(with_pictures(b"", &table), b"");
}

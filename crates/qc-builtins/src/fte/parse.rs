// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, COM_StringParse, COM_ParseCString, COM_QuotedString

//! How FTE cuts a text into words, and puts a text in quotes so that it is one word (FTEBI-10).

use qc_vm::convert::float_to_int;

use crate::engine_state::EngineState;
use crate::tokenize::TokenIndex;
use qs_bytes::cursor::Cursor;

/// `com_token`: the longest word, with its ending 0.
const LONGEST_WORD: usize = 65536;
/// The bytes `COM_QuotedString` keeps for the quotes and the 0 of a text with escapes, and of one
/// without.
const ROOM_WITH_ESCAPES: usize = 4;
const ROOM: usize = 3;
const DIGIT_BITS: u32 = 4;
const HEXADECIMAL: u32 = 16;

/// What cuts a text into words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Words {
    /// `qctokenize`: a bracket, a comma, a colon or a semicolon is a word, and `'` is a quote.
    Program,
    /// As the console cuts a command.
    Console,
}

/// `dpcompat_console`: what a `\` does between quotes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Escapes {
    /// Nothing, and `""` is one `"`.
    None,
    /// As in DarkPlaces, `\"` is a `"` and `\\` a `\`.
    DarkPlaces,
}

impl Words {
    /// Whether `byte` is a word of its own.
    const fn is_word(self, byte: u8) -> bool {
        match self {
            Self::Program => matches!(
                byte,
                b'\n' | b'{' | b'}' | b')' | b'(' | b']' | b'[' | b'\'' | b':' | b',' | b';'
            ),
            Self::Console => false,
        }
    }

    /// `COM_StringParse` with no macros: the word at `at` of `text`, and where the next one may
    /// start. `None` at the end of the text.
    #[must_use]
    pub(crate) fn next(self, text: &[u8], at: usize, escapes: Escapes) -> Option<(Vec<u8>, usize)> {
        let mut text = Cursor { text, at };
        loop {
            match (text.peek(0), text.peek(1)) {
                (0, _) => return None,
                (b'\n', _) => {
                    text.skip(1);
                    return Some((vec![b'\n'], text.at));
                }
                (0..=b' ', _) => text.skip(1),
                (b'/', b'/') => {
                    while !matches!(text.peek(0), 0 | b'\n') {
                        text.skip(1);
                    }
                }
                (b'/', b'*') if self == Self::Console => {
                    text.skip(2);
                    while text.peek(0) != 0 {
                        if (text.peek(0), text.peek(1)) == (b'*', b'/') {
                            text.skip(2);
                            break;
                        }
                        text.skip(1);
                    }
                }
                _ => break,
            }
        }
        let word = match (text.peek(0), text.peek(1)) {
            (b'\\', b'"') => {
                text.skip(2);
                c_string(&mut text, LONGEST_WORD)
            }
            (b'"', _) => {
                text.skip(1);
                match escapes {
                    Escapes::None => text.plain_string(),
                    Escapes::DarkPlaces => text.dark_places_string(),
                }
            }
            (b'\'', _) if self == Self::Program => {
                text.skip(1);
                text.single_quoted()
            }
            (byte, _) if self.is_word(byte) => {
                text.skip(1);
                vec![byte]
            }
            _ => self.bare(&mut text),
        };
        Some((word, text.at))
    }

    fn bare(self, text: &mut Cursor<'_>) -> Vec<u8> {
        let mut word = Vec::new();
        loop {
            if word.len() >= LONGEST_WORD.saturating_sub(1) {
                return word;
            }
            word.push(text.take());
            let next = text.peek(0);
            if next <= b' ' || self.is_word(next) {
                return word;
            }
        }
    }
}

/// The strings that a text has in quotes, each read from after its first quote.
trait QuotedText {
    fn plain_string(&mut self) -> Vec<u8>;
    fn dark_places_string(&mut self) -> Vec<u8>;
    fn single_quoted(&mut self) -> Vec<u8>;
}

impl QuotedText for Cursor<'_> {
    /// The text up to the next `"` that is not two of them.
    fn plain_string(&mut self) -> Vec<u8> {
        let mut word = Vec::new();
        while word.len() < LONGEST_WORD.saturating_sub(1) {
            match self.peek(0) {
                0 => break,
                b'"' => {
                    self.skip(1);
                    if self.peek(0) != b'"' {
                        break;
                    }
                }
                _ => {}
            }
            word.push(self.take());
        }
        word
    }

    fn dark_places_string(&mut self) -> Vec<u8> {
        let mut word = Vec::new();
        while word.len() < LONGEST_WORD.saturating_sub(1) {
            match (self.peek(0), self.peek(1)) {
                (0, _) => break,
                (b'\\', b'"' | b'\\') => self.skip(1),
                (b'"', _) => {
                    self.skip(1);
                    break;
                }
                _ => {}
            }
            word.push(self.take());
        }
        word
    }

    /// The text up to the next `'`. FTE reads two of them in a way of its own, and takes the byte after
    /// the text's end for one of the text.
    fn single_quoted(&mut self) -> Vec<u8> {
        let mut word = Vec::new();
        while word.len() < LONGEST_WORD.saturating_sub(1) {
            let mut byte = self.take();
            if byte == b'\'' {
                byte = self.peek(0);
                if byte != b'\'' {
                    break;
                }
                while byte == b'\'' {
                    word.push(byte);
                    self.skip(1);
                    byte = self.peek(1);
                }
            }
            if byte == 0 {
                break;
            }
            word.push(byte);
        }
        word
    }
}

/// `COM_ParseCString` after its first `"`: a text with C's escapes, in `size` bytes.
pub(super) fn c_string(text: &mut Cursor<'_>, size: usize) -> Vec<u8> {
    let mut word = Vec::new();
    while word.len() < size.saturating_sub(2) {
        let byte = match text.peek(0) {
            b'\\' => {
                text.skip(1);
                match text.take() {
                    b'\r' => {
                        if text.peek(0) == b'\n' {
                            text.skip(1);
                        }
                        continue;
                    }
                    b'\n' => continue,
                    b'n' => b'\n',
                    b't' => b'\t',
                    b'r' => b'\r',
                    b'x' => hexadecimal(text),
                    byte @ (b'$' | b'\\' | b'\'' | b'"') => byte,
                    _ => b'?',
                }
            }
            b'"' => {
                text.skip(1);
                break;
            }
            _ => text.take(),
        };
        if byte == 0 {
            break;
        }
        word.push(byte);
    }
    word
}

/// The number that up to two hexadecimal digits make.
fn hexadecimal(text: &mut Cursor<'_>) -> u8 {
    let mut value = 0_u32;
    for _ in 0..2 {
        let Some(digit) = char::from(text.peek(0)).to_digit(HEXADECIMAL) else {
            break;
        };
        text.skip(1);
        value = value.wrapping_shl(DIGIT_BITS) | digit;
    }
    value.to_le_bytes()[0]
}

/// `COM_QuotedString`: `text` as one word, in `size` bytes with its ending 0.
#[must_use]
pub fn quoted(text: &[u8], size: usize, escapes: Escapes) -> Vec<u8> {
    let has = |wanted: u8| text.contains(&wanted);
    let is_escaped = has(b'\r') || has(b'\n') || (escapes == Escapes::None && has(b'"'));
    let (kept, opening): (usize, &[u8]) = if is_escaped {
        (ROOM_WITH_ESCAPES, b"\\\"")
    } else {
        (ROOM, b"\"")
    };
    let mut room = size.saturating_sub(kept);
    let least = if is_escaped || escapes == Escapes::DarkPlaces {
        2
    } else {
        1
    };
    let mut out = opening.to_vec();
    for byte in text {
        if room < least {
            break;
        }
        let escape = match byte {
            b'\n' => Some(b'n'),
            b'\r' => Some(b'r'),
            b'\t' if is_escaped => Some(b't'),
            b'\'' | b'"' | b'\\' | b'$' if is_escaped => Some(*byte),
            b'"' | b'\\' if escapes == Escapes::DarkPlaces => Some(*byte),
            _ => None,
        };
        if escape.is_some() {
            out.push(b'\\');
            room = room.saturating_sub(1);
        }
        out.push(escape.unwrap_or(*byte));
        room = room.saturating_sub(1);
    }
    out.push(b'"');
    out
}

impl EngineState {
    /// `dpcompat_console`.
    pub(crate) fn escapes(&self) -> Escapes {
        let value = self.cvars.value("dpcompat_console").unwrap_or(0.0);
        if float_to_int(value) == 0 {
            Escapes::None
        } else {
            Escapes::DarkPlaces
        }
    }

    /// The console's word at `at` of `text`, and where the next one may start (FTEBI-10.2). `None`
    /// at the end of the text.
    #[must_use]
    pub fn console_word(&self, text: &[u8], at: usize) -> Option<(Vec<u8>, usize)> {
        Words::Console.next(text, at, self.escapes())
    }

    /// `text` in quotes, as the console reads it again (FTEBI-10.5).
    #[must_use]
    pub fn quoted(&self, text: &[u8]) -> Vec<u8> {
        quoted(text, LONGEST_WORD, self.escapes())
    }

    /// Cuts `text` into the words that `argv` gives the program, as `tokenize` does, and returns
    /// the first.
    pub fn cut_for_program(&mut self, text: &[u8]) -> Option<Vec<u8>> {
        self.keep_words(text, Words::Program);
        self.tokens.text(TokenIndex::new(0)).map(<[u8]>::to_vec)
    }

    /// The words of `text`, kept for `argv`; returns how many.
    pub(crate) fn keep_words(&mut self, text: &[u8], words: Words) -> usize {
        let escapes = self.escapes();
        let tokens = &mut self.tokens;
        tokens.clear();
        let mut at = 0_usize;
        loop {
            // A word starts after every space, line ends too.
            let rest = text.get(at..).unwrap_or_default();
            let spaces = rest
                .iter()
                .take_while(|byte| matches!(byte, 1..=b' '))
                .count();
            at = at.saturating_add(spaces);
            let Some((word, end)) = words.next(text, at, escapes) else {
                return tokens.count();
            };
            tokens.push(word, at..end);
            at = end;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Escapes, LONGEST_WORD, Words, quoted};

    fn words(words: Words, text: &[u8]) -> Vec<Vec<u8>> {
        let mut at = 0;
        let mut found = Vec::new();
        while let Some((word, next)) = words.next(text, at, Escapes::None) {
            found.push(word);
            at = next;
        }
        found
    }

    // spec FTEBI-10.2: C's escapes, and the text's end inside one
    #[test]
    fn a_c_string_has_escapes() {
        for (text, word) in [
            (&br#"\"\r\$\'\"\q""#[..], &b"\r$'\"?"[..]),
            (b"\\\"a\\\r\nb\\\nc\"", b"abc"),
            (br#"\"\x4""#, b"\x04"),
            (br#"\"\xzz""#, b""),
            (br#"\"open"#, b"open"),
        ] {
            let found = words(Words::Console, text);
            assert_eq!(found.first().map(Vec::as_slice), Some(word), "{text:?}");
        }
    }

    // spec FTEBI-10.1: a longer word than FTE's buffer is two
    #[test]
    fn a_word_ends_at_the_buffers_end() {
        let most = LONGEST_WORD - 1;
        for (size, count) in [(most, 1), (most + 1, 2)] {
            let found = words(Words::Program, &vec![b'a'; size]);
            assert_eq!(
                (found.first().map(Vec::len), found.len()),
                (Some(most), count)
            );
        }
    }

    // spec FTEBI-10.1: a word that no quote ends goes to the text's end
    // spec FTEBI-10.2: and so with DarkPlaces' escapes, where a word ends at the buffer's end too
    #[test]
    fn an_open_quote_ends_with_the_text() {
        for escapes in [Escapes::None, Escapes::DarkPlaces] {
            let read = |text: &[u8]| Words::Program.next(text, 0, escapes);
            assert_eq!(read(b"\"open"), Some((b"open".to_vec(), 5)));
            let long = [b"\"".to_vec(), vec![b'a'; LONGEST_WORD]].concat();
            let (word, next) = read(&long).unwrap_or_default();
            assert_eq!((word.len(), next), (LONGEST_WORD - 1, LONGEST_WORD));
        }
        let long = [b"'".to_vec(), vec![b'a'; LONGEST_WORD]].concat();
        let (word, _) = Words::Program
            .next(&long, 0, Escapes::None)
            .unwrap_or_default();
        assert_eq!(word.len(), LONGEST_WORD - 1);
        // C's escapes leave room for one byte more.
        let long = [b"\\\"".to_vec(), vec![b'a'; LONGEST_WORD]].concat();
        let (word, _) = Words::Program
            .next(&long, 0, Escapes::None)
            .unwrap_or_default();
        assert_eq!(word.len(), LONGEST_WORD - 2);
    }

    // spec FTEBI-10.5: what does not fit is cut, and the closing quote stays
    #[test]
    fn a_quoted_text_is_cut() {
        let cut = |text: &[u8], size| quoted(text, size, Escapes::None);
        assert_eq!(cut(b"abcdef", 6), b"\"abc\"");
        assert_eq!(cut(b"a\nb\nc", 9), br#"\"a\nb""#);
    }
}

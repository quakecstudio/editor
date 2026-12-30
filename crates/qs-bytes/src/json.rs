// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/json.c, JSON_Parse, JSON_ParseNode, JSON_ParseString, JSON_SkipWhite, JSON_ReadBody, JSON_ReadFloat, JSON_FindChild, JSON_GetInteger, JSON_GetUInteger

//! JSON as FTE reads it (FTEBI-17), which is more lenient than the standard.

use crate::atof::atof;
use crate::cursor::Cursor;
use crate::integer::{strtoll, strtoull};
use crate::unicode::utf8_encode;

/// `MAX_QPATH-1`: how much of a number's text is read.
const LONGEST_NUMBER: usize = 63;
/// How deep a value may be inside others. FTE has no limit but its stack.
const MOST_NESTED: usize = 1000;
/// The byte order mark of a UTF-8 text.
const BYTE_ORDER_MARK: &[u8] = b"\xef\xbb\xbf";
/// How many digits `\u` has.
const ESCAPE_DIGITS: usize = 4;
const HEX: u32 = 16;
/// C's `\b` and `\f`.
const BACKSPACE: u8 = 0x08;
const FORM_FEED: u8 = 0x0c;
/// The first code of a pair of codes, `0xd800` to `0xdbff`.
const HIGH_SURROGATE: u32 = 0xd800;
/// The second code of a pair, `0xdc00` to `0xdfff`.
const LOW_SURROGATE: u32 = 0xdc00;
const LAST_SURROGATE: u32 = 0xdfff;
/// The first character that a pair stands for.
const FIRST_PAIRED: u32 = 0x10000;
/// How many second codes there are.
const PAIRED_CODES: u32 = 0x400;

/// What a value is, `json_type_string` and the ones after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JsonType {
    String,
    Number,
    Object,
    Array,
    True,
    False,
    Null,
}

impl JsonType {
    const ALL: [Self; 7] = [
        Self::String,
        Self::Number,
        Self::Object,
        Self::Array,
        Self::True,
        Self::False,
        Self::Null,
    ];

    #[must_use]
    pub const fn number(self) -> i32 {
        self as i32
    }

    #[must_use]
    pub fn from_number(number: i32) -> Option<Self> {
        Self::ALL.get(usize::try_from(number).ok()?).copied()
    }
}

/// A value and its name: the key in an object, the place in an array.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Json {
    pub name: Vec<u8>,
    pub kind: JsonType,
    /// What was written for a value that is no object or array, without its quotes.
    body: Vec<u8>,
    pub children: Vec<Self>,
}

impl Json {
    /// `JSON_Parse`: the one value of `text`.
    #[must_use]
    pub fn parse(text: &[u8]) -> Option<Self> {
        let mut text = Cursor {
            text: text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(text),
            at: 0,
        };
        let value = text.json_value(Vec::new(), 0);
        text.skip_blanks();
        value.filter(|_| text.at == text.text.len())
    }

    /// How many values there are in this one, itself with them.
    #[must_use]
    pub fn count(&self) -> usize {
        self.children
            .iter()
            .fold(1, |sum, child| sum.saturating_add(child.count()))
    }

    /// What a number is read from.
    fn number_text(&self) -> &[u8] {
        self.body.get(..LONGEST_NUMBER).unwrap_or(&self.body)
    }

    /// `JSON_ReadFloat`.
    #[must_use]
    pub fn number(&self) -> f64 {
        atof(self.number_text())
    }

    /// `JSON_GetInteger`: a whole number, `true` as 1 and `false` as 0. `None` when more than a
    /// number is written.
    #[must_use]
    pub fn integer(&self) -> Option<i64> {
        self.whole(strtoll)
    }

    /// `JSON_GetUInteger`.
    #[must_use]
    pub fn unsigned(&self) -> Option<u64> {
        self.whole(strtoull)
    }

    fn whole<T: From<bool>>(&self, read: fn(&[u8]) -> (T, usize)) -> Option<T> {
        match self.number_text() {
            b"false" => Some(T::from(false)),
            b"true" => Some(T::from(true)),
            text => {
                let (number, length) = read(text);
                (length == text.len()).then_some(number)
            }
        }
    }

    /// `JSON_FindChild`: the first value with a name.
    #[must_use]
    pub fn child(&self, name: &[u8]) -> Option<&Self> {
        self.children.iter().find(|child| child.name == name)
    }

    /// `JSON_ReadBody`: a string's text.
    #[must_use]
    pub fn text(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.body.len());
        let mut body = Cursor {
            text: &self.body,
            at: 0,
        };
        while body.at < body.text.len() {
            let byte = body.take();
            if byte != b'\\' || body.at == body.text.len() {
                out.push(byte);
                continue;
            }
            match body.take() {
                mark @ (b'"' | b'\\' | b'/') => out.push(mark),
                b'b' => out.push(BACKSPACE),
                b'f' => out.push(FORM_FEED),
                b'n' => out.push(b'\n'),
                b'r' => out.push(b'\r'),
                b't' => out.push(b'\t'),
                mark => match (mark, body.escaped_code()) {
                    (b'u', Some(code)) => out.extend(utf8_encode(code)),
                    _ => out.extend([b'\\', mark]),
                },
            }
        }
        out
    }
}

impl Cursor<'_> {
    /// `JSON_SkipWhite`: goes past blanks and comments.
    fn skip_blanks(&mut self) {
        loop {
            match (self.peek(0), self.peek(1)) {
                (b' ' | b'\t' | b'\r' | b'\n', _) => self.skip(1),
                (b'/', b'/') => {
                    while !matches!(self.peek(0), 0 | b'\r' | b'\n') {
                        self.skip(1);
                    }
                }
                (b'/', b'*') => {
                    self.skip(2);
                    while self.peek(1) != 0 {
                        if (self.peek(0), self.peek(1)) == (b'*', b'/') {
                            self.skip(2);
                            break;
                        }
                        self.skip(1);
                    }
                }
                _ => return,
            }
        }
    }

    /// The code of a `\u`, whose digits are next. Two of them may stand for one character.
    fn escaped_code(&mut self) -> Option<u32> {
        let code = self.hex_digits(0)?;
        if !(HIGH_SURROGATE..LOW_SURROGATE).contains(&code) {
            self.skip(ESCAPE_DIGITS);
            return Some(code);
        }
        let second = ESCAPE_DIGITS.saturating_add(2);
        let low = ((
            self.peek(ESCAPE_DIGITS),
            self.peek(ESCAPE_DIGITS.saturating_add(1)),
        ) == (b'\\', b'u'))
            .then(|| self.hex_digits(second))
            .flatten()
            .filter(|low| (LOW_SURROGATE..=LAST_SURROGATE).contains(low));
        self.skip(ESCAPE_DIGITS);
        let Some(low) = low else {
            return Some(code);
        };
        self.skip(second);
        let high = code.wrapping_sub(HIGH_SURROGATE);
        Some(
            high.wrapping_mul(PAIRED_CODES)
                .wrapping_add(low.wrapping_sub(LOW_SURROGATE))
                .wrapping_add(FIRST_PAIRED),
        )
    }

    /// The number of the four digits `ahead` places on.
    fn hex_digits(&self, ahead: usize) -> Option<u32> {
        (0..ESCAPE_DIGITS).try_fold(0_u32, |sum, place| {
            let digit = char::from(self.peek(ahead.saturating_add(place))).to_digit(HEX)?;
            Some(sum.wrapping_mul(HEX).wrapping_add(digit))
        })
    }

    /// `JSON_ParseString`: what is between quotes, or a word without any. `None` for an empty word
    /// and for a string without an end.
    fn json_string(&mut self) -> Option<Vec<u8>> {
        let is_quoted = self.peek(0) == b'"';
        self.skip(usize::from(is_quoted));
        let start = self.at;
        let end = if is_quoted {
            loop {
                match (self.peek(0), self.peek(1)) {
                    (0, _) => return None,
                    (b'"', _) => break,
                    (b'\\', b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' | b'u') => {
                        self.skip(2)
                    }
                    _ => self.skip(1),
                }
            }
            let end = self.at;
            self.skip(1);
            end
        } else {
            while !matches!(
                self.peek(0),
                0 | b' ' | b'\t' | b'\r' | b'\n' | b':' | b',' | b'}' | b'{' | b'[' | b']'
            ) {
                self.skip(1);
            }
            self.at
        };
        let word = self.text.get(start..end)?;
        (is_quoted || !word.is_empty()).then(|| word.to_vec())
    }

    /// `JSON_ParseNode`: the next value, which is inside `depth` others.
    fn json_value(&mut self, name: Vec<u8>, depth: usize) -> Option<Json> {
        self.skip_blanks();
        let kind = match self.peek(0) {
            0 => return None,
            b'{' => JsonType::Object,
            b'[' => JsonType::Array,
            b'"' => JsonType::String,
            _ => JsonType::Number,
        };
        let mut value = Json {
            name,
            kind,
            body: Vec::new(),
            children: Vec::new(),
        };
        if !matches!(kind, JsonType::Object | JsonType::Array) {
            value.body = self.json_string()?;
            if kind == JsonType::Number {
                value.kind = if value.body.eq_ignore_ascii_case(b"true") {
                    JsonType::True
                } else if value.body.eq_ignore_ascii_case(b"false") {
                    JsonType::False
                } else if value.body.eq_ignore_ascii_case(b"null") {
                    JsonType::Null
                } else {
                    JsonType::Number
                };
            }
            return Some(value);
        }
        if depth >= MOST_NESTED {
            return None;
        }
        let depth = depth.saturating_add(1);
        self.skip(1);
        self.skip_blanks();
        let end = if kind == JsonType::Object {
            self.object_children(&mut value.children, depth);
            b'}'
        } else {
            self.array_children(&mut value.children, depth);
            self.skip_blanks();
            b']'
        };
        if self.peek(0) != end {
            return None;
        }
        self.skip(1);
        Some(value)
    }

    fn object_children(&mut self, children: &mut Vec<Json>, depth: usize) {
        while self.peek(0) == b'"' {
            let Some(name) = self.json_string() else {
                return;
            };
            self.skip_blanks();
            if self.peek(0) == b':' {
                self.skip(1);
                let Some(child) = self.json_value(name, depth) else {
                    return;
                };
                children.push(child);
            }
            self.skip_blanks();
            if self.peek(0) != b',' {
                return;
            }
            self.skip(1);
            self.skip_blanks();
        }
    }

    fn array_children(&mut self, children: &mut Vec<Json>, depth: usize) {
        loop {
            let name = children.len().to_string().into_bytes();
            let Some(child) = self.json_value(name, depth) else {
                return;
            };
            children.push(child);
            // A blank before the comma ends the array, and what is after it is wrong then.
            if self.peek(0) != b',' {
                return;
            }
            self.skip(1);
            self.skip_blanks();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Json, JsonType, MOST_NESTED};

    // spec FTEBI-17.2: a `\u` is a code of UTF-16
    #[test]
    fn escaped_codes_are_utf_8() {
        let text = |body: &str| Json::parse(body.as_bytes()).map(|json| json.text());
        assert_eq!(text(r#""\u0041\u00e9""#), Some("A\u{e9}".into()));
        assert_eq!(text(r#""\ud83d\ude00!""#), Some("\u{1f600}!".into()));
        assert_eq!(text(r#""\u0000""#), Some(b"\xc0\x80".to_vec()));
        assert_eq!(text(r#""\ud83d\u0041""#), Some(b"\xed\xa0\xbdA".to_vec()));
        assert_eq!(text(r#""\ud83d""#), Some(b"\xed\xa0\xbd".to_vec()));
        assert_eq!(text(r#""\udfff""#), Some(b"\xed\xbf\xbf".to_vec()));
        assert_eq!(text(r#""\u12g4""#), Some(br"\u12g4".to_vec()));
        assert_eq!(text(r#""\u12""#), Some(br"\u12".to_vec()));
    }

    // spec FTEBI-17.1: a value may be in a thousand others
    #[test]
    fn a_value_too_deep_is_refused() {
        let nested = |depth: usize| {
            let text = ["[".repeat(depth), "]".repeat(depth)].concat();
            Json::parse(text.as_bytes()).map(|json| json.count())
        };
        assert_eq!(nested(MOST_NESTED), Some(MOST_NESTED));
        assert_eq!(nested(MOST_NESTED + 1), None);
    }

    // spec FTEBI-17.1: what is broken inside a list is no value of it
    #[test]
    fn a_broken_value_in_a_list_is_not_in_it() {
        let json = Json::parse(b"[1,{]");
        assert_eq!(json.map(|json| json.children.len()), Some(1));
    }

    // spec FTEBI-17.2: a whole number is all of the text, and a truth is 1 or 0
    #[test]
    fn whole_numbers() {
        let json = Json::parse(b"[-7,0x10,1.5,true,false,18446744073709551615,word]");
        let children = json.map_or_default(|json| json.children);
        let whole: Vec<_> = children.iter().map(Json::integer).collect();
        let largest = Some(i64::MAX);
        let wanted = [Some(-7), Some(16), None, Some(1), Some(0), largest, None];
        assert_eq!(whole, wanted);
        assert_eq!(children.get(5).and_then(Json::unsigned), Some(u64::MAX));
    }

    // spec FTEBI-17.3: the numbers of the types
    #[test]
    fn each_type_has_its_number() {
        for (number, kind) in (0..).zip(JsonType::ALL) {
            assert_eq!(kind.number(), number);
            assert_eq!(JsonType::from_number(number), Some(kind));
        }
        assert_eq!(JsonType::from_number(7), None);
        assert_eq!(JsonType::from_number(-1), None);
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, utf8_decode, utf8_encode, unicode_decode, unicode_encode, iso88591_encode, qchar_encode, unicode_strtolower, unicode_strtoupper

//! How FTEQW reads and writes the characters of a text (FTEBI-3).

/// Quake's own characters, which Unicode leaves to private use: `0xe000` and the byte.
pub const QUAKE: u32 = 0xe000;
/// The last of Quake's own characters.
const QUAKE_LAST: u32 = 0xe0ff;
/// Quake's printable characters of the first set, which have a case.
const QUAKE_CASED: core::ops::RangeInclusive<u32> = 0xe020..=0xe07f;
/// What stands for a character that cannot be read.
pub const REPLACEMENT: u32 = 0xfffd;
/// The last character Unicode has.
pub const LAST: u32 = 0x10_ffff;
/// The halves of a character past 16 bits.
const LEADS: core::ops::Range<u32> = 0xd800..0xdc00;
const TAILS: core::ops::Range<u32> = 0xdc00..0xe000;
/// The bits a half has, and what the pair starts from.
const HALF_BITS: u32 = 10;
const HALF_MASK: u32 = 0x3ff;
const PAIRS_FROM: u32 = 0x1_0000;
/// Characters that Unicode says are none.
const NONE_LOW: u32 = 0xfffe;
const NONE_HIGH: u32 = 0xffff;
/// The bits each byte after the first carries, and the mark that says it is one.
const FOLLOWING_BITS: u32 = 6;
const FOLLOWING_MASK: u32 = 0x3f;
const FOLLOWING: u32 = 0x80;
const FOLLOWING_MARK: u32 = 0xc0;
/// The bytes of the longest sequence FTE reads.
const LONGEST: usize = 6;
/// The bits of a character of Quake's that its two sets share, and the bits of a character.
const FIRST_SET: u32 = 0x7f;
const CHARACTER: u32 = 0xffff;
const BYTE: u32 = 0xff;
/// The bits of a lone byte.
const BYTE_BITS: u32 = 7;
/// The bits of the first byte of a sequence, less one for each byte it has.
const LEAD_BITS: u32 = 7;
/// How many more bits a sequence of two bytes has than a lone byte, and each one after that.
const BITS_TO_TWO: u32 = 4;
const BITS_TO_MORE: u32 = 5;
/// The bytes a `^Uxxxx` and the longest `^{xxxxxxxx}` need.
const SHORT_MARKUP: usize = 6;
const LONG_MARKUP: usize = 11;

/// `com_parseutf8`: what the bytes of a text are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    /// 0: Quake's own characters.
    Quake,
    /// Below 0: ISO 8859-1.
    Latin,
    /// 1: UTF-8, and bytes from the first that is not.
    Utf8,
    /// 2: UTF-8, with [`REPLACEMENT`] for what is not.
    Utf8Forced,
}

impl Encoding {
    /// The encoding that `com_parseutf8`'s value asks for.
    #[must_use]
    pub const fn from_setting(value: i32) -> Self {
        match value {
            0 => Self::Quake,
            ..0 => Self::Latin,
            _ if value & 2 != 0 => Self::Utf8Forced,
            _ => Self::Utf8,
        }
    }
}

/// Whether a character that the encoding lacks is written as `^Uxxxx` or `^{xxxxx}`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Markup {
    Off,
    On,
}

/// What `utf8_decode` says of the character it read, its `error`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decoded {
    /// 0.
    Good,
    /// 1: the bytes are no sequence.
    BadSequence,
    /// 2: a sequence longer than the character needs, or no character.
    Illegal,
    /// 3: the first half of a pair with no second.
    LoneLead,
    /// 4: the second half of a pair.
    Tail,
}

/// `utf8_decode`: the first character of `text`, how many bytes it took and whether it is good. A
/// text's end is a byte 0.
#[must_use]
pub fn utf8_decode(text: &[u8]) -> (u32, usize, Decoded) {
    let first = text.first().copied().unwrap_or(0);
    let length = match first.leading_ones() {
        0 => return (u32::from(first), 1, Decoded::Good),
        ones @ 2..=6 => usize::try_from(ones).unwrap_or(LONGEST),
        // A byte that only follows, or 0xfe or 0xff.
        _ => {
            return (
                QUAKE.wrapping_add(u32::from(first)),
                1,
                Decoded::BadSequence,
            );
        }
    };
    let at = |i: usize| u32::from(text.get(i).copied().unwrap_or(0));
    // FTE does not look at the mark of the last of six bytes.
    if (1..length.min(LONGEST.saturating_sub(1))).any(|i| at(i) & FOLLOWING_MARK != FOLLOWING) {
        return (REPLACEMENT, 1, Decoded::BadSequence);
    }
    let bytes = u32::try_from(length).unwrap_or(0);
    let lead = u32::from(first) & (FIRST_SET.checked_shr(bytes).unwrap_or(0));
    let code = (1..length).fold(lead, |code, i| {
        code.wrapping_shl(FOLLOWING_BITS) | (at(i) & FOLLOWING_MASK)
    });
    // A two-byte 0 is a 0 inside a text.
    let shortest = match length {
        2 if code == 0 => 0,
        _ => 1_u32
            .checked_shl(bits_of(bytes.saturating_sub(1)))
            .unwrap_or(u32::MAX),
    };
    if code < shortest {
        return (code, length, Decoded::Illegal);
    }
    if LEADS.contains(&code) {
        let rest = text.get(length..).unwrap_or_default();
        let (tail, more, found) = utf8_decode(rest);
        if found == Decoded::Tail {
            let pair = ((code & HALF_MASK).wrapping_shl(HALF_BITS) | (tail & HALF_MASK))
                .wrapping_add(PAIRS_FROM);
            return (pair, length.saturating_add(more), Decoded::Good);
        }
        return (code, length, Decoded::LoneLead);
    }
    let decoded = if code == NONE_LOW || code == NONE_HIGH || code > LAST {
        Decoded::Illegal
    } else if TAILS.contains(&code) {
        Decoded::Tail
    } else {
        Decoded::Good
    };
    (code, length, decoded)
}

/// The bits that a sequence of `bytes` bytes carries.
const fn bits_of(bytes: u32) -> u32 {
    match bytes {
        0 | 1 => BYTE_BITS,
        _ => BYTE_BITS
            .saturating_add(BITS_TO_TWO)
            .saturating_add(BITS_TO_MORE.saturating_mul(bytes.saturating_sub(2))),
    }
}

/// `utf8_encode`: `code` as UTF-8, a 0 as two bytes.
#[must_use]
pub fn utf8_encode(code: u32) -> Vec<u8> {
    let bytes = match code {
        0 => 2,
        _ => (1..=LEAD_BITS)
            .find(|bytes| 1_u64.checked_shl(bits_of(*bytes)) > Some(u64::from(code)))
            .unwrap_or(LEAD_BITS),
    };
    let low = |value: u32| value.to_le_bytes()[0];
    if bytes == 1 {
        return vec![low(code)];
    }
    let following = |at: u32| {
        code.checked_shr(at.wrapping_mul(FOLLOWING_BITS))
            .unwrap_or(0)
    };
    let last = bytes.saturating_sub(1);
    let mark = (!BYTE).checked_shr(bytes).unwrap_or(0);
    let mask = FIRST_SET.checked_shr(bytes).unwrap_or(0);
    let mut out = vec![low((following(last) & mask) | mark)];
    out.extend(
        (0..last)
            .rev()
            .map(|at| low((following(at) & FOLLOWING_MASK) | FOLLOWING)),
    );
    out
}

/// `unicode_decode` with no markup: the first character of `text` and how many bytes it took.
#[must_use]
pub fn unicode_decode(text: &[u8], encoding: Encoding) -> (u32, usize) {
    let byte = u32::from(text.first().copied().unwrap_or(0));
    match encoding {
        Encoding::Utf8 | Encoding::Utf8Forced => {
            let (code, length, _) = utf8_decode(text);
            (code, length)
        }
        Encoding::Latin => (byte, 1),
        // 127 is one of these: FTE's test is `> 127`.
        Encoding::Quake if matches!(byte, 0 | 9 | 10 | 13 | 32..=127) => (byte, 1),
        Encoding::Quake => (byte | QUAKE, 1),
    }
}

/// `unicode_encode`: `code` in `encoding`; `None` when it needs more than `room` bytes.
#[must_use]
pub fn unicode_encode(
    code: u32,
    room: usize,
    encoding: Encoding,
    markup: Markup,
) -> Option<Vec<u8>> {
    let whole = match encoding {
        Encoding::Utf8 | Encoding::Utf8Forced => return within(utf8_encode(code), room),
        Encoding::Latin => code <= BYTE || QUAKE_CASED.contains(&code),
        Encoding::Quake => {
            matches!(code, 9 | 10 | 13 | 32..=127)
                || ((QUAKE..=QUAKE_LAST).contains(&code)
                    && !matches!(code & BYTE, 9 | 10 | 11 | 13))
        }
    };
    if whole {
        return within(vec![code.to_le_bytes()[0]], room);
    }
    match markup {
        Markup::Off => within(vec![b'?'], room),
        Markup::On if code > NONE_HIGH => {
            (room >= LONG_MARKUP).then(|| format!("^{{{code:x}}}").into_bytes())
        }
        Markup::On => (room >= SHORT_MARKUP).then(|| format!("^U{code:04x}").into_bytes()),
    }
}

fn within(bytes: Vec<u8>, room: usize) -> Option<Vec<u8>> {
    (bytes.len() <= room).then_some(bytes)
}

/// Which case [`change_case`] gives a text's letters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    Lower,
    Upper,
}

impl Case {
    /// `towlower` or `towupper` in C's own locale, which knows the letters of ASCII.
    fn of(self, code: u32) -> u32 {
        let Ok(byte) = u8::try_from(code) else {
            return code;
        };
        u32::from(match self {
            Self::Lower => byte.to_ascii_lowercase(),
            Self::Upper => byte.to_ascii_uppercase(),
        })
    }
}

/// `unicode_strtolower` and `unicode_strtoupper` into a buffer of `size` bytes (FTEBI-3.3).
#[must_use]
pub fn change_case(text: &[u8], case: Case, size: usize, encoding: Encoding) -> Vec<u8> {
    let mut out = Vec::new();
    let mut rest = text;
    // `outsize - l`, where `l` is the last character's length and not the text's.
    let mut last = 0_usize;
    while !rest.is_empty() {
        let (code, length) = unicode_decode(rest, encoding);
        rest = rest.get(length..).unwrap_or_default();
        let code = if QUAKE_CASED.contains(&code) {
            case.of(code & FIRST_SET)
                .wrapping_add(code & !FIRST_SET & CHARACTER)
        } else {
            case.of(code)
        };
        let room = size.saturating_sub(1).saturating_sub(last);
        let written = unicode_encode(code, room, encoding, Markup::Off).unwrap_or_default();
        last = written.len();
        out.extend(written);
    }
    out.truncate(size.saturating_sub(1));
    out
}

#[cfg(test)]
mod tests {
    use super::{
        Case, Decoded, Encoding, LAST, QUAKE, REPLACEMENT, change_case, unicode_decode,
        utf8_decode, utf8_encode,
    };

    #[test]
    fn the_setting_names_an_encoding() {
        for (value, encoding) in [
            (-1, Encoding::Latin),
            (0, Encoding::Quake),
            (1, Encoding::Utf8),
            (2, Encoding::Utf8Forced),
            (3, Encoding::Utf8Forced),
            (4, Encoding::Utf8),
        ] {
            assert_eq!(Encoding::from_setting(value), encoding, "{value}");
        }
    }

    #[test]
    fn each_length_of_character_is_read_and_written() {
        for (code, bytes) in [
            (0, &b"\xc0\x80"[..]),
            (1, b"\x01"),
            (0x7f, b"\x7f"),
            (0x80, b"\xc2\x80"),
            (0x7ff, b"\xdf\xbf"),
            (0x800, b"\xe0\xa0\x80"),
            (0x263a, b"\xe2\x98\xba"),
            (0x1_0000, b"\xf0\x90\x80\x80"),
            (LAST, b"\xf4\x8f\xbf\xbf"),
        ] {
            assert_eq!(utf8_encode(code), bytes, "{code:x}");
            assert_eq!(utf8_decode(bytes), (code, bytes.len(), Decoded::Good));
        }
    }

    #[test]
    fn a_bad_sequence_says_what_is_wrong() {
        for (bytes, read) in [
            // A byte that only follows, one that starts nothing, and a sequence that stops.
            (&b"\x80"[..], (QUAKE + 0x80, 1, Decoded::BadSequence)),
            (b"\xff", (QUAKE + 0xff, 1, Decoded::BadSequence)),
            (b"\xe2\x98(", (REPLACEMENT, 1, Decoded::BadSequence)),
            // More bytes than the character needs.
            (b"\xc1\x81", (0x41, 2, Decoded::Illegal)),
            (b"\xe0\x80\x80", (0, 3, Decoded::Illegal)),
            // No characters: the last two of 16 bits, and one past the last.
            (b"\xef\xbf\xbe", (0xfffe, 3, Decoded::Illegal)),
            (b"\xef\xbf\xbf", (0xffff, 3, Decoded::Illegal)),
            (b"\xf4\x90\x80\x80", (LAST + 1, 4, Decoded::Illegal)),
            // Two halves of one character, and each alone.
            (b"\xed\xa0\xbd\xed\xb8\x80", (0x1_f600, 6, Decoded::Good)),
            (b"\xed\xa0\xbda", (0xd83d, 3, Decoded::LoneLead)),
            (b"\xed\xb8\x80", (0xde00, 3, Decoded::Tail)),
        ] {
            assert_eq!(utf8_decode(bytes), read, "{bytes:x?}");
        }
    }

    #[test]
    fn a_byte_is_quakes_or_latins_own() {
        for byte in 0..=u8::MAX {
            let code = u32::from(byte);
            let is_plain = matches!(byte, 0 | 9 | 10 | 13 | 32..=127);
            let quakes = if is_plain { code } else { QUAKE + code };
            assert_eq!(unicode_decode(&[byte], Encoding::Quake), (quakes, 1));
            assert_eq!(unicode_decode(&[byte], Encoding::Latin), (code, 1));
        }
    }

    // spec FTEBI-3.3: Quake's own characters change their case in UTF-8 too
    #[test]
    fn quakes_letters_have_a_case() {
        let (upper, lower) = (utf8_encode(QUAKE + 0x41), utf8_encode(QUAKE + 0x61));
        let change = |text: &[u8], case| change_case(text, case, 100, Encoding::Utf8);
        assert_eq!(change(&upper, Case::Lower), lower);
        assert_eq!(change(&lower, Case::Upper), upper);
        assert_eq!(change(&upper, Case::Upper), upper);
    }
}

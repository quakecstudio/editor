// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, COM_ParseFunString, COM_DeFunString, koi2wc

//! Text with colours and other marks in it, FTE's "fun strings" (FTEBI-3.4).

use qs_bytes::unicode::{
    Decoded, Encoding, LAST, Markup, QUAKE, REPLACEMENT, unicode_encode, utf8_decode, utf8_encode,
};

use super::parse::Escapes;
use super::text::LONGEST_RESULT;

/// `CON_CHARMASK`: the bits of a character in a `conchar_t`.
const CHAR_MASK: u32 = 0xffff;
const HEXADECIMAL: u32 = 16;
/// The bits of a hexadecimal digit.
const DIGIT_BITS: u32 = 4;
/// The bit that a byte of a character past ASCII has.
const HIGH_BIT: u8 = 0x80;
const LOW_BITS: u32 = 0x7f;
/// The bytes of the marks that are not two bytes long.
const TERMINAL_MARK: usize = 4;
const RICH_MARK: usize = 5;
const CODE_MARK: usize = 6;
/// The length of the text that a part in another encoding is read in at a time.
const PART: usize = 1024 - 32;

/// Whether a character of a line is seen, `CON_HIDDEN`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    Shown,
    Hidden,
}

/// `ezcompat_markup`: what ezQuake's `&cf80`, `&r` and `` =`k8: `` are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ampersands {
    Marks,
    Text,
}

/// One character of a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Character {
    /// Its Unicode number, or one of Quake's from [`QUAKE`].
    code: u32,
    seen: Seen,
}

/// A line being read, with the room that `COM_ParseFunString` counts down.
struct Reader<'a> {
    rest: &'a [u8],
    out: Vec<Character>,
    /// `outsize`: the glyphs that there is still room for, the ending 0 among them. A character
    /// past 16 bits takes two.
    room: usize,
    encoding: Encoding,
    ampersands: Ampersands,
    /// `dpcompat_console`, under which a first byte of 3 gives a colour too.
    escapes: Escapes,
}

/// Ends the line: there is no more room.
struct Full;

/// `COM_ParseFunString`, then `COM_DeFunString` with the flags ignored: the characters of `text`
/// that show, without its marks (FTEBI-3.4). `glyphs` is one more than the most glyphs that are
/// read.
pub(crate) fn shown_text(
    text: &[u8],
    glyphs: usize,
    encoding: Encoding,
    ampersands: Ampersands,
    escapes: Escapes,
) -> Vec<u8> {
    let mut room = LONGEST_RESULT.saturating_sub(1);
    let mut out = Vec::new();
    for character in characters(text, glyphs, encoding, ampersands, escapes).0 {
        if character.seen == Seen::Hidden {
            continue;
        }
        let left = room.saturating_sub(1);
        let Some(bytes) = unicode_encode(character.code, left, encoding, Markup::Off) else {
            break;
        };
        room = room.saturating_sub(bytes.len());
        out.extend(bytes);
    }
    out
}

/// The characters of `text`, and how many of the `room` glyphs they take.
fn characters(
    text: &[u8],
    room: usize,
    encoding: Encoding,
    ampersands: Ampersands,
    escapes: Escapes,
) -> (Vec<Character>, usize) {
    let mut reader = Reader {
        // A first byte of 1 or 2 only gives the line its colour, and for DarkPlaces one of 3.
        rest: match (text, escapes) {
            ([1 | 2, rest @ ..], _) | ([3, rest @ ..], Escapes::DarkPlaces) => rest,
            (text, _) => text,
        },
        out: Vec::new(),
        room,
        encoding,
        ampersands,
        escapes,
    };
    let _full = reader.read();
    (reader.out, room.saturating_sub(reader.room))
}

impl Reader<'_> {
    /// The byte `n` places on, 0 past the end.
    fn at(&self, n: usize) -> u8 {
        self.rest.get(n).copied().unwrap_or(0)
    }

    fn skip(&mut self, bytes: usize) {
        self.rest = self.rest.get(bytes..).unwrap_or_default();
    }

    fn push(&mut self, code: u32, seen: Seen) -> Result<(), Full> {
        let glyphs = if code > CHAR_MASK { 2 } else { 1 };
        self.room = self.room.saturating_sub(glyphs);
        if self.room == 0 {
            return Err(Full);
        }
        self.out.push(Character { code, seen });
        Ok(())
    }

    fn push_code(&mut self, code: u32) -> Result<(), Full> {
        let code = if code > LAST { REPLACEMENT } else { code };
        self.push(code, Seen::Shown)
    }

    /// Whether the three digits of a colour come after a mark of two bytes, `^xrgb` and `&crgb`.
    fn has_rich_colour(&self) -> bool {
        let digits = self.rest.get(2..RICH_MARK).unwrap_or_default();
        !digits.is_empty() && digits.iter().all(u8::is_ascii_hexdigit)
    }

    /// Whether the two colours of `^&fb` follow, each a digit or a `-`.
    fn has_terminal_colours(&self) -> bool {
        let digits = self.rest.get(2..TERMINAL_MARK).unwrap_or_default();
        let is_one = |byte: &u8| matches!(byte, b'-' | b'0'..=b'9' | b'A'..=b'F');
        !digits.is_empty() && digits.iter().all(is_one)
    }

    /// Text in another encoding up to `` `= ``, `of` making UTF-8 of a byte of it.
    fn part(&mut self, of: impl Fn(u8) -> Vec<u8>) {
        while !self.rest.is_empty() {
            let mut text = Vec::new();
            while !self.rest.is_empty() && text.len() < PART && !self.rest.starts_with(b"`=") {
                text.extend(of(self.at(0)));
                self.skip(1);
            }
            // FTE gives the room that it counts in glyphs as bytes, and a glyph has four.
            let room = self.room.wrapping_shr(2);
            let (read, glyphs) = characters(
                &text,
                room,
                Encoding::Utf8Forced,
                self.ampersands,
                self.escapes,
            );
            self.room = self.room.saturating_sub(glyphs);
            self.out.extend(read);
            if self.rest.starts_with(b"`=") {
                self.skip(2);
                break;
            }
            if self.room <= 1 {
                break;
            }
        }
    }

    /// The next byte as itself.
    fn plain(&mut self) -> Result<(), Full> {
        let byte = self.at(0);
        let code = u32::from(byte);
        self.skip(1);
        let code = match self.encoding {
            Encoding::Quake => match byte {
                b'\n' | b'\r' | b'\t' | 0x0b | b' '..=b'~' => code,
                0xa0.. => code & LOW_BITS,
                _ => code | QUAKE,
            },
            Encoding::Latin | Encoding::Utf8 | Encoding::Utf8Forced => code,
        };
        self.push(code, Seen::Shown)
    }

    fn read(&mut self) -> Result<(), Full> {
        // Where the `[` of the link that is open is.
        let mut link: Option<usize> = None;
        while !self.rest.is_empty() {
            let first = self.at(0);
            if first & HIGH_BIT != 0 {
                let (code, length, decoded) = utf8_decode(self.rest);
                match self.encoding {
                    Encoding::Quake | Encoding::Latin => {}
                    // The rest of the text is Quake's.
                    Encoding::Utf8 if decoded != Decoded::Good => self.encoding = Encoding::Quake,
                    Encoding::Utf8 | Encoding::Utf8Forced => {
                        self.push_code(code)?;
                        self.skip(length);
                        continue;
                    }
                }
            }
            let marks = self.ampersands == Ampersands::Marks;
            match (first, self.at(1)) {
                (b'=', b'`') if marks && self.rest.starts_with(b"=`k8:") => {
                    self.skip(b"=`k8:".len());
                    self.part(|byte| utf8_encode(koi8(byte)));
                }
                (b'^', b'`') if self.rest.starts_with(b"^`u8:") => {
                    self.skip(b"^`u8:".len());
                    self.part(|byte| vec![byte]);
                }
                // Colours, and `b`link, `d`efault, the other set of characters, `h`alf
                // transparent, and `s`ave and `r`estore of them all.
                (b'^', b'0'..=b'9' | b'b' | b'd' | b'm' | b'a' | b'h' | b's' | b'r') => {
                    self.skip(2);
                }
                (b'&', b'r') if marks => self.skip(2),
                (b'^', b'&') if self.has_terminal_colours() => self.skip(TERMINAL_MARK),
                (b'^', b'x') => {
                    self.skip(if self.has_rich_colour() { RICH_MARK } else { 2 });
                }
                (b'&', b'c') if marks && self.has_rich_colour() => self.skip(RICH_MARK),
                (b'^', b'[') if link.is_none() => {
                    link = Some(self.out.len());
                    self.push(u32::from(b'['), Seen::Shown)?;
                    self.skip(2);
                }
                (b'^', b']') => {
                    self.push(u32::from(b']'), Seen::Shown)?;
                    if let Some(start) = link.take() {
                        hide(&mut self.out, start);
                    }
                    self.skip(2);
                }
                (b'^', b'U') => {
                    let code = (2..CODE_MARK).fold(0, |code: u32, n| {
                        code.wrapping_shl(DIGIT_BITS) | loose_digit(self.at(n))
                    });
                    self.push(code & CHAR_MASK, Seen::Shown)?;
                    self.skip(CODE_MARK);
                }
                (b'^', b'{') => {
                    self.skip(2);
                    let mut code = 0_u32;
                    while let Some(digit) = char::from(self.at(0)).to_digit(HEXADECIMAL) {
                        code = code.wrapping_shl(DIGIT_BITS) | digit;
                        self.skip(1);
                    }
                    if self.at(0) == b'}' {
                        self.skip(1);
                    }
                    self.push_code(code)?;
                }
                (b'^', b'^') => {
                    self.skip(1);
                    self.plain()?;
                }
                _ => self.plain()?,
            }
        }
        Ok(())
    }
}

/// The value that FTE's `dehex` has for a byte that may be no digit.
fn loose_digit(byte: u8) -> u32 {
    const TEN: i32 = 10;
    let from = match byte {
        b'0'..=b'9' => i32::from(b'0'),
        b'A'..=b'F' => i32::from(b'A').wrapping_sub(TEN),
        _ => i32::from(b'a').wrapping_sub(TEN),
    };
    i32::from(byte).wrapping_sub(from).cast_unsigned()
}

/// Hides the brackets of a link that starts at `start`, and what it has from its first backslash
/// on.
fn hide(line: &mut [Character], start: usize) {
    let Some([bracket, rest @ ..]) = line.get_mut(start..) else {
        return;
    };
    bracket.seen = Seen::Hidden;
    let shown = rest
        .iter()
        .position(|character| character.code == u32::from(b'\\'))
        .unwrap_or_else(|| rest.len().saturating_sub(1));
    for character in rest.get_mut(shown..).unwrap_or_default() {
        character.seen = Seen::Hidden;
    }
}

/// `koi2wc`: the Unicode character of a KOI8 byte.
fn koi8(byte: u8) -> u32 {
    const LETTERS: [u8; 64] = [
        0x4e, 0x30, 0x31, 0x46, 0x34, 0x35, 0x44, 0x33, 0x45, 0x38, 0x39, 0x3a, 0x3b, 0x3c, 0x3d,
        0x3e, 0x3f, 0x4f, 0x40, 0x41, 0x42, 0x43, 0x36, 0x32, 0x4c, 0x4b, 0x37, 0x48, 0x4d, 0x49,
        0x47, 0x4a, 0x2e, 0x10, 0x11, 0x26, 0x14, 0x15, 0x24, 0x13, 0x25, 0x18, 0x19, 0x1a, 0x1b,
        0x1c, 0x1d, 0x1e, 0x1f, 0x2f, 0x20, 0x21, 0x22, 0x23, 0x16, 0x12, 0x2c, 0x2b, 0x17, 0x28,
        0x2d, 0x29, 0x27, 0x2a,
    ];
    const LETTERS_FROM: u8 = 192;
    const CYRILLIC: u32 = 0x400;
    /// The letters elsewhere, by their bytes without the high bit.
    const OTHERS: [(u8, u32); 11] = [
        (b'#', 0x0451),
        (b'3', 0x0401),
        (b'4', 0x0404),
        (b'$', 0x0454),
        (b'6', 0x0406),
        (b'&', 0x0456),
        (b'7', 0x0407),
        (b'\'', 0x0457),
        (b'>', 0x040e),
        (b'.', 0x045e),
        (b'/', 0x042a),
    ];
    let letter = byte
        .checked_sub(LETTERS_FROM)
        .and_then(|n| LETTERS.get(usize::from(n)));
    if let Some(letter) = letter {
        return u32::from(*letter).wrapping_add(CYRILLIC);
    }
    let plain = byte & !HIGH_BIT;
    match OTHERS.iter().find(|(other, _)| *other == plain) {
        Some((_, code)) if byte & HIGH_BIT != 0 => *code,
        Some(_) | None => u32::from(byte),
    }
}

#[cfg(test)]
mod tests {
    use qs_bytes::unicode::Encoding;

    use super::{Ampersands, Escapes, shown_text};

    // spec FTEBI-3.4: a character past 16 bits takes the room of two
    #[test]
    fn a_character_past_16_bits_is_two_glyphs() {
        let shown =
            |text: &[u8]| shown_text(text, 4, Encoding::Utf8, Ampersands::Marks, Escapes::None);
        assert_eq!(shown(b"abcd"), b"abc");
        assert_eq!(shown(b"^{1f600}ab"), "\u{1f600}a".as_bytes());
        assert_eq!(shown(b"^{ffff}ab"), "\u{ffff}ab".as_bytes());
    }
}

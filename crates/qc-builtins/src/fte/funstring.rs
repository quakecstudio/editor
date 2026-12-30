// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, COM_ParseFunString, COM_DeFunString, koi2wc
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/screen.h, Font_Decode

//! Text with colours and other marks in it, FTE's "fun strings" (FTEBI-3.4).

use qs_bytes::unicode::{
    Decoded, Encoding, LAST, Markup, QUAKE, REPLACEMENT, unicode_encode, utf8_decode, utf8_encode,
};

/// One character of a console line and how it is drawn, FTE's `conchar_t`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glyph(u32);

const NON_CLEAR_BACKGROUND: u32 = 0x0080_0000;
const HALF_ALPHA: u32 = 0x0040_0000;
const LINK: u32 = 0x0020_0000;
const LONG: u32 = 0x0010_0000;
const HIDDEN: u32 = 0x0008_0000;
const BLINK: u32 = 0x0004_0000;
const SECOND_SET: u32 = 0x0002_0000;
const RICH: u32 = 0x0001_0000;
const FLAGS_MASK: u32 = 0xffff_0000;
const CHAR_MASK: u32 = 0xffff;
const FOREGROUND_MASK: u32 = 0x0f00_0000;
const BACKGROUND_MASK: u32 = 0xf000_0000;
const FOREGROUND_SHIFT: u32 = 24;
const BACKGROUND_SHIFT: u32 = 28;
const RICH_MASK: u32 = 0xfff0_0000;
const RICH_RED_SHIFT: u32 = 28;
const RICH_GREEN_SHIFT: u32 = 24;
const RICH_BLUE_SHIFT: u32 = 20;
/// White on nothing: how text is drawn that has no marks.
const WHITE: u32 = FOREGROUND_MASK;
const RED: u32 = 12 << FOREGROUND_SHIFT;
/// `q3codemasks`: what `^0` to `^9` give.
const QUAKE3_COLOURS: [u32; 10] = [
    0,
    RED,
    10 << FOREGROUND_SHIFT,
    14 << FOREGROUND_SHIFT,
    9 << FOREGROUND_SHIFT,
    11 << FOREGROUND_SHIFT,
    13 << FOREGROUND_SHIFT,
    WHITE,
    WHITE | HALF_ALPHA,
    7 << FOREGROUND_SHIFT,
];
/// The digit of `^` that gives each of the 16 colours, where one does.
const QUAKE3_DIGITS: &[u8; 16] = b"0\0\0\0\0\0\0\0\x004251637";
/// The bits of a character's lower half.
const HALF_BITS: u32 = 16;
/// The bits of a hexadecimal digit.
const DIGIT_BITS: u32 = 4;
const DIGIT_MASK: u8 = 0xf;
const HEXADECIMAL: u32 = 16;
/// The bit that a byte of a character past ASCII has.
const HIGH_BIT: u8 = 0x80;
const LOW_BITS: u32 = 0x7f;
/// The bytes of the marks that are not two bytes long.
const TERMINAL_MARK: usize = 4;
const RICH_MARK: usize = 5;
const CODE_MARK: usize = 6;
/// How many states `^s` keeps.
const MOST_KEPT: usize = 4;
/// The length of the text that a part in another encoding is read in at a time.
const PART: usize = 1024 - 32;

/// `COLOR_GREEN` and `COLOR_YELLOW`: what the console writes its own remarks in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    White,
    Green,
    Yellow,
}

impl Ink {
    const fn flags(self) -> u32 {
        const GREEN: u32 = 10;
        const YELLOW: u32 = 14;
        match self {
            Self::White => WHITE,
            Self::Green => GREEN << FOREGROUND_SHIFT,
            Self::Yellow => YELLOW << FOREGROUND_SHIFT,
        }
    }
}

/// Whether the marks are read, kept or taken for text: `PFS_KEEPMARKUP`, `PFS_NOMARKUP` or neither.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marks {
    Read,
    Keep,
    Ignore,
}

impl Glyph {
    /// White text on nothing.
    pub const PLAIN: Self = Self(WHITE);

    /// Text of another colour on nothing.
    #[must_use]
    pub const fn inked(ink: Ink) -> Self {
        Self(ink.flags())
    }

    /// The character, a half of one past 16 bits in a glyph marked [`LONG`].
    const fn character(self) -> u32 {
        self.0 & CHAR_MASK
    }

    /// `COM_ParseFunString`: `text` as glyphs, this one giving how the first is drawn. `room`
    /// is one more than the most glyphs there may be.
    #[must_use]
    pub fn parse(self, text: &[u8], room: usize, marks: Marks, encoding: Encoding) -> Vec<Self> {
        let mut start = self.0;
        let mut text = text;
        if let [1 | 2, rest @ ..] = text {
            start ^= SECOND_SET;
            text = rest;
        }
        let mut reader = Reader {
            rest: text,
            out: Vec::new(),
            room,
            state: start,
            encoding,
        };
        let _full = reader.read(start, marks);
        reader.out
    }
}

/// A character with how it is drawn, as `Font_Decode` reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drawn {
    /// Its Unicode number, or one of Quake's from [`QUAKE`].
    pub code: u32,
    flags: u32,
}

impl Drawn {
    /// A character without marks, in white.
    #[must_use]
    pub const fn plain(code: u32) -> Self {
        Self { code, flags: WHITE }
    }

    /// The same character, in the colour `ink` and with no marks.
    #[must_use]
    pub const fn in_ink(self, ink: Ink) -> Self {
        Self {
            code: self.code,
            flags: ink.flags(),
        }
    }

    /// The same character, shown when it was hidden.
    #[must_use]
    pub const fn revealed(self) -> Self {
        Self {
            code: self.code,
            flags: self.flags & !HIDDEN,
        }
    }

    /// Whether it starts a link, `CON_LINKSTART`.
    #[must_use]
    pub fn starts_link(self) -> bool {
        self.is_link(b'[')
    }

    /// Whether it ends a link, `CON_LINKEND`.
    #[must_use]
    pub fn ends_link(self) -> bool {
        self.is_link(b']')
    }

    fn is_link(self, bracket: u8) -> bool {
        self.flags == LINK | HIDDEN && self.code == u32::from(bracket)
    }

    /// Whether it is not shown.
    #[must_use]
    pub const fn is_hidden(self) -> bool {
        self.flags & HIDDEN != 0
    }

    /// Whether it is a mark of a link.
    #[must_use]
    pub const fn is_link_mark(self) -> bool {
        self.flags & (LINK | RICH) == LINK
    }

    /// Whether it blinks.
    #[must_use]
    pub const fn blinks(self) -> bool {
        self.flags & BLINK != 0
    }

    /// Whether it is of the second character set, Quake's brown one.
    #[must_use]
    pub const fn is_second_set(self) -> bool {
        self.flags & SECOND_SET != 0
    }

    /// Whether it is drawn half transparent.
    #[must_use]
    pub const fn is_half_alpha(self) -> bool {
        self.flags & (HALF_ALPHA | RICH) == HALF_ALPHA
    }

    /// Its colour, each part from 0 to 1.
    #[must_use]
    pub fn colour(self) -> [f32; 3] {
        /// The largest of four bits.
        const FULL: f32 = 15.0;
        if self.flags & RICH != 0 {
            return [RICH_RED_SHIFT, RICH_GREEN_SHIFT, RICH_BLUE_SHIFT]
                .map(|shift| f32::from(nibble(self.flags, shift)) / FULL);
        }
        console_colour(nibble(self.flags, FOREGROUND_SHIFT))
    }

    /// The colour behind it, `None` when what is there is seen.
    #[must_use]
    pub fn background(self) -> Option<[f32; 3]> {
        let has_one = self.flags & (NON_CLEAR_BACKGROUND | RICH) == NON_CLEAR_BACKGROUND;
        has_one.then(|| console_colour(nibble(self.flags, BACKGROUND_SHIFT)))
    }
}

/// A colour by its number.
fn console_colour(number: u8) -> [f32; 3] {
    /// `consolecolours`.
    const COLOURS: [[f32; 3]; 16] = [
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 0.67],
        [0.0, 0.67, 0.0],
        [0.0, 0.67, 0.67],
        [0.67, 0.0, 0.0],
        [0.67, 0.0, 0.67],
        [0.67, 0.33, 0.0],
        [0.67, 0.67, 0.67],
        [0.33, 0.33, 0.33],
        [0.33, 0.33, 1.0],
        [0.33, 1.0, 0.33],
        [0.33, 1.0, 1.0],
        [1.0, 0.33, 0.33],
        [1.0, 0.33, 1.0],
        [1.0, 1.0, 0.33],
        [1.0, 1.0, 1.0],
    ];
    let colour = COLOURS.get(usize::from(number));
    colour.copied().unwrap_or([1.0, 1.0, 1.0])
}

/// The four bits of `flags` from `shift`.
fn nibble(flags: u32, shift: u32) -> u8 {
    flags.checked_shr(shift).unwrap_or(0).to_le_bytes()[0] & DIGIT_MASK
}

/// `Font_Decode` over a whole line.
#[must_use]
pub fn drawn(line: &[Glyph]) -> Vec<Drawn> {
    let mut out = Vec::with_capacity(line.len());
    let mut glyphs = line.iter();
    while let Some(glyph) = glyphs.next() {
        let long = glyph.0 & (LONG | RICH) == LONG;
        let low = if long { glyphs.next() } else { None };
        out.push(match low {
            Some(low) => Drawn {
                code: glyph.character().wrapping_shl(HALF_BITS) | low.character(),
                flags: low.0 & FLAGS_MASK,
            },
            None => Drawn {
                code: glyph.character(),
                flags: glyph.0 & FLAGS_MASK,
            },
        });
    }
    out
}

/// A line being read, with the room `COM_ParseFunString` counts down.
struct Reader<'a> {
    rest: &'a [u8],
    out: Vec<Glyph>,
    /// `outsize`: the glyphs there is still room for, the ending 0 among them.
    room: usize,
    /// `ext`: how the next character is drawn.
    state: u32,
    encoding: Encoding,
}

/// Ends the line: there is no more room.
struct Full;

impl Reader<'_> {
    /// The byte `n` places on, 0 past the end.
    fn at(&self, n: usize) -> u8 {
        self.rest.get(n).copied().unwrap_or(0)
    }

    fn skip(&mut self, bytes: usize) {
        self.rest = self.rest.get(bytes..).unwrap_or_default();
    }

    fn push(&mut self, glyph: u32) -> Result<(), Full> {
        self.room = self.room.saturating_sub(1);
        if self.room == 0 {
            return Err(Full);
        }
        self.out.push(Glyph(glyph));
        Ok(())
    }

    /// A character by its number, two glyphs when it is past 16 bits.
    fn push_code(&mut self, code: u32) -> Result<(), Full> {
        let code = if code > LAST { REPLACEMENT } else { code };
        if code > CHAR_MASK {
            self.push(code.wrapping_shr(HALF_BITS) | LONG | (self.state & HIDDEN))?;
        }
        self.push((code & CHAR_MASK) | self.state)
    }

    /// Takes white for the colour, when it was one of `^x`'s.
    fn end_rich(&mut self) {
        if self.state & RICH != 0 {
            self.state = WHITE | (self.state & !(RICH_MASK | RICH));
        }
    }

    /// The three digits from byte 2, `^xrgb` and `&crgb`.
    fn rich_colour(&self) -> Option<u32> {
        const DIGITS: [usize; 3] = [2, 3, 4];
        let [red, green, blue] = DIGITS.map(|n| hex_digit(self.at(n)));
        Some(
            RICH | red?.wrapping_shl(RICH_RED_SHIFT)
                | green?.wrapping_shl(RICH_GREEN_SHIFT)
                | blue?.wrapping_shl(RICH_BLUE_SHIFT),
        )
    }

    /// `^&fb`: a colour and a background by their numbers.
    fn terminal_colours(&mut self) -> Option<()> {
        let digit = |byte: u8| match byte {
            b'-' => Some(None),
            b'0'..=b'9' | b'A'..=b'F' => hex_digit(byte).map(Some),
            _ => None,
        };
        const FRONT: usize = 2;
        const BACK: usize = 3;
        let (front, back) = (digit(self.at(FRONT))?, digit(self.at(BACK))?);
        self.end_rich();
        let front = front.map_or(WHITE, |n| n.wrapping_shl(FOREGROUND_SHIFT));
        self.state = front | (self.state & !FOREGROUND_MASK);
        self.state &= !BACKGROUND_MASK;
        match back {
            None => self.state &= !NON_CLEAR_BACKGROUND,
            Some(n) => self.state |= n.wrapping_shl(BACKGROUND_SHIFT) | NON_CLEAR_BACKGROUND,
        }
        Some(())
    }

    /// Text in another encoding up to `` `= ``, `of` making a byte of it UTF-8.
    fn part(&mut self, of: impl Fn(u8) -> Vec<u8>) {
        while !self.rest.is_empty() {
            let mut text = Vec::new();
            while !self.rest.is_empty()
                && text.len() < PART
                && !(self.at(0) == b'`' && self.at(1) == b'=')
            {
                text.extend(of(self.at(0)));
                self.skip(1);
            }
            // FTE counts the room in glyphs and gives it as bytes, four to a glyph.
            let glyphs = Glyph(self.state).parse(
                &text,
                self.room.wrapping_shr(2),
                Marks::Read,
                Encoding::Utf8Forced,
            );
            self.room = self.room.saturating_sub(glyphs.len());
            self.out.extend(glyphs);
            if self.at(0) == b'`' && self.at(1) == b'=' {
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
        self.push(match self.encoding {
            Encoding::Quake => match byte {
                b'\n' | b'\r' | b'\t' | 0x0b | b' '..=b'~' => code | self.state,
                0xa0.. => (code & LOW_BITS) | self.state | SECOND_SET,
                _ => code | self.state | QUAKE,
            },
            Encoding::Latin | Encoding::Utf8 | Encoding::Utf8Forced => code | self.state,
        })
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one arm for each mark COM_ParseFunString reads"
    )]
    fn read(&mut self, start: u32, mut marks: Marks) -> Result<(), Full> {
        let mut kept: Vec<u32> = Vec::new();
        let mut link: Option<Link> = None;
        while !self.rest.is_empty() {
            let first = self.at(0);
            if first & HIGH_BIT != 0 {
                let (code, length, decoded) = utf8_decode(self.rest);
                match self.encoding {
                    Encoding::Quake | Encoding::Latin => {}
                    Encoding::Utf8 if decoded != Decoded::Good => {
                        self.encoding = Encoding::Quake;
                    }
                    Encoding::Utf8 | Encoding::Utf8Forced => {
                        self.push_code(code)?;
                        self.skip(length);
                        continue;
                    }
                }
            }
            // How many bytes a mark that was read takes; `None` when these are no mark.
            let taken = match (first, self.at(1)) {
                (b'=', b'`') if marks != Marks::Keep && self.rest.starts_with(b"=`k8:") => {
                    self.skip(b"=`k8:".len());
                    self.part(|byte| utf8_encode(koi8(byte)));
                    continue;
                }
                _ if marks == Marks::Ignore => None,
                (b'^', digit @ b'0'..=b'9') => {
                    self.end_rich();
                    let colour = QUAKE3_COLOURS.get(usize::from(digit.wrapping_sub(b'0')));
                    self.state =
                        colour.copied().unwrap_or(WHITE) | (self.state & !(WHITE | HALF_ALPHA));
                    Some(2)
                }
                (b'^', b'&') => match self.terminal_colours() {
                    Some(()) => Some(TERMINAL_MARK),
                    None => {
                        self.plain()?;
                        continue;
                    }
                },
                (b'^', b'[') if link.is_none() => {
                    if marks == Marks::Keep {
                        self.push(u32::from(b'^') | HIDDEN)?;
                    }
                    let before = self.state;
                    self.state = RED;
                    if before & RICH == 0 {
                        self.state |=
                            before & (NON_CLEAR_BACKGROUND | HALF_ALPHA | BACKGROUND_MASK);
                    }
                    link = Some(Link {
                        start: self.out.len(),
                        before,
                        marks,
                    });
                    self.push(u32::from(b'['))?;
                    marks = Marks::Read;
                    self.skip(2);
                    continue;
                }
                (b'^', b']') => {
                    if marks == Marks::Keep {
                        self.push(u32::from(b'^') | HIDDEN)?;
                    }
                    if let Some(link) = link.take() {
                        self.push(u32::from(b']') | HIDDEN | LINK)?;
                        hide(&mut self.out, link.start);
                        self.state = link.before;
                        marks = link.marks;
                    } else {
                        self.push(u32::from(b']') | LINK)?;
                    }
                    self.skip(2);
                    continue;
                }
                (b'^', b'`') if marks != Marks::Keep && self.rest.starts_with(b"^`u8:") => {
                    self.skip(b"^`u8:".len());
                    self.part(|byte| vec![byte]);
                    continue;
                }
                (b'^', b'b') => {
                    self.state ^= BLINK;
                    Some(2)
                }
                (b'^', b'd') => {
                    self.state = if link.is_some() { RED } else { start };
                    Some(2)
                }
                (b'^', b'm' | b'a') => {
                    self.state ^= SECOND_SET;
                    Some(2)
                }
                (b'^', b'h') => {
                    self.state ^= HALF_ALPHA;
                    Some(2)
                }
                (b'^', b's') => {
                    if kept.len() < MOST_KEPT {
                        kept.push(self.state);
                    }
                    Some(2)
                }
                (b'^', b'r') => {
                    self.state = kept.pop().unwrap_or(self.state);
                    Some(2)
                }
                (b'^', b'U') if marks != Marks::Keep => {
                    let code = (2..CODE_MARK).fold(0, |code: u32, n| {
                        code.wrapping_shl(DIGIT_BITS) | loose_digit(self.at(n))
                    });
                    self.push(code | self.state)?;
                    self.skip(CODE_MARK);
                    continue;
                }
                (b'^', b'{') if marks != Marks::Keep => {
                    let mut length = 2_usize;
                    let mut code = 0_u32;
                    while let Some(digit) = hex_digit(self.at(length)) {
                        code = code.wrapping_shl(DIGIT_BITS) | digit;
                        length = length.saturating_add(1);
                    }
                    if self.at(length) == b'}' {
                        length = length.saturating_add(1);
                    }
                    self.push_code(code)?;
                    self.skip(length);
                    continue;
                }
                // Kept as they are.
                (b'^', b'U' | b'{') => Some(2),
                (b'^', b'x') => match self.rich_colour() {
                    Some(colour) => {
                        self.state = (self.state & !RICH_MASK) | colour;
                        Some(RICH_MARK)
                    }
                    None => Some(2),
                },
                (b'^', b'^') => {
                    if marks == Marks::Keep {
                        self.push(u32::from(b'^') | self.state)?;
                    }
                    self.skip(1);
                    if self.rest.is_empty() {
                        continue;
                    }
                    None
                }
                (b'&', b'c') => self.rich_colour().map(|colour| {
                    self.state = (self.state & !RICH_MASK) | colour;
                    RICH_MARK
                }),
                (b'&', b'r') => {
                    self.state = WHITE | (self.state & !(RICH_MASK | RICH));
                    Some(2)
                }
                _ => None,
            };
            match taken {
                Some(bytes) if marks != Marks::Keep => self.skip(bytes),
                Some(_) | None => self.plain()?,
            }
        }
        Ok(())
    }
}

/// The value of a hexadecimal digit.
fn hex_digit(byte: u8) -> Option<u32> {
    char::from(byte).to_digit(HEXADECIMAL)
}

/// A link being read: where its `[` is, how text before it was drawn, and what it does with marks.
struct Link {
    start: usize,
    before: u32,
    marks: Marks,
}

/// The value FTE's `dehex` has for a byte that may be no digit.
fn loose_digit(byte: u8) -> u32 {
    const TEN: i32 = 10;
    let from = match byte {
        b'0'..=b'9' => i32::from(b'0'),
        b'A'..=b'F' => i32::from(b'A').wrapping_sub(TEN),
        _ => i32::from(b'a').wrapping_sub(TEN),
    };
    i32::from(byte).wrapping_sub(from).cast_unsigned()
}

/// Hides a link's `[`, and everything from the first backslash of it on.
fn hide(line: &mut [Glyph], start: usize) {
    let Some([bracket, rest @ ..]) = line.get_mut(start..) else {
        return;
    };
    bracket.0 |= HIDDEN | LINK;
    let shown = rest
        .iter()
        .position(|glyph| glyph.character() == u32::from(b'\\'))
        .unwrap_or_else(|| rest.len().saturating_sub(1));
    for glyph in rest.get_mut(shown..).unwrap_or_default() {
        glyph.0 |= HIDDEN;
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

/// `COM_DeFunString` that ignores the flags: the shown characters of `line`, in `size` bytes.
#[must_use]
pub fn shown_text(line: &[Drawn], size: usize, encoding: Encoding) -> Vec<u8> {
    let mut room = size.saturating_sub(1);
    let mut out = Vec::new();
    for glyph in line {
        if glyph.is_hidden() {
            continue;
        }
        let Some(bytes) = unicode_encode(glyph.code, room.saturating_sub(1), encoding, Markup::Off)
        else {
            break;
        };
        room = room.saturating_sub(bytes.len());
        out.extend(bytes);
    }
    out
}

/// `COM_DeFunString`: `line` as text with its marks, in `size` bytes.
#[must_use]
pub fn marked_text(line: &[Drawn], size: usize, encoding: Encoding) -> Vec<u8> {
    let mut writer = Writer {
        room: size.saturating_sub(1),
        out: Vec::new(),
        encoding,
    };
    let _full = writer.write(line);
    writer.out
}

struct Writer {
    room: usize,
    out: Vec<u8>,
    encoding: Encoding,
}

impl Writer {
    fn mark(&mut self, mark: &[u8]) -> Result<(), Full> {
        if self.room <= mark.len() {
            return Err(Full);
        }
        self.room = self.room.saturating_sub(mark.len());
        self.out.extend_from_slice(mark);
        Ok(())
    }

    fn write(&mut self, line: &[Drawn]) -> Result<(), Full> {
        let mut flags = WHITE;
        let mut before_link = WHITE;
        let end = Drawn {
            code: 0,
            flags: WHITE,
        };
        for (at, glyph) in line.iter().chain([&end]).enumerate() {
            let mut code = glyph.code;
            let mut wanted = glyph.flags;
            if wanted == LINK | HIDDEN && code == u32::from(b'[') {
                self.mark(b"^[")?;
                before_link = flags;
                flags = RED;
                continue;
            }
            if wanted == LINK | HIDDEN && code == u32::from(b']') {
                self.mark(b"^]")?;
                flags = before_link;
                continue;
            }
            if wanted != flags {
                self.changes(flags, &mut wanted, &mut code)?;
                flags = wanted;
            }
            if at >= line.len() {
                break;
            }
            let bytes =
                unicode_encode(code, self.room.saturating_sub(1), self.encoding, Markup::On)
                    .ok_or(Full)?;
            self.room = self.room.saturating_sub(bytes.len());
            self.out.extend(bytes);
        }
        Ok(())
    }

    /// The marks that change how text is drawn from `from` to `to`.
    fn changes(&mut self, from: u32, to: &mut u32, code: &mut u32) -> Result<(), Full> {
        const PRINTED: core::ops::RangeInclusive<u32> = 32..=127;
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        let digit = |shift: u32, flags: u32| {
            HEX.get(usize::from(nibble(flags, shift)))
                .copied()
                .unwrap_or(b'0')
        };
        let mut changed = from ^ *to;
        if changed & BLINK != 0 {
            self.mark(b"^b")?;
        }
        if changed & SECOND_SET != 0 {
            if self.encoding == Encoding::Quake && PRINTED.contains(code) && *to & SECOND_SET != 0 {
                *to &= !SECOND_SET;
                *code |= QUAKE | u32::from(HIGH_BIT);
            } else {
                self.mark(b"^a")?;
            }
        }
        if *to & RICH != 0 {
            if changed & (RICH | RICH_MASK) != 0 {
                let [red, green, blue] =
                    [RICH_RED_SHIFT, RICH_GREEN_SHIFT, RICH_BLUE_SHIFT].map(|s| digit(s, *to));
                self.mark(&[b'^', b'x', red, green, blue])?;
            }
            return Ok(());
        }
        if changed & (RICH | FOREGROUND_MASK | BACKGROUND_MASK | NON_CLEAR_BACKGROUND) != 0 {
            if changed & RICH != 0 {
                changed = (changed & !RICH_MASK) | (WHITE & RICH_MASK);
            }
            let quake3 = QUAKE3_DIGITS
                .get(usize::from(nibble(*to, FOREGROUND_SHIFT)))
                .copied()
                .unwrap_or(0);
            if changed & (BACKGROUND_MASK | NON_CLEAR_BACKGROUND) == 0 && quake3 != 0 {
                // `d = codeflags`, which the half transparency below is then read from.
                changed = *to;
                self.mark(&[b'^', quake3])?;
            } else {
                let front = if *to & FOREGROUND_MASK == WHITE {
                    b'-'
                } else {
                    digit(FOREGROUND_SHIFT, *to)
                };
                let back = if *to & NON_CLEAR_BACKGROUND != 0 {
                    digit(BACKGROUND_SHIFT, *to)
                } else {
                    b'-'
                };
                self.mark(&[b'^', b'&', front, back])?;
            }
        }
        if changed & HALF_ALPHA != 0 {
            self.mark(b"^h")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Drawn, Encoding, Glyph, Ink, Marks, drawn, marked_text, shown_text};

    fn line(text: &str) -> Vec<Drawn> {
        drawn(&Glyph::PLAIN.parse(text.as_bytes(), 100, Marks::Read, Encoding::Quake))
    }

    // spec CSM-28.7: hidden marks are no text, and are written again only when they are asked for
    #[test]
    fn a_link_is_written_with_its_marks_or_without() {
        let line = line("a^[b\\k\\v^]");
        let starts = line.iter().position(|glyph| glyph.starts_link());
        let ends = line.iter().position(|glyph| glyph.ends_link());
        assert!(starts < ends && ends == line.len().checked_sub(1));
        assert_eq!(shown_text(&line, 100, Encoding::Quake), b"ab");
        assert_eq!(marked_text(&line, 100, Encoding::Quake), b"a^[b\\k\\v^]");
        // What is revealed is no mark of a link any more.
        let revealed: Vec<_> = line.iter().map(|glyph| glyph.revealed()).collect();
        assert!(revealed.iter().all(|glyph| !glyph.is_hidden()));
        assert!(
            !revealed
                .iter()
                .any(|glyph| glyph.starts_link() || glyph.ends_link())
        );
    }

    // spec CSM-28.8: the engine's own colours, on nothing
    #[test]
    fn a_glyph_takes_a_colour() {
        let plain = Drawn::plain(u32::from(b'a'));
        assert_eq!(plain.in_ink(Ink::White), plain);
        let [green, yellow] = [Ink::Green, Ink::Yellow].map(|ink| plain.in_ink(ink));
        let greener = |[red, green, blue]: [f32; 3]| green > red && green > blue;
        assert!(greener(green.colour()));
        let [red, green, blue] = yellow.colour();
        assert!(red > blue && green > blue);
        assert_eq!(yellow.background(), None);
        let inked = Glyph::inked(Ink::Yellow).parse(b"a", 100, Marks::Read, Encoding::Quake);
        assert_eq!(drawn(&inked), [yellow]);
    }
}

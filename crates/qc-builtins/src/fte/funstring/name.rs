// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_main.c, SV_FixupName
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, COM_DeFunString

//! What a client may be called under FTE (FTEBI-34.6): a name keeps its colours, and no mark that
//! would spoil another line.

use qc_vm::convert::float_to_int;
use qs_bytes::unicode::{Encoding, Markup, QUAKE, unicode_encode};

use super::{
    BACKGROUND, BACKGROUND_SHIFT, BLINK, Character, FOREGROUND, FOREGROUND_SHIFT, Full, HALF_ALPHA,
    HAS_BACKGROUND, HIGH_BIT, LINK, RICH, RICH_COLOUR, RICH_SHIFTS, SECOND_SET, WHITE, characters,
};
use crate::engine_state::EngineState;

/// `sizeof(newname)`.
const NAME_BUFFER: usize = 80;
/// The name of a client whose own name shows nothing.
const UNNAMED: &[u8] = b"unnamed";
/// Quake's pictures in the characters of a font.
const PICTURES: core::ops::Range<u32> = 0xe100..0xe200;
/// The characters that Quake has in two sets.
const PRINTED: core::ops::RangeInclusive<u32> = 32..=127;
/// The digit of `^` that gives each of the 16 colours, where one does.
const QUAKE3_DIGITS: &[u8; 16] = b"0\0\0\0\0\0\0\0\x004251637";
const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
const DIGIT_MASK: u32 = 0xf;

/// `iswhite`: a blank of either of Quake's character sets.
const fn is_blank(byte: u8) -> bool {
    matches!(byte, b' ' | 12 | 138 | 160)
}

/// `isinvalid`: a byte that no name has.
const fn is_refused(byte: u8) -> bool {
    matches!(byte, b':' | b'\\' | b'$' | b'\r' | b'\n' | b'"' | u8::MAX)
}

impl EngineState {
    /// `SV_FixupName`: `name` without what no name may have.
    #[must_use]
    pub fn fitting_name(&self, name: &[u8]) -> Vec<u8> {
        // 1 and 2 would give the whole line that has the name another colour.
        let is_skipped =
            |byte: &&u8| is_blank(**byte) || is_refused(**byte) || matches!(byte, 1 | 2);
        let kept: Vec<u8> = name
            .iter()
            .skip_while(is_skipped)
            .copied()
            .filter(|byte| !is_refused(*byte))
            .take(NAME_BUFFER.saturating_sub(1))
            .collect();
        let style = self.text_style();
        let (line, _) = characters(&kept, NAME_BUFFER, WHITE, style);
        let keeps_second_set = float_to_int(self.cvars.value("sv_highchars").unwrap_or(0.0)) != 0;
        let is_unfit = |character: &Character| {
            character.is_hidden()
                || character.flags & (LINK | RICH) == LINK
                || PICTURES.contains(&character.code)
                || !keeps_second_set && character.flags & SECOND_SET != 0
        };
        let mut writer = Writer {
            room: NAME_BUFFER.saturating_sub(1),
            out: Vec::new(),
            encoding: style.encoding,
            flags: WHITE,
        };
        let _full = writer.write(&line);
        let mut shown = writer.out;
        if shown.is_empty() || line.iter().any(is_unfit) {
            shown = UNNAMED.to_vec();
        }
        while shown.len() > 1 && shown.last().is_some_and(|byte| is_blank(*byte)) {
            shown.pop();
        }
        shown
    }
}

/// `COM_DeFunString`: writes characters as text, with the marks that say how they are drawn.
///
/// A name with a link in it is refused before its text is used, so the marks of one are not written.
struct Writer {
    room: usize,
    out: Vec<u8>,
    encoding: Encoding,
    /// `fl`: how the last character was drawn.
    flags: u32,
}

/// The digit that `flags` has from bit `shift` on, as one of `digits`.
fn digit(flags: u32, shift: u32, digits: &[u8; 16]) -> u8 {
    let value = usize::try_from(flags.wrapping_shr(shift) & DIGIT_MASK);
    let digit = value.ok().and_then(|value| digits.get(value));
    digit.copied().unwrap_or(0)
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

    fn write(&mut self, line: &[Character]) -> Result<(), Full> {
        for character in line {
            let shown = self.change_to(*character)?;
            let room = self.room.saturating_sub(1);
            let bytes = unicode_encode(shown.code, room, self.encoding, Markup::On).ok_or(Full)?;
            self.room = self.room.saturating_sub(bytes.len());
            self.out.extend(bytes);
        }
        // The marks that end the line as it began.
        let end = Character {
            code: 0,
            flags: WHITE,
        };
        self.change_to(end).map(|_| ())
    }

    /// Writes the marks after which `character` is drawn as it is to be, and gives the character
    /// that is written then.
    fn change_to(&mut self, character: Character) -> Result<Character, Full> {
        let Character {
            mut code,
            mut flags,
        } = character;
        let mut changed = self.flags ^ flags;
        if changed & BLINK != 0 {
            self.mark(b"^b")?;
        }
        if changed & SECOND_SET != 0 {
            let is_quakes = self.encoding == Encoding::Quake && PRINTED.contains(&code);
            if is_quakes && flags & SECOND_SET != 0 {
                flags &= !SECOND_SET;
                code |= QUAKE | u32::from(HIGH_BIT);
            } else {
                self.mark(b"^a")?;
            }
        }
        if flags & RICH != 0 {
            if changed & (RICH | RICH_COLOUR) != 0 {
                let [red, green, blue] = RICH_SHIFTS.map(|shift| digit(flags, shift, DIGITS));
                self.mark(&[b'^', b'x', red, green, blue])?;
            }
        } else {
            if changed & (RICH | FOREGROUND | BACKGROUND | HAS_BACKGROUND) != 0 {
                if changed & RICH != 0 {
                    changed = (changed & !RICH_COLOUR) | WHITE;
                }
                let quake3 = digit(flags, FOREGROUND_SHIFT, QUAKE3_DIGITS);
                if changed & (BACKGROUND | HAS_BACKGROUND) == 0 && quake3 != 0 {
                    // FTE reads the half transparency below from the new flags.
                    changed = flags;
                    self.mark(&[b'^', quake3])?;
                } else {
                    let front = match flags & FOREGROUND {
                        WHITE => b'-',
                        _ => digit(flags, FOREGROUND_SHIFT, DIGITS),
                    };
                    let back = match flags & HAS_BACKGROUND {
                        0 => b'-',
                        _ => digit(flags, BACKGROUND_SHIFT, DIGITS),
                    };
                    self.mark(&[b'^', b'&', front, back])?;
                }
            }
            if changed & HALF_ALPHA != 0 {
                self.mark(b"^h")?;
            }
        }
        self.flags = flags;
        Ok(Character { code, flags })
    }
}

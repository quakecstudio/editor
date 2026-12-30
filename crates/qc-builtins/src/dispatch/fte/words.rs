// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_ArgC, tokenizeqc, PF_Tokenize, PF_tokenize_console, PF_tokenizebyseparator, PF_argv_start_index, PF_argv_end_index, PF_ArgV, PF_argescape, PF_sprintf_internal, PF_sprintf
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, unicode_strpad

//! The builtins that cut a text into words, and `sprintf` (FTEBI-10).

use qc_types::{Slot, ofs_parm};
use qc_vm::convert::{float_to_int, int_to_float};

use super::text::Unit;
use super::{Call, Outcome};
use crate::error::BuiltinError;
use crate::fte::Function;
use crate::fte::parse::{Escapes, Quotes, Words, quoted};
use crate::fte::text::LONGEST_RESULT;
use crate::fte::unicode::{Encoding, Markup, unicode_encode};
use crate::printf::{self, Aligned};
use crate::tokenize::{MAX_SEPARATORS, TokenIndex};

/// `char outbuf[65536]` and `char quotedbuf[65536]` of `sprintf`.
const LONGEST_PRINTED: usize = 65536;
/// `char buf[16]` for one character.
const CHARACTER_ROOM: usize = 16;

impl Call<'_, '_, '_> {
    /// Answers the functions of this module.
    pub(super) fn words(&mut self, function: Function) -> Option<Outcome> {
        Some(match function {
            Function::ArgC => {
                let count = self.engine().tokens.count();
                self.return_count(count)
            }
            Function::ArgV => self.argv(),
            Function::ArgvStartIndex => {
                self.token_edge(|call, index| call.engine().tokens.start(index))
            }
            Function::ArgvEndIndex => {
                self.token_edge(|call, index| call.engine().tokens.end(index))
            }
            Function::Tokenize => self.tokenize(Words::Program),
            Function::TokenizeConsole => self.tokenize(Words::Console),
            Function::Tokenizebyseparator => self.tokenizebyseparator(),
            Function::Argescape => self.argescape(),
            Function::Sprintf => self.sprintf(),
            _ => return None,
        })
    }

    fn return_count(&mut self, count: usize) -> Outcome {
        self.return_float(int_to_float(i32::try_from(count).unwrap_or(i32::MAX)))
    }

    /// `dpcompat_console`.
    pub fn escapes(&mut self) -> Escapes {
        if float_to_int(self.setting("dpcompat_console")) == 0 {
            Escapes::None
        } else {
            Escapes::DarkPlaces
        }
    }

    /// The words of `text`, kept for `argv`; returns how many.
    pub fn keep_words(&mut self, text: &[u8], words: Words) -> usize {
        let escapes = self.escapes();
        let tokens = &mut self.engine().tokens;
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

    fn tokenize(&mut self, words: Words) -> Outcome {
        let text = self.string(0)?;
        let count = self.keep_words(&text, words);
        self.return_count(count)
    }

    fn tokenizebyseparator(&mut self) -> Outcome {
        let text = self.string(0)?;
        let most = u16::try_from(MAX_SEPARATORS).unwrap_or(u16::MAX);
        let mut separators = Vec::new();
        for n in 1..=self.argc().saturating_sub(1).min(most) {
            separators.push(self.string(n)?);
        }
        let tokens = &mut self.engine().tokens;
        tokens.clear();
        if !text.is_empty() {
            let (mut start, mut at) = (0_usize, 0_usize);
            while let Some(rest @ [_, ..]) = text.get(at..) {
                match separators.iter().find(|part| rest.starts_with(part)) {
                    // An empty separator would never end; FTE's fills memory.
                    Some(part) if !part.is_empty() => {
                        tokens.push(text.get(start..at).unwrap_or_default().to_vec(), start..at);
                        at = at.saturating_add(part.len());
                        start = at;
                    }
                    Some(_) | None => at = at.saturating_add(1),
                }
            }
            tokens.push(
                text.get(start..).unwrap_or_default().to_vec(),
                start..text.len(),
            );
        }
        let count = tokens.count();
        self.return_count(count)
    }

    fn argv(&mut self) -> Outcome {
        let index = TokenIndex::new(self.whole(0)?);
        match self.engine().tokens.text(index).map(<[u8]>::to_vec) {
            Some(text) => self.return_string(text),
            None => self.return_int(0),
        }
    }

    fn token_edge(&mut self, edge: impl FnOnce(&mut Self, TokenIndex) -> i64) -> Outcome {
        let index = TokenIndex::new(self.whole(0)?);
        let at = i32::try_from(edge(self, index)).unwrap_or(i32::MAX);
        self.return_float(int_to_float(at))
    }

    fn argescape(&mut self) -> Outcome {
        let text = self.string(0)?;
        let escapes = self.escapes();
        self.return_string(quoted(&text, LONGEST_RESULT, Quotes::Written, escapes))
    }

    fn sprintf(&mut self) -> Outcome {
        let format = self.string(0)?;
        let text = self.formatted(&format, 1)?;
        self.return_string(text)
    }

    /// `PF_sprintf_internal`: `format` with the parameters from `first` on (FTEBI-10.5).
    ///
    /// # Errors
    ///
    /// When the program's globals end before a parameter.
    pub fn formatted(&mut self, format: &[u8], first: usize) -> Result<Vec<u8>, BuiltinError> {
        printf::sprintf(format, first, self)
    }
}

impl printf::Args for Call<'_, '_, '_> {
    fn count(&self) -> usize {
        usize::from(self.argc())
    }

    fn word(&self, arg: usize, offset: usize) -> u32 {
        let slot = u16::try_from(arg)
            .ok()
            .and_then(ofs_parm)
            .and_then(|slot| i32::from(slot).checked_add(i32::try_from(offset).ok()?));
        self.context
            .machine_view()
            .global(slot.unwrap_or(i32::MAX))
            .map_or(0, Slot::bits)
    }

    fn string(&mut self, arg: usize) -> Result<Vec<u8>, BuiltinError> {
        Call::string(self, u16::try_from(arg).unwrap_or(u16::MAX))
    }

    fn size(&self) -> usize {
        LONGEST_PRINTED
    }

    fn quoted(&mut self, text: &[u8]) -> Vec<u8> {
        let escapes = self.escapes();
        quoted(text, LONGEST_PRINTED, Quotes::Written, escapes)
    }

    fn character(&mut self, code: u32) -> Vec<u8> {
        match self.unit() {
            Unit::Bytes => vec![code.to_le_bytes()[0]],
            Unit::Characters(encoding) => {
                unicode_encode(code, CHARACTER_ROOM, encoding, Markup::Off).unwrap_or_default()
            }
        }
    }

    /// `unicode_strpad`, which counts characters only of UTF-8.
    fn aligned(&mut self, text: &[u8], how: Aligned) -> Option<Vec<u8>> {
        let unit = match self.unit() {
            unit @ Unit::Characters(Encoding::Utf8 | Encoding::Utf8Forced) => unit,
            Unit::Bytes | Unit::Characters(Encoding::Quake | Encoding::Latin) => return None,
        };
        let most = how.precision.and_then(|most| i32::try_from(most).ok());
        let kept = text.get(..unit.byte(text, most.unwrap_or(i32::MAX)))?;
        let spaces = how
            .width
            .saturating_sub(unit.count(kept))
            .min(LONGEST_PRINTED);
        Some(how.side.pad(kept, spaces))
    }

    /// The rest of the format goes to the console, and `sprintf` gives what it has.
    fn refuse(&mut self, rest: &[u8]) {
        let message = [b"PF_sprintf: invalid format string: ", rest, b"\n"].concat();
        self.print(&message);
    }
}

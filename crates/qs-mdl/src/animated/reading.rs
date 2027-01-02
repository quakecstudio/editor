// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_model.c, Mod_LoadModelWorker
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, COM_ParseType, COM_StripExtension

//! Which format a model's file has, and what every loader reads it with (FTEMDL-4).

use qs_bytes::atof::atof;
use qs_bytes::cursor::Cursor as TextCursor;
use qs_bytes::latin1;
use qs_units::Vec3;

use super::messages::Severity;
use super::{AnimatedModel, Files, Loaded, Message, ModelError};
use crate::cursor::Cursor;
use crate::mdl::make::single;

/// The shortest file that is looked at.
const SHORTEST: usize = 4;

/// A file of numbers being read. It fails where the file ends.
pub(super) type Bytes<'a> = Cursor<'a, ModelError>;

/// Starts to read `bytes` at a place that the file names.
pub(super) fn bytes_at(bytes: &[u8], place: usize) -> Bytes<'_> {
    Cursor::new(bytes, place, |_| ModelError::Truncated)
}

impl Bytes<'_> {
    pub(super) fn vector(&mut self) -> Result<Vec3, ModelError> {
        Ok(Vec3::new(self.float()?, self.float()?, self.float()?))
    }

    /// A count or place, which a file cannot have less than none of.
    pub(super) fn size(&mut self) -> Result<usize, ModelError> {
        usize::try_from(self.int()?).map_err(|_| ModelError::Truncated)
    }

    /// A name in a `char` array of `length`, up to its 0.
    pub(super) fn name(&mut self, length: usize) -> Result<Vec<u8>, ModelError> {
        let text = self.take(length)?;
        let end = text.iter().position(|byte| *byte == 0).unwrap_or(length);
        Ok(text.get(..end).unwrap_or_default().to_vec())
    }
}

/// A place in a list of a file's records.
pub(super) fn record(start: usize, n: usize, size: usize) -> usize {
    n.saturating_mul(size).saturating_add(start)
}

/// `COM_ParseType`: the words of a text. A comment, `//` or `/* */`, is between words; a word in
/// quotes may have blanks.
#[derive(Clone, Copy, Debug)]
pub(super) struct Words<'a>(TextCursor<'a>);

impl<'a> Words<'a> {
    pub(super) const fn new(text: &'a [u8]) -> Self {
        Self(TextCursor { text, at: 0 })
    }

    /// Whether a byte is between words. FTE's `char` has a sign, so 128 and over are.
    const fn is_blank(byte: u8) -> bool {
        byte <= b' ' || !byte.is_ascii()
    }

    /// The next word as a number, 0 for one that is none.
    pub(super) fn float(&mut self) -> f32 {
        single(atof(&self.next().unwrap_or_default()))
    }

    /// `atoi` of the next word.
    pub(super) fn int(&mut self) -> i32 {
        atoi(&self.next().unwrap_or_default())
    }

    pub(super) fn word(&mut self) -> Vec<u8> {
        self.next().unwrap_or_default()
    }
}

impl Iterator for Words<'_> {
    type Item = Vec<u8>;

    fn next(&mut self) -> Option<Vec<u8>> {
        let text = &mut self.0;
        loop {
            match (text.peek(0), text.peek(1)) {
                (0, _) => return None,
                (b'/', b'/') => {
                    while !matches!(text.peek(0), 0 | b'\n') {
                        text.skip(1);
                    }
                }
                (b'/', b'*') => {
                    text.skip(2);
                    while text.peek(0) != 0 && (text.peek(0), text.peek(1)) != (b'*', b'/') {
                        text.skip(1);
                    }
                    text.skip(2);
                }
                (byte, _) if Self::is_blank(byte) => text.skip(1),
                _ => break,
            }
        }
        let mut word = Vec::new();
        if text.peek(0) == b'"' {
            text.skip(1);
            while !matches!(text.peek(0), 0 | b'"') {
                word.push(text.take());
            }
            text.skip(1);
        } else {
            while !Self::is_blank(text.peek(0)) {
                word.push(text.take());
            }
        }
        Some(word)
    }
}

/// C's `atoi`.
pub(super) fn atoi(text: &[u8]) -> i32 {
    let text = text.trim_ascii_start();
    let (is_negative, digits) = match text {
        [b'-', digits @ ..] => (true, digits),
        [b'+', digits @ ..] => (false, digits),
        digits => (false, digits),
    };
    let magnitude = digits
        .iter()
        .take_while(|digit| digit.is_ascii_digit())
        .fold(0_i32, |sum, digit| {
            let digit = i32::from(digit.wrapping_sub(b'0'));
            sum.wrapping_mul(DECIMAL).wrapping_add(digit)
        });
    if is_negative {
        magnitude.wrapping_neg()
    } else {
        magnitude
    }
}

const DECIMAL: i32 = 10;

/// `COM_StripExtension`.
pub(super) fn without_extension(name: &str) -> &str {
    let mut name = name;
    loop {
        let folders = name
            .len()
            .saturating_sub(name.rsplit('/').next().unwrap_or(name).len());
        let Some((before, extension)) = name.rsplit_once('.') else {
            return name;
        };
        if before.len() < folders || before.is_empty() {
            return name;
        }
        name = before;
        if !matches!(extension, "gz" | "xz") {
            return name;
        }
    }
}

/// A model being read, `model_t` while it loads.
pub(super) struct Loader<'a> {
    pub(super) name: &'a str,
    files: &'a Files<'a>,
    messages: Vec<Message>,
}

impl<'a> Loader<'a> {
    pub(super) const fn new(name: &'a str, files: &'a Files<'a>) -> Self {
        Self {
            name,
            files,
            messages: Vec::new(),
        }
    }

    pub(super) fn file(&self, name: &str) -> Option<Vec<u8>> {
        (self.files)(name)
    }

    /// The file whose name is the model's and `ending`.
    pub(super) fn file_beside(&self, ending: &str) -> Option<Vec<u8>> {
        self.file(&[self.name, ending].concat())
    }

    pub(super) fn say(&mut self, message: Message) {
        self.messages.push(message);
    }

    pub(super) fn warn_about(&mut self, text: &'static str, word: impl Into<Vec<u8>>) {
        self.say(Message::new(Severity::Warning, text).about(word));
    }

    /// The first bytes tell the format.
    pub(super) fn read(mut self, bytes: &[u8]) -> Result<Loaded, ModelError> {
        if bytes.len() < SHORTEST {
            return Err(ModelError::Truncated);
        }
        let alias = match bytes {
            [b'I', b'D', b'P', b'O', ..]
            | [b'M', b'D', b'1', b'6', ..]
            | [b'R', b'A', b'P', b'O', ..] => self.read_quake(bytes)?,
            [b'I', b'D', b'S', b'T', 10, 0, 0, 0, ..] => {
                let model = self.read_half_life(bytes)?;
                return Ok(self.loaded(AnimatedModel::HalfLife(model)));
            }
            _ if bytes.starts_with(b"INTERQUAKEMODEL\0") => self.read_iqm(bytes)?,
            _ => {
                let magic = bytes.get(..SHORTEST).unwrap_or_default();
                return Err(ModelError::Refused(
                    Message::new(Severity::Warning, "Unrecognised model format {?}").about(magic),
                ));
            }
        };
        Ok(self.loaded(AnimatedModel::Alias(alias)))
    }

    fn loaded(self, model: AnimatedModel) -> Loaded {
        Loaded {
            model,
            messages: self.messages,
        }
    }
}

/// Bytes of a file as part of the name of another.
pub(super) fn file_name(bytes: &[u8]) -> String {
    latin1(bytes)
}

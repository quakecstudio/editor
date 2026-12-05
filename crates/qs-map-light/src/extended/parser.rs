// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997  Id Software, Inc.
// Copyright (C) 1997       Greg Lewis
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: common/parser.cc, parse_token
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: common/entdata.cc, parse, EntData_ParseInto

//! ericw-tools' tokens (`parser_t`, LIGHT-8.10): the words and quoted strings of the entity
//! lump and of the surface lights files, and the entities they make.

use crate::extended::keys::{Dict, Value};
use crate::{EntityText, LightError, LightWarning};

/// The largest byte `parse_token` takes as white space: a byte past 127 is a negative `char`,
/// and so white space too.
const SPACE_MAX: u8 = 32;

/// A token reader over one text (`parser_t`).
pub(crate) struct Parser<'a> {
    text: &'a [u8],
    at: usize,
    line: usize,
    of: EntityText,
}

/// Whether `parse_token` skips `byte`: a signed `char` of at most 32, so any past 127.
const fn blank(byte: u8) -> bool {
    byte <= SPACE_MAX || byte > i8::MAX.unsigned_abs()
}

impl<'a> Parser<'a> {
    /// A reader at the start of `text`, its first line 1; the text ends at its first NUL, as
    /// the C string does.
    pub(crate) fn new(text: &'a [u8], of: EntityText) -> Self {
        Self {
            text: text.split(|&b| b == 0).next().unwrap_or_default(),
            at: 0,
            line: 1,
            of,
        }
    }

    /// The byte `ahead` of the reader, NUL past the end as the C string's terminator is.
    fn byte(&self, ahead: usize) -> u8 {
        self.text
            .get(self.at.saturating_add(ahead))
            .copied()
            .unwrap_or_default()
    }

    /// `parse_token`: the next word or quoted string, none at the end of the text. A `//` or
    /// `;` starts a comment to the end of the line; a quoted string keeps each backslash and
    /// the byte after it, warning of an escape it does not know (LIGHT-8.10).
    ///
    /// # Errors
    ///
    /// [`LightError::QuotedEof`] for a quoted string the text ends in.
    pub(crate) fn token(
        &mut self,
        warnings: &mut Vec<LightWarning>,
    ) -> Result<Option<Vec<u8>>, LightError> {
        loop {
            match self.byte(0) {
                0 => return Ok(None),
                b'\n' => {
                    self.line = self.line.saturating_add(1);
                    self.at = self.at.saturating_add(1);
                }
                byte if blank(byte) => self.at = self.at.saturating_add(1),
                b'/' if self.byte(1) == b'/' => self.skip_comment(),
                b';' => self.skip_comment(),
                _ => break,
            }
        }
        let mut token = Vec::new();
        if self.byte(0) == b'"' {
            self.at = self.at.saturating_add(1);
            loop {
                match self.byte(0) {
                    b'"' => break,
                    0 => {
                        return Err(LightError::QuotedEof {
                            of: self.of,
                            line: self.line,
                        });
                    }
                    b'\\' => self.escape(&mut token, warnings),
                    _ => {}
                }
                token.push(self.byte(0));
                self.at = self.at.saturating_add(1);
            }
            self.at = self.at.saturating_add(1);
        } else {
            while !blank(self.byte(0)) {
                token.push(self.byte(0));
                self.at = self.at.saturating_add(1);
            }
        }
        Ok(Some(token))
    }

    /// A comment, skipped to past its line's newline; one the text ends in ends the text.
    fn skip_comment(&mut self) {
        let rest = self.text.get(self.at..).unwrap_or_default();
        match rest.iter().position(|&b| b == b'\n') {
            Some(newline) => {
                self.at = self.at.saturating_add(newline).saturating_add(1);
                self.line = self.line.saturating_add(1);
            }
            None => self.at = self.text.len(),
        }
    }

    /// A backslash in a quoted string: `\n`, `\'`, `\r`, `\t`, `\\` and `\b` are kept whole,
    /// `\x` and a digit keep the backslash, `\"` keeps the quote in the string unless a line
    /// ends after it, and any other byte is warned of; the backslash itself is pushed by the
    /// caller.
    fn escape(&mut self, token: &mut Vec<u8>, warnings: &mut Vec<LightWarning>) {
        let next = self.byte(1);
        match next {
            b'n' | b'\'' | b'r' | b't' | b'\\' | b'b' => {
                token.push(b'\\');
                self.at = self.at.saturating_add(1);
            }
            b'x' | b'0'..=b'9' => {}
            b'"' => {
                if matches!(self.byte(2), b'\r' | b'\n') {
                    warnings.push(LightWarning::EscapedQuoteAtEnd {
                        of: self.of,
                        line: self.line,
                    });
                } else {
                    token.push(b'\\');
                    self.at = self.at.saturating_add(1);
                }
            }
            _ => warnings.push(LightWarning::UnknownEscape {
                of: self.of,
                line: self.line,
                escape: next,
            }),
        }
    }

    /// `EntData_ParseInto`: every entity to the end of the text, each `entdict_t::parse`d
    /// (LIGHT-8.10).
    ///
    /// # Errors
    ///
    /// [`LightError::ExpectedBrace`] for an entity not opened by `{`, [`LightError::Unclosed`]
    /// for one the text ends in, [`LightError::NoValue`] for a key with `}` for its value,
    /// and [`LightError::QuotedEof`].
    pub(crate) fn entities(
        mut self,
        warnings: &mut Vec<LightWarning>,
    ) -> Result<Vec<Dict>, LightError> {
        let mut dicts = Vec::new();
        while let Some(open) = self.token(warnings)? {
            if open != b"{" {
                return Err(LightError::ExpectedBrace { found: open });
            }
            let mut dict = Dict::default();
            loop {
                let key = self.token(warnings)?.ok_or(LightError::Unclosed)?;
                if key == b"}" {
                    break;
                }
                let value = self.token(warnings)?.ok_or(LightError::Unclosed)?;
                if value == b"}" {
                    return Err(LightError::NoValue);
                }
                dict.set(Self::trimmed(&key), value);
            }
            dicts.push(dict);
        }
        Ok(dicts)
    }

    /// `entdict_t::parse`'s trim of a key: white space taken off its front, then, while it
    /// ends in white space, its first byte taken off, as ericw-tools' second loop erases at
    /// the front (LIGHT-8.10).
    fn trimmed(key: &[u8]) -> &[u8] {
        let mut key = key;
        while let [first, rest @ ..] = key
            && Value::c_space(*first)
        {
            key = rest;
        }
        while let [_, rest @ ..] = key
            && key.last().is_some_and(|&last| Value::c_space(last))
        {
            key = rest;
        }
        key
    }
}

#[cfg(test)]
mod tests;

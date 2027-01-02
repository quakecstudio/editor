// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2002-2003 Victor Luchits
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_shader.c, COM_ParseExt, Shader_ParseString, Shader_ParseSensString, Shader_ParseExactString, Shader_Skip, Shader_ParseBody, Shader_ParseVector

//! The words of a script of materials (FTEMAT-1).

use qs_bytes::cursor::Cursor;
use qs_units::Vec3;

use super::number;

/// Where the next word may be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Within {
    TheLine,
    TheText,
}

/// Whether a comma ends a word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Comma {
    Ends,
    Belongs,
}

/// A script being read.
#[derive(Clone, Copy, Debug)]
pub(super) struct Words<'a> {
    text: Cursor<'a>,
    /// Whether a word was sought behind the end.
    is_over: bool,
}

impl<'a> Words<'a> {
    pub(super) const fn new(text: &'a [u8], at: usize) -> Self {
        Self {
            text: Cursor { text, at },
            is_over: false,
        }
    }

    pub(super) const fn at(&self) -> usize {
        self.text.at
    }

    pub(super) const fn is_over(&self) -> bool {
        self.is_over
    }

    /// Reads no more.
    pub(super) const fn end(&mut self) {
        self.is_over = true;
    }

    /// Whether a `}` is next, which ends the pass or the material.
    pub(super) fn at_close(&self) -> bool {
        self.text.peek(0) == b'}'
    }

    /// `COM_ParseExt`: the next word, empty when there is none.
    pub(super) fn next(&mut self, within: Within, comma: Comma) -> String {
        if self.is_over {
            return String::new();
        }
        loop {
            match (self.text.peek(0), self.text.peek(1)) {
                (0, _) => {
                    self.is_over = true;
                    return String::new();
                }
                (b'\n', _) if within == Within::TheLine => return String::new(),
                (..=b' ', _) => self.text.skip(1),
                (b'/', b'/') => {
                    while !matches!(self.text.peek(0), 0 | b'\n') {
                        self.text.skip(1);
                    }
                }
                (b'/', b'*') => {
                    let start = self.text;
                    self.text.skip(2);
                    loop {
                        match (self.text.peek(0), self.text.peek(1)) {
                            (0, _) => break,
                            (b'*', b'/') => {
                                self.text.skip(2);
                                break;
                            }
                            (b'\n', _) if within == Within::TheLine => {
                                self.text = start;
                                return String::new();
                            }
                            _ => self.text.skip(1),
                        }
                    }
                }
                _ => break,
            }
        }
        let mut word = Vec::new();
        if self.text.peek(0) == b'"' {
            self.text.skip(1);
            loop {
                match self.text.take() {
                    0 | b'"' => break,
                    byte => word.push(byte),
                }
            }
        } else {
            loop {
                word.push(self.text.take());
                match self.text.peek(0) {
                    ..=b' ' => break,
                    b',' if comma == Comma::Ends => break,
                    _ => {}
                }
            }
        }
        String::from_utf8_lossy(&word).into_owned()
    }

    /// `Shader_ParseSensString`: the next word of the line.
    pub(super) fn word(&mut self) -> String {
        if self.at_close() {
            return String::new();
        }
        self.next(Within::TheLine, Comma::Ends)
    }

    /// `Shader_ParseString`: the next word of the line, in small letters.
    pub(super) fn key(&mut self) -> String {
        while matches!(self.text.peek(0), b' ' | b'\t') {
            self.text.skip(1);
        }
        self.word().to_ascii_lowercase()
    }

    /// `Shader_ParseVector` behind the setting's name: three numbers, with or without brackets, or
    /// a colour as `0xRRGGBB`. A number that is not there is `otherwise`, or the one before it when
    /// that is no number.
    pub(super) fn vector(&mut self, otherwise: f32) -> Vec3 {
        const HEX: u32 = 16;
        let mut word = self.key();
        let mut in_brackets = false;
        if let Some(rest) = word.strip_prefix('(') {
            in_brackets = true;
            word = if rest.is_empty() {
                self.key()
            } else {
                rest.to_owned()
            };
        }
        if let Some(digits) = word.strip_prefix("0x") {
            let color = u32::from_str_radix(digits, HEX).unwrap_or(0);
            let [_, red, green, blue] = color.to_be_bytes();
            let part = |byte: u8| f32::from(byte) / f32::from(crate::CHANNEL_MAX);
            return Vec3::new(part(red), part(green), part(blue));
        }
        let first = number(&word);
        let mut next = |before: f32| {
            let word = self.key();
            if word.is_empty() {
                return if otherwise.is_nan() {
                    before
                } else {
                    otherwise
                };
            }
            // `atof` reads as far as a `)` behind the number.
            if word.ends_with(')') {
                in_brackets = false;
            }
            number(&word)
        };
        let second = next(first);
        let third = next(second);
        if in_brackets {
            self.key();
        }
        Vec3::new(first, second, third)
    }

    /// Goes past a comma, when one is next.
    pub(super) fn skip_comma(&mut self) {
        while matches!(self.text.peek(0), b' ' | b'\t') {
            self.text.skip(1);
        }
        if self.text.peek(0) == b',' {
            self.text.skip(1);
        }
    }

    /// Goes to the end of the line.
    pub(super) fn skip_line(&mut self) {
        while !self.next(Within::TheLine, Comma::Ends).is_empty() {}
    }

    /// `Shader_ParseBody`: goes past the program that starts on the next line, if one does.
    pub(super) fn skip_program(&mut self) -> bool {
        let mut ahead = self.text;
        while matches!(ahead.peek(0), b' ' | b'\t' | b'\r') {
            ahead.skip(1);
        }
        if ahead.take() != b'\n' {
            return false;
        }
        while matches!(ahead.peek(0), b' ' | b'\t') {
            ahead.skip(1);
        }
        if ahead.take() != b'{' {
            return false;
        }
        let mut depth = 1_usize;
        while depth > 0 {
            match ahead.take() {
                0 => break,
                b'{' => depth = depth.saturating_add(1),
                b'}' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        self.text = ahead;
        true
    }

    /// `Shader_Skip`: goes past the material that starts here. `false` when the text ends in it.
    pub(super) fn skip_material(&mut self) -> bool {
        let mut next = || self.next(Within::TheText, Comma::Ends);
        if !next().starts_with('{') {
            next();
        }
        let mut depth = 1_usize;
        while depth > 0 {
            let word = next();
            if word.is_empty() {
                return false;
            }
            if word.starts_with('{') {
                depth = depth.saturating_add(1);
            } else if word.starts_with('}') {
                depth = depth.saturating_sub(1);
            }
        }
        true
    }
}

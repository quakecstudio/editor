// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/initlib.c, PR_StringToNative
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/progsint.h, STRING_SPECMASK, STRING_TEMP, STRING_STATIC

//! What a string value names, and comparing strings (FTEVM-5).

use super::FteRun;
use crate::ops::strcmp;

/// `STRING_SPECMASK`: the bits that say where a string is.
const STRING_SPECMASK: u32 = 0xC000_0000;

/// `STRING_TEMP`: "temp string, will be collected".
const STRING_TEMP: u32 = 0x8000_0000;

/// `STRING_STATIC`: "pointer to non-qcvm string".
const STRING_STATIC: u32 = 0xC000_0000;

/// Where the text of a string value is in FTE's virtual machine (FTEVM-5.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StringValue {
    /// At an address of the program's memory.
    Address,
    /// In a temporary string of the engine's.
    Temporary,
    /// In a string the engine keeps outside the program's memory.
    Static,
}

impl StringValue {
    /// Where the text of `value` is, by its top two bits.
    #[must_use]
    pub const fn of(value: i32) -> Self {
        match value.cast_unsigned() & STRING_SPECMASK {
            STRING_TEMP => Self::Temporary,
            STRING_STATIC => Self::Static,
            _ => Self::Address,
        }
    }

    /// The value of the string `number` of this kind.
    #[must_use]
    pub const fn value(self, number: u32) -> i32 {
        let kind = match self {
            Self::Address => 0,
            Self::Temporary => STRING_TEMP,
            Self::Static => STRING_STATIC,
        };
        (kind | (number & !STRING_SPECMASK)).cast_signed()
    }

    /// The number in `value` of the temporary or static string it names; `None` for an address.
    #[must_use]
    pub const fn number(value: i32) -> Option<u32> {
        match Self::of(value) {
            Self::Address => None,
            Self::Temporary | Self::Static => Some(value.cast_unsigned() & !STRING_SPECMASK),
        }
    }
}

impl FteRun<'_, '_> {
    /// The program's name for something, at `offset` of its strings, for a message. The program
    /// may have written over it.
    pub(super) fn name(&self, offset: i32) -> String {
        let text = self.machine.string(self.progs, offset).unwrap_or_default();
        String::from_utf8_lossy(&text).into_owned()
    }

    /// Whether the value names a string, as `PR_StringToNative` finds; it warns of one that does
    /// not (FTEVM-5.2).
    pub(super) fn is_string(&mut self, value: i32) -> bool {
        let (named, warning) = match StringValue::of(value) {
            StringValue::Address => {
                let address = value.cast_unsigned();
                (address < self.end_of(address), "invalid string offset")
            }
            StringValue::Temporary => (
                self.builtins.engine_string(value).is_some(),
                "invalid temp string",
            ),
            StringValue::Static => (
                self.builtins.engine_string(value).is_some(),
                "invalid static string",
            ),
        };
        if !named && !self.warned {
            self.warn(&format!("{warning} {value:x}\n"));
        }
        named
    }

    /// `PR_StringToNative`: the text of the string `value`, empty for one that is no string
    /// (FTEVM-5.2).
    pub(super) fn text(&mut self, value: i32) -> Vec<u8> {
        if !self.is_string(value) {
            return Vec::new();
        }
        match StringValue::of(value) {
            StringValue::Address => self.machine.text_at(&self.memory, value.cast_unsigned()),
            StringValue::Temporary | StringValue::Static => self
                .builtins
                .engine_string(value)
                .unwrap_or_default()
                .to_vec(),
        }
    }

    /// Whether the string `value` is empty, `!*PR_StringToNative (value)`.
    fn is_empty(&mut self, value: i32) -> bool {
        self.text(value).is_empty()
    }

    /// `OP_NOT_S` (FTEVM-8.6): whether `value` is no string or an empty one.
    pub(super) fn not_string(&mut self, value: i32) -> bool {
        value == 0 || self.is_empty(value)
    }

    /// `OP_EQ_S` and `OP_NE_S` (FTEVM-8.7): 0 for the same text, else what `strcmp` gives, or 1
    /// for a string beside none.
    pub(super) fn compare_strings(&mut self, a: i32, b: i32) -> i32 {
        if a == b {
            return 0;
        }
        if a == 0 {
            return i32::from(!self.is_empty(b));
        }
        if b == 0 {
            return i32::from(!self.is_empty(a));
        }
        self.strcmp(a, b)
    }

    /// `strcmp` of the texts of the strings `a` and `b`, b's read first (FTEVM-5.4).
    pub(super) fn strcmp(&mut self, a: i32, b: i32) -> i32 {
        let b = self.text(b);
        strcmp(&self.text(a), &b)
    }
}

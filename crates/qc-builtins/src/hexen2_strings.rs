// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/host_string.c, Host_LoadStrings, Host_GetString

//! Hexen II's `strings.txt` (H2-6): the lines `GetString` and `plaque_draw` index.

use crate::engine_state::EngineStrings;
use crate::error::RuntimeError;

/// The lines of a loaded `strings.txt`, `host_strings` cut at `host_string_index`, with the
/// engine string each was last given (H2-6).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostStrings {
    lines: Vec<Vec<u8>>,
    values: Vec<Option<i32>>,
}

/// Why `Host_LoadStrings` ended the server (H2-6.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StringsError {
    /// No line ends in the file's newline.
    NoLines,
}

impl core::fmt::Display for StringsError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NoLines => f.write_str("Host_LoadStrings: no string lines found"),
        }
    }
}

impl core::error::Error for StringsError {}

/// A builtin that indexes `strings.txt` (H2-6.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StringsUser {
    /// `plaque_draw` (79), whose 0 clears the plaque.
    PlaqueDraw,
    /// `GetString` (92), whose indices start at 1.
    GetString,
}

impl StringsUser {
    /// The least index the builtin takes: `idx < 0` fails `plaque_draw`, `idx < 1`
    /// `GetString`.
    const fn least(self) -> i32 {
        match self {
            Self::PlaqueDraw => 0,
            Self::GetString => 1,
        }
    }
}

impl HostStrings {
    /// The file's name, `Host_LoadStrings`' `"strings.txt"` (H2-6.1).
    pub const FILE: &'static str = "strings.txt";

    /// `argument`, the builtin's float argument truncated, as `user` checks it against
    /// `host_string_count` (H2-6.3): from the builtin's least index to the count, both
    /// included.
    ///
    /// # Errors
    ///
    /// [`RuntimeError::Hexen2StringIndex`] for an argument outside them.
    pub fn check(&self, user: StringsUser, argument: i32) -> Result<(), RuntimeError> {
        let within = usize::try_from(argument).is_ok_and(|n| n <= self.count());
        if argument >= user.least() && within {
            return Ok(());
        }
        Err(RuntimeError::Hexen2StringIndex {
            builtin: user,
            index: argument,
            count: self.count(),
        })
    }

    /// `GetString(argument)`'s engine string (H2-6.3): the argument checked, then line
    /// `argument - 1`, `PR_SetEngineString (Host_GetString (idx - 1))`, made once and the same
    /// value after.
    ///
    /// # Errors
    ///
    /// [`RuntimeError::Hexen2StringIndex`] for an argument outside 1 to the count.
    pub fn get_string(
        &mut self,
        argument: i32,
        strings: &mut EngineStrings,
    ) -> Result<i32, RuntimeError> {
        self.check(StringsUser::GetString, argument)?;
        let line = usize::try_from(argument).unwrap_or(0).saturating_sub(1);
        let (Some(text), Some(slot)) = (self.lines.get(line), self.values.get_mut(line)) else {
            return Err(RuntimeError::Hexen2StringIndex {
                builtin: StringsUser::GetString,
                index: argument,
                count: self.lines.len(),
            });
        };
        Ok(*slot.get_or_insert_with(|| strings.make(text.clone())))
    }

    /// Reads `strings.txt`'s bytes as `Host_LoadStrings` does (H2-6.2): the text ends at its
    /// first zero; the first `\r` or `\n` is the newline, and each newline ends a line; the
    /// other of the two, wherever it is, moves the next line's start on by one; a line is its
    /// bytes from its start to the next `\r`, `\n` or the end.
    ///
    /// # Errors
    ///
    /// [`StringsError::NoLines`] when the text has no newline.
    pub fn parse(bytes: &[u8]) -> Result<Self, StringsError> {
        let text = bytes.split(|&b| b == 0).next().unwrap_or_default();
        let is_break = |b: &u8| matches!(*b, b'\r' | b'\n');
        let newline = text
            .iter()
            .copied()
            .find(is_break)
            .ok_or(StringsError::NoLines)?;
        let mut lines = Vec::new();
        let mut start = 0_usize;
        for (i, &byte) in text.iter().enumerate() {
            if !is_break(&byte) {
                continue;
            }
            if byte == newline {
                let line = text.get(start..).unwrap_or_default();
                lines.push(line.split(is_break).next().unwrap_or_default().to_vec());
                start = i.saturating_add(1);
            } else {
                start = start.saturating_add(1);
            }
        }
        let values = vec![None; lines.len()];
        Ok(Self { lines, values })
    }

    /// `host_string_count`: the lines read, 0 before any file is (H2-6.2).
    #[must_use]
    pub fn count(&self) -> usize {
        self.lines.len()
    }

    /// The lines in order, `Host_GetString (0)` first (H2-6.2).
    pub fn lines(&self) -> impl Iterator<Item = &[u8]> {
        self.lines.iter().map(Vec::as_slice)
    }
}

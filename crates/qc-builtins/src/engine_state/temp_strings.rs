// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/initlib.c, PR_AllocTempStringLen, PR_AllocTempString, PR_RunGC, PR_QCGC_Sweep

//! FTEQW's temporary strings, which it frees when no word of the program names them (FTEVM-20).

use qc_vm::{Machine, StringValue};

/// The multiple of bytes a temporary string's size is (FTEVM-11.3).
const ALIGN: usize = 4;

/// What `PR_AllocTempStringLen` adds when there is no room, `prinst.maxtempstrings*2 + 1024`.
const ROOM_ADDED: usize = 1024;

/// The temporary strings of a program FTEQW runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct TempStrings {
    /// `prinst.tempstrings`: each string's bytes and the zeros after them, by its number. Its
    /// length is `prinst.maxtempstrings`.
    strings: Vec<Option<Vec<u8>>>,
    /// `prinst.nexttempstring`: where the search for a free number starts.
    next: usize,
    /// `prinst.livetemps`: how many numbers have a string.
    live: usize,
}

impl TempStrings {
    /// `PR_AllocTempString`: a new string with the text `text`, and its value (FTEVM-20.1).
    pub(super) fn add(&mut self, text: Vec<u8>) -> i32 {
        let size = text.len().saturating_add(1);
        self.add_sized(text, size)
    }

    /// `PR_AllocTempStringLen`: a new string of `size` bytes, `text` and then zeros.
    pub(super) fn add_sized(&mut self, mut text: Vec<u8>, size: usize) -> i32 {
        if self.live == self.strings.len() {
            let room = self
                .strings
                .len()
                .saturating_mul(2)
                .saturating_add(ROOM_ADDED);
            self.strings.resize(room, None);
        }
        let free = |strings: &[Option<Vec<u8>>]| strings.iter().position(Option::is_none);
        let after = self.strings.get(self.next..).and_then(free);
        let number = after
            .map(|n| n.saturating_add(self.next))
            .or_else(|| free(&self.strings))
            .unwrap_or(0);
        text.resize(size.next_multiple_of(ALIGN), 0);
        if let Some(slot) = self.strings.get_mut(number) {
            *slot = Some(text);
        }
        self.next = number;
        self.live = self.live.saturating_add(1);
        StringValue::Temporary.value(u32::try_from(number).unwrap_or(u32::MAX))
    }

    /// The bytes of the string `value` and the zeros after them.
    pub(super) fn buffer(&mut self, value: i32) -> Option<&mut Vec<u8>> {
        let number = usize::try_from(StringValue::number(value)?).ok()?;
        self.strings.get_mut(number)?.as_mut()
    }

    /// The text of the string `value`.
    pub(super) fn text(&self, value: i32) -> Option<&[u8]> {
        let number = usize::try_from(StringValue::number(value)?).ok()?;
        let bytes = self.strings.get(number)?.as_ref()?;
        bytes.split(|byte| *byte == 0).next()
    }

    /// `PR_RunGC`: frees the strings that no word of `machine`'s memory names, once at least half
    /// the numbers are used (FTEVM-20.2).
    pub(super) fn collect(&mut self, machine: &Machine) {
        let half = self.strings.len().midpoint(0);
        if self.live < half || self.next < half {
            return;
        }
        let mut marked = vec![false; self.strings.len()];
        machine.mark_temporaries(|number| {
            if let Some(mark) = usize::try_from(number).ok().and_then(|n| marked.get_mut(n)) {
                *mark = true;
            }
        });
        for (string, marked) in self.strings.iter_mut().zip(marked) {
            if !marked && string.take().is_some() {
                self.live = self.live.saturating_sub(1);
            }
        }
        if self.live >= half {
            self.strings
                .resize(self.strings.len().saturating_mul(2), None);
        }
    }
}

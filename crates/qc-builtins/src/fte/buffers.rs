// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_buf_create, PF_buf_del, PF_buf_copy, PF_buf_sort, PF_buf_implode, PF_bufstr_get, PF_bufstr_set, PF_bufstr_add_internal, PF_bufstr_free, PF_bufstr_find, domatch
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, wildcmp

//! FTE's string buffers: lists of texts, some of whose places are empty (FTEBI-6).

use qc_vm::convert::{float_to_int, int_to_float};

/// `BUFSTRBASE`: the first buffer's handle.
const FIRST_HANDLE: f32 = 1.0;
/// The last place a text may be put.
const LAST_PLACE: usize = 1024 * 1024;

/// A text that a buffer has at a place, or none.
type Entry = Option<Vec<u8>>;

/// `strbuflist`: the buffers, by number. A deleted one's number is given out again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Buffers(Vec<Option<Buffer>>);

/// One buffer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Buffer {
    entries: Vec<Entry>,
    /// Whether a saved game has it.
    kept: Kept,
}

/// Whether a saved game has a buffer, `BUFFLAG_SAVED`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kept {
    #[default]
    InSaves,
    ForNow,
}

/// Where `bufstr_add` puts a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// After the last.
    End,
    /// In the first empty place.
    FirstEmpty,
}

/// Which way `buf_sort` sorts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Ascending,
    Descending,
}

/// How `bufstr_find` compares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Match {
    Exact,
    Start,
    End,
    Within,
    Pattern,
}

impl Match {
    /// The one that a program's number asks for.
    #[must_use]
    pub const fn from_parm(number: i32) -> Self {
        match number {
            1 => Self::Exact,
            2 => Self::Start,
            3 => Self::End,
            4 => Self::Within,
            _ => Self::Pattern,
        }
    }

    /// `domatch`.
    fn finds(self, text: &[u8], wanted: &[u8]) -> bool {
        match self {
            Self::Exact => text == wanted,
            Self::Start => text.starts_with(wanted),
            Self::End => text.ends_with(wanted),
            Self::Within => {
                wanted.is_empty() || text.windows(wanted.len()).any(|part| part == wanted)
            }
            Self::Pattern => wildcmp(wanted, text),
        }
    }
}

/// The number that `handle` has less `first`, `None` when it is below that. C's conversion of a
/// number below 0 to a `size_t` gives one past every list on id's machine.
#[must_use]
pub fn number_of(handle: f32, first: f32) -> Option<usize> {
    let number = float_to_int(handle - first);
    let below = handle - first <= -1.0;
    usize::try_from(number).ok().filter(|_| !below)
}

impl Buffers {
    /// A new buffer, and its handle.
    pub fn create(&mut self, kept: Kept) -> f32 {
        let free = self.0.iter().position(Option::is_none);
        let number = free.unwrap_or(self.0.len());
        let buffer = Some(Buffer {
            entries: Vec::new(),
            kept,
        });
        match self.0.get_mut(number) {
            Some(slot) => *slot = buffer,
            None => self.0.push(buffer),
        }
        int_to_float(i32::try_from(number).unwrap_or(i32::MAX)) + FIRST_HANDLE
    }

    /// Takes the buffer `handle` away.
    pub fn delete(&mut self, handle: f32) {
        if let Some(slot) = number_of(handle, FIRST_HANDLE).and_then(|n| self.0.get_mut(n)) {
            *slot = None;
        }
    }

    /// The buffer `handle`, when there is one.
    #[must_use]
    pub fn get(&self, handle: f32) -> Option<&Buffer> {
        self.0.get(number_of(handle, FIRST_HANDLE)?)?.as_ref()
    }

    /// As [`Self::get`], to change.
    pub fn get_mut(&mut self, handle: f32) -> Option<&mut Buffer> {
        self.0.get_mut(number_of(handle, FIRST_HANDLE)?)?.as_mut()
    }

    /// The buffers a saved game has, each with its handle.
    pub fn saved(&self) -> impl Iterator<Item = (usize, &Buffer)> {
        (1..)
            .zip(&self.0)
            .filter_map(|(handle, buffer)| Some((handle, buffer.as_ref()?)))
            .filter(|(_, buffer)| buffer.kept == Kept::InSaves)
    }
}

impl Buffer {
    /// Its places, the empty ones too.
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// `buf_copy`: has what `other` has.
    pub fn copy(&mut self, other: &[Entry]) {
        self.entries = other.to_vec();
    }

    /// Takes the empty places out and sorts the rest by their first `length` bytes.
    pub fn sort(&mut self, length: usize, order: Order) {
        self.entries.retain(Option::is_some);
        let key = |entry: &Entry| {
            let text = entry.as_deref().unwrap_or_default();
            text.get(..length).unwrap_or(text).to_vec()
        };
        match order {
            Order::Ascending => self.entries.sort_by_key(key),
            Order::Descending => self
                .entries
                .sort_by_key(|entry| core::cmp::Reverse(key(entry))),
        }
    }

    /// Every text, with `glue` between them. No glue goes before the first that is not empty.
    #[must_use]
    pub fn join(&self, glue: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for text in self.entries.iter().flatten() {
            if !out.is_empty() {
                out.extend_from_slice(glue);
            }
            out.extend_from_slice(text);
        }
        out
    }

    /// Puts `text` at `place`; `None` when that is too far.
    pub fn set(&mut self, place: usize, text: Vec<u8>) -> Option<()> {
        if place > LAST_PLACE {
            return None;
        }
        if place >= self.entries.len() {
            self.entries.resize(place.saturating_add(1), None);
        }
        *self.entries.get_mut(place)? = Some(text);
        Some(())
    }

    /// Adds `text`, and says where.
    pub fn add(&mut self, text: Vec<u8>, place: Place) -> usize {
        let end = self.entries.len();
        let empty = match place {
            Place::End => None,
            Place::FirstEmpty => self.entries.iter().position(Option::is_none),
        };
        match empty.and_then(|at| Some((at, self.entries.get_mut(at)?))) {
            Some((at, entry)) => {
                *entry = Some(text);
                at
            }
            None => {
                self.entries.push(Some(text));
                end
            }
        }
    }

    /// Empties a place.
    pub fn free(&mut self, place: usize) {
        if let Some(entry) = self.entries.get_mut(place) {
            *entry = None;
        }
    }

    /// The first of the places from `from`, each `step` after the last, whose text matches.
    #[must_use]
    pub fn find(&self, wanted: &[u8], how: Match, from: usize, step: usize) -> Option<usize> {
        let mut places = self.entries.iter().enumerate().skip(from).step_by(step);
        let found =
            places.find(|(_, entry)| entry.as_deref().is_some_and(|text| how.finds(text, wanted)));
        found.map(|(place, _)| place)
    }
}

/// `wildcmp`: whether `text` matches `pattern`, in which `?` is any character and `*` any number of
/// them up to a slash.
#[must_use]
pub fn wildcmp(pattern: &[u8], text: &[u8]) -> bool {
    let (mut wild, mut rest) = (pattern, text);
    while let [byte, after @ ..] = rest {
        match wild {
            [b'*', next @ ..] => {
                if matches!(byte, b'/' | b'\\') {
                    wild = next;
                } else if wildcmp(next, rest) {
                    return true;
                } else {
                    rest = after;
                }
            }
            [character, next @ ..]
                if character.eq_ignore_ascii_case(byte) || *character == b'?' =>
            {
                wild = next;
                rest = after;
            }
            _ => return false,
        }
    }
    wild.iter().all(|byte| *byte == b'*')
}

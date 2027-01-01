// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_buf_create, PF_buf_del, PF_buf_copy, PF_buf_sort, PF_buf_implode, PF_bufstr_get, PF_bufstr_set, PF_bufstr_add_internal, PF_bufstr_free, PF_bufstr_find, domatch

//! FTE's string buffers: lists of texts, some of whose places are empty (FTEBI-6).

use qc_vm::convert::{float_to_int, int_to_float};

use crate::engine_state::wildcmp;

/// `BUFSTRBASE`: the first buffer's handle.
const FIRST_HANDLE: f32 = 1.0;
/// The last place a text may be put.
const LAST_PLACE: usize = 1024 * 1024;

/// A text that a buffer has at a place, or none.
type Entry = Option<Vec<u8>>;

/// `strbuflist`: the buffers, by number. A deleted one's number is given out again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Buffers(Vec<Option<Buffer>>);

/// One buffer: its places, the empty ones too.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Buffer(Vec<Entry>);

/// Where `bufstr_add` puts a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// After the last.
    End,
    /// In the first empty place.
    FirstEmpty,
}

/// Which way `buf_sort` sorts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Order {
    Ascending,
    Descending,
}

/// How `bufstr_find` compares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Match {
    Exact,
    Start,
    End,
    Within,
    Pattern,
}

impl Match {
    /// The one that a program's number asks for.
    #[must_use]
    pub(crate) const fn from_parm(number: i32) -> Self {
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
pub(crate) fn number_of(handle: f32, first: f32) -> Option<usize> {
    let number = float_to_int(handle - first);
    let below = handle - first <= -1.0;
    usize::try_from(number).ok().filter(|_| !below)
}

impl Buffers {
    /// A new buffer, and its handle.
    pub(crate) fn create(&mut self) -> f32 {
        let free = self.0.iter().position(Option::is_none);
        let number = free.unwrap_or(self.0.len());
        let buffer = Some(Buffer::default());
        match self.0.get_mut(number) {
            Some(slot) => *slot = buffer,
            None => self.0.push(buffer),
        }
        int_to_float(i32::try_from(number).unwrap_or(i32::MAX)) + FIRST_HANDLE
    }

    /// Takes the buffer `handle` away.
    pub(crate) fn delete(&mut self, handle: f32) {
        if let Some(slot) = number_of(handle, FIRST_HANDLE).and_then(|n| self.0.get_mut(n)) {
            *slot = None;
        }
    }

    /// The buffer `handle`, when there is one.
    #[must_use]
    pub(crate) fn get(&self, handle: f32) -> Option<&Buffer> {
        self.0.get(number_of(handle, FIRST_HANDLE)?)?.as_ref()
    }

    /// As [`Self::get`], to change.
    pub(crate) fn get_mut(&mut self, handle: f32) -> Option<&mut Buffer> {
        self.0.get_mut(number_of(handle, FIRST_HANDLE)?)?.as_mut()
    }
}

impl Buffer {
    /// Its places, the empty ones too.
    #[must_use]
    pub(crate) fn entries(&self) -> &[Entry] {
        &self.0
    }

    /// `buf_copy`: has what `other` has.
    pub(crate) fn copy(&mut self, other: &[Entry]) {
        self.0 = other.to_vec();
    }

    /// Takes the empty places out and sorts the rest by their first `length` bytes.
    pub(crate) fn sort(&mut self, length: usize, order: Order) {
        self.0.retain(Option::is_some);
        let key = |entry: &Entry| {
            let text = entry.as_deref().unwrap_or_default();
            text.get(..length).unwrap_or(text).to_vec()
        };
        match order {
            Order::Ascending => self.0.sort_by_key(key),
            Order::Descending => self.0.sort_by_key(|entry| core::cmp::Reverse(key(entry))),
        }
    }

    /// Every text, with `glue` between them. No glue goes before the first that is not empty.
    #[must_use]
    pub(crate) fn join(&self, glue: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for text in self.0.iter().flatten() {
            if !out.is_empty() {
                out.extend_from_slice(glue);
            }
            out.extend_from_slice(text);
        }
        out
    }

    /// Puts `text` at `place`; `None` when that is too far.
    pub(crate) fn set(&mut self, place: usize, text: Vec<u8>) -> Option<()> {
        if place > LAST_PLACE {
            return None;
        }
        if place >= self.0.len() {
            self.0.resize(place.saturating_add(1), None);
        }
        *self.0.get_mut(place)? = Some(text);
        Some(())
    }

    /// Adds `text`, and says where.
    pub(crate) fn add(&mut self, text: Vec<u8>, place: Place) -> usize {
        let end = self.0.len();
        let empty = match place {
            Place::End => None,
            Place::FirstEmpty => self.0.iter().position(Option::is_none),
        };
        match empty.and_then(|at| Some((at, self.0.get_mut(at)?))) {
            Some((at, entry)) => {
                *entry = Some(text);
                at
            }
            None => {
                self.0.push(Some(text));
                end
            }
        }
    }

    /// Empties a place.
    pub(crate) fn free(&mut self, place: usize) {
        if let Some(entry) = self.0.get_mut(place) {
            *entry = None;
        }
    }

    /// The first of the places from `from`, each `step` after the last, whose text matches.
    #[must_use]
    pub(crate) fn find(
        &self,
        wanted: &[u8],
        how: Match,
        from: usize,
        step: usize,
    ) -> Option<usize> {
        let mut places = self.0.iter().enumerate().skip(from).step_by(step);
        let found =
            places.find(|(_, entry)| entry.as_deref().is_some_and(|text| how.finds(text, wanted)));
        found.map(|(place, _)| place)
    }
}

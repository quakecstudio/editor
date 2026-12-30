// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_exec.c, PR_SetWatchPoint, LocateDebugTerm, PR_ExecuteCode, PR_ExecuteCode16, PR_ExecuteCode32

//! The one word of the program's memory that a program asks to be told of (FTEVM-22).

use qc_types::Slot;

use super::FteRun;
use crate::machine::Machine;

/// What a watched word is, which says how a change of it is printed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchType {
    /// A float.
    Float,
    /// A string.
    String,
    /// Anything else, as a whole number.
    Integer,
}

/// Who changed a watched word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WatchedBy {
    /// The function of this name.
    Function(String),
    /// The engine, between two runs.
    Engine,
}

/// A change of the watched word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WatchChange {
    /// What the program calls the word.
    pub name: Vec<u8>,
    /// What the word is.
    pub is: WatchType,
    /// What it was.
    pub from: Slot,
    /// What it is now.
    pub to: Slot,
    /// Who changed it.
    pub by: WatchedBy,
}

/// The word the program watches: `prinst.watch_ptr` and its companions.
#[derive(Clone, Debug)]
pub(crate) struct Watch {
    name: Vec<u8>,
    is: WatchType,
    address: u32,
    /// The word when it was last looked at, `watch_old`.
    last: Slot,
}

/// How many bytes a watched word is.
const WORD: usize = 4;

impl Machine {
    /// `PR_SetWatchPoint`: watches the word at `address` in place of the one watched before
    /// (FTEVM-22.1). Gives whether there is such a word.
    pub fn watch(&mut self, name: Vec<u8>, is: WatchType, address: u32) -> bool {
        let Some(last) = self.word_at(address) else {
            return false;
        };
        let Some(fte) = self.fte.as_deref_mut() else {
            return false;
        };
        fte.watch = Some(Watch {
            name,
            is,
            address,
            last,
        });
        true
    }

    /// The word at `address` of the program's memory.
    fn word_at(&self, address: u32) -> Option<Slot> {
        let bytes = self.read_memory(address, WORD)?;
        bytes.first_chunk().copied().map(Slot::from_le_bytes)
    }

    /// The change of the watched word since it was last looked at, by `by`.
    fn watched_change(&mut self, by: WatchedBy) -> Option<WatchChange> {
        let address = self.fte.as_deref()?.watch.as_ref()?.address;
        let to = self.word_at(address)?;
        let watch = self.fte.as_deref_mut()?.watch.as_mut()?;
        if to == watch.last {
            return None;
        }
        Some(WatchChange {
            name: watch.name.clone(),
            is: watch.is,
            from: core::mem::replace(&mut watch.last, to),
            to,
            by,
        })
    }
}

impl FteRun<'_, '_> {
    /// Whether the program watches a word.
    pub(super) fn is_watching(&self) -> bool {
        let fte = self.machine.fte.as_deref();
        fte.is_some_and(|fte| fte.watch.is_some())
    }

    /// Says that the watched word has changed, when it has (FTEVM-22.2).
    #[cold]
    pub(super) fn check_watch(&mut self, by: WatchedBy) {
        if let Some(change) = self.machine.watched_change(by) {
            self.builtins.watched(self.machine, self.progs, &change);
        }
    }
}

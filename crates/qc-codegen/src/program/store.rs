// SPDX-License-Identifier: GPL-3.0-or-later

//! The definitions, the global words and the string table a program is compiled into, kept
//! with an index of the definitions by what they hold, so that a literal's search for the
//! definition it shares (QC-20.2, QC-20.3, FTEF-3.6) reads the few that could match instead of
//! every definition. Every change to the three goes through [`Store`], which keeps the index.

use std::collections::{BTreeSet, HashMap};

use qc_sema::{SimpleType, Type};

use super::{Def, ValueType};
use crate::Internal;

/// What a definition holds, as a literal's search looks it up.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Held {
    /// A definition of any type but a string: the first word at its offset.
    Word(u32),
    /// A string definition: the text at the string table offset its first word holds.
    Text(Vec<u8>),
}

/// The definitions, global words and string table, with the index of [`Held`].
#[derive(Debug, Default)]
pub(crate) struct Store {
    /// The definition list, in the order the compiler made them (QC-12.2, QC-25.3).
    defs: Vec<Def>,
    /// The global area, a word per global offset: its length is `numpr_globals`.
    globals: Vec<u32>,
    /// The string table, without the padding [`crate::write`] adds.
    strings: Vec<u8>,
    /// What each definition holds, by its place; `None` for a string definition whose text
    /// runs to the end of the table, which an appended string may change.
    held: Vec<Option<Held>>,
    /// The places of the definitions that hold each value, in order.
    holding: HashMap<Held, BTreeSet<usize>>,
    /// The places of the definitions at each offset.
    at: HashMap<u32, Vec<usize>>,
    /// The places of the string definitions whose text runs to the end of the table.
    open_texts: BTreeSet<usize>,
}

impl Store {
    /// A store of no definition, `reserved` words of 0, and the empty string at offset 0.
    pub(crate) fn new(reserved: usize) -> Self {
        Self {
            globals: vec![0; reserved],
            strings: vec![0],
            ..Self::default()
        }
    }

    /// Every definition, in the order made.
    pub(crate) fn defs(&self) -> &[Def] {
        &self.defs
    }

    /// The definition at `place`.
    pub(crate) fn def(&self, place: usize) -> Option<&Def> {
        self.defs.get(place)
    }

    /// The global area, a word per offset.
    pub(crate) fn globals(&self) -> &[u32] {
        &self.globals
    }

    /// The word at global offset `ofs`, 0 past the end of the area.
    pub(crate) fn word(&self, ofs: u32) -> u32 {
        usize::try_from(ofs)
            .ok()
            .and_then(|i| self.globals.get(i))
            .copied()
            .unwrap_or(0)
    }

    /// The NUL-terminated string at string table offset `ofs`, `G_STRING`; `None` when `ofs` is
    /// outside the table.
    pub(crate) fn string_at(&self, ofs: u32) -> Option<&[u8]> {
        let start = usize::try_from(ofs).ok()?;
        let rest = self.strings.get(start..)?;
        let end = rest.iter().position(|&b| b == 0).unwrap_or(rest.len());
        rest.get(..end)
    }

    /// Adds `def` and returns its place.
    pub(crate) fn push(&mut self, def: Def) -> usize {
        let place = self.defs.len();
        self.at.entry(def.ofs).or_default().push(place);
        self.defs.push(def);
        self.held.push(None);
        self.index(place);
        place
    }

    /// Changes the definition at `place` with `change`, and what it returns.
    pub(crate) fn update<R>(
        &mut self,
        place: usize,
        change: impl FnOnce(&mut Def) -> R,
    ) -> Option<R> {
        let def = self.defs.get_mut(place)?;
        let ofs = def.ofs;
        let changed = change(def);
        let moved = def.ofs;
        if moved != ofs {
            self.unplace(place, ofs);
            self.at.entry(moved).or_default().push(place);
        }
        self.index(place);
        Some(changed)
    }

    /// Grows the global area to `len` words, the new ones 0. A definition past the end read 0
    /// there already, so nothing it holds changes.
    pub(crate) fn grow_globals(&mut self, len: usize) {
        if self.globals.len() < len {
            self.globals.resize(len, 0);
        }
    }

    /// Writes `words` from global offset `ofs`, which must be in the area.
    pub(crate) fn set_words(&mut self, ofs: u32, words: &[u32]) -> Result<(), Internal> {
        let start = usize::try_from(ofs).map_err(|_| Internal::TooLarge)?;
        let end = start.checked_add(words.len()).ok_or(Internal::TooLarge)?;
        let slots = self.globals.get_mut(start..end).ok_or(Internal::TooLarge)?;
        slots.copy_from_slice(words);
        for at in (0_u32..).zip(words).map(|(i, _)| ofs.saturating_add(i)) {
            for place in self.at.get(&at).cloned().unwrap_or_default() {
                self.index(place);
            }
        }
        Ok(())
    }

    /// `CopyString`: appends `text` and a NUL to the string table, never shared (QC-25.4), and
    /// returns its offset.
    pub(crate) fn copy_string(&mut self, text: &[u8]) -> Result<i32, Internal> {
        let ofs = i32::try_from(self.strings.len()).map_err(|_| Internal::TooLarge)?;
        self.strings.extend_from_slice(text);
        self.strings.push(0);
        for place in std::mem::take(&mut self.open_texts) {
            self.index(place);
        }
        Ok(ofs)
    }

    /// Replaces the global area and the string table with a merged progs's (FTEF-14.95).
    pub(crate) fn replace(&mut self, globals: Vec<u32>, strings: Vec<u8>) {
        self.globals = globals;
        self.strings = strings;
        for place in 0..self.defs.len() {
            self.index(place);
        }
    }

    /// The definitions, taken for the writer, which then writes their records' names to the
    /// string table; nothing is indexed after.
    pub(crate) fn take_defs(&mut self) -> Vec<Def> {
        self.held.clear();
        self.holding.clear();
        self.at.clear();
        self.open_texts.clear();
        std::mem::take(&mut self.defs)
    }

    /// The global words and the string table, for the writer.
    pub(crate) fn into_words_and_strings(self) -> (Vec<u32>, Vec<u8>) {
        (self.globals, self.strings)
    }

    /// The first definition, in the order made, that holds one of `held` and of which `wanted`
    /// holds. `wanted` must hold only of a definition that holds one of `held`: the search
    /// then finds what a search of every definition finds.
    pub(super) fn first_holding(
        &self,
        held: &[Held],
        wanted: impl Fn(&Def) -> bool,
    ) -> Option<usize> {
        let wanted = |place: &usize| self.defs.get(*place).is_some_and(&wanted);
        held.iter()
            .filter_map(|value| self.holding.get(value)?.iter().copied().find(wanted))
            // A string definition whose text runs to the end of the table has no index entry.
            .chain(self.open_texts.iter().copied().find(wanted))
            .min()
    }

    /// Records what the definition at `place` holds now.
    fn index(&mut self, place: usize) {
        let Some(def) = self.defs.get(place) else {
            return;
        };
        let word = self.word(def.ofs);
        let held = if def.ty == ValueType::Of(Type::Simple(SimpleType::String)) {
            self.text_at(word).map(Held::Text)
        } else {
            Some(Held::Word(word))
        };
        if held.is_none() {
            self.open_texts.insert(place);
        } else {
            self.open_texts.remove(&place);
        }
        let Some(slot) = self.held.get_mut(place) else {
            return;
        };
        if *slot == held {
            return;
        }
        if let Some(old) = slot.take()
            && let Some(places) = self.holding.get_mut(&old)
        {
            places.remove(&place);
        }
        if let Some(new) = &held {
            self.holding.entry(new.clone()).or_default().insert(place);
        }
        *slot = held;
    }

    /// The text at string table offset `ofs` when a NUL ends it, which no appended string can
    /// change; `None` for one that runs to the end of the table or starts past it.
    fn text_at(&self, ofs: u32) -> Option<Vec<u8>> {
        let start = usize::try_from(ofs).ok()?;
        let rest = self.strings.get(start..)?;
        let end = rest.iter().position(|&b| b == 0)?;
        rest.get(..end).map(<[u8]>::to_vec)
    }

    /// Forgets that the definition at `place` is at offset `ofs`.
    fn unplace(&mut self, place: usize, ofs: u32) {
        if let Some(places) = self.at.get_mut(&ofs) {
            places.retain(|&p| p != place);
        }
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed unwrap is a failed test"
    )]

    use qc_sema::{SimpleType, Type};

    use super::{Held, Store};
    use crate::program::{Def, ValueType};

    /// A definition of `simple` at `ofs`, initialised.
    fn def(simple: SimpleType, ofs: u32) -> Def {
        Def {
            name: "IMMEDIATE".to_owned(),
            ty: ValueType::Of(Type::Simple(simple)),
            ofs,
            scope: None,
            initialized: true,
            constant: true,
            count: None,
            id: None,
        }
    }

    /// The first definition holding `held`, of any kind.
    fn first(store: &Store, held: Held) -> Option<usize> {
        store.first_holding(&[held], |_| true)
    }

    #[test]
    fn a_definition_is_found_by_the_word_written_after_it_is_made() {
        let mut store = Store::new(4);
        let place = store.push(def(SimpleType::Float, 2));
        assert_eq!(first(&store, Held::Word(0)), Some(place));
        store.set_words(2, &[7]).unwrap();
        assert_eq!(first(&store, Held::Word(0)), None);
        assert_eq!(first(&store, Held::Word(7)), Some(place));
    }

    #[test]
    fn the_first_of_several_holding_a_word_is_found_whatever_was_written_last() {
        let mut store = Store::new(4);
        let early = store.push(def(SimpleType::Float, 1));
        let late = store.push(def(SimpleType::Float, 2));
        store.set_words(2, &[5]).unwrap();
        store.set_words(1, &[5]).unwrap();
        assert_eq!(first(&store, Held::Word(5)), Some(early));
        assert_eq!(
            store.first_holding(&[Held::Word(5)], |d| d.ofs == 2),
            Some(late)
        );
    }

    #[test]
    fn a_moved_definition_holds_the_word_at_its_new_offset() {
        let mut store = Store::new(4);
        store.set_words(3, &[9]).unwrap();
        let place = store.push(def(SimpleType::Float, 1));
        store.update(place, |d| d.ofs = 3);
        assert_eq!(first(&store, Held::Word(9)), Some(place));
        store.set_words(1, &[4]).unwrap();
        assert_eq!(
            first(&store, Held::Word(4)),
            None,
            "its old offset is no longer its"
        );
        store.set_words(3, &[6]).unwrap();
        assert_eq!(first(&store, Held::Word(6)), Some(place));
    }

    #[test]
    fn a_string_definition_is_found_by_its_text_at_any_offset() {
        let mut store = Store::new(4);
        let a = store.copy_string(b"hi").unwrap();
        let b = store.copy_string(b"hi").unwrap();
        let first_def = store.push(def(SimpleType::String, 1));
        let second_def = store.push(def(SimpleType::String, 2));
        store.set_words(2, &[u32::try_from(b).unwrap()]).unwrap();
        assert_eq!(first(&store, Held::Text(b"hi".to_vec())), Some(second_def));
        store.set_words(1, &[u32::try_from(a).unwrap()]).unwrap();
        assert_eq!(first(&store, Held::Text(b"hi".to_vec())), Some(first_def));
    }

    #[test]
    fn a_string_running_past_the_table_is_found_once_its_text_is_appended() {
        let mut store = Store::new(4);
        let end = u32::try_from(store.strings.len()).unwrap();
        let place = store.push(def(SimpleType::String, 1));
        store.set_words(1, &[end]).unwrap();
        assert_eq!(
            store.first_holding(&[Held::Text(Vec::new())], |_| false),
            None
        );
        store.copy_string(b"later").unwrap();
        assert_eq!(first(&store, Held::Text(b"later".to_vec())), Some(place));
    }

    #[test]
    fn replaced_words_and_strings_are_held_from_then_on() {
        let mut store = Store::new(4);
        let place = store.push(def(SimpleType::Float, 1));
        store.replace(vec![0, 8, 0, 0], vec![0]);
        assert_eq!(first(&store, Held::Word(8)), Some(place));
    }
}

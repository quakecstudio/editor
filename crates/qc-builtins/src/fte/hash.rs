// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_hash_createtab, PF_hash_findtab, PF_hash_add, PF_hash_get, PF_hash_getkey, PF_hash_delete, PF_hash_destroytab
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/hash.c, Hash_Key, Hash_GetIdx, Hash_Get, Hash_GetNext, Hash_Add, Hash_RemoveData

//! FTE's hash tables: values by name (FTEBI-7).

use qc_types::Slot;
use qc_vm::convert::int_to_float;

use super::buffers::number_of;

/// How many lists the table that outlives a map has.
const LASTING_LISTS: usize = 256;
/// The fewest lists a program may ask for, and what it has when it asks for fewer.
const LEAST_LISTS: usize = 4;
const USUAL_LISTS: usize = 64;
/// The most lists a table of ours has. They only decide the order of `hash_getkey`.
const MOST_LISTS: usize = 1 << 20;

/// `etype_t`, the type of a value, by the number a program gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ValueType(i32);

impl ValueType {
    /// `ev_string`.
    pub(crate) const STRING: Self = Self(1);
    /// `ev_vector`.
    pub(crate) const VECTOR: Self = Self(3);

    /// The type with this number; `None` for 0, with which a program leaves it to the table.
    #[must_use]
    pub(crate) const fn from_parm(number: i32) -> Option<Self> {
        match number {
            0 => None,
            number => Some(Self(number)),
        }
    }
}

/// A value of a table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Value {
    Text(Vec<u8>),
    /// The three slots of anything else.
    Slots([Slot; 3]),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    name: Vec<u8>,
    of: ValueType,
    value: Value,
}

/// One table: its entries by `Hash_Key` of their names, the newest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Table {
    lists: Vec<Vec<Entry>>,
    usual: ValueType,
}

/// `pf_hashtab` and `pf_peristanthashtab`: the tables by handle, 0 the one that outlives a map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Tables {
    lasting: Table,
    tables: Vec<Option<Table>>,
}

impl Default for Tables {
    fn default() -> Self {
        Self {
            lasting: Table::new(LASTING_LISTS, ValueType::STRING),
            tables: Vec::new(),
        }
    }
}

impl Tables {
    /// A new table with room for about `size` names, and its handle.
    pub(crate) fn create(&mut self, size: i32, usual: ValueType) -> f32 {
        let lists = match usize::try_from(size) {
            Ok(size) if size >= LEAST_LISTS => size.min(MOST_LISTS),
            _ => USUAL_LISTS,
        };
        let table = Some(Table::new(lists, usual));
        let free = self.tables.iter().position(Option::is_none);
        let number = free.unwrap_or(self.tables.len());
        match self.tables.get_mut(number) {
            Some(slot) => *slot = table,
            None => self.tables.push(table),
        }
        int_to_float(i32::try_from(number).unwrap_or(i32::MAX)) + 1.0
    }

    /// The table `handle`.
    pub(crate) fn get_mut(&mut self, handle: f32) -> Option<&mut Table> {
        match number_of(handle, 0.0)?.checked_sub(1) {
            None => Some(&mut self.lasting),
            Some(number) => self.tables.get_mut(number)?.as_mut(),
        }
    }

    /// Takes the table `handle` away. The lasting one stays.
    pub(crate) fn destroy(&mut self, handle: f32) {
        let number = number_of(handle, 1.0);
        if let Some(slot) = number.and_then(|number| self.tables.get_mut(number)) {
            *slot = None;
        }
    }

    /// The program has ended: only the lasting table stays.
    pub(crate) fn end_program(&mut self) {
        self.tables.clear();
    }
}

impl Table {
    fn new(lists: usize, usual: ValueType) -> Self {
        Self {
            lists: vec![Vec::new(); lists],
            usual,
        }
    }

    /// The type of a value that comes with none.
    #[must_use]
    pub(crate) const fn usual(&self) -> ValueType {
        self.usual
    }

    /// `Hash_Key`, which adds each `char` with its sign.
    fn list(&mut self, name: &[u8]) -> Option<&mut Vec<Entry>> {
        /// How the key so far goes into the next one.
        const TIMES_EIGHT: u32 = 3;
        const TOP_BITS: u32 = 28;
        let key = name.iter().fold(0_u32, |key, byte| {
            let byte = i32::from(i8::from_ne_bytes([*byte])).cast_unsigned();
            key.wrapping_add(key.wrapping_shl(TIMES_EIGHT))
                .wrapping_add(key.wrapping_shr(TOP_BITS))
                .wrapping_add(byte)
        });
        let count = u32::try_from(self.lists.len()).ok()?;
        self.lists
            .get_mut(usize::try_from(key.checked_rem(count)?).ok()?)
    }

    /// The name of entry `number`, counting along the lists.
    #[must_use]
    pub(crate) fn name(&self, number: usize) -> Option<&[u8]> {
        let mut entries = self.lists.iter().flatten();
        entries.nth(number).map(|entry| entry.name.as_slice())
    }

    /// The value `skip` places after the newest of `name`, of the values of a type when one is
    /// asked for.
    pub(crate) fn get(
        &mut self,
        name: &[u8],
        of: Option<ValueType>,
        skip: usize,
    ) -> Option<&Value> {
        self.list(name)?
            .iter()
            .filter(|entry| entry.name == name && of.is_none_or(|of| of == entry.of))
            .nth(skip)
            .map(|entry| &entry.value)
    }

    /// Takes the newest value of `name` out.
    pub(crate) fn delete(&mut self, name: &[u8]) -> Option<Value> {
        let list = self.list(name)?;
        let at = list.iter().position(|entry| entry.name == name)?;
        Some(list.remove(at).value)
    }

    /// Adds a value.
    pub(crate) fn add(&mut self, name: Vec<u8>, of: ValueType, value: Value) {
        if let Some(list) = self.list(&name) {
            list.insert(0, Entry { name, of, value });
        }
    }
}

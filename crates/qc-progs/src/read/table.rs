// SPDX-License-Identifier: GPL-3.0-or-later

//! A table of the file, read a record at a time.

use core::marker::PhantomData;

use crate::records::{Format, Record};

/// A zero-copy view of one table: its records decode from the file's bytes on access.
#[derive(Debug)]
pub struct Table<'a, T> {
    bytes: &'a [u8],
    len: usize,
    format: Format,
    record: PhantomData<fn() -> T>,
}

impl<T> Clone for Table<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Table<'_, T> {}

impl<'a, T: Record> Table<'a, T> {
    pub(super) fn new(bytes: &'a [u8], len: usize, format: Format) -> Self {
        Self {
            bytes,
            len,
            format,
            record: PhantomData,
        }
    }

    /// Number of records.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Whether the table has no records.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Record `index`, or `None` past the end.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<T> {
        let size = T::size(self.format);
        let start = index.checked_mul(size)?;
        let chunk = self.bytes.get(start..start.checked_add(size)?)?;
        T::decode(chunk, self.format)
    }

    /// The table's bytes as stored.
    #[must_use]
    pub const fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Every record, in table order.
    #[must_use]
    pub fn iter(&self) -> TableIter<'a, T> {
        TableIter {
            table: *self,
            next: 0,
        }
    }
}

impl<'a, T: Record> IntoIterator for Table<'a, T> {
    type Item = T;
    type IntoIter = TableIter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Iterator over a [`Table`]'s records.
#[derive(Clone, Debug)]
pub struct TableIter<'a, T> {
    table: Table<'a, T>,
    next: usize,
}

impl<T: Record> Iterator for TableIter<'_, T> {
    type Item = T;

    fn next(&mut self) -> Option<T> {
        let record = self.table.get(self.next)?;
        self.next = self.next.saturating_add(1);
        Some(record)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let left = self.table.len.saturating_sub(self.next);
        (left, Some(left))
    }
}

impl<T: Record> ExactSizeIterator for TableIter<'_, T> {}

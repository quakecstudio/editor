// SPDX-License-Identifier: GPL-3.0-or-later

//! Finding a variable by its name.

use super::SysVar;

/// How many buckets a [`NameIndex`] has, a power of two more than three times the most variables.
const BUCKETS: usize = 512;

/// Where each variable of a table is, by its name: the simulation finds fields by name many times for
/// each entity in each frame.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct NameIndex([Option<u8>; BUCKETS]);

impl NameIndex {
    /// The index of `table`.
    #[expect(
        clippy::indexing_slicing,
        clippy::cast_possible_truncation,
        clippy::as_conversions,
        clippy::arithmetic_side_effects,
        reason = "const evaluation only: a table of over 255 variables fails the build, never a run"
    )]
    pub(super) const fn of(table: &[SysVar]) -> Self {
        assert!(table.len() <= u8::MAX as usize, "too many variables");
        let mut buckets = [None; BUCKETS];
        let mut at = 0;
        while at < table.len() {
            let mut bucket = Self::bucket(table[at].name);
            while buckets[bucket].is_some() {
                bucket = Self::after(bucket);
            }
            buckets[bucket] = Some(at as u8);
            at += 1;
        }
        Self(buckets)
    }

    /// The bucket that `name` is in, or before: its FNV-1a hash.
    const fn bucket(name: &str) -> usize {
        const BASIS: u32 = 0x811c_9dc5;
        const PRIME: u32 = 0x0100_0193;
        let mut hash = BASIS;
        let mut rest = name.as_bytes();
        while let [byte, tail @ ..] = rest {
            hash = (hash ^ widened(*byte)).wrapping_mul(PRIME);
            rest = tail;
        }
        let [low, high, ..] = hash.to_le_bytes();
        Self::wrapped(usize::from_le_bytes([low, high, 0, 0, 0, 0, 0, 0]))
    }

    /// The bucket after `bucket`, the first after the last.
    const fn after(bucket: usize) -> usize {
        Self::wrapped(bucket.wrapping_add(1))
    }

    const fn wrapped(bucket: usize) -> usize {
        bucket & BUCKETS.wrapping_sub(1)
    }

    /// The variable of `table`, which this is the index of, named `name`.
    pub(super) fn find(&self, table: &'static [SysVar], name: &str) -> Option<&'static SysVar> {
        let mut bucket = Self::bucket(name);
        loop {
            let at = self.0.get(bucket).copied().flatten()?;
            let var = table.get(usize::from(at))?;
            if var.name == name {
                return Some(var);
            }
            bucket = Self::after(bucket);
        }
    }
}

/// `byte` as wide as a hash, in const evaluation.
const fn widened(byte: u8) -> u32 {
    u32::from_le_bytes([byte, 0, 0, 0])
}

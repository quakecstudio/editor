// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/initlib.c, PR_memalloc, PR_memfree, PR_memrealloc

//! The memory a program allocates (FTEVM-25).

use std::collections::BTreeMap;

use qc_edict::{FTE_ADDED, FTE_HEAP};

/// `sizeof(qcmemusedblock_t)`, the bytes before each block that FTE keeps its size in.
pub(super) const BLOCK_HEADER: u32 = 8;

/// The multiple a block's size is rounded up to, `(size+sizeof(qcmemusedblock_t) + 63) & ~63`.
const BLOCK_ALIGN: u32 = 64;

/// The bytes that memory has after its last block, which `PRAddressableExtend` adds. With them a
/// pointer reaches the last bytes of a block, for a pointer may not reach the end of memory.
const SPARE: u32 = 4;

/// The most bytes of heap, up to the first address of the programs that are added (FTEVM-24.2).
const HEAP_MOST: u32 = FTE_ADDED - FTE_HEAP;

/// Why a block could not be freed or resized (FTEVM-25.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeapError {
    /// The 8 bytes before the address are not in memory.
    OutOfRange,
    /// No block in use starts at the address.
    NotABlock,
}

/// The blocks a program allocated, FTE's `mfreelist` and the blocks between.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Heap {
    pub(super) bytes: Vec<u8>,
    /// The size of each free block by where it starts, its header included.
    free: BTreeMap<u32, u32>,
    /// The size of each block in use, the same way.
    used: BTreeMap<u32, u32>,
}

impl Heap {
    /// The bytes the heap has, free ones included.
    pub(super) fn len(&self) -> u32 {
        u32::try_from(self.bytes.len()).unwrap_or(HEAP_MOST)
    }

    /// `PR_memalloc`: `size` bytes of 0 from the first free block that is long enough, else from
    /// the end (FTEVM-25.1). `None` when memory is full.
    pub(crate) fn alloc(&mut self, size: u32) -> Option<u32> {
        let size = size
            .checked_add(BLOCK_HEADER)?
            .checked_next_multiple_of(BLOCK_ALIGN)?;
        let fits = self.free.iter().find(|(_, free)| **free >= size);
        let start = if let Some((&start, &free)) = fits {
            self.free.remove(&start);
            let rest = free.saturating_sub(size);
            if rest > 0 {
                self.free.insert(start.saturating_add(size), rest);
            }
            start
        } else {
            let start = self.len().saturating_sub(SPARE);
            let end = start.checked_add(size)?.checked_add(SPARE)?;
            if end > HEAP_MOST {
                return None;
            }
            self.bytes.resize(usize::try_from(end).ok()?, 0);
            start
        };
        self.used.insert(start, size);
        let from = usize::try_from(start).ok()?;
        let to = usize::try_from(start.saturating_add(size)).ok()?;
        self.bytes.get_mut(from..to)?.fill(0);
        FTE_HEAP.checked_add(start)?.checked_add(BLOCK_HEADER)
    }

    /// Where the block in use whose bytes start at `address` is, and its size.
    fn block(&self, address: u32) -> Result<(u32, u32), HeapError> {
        let start = address
            .checked_sub(FTE_HEAP)
            .and_then(|offset| offset.checked_sub(BLOCK_HEADER))
            .ok_or(HeapError::NotABlock)?;
        let size = self.used.get(&start).ok_or(HeapError::NotABlock)?;
        Ok((start, *size))
    }

    /// `PR_memfree`: gives back the block at `address`, joined to the free blocks beside it
    /// (FTEVM-25.3).
    pub(crate) fn free(&mut self, address: u32) -> Result<(), HeapError> {
        let (mut start, mut size) = self.block(address)?;
        self.used.remove(&start);
        if let Some(next) = self.free.remove(&start.saturating_add(size)) {
            size = size.saturating_add(next);
        }
        if let Some((&before, &length)) = self.free.range(..start).next_back()
            && before.saturating_add(length) == start
        {
            start = before;
            size = size.saturating_add(length);
        }
        self.free.insert(start, size);
        Ok(())
    }

    /// `PR_memrealloc`: a new block of `size` bytes with as much of the old one's bytes as fit,
    /// and the old one freed (FTEVM-25.2). `Ok(None)` when memory is full.
    pub(crate) fn realloc(&mut self, address: u32, size: u32) -> Result<Option<u32>, HeapError> {
        let (start, old) = self.block(address)?;
        let from = start.saturating_add(BLOCK_HEADER);
        let kept = old.saturating_sub(BLOCK_HEADER).min(size);
        let Some(new) = self.alloc(size) else {
            return Ok(None);
        };
        let range = usize::try_from(from).ok().zip(
            from.checked_add(kept)
                .and_then(|end| usize::try_from(end).ok()),
        );
        let to = new
            .checked_sub(FTE_HEAP)
            .and_then(|to| usize::try_from(to).ok());
        if let (Some((from, end)), Some(to)) = (range, to) {
            self.bytes.copy_within(from..end, to);
        }
        self.free(address)?;
        Ok(Some(new))
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        clippy::indexing_slicing,
        reason = "test code: a failed unwrap or index is a failed test"
    )]

    use super::{BLOCK_HEADER, FTE_HEAP, HEAP_MOST, Heap, HeapError, SPARE};

    const FIRST: u32 = FTE_HEAP + BLOCK_HEADER;

    // spec FTEVM-25.1: blocks of a multiple of 64 bytes with 8 before them, zeroed, each the first
    // free one that is long enough
    // spec FTEVM-24.2: no block reaches the programs that are added
    #[test]
    fn a_block_is_the_first_that_is_long_enough() {
        let mut heap = Heap::default();
        assert_eq!(heap.alloc(56), Some(FIRST));
        assert_eq!(heap.alloc(57), Some(FIRST + 64));
        assert_eq!(heap.alloc(1), Some(FIRST + 192));
        assert_eq!(heap.len(), 256 + SPARE);
        heap.bytes.fill(7);
        heap.free(FIRST + 64).unwrap();
        assert_eq!(heap.alloc(121), Some(FIRST + 256));
        assert_eq!(heap.alloc(0), Some(FIRST + 64));
        assert_eq!(heap.bytes.get(64..128), Some(&[0; 64][..]));
        assert_eq!(heap.bytes.get(128), Some(&7));
        assert_eq!(heap.alloc(56), Some(FIRST + 128));
        assert_eq!(HEAP_MOST, 0x3000_0000);
        assert_eq!(heap.alloc(HEAP_MOST), None);
        assert_eq!(heap.alloc(u32::MAX), None);
    }

    // spec FTEVM-25.3: a freed block joins the free ones beside it; an address no block in use
    // starts at frees nothing
    #[test]
    fn freed_blocks_join() {
        for order in [[0, 1, 2], [2, 1, 0], [0, 2, 1]] {
            let mut heap = Heap::default();
            let blocks: Vec<u32> = (0..3).map(|_| heap.alloc(1).unwrap()).collect();
            for block in order {
                heap.free(blocks[block]).unwrap();
            }
            assert_eq!(heap.alloc(184), Some(FIRST), "{order:?}");
        }
        let mut heap = Heap::default();
        let block = heap.alloc(1).unwrap();
        assert_eq!(heap.free(block + 1), Err(HeapError::NotABlock));
        assert_eq!(heap.free(block + 64), Err(HeapError::NotABlock));
        assert_eq!(heap.free(4), Err(HeapError::NotABlock));
        heap.free(block).unwrap();
        assert_eq!(heap.free(block), Err(HeapError::NotABlock));
    }

    // spec FTEVM-25.2: a resized block keeps its bytes, as many as fit, and the rest are 0
    #[test]
    fn a_resized_block_keeps_its_bytes() {
        let mut heap = Heap::default();
        let block = heap.alloc(56).unwrap();
        heap.bytes.fill(7);
        let longer = heap.realloc(block, 60).unwrap().unwrap();
        assert_eq!(longer, FIRST + 64);
        assert_eq!(heap.bytes.get(72..128), Some(&[7; 56][..]));
        assert_eq!(heap.bytes.get(128..192), Some(&[0; 64][..]));
        // The old block is free again.
        let shorter = heap.realloc(longer, 3).unwrap().unwrap();
        assert_eq!(shorter, FIRST);
        assert_eq!(heap.bytes.get(8..12), Some(&[7, 7, 7, 0][..]));
        assert_eq!(heap.realloc(longer, 3), Err(HeapError::NotABlock));
        assert_eq!(heap.realloc(shorter, u32::MAX), Ok(None));
    }
}

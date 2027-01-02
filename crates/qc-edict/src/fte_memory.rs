// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/initlib.c, PRAddressableExtend, PR_memalloc, PR_InitEnts
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_edict.c, PR_ReallyLoadProgs, ED_AllocIndex

//! Where FTE's virtual machine keeps what a pointer can reach.
//!
//! Implements FTEVM-2. A pointer is a byte address in one block of memory that holds the string
//! table, the globals, the local stack and every entity's fields, one after the other. This says
//! where each of them starts ([`FteMemory`]) and what an address names ([`FtePlace`]); the
//! machine holds the bytes.

use crate::EdictNumber;

/// Bytes in a slot.
const SLOT_BYTES: u32 = 4;

/// The zeros after the globals: the 8 bytes `PR_ReallyLoadProgs` asks for,
/// `PRAddressableExtend(progfuncs, pr_globals, len, sizeof(float)*2)`, and the 4 that rounding
/// adds (FTEVM-2.2).
const GLOBALS_PAD: u32 = 12;

/// The bytes `PRAddressableExtend` adds to a size that is already a multiple of 4,
/// `(srcsize+pad + 4)&~3` (FTEVM-2.1).
const EXTEND_PAD: u32 = 4;

/// `sizeof(qcmemusedblock_t)`, the marker and the size before the fields of each entity but the
/// world (FTEVM-2.4).
const BLOCK_HEADER: u32 = 8;

/// The multiple `PR_memalloc` rounds a block up to, `(size+sizeof(qcmemusedblock_t) + 63) & ~63`
/// (FTEVM-2.4).
const BLOCK_ALIGN: u32 = 64;

/// Words of `prinst.localstack`, `#define LOCALSTACK_SIZE (65536*16) //in words` (FTEVM-2.3).
pub const FTE_LOCALSTACK_SIZE: u32 = 1_048_576;

/// The first address that is no longer one: from here up a string value is a temporary string's
/// (`STRING_TEMP`) or an engine's (`STRING_STATIC`), and `PR_Configure` gives a program no more
/// memory, `if (addressable_size > 0x80000000) addressable_size = 0x80000000;` (FTEVM-2.6).
pub const FTE_ADDRESS_END: u32 = 0x8000_0000;

/// Where the memory a program allocates starts, above the entities (FTEVM-2.8).
pub const FTE_HEAP: u32 = 0x4000_0000;

/// Where the programs start that the first one adds, above the memory it allocates (FTEVM-24.2).
pub const FTE_ADDED: u32 = 0x7000_0000;

/// What the 4 bytes around an address hold (FTEVM-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FtePlace {
    /// Bytes of the string table, from this offset in it.
    Strings(usize),
    /// A global slot, the padding after the last global included.
    Global(usize),
    /// A slot of the local stack.
    Local(usize),
    /// A field slot of an entity.
    Field(EdictNumber, usize),
    /// Bytes of the memory the program allocated, from this offset in it.
    Heap(usize),
    /// Bytes of the programs that were added, from this offset in them.
    Added(usize),
    /// Bytes FTE's allocator keeps between the entities, which no value lives in.
    Between,
}

/// The addresses of a loaded program's memory (FTEVM-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FteMemory {
    /// Where the globals start, after the string table.
    globals: u32,
    /// Where the local stack starts.
    localstack: u32,
    /// Where the world's fields start.
    world: u32,
    /// Where the block of entity 1 starts.
    entities: u32,
    /// From one entity's block to the next.
    entity_stride: u32,
    /// Bytes of fields each entity has.
    field_bytes: u32,
}

impl FteMemory {
    /// The memory of a program with `numstrings` bytes of strings, `numglobals` globals and
    /// `entityfields` field slots; `None` when the world does not fit below the heap.
    pub(crate) fn new(numstrings: usize, numglobals: usize, entityfields: usize) -> Option<Self> {
        let slots = |count: usize| u32::try_from(count).ok()?.checked_mul(SLOT_BYTES);
        let strings = u32::try_from(numstrings).ok()?;
        let globals = strings
            .checked_add(EXTEND_PAD)?
            .checked_sub(strings.checked_rem(SLOT_BYTES)?)?;
        let localstack = globals
            .checked_add(slots(numglobals)?)?
            .checked_add(GLOBALS_PAD)?;
        let world = localstack
            .checked_add(FTE_LOCALSTACK_SIZE.checked_mul(SLOT_BYTES)?)?
            .checked_add(EXTEND_PAD)?;
        Self {
            globals,
            localstack,
            world,
            entities: 0,
            entity_stride: 0,
            field_bytes: 0,
        }
        .with_fields(entityfields)
    }

    /// The same memory with `entityfields` field slots in every entity.
    pub(crate) fn with_fields(self, entityfields: usize) -> Option<Self> {
        let field_bytes = u32::try_from(entityfields).ok()?.checked_mul(SLOT_BYTES)?;
        let entities = self
            .world
            .checked_add(field_bytes)?
            .checked_add(EXTEND_PAD)?;
        let entity_stride = field_bytes
            .checked_add(BLOCK_HEADER)?
            .checked_next_multiple_of(BLOCK_ALIGN)?
            .checked_add(EXTEND_PAD)?;
        (entities < FTE_HEAP).then_some(Self {
            entities,
            entity_stride,
            field_bytes,
            ..self
        })
    }

    /// Bytes the string table takes up, its zeros after the last string included (FTEVM-2.1).
    #[must_use]
    pub const fn string_bytes(&self) -> u32 {
        self.globals
    }

    /// The address of global slot 0.
    #[must_use]
    pub const fn globals(&self) -> u32 {
        self.globals
    }

    /// The address of the local stack's slot 0.
    #[must_use]
    pub const fn localstack(&self) -> u32 {
        self.localstack
    }

    /// The address of field slot 0 of entity `number`; `None` when it is past the last address below
    /// the heap.
    #[must_use]
    pub fn fields(&self, number: EdictNumber) -> Option<u32> {
        let Some(before) = number.index().checked_sub(1) else {
            return Some(self.world);
        };
        u32::try_from(before)
            .ok()?
            .checked_mul(self.entity_stride)?
            .checked_add(self.entities)?
            .checked_add(BLOCK_HEADER)
            .filter(|address| *address < FTE_HEAP)
    }

    /// `prinst.addressableused` with `num_edicts` entities, one past the last address below the
    /// heap that a pointer may name (FTEVM-2.5).
    #[must_use]
    pub fn used(&self, num_edicts: usize) -> u32 {
        u32::try_from(num_edicts.saturating_sub(1))
            .unwrap_or(u32::MAX)
            .saturating_mul(self.entity_stride)
            .saturating_add(self.entities)
            .min(FTE_HEAP)
    }

    /// What the 4 bytes that hold address `address` are (FTEVM-2).
    #[must_use]
    pub fn place(&self, address: u32) -> FtePlace {
        let slot = |from: u32| {
            let within = address.checked_sub(from)?.checked_div(SLOT_BYTES)?;
            usize::try_from(within).ok()
        };
        let place = if address >= FTE_ADDED {
            slot(FTE_ADDED).map(|word| FtePlace::Added(word.saturating_mul(size_of::<u32>())))
        } else if address >= FTE_HEAP {
            slot(FTE_HEAP).map(|word| FtePlace::Heap(word.saturating_mul(size_of::<u32>())))
        } else if address < self.globals {
            slot(0).map(|word| FtePlace::Strings(word.saturating_mul(size_of::<u32>())))
        } else if address < self.localstack {
            slot(self.globals).map(FtePlace::Global)
        } else if address < self.world {
            slot(self.localstack).map(FtePlace::Local)
        } else if address < self.entities {
            slot(self.world).map(|field| FtePlace::Field(EdictNumber::WORLD, field))
        } else {
            self.entity_place(address)
        };
        match place {
            Some(FtePlace::Field(number, field)) if self.has_field(field) => {
                FtePlace::Field(number, field)
            }
            Some(FtePlace::Field(..)) | None => FtePlace::Between,
            Some(place) => place,
        }
    }

    /// [`Self::place`] from the block of entity 1 on: a field slot that may be past the last.
    fn entity_place(&self, address: u32) -> Option<FtePlace> {
        let from = address.checked_sub(self.entities)?;
        let before = from.checked_div(self.entity_stride)?;
        let within = from
            .checked_rem(self.entity_stride)?
            .checked_sub(BLOCK_HEADER)?;
        let number = usize::try_from(before).ok()?.checked_add(1)?;
        let field = usize::try_from(within.checked_div(SLOT_BYTES)?).ok()?;
        Some(FtePlace::Field(EdictNumber::new(number), field))
    }

    /// Whether each entity has a field slot `field`.
    fn has_field(&self, field: usize) -> bool {
        u32::try_from(field)
            .ok()
            .and_then(|field| field.checked_mul(SLOT_BYTES))
            .is_some_and(|bytes| bytes < self.field_bytes)
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed unwrap is a failed test"
    )]

    use super::{EdictNumber, FteMemory, FtePlace};

    const FIELD_SLOTS: usize = 105;

    fn memory(numstrings: usize) -> FteMemory {
        FteMemory::new(numstrings, 100, FIELD_SLOTS).unwrap()
    }

    // spec FTEVM-2.1: the strings at address 0, rounded up past the last with at least one zero
    #[test]
    fn the_globals_follow_the_strings() {
        for (numstrings, globals) in [(0, 4), (1, 4), (3, 4), (4, 8), (5, 8)] {
            assert_eq!(memory(numstrings).globals(), globals, "{numstrings}");
            assert_eq!(memory(numstrings).string_bytes(), globals);
        }
        assert_eq!(memory(8).place(7), FtePlace::Strings(4));
    }

    // spec FTEVM-2.2: 12 bytes of zeros after the last global, and then the local stack
    // spec FTEVM-2.3: 1048576 slots of local stack and 4 bytes, and then the world's fields
    #[test]
    fn the_local_stack_follows_the_globals() {
        let memory = memory(1);
        assert_eq!(memory.place(4), FtePlace::Global(0));
        assert_eq!(memory.place(7), FtePlace::Global(0));
        assert_eq!(memory.localstack(), 4 + 400 + 12);
        assert_eq!(memory.place(415), FtePlace::Global(102));
        assert_eq!(memory.place(416), FtePlace::Local(0));
        let world = memory.fields(EdictNumber::WORLD).unwrap();
        assert_eq!(world, 416 + 4 * 1_048_576 + 4);
        assert_eq!(memory.place(world - 5), FtePlace::Local(1_048_575));
    }

    // spec FTEVM-2.4: the world's fields and 4 bytes, then a block of a multiple of 64 bytes and
    // 4 for each entity, its fields after 8 bytes
    #[test]
    fn each_entity_has_a_block() {
        let memory = memory(1);
        let world = memory.fields(EdictNumber::WORLD).unwrap();
        assert_eq!(memory.place(world), FtePlace::Field(EdictNumber::WORLD, 0));
        assert_eq!(
            memory.place(world + 419),
            FtePlace::Field(EdictNumber::WORLD, 104)
        );
        assert_eq!(memory.place(world + 420), FtePlace::Between);
        let first = memory.fields(EdictNumber::new(1)).unwrap();
        assert_eq!(first, world + 424 + 8);
        assert_eq!(memory.place(first - 1), FtePlace::Between);
        let second = memory.fields(EdictNumber::new(2)).unwrap();
        // 420 bytes of fields and 8 before them are 428, 448 as a multiple of 64.
        assert_eq!(second, first + 448 + 4);
        assert_eq!(
            memory.place(second + 4),
            FtePlace::Field(EdictNumber::new(2), 1)
        );
        assert_eq!(memory.place(first + 420), FtePlace::Between);
    }

    // spec FTEVM-2.6: the entities start below the heap, however many fields a program adds
    #[test]
    fn added_fields_end_below_the_heap() {
        let memory = memory(1);
        let before_entities = memory.fields(EdictNumber::WORLD).unwrap() + 4;
        let most = usize::try_from((0x4000_0000 - before_entities).div_euclid(4)).unwrap();
        assert!(memory.with_fields(most - 1).is_some());
        assert_eq!(memory.with_fields(most), None);
    }

    // spec FTEVM-2.5: the memory in use ends after the last entity's block
    // spec FTEVM-2.6: a program too large to fit is refused
    // spec FTEVM-2.8: the entities end where allocated memory starts
    // spec FTEVM-24.2: allocated memory ends where the added programs start
    #[test]
    fn memory_grows_with_the_entities() {
        let memory = memory(1);
        let entities = memory.fields(EdictNumber::new(1)).unwrap() - 8;
        assert_eq!(memory.used(1), entities);
        assert_eq!(memory.used(3), entities + 2 * 452);
        assert_eq!(memory.used(usize::MAX), 0x4000_0000);
        assert_eq!(memory.place(0x4000_0005), FtePlace::Heap(4));
        assert_eq!(memory.place(0x6FFF_FFFF), FtePlace::Heap(0x2FFF_FFFC));
        assert_eq!(memory.place(0x7000_0007), FtePlace::Added(4));
        assert_eq!(memory.fields(EdictNumber::new(usize::MAX)), None);
        assert_eq!(memory.fields(EdictNumber::new(5_000_000)), None);
        // As many bytes of strings as put the first entity's fields just below the heap, and on it.
        let first = memory.fields(EdictNumber::new(1)).unwrap();
        let room = usize::try_from(0x4000_0000 - first).unwrap();
        let field_of_first = |strings| self::memory(strings).fields(EdictNumber::new(1));
        assert_eq!(field_of_first(room - 3), Some(0x3FFF_FFFC));
        assert_eq!(field_of_first(room + 1), None);
        assert!(FteMemory::new(usize::MAX, 100, 105).is_none());
        assert!(FteMemory::new(0x3FFF_FFFF, 100, 105).is_none());
    }
}

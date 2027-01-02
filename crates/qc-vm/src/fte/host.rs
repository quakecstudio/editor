// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/initlib.c, PR_QCGC_Mark, PR_PointerToNative_MoInvalidate
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_edict.c, PR_ReallyLoadProgs

//! What the engine does with the program's functions and memory (FTEVM-15.8, FTEVM-20, FTEVM-25).

use core::ops::Range;

use qc_edict::EdictNumber;
use qc_progs::{Def, Progs};
use qc_types::Slot;

use super::FteState;
use super::heap::{BLOCK_HEADER, HeapError};
use super::operand::GlobalSlot;
use super::programs::ProgramNumber;
use super::text::StringValue;
use crate::machine::Machine;

impl FteState {
    /// The same for program `number`, whose file is `progs`.
    pub(super) fn name_builtins(
        &mut self,
        number: ProgramNumber,
        progs: &Progs<'_>,
        mut find: impl FnMut(&[u8]) -> Option<u32>,
    ) {
        // Function 0 is no function.
        for (index, function) in (0..).zip(progs.functions().iter()).skip(1) {
            if function.first_statement == 0
                && let Some(builtin) = progs.string(function.s_name).and_then(&mut find)
            {
                self.named.insert(number.function(index), builtin);
            }
        }
    }
}

impl Machine {
    /// Gives each function that `progs` declares as builtin 0 the number `find` has for its name,
    /// as `PR_ReallyLoadProgs` asks `MapNamedBuiltin` (FTEVM-15.8).
    pub fn name_builtins(&mut self, progs: &Progs<'_>, find: impl FnMut(&[u8]) -> Option<u32>) {
        if let Some(fte) = &mut self.fte {
            fte.name_builtins(ProgramNumber::FIRST, progs, find);
        }
    }

    /// The builtin that the program's function `function` is, with the number it got by its name;
    /// `None` for a function of statements and for a number that is no function's.
    #[must_use]
    pub fn builtin_of(&self, progs: &Progs<'_>, function: i32) -> Option<u32> {
        let function = self.fte_function(progs, function)?;
        u32::try_from(function.builtin_number()?).ok()
    }

    /// The address of the global `def`, which [`Machine::find_global`] gives; `None` for a program that does not run on FTE's opcodes.
    #[must_use]
    pub fn global_address(&self, def: Def) -> Option<u32> {
        let globals = self.edicts.layout().fte_memory()?.globals();
        let slot = GlobalSlot::new(i32::try_from(def.ofs).ok()?);
        u32::try_from(self.slot_address(globals, slot)).ok()
    }

    /// `PR_memalloc`: the address of `size` new bytes of 0 (FTEVM-25.1); `None` when memory is
    /// full, or for a program that does not run on FTE's opcodes.
    pub fn allocate(&mut self, size: u32) -> Option<u32> {
        self.fte.as_mut()?.heap.alloc(size)
    }

    /// `PR_memrealloc`: the address of a block of `size` bytes with the bytes of the one at
    /// `address`, which is freed (FTEVM-25.2). `Ok(None)` when memory is full.
    ///
    /// # Errors
    ///
    /// [`HeapError`] when no block in use starts at `address`.
    pub fn reallocate(&mut self, address: u32, size: u32) -> Result<Option<u32>, HeapError> {
        self.check_block(address)?;
        let fte = self.fte.as_mut().ok_or(HeapError::OutOfRange)?;
        fte.heap.realloc(address, size)
    }

    /// `PR_memfree`: gives back the block at `address` (FTEVM-25.3).
    ///
    /// # Errors
    ///
    /// [`HeapError`] when no block in use starts at `address`.
    pub fn free(&mut self, address: u32) -> Result<(), HeapError> {
        self.check_block(address)?;
        let fte = self.fte.as_mut().ok_or(HeapError::OutOfRange)?;
        fte.heap.free(address)
    }

    /// Whether the 8 bytes before a block at `address` are in memory: `ptr -=
    /// sizeof(qcmemusedblock_t);`, which wraps, and then `ptr >= prinst.addressableused`.
    fn check_block(&self, address: u32) -> Result<(), HeapError> {
        let header = address.wrapping_sub(BLOCK_HEADER);
        (header < self.memory_end(header))
            .then_some(())
            .ok_or(HeapError::OutOfRange)
    }

    /// The `size` bytes from `address`, which a program's pointer names; `None` when they are not
    /// all in memory, or start at address 0 (FTEBI-9.3).
    #[must_use]
    pub fn read_memory(&self, address: u32, size: usize) -> Option<Vec<u8>> {
        let range = self.in_memory(address, size)?;
        let memory = self.edicts.layout().fte_memory()?;
        Some(range.map(|at| self.byte(memory, at)).collect())
    }

    /// Stores `bytes` from `address`; `None` when there is no room for them all, and then none is
    /// stored (FTEBI-9.3).
    pub fn write_memory(&mut self, address: u32, bytes: &[u8]) -> Option<()> {
        self.in_memory(address, bytes.len())?;
        let memory = *self.edicts.layout().fte_memory()?;
        self.set_bytes(&memory, address, bytes);
        Some(())
    }

    /// The addresses of `size` bytes from `address`, when they are all in memory: FTE asks for
    /// one more byte than there are, `offset >= inst->stringtablesize-datasize`.
    fn in_memory(&self, address: u32, size: usize) -> Option<Range<u32>> {
        let memory = self.edicts.layout().fte_memory()?;
        let end = address.checked_add(u32::try_from(size).ok()?)?;
        (address != 0 && end < self.end_of(memory, address)).then_some(address..end)
    }

    /// `stringtablesize`: one past the last address of the part of memory `address` is in, 0 for a
    /// program that does not run on FTE's opcodes.
    #[must_use]
    pub fn memory_end(&self, address: u32) -> u32 {
        let memory = self.edicts.layout().fte_memory();
        memory.map_or(0, |memory| self.end_of(memory, address))
    }

    /// `PR_QCGC_Mark`: calls `mark` with the number of every temporary string that some word of
    /// the program's memory has the value of, whatever the word is for (FTEVM-20.2).
    pub fn mark_temporaries(&self, mut mark: impl FnMut(u32)) {
        let mut slot = |slot: Slot| {
            let value = slot.as_i32();
            if StringValue::of(value) == StringValue::Temporary
                && let Some(number) = StringValue::number(value)
            {
                mark(number);
            }
        };
        self.globals.iter().copied().for_each(&mut slot);
        self.localstack.iter().copied().for_each(&mut slot);
        for number in 0..self.edicts.num_edicts() {
            let fields = self.edicts.fields(EdictNumber::new(number));
            fields
                .unwrap_or_default()
                .iter()
                .copied()
                .for_each(&mut slot);
        }
        if let Some(fte) = &self.fte {
            let programs = [&*fte.strings, &*fte.heap.bytes].into_iter();
            for bytes in programs.chain(fte.programs.string_tables()) {
                let (words, _) = bytes.as_chunks();
                words
                    .iter()
                    .map(|word| Slot::from_le_bytes(*word))
                    .for_each(&mut slot);
            }
        }
    }

    /// Takes the memory that `old`'s program allocated, for a program loaded again in its place
    /// (WORLD-10.6): its addresses stay what they were.
    pub fn keep_heap(&mut self, old: &Self) {
        if let (Some(fte), Some(old)) = (&mut self.fte, &old.fte) {
            fte.heap.clone_from(&old.heap);
        }
    }
}

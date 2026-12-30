// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/initlib.c, PR_QCGC_Mark, PR_PointerToNative_Resize

//! What an engine function does with the program's memory (FTEVM-19, FTEVM-20).

use qc_progs::{Def, Progs};
use qc_types::Slot;

use super::heap::HeapError;
use super::operand::GlobalSlot;
use super::text::StringValue;
use crate::machine::Machine;

impl Machine {
    /// Gives each function that `progs` declares as builtin 0 the number `find` has for its name,
    /// as `PR_ReallyLoadProgs` asks `MapNamedBuiltin` (FTEVM-15.8).
    pub fn name_builtins(&mut self, progs: &Progs<'_>, mut find: impl FnMut(&[u8]) -> Option<u32>) {
        let Some(fte) = &mut self.fte else {
            return;
        };
        // Function 0 is no function.
        for (number, function) in (0..).zip(progs.functions().iter()).skip(1) {
            if function.first_statement == 0
                && let Some(builtin) = progs.string(function.s_name).and_then(&mut find)
            {
                fte.named.insert(number, builtin);
            }
        }
    }

    /// `PR_GetFunctionInfo`: the builtin that the programs' function `function` is, with the number it
    /// got by its name; `None` for a function of statements and for a number that is no function's.
    #[must_use]
    pub fn builtin_of(&self, progs: &Progs<'_>, function: i32) -> Option<u32> {
        let named = self.fte.as_ref().and_then(|fte| fte.named.get(&function));
        named
            .copied()
            .or_else(|| u32::try_from(self.function(progs, function)?.builtin_number()?).ok())
    }

    /// `PR_memalloc`: the address of `size` new bytes of 0 (FTEVM-19.1); `None` when memory is
    /// full, or for a program that does not run on FTE's opcodes.
    pub fn allocate(&mut self, size: u32) -> Option<u32> {
        self.fte.as_mut()?.heap.alloc(size)
    }

    /// `PR_memrealloc`: the address of a block of `size` bytes with the bytes of the one at
    /// `address`, which is freed (FTEVM-19.2). `Ok(None)` when memory is full.
    ///
    /// # Errors
    ///
    /// [`HeapError`] when no block in use starts at `address`.
    pub fn reallocate(&mut self, address: u32, size: u32) -> Result<Option<u32>, HeapError> {
        let fte = self.fte.as_mut().ok_or(HeapError::OutOfRange)?;
        fte.heap.realloc(address, size)
    }

    /// `PR_memfree`: gives back the block at `address` (FTEVM-19.3).
    ///
    /// # Errors
    ///
    /// [`HeapError`] when no block in use starts at `address`.
    pub fn free(&mut self, address: u32) -> Result<(), HeapError> {
        let fte = self.fte.as_mut().ok_or(HeapError::OutOfRange)?;
        fte.heap.free(address)
    }

    /// The `size` bytes from `address`, which a program's pointer names; `None` when they are not
    /// all in memory, or start at address 0.
    #[must_use]
    pub fn read_memory(&self, address: u32, size: usize) -> Option<Vec<u8>> {
        let range = self.in_memory(address, size)?;
        let memory = self.edicts.layout().fte_memory()?;
        Some(range.map(|at| self.byte(memory, at)).collect())
    }

    /// Stores `bytes` from `address`; `None` when there is no room for them all, and then none is
    /// stored.
    pub fn write_memory(&mut self, address: u32, bytes: &[u8]) -> Option<()> {
        self.in_memory(address, bytes.len())?;
        let memory = *self.edicts.layout().fte_memory()?;
        self.set_bytes(&memory, address, bytes);
        Some(())
    }

    /// The address of the global `def`; `None` for a program that does not run on FTE's opcodes.
    #[must_use]
    pub fn global_address(&self, def: Def) -> Option<u32> {
        let globals = self.edicts.layout().fte_memory()?.globals();
        let slot = i32::try_from(def.ofs).ok()?;
        u32::try_from(self.slot_address(globals, GlobalSlot::new(slot))).ok()
    }

    /// `stringtablesize`: the first address past the part of memory `address` is in, 0 for a
    /// program that does not run on FTE's opcodes.
    #[must_use]
    pub fn memory_end(&self, address: u32) -> u32 {
        let memory = self.edicts.layout().fte_memory();
        memory.map_or(0, |memory| self.end_of(memory, address))
    }

    /// The addresses of `size` bytes from `address`, when they are all in memory: FTE asks for
    /// one more byte than there are, `offset >= inst->stringtablesize-datasize`.
    fn in_memory(&self, address: u32, size: usize) -> Option<std::ops::Range<u32>> {
        let memory = self.edicts.layout().fte_memory()?;
        let end = address.checked_add(u32::try_from(size).ok()?)?;
        (address != 0 && end < self.end_of(memory, address)).then_some(address..end)
    }

    /// `PR_QCGC_Mark`: calls `mark` with the number of every temporary string that some word of
    /// the program's memory has the value of, whatever the word is for (FTEVM-20.2).
    pub fn mark_temporaries(&self, mut mark: impl FnMut(u32)) {
        let mut slot = |slot: Slot| {
            let value = slot.as_i32();
            if let StringValue::Temporary = StringValue::of(value)
                && let Some(number) = StringValue::number(value)
            {
                mark(number);
            }
        };
        self.globals.iter().copied().for_each(&mut slot);
        self.localstack.iter().copied().for_each(&mut slot);
        for number in 0..self.edicts.num_edicts() {
            let fields = self.edicts.fields(qc_edict::EdictNumber::new(number));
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

    /// Takes the memory `old`'s program allocated, for a program loaded again in its place
    /// (WORLD-10.6): its addresses stay what they were.
    pub fn keep_heap(&mut self, old: &Self) {
        if let (Some(fte), Some(old)) = (&mut self.fte, &old.fte) {
            fte.heap.clone_from(&old.heap);
        }
    }
}

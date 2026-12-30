// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_exec.c, PR_ExecuteCode16, PR_ExecuteCode32

//! The one block of memory a pointer reaches: the strings, the globals, the local stack and the
//! entities' fields, each kept where the machine keeps it (FTEVM-2).

use std::borrow::Cow;

use qc_edict::{FTE_ADDED, FTE_HEAP, FteMemory, FtePlace};
use qc_progs::{Progs, Statement};
use qc_types::Slot;

use super::FteRun;
use super::programs::AddedPlace;
use crate::machine::Machine;

/// The bits of an address that say which byte of its slot it is.
const BYTE_IN_SLOT: u32 = 3;

impl Machine {
    /// The four bytes at `address` of `memory`, the program's own; `address` is a multiple of 4.
    fn word(&self, memory: &FteMemory, address: u32) -> Slot {
        match memory.place(address) {
            FtePlace::Strings(offset) => self
                .fte
                .as_ref()
                .and_then(|fte| fte.strings.get(offset..)?.first_chunk())
                .map(|bytes| Slot::from_le_bytes(*bytes)),
            FtePlace::Global(slot) => self.globals.get(slot).copied(),
            // The local stack is as long as it has been written; the rest of it is zeros.
            FtePlace::Local(slot) => self.localstack.get(slot).copied(),
            FtePlace::Field(number, field) => self.edicts.field(number, field),
            FtePlace::Heap(offset) => self
                .fte
                .as_ref()
                .and_then(|fte| fte.heap.bytes.get(offset..)?.first_chunk())
                .map(|bytes| Slot::from_le_bytes(*bytes)),
            FtePlace::Added(offset) => self.added_word(offset),
            FtePlace::Between => None,
        }
        .unwrap_or(Slot::ZERO)
    }

    /// The four bytes at `offset` in the memory of the added programs.
    fn added_word(&self, offset: usize) -> Option<Slot> {
        let programs = &self.fte.as_ref()?.programs;
        match programs.place(offset)? {
            AddedPlace::Strings(program, within) => programs
                .strings(program)?
                .get(within..)?
                .first_chunk()
                .map(|bytes| Slot::from_le_bytes(*bytes)),
            AddedPlace::Global(slot) => self.globals.get(slot).copied(),
        }
    }

    /// Stores four bytes there, when a program has them.
    fn set_added_word(&mut self, offset: usize, value: Slot) {
        let Some(programs) = self.fte.as_mut().map(|fte| &mut fte.programs) else {
            return;
        };
        match programs.place(offset) {
            Some(AddedPlace::Strings(program, within)) => {
                if let Some(bytes) = programs
                    .strings_mut(program)
                    .and_then(|strings| strings.get_mut(within..)?.first_chunk_mut())
                {
                    *bytes = value.to_le_bytes();
                }
            }
            Some(AddedPlace::Global(slot)) => {
                if let Some(cell) = self.globals.get_mut(slot) {
                    *cell = value;
                }
            }
            None => {}
        }
    }

    /// The byte at `address` of `memory`.
    pub(super) fn byte(&self, memory: &FteMemory, address: u32) -> u8 {
        let [a, b, c, d] = self.word(memory, address & !BYTE_IN_SLOT).to_le_bytes();
        match address & BYTE_IN_SLOT {
            0 => a,
            1 => b,
            2 => c,
            _ => d,
        }
    }

    /// One past the last address of the part of memory that `address` is in: the heap, or all that
    /// is below it, `prinst.addressableused` (FTEVM-2.5, FTEVM-2.8). A program that allocated
    /// nothing has no heap.
    pub(super) fn end_of(&self, memory: &FteMemory, address: u32) -> u32 {
        if address >= FTE_ADDED
            && let Some(end) = self.fte.as_ref().and_then(|fte| fte.programs.end())
        {
            return end;
        }
        let heap = self.fte.as_ref().map_or(0, |fte| fte.heap.len());
        if address < FTE_HEAP || heap == 0 {
            memory.used(self.edicts.num_edicts())
        } else {
            FTE_HEAP.saturating_add(heap)
        }
    }

    /// The bytes from `address` of `memory` to the first 0, which the end of memory counts as.
    pub(super) fn text_at(&self, memory: &FteMemory, address: u32) -> Vec<u8> {
        (address..self.end_of(memory, address))
            .map(|at| self.byte(memory, at))
            .take_while(|byte| *byte != 0)
            .collect()
    }

    /// Stores four bytes at `address` of `memory`, the program's own; `address` is a multiple of 4.
    fn set_word(&mut self, memory: &FteMemory, address: u32, value: Slot) {
        match memory.place(address) {
            FtePlace::Strings(offset) => {
                if let Some(bytes) = self
                    .fte
                    .as_mut()
                    .and_then(|fte| fte.strings.get_mut(offset..)?.first_chunk_mut())
                {
                    *bytes = value.to_le_bytes();
                }
            }
            FtePlace::Global(slot) => {
                if let Some(cell) = self.globals.get_mut(slot) {
                    *cell = value;
                }
            }
            FtePlace::Local(slot) => self.set_local(slot, value),
            FtePlace::Field(number, field) => {
                // `place` names only the slots an entity has.
                let _written = self.edicts.set_field(number, field, value);
            }
            FtePlace::Heap(offset) => {
                if let Some(bytes) = self
                    .fte
                    .as_mut()
                    .and_then(|fte| fte.heap.bytes.get_mut(offset..)?.first_chunk_mut())
                {
                    *bytes = value.to_le_bytes();
                }
            }
            FtePlace::Added(offset) => self.set_added_word(offset, value),
            // FTEVM-18.1: nothing the program can see is there.
            FtePlace::Between => {}
        }
    }

    /// Stores `value` `offset` slots into the local stack, which grows to hold it.
    pub(super) fn set_local(&mut self, offset: usize, value: Slot) {
        let stack = &mut self.localstack;
        if offset >= stack.len() {
            stack.resize(offset.saturating_add(1), Slot::ZERO);
        }
        if let Some(cell) = stack.get_mut(offset) {
            *cell = value;
        }
    }

    /// Stores `bytes` from `address`: a slot at a time where they fill one, so a value of an
    /// entity's field is one write of it.
    pub(super) fn set_bytes(&mut self, memory: &FteMemory, address: u32, bytes: &[u8]) {
        let (slots, rest) = if address & BYTE_IN_SLOT == 0 {
            bytes.as_chunks()
        } else {
            (&[][..], bytes)
        };
        let mut at = address;
        for slot in slots {
            self.set_word(memory, at, Slot::from_le_bytes(*slot));
            at = at.wrapping_add(BYTE_IN_SLOT).wrapping_add(1);
        }
        for byte in rest {
            let start = at & !BYTE_IN_SLOT;
            let mut around = self.word(memory, start).to_le_bytes();
            let within = usize::try_from(at & BYTE_IN_SLOT).unwrap_or(0);
            if let Some(cell) = around.get_mut(within) {
                *cell = *byte;
            }
            self.set_word(memory, start, Slot::from_le_bytes(around));
            at = at.wrapping_add(1);
        }
    }

    /// Statement `number` of `progs`, with its opcode and operands as they run; `None` when there
    /// is none.
    ///
    /// For id's opcodes that is the statement as the program stores it. For FTE's it is the one the
    /// loader makes of it (FTEVM-3): an operand of a 16-bit program is unsigned, and a call that
    /// carries its arguments has the opcode that says so.
    #[must_use]
    pub fn statement(&self, progs: &Progs<'_>, number: i32) -> Option<Statement> {
        let index = usize::try_from(number).ok()?;
        let Some(fte) = &self.fte else {
            return progs.statements().get(index);
        };
        let run = fte.statements.get(index)?;
        Some(Statement {
            op: match run.op {
                Some(op) => u32::from(op.statement_number()),
                None => run.stored.cast_unsigned(),
            },
            a: run.a.number(),
            b: run.b.number(),
            c: run.c.number(),
        })
    }

    /// The text of a string value of the program's, without its NUL; `None` for one that is
    /// not the program's, as every string the engine made is.
    ///
    /// For id's opcodes that is a string of the string table (PROGS-11.1). For FTE's it is the
    /// text at any address of the program's memory, as the program may have written it
    /// (FTEVM-5.1).
    #[must_use]
    pub fn string<'a>(&'a self, progs: &'a Progs<'_>, value: i32) -> Option<Cow<'a, [u8]>> {
        let Some(memory) = self.edicts.layout().fte_memory() else {
            return progs.string(value).map(Cow::Borrowed);
        };
        let address = value.cast_unsigned();
        (address < self.end_of(memory, address)).then(|| Cow::Owned(self.text_at(memory, address)))
    }
}

impl FteRun<'_, '_> {
    /// One past the last address of the part of memory that `address` is in.
    pub(super) fn end_of(&self, address: u32) -> u32 {
        self.machine.end_of(&self.memory, address)
    }

    /// The four bytes at `address`, which is a multiple of 4.
    pub(super) fn word(&self, address: u32) -> Slot {
        self.machine.word(&self.memory, address)
    }

    /// Stores four bytes at `address`, which is a multiple of 4.
    pub(super) fn set_word(&mut self, address: u32, value: Slot) {
        self.machine.set_word(&self.memory, address, value);
    }

    /// Stores `value` `offset` slots into the local stack, which grows to hold it.
    pub(super) fn set_local(&mut self, offset: usize, value: Slot) {
        self.machine.set_local(offset, value);
    }

    /// The `N` bytes from `address`; one past the last address reads as 0.
    pub(super) fn bytes<const N: usize>(&self, address: u32) -> [u8; N] {
        let mut bytes = [0; N];
        for (byte, at) in bytes.iter_mut().zip(address..) {
            *byte = self.machine.byte(&self.memory, at);
        }
        bytes
    }

    /// Stores `bytes` from `address`.
    pub(super) fn set_bytes(&mut self, address: u32, bytes: &[u8]) {
        self.machine.set_bytes(&self.memory, address, bytes);
    }
}

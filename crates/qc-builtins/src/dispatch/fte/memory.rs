// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_memalloc, PF_memrealloc, PF_memfree
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/initlib.c, PR_memfree, PR_memrealloc

//! The builtins that take memory and give it back (FTEBI-9).

use qc_vm::HeapError;

use super::{Call, Outcome};
use crate::fte::{FteError, Function};

/// The most bytes that a program may ask for at once (FTEBI-9.1).
const LARGEST_BLOCK: u32 = 0x0100_0000;

/// The bytes to allocate for a program that asks for `size`: one at least, so that there is
/// something to free. `None` when it asks for too many, or for fewer than 0.
fn block_size(size: i32) -> Option<u32> {
    let size = u32::try_from(size).ok()?.max(1);
    (size <= LARGEST_BLOCK).then_some(size)
}

impl Call<'_, '_, '_> {
    /// Answers the functions of this module.
    pub(super) fn memory(&mut self, function: Function) -> Option<Outcome> {
        Some(match function {
            Function::Memalloc => self.memalloc(),
            Function::Memrealloc => self.memrealloc(),
            Function::Memfree => self.memfree(),
            _ => return None,
        })
    }

    /// `memalloc(size)` (FTEBI-9.1).
    fn memalloc(&mut self) -> Outcome {
        let size = self.int(0)?;
        let block = block_size(size).and_then(|size| self.context.machine().allocate(size));
        self.give_block("PF_memalloc", size, block)
    }

    /// `memrealloc(oldptr, newsize)` (FTEBI-9.1). Address 0 is no block, and the call is
    /// `memalloc`'s.
    fn memrealloc(&mut self) -> Outcome {
        let old = self.int(0)?.cast_unsigned();
        let size = self.int(1)?;
        let block = match block_size(size) {
            None => None,
            Some(size) if old == 0 => self.context.machine().allocate(size),
            Some(size) => match self.context.machine().reallocate(old, size) {
                Ok(block) => block,
                Err(error) => {
                    self.print_bad_block("PR_memrealloc", error, old);
                    None
                }
            },
        };
        self.give_block("PF_memrealloc", size, block)
    }

    /// `memfree(ptr)` (FTEBI-9.1).
    fn memfree(&mut self) -> Outcome {
        let address = self.int(0)?.cast_unsigned();
        if address != 0
            && let Err(error) = self.context.machine().free(address)
        {
            let function = match error {
                HeapError::OutOfRange => "PF_memfree",
                HeapError::NotABlock => "PR_memfree",
            };
            self.print_bad_block(function, error, address);
        }
        Ok(())
    }

    /// Returns the address of a block of `size` bytes, or refuses when there is none.
    fn give_block(&mut self, builtin: &'static str, size: i32, block: Option<u32>) -> Outcome {
        match block {
            Some(address) => self.return_int(address.cast_signed()),
            None => self.refuse(FteError::NoMemory {
                builtin,
                // `if (!size) size = 1;`
                size: if size == 0 { 1 } else { size },
            }),
        }
    }

    /// What `function` of FTE's prints for an address that is no block's (FTEVM-25.3).
    fn print_bad_block(&mut self, function: &str, error: HeapError, address: u32) {
        let machine = self.context.machine_view();
        let end = machine.memory_end(address);
        // `ptr < prinst.addressableused && !*(char*)memptr`: the program frees a string constant.
        let is_empty_string = address < end
            && machine
                .string(self.context.progs(), address.cast_signed())
                .is_some_and(|text| text.is_empty());
        self.engine.print(match error {
            HeapError::NotABlock => {
                format!("{function}: pointer lacks marker - double-freed?\n")
            }
            HeapError::OutOfRange if is_empty_string => format!(
                "{function}: unable to free the non-null empty string constant at {address:x}\n"
            ),
            HeapError::OutOfRange => {
                format!("{function}: pointer invalid - out of range ({address:x} >= {end:x})\n")
            }
        });
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_memalloc, PF_memrealloc, PF_memfree
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/initlib.c, PR_memfree, PR_memrealloc

//! The builtins that take memory and give it back (FTEBI-9).

use qc_vm::{Context, HeapError};

use crate::dispatch::BaseBuiltins;
use crate::dispatch::parms::{PARM0, PARM1, read_parm_raw, write_return_int};
use crate::error::BuiltinError;
use crate::fte::FteError;

/// The most bytes that a program may ask for at once (FTEBI-9.1).
const LARGEST_BLOCK: u32 = 0x0100_0000;

/// The bytes to allocate for a program that asks for `size`: one at least, so that there is
/// something to free. `None` when it asks for too many, or for fewer than 0.
fn block_size(size: i32) -> Option<u32> {
    let size = u32::try_from(size).ok()?.max(1);
    (size <= LARGEST_BLOCK).then_some(size)
}

impl BaseBuiltins {
    /// `memalloc(size)` (FTEBI-9.1).
    pub(super) fn b_fte_memalloc(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let size = read_parm_raw(context, PARM0)?;
        let block = block_size(size).and_then(|size| context.machine().allocate(size));
        self.give_block("PF_memalloc", size, block, context)
    }

    /// `memrealloc(oldptr, newsize)` (FTEBI-9.1). Address 0 is no block, and the call is
    /// `memalloc`'s.
    pub(super) fn b_fte_memrealloc(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let old = read_parm_raw(context, PARM0)?.cast_unsigned();
        let size = read_parm_raw(context, PARM1)?;
        let block = match block_size(size) {
            None => None,
            Some(size) if old == 0 => context.machine().allocate(size),
            Some(size) => context
                .machine()
                .reallocate(old, size)
                .unwrap_or_else(|error| {
                    self.print_bad_block("PR_memrealloc", error, old, context);
                    None
                }),
        };
        self.give_block("PF_memrealloc", size, block, context)
    }

    /// `memfree(ptr)` (FTEBI-9.1).
    pub(super) fn b_fte_memfree(
        &mut self,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        let address = read_parm_raw(context, PARM0)?.cast_unsigned();
        if address != 0
            && let Err(error) = context.machine().free(address)
        {
            let function = match error {
                HeapError::OutOfRange => "PF_memfree",
                HeapError::NotABlock => "PR_memfree",
            };
            self.print_bad_block(function, error, address, context);
        }
        Ok(())
    }

    /// Returns the address of a block of `size` bytes, or refuses when there is none.
    fn give_block(
        &mut self,
        builtin: &'static str,
        size: i32,
        block: Option<u32>,
        context: &mut Context<'_, '_>,
    ) -> Result<(), BuiltinError> {
        match block {
            Some(address) => write_return_int(context, address.cast_signed()),
            None => self.fte_refuse(
                FteError::NoMemory {
                    builtin,
                    // `if (!size) size = 1;`
                    size: if size == 0 { 1 } else { size },
                },
                context,
            ),
        }
    }

    /// What `function` of FTE's prints for an address that is no block's (FTEVM-25.3).
    fn print_bad_block(
        &mut self,
        function: &str,
        error: HeapError,
        address: u32,
        context: &Context<'_, '_>,
    ) {
        let machine = context.machine_view();
        let end = machine.memory_end(address);
        // `ptr < prinst.addressableused && !*(char*)memptr`: the program frees a string constant.
        let is_empty_string = address < end
            && machine
                .string(context.progs(), address.cast_signed())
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

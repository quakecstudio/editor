// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_exec.c, PR_ExecuteCode16, PR_ExecuteCode32
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/initlib.c, PR_GetReadTempStringPtr, PR_GetWriteTempStringPtr

//! Reading and writing through a pointer, with FTE's bounds checks (FTEVM-11, FTEVM-12).

use super::FteRun;
use super::fault::{FteFault, PointerFault};
use super::text::StringValue;
use crate::error::RunError;

/// The address that says a store is to be dropped: what `OP_ADDRESS` gives for an entity the
/// program may not write to (FTEVM-10.5).
const DROPPED: i32 = -1;

/// Bytes in a slot.
const SLOT_BYTES: u32 = 4;

/// The most bytes a store may make a temporary string, `1u<<20u` (FTEVM-12.4).
const TEMP_STRING_MOST: usize = 1 << 20;

/// The multiple of bytes a temporary string's size is, `sizeof(float)` (FTEVM-12.4).
const TEMP_STRING_ALIGN: usize = 4;

impl FteRun<'_, '_> {
    /// The current function's name, as every message of FTE's names it.
    pub(super) fn function_name(&self) -> String {
        let name = usize::try_from(self.machine.xfunction)
            .ok()
            .and_then(|index| self.progs.functions().get(index))
            .map_or(0, |function| function.s_name);
        self.name(name)
    }

    /// The error of a pointer opcode in the current function.
    #[cold]
    pub(super) fn pointer_fault(&self, fault: PointerFault) -> RunError {
        self.fault(FteFault::Pointer {
            function: self.function_name(),
            fault,
        })
    }

    /// `QCPOINTERREADFAIL (p, sz)`: whether `size` bytes cannot be read at `address`
    /// (FTEVM-11.1).
    fn read_fails(&self, address: i32, size: u32) -> bool {
        let address = address.cast_unsigned();
        address >= self.end_of(address).saturating_sub(size)
    }

    /// `QCPOINTERWRITEFAIL (p, sz)`: whether `size` bytes cannot be written at `address`, which
    /// address 0 never can (FTEVM-12.1).
    fn write_fails(&self, address: i32, size: u32) -> bool {
        address.cast_unsigned().wrapping_sub(1)
            >= self
                .end_of(address.cast_unsigned())
                .saturating_sub(1)
                .saturating_sub(size)
    }

    /// The `N` bytes `offset` bytes past `pointer`, or the error `fault` makes of the address
    /// (FTEVM-11).
    pub(super) fn read_pointer<const N: usize>(
        &mut self,
        pointer: i32,
        offset: i32,
        fault: impl FnOnce(i32) -> PointerFault,
    ) -> Result<[u8; N], RunError> {
        let address = pointer.wrapping_add(offset);
        if !self.read_fails(address, size_of_bytes(N)) {
            return Ok(self.bytes(address.cast_unsigned()));
        }
        if let StringValue::Temporary = StringValue::of(pointer)
            && let Some(buffer) = self.builtins.engine_buffer(pointer)
        {
            // FTEVM-11.3: past the end of a temporary string is 0.
            let bytes = usize::try_from(offset)
                .ok()
                .and_then(|start| buffer.get(start..)?.first_chunk::<N>())
                .copied();
            return Ok(bytes.unwrap_or([0; N]));
        }
        if address == DROPPED {
            return Ok([0; N]);
        }
        Err(self.pointer_fault(fault(address)))
    }

    /// [`Self::read_pointer`] for `OP_LOADP_ITOF` and `OP_LOADP_FTOI`, which check for one byte
    /// before they read four, and read no temporary string (FTEVM-11.6).
    pub(super) fn read_converted(&self, pointer: i32) -> Result<[u8; 4], RunError> {
        if self.read_fails(pointer, 1) {
            return Err(self.pointer_fault(PointerFault::ConvertedRead { address: pointer }));
        }
        Ok(self.bytes(pointer.cast_unsigned()))
    }

    /// Stores `bytes` `offset` bytes past `pointer`, or gives the error `fault` makes of the
    /// address and the end of memory (FTEVM-12).
    pub(super) fn write_pointer(
        &mut self,
        pointer: i32,
        offset: i32,
        bytes: &[u8],
        fault: impl FnOnce(i32, u32) -> PointerFault,
    ) -> Result<(), RunError> {
        let address = pointer.wrapping_add(offset);
        if !self.write_fails(address, size_of_bytes(bytes.len())) {
            self.set_bytes(address.cast_unsigned(), bytes);
            return Ok(());
        }
        if self.write_temporary(pointer, offset, bytes).is_some() || address == DROPPED {
            return Ok(());
        }
        let used = self.end_of(address.cast_unsigned());
        Err(self.pointer_fault(fault(address, used)))
    }

    /// Stores `bytes` in the temporary string `pointer` names, which grows to hold them
    /// (FTEVM-12.4); `None` when it names none, or would grow past the most.
    fn write_temporary(&mut self, pointer: i32, offset: i32, bytes: &[u8]) -> Option<()> {
        let StringValue::Temporary = StringValue::of(pointer) else {
            return None;
        };
        let buffer = self.builtins.engine_buffer(pointer)?;
        let start = usize::try_from(offset).ok()?;
        let end = start.checked_add(bytes.len())?;
        if end >= buffer.len() {
            if end > TEMP_STRING_MOST {
                return None;
            }
            buffer.resize(end.checked_next_multiple_of(TEMP_STRING_ALIGN)?, 0);
        }
        buffer.get_mut(start..end)?.copy_from_slice(bytes);
        Some(())
    }

    /// The address in `pointer` when `slots` slots can be written there, for the opcodes that
    /// change a value in place: they write no temporary string and drop nothing (FTEVM-12.7).
    pub(super) fn writable(&self, pointer: i32, slots: u32) -> Result<u32, RunError> {
        if self.write_fails(pointer, slots.saturating_mul(SLOT_BYTES)) {
            return Err(self.pointer_fault(PointerFault::Write {
                address: pointer,
                used: self.end_of(pointer.cast_unsigned()),
            }));
        }
        Ok(pointer.cast_unsigned())
    }
}

/// A count of bytes as the C's `unsigned int`; every caller's is at most 12.
fn size_of_bytes(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

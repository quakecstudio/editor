// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_memalloc, PF_memrealloc, PF_memfree, PF_memcmp, PF_memcpy, PF_memfill8, PF_memptradd, PF_memstrsize
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/initlib.c, PR_PointerToNative_Resize, PR_PointerToNative_MoInvalidate, PF_memgetval, PF_memsetval, PR_memfree, PR_memrealloc

//! The builtins that take memory and read and write it through pointers (FTEBI-9).

use qc_vm::convert::{float_to_int, int_to_float};
use qc_vm::{HeapError, StringValue};

use super::super::parms::{PARM3, PARM4};
use super::{Call, Outcome};
use crate::error::BuiltinError;
use crate::fte::{Fault, FteError, Function};

/// The most bytes a program may ask for at once.
const LARGEST_BLOCK: i32 = 0x0100_0000;
/// The most bytes a temporary string grows to.
const LONGEST_TEMPORARY: usize = 1 << 20;
/// `sizeof(float)`, which a temporary string's size is a multiple of.
const WORD: usize = 4;
/// `sizeof(int)`, as `memgetval` counts it.
const WORD_BYTES: f32 = 4.0;
const MISALIGNED: i32 = 3;

/// Some bytes a pointer names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub pointer: i32,
    pub offset: i32,
    pub size: usize,
}

impl Span {
    /// The address FTE checks. The one it uses is the pointer's, without the offset (FTEBI-9.3).
    const fn checked_address(self) -> u32 {
        self.pointer.wrapping_add(self.offset).cast_unsigned()
    }
}

impl Call<'_, '_, '_> {
    /// Answers the functions of this module.
    pub(super) fn memory(&mut self, function: Function) -> Option<Outcome> {
        Some(match function {
            Function::Memalloc => self.memalloc(),
            Function::Memrealloc => self.memrealloc(),
            Function::Memfree => self.memfree(),
            Function::Memcmp => self.memcmp(),
            Function::Memcpy => self.memcpy(),
            Function::Memfill8 => self.memfill8(),
            Function::Memptradd => self.memptradd(),
            Function::Memstrsize => self.memstrsize(),
            Function::Memgetval => self.memgetval(),
            Function::Memsetval => self.memsetval(),
            _ => return None,
        })
    }

    /// `PR_PointerToNative_MoInvalidate`: the bytes a pointer names, `None` when they are not all
    /// there (FTEBI-9.2).
    pub fn read_span(&mut self, span: Span) -> Option<Vec<u8>> {
        if let StringValue::Temporary = StringValue::of(span.pointer) {
            let start = usize::try_from(span.offset).ok()?;
            let buffer = self.engine().strings.buffer(span.pointer)?;
            let end = start.checked_add(span.size)?;
            // `offset >= temp->size-datasize`: the last byte is out of reach.
            return (end < buffer.len())
                .then(|| buffer.get(start..end).map(<[u8]>::to_vec))
                .flatten();
        }
        let machine = self.context.machine_view();
        machine.read_memory(span.checked_address(), span.size)?;
        machine.read_memory(span.pointer.cast_unsigned(), span.size)
    }

    /// `PR_PointerToNative_Resize`, and the store: a temporary string grows to hold the bytes.
    /// `None` when there is no room.
    pub fn write_span(&mut self, pointer: i32, offset: i32, bytes: &[u8]) -> Option<()> {
        if let StringValue::Temporary = StringValue::of(pointer) {
            let start = usize::try_from(offset).ok()?;
            let end = start.checked_add(bytes.len())?;
            let buffer = self.engine().strings.buffer(pointer)?;
            if end >= buffer.len() {
                if end > LONGEST_TEMPORARY {
                    return None;
                }
                let size = end.checked_next_multiple_of(WORD)?.max(buffer.len());
                buffer.resize(size, 0);
            }
            buffer.get_mut(start..end)?.copy_from_slice(bytes);
            return Some(());
        }
        let span = Span {
            pointer,
            offset,
            size: bytes.len(),
        };
        let machine = self.context.machine();
        machine.read_memory(span.checked_address(), span.size)?;
        machine.write_memory(span.pointer.cast_unsigned(), bytes)
    }

    /// `PR_PointerToNative_Resize` alone: `None` when the bytes cannot all be written.
    pub fn make_room(&mut self, span: Span) -> Option<()> {
        if self.read_span(span).is_some() {
            return Some(());
        }
        if !self.has_room(span.pointer, span.size) {
            return None;
        }
        self.write_span(span.pointer, span.offset, &vec![0; span.size])
    }

    /// The address of a new block of `size` bytes, all 0.
    pub fn allocate(&mut self, size: i32) -> Option<i32> {
        // What `memfree` can free.
        let size = if size == 0 { 1 } else { size };
        let size = u32::try_from(size).ok().filter(|_| size <= LARGEST_BLOCK)?;
        Some(self.context.machine().allocate(size)?.cast_signed())
    }

    fn memalloc(&mut self) -> Outcome {
        let size = self.int(0)?;
        match self.allocate(size) {
            Some(address) => self.return_int(address),
            None => {
                self.return_int(0)?;
                self.fault(FteError::NoMemory {
                    builtin: "PF_memalloc",
                    size,
                })
            }
        }
    }

    fn memrealloc(&mut self) -> Outcome {
        let old = self.int(0)?.cast_unsigned();
        let size = match self.int(1)? {
            0 => 1,
            size => size,
        };
        let asked = u32::try_from(size).ok().filter(|_| size <= LARGEST_BLOCK);
        let address = match asked {
            Some(asked) => match self.context.machine().reallocate(old, asked) {
                Ok(address) => address,
                Err(error) => {
                    self.warn_of_block("PR_memrealloc", "PR_memrealloc", error, old);
                    None
                }
            },
            None => None,
        };
        match address {
            Some(address) => self.return_int(address.cast_signed()),
            None => {
                self.return_int(0)?;
                self.fault(FteError::NoMemory {
                    builtin: "PF_memrealloc",
                    size,
                })
            }
        }
    }

    pub(super) fn memfree(&mut self) -> Outcome {
        let address = self.int(0)?.cast_unsigned();
        if address != 0
            && let Err(error) = self.context.machine().free(address)
        {
            self.warn_of_block("PF_memfree", "PR_memfree", error, address);
        }
        Ok(())
    }

    /// FTE's messages name the function in two ways.
    fn warn_of_block(&mut self, range: &str, marker: &str, error: HeapError, address: u32) {
        let message = match error {
            HeapError::OutOfRange => {
                let end = self.context.machine_view().memory_end(address);
                format!("{range}: pointer invalid - out of range ({address:x} >= {end:x})\n")
            }
            HeapError::NotABlock => {
                format!("{marker}: pointer lacks marker - double-freed?\n")
            }
        };
        self.warn(&message);
    }

    /// `memcmp` and `memcpy`'s two pointers, each with the offset parameter `n` or 0.
    fn span(&mut self, pointer: u16, offset: u16, size: usize) -> Result<Span, BuiltinError> {
        Ok(Span {
            pointer: self.int(pointer)?,
            offset: if self.argc() > offset {
                self.int(offset)?
            } else {
                0
            },
            size,
        })
    }

    fn memcmp(&mut self) -> Outcome {
        let size = self.int(2)?;
        self.return_int(0)?;
        let Ok(size) = usize::try_from(size) else {
            return self.fault(FteError::Refused("PF_memcmp: invalid size\n"));
        };
        if size == 0 {
            return Ok(());
        }
        let (dst, src) = (self.span(0, PARM4, size)?, self.span(1, PARM3, size)?);
        let Some(dst) = self.read_span(dst) else {
            return self.fault(FteError::Refused("PF_memcmp: invalid dest\n"));
        };
        let Some(src) = self.read_span(src) else {
            return self.fault(FteError::Refused("PF_memcmp: invalid source\n"));
        };
        let differ = dst.iter().zip(&src).find(|(a, b)| a != b);
        let order = differ.map_or(0, |(a, b)| i32::from(*a).saturating_sub(i32::from(*b)));
        self.return_int(order)
    }

    fn memcpy(&mut self) -> Outcome {
        let asked = self.int(2)?;
        let Ok(size) = usize::try_from(asked) else {
            return self.fault(FteError::CopySize(asked));
        };
        if size == 0 {
            return Ok(());
        }
        let (dst, src) = (self.span(0, PARM4, size)?, self.span(1, PARM3, size)?);
        let refused = |end, span: Span| FteError::CopySpan {
            end,
            pointer: span.pointer,
            first: span.offset,
            last: span.offset.wrapping_add(asked).wrapping_sub(1),
        };
        // The destination is looked at first, so it grows whatever the source is.
        if self.make_room(dst).is_none() {
            return self.fault(refused("dest", dst));
        }
        let Some(bytes) = self.read_span(src) else {
            return self.fault(refused("source", src));
        };
        match self.write_span(dst.pointer, dst.offset, &bytes) {
            Some(()) => Ok(()),
            None => self.fault(refused("dest", dst)),
        }
    }

    fn memfill8(&mut self) -> Outcome {
        let (pointer, value, size) = (self.int(0)?, self.int(1)?, self.int(2)?);
        let offset = if self.argc() > PARM3 {
            self.int(PARM3)?
        } else {
            0
        };
        let [byte, ..] = value.to_le_bytes();
        // A size below 0 is more than any memory has.
        let filled = usize::try_from(size)
            .ok()
            .filter(|size| self.has_room(pointer, *size))
            .and_then(|size| self.write_span(pointer, offset, &vec![byte; size]));
        match filled {
            Some(()) => Ok(()),
            None => self.fault(FteError::Refused("PF_memfill8: invalid dest\n")),
        }
    }

    /// Whether `size` bytes could be at `pointer`, asked before they are made.
    pub(super) fn has_room(&self, pointer: i32, size: usize) -> bool {
        match StringValue::of(pointer) {
            StringValue::Temporary => size <= LONGEST_TEMPORARY,
            StringValue::Address | StringValue::Static => {
                let end = usize::try_from(
                    self.context
                        .machine_view()
                        .memory_end(pointer.cast_unsigned()),
                );
                end.is_ok_and(|end| size < end)
            }
        }
    }

    fn memptradd(&mut self) -> Outcome {
        let (pointer, given) = (self.int(0)?, self.float(1)?);
        let offset = float_to_int(given);
        #[expect(
            clippy::float_cmp,
            reason = "spec FTEBI-9.5: FTE compares the offset with its whole part exactly"
        )]
        if int_to_float(offset) != given {
            self.fault(FteError::Refused("PF_memptradd: non-integer offset\n"))?;
        }
        if offset & MISALIGNED != 0 {
            self.fault(FteError::Refused(
                "PF_memptradd: offset is not 32-bit aligned.\n",
            ))?;
        }
        if offset < 0 {
            self.fault(FteError::Refused(
                "PF_memptradd: special pointers cannot be offset.\n",
            ))?;
        }
        self.return_int(pointer.wrapping_add(offset))
    }

    fn memstrsize(&mut self) -> Outcome {
        let size = self.string(0)?.len();
        self.return_float(int_to_float(i32::try_from(size).unwrap_or(i32::MAX)))
    }

    /// The address `memgetval` and `memsetval` read and write: the pointer and as many words.
    fn word_address(&mut self, builtin: &'static str) -> Result<u32, BuiltinError> {
        let (pointer, offset) = (self.int(0)?, self.float(1)?);
        #[expect(
            clippy::float_cmp,
            reason = "spec FTEBI-9.6: FTE compares the offset with its whole part exactly"
        )]
        if offset != int_to_float(float_to_int(offset)) {
            self.warn(&format!("{builtin}: non-integer offset\n"));
        }
        // FTE adds as floats, which are exact for the low addresses that its memory has.
        let address = pointer.wrapping_add(float_to_int(offset * WORD_BYTES));
        let end = self
            .context
            .machine_view()
            .memory_end(address.cast_unsigned());
        let word = u32::try_from(address).ok().filter(|address| {
            let after = address.checked_add(u32::BITS.div_euclid(u8::BITS));
            after.is_some_and(|after| after < end)
        });
        let Some(word) = word else {
            let error = FteError::WordAddress { builtin };
            return Err(BuiltinError::Fte(Fault::Run(error)));
        };
        if address & MISALIGNED != 0 {
            self.warn(&format!(
                "PF_memgetval: misaligned pointer ({address:#x})\n"
            ));
        }
        Ok(word)
    }

    fn memgetval(&mut self) -> Outcome {
        let address = self.word_address("PF_memgetval")?;
        let bytes = self.context.machine_view().read_memory(address, WORD);
        let word = bytes.as_deref().and_then(<[u8]>::first_chunk).copied();
        self.return_int(i32::from_le_bytes(word.unwrap_or_default()))
    }

    fn memsetval(&mut self) -> Outcome {
        let address = self.word_address("PF_memsetval")?;
        let value = self.int(2)?;
        self.context
            .machine()
            .write_memory(address, &value.to_le_bytes());
        Ok(())
    }
}

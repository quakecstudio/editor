// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_exec.c, PR_ExecuteCode16, PR_ExecuteCode32

//! One statement: what each of FTE's opcodes does (FTEVM-6 to FTEVM-16).

use qc_edict::system::SysField;
use qc_progs::Op;
use qc_types::PROGS_VECTOR_SLOTS;

use super::FteRun;
use super::arithmetic::{Bitfield, divide, is_true};
use super::arrays::Element;
use super::fault::{FteFault, PointerFault};
use super::operand::{COMPONENTS, GlobalSlot, Value};
use super::program::FteStatement;
use super::switch::{Comparison, Switch};
use crate::convert::{
    double_to_float, double_to_long, double_to_ulong, float_to_int, float_to_uint, int_to_float,
};
use crate::error::{Divergence, RunError};
use crate::ops::{Control, NEXT, bool_slot};

/// The bits of a function value that are its number, `~0xff000000` (FTEVM-8.5).
const FUNCTION_BITS: u32 = 0x00FF_FFFF;

/// Bytes in a slot.
const SLOT_BYTES: i32 = 4;

/// Slots in a vector.
const VECTOR_SLOTS: u32 = 3;

/// Bytes in a short, `sizeof(short)`.
const SHORT_BYTES: i32 = 2;

impl FteRun<'_, '_> {
    /// `c = f (a, b)`: both operands are read before the result is written.
    fn binary<A: Value, B: Value, C: Value>(
        &mut self,
        st: &FteStatement,
        f: impl Fn(A, B) -> C,
    ) -> Result<Control, RunError> {
        let value = f(self.read(st.a)?, self.read(st.b)?);
        self.write(st.c, value)?;
        Ok(NEXT)
    }

    /// `c = f (a)`.
    fn unary<A: Value, C: Value>(
        &mut self,
        st: &FteStatement,
        f: impl Fn(A) -> C,
    ) -> Result<Control, RunError> {
        let value = f(self.read(st.a)?);
        self.write(st.c, value)?;
        Ok(NEXT)
    }

    /// `(float)(f (a, b))`: a comparison that writes 1.0 or 0.0 (FTEVM-8.2).
    fn test_float<A: Value, B: Value>(
        &mut self,
        st: &FteStatement,
        f: impl Fn(A, B) -> bool,
    ) -> Result<Control, RunError> {
        let result = f(self.read(st.a)?, self.read(st.b)?);
        self.set_slot(st.c, bool_slot(result))?;
        Ok(NEXT)
    }

    /// `(int)(f (a, b))`: a comparison that writes the whole number 1 or 0 (FTEVM-8.3).
    fn test<A: Value, B: Value>(
        &mut self,
        st: &FteStatement,
        f: impl Fn(A, B) -> bool,
    ) -> Result<Control, RunError> {
        self.binary(st, |a, b| i32::from(f(a, b)))
    }

    /// `b = f (b, a)` (FTEVM-9.3).
    fn change(
        &mut self,
        st: &FteStatement,
        f: impl Fn(f32, f32) -> f32,
    ) -> Result<Control, RunError> {
        let value = f(self.read(st.b)?, self.read(st.a)?);
        self.write(st.b, value)?;
        Ok(NEXT)
    }

    /// `b[i] = f (b[i], a[i])` (FTEVM-9.3).
    fn change_vector(
        &mut self,
        st: &FteStatement,
        f: impl Fn(f32, f32) -> f32,
    ) -> Result<Control, RunError> {
        self.vector(st.b, |run, i| {
            Ok(f(run.component(st.b, i)?, run.component(st.a, i)?))
        })?;
        Ok(NEXT)
    }

    /// `*b = f (*b, a)`, through a pointer (FTEVM-12.7); gives what it stored.
    fn change_pointed(
        &mut self,
        st: &FteStatement,
        f: impl Fn(f32, f32) -> f32,
    ) -> Result<f32, RunError> {
        let address = self.writable(self.read(st.b)?, 1)?;
        let value = f(f32::from_le_bytes(self.bytes(address)), self.read(st.a)?);
        self.set_bytes(address, &value.to_le_bytes());
        Ok(value)
    }

    /// Sets each component of the vector b points to, to `f` of it and of `operand` for that
    /// component, and c to the same (FTEVM-12.7).
    fn change_pointed_vector(
        &mut self,
        st: &FteStatement,
        operand: impl Fn(&Self, i32) -> Result<f32, RunError>,
        f: impl Fn(f32, f32) -> f32,
    ) -> Result<Control, RunError> {
        let start = self.writable(self.read(st.b)?, VECTOR_SLOTS)?;
        for (i, address) in COMPONENTS
            .into_iter()
            .zip((start..).step_by(size_of::<f32>()))
        {
            let value = f(f32::from_le_bytes(self.bytes(address)), operand(self, i)?);
            self.set_bytes(address, &value.to_le_bytes());
            self.write(st.c.past(i), value)?;
        }
        Ok(NEXT)
    }

    /// `c = f (*(a + b*size))`: `N` bytes through a pointer as a whole number (FTEVM-11).
    fn load_small<const N: usize>(
        &mut self,
        st: &FteStatement,
        size: i32,
        f: impl Fn([u8; N]) -> i32,
    ) -> Result<Control, RunError> {
        let offset = self.read::<i32>(st.b)?.wrapping_mul(size);
        let bytes = self.read_pointer(self.read(st.a)?, offset, |address| {
            PointerFault::SmallRead { address }
        })?;
        self.write(st.c, f(bytes))?;
        Ok(NEXT)
    }

    /// `c = *(a + b*4)`: slots through a pointer (FTEVM-11.4).
    fn load_pointed<const N: usize>(&mut self, st: &FteStatement) -> Result<Control, RunError> {
        let offset = self.read::<i32>(st.b)?.wrapping_mul(SLOT_BYTES);
        let bytes: [u8; N] = self.read_pointer(self.read(st.a)?, offset, |address| {
            PointerFault::Read { address }
        })?;
        let (slots, _) = bytes.as_chunks();
        for (slot, i) in slots.iter().zip(0..) {
            self.write(st.c.past(i), i32::from_le_bytes(*slot))?;
        }
        Ok(NEXT)
    }

    /// `*(b + c*size) = bytes`: a store through a pointer (FTEVM-12).
    fn store_pointed(
        &mut self,
        st: &FteStatement,
        size: i32,
        bytes: &[u8],
        fault: impl FnOnce(i32, u32) -> PointerFault,
    ) -> Result<Control, RunError> {
        let offset = self.read::<i32>(st.c)?.wrapping_mul(size);
        self.write_pointer(self.read(st.b)?, offset, bytes, fault)?;
        Ok(NEXT)
    }

    /// A jump of as many statements as the operand `by` says (FTEVM-14.1).
    const fn jump(&self, by: GlobalSlot) -> Control {
        Control::Jump(self.machine.xstatement.wrapping_add(by.number()))
    }

    /// `OP_IF_*` and `OP_IFNOT_*` on the bits of a (FTEVM-14.2), which count whether they jump
    /// or not.
    fn branch(
        &mut self,
        st: &FteStatement,
        taken: impl Fn(u32) -> bool,
    ) -> Result<Control, RunError> {
        self.count_runaway()?;
        let taken = taken(self.slot(st.a)?.bits());
        Ok(if taken { self.jump(st.b) } else { NEXT })
    }

    /// Whether a is a string at all, which `OP_IF_S` and `OP_IFNOT_S` jump on (FTEVM-14.3): an
    /// empty one is, and so is a value that names none, with a warning, since
    /// `PR_StringToNative` never gives a null pointer.
    fn has_string(&mut self, st: &FteStatement) -> Result<bool, RunError> {
        self.count_runaway()?;
        let value = self.read(st.a)?;
        if value != 0 {
            self.is_string(value);
        }
        Ok(value != 0)
    }

    /// `OP_SWITCH_*` (FTEVM-14.4): a jump that says what the cases after it compare.
    fn switch(&mut self, st: &FteStatement, comparison: Comparison) -> Result<Control, RunError> {
        self.switch = Switch {
            slot: st.a,
            comparison,
        };
        self.count_runaway()?;
        Ok(self.jump(st.b))
    }

    /// A 64-bit division, and this specification's error for one that stops the C program
    /// (FTEVM-18.3).
    fn divide_long<V: Value>(
        &mut self,
        st: &FteStatement,
        f: impl Fn(V, V) -> Option<V>,
    ) -> Result<Control, RunError> {
        let quotient = f(self.read(st.a)?, self.read(st.b)?);
        let quotient = quotient.ok_or_else(|| self.divergence(Divergence::LongDivision))?;
        self.write(st.c, quotient)?;
        Ok(NEXT)
    }

    /// The `safeswitch` of `execloop.h`: one case for each opcode, in the order of
    /// `docs/spec/fte-vm.md`.
    #[expect(
        clippy::too_many_lines,
        reason = "one arm for each of FTE's opcodes, as execloop.h has one case for each"
    )]
    #[expect(
        clippy::float_cmp,
        reason = "spec FTEVM-8.4: FTE's comparisons of floats and doubles are exact"
    )]
    #[expect(
        clippy::cast_precision_loss,
        reason = "spec FTEVM-7.4: C rounds a 64-bit number to the nearest float or double, which `as` does"
    )]
    pub(super) fn execute(&mut self, op: Op, st: &FteStatement) -> Result<Control, RunError> {
        match op {
            // FTEVM-6: floats, vectors and whole numbers.
            Op::AddF => self.binary(st, |a: f32, b: f32| a + b),
            Op::SubF => self.binary(st, |a: f32, b: f32| a - b),
            Op::MulF => self.binary(st, |a: f32, b: f32| a * b),
            Op::DivF => self.binary(st, |a: f32, b: f32| a / b),
            Op::AddV => {
                self.vector(st.c, |run, i| {
                    Ok(run.component(st.a, i)? + run.component(st.b, i)?)
                })?;
                Ok(NEXT)
            }
            Op::SubV => {
                self.vector(st.c, |run, i| {
                    Ok(run.component(st.a, i)? - run.component(st.b, i)?)
                })?;
                Ok(NEXT)
            }
            Op::MulV => {
                let ([ax, ay, az], [bx, by, bz]) =
                    (self.read_vector(st.a)?, self.read_vector(st.b)?);
                self.write(st.c, ax * bx + ay * by + az * bz)?;
                Ok(NEXT)
            }
            Op::MulFv => {
                let a: f32 = self.read(st.a)?;
                self.vector(st.c, |run, i| Ok(a * run.component(st.b, i)?))?;
                Ok(NEXT)
            }
            Op::MulVf => {
                let b: f32 = self.read(st.b)?;
                self.vector(st.c, |run, i| Ok(b * run.component(st.a, i)?))?;
                Ok(NEXT)
            }
            Op::DivVf => {
                let b: f32 = self.read(st.b)?;
                self.vector(st.c, |run, i| Ok(run.component(st.a, i)? / b))?;
                Ok(NEXT)
            }
            Op::MulIv => {
                let a = int_to_float(self.read(st.a)?);
                self.vector(st.c, |run, i| Ok(a * run.component(st.b, i)?))?;
                Ok(NEXT)
            }
            Op::MulVi => {
                let b = int_to_float(self.read(st.b)?);
                self.vector(st.c, |run, i| Ok(run.component(st.a, i)? * b))?;
                Ok(NEXT)
            }
            Op::AddI => self.binary(st, i32::wrapping_add),
            Op::SubI | Op::SubS => self.binary(st, i32::wrapping_sub),
            Op::MulI => self.binary(st, i32::wrapping_mul),
            Op::DivI => self.binary(st, divide),
            Op::DivU => self.binary(st, |a: u32, b: u32| a.checked_div(b).unwrap_or(0)),
            Op::AddFi => self.binary(st, |a: f32, b: i32| a + int_to_float(b)),
            Op::AddIf => self.binary(st, |a: i32, b: f32| int_to_float(a) + b),
            Op::SubFi => self.binary(st, |a: f32, b: i32| a - int_to_float(b)),
            Op::SubIf => self.binary(st, |a: i32, b: f32| int_to_float(a) - b),
            Op::MulFi => self.binary(st, |a: f32, b: i32| a * int_to_float(b)),
            Op::MulIf => self.binary(st, |a: i32, b: f32| int_to_float(a) * b),
            Op::DivFi => self.binary(st, |a: f32, b: i32| a / int_to_float(b)),
            Op::DivIf => self.binary(st, |a: i32, b: f32| int_to_float(a) / b),
            Op::AddSf => self.binary(st, |a: i32, b: f32| a.wrapping_add(float_to_int(b))),
            Op::AddPiw => self.binary(st, Self::slots_past),

            // FTEVM-6: bits.
            Op::BitandF => self.binary(st, |a, b| int_to_float(float_to_int(a) & float_to_int(b))),
            Op::BitorF => self.binary(st, |a, b| int_to_float(float_to_int(a) | float_to_int(b))),
            Op::BitandI => self.binary(st, |a: i32, b: i32| a & b),
            Op::BitorI => self.binary(st, |a: i32, b: i32| a | b),
            Op::BitxorI => self.binary(st, |a: i32, b: i32| a ^ b),
            Op::BitandIf => self.binary(st, |a: i32, b: f32| a & float_to_int(b)),
            Op::BitorIf => self.binary(st, |a: i32, b: f32| a | float_to_int(b)),
            Op::BitandFi => self.binary(st, |a: f32, b: i32| float_to_int(a) & b),
            Op::BitorFi => self.binary(st, |a: f32, b: i32| float_to_int(a) | b),
            Op::LshiftI => self.binary(st, i32::wrapping_shl),
            Op::RshiftI => self.binary(st, i32::wrapping_shr),
            Op::RshiftU => self.binary(st, u32::wrapping_shr),
            Op::BitextendI => {
                self.binary(st, |a: i32, b: u32| Bitfield::unpack(b).extend_signed(a))
            }
            Op::BitextendU => self.binary(st, |a: u32, b: u32| Bitfield::unpack(b).extend(a)),
            Op::BitcopyI => {
                let into = self.read(st.c)?;
                self.binary(st, |a: u32, b: u32| Bitfield::unpack(b).insert(a, into))
            }

            // FTEVM-7: 64-bit whole numbers, doubles, and changing one kind to another.
            Op::AddI64 => self.binary(st, i64::wrapping_add),
            Op::SubI64 => self.binary(st, i64::wrapping_sub),
            Op::MulI64 => self.binary(st, i64::wrapping_mul),
            Op::DivI64 => self.divide_long(st, i64::checked_div),
            Op::DivU64 => self.divide_long(st, u64::checked_div),
            Op::BitandI64 => self.binary(st, |a: i64, b: i64| a & b),
            Op::BitorI64 => self.binary(st, |a: i64, b: i64| a | b),
            Op::BitxorI64 => self.binary(st, |a: i64, b: i64| a ^ b),
            Op::LshiftI64i => self.binary(st, i64::wrapping_shl),
            Op::RshiftI64i => self.binary(st, i64::wrapping_shr),
            Op::RshiftU64i => self.binary(st, u64::wrapping_shr),
            Op::AddD => self.binary(st, |a: f64, b: f64| a + b),
            Op::SubD => self.binary(st, |a: f64, b: f64| a - b),
            Op::MulD => self.binary(st, |a: f64, b: f64| a * b),
            Op::DivD => self.binary(st, |a: f64, b: f64| a / b),
            Op::ConvItof => self.unary(st, int_to_float),
            Op::ConvFtoi => self.unary(st, float_to_int),
            Op::ConvUf => self.unary(st, |a: u32| a as f32),
            Op::ConvFu => self.unary(st, float_to_uint),
            Op::ConvUi64 => self.unary(st, |a: u32| i64::from(a)),
            Op::ConvIi64 => self.unary(st, |a: i32| i64::from(a)),
            Op::ConvI64i => self.unary(st, qc_types::c_int),
            Op::ConvFd => self.unary(st, |a: f32| f64::from(a)),
            Op::ConvDf => self.unary(st, double_to_float),
            Op::ConvI64f => self.unary(st, |a: i64| a as f32),
            Op::ConvFi64 => self.unary(st, |a: f32| double_to_long(f64::from(a))),
            Op::ConvI64d => self.unary(st, |a: i64| a as f64),
            Op::ConvDi64 => self.unary(st, double_to_long),
            Op::ConvU64d => self.unary(st, |a: u64| a as f64),
            Op::ConvDu64 => self.unary(st, double_to_ulong),
            Op::ConvU64f => self.unary(st, |a: u64| a as f32),
            Op::ConvFu64 => self.unary(st, |a: f32| double_to_ulong(f64::from(a))),

            // FTEVM-8: comparisons and logic that write a float.
            Op::EqF => self.test_float(st, |a: f32, b: f32| a == b),
            Op::NeF => self.test_float(st, |a: f32, b: f32| a != b),
            Op::LeF => self.test_float(st, |a: f32, b: f32| a <= b),
            Op::GeF => self.test_float(st, |a: f32, b: f32| a >= b),
            Op::LtF => self.test_float(st, |a: f32, b: f32| a < b),
            Op::GtF => self.test_float(st, |a: f32, b: f32| a > b),
            Op::EqE | Op::EqFnc => self.test_float(st, |a: i32, b: i32| a == b),
            Op::NeE | Op::NeFnc => self.test_float(st, |a: i32, b: i32| a != b),
            Op::AndF => self.test_float(st, |a, b| is_true(a) && is_true(b)),
            Op::OrF => self.test_float(st, |a, b| is_true(a) || is_true(b)),
            Op::EqV => {
                let same = self.read_vector(st.a)? == self.read_vector(st.b)?;
                self.set_slot(st.c, bool_slot(same))?;
                Ok(NEXT)
            }
            Op::NeV => {
                let same = self.read_vector(st.a)? == self.read_vector(st.b)?;
                self.set_slot(st.c, bool_slot(!same))?;
                Ok(NEXT)
            }
            Op::EqS => {
                let (a, b) = (self.read(st.a)?, self.read(st.b)?);
                let same = self.compare_strings(a, b) == 0;
                self.set_slot(st.c, bool_slot(same))?;
                Ok(NEXT)
            }
            Op::NeS => {
                let (a, b) = (self.read(st.a)?, self.read(st.b)?);
                let order = self.compare_strings(a, b);
                self.write(st.c, int_to_float(order))?;
                Ok(NEXT)
            }
            Op::NotF => {
                let value = !is_true(self.read(st.a)?);
                self.set_slot(st.c, bool_slot(value))?;
                Ok(NEXT)
            }
            Op::NotV => {
                let value = self.read_vector(st.a)? == [0.0; PROGS_VECTOR_SLOTS];
                self.set_slot(st.c, bool_slot(value))?;
                Ok(NEXT)
            }
            Op::NotS => {
                let string = self.read(st.a)?;
                let value = self.not_string(string);
                self.set_slot(st.c, bool_slot(value))?;
                Ok(NEXT)
            }
            Op::NotEnt => {
                let value = self.read::<i32>(st.a)? == 0;
                self.set_slot(st.c, bool_slot(value))?;
                Ok(NEXT)
            }
            Op::NotFnc => {
                let value = self.read::<u32>(st.a)? & FUNCTION_BITS == 0;
                self.set_slot(st.c, bool_slot(value))?;
                Ok(NEXT)
            }

            // FTEVM-8: comparisons and logic that write a whole number.
            Op::EqI => self.test(st, |a: i32, b: i32| a == b),
            Op::NeI => self.test(st, |a: i32, b: i32| a != b),
            Op::LeI => self.test(st, |a: i32, b: i32| a <= b),
            Op::GeI => self.test(st, |a: i32, b: i32| a >= b),
            Op::LtI => self.test(st, |a: i32, b: i32| a < b),
            Op::GtI => self.test(st, |a: i32, b: i32| a > b),
            Op::LeU => self.test(st, |a: u32, b: u32| a <= b),
            Op::LtU => self.test(st, |a: u32, b: u32| a < b),
            Op::EqIf => self.test(st, |a: i32, b: f32| int_to_float(a) == b),
            Op::NeIf => self.test(st, |a: i32, b: f32| int_to_float(a) != b),
            Op::LeIf => self.test(st, |a: i32, b: f32| int_to_float(a) <= b),
            Op::GeIf => self.test(st, |a: i32, b: f32| int_to_float(a) >= b),
            Op::LtIf => self.test(st, |a: i32, b: f32| int_to_float(a) < b),
            Op::GtIf => self.test(st, |a: i32, b: f32| int_to_float(a) > b),
            Op::EqFi => self.test(st, |a: f32, b: i32| a == int_to_float(b)),
            Op::NeFi => self.test(st, |a: f32, b: i32| a != int_to_float(b)),
            Op::LeFi => self.test(st, |a: f32, b: i32| a <= int_to_float(b)),
            Op::GeFi => self.test(st, |a: f32, b: i32| a >= int_to_float(b)),
            Op::LtFi => self.test(st, |a: f32, b: i32| a < int_to_float(b)),
            Op::GtFi => self.test(st, |a: f32, b: i32| a > int_to_float(b)),
            Op::AndI => self.test(st, |a: i32, b: i32| a != 0 && b != 0),
            Op::OrI => self.test(st, |a: i32, b: i32| a != 0 || b != 0),
            Op::AndIf => self.test(st, |a: i32, b: f32| a != 0 && b != 0.0),
            Op::OrIf => self.test(st, |a: i32, b: f32| a != 0 || b != 0.0),
            Op::AndFi => self.test(st, |a: f32, b: i32| a != 0.0 && b != 0),
            Op::OrFi => self.test(st, |a: f32, b: i32| a != 0.0 || b != 0),
            Op::NotI => self.unary(st, |a: i32| i32::from(a == 0)),
            Op::LeI64 => self.test(st, |a: i64, b: i64| a <= b),
            Op::LtI64 => self.test(st, |a: i64, b: i64| a < b),
            Op::EqI64 => self.test(st, |a: i64, b: i64| a == b),
            Op::NeI64 => self.test(st, |a: i64, b: i64| a != b),
            Op::LeU64 => self.test(st, |a: u64, b: u64| a <= b),
            Op::LtU64 => self.test(st, |a: u64, b: u64| a < b),
            Op::LeD => self.test(st, |a: f64, b: f64| a <= b),
            Op::LtD => self.test(st, |a: f64, b: f64| a < b),
            Op::EqD => self.test(st, |a: f64, b: f64| a == b),
            Op::NeD => self.test(st, |a: f64, b: f64| a != b),

            // FTEVM-9: stores to a global, and changing one in place.
            Op::StoreF
            | Op::StoreEnt
            | Op::StoreFld
            | Op::StoreS
            | Op::StoreI
            | Op::StoreFnc
            | Op::StoreP => {
                let value = self.slot(st.a)?;
                self.set_slot(st.b, value)?;
                Ok(NEXT)
            }
            Op::StoreV => {
                self.copy_vector(st.a, st.b)?;
                Ok(NEXT)
            }
            Op::StoreI64 => {
                let value: u64 = self.read(st.a)?;
                self.write(st.b, value)?;
                Ok(NEXT)
            }
            Op::StoreIf => {
                let value = int_to_float(self.read(st.a)?);
                self.write(st.b, value)?;
                Ok(NEXT)
            }
            Op::StoreFi => {
                let value = float_to_int(self.read(st.a)?);
                self.write(st.b, value)?;
                Ok(NEXT)
            }
            Op::MulstoreF => self.change(st, |b, a| b * a),
            Op::DivstoreF => self.change(st, |b, a| b / a),
            Op::AddstoreF => self.change(st, |b, a| b + a),
            Op::SubstoreF => self.change(st, |b, a| b - a),
            Op::BitsetstoreF => self.change(st, set_bits),
            Op::BitclrstoreF => self.change(st, clear_bits),
            Op::AddstoreV => self.change_vector(st, |b, a| b + a),
            Op::SubstoreV => self.change_vector(st, |b, a| b - a),
            Op::MulstoreVf => {
                let a: f32 = self.read(st.a)?;
                self.vector(st.b, |run, i| Ok(run.component(st.b, i)? * a))?;
                Ok(NEXT)
            }

            // FTEVM-10: entity fields.
            Op::LoadF
            | Op::LoadS
            | Op::LoadEnt
            | Op::LoadFld
            | Op::LoadFnc
            | Op::LoadI
            | Op::LoadP => {
                self.load_field(st, Element::Slot)?;
                Ok(NEXT)
            }
            Op::LoadI64 => {
                self.load_field(st, Element::Long)?;
                Ok(NEXT)
            }
            Op::LoadV => {
                self.load_field(st, Element::Vector)?;
                Ok(NEXT)
            }
            Op::StorefF | Op::StorefI | Op::StorefS => {
                self.store_field(st, Element::Slot)?;
                Ok(NEXT)
            }
            Op::StorefI64 => {
                self.store_field(st, Element::Long)?;
                Ok(NEXT)
            }
            Op::StorefV => {
                self.store_field(st, Element::Vector)?;
                Ok(NEXT)
            }
            Op::Address => {
                self.field_pointer(st)?;
                Ok(NEXT)
            }

            // FTEVM-11: loads through a pointer.
            Op::LoadpF | Op::LoadpS | Op::LoadpEnt | Op::LoadpFld | Op::LoadpFnc | Op::LoadpI => {
                self.load_pointed::<{ size_of::<i32>() }>(st)
            }
            Op::LoadpI64 => self.load_pointed::<{ size_of::<i64>() }>(st),
            Op::LoadpV => self.load_pointed::<{ size_of::<[f32; 3]>() }>(st),
            Op::LoadpU8 => self.load_small(st, 1, |[byte]| i32::from(byte)),
            Op::LoadpI8 => self.load_small(st, 1, |bytes| i32::from(i8::from_le_bytes(bytes))),
            Op::LoadpU16 => self.load_small(st, SHORT_BYTES, |bytes| {
                i32::from(u16::from_le_bytes(bytes))
            }),
            Op::LoadpI16 => self.load_small(st, SHORT_BYTES, |bytes| {
                i32::from(i16::from_le_bytes(bytes))
            }),
            Op::LoadpC => {
                let offset = float_to_int(self.read(st.b)?);
                let [byte] = self.read_pointer(self.read(st.a)?, offset, |address| {
                    PointerFault::SmallRead { address }
                })?;
                self.write(st.c, f32::from(byte))?;
                Ok(NEXT)
            }
            Op::LoadpItof => {
                let bytes = self.read_converted(self.read(st.a)?)?;
                self.write(st.c, int_to_float(i32::from_le_bytes(bytes)))?;
                Ok(NEXT)
            }
            Op::LoadpFtoi => {
                let bytes = self.read_converted(self.read(st.a)?)?;
                self.write(st.c, float_to_int(f32::from_le_bytes(bytes)))?;
                Ok(NEXT)
            }

            // FTEVM-12: stores through a pointer, and changing what one names.
            Op::StorepF
            | Op::StorepS
            | Op::StorepEnt
            | Op::StorepFld
            | Op::StorepFnc
            | Op::StorepI => {
                let bytes = self.slot(st.a)?.to_le_bytes();
                self.store_pointed(st, SLOT_BYTES, &bytes, PointerFault::slot_write)
            }
            Op::StorepI64 => {
                let bytes = self.read::<u64>(st.a)?.to_le_bytes();
                self.store_pointed(st, SLOT_BYTES, &bytes, PointerFault::slot_write)
            }
            Op::StorepV => {
                let vector = self.read_vector(st.a)?.map(f32::to_le_bytes);
                self.store_pointed(st, SLOT_BYTES, vector.as_flattened(), |address, used| {
                    PointerFault::Write { address, used }
                })
            }
            Op::StorepC => {
                let [byte, ..] = float_to_int(self.read(st.a)?).to_le_bytes();
                self.store_pointed(st, 1, &[byte], |address, used| PointerFault::Write {
                    address,
                    used,
                })
            }
            Op::StorepI8 => {
                let [byte, ..] = self.slot(st.a)?.to_le_bytes();
                self.store_pointed(st, 1, &[byte], |address, used| PointerFault::Write {
                    address,
                    used,
                })
            }
            Op::StorepI16 => {
                let [low, high, ..] = self.slot(st.a)?.to_le_bytes();
                self.store_pointed(st, SHORT_BYTES, &[low, high], |address, used| {
                    PointerFault::Write { address, used }
                })
            }
            Op::StorepIf => {
                let bytes = int_to_float(self.read(st.a)?).to_le_bytes();
                self.store_pointed(st, SLOT_BYTES, &bytes, |_, _| PointerFault::ConvertedWrite)
            }
            Op::StorepFi => {
                let bytes = float_to_int(self.read(st.a)?).to_le_bytes();
                self.store_pointed(st, SLOT_BYTES, &bytes, |_, _| PointerFault::ConvertedWrite)
            }
            Op::MulstorepF => {
                let value = self.change_pointed(st, |b, a| b * a)?;
                self.write(st.c, value)?;
                Ok(NEXT)
            }
            Op::DivstorepF => {
                let value = self.change_pointed(st, |b, a| b / a)?;
                self.write(st.c, value)?;
                Ok(NEXT)
            }
            Op::AddstorepF => {
                let value = self.change_pointed(st, |b, a| b + a)?;
                self.write(st.c, value)?;
                Ok(NEXT)
            }
            Op::SubstorepF => {
                let value = self.change_pointed(st, |b, a| b - a)?;
                self.write(st.c, value)?;
                Ok(NEXT)
            }
            Op::BitsetstorepF => {
                self.change_pointed(st, set_bits)?;
                Ok(NEXT)
            }
            Op::BitclrstorepF => {
                self.change_pointed(st, clear_bits)?;
                Ok(NEXT)
            }
            Op::MulstorepVf => {
                let a: f32 = self.read(st.a)?;
                self.change_pointed_vector(st, |_, _| Ok(a), |b, a| b * a)
            }
            Op::AddstorepV => {
                self.change_pointed_vector(st, |run, i| run.component(st.a, i), |b, a| b + a)
            }
            Op::SubstorepV => {
                self.change_pointed_vector(st, |run, i| run.component(st.a, i), |b, a| b - a)
            }

            // FTEVM-13: arrays of globals, and memory a function takes.
            Op::Globaladdress => {
                let address = self.global_address(st.a, self.read(st.b)?);
                self.write(st.c, address)?;
                Ok(NEXT)
            }
            Op::LoadaF | Op::LoadaS | Op::LoadaEnt | Op::LoadaFld | Op::LoadaFnc | Op::LoadaI => {
                self.load_array(st, Element::Slot)?;
                Ok(NEXT)
            }
            Op::LoadaI64 => {
                self.load_array(st, Element::Long)?;
                Ok(NEXT)
            }
            Op::LoadaV => {
                self.load_array(st, Element::Vector)?;
                Ok(NEXT)
            }
            Op::GloadI | Op::GloadF | Op::GloadFld | Op::GloadEnt | Op::GloadS | Op::GloadFnc => {
                self.load_global(st, Element::Slot)?;
                Ok(NEXT)
            }
            Op::GloadV => {
                self.load_global(st, Element::Vector)?;
                Ok(NEXT)
            }
            Op::GstorepI
            | Op::GstorepF
            | Op::GstorepEnt
            | Op::GstorepFld
            | Op::GstorepS
            | Op::GstorepFnc => {
                self.store_global(st, Element::Slot)?;
                Ok(NEXT)
            }
            Op::GstorepV => {
                self.store_global(st, Element::Vector)?;
                Ok(NEXT)
            }
            Op::FetchGblF | Op::FetchGblS | Op::FetchGblE | Op::FetchGblFnc => {
                self.fetch_global(st, Element::Slot)?;
                Ok(NEXT)
            }
            Op::FetchGblV => {
                self.fetch_global(st, Element::Vector)?;
                Ok(NEXT)
            }
            Op::Gaddress => Err(self.fault(FteFault::GlobalAddress {
                function: self.function_name(),
            })),
            Op::Boundcheck => {
                self.bound_check(st)?;
                Ok(NEXT)
            }
            Op::Push => {
                self.push(st)?;
                Ok(NEXT)
            }

            // FTEVM-14: jumps and switches.
            Op::Goto => {
                self.count_runaway()?;
                Ok(self.jump(st.a))
            }
            Op::IfI => self.branch(st, |bits| bits != 0),
            Op::IfnotI => self.branch(st, |bits| bits == 0),
            Op::IfS => {
                let given = self.has_string(st)?;
                Ok(if given { self.jump(st.b) } else { NEXT })
            }
            Op::IfnotS => {
                let given = self.has_string(st)?;
                Ok(if !given { self.jump(st.b) } else { NEXT })
            }
            Op::IfF => self.branch(st, is_true),
            Op::IfnotF => self.branch(st, |bits| !is_true(bits)),
            Op::SwitchF => self.switch(st, Comparison::Float),
            Op::SwitchV => self.switch(st, Comparison::Vector),
            Op::SwitchS => self.switch(st, Comparison::String),
            Op::SwitchE | Op::SwitchFnc | Op::SwitchI => self.switch(st, Comparison::Whole),
            Op::Case => {
                let taken = self.case_matches(st)?;
                if taken {
                    self.count_runaway()?;
                }
                Ok(if taken { self.jump(st.b) } else { NEXT })
            }
            Op::Caserange => {
                let taken = self.case_range_matches(st)?;
                if taken {
                    self.count_runaway()?;
                }
                Ok(if taken { self.jump(st.c) } else { NEXT })
            }

            // FTEVM-15: calls and returns.
            Op::Call0
            | Op::Call1
            | Op::Call2
            | Op::Call3
            | Op::Call4
            | Op::Call5
            | Op::Call6
            | Op::Call7
            | Op::Call8
            | Op::Call1h
            | Op::Call2h
            | Op::Call3h
            | Op::Call4h
            | Op::Call5h
            | Op::Call6h
            | Op::Call7h
            | Op::Call8h => self.call(op, st),
            Op::Done | Op::Return => self.done(st),

            // FTEVM-16: frames, think times and random numbers.
            Op::State => {
                self.state(st)?;
                Ok(NEXT)
            }
            Op::Cstate => {
                self.cycle_state(st, SysField::Frame)?;
                Ok(NEXT)
            }
            Op::Cwstate => {
                self.cycle_state(st, SysField::Weaponframe)?;
                Ok(NEXT)
            }
            Op::Thinktime => {
                self.think_time(st)?;
                Ok(NEXT)
            }
            Op::Rand0 => {
                self.random(st.c, |_, random| Ok(random))?;
                Ok(NEXT)
            }
            Op::Rand1 => {
                self.random(st.c, |run, random| Ok(random * run.read::<f32>(st.a)?))?;
                Ok(NEXT)
            }
            Op::Rand2 => {
                self.random(st.c, |run, random| {
                    let (a, b): (f32, f32) = (run.read(st.a)?, run.read(st.b)?);
                    Ok(a + random * (b - a))
                })?;
                Ok(NEXT)
            }
            Op::Randv0 => {
                self.random_vector(st.c, |_, _, random| Ok(random))?;
                Ok(NEXT)
            }
            Op::Randv1 => {
                self.random_vector(st.c, |run, i, random| Ok(random * run.component(st.a, i)?))?;
                Ok(NEXT)
            }
            Op::Randv2 => {
                self.random_vector(st.c, |run, i, random| {
                    let (a, b) = (run.component(st.a, i)?, run.component(st.b, i)?);
                    Ok(a + random * (b - a))
                })?;
                Ok(NEXT)
            }

            // FTEVM-3.2: `case OP_UNUSED: case OP_POP:` and every internal opcode.
            _ => Err(self.fault(FteFault::BadOpcode { opcode: st.stored })),
        }
    }
}

/// `(int)b | (int)a` as a float.
fn set_bits(b: f32, a: f32) -> f32 {
    int_to_float(float_to_int(b) | float_to_int(a))
}

/// `(int)b & ~(int)a` as a float.
fn clear_bits(b: f32, a: f32) -> f32 {
    int_to_float(float_to_int(b) & !float_to_int(a))
}

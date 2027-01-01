// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_StatementFlags

//! Operators: the statement each emits, folded when its operands are constants and emulated where
//! the target lacks its opcode.

use qc_preproc::FteFlag;
use qc_progs::Op;
use qc_sema::tree::{Constant, Expr, Kind, Node, UnaryOp};
use qc_sema::{
    CScalar, DefId, DefKind, Emulation, Etype, Folded, Opcode, SimpleType, Type, emulation, fold,
};

use super::Fteqcc;
use super::call_value::CallValue;
use super::constants::{Val, float_immediate, int_value, uint_value};
use super::gap::{Gap, Lowered};
use super::logic::{LOGIC, Taken};
use super::opcodes::integer_shift;
use super::packed::BYTE_MASK;
use super::sizes::{BYTE_BITS, SHORT_BITS, VECTOR_COMPONENTS, VECTOR_WORDS, WORD_BITS, WORD_BYTES};
use crate::Internal;
use crate::ir::{BodyStatement, Effect, Name};

/// An integer's sign bit, the bias that makes an unsigned comparison a signed one (FTEF-27.7).
const SIGN_BIT: u32 = 0x8000_0000;

/// The exponent bits of a float's word, `0xff<<23` (FTEF-21.33).
const FLOAT_EXPONENT: u32 = 0xff << 23;

/// FTEF-27.29: the words of `a` and `b` each word of `a >< b` multiplies, `a[i] * b[j] - a[j] *
/// b[i]`, in the order of the product's words.
const CROSS_WORDS: [(u32, u32); 3] = [(1, 2), (2, 0), (0, 1)];

/// What a pointer points at, as its arithmetic counts it (FTEF-27.10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pointee {
    /// `void`, counted in bytes.
    Void,
    /// An 8- or 16-bit integer of these bits, counted in bytes.
    Bits(u32),
    /// A type of these words, counted in words.
    Words(u32),
}

impl Fteqcc<'_, '_> {
    /// FTEF-23.4: a binary operator, the opcode the check chose of its operands, each of the
    /// opcode's own type, into a temporary. Operands of other types, which are converted first,
    /// are not covered yet.
    pub(super) fn binary(&mut self, node: &Node) -> Lowered<Name> {
        let Kind::Expr(expr) = node.kind else {
            return Err(Internal::Unlowered.into());
        };
        let gap = Gap::Expr(expr);
        let [lhs, rhs] = node.children.as_slice() else {
            return Err(Internal::Unlowered.into());
        };
        let (lhs, rhs) = (self.node(*lhs)?, self.node(*rhs)?);
        let Some(op) = node.typed.opcode else {
            return self.operator_without_opcode(node, [lhs, rhs], gap);
        };
        if LOGIC.contains(&op) || matches!(op, Op::AndF | Op::OrF) {
            return self.logic(node, op, [lhs, rhs], gap);
        }
        let [a, b] = Opcode::of(op).ok_or(gap)?.operand_etypes();
        let lhs_value = self.value(lhs)?;
        let mark = self.copies.len();
        let rhs_value = self.value(rhs)?;
        let lhs_value = self.renamed(lhs_value, mark);
        let lhs = self.converted(node, lhs, lhs_value, a, gap)?;
        let rhs = self.converted(node, rhs, rhs_value, b, gap)?;
        Ok(self
            .emit(node, node.typed.constant, op, lhs, Some(rhs), gap)?
            .0)
    }

    /// A binary operator the check wrote as no opcode: a constant it folded to (GMQ-25.2), or
    /// a call of the helper it chose, of the two operands (GMQ-25.3).
    fn operator_without_opcode(
        &mut self,
        node: &Node,
        [lhs, rhs]: [&Node; 2],
        gap: Gap,
    ) -> Lowered<Name> {
        if let Some(constant) = node.typed.constant {
            return Ok(self.make(constant, gap)?.0);
        }
        let helper = node.typed.helper.ok_or(gap)?;
        let lhs_value = self.value(lhs)?;
        let mark = self.copies.len();
        let rhs_value = self.value(rhs)?;
        let lhs_value = self.renamed(lhs_value, mark);
        Ok(self.helper_call(node, helper, &[lhs_value, rhs_value]))
    }

    /// FTEF-30.4: `-e`, the operand, then the zero of its type made where it is, then `0 - e`
    /// by the subtraction the check chose of the operand's type, emitted as any.
    pub(super) fn negate(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Unary(Some(UnaryOp::Neg)));
        let operand = self.only_child(node)?;
        let op = node.typed.opcode.ok_or(gap)?;
        let zero = match op {
            Op::SubF => Constant::float(0.0),
            Op::SubD => Constant::double(0.0),
            Op::SubV => Constant::vector([0.0; VECTOR_COMPONENTS]),
            Op::SubI | Op::SubU => Constant::int(0),
            Op::SubI64 | Op::SubU64 => Constant::int64(0),
            _ => return Err(gap.into()),
        };
        let value = (self.value(operand)?, operand.typed.constant);
        let made = self.make(zero, gap)?;
        let value = self.emit(node, node.typed.constant, op, made, Some(value), gap)?;
        Ok(value.0)
    }

    /// The immediate `constant` made where it is (FTEF-26.2), with its constant.
    pub(super) fn make(&mut self, constant: Constant, gap: Gap) -> Lowered<Val> {
        let immediate = Name::Immediate(constant.immediate().ok_or(gap)?);
        let at = self.next();
        self.body.effects.push((at, Effect::Make(immediate)));
        Ok((immediate, Some(constant)))
    }

    /// FTEF-27.1, `QCC_PR_StatementFlags`: `op` of the operands read at `at`, `rhs` none for
    /// an opcode of one: folded where both are constants, `checked` where the check gave the
    /// value (FTEF-26.2), or an operand a constant leaves unchanged is the value; else emitted
    /// where the target has it, into a temporary; else emulated, each step an opcode of its own
    /// folded, emitted or emulated in turn (FTEF-27.2). An emulation or a statement the
    /// lowering does not cover is `gap`.
    pub(super) fn emit(
        &mut self,
        at: &Node,
        checked: Option<Constant>,
        op: Op,
        lhs: Val,
        rhs: Option<Val>,
        gap: Gap,
    ) -> Lowered<Val> {
        let flags = self.tree.context().flags_at(at.span.start);
        let rhs_constant = rhs.and_then(|(_, constant)| constant);
        // FTEF-27.19: `OP_ADD_PIW` of two constants is one, unless the word's size is undefined.
        if op == Op::AddPiw
            && let (Some(base), Some(words)) = (lhs.1, rhs_constant)
            && !flags.has(FteFlag::Undefwordsize)
        {
            let [base, ..] = base.words();
            let [words, ..] = words.words();
            let bytes = words.wrapping_mul(WORD_BYTES);
            let sum = i32::from_le_bytes(base.wrapping_add(bytes).to_le_bytes());
            return self.make(Constant::int(sum), gap);
        }
        match fold(op, lhs.1, rhs_constant, &mut Vec::new()) {
            Some(Folded::Left) => return Ok(lhs),
            Some(Folded::Right) => return rhs.ok_or_else(|| gap.into()),
            Some(Folded::Constant(folded)) => {
                // The check's value, which `#pragma flag enable assumeint` folds as integers.
                if checked.is_none() && flags.has(FteFlag::AssumeInteger) {
                    return Err(gap.into());
                }
                // A call's value the folded operation read is no longer live (FTE-18.13).
                if lhs.0 == Name::Return || rhs.is_some_and(|(rhs, _)| rhs == Name::Return) {
                    self.live = None;
                }
                return self.make(checked.unwrap_or(folded), gap);
            }
            None => {}
        }
        // FTEF-21.33: under `reciprocal-math` `OP_DIV_VF`, `OP_DIV_F` and `OP_DIV_IF` of a
        // constant float whose exponent is not 0 (`eval_b->_int&(0xff<<23)`) are `OP_MUL_VF`,
        // `OP_MUL_F` and `OP_MUL_IF` of `QCC_MakeFloatConst(1.0 / eval_b->_float)`, the quotient
        // a double.
        let multiply = match op {
            Op::DivVf => Some(Op::MulVf),
            Op::DivF => Some(Op::MulF),
            Op::DivIf => Some(Op::MulIf),
            _ => None,
        };
        if let (Some(multiply), Some(divisor)) = (multiply, rhs_constant)
            && flags.has(FteFlag::Reciprocalmaths)
            && divisor.words()[0] & FLOAT_EXPONENT != 0
        {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "spec FTEF-21.33: C's double to float conversion of the reciprocal rounds"
            )]
            let reciprocal = (1.0 / f64::from(f32::from_bits(divisor.words()[0]))) as f32;
            let by = self.make(Constant::float(reciprocal), gap)?;
            return self.emit(at, None, multiply, lhs, Some(by), gap);
        }
        let target = self.context_target(at);
        if op == Op::AddI && target.valid(op) {
            let rhs = rhs.ok_or(gap)?;
            return Ok((self.add_integer(at, lhs.0, rhs.0), None));
        }
        if target.valid(op) {
            let row = Opcode::of(op).ok_or(gap)?;
            if !row.makes_value() {
                return Err(gap.into());
            }
            let [_, b] = row.operand_etypes();
            let b = match rhs {
                Some((rhs, _)) if b != Etype::Void => Some(rhs),
                None if b == Etype::Void => None,
                Some(_) | None => return Err(gap.into()),
            };
            let made = Name::Made(self.next());
            self.push(BodyStatement {
                a: Some(lhs.0),
                b,
                c: Some(made),
                ..BodyStatement::bare(op)
            });
            return Ok((made, None));
        }
        // FTEF-26.12: a function's definition is a constant no folding reads; one read as
        // another type by an opcode the target lacks, but `~`'s subtraction from -1, is an
        // emulation the lowering does not follow (`x = (int)fn;` stores the function as it is
        // on the id target).
        let function = |name: Name| {
            matches!(name, Name::Def(def, 0) if self
                .function
                .index
                .def(def)
                .is_some_and(|def| def.kind == DefKind::Function))
        };
        let [lhs_etype, rhs_etype] = Opcode::of(op).ok_or(gap)?.operand_etypes();
        let opaque = (function(lhs.0) && lhs_etype != Etype::Function)
            || rhs.is_some_and(|(rhs, _)| function(rhs) && rhs_etype != Etype::Function);
        if opaque && !matches!(op, Op::BitnotF | Op::BitnotV) {
            return Err(gap.into());
        }
        self.emulate(at, op, lhs, rhs, gap)
    }

    /// What the pointer of type `ty` points at, as its arithmetic counts it (FTEF-27.10): bytes
    /// for `void`, the bits of an 8- or 16-bit integer, else the words of its layout
    /// (`aux_type->size`); `None` for a type whose size the model does not know, or under
    /// `undefwordsize`, which refuses such arithmetic.
    fn pointee(&self, at: &Node, ty: Option<&Type>) -> Option<Pointee> {
        let Type::Pointer(inner) = ty? else {
            return None;
        };
        if self
            .tree
            .context()
            .flags_at(at.span.start)
            .has(FteFlag::Undefwordsize)
        {
            return None;
        }
        if **inner == Type::Simple(SimpleType::Void) {
            return Some(Pointee::Void);
        }
        match inner.fteqcc_scalar() {
            Some(CScalar::Int8 | CScalar::Uint8) => Some(Pointee::Bits(BYTE_BITS)),
            Some(CScalar::Int16 | CScalar::Uint16) => Some(Pointee::Bits(SHORT_BITS)),
            _ => self.element_words(Some(inner)).map(Pointee::Words),
        }
    }

    /// FTEF-27.10: `OP_ADD_PF` and its kin, a pointer and an offset: the offset made an integer,
    /// scaled by what the pointer points at and added to it, as bytes for `void` and the narrow
    /// types (`OP_ADD_I` or `OP_SUB_I`), else in words by `OP_ADD_PIW`, a subtraction's size
    /// negated.
    fn pointer_offset(
        &mut self,
        at: &Node,
        op: Op,
        (lhs, rhs): (Val, Val),
        gap: Gap,
    ) -> Lowered<Val> {
        let pointer_first = matches!(
            op,
            Op::AddPf | Op::AddPi | Op::AddPu | Op::SubPf | Op::SubPi | Op::SubPu
        );
        let (pointer, mut offset) = if pointer_first {
            (lhs, rhs)
        } else {
            (rhs, lhs)
        };
        if matches!(op, Op::AddPf | Op::AddFp | Op::SubPf) {
            offset = self.emit(at, None, Op::ConvFtoi, offset, None, gap)?;
        }
        let subtract = matches!(op, Op::SubPf | Op::SubPi | Op::SubPu);
        let bytewise = if subtract { Op::SubI } else { Op::AddI };
        match self.pointee(at, at.typed.ty.as_ref()).ok_or(gap)? {
            Pointee::Void => self.emit(at, None, bytewise, pointer, Some(offset), gap),
            Pointee::Bits(bits) => {
                if bits != BYTE_BITS {
                    let bytes = int_value(bits.checked_div(BYTE_BITS).unwrap_or(0)).ok_or(gap)?;
                    offset = self.emit(at, None, Op::MulI, offset, Some(bytes), gap)?;
                }
                self.emit(at, None, bytewise, pointer, Some(offset), gap)
            }
            Pointee::Words(words) => {
                let words = i32::try_from(words).map_err(|_| gap)?;
                let size = if subtract {
                    words.wrapping_neg()
                } else {
                    words
                };
                let size = int_value(u32::from_le_bytes(size.to_le_bytes())).ok_or(gap)?;
                offset = self.emit(at, None, Op::MulI, offset, Some(size), gap)?;
                self.emit(at, None, Op::AddPiw, pointer, Some(offset), gap)
            }
        }
    }

    /// FTEF-27.10: `OP_SUB_PP`, the difference of two pointers in bytes, divided by the size of
    /// what they point at: the bytes of a narrow type, or `OP_ADD_PIW` of 0 and its words,
    /// which folds to their bytes; a `void` pointer's difference is its bytes.
    fn pointer_difference(&mut self, at: &Node, (lhs, rhs): (Val, Val), gap: Gap) -> Lowered<Val> {
        let first = self.node(*at.children.first().ok_or(gap)?)?;
        let pointee = self.pointee(at, first.typed.ty.as_ref()).ok_or(gap)?;
        let difference = self.emit(at, None, Op::SubI, lhs, Some(rhs), gap)?;
        let divisor = match pointee {
            Pointee::Void => return Ok(difference),
            Pointee::Bits(bits) => {
                int_value(bits.checked_div(BYTE_BITS).unwrap_or(0)).ok_or(gap)?
            }
            Pointee::Words(words) => {
                let zero = int_value(0).ok_or(gap)?;
                let words = int_value(words).ok_or(gap)?;
                self.emit(at, None, Op::AddPiw, zero, Some(words), gap)?
            }
        };
        self.emit(at, None, Op::DivI, difference, Some(divisor), gap)
    }

    /// FTEF-27.15, FTEF-27.28: an integer shift the target lacks, by a constant, as the product
    /// or quotient by `1 << n` (`MUL_I` left, `DIV_U` right where the target has it, else
    /// `DIV_I`); a signed right shift tests the sign first (`OP_LT_I` against the float 0),
    /// and a negative value is shifted complemented, `~(~a / f)`, and jumped past by a
    /// `GOTO`, the positive form's quotient written to the same temporary. With the program's
    /// helper, or by a value (`2 *^ n`), it is not covered.
    fn shift_by_division(
        &mut self,
        at: &Node,
        op: Op,
        (lhs, rhs): (Val, Val),
        gap: Gap,
    ) -> Lowered<Val> {
        let target = self.context_target(at);
        let (helper, divide) = match op {
            Op::LshiftI => ("LShiftInt", Op::MulI),
            Op::RshiftI if target.valid(Op::DivU) => ("RShiftInt", Op::DivU),
            Op::RshiftI => ("RShiftInt", Op::DivI),
            _ => ("RShiftUInt", Op::DivU),
        };
        if self.function.index.global_named(helper).is_some() {
            return Err(gap.into());
        }
        let [shift, ..] = rhs.1.ok_or(gap)?.words();
        let power = Constant::int(1_i32.checked_shl(shift).unwrap_or(0));
        let factor = (Name::Immediate(power.immediate().ok_or(gap)?), Some(power));
        if op != Op::RshiftI {
            return self.emit(at, None, divide, lhs, Some(factor), gap);
        }
        let zero = Constant::float(0.0);
        let sign = self.emit(
            at,
            None,
            Op::LtI,
            lhs,
            Some((float_immediate(0.0), Some(zero))),
            gap,
        )?;
        let test = self.jump(Op::IfnotI, Some(sign.0));
        let flipped = self.emit(at, None, Op::BitnotI, lhs, None, gap)?;
        let shifted = self.emit(at, None, divide, flipped, Some(factor), gap)?;
        let negative = self.emit(at, None, Op::BitnotI, shifted, None, gap)?;
        let goto = self.jump(Op::Goto, None);
        let positive = self.next();
        self.push(BodyStatement {
            a: Some(lhs.0),
            b: Some(factor.0),
            c: Some(negative.0),
            ..BodyStatement::bare(divide)
        });
        self.target(test, positive);
        self.land(goto);
        Ok((negative.0, None))
    }

    /// FTEF-27.3: an opcode with rules of its own, which the target lacks: float and integer
    /// shifts, an integer's complement, unsigned division and comparison, a bit extension and
    /// pointer arithmetic; any other is not covered.
    fn special(&mut self, at: &Node, op: Op, lhs: Val, rhs: Option<Val>, gap: Gap) -> Lowered<Val> {
        match op {
            // FTEF-27.27: a float shift as the integer shift of both operands made integers.
            Op::LshiftF | Op::RshiftF => {
                let shift = integer_shift(op).ok_or(gap)?;
                let rhs = rhs.ok_or(gap)?;
                if !self.context_target(at).valid(shift) {
                    return self.shift_by_helpers(at, op, (lhs, rhs), gap);
                }
                let lhs = self.emit(at, None, Op::ConvFtoi, lhs, None, gap)?;
                let rhs = self.emit(at, None, Op::ConvFtoi, rhs, None, gap)?;
                self.emit(at, None, shift, lhs, Some(rhs), gap)
            }
            // FTEF-27.9: an integer's `~a` as `-1 - a` by `OP_SUB_I`, the -1 made where it is;
            // by the program's `SubInt` where the target has no `OP_SUB_I`, not covered.
            Op::BitnotI => {
                if !self.context_target(at).valid(Op::SubI) {
                    return Err(gap.into());
                }
                let minus_one = self.make(Constant::int(-1), gap)?;
                self.emit(at, None, Op::SubI, minus_one, Some(lhs), gap)
            }
            // FTEF-27.7: an unsigned division as the signed one, "assuming the high bit is not
            // set".
            Op::DivU => self.emit(at, None, Op::DivI, lhs, rhs, gap),
            // FTEF-27.7: an unsigned comparison as floats where the target has no integer
            // comparison, else both biased by 2^31 and compared as signed integers.
            Op::LtU | Op::LeU => {
                let rhs = rhs.ok_or(gap)?;
                if !self.context_target(at).valid(Op::LtI) {
                    let lhs = self.emit(at, None, Op::ConvUf, lhs, None, gap)?;
                    let rhs = self.emit(at, None, Op::ConvUf, rhs, None, gap)?;
                    let then = if op == Op::LtU { Op::LtF } else { Op::LeF };
                    return self.emit(at, None, then, lhs, Some(rhs), gap);
                }
                let bias = uint_value(SIGN_BIT).ok_or(gap)?;
                let lhs = self.emit(at, None, Op::SubU, lhs, Some(bias), gap)?;
                let rhs = self.emit(at, None, Op::SubU, rhs, Some(bias), gap)?;
                let then = if op == Op::LtU { Op::LtI } else { Op::LeI };
                self.emit(at, None, then, lhs, Some(rhs), gap)
            }
            // FTEF-27.17: `!` of an integer as `== 0`, `OP_EQ_FNC` of the int 0, read where it
            // is.
            Op::NotI => {
                let zero = Constant::int(0);
                let read = (Name::Immediate(zero.immediate().ok_or(gap)?), Some(zero));
                self.emit(at, None, Op::EqFnc, lhs, Some(read), gap)
            }
            Op::AddPf
            | Op::AddFp
            | Op::AddPi
            | Op::AddIp
            | Op::AddPu
            | Op::AddUp
            | Op::SubPf
            | Op::SubPi
            | Op::SubPu => self.pointer_offset(at, op, (lhs, rhs.ok_or(gap)?), gap),
            Op::SubPp => self.pointer_difference(at, (lhs, rhs.ok_or(gap)?), gap),
            // FTEF-27.10: `OP_ADD_PIW` is the offset in words made bytes, `VMWORDSIZE *` it,
            // added by `OP_ADD_I`.
            Op::AddPiw => {
                let bytes = Constant::int(i32::try_from(WORD_BYTES).map_err(|_| gap)?);
                let bytes = (Name::Immediate(bytes.immediate().ok_or(gap)?), Some(bytes));
                let offset = self.emit(at, None, Op::MulI, bytes, rhs, gap)?;
                self.emit(at, None, Op::AddI, lhs, Some(offset), gap)
            }
            Op::LshiftI | Op::RshiftI | Op::RshiftU => {
                self.shift_by_division(at, op, (lhs, rhs.ok_or(gap)?), gap)
            }
            // FTEF-27.7: a bit extension of a constant width and offset by shifts, left by
            // `32 - (bits + offset)` and right by `32 - bits`, signed of `OP_BITEXTEND_I`,
            // unsigned of `OP_BITEXTEND_U`.
            Op::BitextendI | Op::BitextendU => {
                let field = rhs.and_then(|(_, constant)| constant).ok_or(gap)?;
                let [operand, ..] = field.words();
                let bits = operand & BYTE_MASK;
                let offset = operand >> BYTE_BITS;
                let (up, down) = if op == Op::BitextendI {
                    (Op::LshiftI, Op::RshiftI)
                } else {
                    (Op::LshiftU, Op::RshiftU)
                };
                let shift = |by: u32| {
                    let constant =
                        Constant::int(i32::from_le_bytes(WORD_BITS.wrapping_sub(by).to_le_bytes()));
                    constant
                        .immediate()
                        .map(|immediate| (Name::Immediate(immediate), Some(constant)))
                        .ok_or(gap)
                };
                let high = self.emit(
                    at,
                    None,
                    up,
                    lhs,
                    Some(shift(bits.wrapping_add(offset))?),
                    gap,
                )?;
                self.emit(at, None, down, high, Some(shift(bits)?), gap)
            }
            _ => Err(gap.into()),
        }
    }

    /// FTE-19.12: a vector operator as the float one `word_op` of each word, into a vector taken
    /// first; a call's value read so is freed not, and the next statement copies it.
    fn by_word(&mut self, word_op: Op, (lhs, rhs): (Val, Val), gap: Gap) -> Lowered<Val> {
        if lhs.0 == Name::Return || rhs.0 == Name::Return {
            self.unfreed = self.returned;
        }
        let first = self.next();
        self.body.effects.push((first, Effect::Block(VECTOR_WORDS)));
        for word in 0..VECTOR_WORDS {
            self.push(BodyStatement {
                op: word_op,
                a: Some(lhs.0.word(word).ok_or(gap)?),
                b: Some(rhs.0.word(word).ok_or(gap)?),
                c: Some(Name::MadeWord(first, word)),
            });
        }
        Ok((Name::Made(first), None))
    }

    /// FTEF-27.29: `a >< b` on a target with no `OP_CROSS_V`: a vector taken first, then each of
    /// its words the `OP_SUB_F` of two `OP_MUL_F` of the operands' other words, `a.y * b.z -
    /// a.z * b.y`, `a.z * b.x - a.x * b.z` and `a.x * b.y - a.y * b.x`, in that order. The vector
    /// is the value of the first `OP_SUB_F`, which writes its first word, taken before the
    /// products' temporaries, so none of them is one of its words.
    fn cross(&mut self, (lhs, rhs): (Val, Val), gap: Gap) -> Lowered<Val> {
        if lhs.0 == Name::Return || rhs.0 == Name::Return {
            self.unfreed = self.returned;
        }
        const FIRST_SUB: u32 = 2;
        let product = self.next().saturating_add(FIRST_SUB);
        self.body.effects.push((
            self.next(),
            Effect::BlockFor {
                value: product,
                words: VECTOR_WORDS,
            },
        ));
        for (word, (i, j)) in (0..).zip(CROSS_WORDS) {
            let first = self.made(
                Op::MulF,
                lhs.0.word(i).ok_or(gap)?,
                rhs.0.word(j).ok_or(gap)?,
            );
            let second = self.made(
                Op::MulF,
                lhs.0.word(j).ok_or(gap)?,
                rhs.0.word(i).ok_or(gap)?,
            );
            self.push(BodyStatement {
                a: Some(first),
                b: Some(second),
                c: Some(Name::MadeWord(product, word)),
                ..BodyStatement::bare(Op::SubF)
            });
        }
        Ok((Name::Made(product), None))
    }

    /// FTEF-27.30: `a <=> b` on a target with no `OP_SPACESHIP_F`: the difference `a - b`, then
    /// the value its `OP_GT_F` with 0, made -1 when its `OP_LT_F` with 0 is true.
    fn spaceship(&mut self, at: &Node, (lhs, rhs): (Val, Val), gap: Gap) -> Lowered<Val> {
        let difference = self.emit(at, None, Op::SubF, lhs, Some(rhs), gap)?;
        let zero = self.make(Constant::float(0.0), gap)?;
        let value = self.emit(at, None, Op::GtF, difference, Some(zero), gap)?;
        let less = self.emit(at, None, Op::LtF, difference, Some(zero), gap)?;
        let result = Opcode::of(Op::LtF).ok_or(gap)?.result_etype();
        let branch = self.branch_op(at, result, Taken::WhenFails, gap)?;
        let skip = self.jump(branch, Some(less.0));
        let minus_one = self.make(Constant::float(-1.0), gap)?;
        self.push(BodyStatement {
            a: Some(minus_one.0),
            b: Some(value.0),
            ..BodyStatement::bare(Op::StoreF)
        });
        self.land(skip);
        Ok((value.0, None))
    }

    /// FTE-19.7: `a ^ b` as `(a & ~b) | (b & ~a)` of the complement, `&` and `|` opcodes; for
    /// an `int`, the program's function `helper` when it defines one, whose call is not
    /// covered yet.
    fn xor(
        &mut self,
        at: &Node,
        (helper, [not, and, or]): (Option<&str>, [Op; 3]),
        (lhs, rhs): (Val, Val),
        gap: Gap,
    ) -> Lowered<Val> {
        if helper.is_some_and(|helper| self.function.index.global_named(helper).is_some()) {
            return Err(gap.into());
        }
        let not_b = self.emit(at, None, not, rhs, None, gap)?;
        let left = self.emit(at, None, and, lhs, Some(not_b), gap)?;
        let not_a = self.emit(at, None, not, lhs, None, gap)?;
        let right = self.emit(at, None, and, rhs, Some(not_a), gap)?;
        self.emit(at, None, or, left, Some(right), gap)
    }

    /// FTEF-27.27: the helper the program defines for the conversion `op`, the first of its
    /// names it defines: `itof` of `OP_CONV_ITOF`, `ftoi` of `OP_CONV_FTOI`, and `utof`,
    /// `quake_utof`, `itof` or `quake_itof` of `OP_CONV_UF`.
    fn conversion_helper(&self, op: Op) -> Option<DefId> {
        let names: &[&str] = match op {
            Op::ConvItof => &["itof"],
            Op::ConvFtoi => &["ftoi"],
            Op::ConvUf => &["utof", "quake_utof", "itof", "quake_itof"],
            _ => return None,
        };
        let index = self.function.index;
        names.iter().find_map(|name| index.global_named(name))
    }

    /// FTE-19.11: a float shift `op` on a target with no integer shift: `floor(a * pow(2, b))`,
    /// or `/` for `>>`, with the program's `powf` or `pow` and `floor`; else `bitshift(a, b)`,
    /// or `bitshift(a, 0 - b)` for `>>`. With none of them it is refused, not covered.
    fn shift_by_helpers(
        &mut self,
        at: &Node,
        op: Op,
        (lhs, rhs): (Val, Val),
        gap: Gap,
    ) -> Lowered<Val> {
        let index = self.function.index;
        let pow = index
            .global_named("powf")
            .or_else(|| index.global_named("pow"));
        if let (Some(pow), Some(floor)) = (pow, index.global_named("floor")) {
            let power = self.helper_call(at, pow, &[float_immediate(2.0), rhs.0]);
            let scale = if op == Op::LshiftF {
                Op::MulF
            } else {
                Op::DivF
            };
            let scaled = self.emit(at, None, scale, lhs, Some((power, None)), gap)?;
            return Ok((self.helper_call(at, floor, &[scaled.0]), None));
        }
        let bitshift = index.global_named("bitshift").ok_or(gap)?;
        if op == Op::LshiftF {
            return Ok((self.helper_call(at, bitshift, &[lhs.0, rhs.0]), None));
        }
        let zero = Constant::float(0.0);
        let negated = self.emit(
            at,
            None,
            Op::SubF,
            (float_immediate(0.0), Some(zero)),
            Some(rhs),
            gap,
        )?;
        Ok((self.helper_call(at, bitshift, &[lhs.0, negated.0]), None))
    }

    /// The basic type of the value `op` gives at `at`: its own where the target has it, else
    /// that of the opcode its emulation ends with (FTEF-27.2).
    pub(super) fn result_etype(&self, at: &Node, op: Op) -> Option<Etype> {
        if !self.context_target(at).valid(op) {
            match emulation(op) {
                Emulation::ConvertRight(_, then)
                | Emulation::ConvertLeft(_, then)
                | Emulation::Instead(then)
                | Emulation::Swapped(then) => return self.result_etype(at, then),
                Emulation::Special => {
                    if let Some(shift) = integer_shift(op)
                        && self.context_target(at).valid(shift)
                    {
                        return self.result_etype(at, shift);
                    }
                }
                _ => {}
            }
        }
        Opcode::of(op).map(Opcode::result_etype)
    }

    /// FTEF-27.2: `op`, which the target at `at` lacks, as its emulation writes it.
    fn emulate(&mut self, at: &Node, op: Op, lhs: Val, rhs: Option<Val>, gap: Gap) -> Lowered<Val> {
        match emulation(op) {
            Emulation::ConvertRight(conv, then) => {
                let converted = self.emit(at, None, conv, rhs.ok_or(gap)?, None, gap)?;
                self.emit(at, None, then, lhs, Some(converted), gap)
            }
            Emulation::ConvertLeft(conv, then) => {
                let converted = self.emit(at, None, conv, lhs, None, gap)?;
                self.emit(at, None, then, converted, rhs, gap)
            }
            Emulation::Instead(other) if !LOGIC.contains(&op) => {
                self.emit(at, None, other, lhs, rhs, gap)
            }
            Emulation::Swapped(other) => {
                self.emit(at, None, other, rhs.ok_or(gap)?, Some(lhs), gap)
            }
            // FTE-19.8, FTEF-27.27: a call of the program's helper the check called, of a float
            // remainder; else `a - b * (a / b)`, the quotient floored (`d | d`) for a float.
            Emulation::Remainder(_, steps) => {
                let rhs = rhs.ok_or(gap)?;
                if let Some(helper) = at.typed.helper {
                    // FTEF-27.27: an int's remainder by a float, or a float's by an int, the
                    // int converted by `OP_CONV_FTOI` first, as FTEQCC writes it.
                    let (lhs, rhs) = match op {
                        Op::ModF => (lhs, rhs),
                        Op::ModIf => (self.emit(at, None, Op::ConvFtoi, lhs, None, gap)?, rhs),
                        Op::ModFi => (lhs, self.emit(at, None, Op::ConvFtoi, rhs, None, gap)?),
                        _ => return Err(gap.into()),
                    };
                    return Ok((self.helper_call(at, helper, &[lhs.0, rhs.0]), None));
                }
                let &[div, ref floor @ .., mul, sub] = steps else {
                    return Err(gap.into());
                };
                let mut quotient = self.emit(at, None, div, lhs, Some(rhs), gap)?;
                if let [floor] = floor {
                    quotient = self.emit(at, None, *floor, quotient, Some(quotient), gap)?;
                }
                let product = self.emit(at, None, mul, rhs, Some(quotient), gap)?;
                self.emit(at, None, sub, lhs, Some(product), gap)
            }
            // FTEF-27.9: `~a` as `-1 - a`, the -1 of its type made where it is.
            Emulation::Complement(sub) => {
                let minus_one = if sub == Op::SubV {
                    Constant::vector([-1.0; VECTOR_COMPONENTS])
                } else {
                    Constant::float(-1.0)
                };
                let minus_one = self.make(minus_one, gap)?;
                self.emit(at, None, sub, minus_one, Some(lhs), gap)
            }
            Emulation::Special => self.special(at, op, lhs, rhs, gap),
            // FTE-19.12: a vector operator as the float one of each word, into a vector taken
            // first; a call's value read so is freed not, and the next statement copies it.
            Emulation::ByWord(word_op) => self.by_word(word_op, (lhs, rhs.ok_or(gap)?), gap),
            Emulation::Expand(_) if op == Op::CrossV => self.cross((lhs, rhs.ok_or(gap)?), gap),
            Emulation::Expand(_) if op == Op::SpaceshipF => {
                self.spaceship(at, (lhs, rhs.ok_or(gap)?), gap)
            }
            // FTE-19.7: `a ^ b` as `(a & ~b) | (b & ~a)`; for an `int`, the program's function
            // when it defines one, whose call is not covered yet.
            Emulation::Xor {
                helper,
                not,
                and,
                or,
            } => self.xor(at, (helper, [not, and, or]), (lhs, rhs.ok_or(gap)?), gap),
            // FTEF-27.9: a pointer's comparison is the integer or entity one of the same
            // operands, whose value is its own temporary.
            Emulation::Replaced(other)
                if matches!(
                    op,
                    Op::EqP | Op::NeP | Op::GtP | Op::GeP | Op::LeP | Op::LtP
                ) =>
            {
                let rhs = rhs.ok_or(gap)?;
                let made = Name::Made(self.next());
                self.push(BodyStatement {
                    a: Some(lhs.0),
                    b: Some(rhs.0),
                    c: Some(made),
                    ..BodyStatement::bare(other)
                });
                Ok((made, None))
            }
            // FTEF-27.9: a bit clear as `a - (a & b)`, where the target has no opcode of its own
            // that clears in place; DIFF-14.13: one that has clears `a` in place, the mask its
            // first operand, and its value is `a`.
            Emulation::Clear { and, sub, store } => {
                if let Some(store) = store.filter(|&store| self.context_target(at).valid(store)) {
                    let mask = rhs.ok_or(gap)?;
                    self.push(BodyStatement {
                        a: Some(mask.0),
                        b: Some(lhs.0),
                        c: Some(lhs.0),
                        ..BodyStatement::bare(store)
                    });
                    return Ok(lhs);
                }
                let masked = self.emit(at, None, and, lhs, rhs, gap)?;
                Ok((self.made(sub, lhs.0, masked.0), None))
            }
            // FTE-19.9: `v / f` as `v * (1 / f)`.
            Emulation::Reciprocal(div, then) => {
                let one = self.make(Constant::float(1.0), gap)?;
                let reciprocal = self.emit(at, None, div, one, rhs, gap)?;
                self.emit(at, None, then, lhs, Some(reciprocal), gap)
            }
            // FTE-19.8: a conversion is the call of the helper the program defines for it.
            Emulation::Conversion if let Some(helper) = self.conversion_helper(op) => {
                Ok((self.helper_call(at, helper, &[lhs.0]), None))
            }
            // FTEF-27.27: `OP_CONV_ITOF` as `a / 1i` and `OP_CONV_FTOI` as `a * 1i`, the
            // integer 1 made where it is; `OP_CONV_UF` as `OP_CONV_ITOF`.
            Emulation::Conversion => {
                let arith = match op {
                    Op::ConvItof => Op::DivF,
                    Op::ConvFtoi => Op::MulF,
                    Op::ConvUf => return self.emit(at, None, Op::ConvItof, lhs, None, gap),
                    _ => return Err(gap.into()),
                };
                let one = self.make(Constant::int(1), gap)?;
                let made = Name::Made(self.next());
                self.push(BodyStatement {
                    a: Some(lhs.0),
                    b: Some(one.0),
                    c: Some(made),
                    ..BodyStatement::bare(arith)
                });
                Ok((made, None))
            }
            _ => Err(gap.into()),
        }
    }

    /// FTEF-21.6, FTE-19.7: `~a`, `OP_BITNOT_*` the check chose, emitted as any.
    pub(super) fn bit_not(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Unary(Some(UnaryOp::BitNot)));
        let operand = self.only_child(node)?;
        let op = node.typed.opcode.ok_or(gap)?;
        let value = (self.value(operand)?, operand.typed.constant);
        Ok(self
            .emit(node, node.typed.constant, op, value, None, gap)?
            .0)
    }

    /// FTE-19.11: the call of `helper`, the function the check called for an operator the
    /// target lacks, of `operands` read: on a target with `OP_CALL1H` the call's own operands,
    /// else each stored to its parameter slot, the first folded into the statement that made
    /// it; the value is the call's, in `RETURN`.
    fn helper_call(&mut self, node: &Node, helper: DefId, operands: &[Name]) -> Name {
        let registers = self.context_target(node).valid(Op::Call1h);
        for (slot, &operand) in (0_u8..).zip(operands) {
            let parameter = Name::Parameter(slot);
            if registers {
                // Read where it is.
            } else if let Some(made) = self.made_last(operand).filter(|_| slot == 0) {
                made.c = Some(parameter);
            } else {
                self.store(operand, parameter);
            }
        }
        if operands.contains(&Name::Return) {
            // A call's value the helper reads is not copied out before the call.
            self.live = None;
        }
        let named = |at: usize| operands.get(at).copied().filter(|_| registers);
        let (b, c) = (named(0), named(1));
        self.clobber();
        let op = match (operands.len() == 1, registers) {
            (true, false) => Op::Call1,
            (false, false) => Op::Call2,
            (true, true) => Op::Call1h,
            (false, true) => Op::Call2h,
        };
        self.push(BodyStatement {
            a: Some(Name::Def(helper, 0)),
            b,
            c,
            ..BodyStatement::bare(op)
        });
        self.returns(Some(CallValue::of(Etype::Float)));
        Name::Return
    }
}

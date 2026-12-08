// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_GenerateLogicalTruth, QCC_PR_GenerateLogicalNot, QCC_PR_GenerateBitwiseNot, QCC_Generate_OP_IFNOT, QCC_Generate_OP_IF, QCC_PR_StatementFlags, QCC_PR_RefExpression

//! A value's truth as FTEQCC tests it (FTEF-30): `!`, `~`, a value made a boolean, the test of a
//! condition, and the conditional operator `?:` built on it.

use qc_diag::{Code, Span};
use qc_preproc::FteFlag;
use qc_progs::Op;
use qc_syntax::ast::{self, AstNode as _, BinaryOp};
use qc_syntax::c_scalar::CScalar;

use crate::check::Value;
use crate::check::constant::Constant;
use crate::check::emulate::conversion_opcodes;
use crate::check::etype::Etype;
use crate::check::expr::{Checked, Checker, Fatal};
use crate::ty::Type;

/// Which of FTEQCC's tests of a value is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Test {
    /// `QCC_PR_GenerateLogicalTruth`: the value compared with zero, `!= 0`.
    Truth,
    /// `QCC_PR_GenerateLogicalNot`: `!`.
    Not,
    /// `QCC_PR_GenerateBitwiseNot`: `~`.
    BitNot,
}

/// Which jump a condition is tested for: `QCC_Generate_OP_IFNOT`, taken when it is false, or
/// `QCC_Generate_OP_IF`, taken when it is true.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Jump {
    /// `QCC_Generate_OP_IFNOT`.
    IfNot,
    /// `QCC_Generate_OP_IF`, whose string warning ends with a full stop.
    If,
}

impl Jump {
    /// The jump taken on the other outcome, which tests a value `OP_NOT_V` made (FTEF-30.21).
    const fn other(self) -> Self {
        match self {
            Self::IfNot => Self::If,
            Self::If => Self::IfNot,
        }
    }
}

impl Test {
    /// The opcode the test is for a value of basic type `etype`, and the zero it is compared
    /// with; `None` for a type the test refuses.
    pub(super) fn opcode(self, etype: Etype) -> Option<(Op, Option<Constant>)> {
        use Etype::{
            Double, Entity, Float, Function, Int64, Integer, Pointer, String, Uint, Uint64, Vector,
        };
        if self == Self::Truth {
            return etype.truth();
        }
        Some(match (self, etype) {
            (Self::Not, Float) => (Op::NotF, None),
            (Self::Not | Self::BitNot, String) => (Op::NotS, None),
            (Self::Not, Entity) => (Op::NotEnt, None),
            (Self::Not, Vector) => (Op::NotV, None),
            (Self::Not, Function) => (Op::NotFnc, None),
            (Self::Not, Integer | Uint | Pointer) => (Op::NotI, None),
            (Self::Not, Double) => (Op::EqD, Some(Constant::double(0.0))),
            (Self::Not, Int64) => (Op::EqI64, Some(Constant::int64(0))),
            (Self::Not, Uint64) => (Op::EqU64, Some(Constant::uint64(0))),
            (Self::BitNot, Float) => (Op::BitnotF, None),
            (Self::BitNot, Vector) => (Op::BitnotV, None),
            (Self::BitNot, Integer | Uint | Pointer) => (Op::BitnotI, None),
            (Self::BitNot, Double) => (Op::BitnotD, Some(Constant::double(0.0))),
            (Self::BitNot, Int64) => (Op::BitnotI64, Some(Constant::int64(0))),
            (Self::BitNot, Uint64) => (Op::BitnotU64, Some(Constant::uint64(0))),
            _ => return None,
        })
    }
}

/// The jump `QCC_Generate_OP_IFNOT` and `QCC_Generate_OP_IF` choose for a condition's type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tests {
    /// `OP_IF_I`, `OP_IFNOT_I`.
    Integer,
    /// `OP_IF_F`, `OP_IFNOT_F`: a float under `iffloat` or where the target has the jumps.
    Float,
    /// `OP_IF_S`, `OP_IFNOT_S`: a string under `ifstring`.
    String,
}

impl Tests {
    /// The opcode of `jump` for this type.
    const fn jump(self, jump: Jump) -> Op {
        match (self, jump) {
            (Self::Integer, Jump::If) => Op::IfI,
            (Self::Integer, Jump::IfNot) => Op::IfnotI,
            (Self::Float, Jump::If) => Op::IfF,
            (Self::Float, Jump::IfNot) => Op::IfnotF,
            (Self::String, Jump::If) => Op::IfS,
            (Self::String, Jump::IfNot) => Op::IfnotS,
        }
    }

    /// The comparison with 0 a target without the jump tests instead, and its 0, the float's
    /// for both.
    fn compared(self) -> Option<(Op, Constant)> {
        match self {
            Self::Integer => None,
            Self::Float => Some((Op::NeF, Constant::float(0.0))),
            Self::String => Some((Op::NeS, Constant::float(0.0))),
        }
    }
}

impl Checker<'_> {
    /// FTEF-30.1: the test `test` of `value`: its opcode emitted (FTEF-27); a `void` value under
    /// `lax` the warning `message` and `OP_NE_F` or `OP_NOT_F`; any other type the fatal error
    /// `message`, `%s` its type's name.
    pub(super) fn test(&mut self, test: Test, value: &Value, span: Span, message: &str) -> Checked {
        let Some(etype) = self.env.shape(&value.ty).map(|shape| shape.etype) else {
            return Ok(Value::unknown());
        };
        if let Some((op, zero)) = test.opcode(etype) {
            if test == Test::BitNot {
                // The opcode `~` chose, which its node records for the lowering.
                self.record.opcodes.insert((span.start, span.end), op);
            }
            let rhs = zero.map_or_else(Value::unknown, Value::constant);
            return self.emit(op, value, &rhs, span);
        }
        if etype == Etype::Void && self.env.flags_at(span.start).has(FteFlag::Laxcasts) {
            self.env
                .report(Code::W0248, span, message.replace("%s", "void"));
            let (op, rhs) = if test == Test::Truth {
                (Op::NeF, Value::constant(Constant::float(0.0)))
            } else {
                (Op::NotF, Value::unknown())
            };
            return self.emit(op, value, &rhs, span);
        }
        let message = message.replace("%s", &self.env.type_name(&value.ty));
        self.fatal(Code::E0328, span, message)
    }

    /// FTEF-30.21: `QCC_Generate_OP_IFNOT` and `QCC_Generate_OP_IF`, the test of a condition:
    /// integers, entities, fields, functions, pointers and truth values as integers; a string
    /// warns "if (string) tests for null, not empty" (with a full stop for `jump` `If`); a vector
    /// is `!v` under `ifvector`, else warns that only its first element is tested; a double or
    /// 64-bit value is compared with 0; anything else warns "conditional type mismatch".
    /// FTEF-34.16: the `IFNOT` `jump` of `value`, the temporary the statement before made by
    /// a `NOT` the jump shortens, drops that statement and is an `IF` of its operand, a call's
    /// value it read then live again; the `IF` and the dropped statement's operand when it
    /// dropped one. `QCC_PR_StatementFlags`: `OP_IFNOT_I` shortens `NOT_F`, `NOT_FNC` and
    /// `NOT_ENT`, to `OP_IF_F` for a `NOT_F` where the target has it and `OP_IF_I` otherwise;
    /// `OP_IFNOT_F` shortens `NOT_F` to `OP_IF_F`, and `OP_IFNOT_S` `NOT_S` to `OP_IF_S`.
    pub(super) fn drops_not(&mut self, value: &Value, jump: Op, span: Span) -> Option<Op> {
        let not = self.emission.last_op?;
        let short = match (jump, not) {
            (Op::IfnotI, Op::NotF) if self.env.target_at(span.start).valid(Op::IfF) => Op::IfF,
            (Op::IfnotI, Op::NotF | Op::NotFnc | Op::NotEnt) => Op::IfI,
            (Op::IfnotF, Op::NotF) => Op::IfF,
            (Op::IfnotS, Op::NotS) => Op::IfS,
            _ => return None,
        };
        // At global scope no statement is generated, so there is none to drop.
        let drops = !self.global && value.temp.is_some() && value.temp == self.emission.last_temp;
        if !drops {
            return None;
        }
        self.emission.live_return |= self.emission.not_of_return;
        self.wrote();
        Some(short)
    }

    pub(super) fn branch(&mut self, value: &Value, jump: Jump, span: Span) -> Result<Op, Fatal> {
        self.record.branch_chosen = None;
        let Some(etype) = self.env.shape(&value.ty).map(|shape| shape.etype) else {
            return Ok(Op::IfnotI);
        };
        let mut flipped = false;
        let mut tested = Tests::Integer;
        match etype {
            Etype::String => {
                let stop = if jump == Jump::If { "." } else { "" };
                let message = format!("if (string) tests for null, not empty{stop}");
                self.env.report(Code::W0245, span, message);
                // `if (flag_ifstring) op = OP_IFNOT_S;`
                if self.env.flags_at(span.start).has(FteFlag::Ifstring) {
                    tested = Tests::String;
                }
            }
            // `if (flag_iffloat || QCC_OPCodeValid(&pr_opcodes[OP_IFNOT_F])) op = OP_IFNOT_F;`
            // A truth value is `ev_boolean`, an integer's jump.
            Etype::Float
                if !is_truth(&value.ty)
                    && (self.env.flags_at(span.start).has(FteFlag::Iffloat)
                        || self.env.target_at(span.start).valid(Op::IfnotF)) =>
            {
                tested = Tests::Float;
            }
            // `OP_NOT_V`, then the other jump: `OP_IF_I` for `IFNOT`, `OP_IFNOT_I` for `IF`.
            Etype::Vector if self.env.flags_at(span.start).has(FteFlag::Ifvector) => {
                self.emit(Op::NotV, value, &Value::unknown(), span)?;
                flipped = true;
            }
            // `QCC_Generate_OP_IF` tests the first element with no warning.
            Etype::Vector if jump == Jump::If => {}
            Etype::Vector => {
                let message =
                    "if (vector) tests only the first element with the current compiler flags";
                self.env.report(Code::W0246, span, message.to_owned());
            }
            Etype::Double => {
                let zero = Value::constant(Constant::double(0.0));
                self.emit(Op::NeD, value, &zero, span)?;
            }
            Etype::Int64 | Etype::Uint64 => {
                self.emit(Op::NeI64, value, &Value::constant(Constant::int64(0)), span)?;
            }
            Etype::Variant | Etype::Struct | Etype::Union | Etype::Void | Etype::Enum => {
                let message = format!("conditional type mismatch: {}", etype.basic_name());
                self.env.report(Code::W0247, span, message);
            }
            Etype::Entity
            | Etype::Field
            | Etype::Function
            | Etype::Pointer
            | Etype::Integer
            | Etype::Uint
            | Etype::Boolean
            | Etype::Float => {}
        }
        // FTEF-34.16: an `IFNOT` of the temporary the statement before made by `NOT_F`,
        // `NOT_FNC` or `NOT_ENT` drops that statement and is an `IF` of its operand, a call's
        // value it read then live again.
        let mut op = tested.jump(if flipped { jump.other() } else { jump });
        self.record.branch_chosen = Some(op);
        // FTE-18.13: a call's value still live is copied before the jump looks for a `NOT` to
        // drop, which the copy then follows; a `NOT` it drops makes its own call's value live
        // again, copied below.
        self.clobber_return();
        if jump == Jump::IfNot
            && !self.emission.keeps_condition
            && let Some(short) = self.drops_not(value, op, span)
        {
            op = short;
        }
        // A float's or a string's jump the target lacks is the integer one of a comparison
        // with 0 (`QCC_PR_StatementFlags`: `var_a = QCC_PR_Statement(&pr_opcodes[OP_NE_F],
        // var_a, tmp, NULL); op = &pr_opcodes[OP_IFNOT_I];`, FTEF-27.9).
        if let Some((compare, zero)) = tested.compared()
            && !self.env.target_at(span.start).valid(op)
        {
            // `tmp = QCC_MakeFloatConst(0); tmp.cast = type_string;` for a string's.
            let zero = Value {
                ty: value.ty.clone(),
                ..Value::constant(zero)
            };
            self.emit(compare, value, &zero, span)?;
            op = Tests::Integer.jump(if matches!(op, Op::IfF | Op::IfS) {
                Jump::If
            } else {
                Jump::IfNot
            });
        }
        // FTE-18.13: the jump copies a call's value still to be read, its own condition's too.
        self.clobber_return();
        Ok(op)
    }

    /// FTEF-30.3: `c ? a : b` and `c ?: b`. The condition is tested (FTEF-30.21); an integer arm
    /// is made a float when the target has no `OP_STORE_IF`; the arms' types are reconciled: an
    /// integer and a float are a float, an integer and an unsigned unsigned, and a null takes
    /// the other's type when they are of one size; else two types `typecmp_lax` tells apart
    /// warn "Type mismatch on ternary operator: A vs B", and two it does not are the fatal error
    /// "Ternary operator with mismatching types".
    pub(super) fn ternary(&mut self, ternary: &ast::TernaryExpr) -> Checked {
        // Only the arms' reads recurse, each with `match` rather than `?`, and what is done with
        // each is a function of its own, so that a nested ternary's frame stays small (QC-27.15).
        let span = ternary.syntax().span();
        let (middle, last) = ternary.arms();
        match self.ternary_condition(ternary, span) {
            Ok(Tested::Jump) => {}
            Ok(Tested::Kept(kept)) => return self.ternary_last(*kept, last, span),
            Ok(Tested::Constant(condition, constant)) => {
                return self.constant_ternary(*condition, constant, middle, last);
            }
            Err(fatal) => return Err(fatal),
        }
        let before = self.emission.emitted;
        let kept = match self.value(middle) {
            Ok(value) => self.middle_arm(value, before, span),
            Err(fatal) => Err(fatal),
        };
        match kept {
            Ok(kept) => self.ternary_last(kept, last, span),
            Err(fatal) => Err(fatal),
        }
    }

    /// A ternary's condition, read and tested: the `IFNOT` past the middle arm when there is
    /// one, else the condition kept as the first arm (`a ?: b`); a constant one in an
    /// initialiser chooses an arm. A function of its own, so that the condition is not in the
    /// frame the middle arm's nesting adds (QC-27.15).
    #[inline(never)]
    fn ternary_condition(
        &mut self,
        ternary: &ast::TernaryExpr,
        span: Span,
    ) -> Result<Tested, Fatal> {
        let middle = ternary.arms().0.is_some();
        let condition = self.value(ternary.condition())?;
        if self.global
            && let Some(constant) = condition.known()
        {
            return Ok(Tested::Constant(Box::new(condition), constant));
        }
        if middle {
            return self.test_condition(&condition, span).map(|()| Tested::Jump);
        }
        let kept = self.condition_arm(condition, span)?;
        Ok(Tested::Kept(Box::new(kept)))
    }

    /// A ternary's `GOTO` past its last arm, and the arm; a function of its own, so that what
    /// it holds is not in the frame the middle arm's nesting adds (QC-27.15).
    #[inline(never)]
    fn ternary_last(
        &mut self,
        kept: (Value, bool),
        last: Option<ast::Expr>,
        span: Span,
    ) -> Checked {
        self.generate(Op::Goto, span);
        let before = self.emission.emitted;
        match self.value(last) {
            Ok(other) => self.last_arm(kept, other, before, span),
            Err(fatal) => Err(fatal),
        }
    }

    /// The `IFNOT` (or `IF` of a vector under `ifvector`) that skips the first arm.
    #[inline(never)]
    fn test_condition(&mut self, condition: &Value, span: Span) -> Result<(), Fatal> {
        let op = self.branch(condition, Jump::IfNot, span)?;
        // The jump chosen by the condition's type, which the ternary's node records.
        if let Some(chosen) = self.record.branch_chosen.take() {
            self.record.opcodes.insert((span.start, span.end), chosen);
        }
        self.generate(op, span);
        Ok(())
    }

    /// `c ?: b`: the condition stored as the first arm, and whether it is a null.
    #[inline(never)]
    fn condition_arm(&mut self, condition: Value, span: Span) -> Result<(Value, bool), Fatal> {
        // FTEF-34.16: the condition is the value too, so the `NOT` that made it is kept.
        self.emission.keeps_condition = true;
        let tested = self.test_condition(&condition, span);
        self.emission.keeps_condition = false;
        tested?;
        let null = condition.known().is_some_and(Constant::null);
        // `(r.cast->size>=3)?OP_STORE_V:OP_STORE_F`, after the `IFNOT`.
        let words = self.env.layout(&condition.ty).map_or(1, |l| l.words);
        let op = if words >= 3 { Op::StoreV } else { Op::StoreF };
        self.clobber_returned(Some(op), &condition, span)?;
        self.arm_store(Some(op), &condition, self.emission.emitted, span)?;
        Ok((condition, null))
    }

    /// The middle arm read since `before` emitted statements, stored by its size, and whether
    /// it is a null.
    #[inline(never)]
    fn middle_arm(
        &mut self,
        value: Value,
        before: usize,
        span: Span,
    ) -> Result<(Value, bool), Fatal> {
        let value = self.stored_arm(value, span)?;
        let null = value.known().is_some_and(Constant::null);
        // `switch(r.cast->size)`: the first arm is stored by its size, and one of more than three
        // words is "oversized ternary result" (FTEF-30.10).
        let words = self.env.layout(&value.ty).map_or(1, |l| l.words);
        let op = match words {
            3 => Some(Op::StoreV),
            2 => Some(Op::StoreI64),
            0 | 1 => Some(Op::StoreF),
            _ => {
                let message = "oversized ternary result".to_owned();
                self.fatal(Code::E0370, span, message)?;
                return Err(Fatal);
            }
        };
        self.clobber_returned(op, &value, span)?;
        self.arm_store(op, &value, before, span)?;
        Ok((value, null))
    }

    /// The last arm read since `before` emitted statements, stored by its type after the arms'
    /// types are compared.
    #[inline(never)]
    fn last_arm(
        &mut self,
        (kept, kept_null): (Value, bool),
        other: Value,
        before: usize,
        span: Span,
    ) -> Checked {
        let other = self.stored_arm(other, span)?;
        // `QCC_StoreToSRef(r, val, val.cast, false, true)`: by the last arm's type, one copied
        // by its size word by word with plain statements, which fold into nothing.
        let by_size = self.copied_by_size(&other.ty);
        // A type with a case of its own is one `QCC_PR_StatementFlags`, which emulates an
        // opcode the target lacks.
        let op = by_size
            .is_none()
            .then(|| Self::store_op(self.etype_of(&other.ty)));
        let stored = other.clone();
        let value = self.compare_then_store((kept, kept_null), other, op, before, span)?;
        if op.is_none() && stored.ty != Type::Unknown {
            self.copy_steps(&stored);
        }
        Ok(value)
    }

    /// FTEF-30.15: at global scope a constant condition picks its arm, the other read and
    /// dropped, with no jump and no store (`if (pr_scope) eval = NULL;`); a function of its own
    /// so that the nested ternary's frame stays small.
    #[inline(never)]
    fn constant_ternary(
        &mut self,
        condition: Value,
        constant: Constant,
        middle: Option<ast::Expr>,
        last: Option<ast::Expr>,
    ) -> Checked {
        match middle {
            None if constant.truth() => {
                self.value(last)?;
                Ok(condition)
            }
            None => self.value(last),
            Some(middle) if constant.i() != 0 => {
                let value = self.value(Some(middle))?;
                self.value(last)?;
                Ok(value)
            }
            Some(middle) => {
                self.value(Some(middle))?;
                self.value(last)
            }
        }
    }

    /// The arms' types compared, then the last arm stored (FTEF-30.3); a function of its own so
    /// that the nested ternary's frame stays small.
    #[inline(never)]
    fn compare_then_store(
        &mut self,
        (kept, kept_null): (Value, bool),
        other: Value,
        op: Option<Op>,
        before: usize,
        span: Span,
    ) -> Checked {
        // FTEF-30.18: mixed arms, as `QCC_PR_RefExpression` reconciles them: a float first arm
        // and an integer last, the last converted before its store (`val =
        // QCC_SupplyConversion(val, ev_float, true)`); an integer first arm and a float last,
        // the first arm's store made `OP_STORE_IF` (`truthstore->op = OP_STORE_IF`); a signed
        // and an unsigned integer, the same words.
        let (kept_etype, other_etype) = (self.etype_of(&kept.ty), self.etype_of(&other.ty));
        let (other, op) = match (kept_etype, other_etype) {
            // `r.cast->type == ev_float`: a truth value is `ev_boolean`, neither arm one.
            (Some(Etype::Float), Some(Etype::Integer | Etype::Uint))
                if !is_truth(&kept.ty) && !is_truth(&other.ty) =>
            {
                (
                    self.converted(&other, Etype::Float, span)?,
                    Some(Op::StoreF),
                )
            }
            _ => (other, op),
        };
        let stored = other.clone();
        let value = self.arms(kept, kept_null, other, span)?;
        self.arm_store(op, &stored, before, span)?;
        Ok(value)
    }

    /// FTEF-30.13: the first arm's store asks for its statement (`&truthstore`), which copies
    /// the aliases, a call's return value among them, to temporaries first (`QCC_ClobberDef`).
    fn clobber_returned(&mut self, op: Option<Op>, value: &Value, span: Span) -> Result<(), Fatal> {
        if let Some(op) = op.filter(|_| value.returned) {
            let operand = Value::of(value.ty.clone());
            self.emit(op, &operand, &operand, span)?;
            // The copy is `QCC_ClobberDef`'s, after which the return global holds nothing live.
            self.emission.live_return = false;
        }
        Ok(())
    }

    /// FTEF-30.3: an arm's store, `op` through `QCC_PR_StatementFlags`, which folds it into the
    /// statement that made the arm's temporary when the arm made one since `before` emitted
    /// statements (`opt_assignments`); a call's return value is no such temporary (FTEF-30.13).
    fn arm_store(
        &mut self,
        op: Option<Op>,
        value: &Value,
        before: usize,
        span: Span,
    ) -> Result<(), Fatal> {
        let folded = value.temp.is_some()
            && value.temp == self.emission.last_temp
            && self.emission.emitted > before
            && !value.returned;
        if folded {
            return Ok(());
        }
        let Some(op) = op.filter(|_| value.ty != Type::Unknown) else {
            return Ok(());
        };
        let operand = Value::of(value.ty.clone());
        // The store reads a call's value out of the return global, which holds it no longer.
        if value.returned {
            self.emission.live_return = false;
        }
        self.emit(op, &operand, &operand, span)?;
        // The store made no temporary a later store folds into.
        self.emission.last_temp = None;
        Ok(())
    }

    /// FTEF-30.3: the type of `?:` from its arms, `kept` the condition or middle arm and
    /// `other` the last.
    fn arms(&mut self, mut kept: Value, kept_null: bool, mut other: Value, span: Span) -> Checked {
        if kept.ty == Type::Unknown || other.ty == Type::Unknown {
            return Ok(Value::unknown());
        }
        // A truth value is `ev_boolean`, which neither the promotions nor the sizes below
        // read as its parent.
        let etype = |checker: &Self, ty: &Type| {
            if is_truth(ty) {
                Some(Etype::Boolean)
            } else {
                checker.etype_of(ty)
            }
        };
        let (Some(a), Some(b)) = (etype(self, &kept.ty), etype(self, &other.ty)) else {
            return Ok(Value::unknown());
        };
        match (a, b) {
            // FTEF-30.18: a float first arm's integer last one is converted before this.
            (Etype::Integer, Etype::Float) => kept.ty = other.ty.clone(),
            (Etype::Uint, Etype::Integer) | (Etype::Uint64, Etype::Int64) => {
                other.ty = kept.ty.clone();
            }
            (Etype::Integer, Etype::Uint) | (Etype::Int64, Etype::Uint64) => {
                kept.ty = other.ty.clone();
            }
            _ => {}
        }
        // `typecmp`, a truth value taken for its parent's type.
        let same = self.env.typecmp(&kept.ty, &other.ty)
            || ((is_truth(&kept.ty) || is_truth(&other.ty))
                && self.etype_of(&kept.ty) == self.etype_of(&other.ty));
        if !same {
            let other_null = other.known().is_some_and(Constant::null);
            let same_size = a.words() == b.words();
            if other_null && same_size {
                other.ty = kept.ty.clone();
            } else if kept_null && same_size {
                kept.ty = other.ty;
            } else if !self.env.typecmp_lax(&other.ty, &kept.ty) {
                let message = format!(
                    "Type mismatch on ternary operator: {} vs {}",
                    self.env.type_name(&kept.ty),
                    self.env.type_name(&other.ty)
                );
                self.env.report(Code::W0244, span, message);
            } else {
                let message = "Ternary operator with mismatching types".to_owned();
                return self.fatal(Code::E0332, span, message);
            }
        }
        // The arms are stored to `QCC_PR_DummyDef(type, "ternary", ...)`.
        Ok(Value {
            name: Some("ternary".to_owned()),
            ..Value::of(kept.ty)
        })
    }

    /// An arm of `?:` as it is stored: an integer made a float when the target has no
    /// `OP_STORE_IF` (`QCC_SupplyConversion(val, ev_float, true)`).
    fn stored_arm(&mut self, value: Value, span: Span) -> Checked {
        let target = self.env.target_at(span.start);
        // `val.cast->type == ev_integer`: a truth value, `ev_boolean`, is not converted.
        if self.etype_of(&value.ty) == Some(Etype::Integer)
            && !is_truth(&value.ty)
            && !target.valid(Op::StoreIf)
        {
            return self.converted(&value, Etype::Float, span);
        }
        Ok(value)
    }

    /// `value` converted to the basic type `to` by its conversion opcodes (FTEF-27.8), a
    /// variable of the type the last gives.
    pub(super) fn converted(&mut self, value: &Value, to: Etype, span: Span) -> Checked {
        let Some(from) = self.etype_of(&value.ty) else {
            return Ok(value.clone());
        };
        let mut converted = value.clone();
        for &conv in conversion_opcodes(from, to) {
            converted = self.emit(conv, &converted, &Value::unknown(), span)?;
        }
        Ok(converted)
    }

    /// The basic type of `ty`, if the model follows it.
    pub(super) fn etype_of(&self, ty: &Type) -> Option<Etype> {
        self.env.shape(ty).map(|shape| shape.etype)
    }

    /// FTEF-21.32: under `lo` the left operand of `&&` or `||` of one word or a vector is
    /// tested before the right operand is read: a vector under `ifvector` made its dot product
    /// with itself, a string under `ifstring` compared with `""`; then, unless it is a constant
    /// that is true, `IFNOT` of it for `&&` and `IF` for `||`, the condition kept, past the
    /// right operand. The operand as the operator then reads it.
    pub(super) fn logic_test(
        &mut self,
        op: BinaryOp,
        lhs: Value,
        binary: &ast::BinaryExpr,
    ) -> Checked {
        let span = binary
            .op_token()
            .map_or_else(|| binary.syntax().span(), |t| t.span());
        let flags = self.env.flags_at(span.start);
        let Some(etype) = self.etype_of(&lhs.ty) else {
            return Ok(lhs);
        };
        let words = self.env.layout(&lhs.ty).map(|layout| layout.words);
        if !flags.has(FteFlag::LogicopsOpt) || (words != Some(1) && etype != Etype::Vector) {
            return Ok(lhs);
        }
        let mut lhs = lhs;
        if etype == Etype::Vector && flags.has(FteFlag::Ifvector) {
            lhs = self.emit(Op::MulV, &lhs, &lhs, span)?;
        }
        if etype == Etype::String && flags.has(FteFlag::Ifstring) {
            // `QCC_MakeStringConst("")`.
            let empty = Value::constant(Constant::string(true));
            lhs = self.emit(Op::NeS, &lhs, &empty, span)?;
        }
        // `if (!QCC_Eval_Truth(QCC_SRef_EvalConst(lhsd), lhsd.cast, false))`.
        if lhs.known().is_some_and(Constant::truth) {
            return Ok(lhs);
        }
        let jump = if op == BinaryOp::And {
            Jump::IfNot
        } else {
            Jump::If
        };
        // `QCC_Generate_OP_IFNOT(lhsd, true)`: the operand is preserved, so no `NOT` before it
        // is dropped (FTEF-34.16).
        self.emission.keeps_condition = true;
        let tested = self.branch(&lhs, jump, span);
        self.emission.keeps_condition = false;
        let op = tested?;
        self.record.branch_chosen = None;
        self.generate(op, span);
        self.emission.last_temp = None;
        Ok(lhs)
    }
}

/// Whether `ty` is a truth value, `__bfloat` or `__bint`.
pub(super) fn is_truth(ty: &Type) -> bool {
    matches!(ty.fteqcc_scalar(), Some(CScalar::Bool | CScalar::BFloat))
}

/// A ternary's condition once read (`Checker::ternary_condition`).
enum Tested {
    /// Tested by an `IFNOT` past the middle arm.
    Jump,
    /// Kept as the first arm, with whether it is null.
    Kept(Box<(Value, bool)>),
    /// A constant, in an initialiser, which chooses the arm.
    Constant(Box<Value>, Constant),
}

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

use crate::VECTOR_WORDS;
use crate::check::Value;
use crate::check::constant::Constant;
use crate::check::emulate::conversion_opcodes;
use crate::check::etype::Etype;
use crate::check::expr::{Checked, Checker, Fatal};
use crate::check::opcodes::row;
use crate::check::statement::Moved;
use crate::ir;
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
        let int0 = Some(Constant::int(0));
        Some(match (self, etype) {
            (Self::Truth, Float) => (Op::NeF, Some(Constant::float(0.0))),
            (Self::Truth, String) => (Op::NeS, int0),
            (Self::Truth, Entity) => (Op::NeE, int0),
            (Self::Truth, Vector) => (Op::NeV, Some(Constant::vector([0.0; 3]))),
            (Self::Truth, Function) => (Op::NeFnc, int0),
            (Self::Truth, Integer | Uint | Pointer) => (Op::NeI, int0),
            (Self::Truth, Double) => (Op::NeD, Some(Constant::double(0.0))),
            (Self::Truth, Int64) => (Op::NeI64, Some(Constant::int64(0))),
            (Self::Truth, Uint64) => (Op::NeU64, Some(Constant::uint64(0))),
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
                self.opcodes.insert((span.start, span.end), op);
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
    pub(super) fn drops_not(
        &mut self,
        value: &Value,
        jump: Op,
        span: Span,
    ) -> Option<(Op, Option<ir::Name>)> {
        let not = self.generated.last().map(|statement| statement.op)?;
        let short = match (jump, not) {
            (Op::IfnotI, Op::NotF) if self.env.target_at(span.start).valid(Op::IfF) => Op::IfF,
            (Op::IfnotI, Op::NotF | Op::NotFnc | Op::NotEnt) => Op::IfI,
            (Op::IfnotF, Op::NotF) => Op::IfF,
            (Op::IfnotS, Op::NotS) => Op::IfS,
            _ => return None,
        };
        // At global scope no statement is generated, so there is none to drop.
        let drops = !self.global && value.temp.is_some() && value.temp == self.last_temp;
        if !drops {
            return None;
        }
        // The `NOT`'s temporary, and what it named, are still made.
        let last = self.generated.len().saturating_sub(1);
        let effects = self.dropped_effects(last);
        let dropped = self.generated.pop();
        let at = self.next_made();
        self.effects
            .extend(effects.into_iter().map(|effect| (at, effect)));
        if let Some((words, call)) = self.not_of_return.take() {
            self.live_return = Some(words);
            self.live_call = call;
        }
        Some((short, dropped.and_then(|statement| statement.a)))
    }

    pub(super) fn branch(&mut self, value: &Value, jump: Jump, span: Span) -> Result<(), Fatal> {
        let Some(etype) = self.env.shape(&value.ty).map(|shape| shape.etype) else {
            return Ok(());
        };
        let mut condition = self.name_of(value);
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
                condition = self.emit(Op::NotV, value, &Value::unknown(), span)?.name();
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
                condition = self
                    .emit(
                        Op::NeD,
                        value,
                        &Value::constant(Constant::double(0.0)),
                        span,
                    )?
                    .name();
            }
            Etype::Int64 | Etype::Uint64 => {
                condition = self
                    .emit(Op::NeI64, value, &Value::constant(Constant::int64(0)), span)?
                    .name();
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
        // FTE-18.13: a call's value still live is copied before the jump looks for a `NOT` to
        // drop, which the copy then follows; a `NOT` it drops makes its own call's value live
        // again, copied below.
        let live = self.live_return.is_some();
        let call = self.live_call;
        self.clobber_return();
        if live {
            condition = self.copied(condition, call);
        }
        if jump == Jump::IfNot
            && !self.keeps_condition
            && let Some((short, operand)) = self.drops_not(value, op, span)
        {
            op = short;
            condition = operand;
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
            let before = self.generated.len();
            let compared = self.emit(compare, value, &zero, span)?;
            // The operand of a `NOT` the jump dropped, not the temporary it made; a comparison
            // of constants folds and is no statement.
            if self.generated.len() > before
                && let Some(statement) = self.generated.last_mut()
            {
                statement.a = condition;
            }
            condition = compared.name();
            op = Tests::Integer.jump(if matches!(op, Op::IfF | Op::IfS) {
                Jump::If
            } else {
                Jump::IfNot
            });
        }
        self.branch_op = Some(op);
        // FTE-18.13: the jump copies a call's value still to be read, its own condition's too.
        let copies = self.live_return.is_some();
        let call = self.live_call;
        self.clobber_return();
        if copies {
            condition = self.copied(condition, call);
        }
        self.branch_condition = condition;
        Ok(())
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
        let test = match self.ternary_condition(ternary, span) {
            Ok(Tested::Jump(test)) => test,
            Ok(Tested::Kept(kept, test)) => return self.ternary_last(*kept, test, last, span),
            Ok(Tested::Constant(condition, constant)) => {
                return self.constant_ternary(*condition, constant, middle, last);
            }
            Err(fatal) => return Err(fatal),
        };
        let before = self.emitted;
        let kept = match self.value(middle) {
            Ok(value) => self.middle_arm(value, before, span),
            Err(fatal) => Err(fatal),
        };
        match kept {
            Ok(kept) => self.ternary_last(kept, test, last, span),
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
            return self.test_condition(&condition, span).map(Tested::Jump);
        }
        let mut test = None;
        let kept = self.condition_arm(condition, &mut test, span)?;
        Ok(Tested::Kept(Box::new(kept), test))
    }

    /// A ternary's `GOTO` past its last arm, the arm, and the jumps named; a function of its
    /// own, so that what it holds is not in the frame the middle arm's nesting adds (QC-27.15).
    #[inline(never)]
    fn ternary_last(
        &mut self,
        (kept, kept_null, result): (Value, bool, Option<u32>),
        test: Option<u32>,
        last: Option<ast::Expr>,
        span: Span,
    ) -> Checked {
        self.generate(Op::Goto, span);
        let goto = self.last_made();
        let before = self.emitted;
        let value = match self.value(last) {
            Ok(other) => self.last_arm((kept, kept_null), other, before, result, span),
            Err(fatal) => Err(fatal),
        }?;
        self.name_ternary_jumps(test, goto);
        Ok(Value {
            made: result,
            ..value
        })
    }

    /// Names the jumps of a `?:`: the test's `IFNOT` to the last arm, after the `GOTO` at
    /// `goto`, and the `GOTO` to the end.
    fn name_ternary_jumps(&mut self, test: Option<u32>, goto: Option<u32>) {
        let end = self.next_made();
        let after_goto = goto.map(|goto| goto.saturating_add(1));
        let at = |index: Option<u32>| index.and_then(|index| usize::try_from(index).ok());
        if let Some(statement) = at(test).and_then(|index| self.generated.get_mut(index)) {
            statement.b = after_goto.map(ir::Name::Jump);
        }
        if let Some(statement) = at(goto).and_then(|index| self.generated.get_mut(index)) {
            statement.a = Some(ir::Name::Jump(end));
        }
    }

    /// The `IFNOT` (or `IF` of a vector under `ifvector`) that skips the first arm.
    #[inline(never)]
    fn test_condition(&mut self, condition: &Value, span: Span) -> Result<Option<u32>, Fatal> {
        self.branch(condition, Jump::IfNot, span)?;
        // The jump `branch` chose: `OP_IF_I` of a vector's `!v` under `ifvector`, or of a `NOT`
        // the short `IFNOT` dropped (FTEF-34.16).
        let op = self.branch_op.take().unwrap_or(Op::IfnotI);
        // The jump chosen, which the ternary's node records.
        self.opcodes.insert((span.start, span.end), op);
        self.generate(op, span);
        let jump = self.last_made();
        let tested = self.branch_condition.take();
        if let Some(statement) = self.generated.last_mut() {
            statement.a = tested;
        }
        Ok(jump)
    }

    /// `c ?: b`: the condition stored as the first arm, whether it is a null, and the
    /// generated statement whose value is the result; `test` the test's `IFNOT`.
    #[inline(never)]
    fn condition_arm(
        &mut self,
        condition: Value,
        test: &mut Option<u32>,
        span: Span,
    ) -> Result<(Value, bool, Option<u32>), Fatal> {
        // FTEF-34.16: the condition is the value too, so the `NOT` that made it is kept.
        self.keeps_condition = true;
        let tested = self.test_condition(&condition, span);
        self.keeps_condition = false;
        *test = tested?;
        let null = condition.known().is_some_and(Constant::null);
        // `(r.cast->size>=3)?OP_STORE_V:OP_STORE_F`, after the `IFNOT`.
        let words = self.env.layout(&condition.ty).map_or(1, |l| l.words);
        let op = if words >= 3 { Op::StoreV } else { Op::StoreF };
        self.clobber_returned(Some(op), &condition, span)?;
        let result = self.arm_store(Some(op), &condition, self.emitted, None, span)?;
        Ok((condition, null, result))
    }

    /// The middle arm read since `before` emitted statements, stored by its size, whether it
    /// is a null, and the generated statement whose value is the result.
    #[inline(never)]
    fn middle_arm(
        &mut self,
        value: Value,
        before: usize,
        span: Span,
    ) -> Result<(Value, bool, Option<u32>), Fatal> {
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
        let result = self.arm_store(op, &value, before, None, span)?;
        Ok((value, null, result))
    }

    /// The last arm read since `before` emitted statements, stored by its type to the first
    /// arm's `result`, after the arms' types are compared.
    #[inline(never)]
    fn last_arm(
        &mut self,
        (kept, kept_null): (Value, bool),
        other: Value,
        before: usize,
        result: Option<u32>,
        span: Span,
    ) -> Checked {
        let other = self.stored_arm(other, span)?;
        // `QCC_StoreToSRef(r, val, val.cast, false, true)`: by the last arm's type, one copied
        // by its size word by word with plain statements, which fold into nothing.
        let by_size = self.copied_by_size(&other.ty);
        let steps = self.store_steps(by_size, &other.ty, span);
        // A type with a case of its own is one `QCC_PR_StatementFlags`, which emulates an
        // opcode the target lacks.
        let op = by_size
            .is_none()
            .then(|| Self::store_op(self.etype_of(&other.ty)));
        let stored = other.clone();
        let value =
            self.compare_then_store((kept, kept_null), other, op, (before, result), span)?;
        if op.is_none() && stored.ty != Type::Unknown {
            let into = result.map(ir::Name::Made);
            if !self.copy_steps(&stored, into, &steps) {
                self.followed = false;
            }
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
        (before, result): (usize, Option<u32>),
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
        let first_store = result
            .and_then(|at| usize::try_from(at).ok())
            .filter(|&at| {
                self.generated
                    .get(at)
                    .is_some_and(|s| matches!(s.op, Op::StoreF | Op::StoreI))
            });
        match (kept_etype, self.etype_of(&other.ty)) {
            (a, b) if a == b => {}
            (Some(Etype::Integer), Some(Etype::Float))
                if !is_truth(&kept.ty) && !is_truth(&other.ty) =>
            {
                match first_store.and_then(|at| self.generated.get_mut(at)) {
                    Some(store) => store.op = Op::StoreIf,
                    None => self.followed = false,
                }
            }
            (
                Some(Etype::Integer | Etype::Uint | Etype::Int64 | Etype::Uint64),
                Some(Etype::Integer | Etype::Uint | Etype::Int64 | Etype::Uint64),
            ) if kept_etype.map(Etype::words) == self.etype_of(&other.ty).map(Etype::words) => {}
            // Arms of two other basic types are reconciled in ways the body does not follow.
            _ => self.followed = false,
        }
        let stored = other.clone();
        let value = self.arms(kept, kept_null, other, span)?;
        self.arm_store(op, &stored, before, result, span)?;
        Ok(value)
    }

    /// FTEF-30.13: the first arm's store asks for its statement (`&truthstore`), which copies
    /// the aliases, a call's return value among them, to temporaries first (`QCC_ClobberDef`).
    fn clobber_returned(&mut self, op: Option<Op>, value: &Value, span: Span) -> Result<(), Fatal> {
        if let Some(op) = op.filter(|_| value.returned) {
            // FTE-18.13: the copy is of the call's whole value, a vector's by `STORE_V`, though
            // the arm reads one word of it (`QCC_ClobberDef`).
            let op = match self.live_return {
                Some(3) => Op::StoreV,
                Some(_) => Op::StoreF,
                None => op,
            };
            let operand = Value::of(value.ty.clone());
            self.emit(op, &operand, &operand, span)?;
            let copy = self.last_made();
            self.name_last(op, Some(ir::Name::Return), copy.map(ir::Name::Made));
            if let (Some(call), Some(copy)) = (value.call, copy) {
                self.copies.push((call, copy));
            }
            // The copy is `QCC_ClobberDef`'s, after which the return global holds nothing live.
            self.live_return = None;
            self.live_call = None;
        }
        Ok(())
    }

    /// FTEF-30.3: an arm's store, `op` through `QCC_PR_StatementFlags`, which folds it into the
    /// statement that made the arm's temporary when the arm made one since `before` emitted
    /// statements (`opt_assignments`); a call's return value is no such temporary (FTEF-30.13).
    /// The store writes the value of the generated statement `into`, the first arm's, or for
    /// the first arm its own; returns the statement whose value the store wrote.
    fn arm_store(
        &mut self,
        op: Option<Op>,
        value: &Value,
        before: usize,
        into: Option<u32>,
        span: Span,
    ) -> Result<Option<u32>, Fatal> {
        let folded = value.temp.is_some()
            && value.temp == self.last_temp
            && self.emitted > before
            && !value.returned;
        if folded {
            if into.is_some() {
                self.fold_into(value, into.map(ir::Name::Made));
            }
            return Ok(into.or(value.made));
        }
        let Some(op) = op.filter(|_| value.ty != Type::Unknown) else {
            return Ok(into);
        };
        let operand = Value::of(value.ty.clone());
        let named = self.name_of(value);
        // The store reads a call's value out of the return global, which holds it no longer.
        if value.returned {
            self.live_return = None;
            self.live_call = None;
        }
        self.emit(op, &operand, &operand, span)?;
        let stored = into.or_else(|| self.last_made());
        self.name_last(op, named, stored.map(ir::Name::Made));
        // The store made no temporary a later store folds into.
        self.last_temp = None;
        Ok(stored)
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
    /// right operand. The operand as the operator then reads it, and the jump's index.
    pub(super) fn logic_test(
        &mut self,
        op: BinaryOp,
        lhs: Value,
        binary: &ast::BinaryExpr,
    ) -> Result<(Value, Option<u32>), Fatal> {
        let span = binary
            .op_token()
            .map_or_else(|| binary.syntax().span(), |t| t.span());
        let flags = self.env.flags_at(span.start);
        let Some(etype) = self.etype_of(&lhs.ty) else {
            return Ok((lhs, None));
        };
        let words = self.env.layout(&lhs.ty).map(|layout| layout.words);
        if !flags.has(FteFlag::LogicopsOpt) || (words != Some(1) && etype != Etype::Vector) {
            return Ok((lhs, None));
        }
        let mut lhs = lhs;
        if etype == Etype::Vector && flags.has(FteFlag::Ifvector) {
            lhs = self.emit(Op::MulV, &lhs, &lhs, span)?;
        }
        if etype == Etype::String && flags.has(FteFlag::Ifstring) {
            // `QCC_MakeStringConst("")`.
            let empty = Value {
                string: u32::try_from(self.strings.len()).ok(),
                ..Value::constant(Constant::string(true))
            };
            self.strings.push(Vec::new());
            lhs = self.emit(Op::NeS, &lhs, &empty, span)?;
        }
        // `if (!QCC_Eval_Truth(QCC_SRef_EvalConst(lhsd), lhsd.cast, false))`.
        if lhs.known().is_some_and(Constant::truth) {
            return Ok((lhs, None));
        }
        let jump = if op == BinaryOp::And {
            Jump::IfNot
        } else {
            Jump::If
        };
        // `QCC_Generate_OP_IFNOT(lhsd, true)`: the operand is preserved, so no `NOT` before it
        // is dropped (FTEF-34.16).
        self.keeps_condition = true;
        let tested = self.branch(&lhs, jump, span);
        self.keeps_condition = false;
        tested?;
        let Some(op) = self.branch_op.take() else {
            return Ok((lhs, None));
        };
        self.generate(op, span);
        self.last_temp = None;
        let condition = self.branch_condition.take();
        if let Some(statement) = self.generated.last_mut() {
            statement.a = condition;
        }
        Ok((lhs, self.last_made()))
    }

    /// FTEF-21.32: the jump of `&&` or `||` at `jump` once the right operand and the operands'
    /// conversions are generated: none when it would land on the next statement, nor when one
    /// statement with no side effect is all it would skip, which then takes its place; the
    /// jump, and the operands as they are named after, otherwise.
    pub(super) fn short_jump(
        &mut self,
        jump: u32,
        lhs: &mut Value,
        rhs: &mut Value,
    ) -> Option<u32> {
        let at = usize::try_from(jump).ok()?;
        let skipped = self.generated.len().saturating_sub(at);
        let pointless =
            skipped == 1 || (skipped == 2 && !self.has_side_effects(at.saturating_add(1)));
        if !pointless {
            return Some(jump);
        }
        self.remove_made(at, Moved::Dropped);
        for value in [lhs, rhs] {
            value.made = value.made.map(|n| Self::earlier(n, at));
            value.call = value.call.map(|n| Self::earlier(n, at));
        }
        None
    }

    /// `QCC_OpHasSideEffects` of the generated statement `at`: a call, or a statement that
    /// writes a definition that is not a temporary.
    fn has_side_effects(&self, at: usize) -> bool {
        let Some(statement) = self.generated.get(at) else {
            return false;
        };
        let op = statement.op;
        if (Op::Call0..=Op::Call8).contains(&op) || (Op::Call1h..=Op::Call8h).contains(&op) {
            return true;
        }
        let named = |name: Option<ir::Name>| {
            name.is_some_and(|name| !matches!(name, ir::Name::Made(_) | ir::Name::MadeWord(..)))
        };
        row(op).is_some_and(|row| {
            (named(statement.c) && row.assigns_to_c()) || (named(statement.b) && row.assigns_to_b())
        })
    }

    /// FTEF-21.32: the jump of `&&` or `||` at `jump` lands on the operator's statement, the
    /// last of those generated from `before`; an operator that generated none, folded, drops
    /// every statement from the jump on (`numstatements = logicjump-statements`).
    pub(super) fn land_logic_jump(&mut self, jump: u32, before: usize) {
        if self.generated.len() <= before {
            self.truncate(self.layout.mark(jump));
            return;
        }
        let test = self.last_made();
        if let Some(statement) = usize::try_from(jump)
            .ok()
            .and_then(|at| self.generated.get_mut(at))
        {
            statement.b = test.map(ir::Name::Jump);
        }
    }
}

impl Etype {
    /// The words a value of this basic type takes, `type->size`.
    pub(crate) const fn words(self) -> u32 {
        match self {
            Self::Vector | Self::Variant => VECTOR_WORDS,
            Self::Int64 | Self::Uint64 | Self::Double => 2,
            _ => 1,
        }
    }
}

/// Whether `ty` is a truth value, `__bfloat` or `__bint`.
pub(super) fn is_truth(ty: &Type) -> bool {
    matches!(ty.fteqcc_scalar(), Some(CScalar::Bool | CScalar::BFloat))
}

/// A ternary's condition once read (`Checker::ternary_condition`).
enum Tested {
    /// Tested by the `IFNOT` generated at this index, if one was.
    Jump(Option<u32>),
    /// Kept as the first arm, with whether it is null and its temporary, and its test.
    Kept(Box<(Value, bool, Option<u32>)>, Option<u32>),
    /// A constant, in an initialiser, which chooses the arm.
    Constant(Box<Value>, Constant),
}

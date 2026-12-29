// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_StatementFlags

//! What an opcode becomes (FTEF-27): `QCC_PR_StatementFlags` folds its constant operands
//! (FTEF-26), emits it when the target has it (FTEF-25), and otherwise emulates it: converts
//! an operand and emits another opcode, calls a QuakeC helper the program defines, expands it
//! into other opcodes, or refuses it. Each step is an opcode of its own, folded, emitted or
//! emulated in turn.

mod expand;
mod helper;
mod table;

use qc_diag::{Code, Span};
use qc_preproc::FteFlag;
use qc_progs::{Op, OpcodeTarget, Revision, TargetFormat};
use table::replaced;

use crate::check::constant::Constant;
use crate::check::etype::Etype;
use crate::check::expr::{Checked, Checker, Fatal};
use crate::check::fold::{Folded, fold};
use crate::check::opcodes::row;
use crate::check::pointer::WORD_BYTES;
use crate::check::truth::{Test, is_truth};
use crate::check::{Constness, Sym, Value};

pub use table::{Emulation, conversion_opcodes, emulation};

impl Checker<'_> {
    /// FTEF-27.24: `QCC_PR_StatementFlags`' rewrite of `OP_ADD_I` whose left operand is the
    /// temporary the statement before made by `OP_MUL_I` of a value and the word's size
    /// (`else if (op - pr_opcodes == OP_ADD_I && statements[numstatements-1].op == OP_MUL_I
    /// && opt_assignments && !flag_undefwordsize)`, `eval_b->_int == VMWORDSIZE`): the
    /// multiplication is dropped and the two are `OP_ADD_PIW` of the addend and the value.
    /// The addend and the value, when `op` of `lhs` and `rhs` is that.
    fn words_added(
        &mut self,
        op: Op,
        lhs: &Value,
        rhs: &Value,
        span: Span,
    ) -> Option<(Value, Value)> {
        if op != Op::AddI
            || self.global
            || self.env.flags_at(span.start).has(FteFlag::Undefwordsize)
        {
            return None;
        }
        // `var_a.sym == statements[numstatements-1].c.sym`, a temporary read once.
        if lhs.temp.is_none()
            || lhs.temp != self.emission.last_temp
            || self.emission.last_op != Some(Op::MulI)
        {
            return None;
        }
        let index = self.emission.scaled_index.take()?;
        if let Some(temp) = self.emission.last_temp.take() {
            self.env.temps().free(temp);
        }
        Some((rhs.clone(), index))
    }

    /// `QCC_PR_StatementFlags` of `op` on `lhs` and `rhs` at `span`: folded (FTEF-26), else
    /// emitted when the target has it, else emulated (FTEF-27). An opaque constant operand
    /// decides nothing.
    pub(super) fn emit(
        &mut self,
        op: Op,
        lhs: &Value,
        rhs: &Value,
        span: Span,
    ) -> Result<Value, Fatal> {
        // A statement reading a call's value reads it from the return global; a fold that
        // gives an operand back reads nothing.
        let opaque =
            |value: &Value| value.constness == Constness::Opaque && !value.ty.is_function();
        let folds_to_operand = !opaque(lhs)
            && !opaque(rhs)
            && matches!(
                fold(op, lhs.known(), rhs.known(), &mut Vec::new()),
                Some(Folded::Left | Folded::Right)
            );
        let read_return = (lhs.returned || rhs.returned) && !folds_to_operand;
        let not_of_return = read_return
            && self.emission.live_return
            && matches!(op, Op::NotF | Op::NotFnc | Op::NotEnt);
        if read_return {
            self.emission.live_return = false;
        }
        let result = replaced(op);
        // A function's definition is a constant FTEQCC folds no opcode of (FTEF-26.12).
        if opaque(lhs) || opaque(rhs) {
            self.emission.emitted = self.emission.emitted.saturating_add(1);
            // An opcode the target lacks is emulated by the code generator, which follows the
            // value; the intermediate layer holds no fragment of it. `~a` is the subtraction
            // from -1 FTEQCC writes whatever `a` is (`case OP_BITNOT_F: op =
            // &pr_opcodes[OP_SUB_F]; var_b = var_a; var_a = QCC_MakeFloatConst(-1);`).
            if !self.env.target_at(span.start).valid(op)
                && let Emulation::Complement(sub) = emulation(op)
            {
                let value = self.complement(sub, lhs, span);
                return Ok(Value {
                    constness: Constness::Opaque,
                    ..value
                });
            }
            // Its value decides no folding or emulation; the comparison warnings read no value.
            if self.env.target_at(span.start).valid(op) {
                self.compare(op, lhs, rhs, span);
                self.generate(op, span);
            }
            let result = self.statement_temps(op, lhs, rhs, result);
            return Ok(Value {
                constness: Constness::Opaque,
                ..result
            });
        }
        // FTEF-27.24: `mul_i idx 4i tmp; add_i tmp 2i out` "becomes add_piw 2i idx out".
        if let Some((addend, index)) = self.words_added(op, lhs, rhs, span) {
            return self.emit(Op::AddPiw, &addend, &index, span);
        }
        // FTEF-27.19: `OP_ADD_PIW` of two constants is one, unless the word's size is undefined.
        if op == Op::AddPiw
            && let (Some(base), Some(words)) = (lhs.known(), rhs.known())
            && !self.env.flags_at(span.start).has(FteFlag::Undefwordsize)
        {
            let bytes = words.i().wrapping_mul(WORD_BYTES);
            let constant = Constant::int(base.i().wrapping_add(bytes));
            return Ok(Value::constant(constant));
        }
        // FTEF-21.33: under `reciprocal-math` a division by a constant is a multiplication.
        if lhs.known().is_none()
            && let Some((multiply, reciprocal)) = self.reciprocal(op, rhs, span)
        {
            return self.emit(multiply, lhs, &Value::constant(reciprocal), span);
        }
        let mut notices = Vec::new();
        let mut folded = fold(op, lhs.known(), rhs.known(), &mut notices);
        if lhs.known().is_some()
            && rhs.known().is_some()
            && self.env.flags_at(span.start).has(FteFlag::AssumeInteger)
        {
            folded = folded.map(|folded| folded.assumed_integer(op));
        }
        for notice in notices {
            self.env.report(notice.code, span, notice.message);
        }
        match folded {
            Some(Folded::Constant(constant)) => {
                // FTEF-26.2: a folded value is an immediate FTEQCC makes (`QCC_MakeFloatConst`).
                return Ok(Value::constant(constant));
            }
            Some(Folded::Left) => return Ok(lhs.clone()),
            Some(Folded::Right) => return Ok(rhs.clone()),
            None => {}
        }
        self.emission.emitted = self.emission.emitted.saturating_add(1);
        let target = self.env.target_at(span.start);
        if target.valid(op) {
            self.compare(op, lhs, rhs, span);
            self.generate(op, span);
            self.emission.not_of_return = not_of_return;
            return Ok(self.statement_temps(op, lhs, rhs, result));
        }
        let emulated = self.emulate(op, lhs, rhs, span, result)?;
        // A refused opcode is still the statement it was (`badopcode`), its result a temporary;
        // a helper's call leaves its value in the return global instead, and an emulation that
        // gives back a value, as `1i * f` gives `f`, is that value.
        if emulated.temp.is_none()
            && emulated.known().is_none()
            && emulated.sym == Sym::Temp
            && !emulated.returned
        {
            return Ok(self.statement_temps(op, lhs, rhs, emulated));
        }
        Ok(emulated)
    }

    /// FTEF-27.16: a statement frees its operands' temporaries, then takes one for its result,
    /// which a store, a jump or a `void` opcode has none of.
    fn statement_temps(&mut self, op: Op, lhs: &Value, rhs: &Value, result: Value) -> Value {
        for offset in [lhs.temp, rhs.temp].into_iter().flatten() {
            self.env.temps().free(offset);
        }
        let Some(row) = row(op) else {
            return result;
        };
        if !row.makes_value() {
            return result;
        }
        let words = row.result_etype().words();
        let temp = Some(self.env.temps().take(words));
        self.emission.last_temp = temp;
        // FTEF-27.24: `OP_MUL_I` of a value and the word's size, which an `OP_ADD_I` of its
        // temporary next rewrites.
        let word_size = rhs.known().is_some_and(|c| c.i() == WORD_BYTES);
        if op == Op::MulI && word_size && !lhs.returned && lhs.known().is_none() {
            self.emission.scaled_index = Some(Value {
                temp: None,
                ..lhs.clone()
            });
        }
        Value { temp, ..result }
    }

    /// FTEF-21.33: under `reciprocal-math` `OP_DIV_VF`, `OP_DIV_F` and `OP_DIV_IF` of a constant
    /// float whose exponent is not 0 (`eval_b->_int&(0xff<<23)`) are `OP_MUL_VF`, `OP_MUL_F`
    /// and `OP_MUL_IF` of `QCC_MakeFloatConst(1.0 / eval_b->_float)`, the quotient a double.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "spec FTEF-21.33: C's double to float conversion of the reciprocal rounds"
    )]
    fn reciprocal(&self, op: Op, rhs: &Value, span: Span) -> Option<(Op, Constant)> {
        const EXPONENT: i32 = 0xff << 23;
        let multiply = match op {
            Op::DivVf => Op::MulVf,
            Op::DivF => Op::MulF,
            Op::DivIf => Op::MulIf,
            _ => return None,
        };
        let divisor = rhs.known()?;
        let flags = self.env.flags_at(span.start);
        if !flags.has(FteFlag::Reciprocalmaths) || divisor.i() & EXPONENT == 0 {
            return None;
        }
        let reciprocal = 1.0 / f64::from(divisor.f());
        Some((multiply, Constant::float(reciprocal as f32)))
    }

    /// FTEF-34.9: the store a value of basic type `etype` is copied by, `OP_STORE_*`.
    pub(super) const fn store_op(etype: Option<Etype>) -> Op {
        match etype {
            Some(Etype::Vector) => Op::StoreV,
            Some(Etype::String) => Op::StoreS,
            Some(Etype::Entity) => Op::StoreEnt,
            Some(Etype::Field) => Op::StoreFld,
            Some(Etype::Function) => Op::StoreFnc,
            Some(Etype::Integer | Etype::Uint | Etype::Boolean) => Op::StoreI,
            Some(Etype::Pointer) => Op::StoreP,
            Some(Etype::Int64 | Etype::Uint64) => Op::StoreI64,
            _ => Op::StoreF,
        }
    }

    /// FTE-18.13: `QCC_ClobberDef(&def_ret)`: a call's value still to be read is copied out of
    /// the return global by a statement of its own before a call or a jump overwrites or
    /// leaves it.
    pub(super) fn clobber_return(&mut self) {
        if std::mem::take(&mut self.emission.live_return) {
            self.wrote();
            self.emission.last_temp = None;
        }
    }

    /// A statement FTEQCC writes that no later statement rewrites (FTEF-27.24, FTEF-34.16).
    pub(super) fn wrote(&mut self) {
        self.emission.last_op = None;
        self.emission.scaled_index = None;
        self.emission.not_of_return = false;
    }

    /// FTEF-34.9: the statement `op` generated, which at global scope (`!pr_scope`) is the error
    /// "Unable to generate statements at global scope (OPNAME).".
    pub(super) fn generate(&mut self, op: Op, span: Span) {
        self.wrote();
        self.emission.last_op = Some(op);
        if self.global {
            let message = format!(
                "Unable to generate statements at global scope ({}).",
                op.name()
            );
            self.env.report(Code::E0345, span, message);
        }
    }

    /// FTE-19.10, FTEF-27.22: `&&` and `||` as `QCC_PR_StatementFlags` writes them, whichever
    /// of their opcodes `op` is. A vector under `vectorlogic` is its dot product with itself
    /// (`QCC_PR_StatementFlags(&pr_opcodes[OP_MUL_V], var_a, var_a, ...)`), the left operand's
    /// first. Two operands that are each of more words than one under `vectorlogic`, or a
    /// string under `ifstring`, are `!(!a || !b)` for `&&` and `!(!a && !b)` for `||` ("just 3
    /// extra instructions instead of 4"). Else a string under `ifstring` is compared with
    /// `""` by `OP_NE_S`, and an operand of more words than one under `vectorlogic` is `!!`
    /// of itself, but the left one of `&&`, whose test repeats the string's. The opcode is
    /// then chosen by which operands are floats, a truth value being none: the integer one,
    /// `OP_AND_IF` or `OP_AND_FI` where the target has it, else the float one.
    fn logic(&mut self, op: Op, lhs: &Value, rhs: &Value, span: Span) -> Checked {
        let and = matches!(op, Op::AndI | Op::AndFi | Op::AndIf | Op::AndAny);
        let flags = self.env.flags_at(span.start);
        let (vectorlogic, ifstring) = (
            flags.has(FteFlag::Vectorlogic),
            flags.has(FteFlag::Ifstring),
        );
        let etype = |checker: &Self, value: &Value| checker.etype_of(&value.ty);
        let wide = |checker: &Self, value: &Value| {
            vectorlogic && checker.env.layout(&value.ty).is_some_and(|l| l.words != 1)
        };
        let string = |checker: &Self, value: &Value| {
            ifstring && etype(checker, value) == Some(Etype::String)
        };
        let (mut a, mut b) = (lhs.clone(), rhs.clone());
        if vectorlogic && etype(self, &a) == Some(Etype::Vector) {
            a = self.emit(Op::MulV, &a, &a, span)?;
        }
        if vectorlogic && etype(self, &b) == Some(Etype::Vector) {
            b = self.emit(Op::MulV, &b, &b, span)?;
        }
        const USED: &str = "%s used as truth value";
        const NO_FLOAT: &str = "%s isn't a float...";
        if (wide(self, &a) || string(self, &a)) && (wide(self, &b) || string(self, &b)) {
            let a = self.test(Test::Not, &a, span, USED)?;
            let b = self.test(Test::Not, &b, span, USED)?;
            let other = if and { Op::OrAny } else { Op::AndAny };
            let joined = self.emit(other, &a, &b, span)?;
            return self.test(Test::Not, &joined, span, NO_FLOAT);
        }
        // `QCC_MakeStringConst("")`.
        let empty = Value::constant(Constant::string(true));
        if string(self, &a) {
            a = self.emit(Op::NeS, &a, &empty, span)?;
        } else if !and && wide(self, &a) {
            let not = self.test(Test::Not, &a, span, USED)?;
            a = self.test(Test::Not, &not, span, NO_FLOAT)?;
        }
        if string(self, &b) {
            b = self.emit(Op::NeS, &empty, &b, span)?;
        } else if wide(self, &b) {
            let not = self.test(Test::Not, &b, span, USED)?;
            b = self.test(Test::Not, &not, span, NO_FLOAT)?;
        }
        // `var_a.cast->type != ev_float`: a truth value is `ev_boolean`.
        let float = |checker: &Self, value: &Value| {
            etype(checker, value) == Some(Etype::Float) && !is_truth(&value.ty)
        };
        let target = self.env.target_at(span.start);
        let [integer, integer_float, float_integer, floats] = if and {
            [Op::AndI, Op::AndIf, Op::AndFi, Op::AndF]
        } else {
            [Op::OrI, Op::OrIf, Op::OrFi, Op::OrF]
        };
        let chosen = match (float(self, &a), float(self, &b)) {
            (false, false) if target.valid(integer) => integer,
            (false, true) if target.valid(integer_float) => integer_float,
            (true, false) if target.valid(float_integer) => float_integer,
            _ => floats,
        };
        self.emit(chosen, &a, &b, span)
    }

    /// FTEF-27.5: `badopcode`, "Opcode \"NAME|OPNAME\" not valid for target", suggesting the FTE
    /// target or its newest revision when either has the opcode, else "is not supported".
    /// `QCC_PR_SimpleStatement`: `op` emitted as it is, the fatal error `refuse` reports when
    /// the target does not have it.
    pub(super) fn simple_statement(&mut self, op: Op, span: Span) -> Result<(), Fatal> {
        if self.env.target_at(span.start).valid(op) {
            return Ok(());
        }
        self.refuse(op, span);
        Err(Fatal)
    }

    /// `badopcode` in `QCC_PR_StatementFlags`: [`Self::refuse`], an error that is no fatal
    /// one, after which the statement is emitted as any is, at global scope "Unable to generate
    /// statements at global scope" (FTEF-34.9).
    pub(super) fn refuse_emitted(&mut self, op: Op, span: Span) {
        self.refuse(op, span);
        self.generate(op, span);
    }

    pub(super) fn refuse(&mut self, op: Op, span: Span) {
        let name = row(op).map_or("", |r| r.name);
        let opname = op.name();
        let message = if OpcodeTarget::new(TargetFormat::Fte, Revision::FTE_DEFAULT).valid(op) {
            format!(
                "Opcode \"{name}|{opname}\" not valid for target. Consider the use of: #pragma \
                 target fte"
            )
        } else if OpcodeTarget::new(TargetFormat::Fte, Revision::FTE_MAX).valid(op) {
            format!(
                "Opcode \"{name}|{opname}\" not valid for target. Consider the use of: #pragma \
                 target fte_{}",
                Revision::FTE_MAX.number()
            )
        } else {
            format!("Opcode \"{name}|{opname}\" is not supported.")
        };
        self.env.report(Code::E0320, span, message);
    }
}

#[cfg(test)]
mod tests;

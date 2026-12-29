// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_StatementFlags, QCC_Eval_Truth, QCC_PR_GenerateLogicalNot

//! `&&`, `||`, `!` and `?:`, which jump past what they do not read.

use qc_preproc::FteFlag;
use qc_progs::Op;
use qc_sema::tree::{Constant, Expr, Node};
use qc_sema::{Etype, SimpleType, Type};

use super::Fteqcc;
use super::constants::Val;
use super::gap::{Gap, Lowered};
use super::jumps::{LiveCall, NotBefore};
use super::opcodes::definition_store;
use super::sizes::{PAIR_WORDS, VECTOR_WORDS};
use super::tree::{as_stored, is_truth};
use crate::Internal;
use crate::ir::{BodyStatement, Name, StringIndex};

/// What the `lo` test of `&&` or `||` made its left operand (FTEF-21.32).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LogicMade {
    /// A vector's dot product with itself, a float.
    Float,
    /// A string compared with `""`, a truth value.
    Truth,
}

/// Which outcome of its condition a conditional jump is taken on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Taken {
    /// `IFNOT`'s: when the condition fails.
    WhenFails,
    /// `IF`'s: when it holds.
    WhenHolds,
}

/// The opcodes of `&&` and `||` a target may not have, which [`Fteqcc::logic`] chooses for.
pub(super) const LOGIC: [Op; 8] = [
    Op::AndI,
    Op::AndFi,
    Op::AndIf,
    Op::AndAny,
    Op::OrI,
    Op::OrFi,
    Op::OrIf,
    Op::OrAny,
];

impl Fteqcc<'_, '_> {
    /// FTE-19.10, FTEF-27.6, FTEF-27.22: `&&` or `||`, `op` the check chose of its operands, as
    /// `QCC_PR_StatementFlags` writes it: `op` on a target that has it; else a vector under
    /// `vectorlogic` is first its dot product with itself, the left operand's first, and the
    /// opcode is the integer one, `OP_AND_IF` or `OP_AND_FI` where the target has it by which
    /// operands are floats, a truth value being none, else the float one. A string under
    /// `ifstring` is compared with `""` before. A vector's or a string's `op` is `OP_AND_ANY` or
    /// `OP_OR_ANY`, which no target has. Two strings under `ifstring` are not covered yet.
    pub(super) fn logic(
        &mut self,
        node: &Node,
        op: Op,
        operands: [&Node; 2],
        gap: Gap,
    ) -> Lowered<Name> {
        let context = self.tree.context();
        let target = context.target_at(node.span.start);
        let flags = context.flags_at(node.span.start);
        let valid = target.valid(op);
        let ifstring = flags.has(FteFlag::Ifstring);
        let vectorlogic = flags.has(FteFlag::Vectorlogic);
        let string = operands.map(|operand| ifstring && operand.typed.etype == Some(Etype::String));
        // Each operand a value of one word, whatever its type, or a vector.
        for operand in operands {
            let read = operand.typed.ty.is_some()
                && matches!(
                    operand.typed.etype,
                    Some(
                        Etype::Float
                            | Etype::Entity
                            | Etype::String
                            | Etype::Function
                            | Etype::Field
                            | Etype::Integer
                            | Etype::Uint
                            | Etype::Pointer
                            | Etype::Vector
                    )
                );
            if !read {
                return Err(gap.into());
            }
        }
        let [lhs, rhs] = operands;
        let lhs_value = self.value(lhs)?;
        let and = matches!(op, Op::AndF | Op::AndI | Op::AndFi | Op::AndIf | Op::AndAny);
        let taken = if and {
            Taken::WhenFails
        } else {
            Taken::WhenHolds
        };
        let (lhs_read, made, jump) = self.logic_test(node, (lhs, lhs_value), taken, gap)?;
        let mark = self.copies.len();
        let rhs_value = self.value(rhs)?;
        let mut read = [
            (self.renamed(lhs_read.0, mark), lhs_read.1),
            (rhs_value, rhs.typed.constant),
        ];
        // `var_a.cast->type != ev_float`: a truth value is `ev_boolean`.
        let mut float =
            operands.map(|operand| operand.typed.ty == Some(Type::Simple(SimpleType::Float)));
        // A left operand the test made a float or a truth value is read as that.
        let mut string = string;
        match made {
            Some(LogicMade::Float) => float[0] = true,
            Some(LogicMade::Truth) => float[0] = false,
            None => {}
        }
        if made.is_some() {
            string[0] = false;
        }
        for (((value, float), operand), tested) in read
            .iter_mut()
            .zip(&mut float)
            .zip(operands)
            .zip([made.is_some(), false])
        {
            if vectorlogic && operand.typed.etype == Some(Etype::Vector) && !tested {
                *value = self.emit(node, None, Op::MulV, *value, Some(*value), gap)?;
                *float = true;
            }
        }
        // Two strings under `ifstring` are `!(!a || !b)` for `&&` and `!(!a && !b)` for `||`
        // ("just 3 extra instructions instead of 4").
        if string == [true, true] && jump.is_none() {
            let [a, b] = read;
            let not = Etype::String.logical_not(flags).ok_or(gap)?;
            let a = self.emit(node, None, not, a, None, gap)?;
            let b = self.emit(node, None, not, b, None, gap)?;
            let [integer, float] = if and {
                [Op::OrI, Op::OrF]
            } else {
                [Op::AndI, Op::AndF]
            };
            let (joined, not) = if target.valid(integer) {
                (integer, Op::NotI)
            } else {
                (float, Op::NotF)
            };
            let joined = self.emit(node, None, joined, a, Some(b), gap)?;
            return Ok(self
                .emit(node, node.typed.constant, not, joined, None, gap)?
                .0);
        }
        // A string under `ifstring` is compared with `""` (`QCC_MakeStringConst("")`), the left
        // operand's first, the right one's on the right.
        if string.contains(&true) {
            let index = u32::try_from(self.body.strings.len()).map_err(|_| Internal::TooLarge)?;
            self.body.strings.push(Vec::new());
            let empty = (Name::String(StringIndex::new(index)), None);
            let [lhs, rhs] = &mut read;
            if string[0] {
                *lhs = self.emit(node, None, Op::NeS, *lhs, Some(empty), gap)?;
            }
            if string[1] {
                *rhs = self.emit(node, None, Op::NeS, empty, Some(*rhs), gap)?;
            }
        }
        let [integer, integer_float, float_integer, floats] = if and {
            [Op::AndI, Op::AndIf, Op::AndFi, Op::AndF]
        } else {
            [Op::OrI, Op::OrIf, Op::OrFi, Op::OrF]
        };
        let chosen = match (valid, float) {
            (true, _) => op,
            (false, [false, false]) if target.valid(integer) => integer,
            (false, [false, true]) if target.valid(integer_float) => integer_float,
            (false, [true, false]) if target.valid(float_integer) => float_integer,
            (false, _) => floats,
        };
        let jump = jump.and_then(|at| self.short_jump(at, &mut read));
        let [lhs, rhs] = read;
        let before = self.body.statements.len();
        let value = self.emit(node, node.typed.constant, chosen, lhs, Some(rhs), gap)?;
        // FTEF-21.32: the jump lands on the operator's statement; an operator that folded drops
        // every statement from the jump on (`numstatements = logicjump-statements`).
        if let Some(at) = jump {
            if self.body.statements.len() > before {
                let last = self.next().saturating_sub(1);
                self.target(at, last);
            } else {
                self.truncate(at);
            }
        }
        Ok(value.0)
    }

    /// FTEF-21.32: under `lo` the left operand `lhs` of `&&` or `||`, read as `read`, is tested
    /// before the right operand is read: a vector under `ifvector` made its dot product with
    /// itself, a string under `ifstring` compared with `""`; then, unless it is a constant that
    /// is true, the jump past the right operand taken when it fails for `&&` and holds for
    /// `||`, the condition kept. The operand as the operator then reads it, what the test made
    /// it, and the jump's index.
    fn logic_test(
        &mut self,
        node: &Node,
        (lhs, read): (&Node, Name),
        taken: Taken,
        gap: Gap,
    ) -> Lowered<(Val, Option<LogicMade>, Option<usize>)> {
        let flags = self.tree.context().flags_at(node.span.start);
        let mut value = (read, lhs.typed.constant);
        if !flags.has(FteFlag::LogicopsOpt) {
            return Ok((value, None, None));
        }
        let mut made = None;
        match lhs.typed.etype {
            Some(Etype::Vector) if flags.has(FteFlag::Ifvector) => {
                value = self.emit(node, None, Op::MulV, value, Some(value), gap)?;
                made = Some(LogicMade::Float);
            }
            Some(Etype::String) if flags.has(FteFlag::Ifstring) => {
                let index =
                    u32::try_from(self.body.strings.len()).map_err(|_| Internal::TooLarge)?;
                self.body.strings.push(Vec::new());
                let empty = (Name::String(StringIndex::new(index)), None);
                value = self.emit(node, None, Op::NeS, value, Some(empty), gap)?;
                made = Some(LogicMade::Truth);
            }
            _ => {}
        }
        // `if (!QCC_Eval_Truth(QCC_SRef_EvalConst(lhsd), lhsd.cast, false))`.
        if value.1.is_some_and(Constant::truth) {
            return Ok((value, made, None));
        }
        let etype = match made {
            Some(LogicMade::Float) => Etype::Float,
            Some(LogicMade::Truth) => Etype::Integer,
            None if is_truth(lhs) => Etype::Integer,
            None => lhs.typed.etype.ok_or(gap)?,
        };
        let op = self.branch_op(node, etype, taken, gap)?;
        // `QCC_Generate_OP_IFNOT(lhsd, true)`: the operand is preserved, so no `NOT` before it
        // is dropped (FTEF-34.16).
        let at = self.jump_on(lhs, value.0, op, NotBefore::Kept, LiveCall::Copied)?;
        Ok((value, made, Some(at)))
    }

    /// The jump `QCC_Generate_OP_IFNOT` and `QCC_Generate_OP_IF` choose for a condition of basic
    /// type `etype`, taken when it is `taken`: a string's under `ifstring`, a float's under
    /// `iffloat` or where the target has it, else the integer's. A double and a 64-bit integer,
    /// compared with 0 first, are not covered yet.
    pub(super) fn branch_op(&self, at: &Node, etype: Etype, taken: Taken, gap: Gap) -> Lowered<Op> {
        let flags = self.tree.context().flags_at(at.span.start);
        let [holds, fails] = match etype {
            Etype::String if flags.has(FteFlag::Ifstring) => [Op::IfS, Op::IfnotS],
            Etype::Float
                if flags.has(FteFlag::Iffloat) || self.context_target(at).valid(Op::IfnotF) =>
            {
                [Op::IfF, Op::IfnotF]
            }
            Etype::Double | Etype::Int64 | Etype::Uint64 => return Err(gap.into()),
            _ => [Op::IfI, Op::IfnotI],
        };
        Ok(match taken {
            Taken::WhenHolds => holds,
            Taken::WhenFails => fails,
        })
    }

    /// FTEF-21.32: the jump of `&&` or `||` at `at` once the right operand and the operands'
    /// conversions are made: none when it would land on the next statement, nor when one
    /// statement with no side effect is all it would skip, which then takes its place, the
    /// operands `read` named as they are after; else the jump.
    fn short_jump(&mut self, at: usize, read: &mut [Val; 2]) -> Option<usize> {
        let skipped = self.body.statements.len().saturating_sub(at);
        let pointless = skipped == 1
            || (u32::try_from(skipped).is_ok_and(|skipped| skipped == PAIR_WORDS)
                && !self.has_side_effects(at.saturating_add(1)));
        if !pointless {
            return Some(at);
        }
        self.remove_statement(at);
        let index = u32::try_from(at).unwrap_or(u32::MAX);
        for value in read {
            value.0 = value.0.without_statement(index);
        }
        None
    }

    /// GMQ-26.1: `c ? a : b` of two arms of no value, its value unused: the condition tested,
    /// then one arm run, its value dropped, as `ast_ternary::codegen` runs it.
    pub(super) fn void_ternary(&mut self, node: &Node) -> Lowered<()> {
        let gap = Gap::Discarded(Expr::Ternary);
        let [condition, first, last] = node.children.as_slice() else {
            return Err(gap.into());
        };
        let (condition, first, last) = (
            self.node(*condition)?,
            self.node(*first)?,
            self.node(*last)?,
        );
        let op = node.typed.opcode.ok_or(gap)?;
        let test = self.test(condition, op, NotBefore::Droppable, LiveCall::Copied)?;
        self.discarded(first)?;
        let skip = self.jump(Op::Goto, None);
        self.land(test);
        self.discarded(last)?;
        self.land(skip);
        Ok(())
    }

    /// FTEF-30.3: `c ? a : b`, the jump the check chose past `a` when `c` does not hold, `a`
    /// stored by its size to a temporary, a `GOTO` past `b`, and `b` stored by its type to the
    /// same temporary, which is the value. An integer arm is made a float first where the
    /// target has no `OP_STORE_IF`, a truth value not; FTEF-30.18: a float first arm and an
    /// integer last, the last made a float; an integer first and a float last, the first's
    /// store `OP_STORE_IF`; two integers of one width, the same words. An arm made by the
    /// statement before its store is made in the temporary instead (FTEF-30.13); a call's
    /// value in the first arm is copied out of `RETURN` first (FTE-18.13). Arms of other types,
    /// one of more words than a vector's or copied by its size, and `c ?: b` are not covered
    /// yet.
    pub(super) fn ternary(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Ternary);
        let (condition, first, last) = match node.children.as_slice() {
            [condition, first, last] => (*condition, Some(*first), *last),
            [condition, last] => (*condition, None, *last),
            _ => return Err(gap.into()),
        };
        let (condition, last) = (self.node(condition)?, self.node(last)?);
        let first = first.map(|first| self.node(first)).transpose()?;
        let op = node.typed.opcode.ok_or(gap)?;
        let (test, (value, first_etype), by_size) = match first {
            Some(first) => {
                let test = self.test(condition, op, NotBefore::Droppable, LiveCall::Copied)?;
                let (value, etype) = self.ternary_arm(node, first, gap)?;
                // `switch(r.cast->size)`: the first arm is stored by its size; one of more than
                // three words is "oversized ternary result" (FTEF-30.10).
                let by_size = match self.arm_words(first, etype).ok_or(gap)? {
                    VECTOR_WORDS => Op::StoreV,
                    PAIR_WORDS => Op::StoreI64,
                    0 | 1 => Op::StoreF,
                    _ => return Err(gap.into()),
                };
                (test, (value, etype), by_size)
            }
            // FTE-8.3: `c ?: b` keeps the condition as the first arm, so the `NOT` that made it
            // is kept (FTEF-34.16), stored after the jump by `(r.cast->size>=3)?OP_STORE_V:
            // OP_STORE_F`.
            None => {
                let read = self.value(condition)?;
                let mark = self.copies.len();
                let test = self.jump_of(condition, read, op, NotBefore::Kept, LiveCall::Copied)?;
                let etype = condition.typed.etype.ok_or(gap)?;
                let by_size = if etype.words() >= VECTOR_WORDS {
                    Op::StoreV
                } else {
                    Op::StoreF
                };
                (test, (self.renamed(read, mark), etype), by_size)
            }
        };
        let (result, first_store) = if let Some(made) = self.made_last(value) {
            (made.c.ok_or(Internal::Unlowered)?, None)
        } else {
            let mut from = value;
            if value == Name::Return {
                // `QCC_ClobberDef` copies the call's whole value, by its size.
                let op = match self.live.take() {
                    Some(VECTOR_WORDS) => Op::StoreV,
                    Some(_) => Op::StoreF,
                    None => by_size,
                };
                let copy = Name::Made(self.next());
                self.push(BodyStatement {
                    a: Some(Name::Return),
                    b: Some(copy),
                    ..BodyStatement::bare(op)
                });
                from = copy;
            }
            let result = Name::Made(self.next());
            let at = self.body.statements.len();
            self.push(BodyStatement {
                a: Some(from),
                b: Some(result),
                ..BodyStatement::bare(by_size)
            });
            (result, Some(at))
        };
        let skip = self.jump(Op::Goto, None);
        self.land(test);
        let (value, last_etype) = self.ternary_arm(node, last, gap)?;
        let plain = !is_truth(first.unwrap_or(condition)) && !is_truth(last);
        let (value, last_etype) = match (first_etype, last_etype) {
            (Etype::Float, Etype::Integer | Etype::Uint) if plain => {
                let float = self.convert(node, (value, None), last_etype, Etype::Float, gap)?;
                (float.0, Etype::Float)
            }
            _ => (value, last_etype),
        };
        let null = |arm: &Node| arm.typed.constant.is_some_and(Constant::null);
        let last_etype = match (first_etype, last_etype) {
            (a, b) if a == b => last_etype,
            (Etype::Integer, Etype::Float) if plain => {
                let store = first_store
                    .and_then(|at| self.body.statements.get_mut(at))
                    .filter(|store| matches!(store.op, Op::StoreF | Op::StoreI))
                    .ok_or(gap)?;
                store.op = Op::StoreIf;
                last_etype
            }
            (
                Etype::Integer | Etype::Uint | Etype::Int64 | Etype::Uint64,
                Etype::Integer | Etype::Uint | Etype::Int64 | Etype::Uint64,
            ) if first_etype.words() == last_etype.words() => last_etype,
            // FTEF-30.3: a null arm takes the other's type when they are of one size, so a null
            // last arm is stored by the first arm's type.
            _ if first_etype.words() == last_etype.words() && null(last) => first_etype,
            _ if first_etype.words() == last_etype.words() && null(first.unwrap_or(condition)) => {
                last_etype
            }
            _ => return Err(gap.into()),
        };
        // FTEF-30.20: a type copied by its size is stored by its pieces, as an assignment
        // copies it.
        if matches!(
            last_etype,
            Etype::Struct | Etype::Union | Etype::Variant | Etype::Double
        ) {
            let words = self.arm_words(last, last_etype).ok_or(gap)?;
            for (op, word, _) in self
                .context_target(node)
                .initialiser_pieces(words, Op::StoreF)
            {
                self.push(BodyStatement {
                    a: value.word(word),
                    b: result.word(word),
                    ..BodyStatement::bare(op)
                });
            }
            self.land(skip);
            return Ok(result);
        }
        let by_type = match definition_store(last_etype) {
            Some(Op::StoreI) if !self.context_target(node).valid(Op::StoreI) => Op::StoreF,
            Some(store) => store,
            None if matches!(last_etype, Etype::Int64 | Etype::Uint64) => Op::StoreI64,
            None => return Err(gap.into()),
        };
        if value != Name::Return
            && let Some(made) = self.made_last(value)
        {
            made.c = Some(result);
        } else {
            self.push(BodyStatement {
                a: Some(value),
                b: Some(result),
                ..BodyStatement::bare(by_type)
            });
        }
        self.land(skip);
        Ok(result)
    }

    /// An arm of the ternary `node` read, an integer made a float where the target has no
    /// `OP_STORE_IF` and it is no truth value (`val.cast->type == ev_integer`), with the basic
    /// type it then has.
    fn ternary_arm(&mut self, node: &Node, arm: &Node, gap: Gap) -> Lowered<(Name, Etype)> {
        let etype = arm.typed.etype.ok_or(gap)?;
        if etype == Etype::Void {
            return Err(gap.into());
        }
        let value = self.value(arm)?;
        if etype == Etype::Integer
            && !is_truth(arm)
            && !self.context_target(node).valid(Op::StoreIf)
        {
            let float =
                self.convert(node, (value, arm.typed.constant), etype, Etype::Float, gap)?;
            return Ok((float.0, Etype::Float));
        }
        Ok((value, etype))
    }

    /// The words of an arm of a ternary of basic type `etype`: a struct's or a union's its
    /// layout's.
    fn arm_words(&self, arm: &Node, etype: Etype) -> Option<u32> {
        match etype {
            Etype::Struct | Etype::Union => Some(self.shape_of(arm.typed.ty.as_ref()?)?.words),
            Etype::Variant => Some(VECTOR_WORDS),
            Etype::Double => Some(PAIR_WORDS),
            _ => Some(etype.words()),
        }
    }

    /// FTEF-30.21: `!a`, the `NOT` of the operand's type into a temporary, an integer's,
    /// unsigned integer's or pointer's `OP_NOT_I`. One the check folded is its constant, once
    /// the operand's statements are emitted (FTEF-26.3); one the target has not is emulated
    /// (FTEF-27.17).
    pub(super) fn not(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Not);
        let operand = self.only_child(node)?;
        let float = Type::Simple(SimpleType::Float);
        let flags = self.tree.context().flags_at(node.span.start);
        let op = match (&operand.typed.ty, operand.typed.etype) {
            (Some(ty), _) if as_stored(ty, &float) => Op::NotF,
            (_, Some(etype)) if etype != Etype::Float => etype.logical_not(flags).ok_or(gap)?,
            _ => return Err(gap.into()),
        };
        let read = (self.value(operand)?, operand.typed.constant);
        // FTEF-26.3: `!` of a constant the check folded is the constant it folded to, once the
        // operand's statements are emitted: `!(0 & f())` still calls `f`.
        if let Some(folded) = node.typed.constant {
            return Ok(self.make(folded, gap)?.0);
        }
        // FTEF-27.17: one the target has not is emulated.
        if !self.context_target(node).valid(op) {
            return Ok(self.emit(node, None, op, read, None, gap)?.0);
        }
        Ok(self.not_of(op, read.0))
    }

    /// The `NOT` `op` of `operand`, made. A call's value, or a word of it, the `NOT` reads is
    /// freed, and live again if a jump drops the `NOT` (FTEF-34.16).
    pub(super) fn not_of(&mut self, op: Op, operand: Name) -> Name {
        let live = self.live;
        let made = Name::Made(self.next());
        self.push(BodyStatement {
            a: Some(operand),
            c: Some(made),
            ..BodyStatement::bare(op)
        });
        self.not_of_return = None;
        if matches!(operand, Name::Return | Name::ReturnWord(_)) {
            self.live = None;
            self.not_of_return = live;
        }
        made
    }
}

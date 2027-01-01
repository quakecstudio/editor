// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseStatement, QCC_UngenerateStatements

//! The statements that choose and repeat: `if`, `while`, `do`, `for` and `switch`.

use qc_progs::Op;
use qc_sema::tree::{ConstType, IfTest, Kind, Node, NodeId, Outcome, Stmt};
use qc_sema::{Etype, SimpleType, Type};

use super::Fteqcc;
use super::constants::{Val, constant_zero, float_immediate, float_zero};
use super::gap::{Gap, Lowered};
use super::jumps::{LiveCall, NotBefore};
use super::tree::as_stored;
use crate::Internal;
use crate::ir::{BodyStatement, Effect, Name};

/// The arm of an `if` a constant condition takes; the other is generated and dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Arm {
    /// The statement after the condition.
    Then,
    /// The `else` statement, or none.
    Otherwise,
}

/// A `case` label of a `switch`: its value, and its end for a range, none for `default`, and
/// what each names; the
/// jump the check chose for it, of a 0 or a range with no `OP_SWITCH_*`; where it stands.
pub(super) struct Case {
    pub(super) values: Vec<NodeId>,
    pub(super) names: Vec<Name>,
    pub(super) op: Option<Op>,
    pub(super) at: u32,
}

/// A loop's `break`s and `continue`s, each a `GOTO` whose target is set at its end.
#[derive(Default)]
pub(super) struct Loop {
    pub(super) breaks: Vec<usize>,
    pub(super) continues: Vec<usize>,
}

impl Fteqcc<'_, '_> {
    /// FTEF-34.2: `if (c) a; else b;`, the jump the check chose past `a` when `c` does not
    /// hold (holds, for `if not`), and a `GOTO` past `b` after `a`. A constant condition is no
    /// test: the branch it never takes is generated and dropped, what it made kept
    /// (`QCC_UngenerateStatements`).
    pub(super) fn if_stmt(&mut self, node: &Node, test: IfTest) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::If(test));
        let outcome = test.outcome();
        let (condition, then, otherwise) = match node.children.as_slice() {
            [condition, then] => (*condition, *then, None),
            [condition, then, otherwise] => (*condition, *then, Some(*otherwise)),
            _ => return Err(gap.into()),
        };
        let condition = self.node(condition)?;
        let Some(op) = node.typed.opcode else {
            let constant = condition.typed.constant.ok_or(gap)?;
            let zero = constant_zero(constant);
            if test == IfTest::Bang && constant.const_type() == ConstType::Float {
                // FTEF-34.2: `!c` folds, and the constant it folds to is made.
                let at = self.next();
                let not = float_immediate(if zero { 1.0 } else { 0.0 });
                self.body.effects.push((at, Effect::Make(not)));
            }
            let arm = if zero == (outcome == Outcome::Holds) {
                Arm::Otherwise
            } else {
                Arm::Then
            };
            return self.constant_if(condition, arm, then, otherwise);
        };
        let float = Type::Simple(SimpleType::Float);
        let not = match &condition.typed.ty {
            Some(ty) if test == IfTest::Bang && as_stored(ty, &float) => Some(Op::NotF),
            Some(Type::Simple(SimpleType::String)) if test == IfTest::Bang => {
                let flags = self.tree.context().flags_at(condition.span.start);
                Etype::String.logical_not(flags)
            }
            _ => None,
        };
        let test = if let Some(not) = not {
            // FTEF-34.2: `if !(c)` of a float or a string tests `!c` as `if` tests a condition.
            let tested = self.value(condition)?;
            let made = self.not_of(not, tested);
            self.jump_of(condition, made, op, NotBefore::Droppable, LiveCall::Copied)?
        } else {
            self.test(condition, op, NotBefore::Droppable, LiveCall::Copied)?
        };
        self.statement(self.node(then)?)?;
        let Some(otherwise) = otherwise else {
            self.land(test);
            return Ok(());
        };
        let skip = self.jump(Op::Goto, None);
        self.land(test);
        self.statement(self.node(otherwise)?)?;
        self.land(skip);
        Ok(())
    }

    /// FTEF-34.2: `if (c) a; else b;` of a constant `c`, which takes `arm`: for `b`, a `GOTO`
    /// past `a`, then `a`, both dropped; for `a`, `a`, then a `GOTO` past `b` and `b`, both
    /// dropped. A label or a `case` in a dropped branch is not lowered.
    fn constant_if(
        &mut self,
        condition: &Node,
        arm: Arm,
        then: NodeId,
        otherwise: Option<NodeId>,
    ) -> Lowered<()> {
        let skips = arm == Arm::Otherwise;
        self.value(condition)?;
        let start = self.body.statements.len();
        if skips {
            self.jump(Op::Goto, None);
        }
        self.statement(self.node(then)?)?;
        if skips {
            self.truncate(start);
        }
        let Some(otherwise) = otherwise else {
            return Ok(());
        };
        let here = self.body.statements.len();
        if !skips {
            self.jump(Op::Goto, None);
        }
        self.statement(self.node(otherwise)?)?;
        if !skips {
            self.truncate(here);
        }
        Ok(())
    }

    /// FTEF-34.3: `while (c) s`: the jump the check chose past the loop when `c` does not hold
    /// (holds, for `until`), `s`, and a `GOTO` back to the test. A `break` leaves the loop and a
    /// `continue` goes to the test. A constant float condition is no test: a `GOTO` past the
    /// loop when the loop never runs, and nothing when it runs until a `break`.
    pub(super) fn while_stmt(&mut self, node: &Node, outcome: Outcome) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::While(outcome));
        let [condition, body] = node.children.as_slice() else {
            return Err(gap.into());
        };
        let condition = self.node(*condition)?;
        let top = self.next();
        let test = if let Some(zero) = float_zero(condition) {
            self.value(condition)?;
            (zero == (outcome == Outcome::Holds)).then(|| self.jump(Op::Goto, None))
        } else {
            let op = node.typed.opcode.ok_or(gap)?;
            Some(self.test(condition, op, NotBefore::Droppable, LiveCall::Copied)?)
        };
        self.loops.push(Loop::default());
        self.statement(self.node(*body)?)?;
        let back = self.jump(Op::Goto, None);
        self.target(back, top);
        if let Some(test) = test {
            self.land(test);
        }
        self.close_loop(top)
    }

    /// FTEF-34.3: `do s while (c);`: `s`, then the jump the check chose back to `s` when `c`
    /// holds (fails, for `until`). A `break` leaves the loop and a `continue` goes to the test.
    /// A constant condition is no test: a `GOTO` back when the loop repeats, and nothing when
    /// it does not. A constant string is not covered yet.
    pub(super) fn do_stmt(&mut self, node: &Node, outcome: Outcome) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::Do(outcome));
        let [body, condition] = node.children.as_slice() else {
            return Err(gap.into());
        };
        let top = self.next();
        self.loops.push(Loop::default());
        self.statement(self.node(*body)?)?;
        let at = self.next();
        let condition = self.node(*condition)?;
        if let Some(constant) = condition.typed.constant {
            if constant.const_type() == ConstType::String {
                return Err(gap.into());
            }
            self.value(condition)?;
            let [word, ..] = constant.words();
            if (word == 0) == (outcome == Outcome::Fails) {
                let back = self.jump(Op::Goto, None);
                self.target(back, top);
            }
        } else {
            let op = node.typed.opcode.ok_or(gap)?;
            let test = self.test(condition, op, NotBefore::Droppable, LiveCall::Copied)?;
            self.target(test, top);
        }
        self.close_loop(at)
    }

    /// FTEF-34.3: `for (init; c; step) s`: the init clause, its values discarded, the `IFNOT` the
    /// check chose past the loop of the last condition (none without one), `s`, the step's
    /// statements, read before `s` and moved after it with the values and blocks they make, and a
    /// `GOTO` back to the condition. A `break` leaves the loop and a `continue` goes to the step. A
    /// step that jumps is not covered.
    pub(super) fn for_stmt(&mut self, node: &Node) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::For);
        let [init, condition, step, body] = node.children.as_slice() else {
            return Err(gap.into());
        };
        let begin = self.next();
        self.body.effects.push((begin, Effect::ForBegin));
        for &id in &self.node(*init)?.children {
            let child = self.node(id)?;
            match child.kind {
                Kind::Local(_) => self.local(child)?,
                Kind::Stmt(Stmt::Local) => {
                    for &id in &child.children {
                        self.local(self.node(id)?)?;
                    }
                }
                _ => self.discarded(child)?,
            }
        }
        self.live = None;
        let top = self.next();
        let test = match self.node(*condition)?.children.split_last() {
            Some((last, first)) => {
                for &id in first {
                    self.value(self.node(id)?)?;
                }
                let op = node.typed.opcode.ok_or(gap)?;
                Some(self.test(
                    self.node(*last)?,
                    op,
                    NotBefore::Droppable,
                    LiveCall::Tested,
                )?)
            }
            None => None,
        };
        let before_step = self.body.statements.len();
        let from = self.next();
        for &id in &self.node(*step)?.children {
            self.discarded(self.node(id)?)?;
        }
        self.live = None;
        let mut moved = self.body.statements.split_off(before_step);
        let jumps = moved.iter().any(|statement| {
            [statement.a, statement.b, statement.c]
                .iter()
                .any(|name| matches!(name, Some(Name::Jump(_))))
        });
        if jumps {
            return Err(gap.into());
        }
        let blocks: Vec<(u32, Effect)> = (self.body.effects)
            .extract_if(.., |(at, effect)| *at >= from && effect.is_block())
            .collect();
        self.loops.push(Loop::default());
        self.statement(self.node(*body)?)?;
        let next = self.next();
        let by = next.saturating_sub(from);
        for statement in &mut moved {
            statement.shift_made(from, by);
        }
        let blocks = blocks
            .into_iter()
            .map(|(at, effect)| (at.saturating_add(by), effect.moved(by)));
        self.body.effects.extend(blocks);
        self.body.statements.extend(moved);
        let back = self.jump(Op::Goto, None);
        self.target(back, top);
        if let Some(test) = test {
            self.land(test);
        }
        self.close_loop(next)?;
        let end = self.next();
        self.body.effects.push((end, Effect::ForEnd));
        Ok(())
    }

    /// Ends the innermost loop: its `break`s go to the next statement, its `continue`s to
    /// `continued`.
    pub(super) fn close_loop(&mut self, continued: u32) -> Lowered<()> {
        let ended = self.loops.pop().ok_or(Internal::Unlowered)?;
        let end = self.next();
        for at in ended.breaks {
            self.target(at, end);
        }
        for at in ended.continues {
            self.target(at, continued);
        }
        Ok(())
    }

    /// FTEF-34.5: `switch (e) s`: `e`, a call's value copied out of `RETURN`; the jump the
    /// check chose to the table after `s`, `OP_SWITCH_*` of `e` or a `GOTO`; `s`, then a `GOTO`
    /// past the table unless `s` ends by jumping away and nothing lands after it; the table,
    /// each `case` an `OP_CASE` or `OP_CASERANGE`, or a comparison and its jump, then a `GOTO`
    /// to `default`. A `break` leaves the switch, a `continue` belongs to the loop around it.
    /// A case of another type than the switch's is converted to it where the table reads it.
    pub(super) fn switch(&mut self, node: &Node) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::Switch);
        let op = node.typed.opcode.ok_or(gap)?;
        let [scrutinee, body @ ..] = node.children.as_slice() else {
            return Err(gap.into());
        };
        let scrutinee = self.node(*scrutinee)?;
        let ty = scrutinee.typed.ty.as_ref().ok_or(gap)?;
        let mut tested = self.value(scrutinee)?;
        // FTE-18.13: the jump copies a call's value the cases still read.
        if self.live.is_some() {
            let mark = self.copies.len();
            self.clobber();
            tested = self.renamed(tested, mark);
        }
        let table = self.jump(op, (op != Op::Goto).then_some(tested));
        let start = self.next();
        self.loops.push(Loop::default());
        self.switches.push(Vec::new());
        for &id in body {
            self.statement(self.node(id)?)?;
        }
        let cases = self.switches.pop().ok_or(Internal::Unlowered)?;
        let ended = self.loops.pop().ok_or(Internal::Unlowered)?;
        if !ended.continues.is_empty() {
            let outer = self.loops.last_mut().ok_or(gap)?;
            outer.continues.extend(ended.continues);
        }
        let here = self.next();
        let jumps_out = here != start
            && self
                .body
                .statements
                .last()
                .is_some_and(|last| matches!(last.op, Op::Return | Op::Done | Op::Goto));
        // FTE-3.7: a `case` at the statement after the body, or a jump to it, lands there.
        let landed = cases.iter().any(|case| case.at == here)
            || self.body.statements.iter().any(|statement| {
                [statement.a, statement.b, statement.c].contains(&Some(Name::Jump(here)))
            });
        let past = (!jumps_out || landed).then(|| self.jump(Op::Goto, None));
        self.land(table);
        let mut default = None;
        for case in cases {
            let values = case
                .values
                .iter()
                .map(|&id| self.node(id))
                .collect::<Result<Vec<_>, _>>()?;
            // A case of another type is converted to the switch's where the table reads it, a
            // constant made there.
            let mut vals: Vec<Val> = Vec::with_capacity(values.len());
            for (&name, value) in case.names.iter().zip(&values) {
                vals.push(if value.typed.ty.as_ref() == Some(ty) {
                    (name, value.typed.constant)
                } else {
                    let to = self.function.index.etype(ty).ok_or(gap)?;
                    self.converted(node, value, name, to, gap)?
                });
            }
            let names: Vec<Name> = vals.iter().map(|&(name, _)| name).collect();
            let on = (tested, scrutinee.typed.constant);
            let jump = match (values.as_slice(), names.as_slice(), op) {
                ([], _, _) => {
                    default = Some(case.at);
                    continue;
                }
                // A case of 0 is the test of the value itself.
                ([value], _, Op::Goto)
                    if value
                        .typed
                        .constant
                        .is_some_and(|c| matches!(c.words(), [0, ..])) =>
                {
                    let op = case.op.ok_or(gap)?;
                    self.jump_of(
                        scrutinee,
                        tested,
                        op,
                        NotBefore::Droppable,
                        LiveCall::Copied,
                    )?
                }
                ([_], [value], Op::Goto) => {
                    let eq = self
                        .function
                        .index
                        .etype(ty)
                        .and_then(Etype::switch_eq)
                        .ok_or(gap)?;
                    // `QCC_PR_StatementFlags` of the comparison: folded of two constants,
                    // emulated where the target lacks it.
                    let case = vals.first().copied().unwrap_or((*value, None));
                    let equal = self.emit(node, None, eq, on, Some(case), gap)?.0;
                    self.jump(Op::IfI, Some(equal))
                }
                ([_, _], [_, _], Op::Goto) => {
                    let (ge, le, and) = self
                        .function
                        .index
                        .etype(ty)
                        .and_then(Etype::case_range)
                        .ok_or(gap)?;
                    let op = case.op.ok_or(gap)?;
                    let (Some(&min), Some(&max)) = (vals.first(), vals.get(1)) else {
                        return Err(gap.into());
                    };
                    let above = self.emit(node, None, ge, on, Some(min), gap)?;
                    let below = self.emit(node, None, le, on, Some(max), gap)?;
                    let within = self.emit(node, None, and, above, Some(below), gap)?.0;
                    self.jump(op, Some(within))
                }
                ([_], [value], _) => self.jump(Op::Case, Some(*value)),
                ([_, _], [low, high], _) => {
                    let at = self.body.statements.len();
                    self.push(BodyStatement {
                        a: Some(*low),
                        b: Some(*high),
                        ..BodyStatement::bare(Op::Caserange)
                    });
                    at
                }
                _ => return Err(gap.into()),
            };
            self.target(jump, case.at);
        }
        if let Some(at) = default {
            let jump = self.jump(Op::Goto, None);
            self.target(jump, at);
        }
        if let Some(past) = past {
            self.land(past);
        }
        let end = self.next();
        for at in ended.breaks {
            self.target(at, end);
        }
        Ok(())
    }
}

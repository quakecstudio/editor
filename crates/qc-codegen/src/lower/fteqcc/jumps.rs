// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_Generate_OP_IF, QCC_Generate_OP_IFNOT, QCC_PR_StatementFlags

//! Jumps: the test of a condition, `goto` and labels, and where a jump lands.

use qc_preproc::FteFlag;
use qc_progs::{Op, OpcodeTarget};
use qc_sema::tree::{Expr, Kind, Node, Stmt};
use qc_sema::{SimpleType, Type};

use super::Fteqcc;
use super::constants::float_immediate;
use super::gap::{Gap, Lowered};
use crate::Internal;
use crate::ir::{BodyStatement, Name, StatementIndex};

/// What a conditional jump does with a call's value still live in `RETURN` (FTE-18.13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LiveCall {
    /// It copies it out first, as `if`, `while` and `do` do.
    Copied,
    /// It tests `RETURN` itself, as `for` does.
    Tested,
}

/// Whether a jump may drop the `NOT` that made its condition (FTEF-34.16).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NotBefore {
    /// An `IFNOT` of it drops it and is the `IF` of its operand.
    Droppable,
    /// The condition is the value read after the jump, as `&&`'s, `||`'s and `c ?: b`'s
    /// left operand is (`QCC_Generate_OP_IFNOT(lhsd, true)`), so it stays.
    Kept,
}

/// FTEF-34.16: the `IF` the `IFNOT` `jump` of a condition the `NOT` `not` made is shortened
/// to, testing the `NOT`'s operand, `QCC_PR_StatementFlags`: `OP_IFNOT_I` shortens `NOT_F`,
/// `NOT_FNC` and `NOT_ENT`, to `OP_IF_F` for a `NOT_F` where `target` has it and `OP_IF_I`
/// otherwise; `OP_IFNOT_F` shortens `NOT_F` to `OP_IF_F`, and `OP_IFNOT_S` `NOT_S` to
/// `OP_IF_S`; any other pair is not shortened.
fn shortened(jump: Op, not: Op, target: &OpcodeTarget) -> Option<Op> {
    match (jump, not) {
        (Op::IfnotI, Op::NotF) if target.valid(Op::IfF) => Some(Op::IfF),
        (Op::IfnotI, Op::NotF | Op::NotFnc | Op::NotEnt) => Some(Op::IfI),
        (Op::IfnotF, Op::NotF) => Some(Op::IfF),
        (Op::IfnotS, Op::NotS) => Some(Op::IfS),
        _ => None,
    }
}

impl Fteqcc<'_, '_> {
    /// GMQ-19.3: a computed `goto`'s target: a ternary the jump the check chose on its condition
    /// to its second arm, each arm a computed `goto` (a constant condition, which the check
    /// folded, has only the arm it takes); a name a `GOTO` to its label.
    pub(super) fn computed_goto(&mut self, node: &Node) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::Goto);
        match (node.kind, node.children.as_slice()) {
            (Kind::Expr(Expr::Ternary), [_, taken]) => self.computed_goto(self.node(*taken)?),
            (Kind::Expr(Expr::Ternary), [condition, then, otherwise]) => {
                let op = node.typed.opcode.ok_or(gap)?;
                let test = self.test(
                    self.node(*condition)?,
                    op,
                    NotBefore::Droppable,
                    LiveCall::Copied,
                )?;
                self.computed_goto(self.node(*then)?)?;
                self.land(test);
                self.computed_goto(self.node(*otherwise)?)
            }
            (Kind::Expr(Expr::Name), []) => {
                let name = self.tree.label(node).ok_or(gap)?;
                let at = self.jump(Op::Goto, None);
                self.gotos.push((at, name.to_owned()));
                Ok(())
            }
            _ => Err(gap.into()),
        }
    }

    /// The jump `op` the check chose of `condition` by its type; its index, its target to be
    /// set. A call's value still live is copied before the jump, or for `call`
    /// [`LiveCall::Tested`] tested and left live (FTE-18.13); an `IFNOT` drops a `NOT` before
    /// it as `not` lets it (FTEF-34.16).
    pub(super) fn test(
        &mut self,
        condition: &Node,
        op: Op,
        not: NotBefore,
        call: LiveCall,
    ) -> Lowered<usize> {
        let tested = self.value(condition)?;
        self.jump_of(condition, tested, op, not, call)
    }

    /// The jump `op` of `condition`, read as `tested`, as [`Fteqcc::test`] makes it. A vector
    /// under `ifvector` is tested by its `NOT_V`, which the jump the check chose for the other
    /// outcome reads and no jump drops (FTEF-30.21).
    pub(super) fn jump_of(
        &mut self,
        condition: &Node,
        tested: Name,
        op: Op,
        not: NotBefore,
        call: LiveCall,
    ) -> Lowered<usize> {
        if condition.typed.ty == Some(Type::Simple(SimpleType::Vector))
            && self
                .tree
                .context()
                .flags_at(condition.span.start)
                .has(FteFlag::Ifvector)
        {
            let made = Name::Made(self.next());
            self.push(BodyStatement {
                a: Some(tested),
                c: Some(made),
                ..BodyStatement::bare(Op::NotV)
            });
            return Ok(self.jump(op, Some(made)));
        }
        self.jump_on(condition, tested, op, not, call)
    }

    /// The jump `op` of `condition`, read as `tested`, once [`Fteqcc::jump_of`] has made a
    /// vector's `NOT_V`: a call's value still live copied first, an `IFNOT` of a `NOT` the
    /// statement before made shortened to the `IF` of its operand (FTEF-34.16), and a float's or
    /// a string's jump the target lacks a comparison with 0 (FTEF-30.19).
    pub(super) fn jump_on(
        &mut self,
        condition: &Node,
        mut tested: Name,
        mut op: Op,
        not: NotBefore,
        call: LiveCall,
    ) -> Lowered<usize> {
        if self.live.is_some() && call == LiveCall::Copied {
            let mark = self.copies.len();
            self.clobber();
            tested = self.renamed(tested, mark);
        }
        let target = self.context_target(condition);
        if not == NotBefore::Droppable
            && let Some(made) = self.made_last(tested)
            && let Some(short) = shortened(op, made.op, &target)
        {
            let not = *made;
            op = short;
            self.body.statements.pop();
            let at = self.next();
            let effects = not.effects(StatementIndex::new(at));
            self.body
                .effects
                .extend(effects.into_iter().map(|effect| (at, effect)));
            tested = not.a.ok_or(Internal::Unlowered)?;
            // FTE-18.13: a call's value the `NOT` read is live again, and the jump copies it.
            if matches!(tested, Name::Return | Name::ReturnWord(_)) {
                self.live = self.not_of_return.take();
                if call == LiveCall::Copied {
                    let mark = self.copies.len();
                    self.clobber();
                    tested = self.renamed(tested, mark);
                }
            }
        }
        // FTEF-30.19: a float's or a string's jump the target lacks is the integer one of a
        // comparison with the float 0 (`QCC_PR_StatementFlags`: `var_a =
        // QCC_PR_Statement(&pr_opcodes[OP_NE_F], var_a, tmp, NULL); op =
        // &pr_opcodes[OP_IFNOT_I];`).
        let compared = match op {
            Op::IfF | Op::IfnotF => Some(Op::NeF),
            Op::IfS | Op::IfnotS => Some(Op::NeS),
            _ => None,
        };
        let (op, tested) = match compared {
            Some(compare) if !self.context_target(condition).valid(op) => {
                let jump = if matches!(op, Op::IfF | Op::IfS) {
                    Op::IfI
                } else {
                    Op::IfnotI
                };
                (jump, self.made(compare, tested, float_immediate(0.0)))
            }
            _ => (op, tested),
        };
        // `for`'s jump is the condition's statement made a jump: a call's value is still live.
        let live = self.live;
        let at = self.jump(op, Some(tested));
        if call == LiveCall::Tested {
            self.live = live;
        }
        Ok(at)
    }

    /// Emits the jump `op`, of `tested` if it is conditional, its target to be set by
    /// [`Fteqcc::land`]; its index.
    pub(super) fn jump(&mut self, op: Op, tested: Option<Name>) -> usize {
        let at = self.body.statements.len();
        self.push(BodyStatement {
            a: tested,
            ..BodyStatement::bare(op)
        });
        at
    }

    /// FTEF-34.12, GMQ-19.1: each `goto` jumps to the first label of its name. The check
    /// refuses a `goto` with no such label, so one here is a tree no body has.
    pub(super) fn land_gotos(&mut self) -> Lowered<()> {
        for (at, name) in std::mem::take(&mut self.gotos) {
            let (_, to) = self
                .labels
                .iter()
                .find(|(label, _)| *label == name)
                .ok_or(Internal::Unlowered)?;
            self.target(at, *to);
        }
        Ok(())
    }

    /// Sets the target of the jump at `at` to the next statement.
    pub(super) fn land(&mut self, at: usize) {
        let next = self.next();
        self.target(at, next);
    }

    /// Sets the target of the jump at `at` to the statement `to`.
    pub(super) fn target(&mut self, at: usize, to: u32) {
        if let Some(jump) = self.body.statements.get_mut(at) {
            let to = Some(Name::Jump(to));
            match jump.op {
                Op::Goto => jump.a = to,
                Op::Caserange => jump.c = to,
                _ => jump.b = to,
            }
        }
    }
}

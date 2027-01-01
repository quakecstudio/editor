// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_StatementFlags, QCC_ClobberDef, QCC_CollapseStore, QCC_OpHasSideEffects, QCC_UngenerateStatements

//! The statements emitted so far: adding one, and changing or removing the last ones.

use qc_progs::{Op, OpcodeTarget};
use qc_sema::Opcode;

use super::Fteqcc;
use super::call_value::CallValue;
use crate::ir::{BodyStatement, Effect, Name, StatementIndex};

impl Fteqcc<'_, '_> {
    /// `OP_STORE_F` of `value` to `to`.
    pub(super) fn store(&mut self, value: Name, to: Name) {
        self.push(BodyStatement {
            a: Some(value),
            b: Some(to),
            ..BodyStatement::bare(Op::StoreF)
        });
    }

    /// The constant `value` made where it is, then stored to `to`.
    pub(super) fn store_made(&mut self, value: Name, to: Name) {
        let at = self.next();
        self.body.effects.push((at, Effect::Make(value)));
        self.store(value, to);
    }

    /// The index the next statement takes.
    pub(super) fn next(&self) -> u32 {
        u32::try_from(self.body.statements.len()).unwrap_or(u32::MAX)
    }

    /// Emits `statement`; a call's value it reads is no longer live.
    pub(super) fn push(&mut self, statement: BodyStatement) {
        // A call's value read, whole or a word of it, is no longer live (FTE-18.13).
        let reads = |name| matches!(name, Some(Name::Return | Name::ReturnWord(_)));
        if reads(statement.a) || reads(statement.b) {
            self.live = None;
        }
        self.body.statements.push(statement);
    }

    /// Emits `op` of `a` and `b` into a temporary, which it names.
    pub(super) fn made(&mut self, op: Op, a: Name, b: Name) -> Name {
        let made = Name::Made(self.next());
        self.push(BodyStatement {
            a: Some(a),
            b: Some(b),
            c: Some(made),
            ..BodyStatement::bare(op)
        });
        made
    }

    /// `op` of `a` alone into a temporary.
    pub(super) fn made_from(&mut self, op: Op, a: Name) -> Name {
        let made = Name::Made(self.next());
        self.push(BodyStatement {
            a: Some(a),
            c: Some(made),
            ..BodyStatement::bare(op)
        });
        made
    }

    /// FTE-18.13: `QCC_ClobberDef(&def_ret)`, a call's value still to be read copied out of
    /// `RETURN` by its type before a call overwrites it.
    pub(super) fn clobber(&mut self) {
        if let Some(value) = self.live.take() {
            let copy = self.copy_return(value);
            self.copies.push(copy);
        }
    }

    /// FTE-18.5: the call's value `value` copied out of `RETURN` to a temporary of its words by
    /// its type's store, which writes one word of a struct's.
    pub(super) fn copy_return(&mut self, value: CallValue) -> Name {
        let at = self.next();
        let copy = Name::Made(at);
        // FTEF-27.20: an `OP_STORE_I64` the target lacks is an `OP_STORE_FLD` of each word.
        let stores = match value.store() {
            Op::StoreI64 if !self.statement_target().valid(Op::StoreI64) => {
                vec![Op::StoreFld; 2]
            }
            store => vec![store],
        };
        let whole = stores.len() == 1 && !value.exceeds_store();
        if !whole {
            let block = Effect::Block(value.words());
            self.body.effects.push((at, block));
        }
        for (word, store) in (0..).zip(stores) {
            let (from, to) = if whole {
                (Some(Name::Return), copy)
            } else {
                (Name::Return.word(word), Name::MadeWord(at, word))
            };
            self.push(BodyStatement {
                a: from,
                b: Some(to),
                ..BodyStatement::bare(store)
            });
        }
        copy
    }

    /// The output target where the statement being lowered starts (FTEF-25).
    fn statement_target(&self) -> OpcodeTarget {
        let start = self.body.origins.last().map_or(0, |&(_, start)| start);
        self.tree.context().target_at(start)
    }

    /// A call was made: `value` is what it left in `RETURN`, still to be read.
    pub(super) fn returns(&mut self, value: Option<CallValue>) {
        self.returned = value;
        self.live = value;
    }

    /// What `name`, read before the copies from `mark` on, names now: a call's value the first
    /// of them copied out of `RETURN` is the copy, and its first word the copy itself
    /// (FTEF-31.27).
    pub(super) fn renamed(&self, name: Name, mark: usize) -> Name {
        match (name, self.copies.get(mark)) {
            (Name::Return | Name::ReturnWord(0), Some(&copy)) => copy,
            (Name::ReturnWord(word), Some(&copy)) => copy.word(word).unwrap_or(name),
            _ => name,
        }
    }

    /// The last statement, when it made `value`, a temporary; FTEF-31.43: or the block one
    /// load filled, which is then no block.
    pub(super) fn made_last(&mut self, value: Name) -> Option<&mut BodyStatement> {
        let last = u32::try_from(self.body.statements.len().checked_sub(1)?).ok()?;
        let made = Name::Made(last);
        let block = self
            .body
            .effects
            .last()
            .is_some_and(|&(at, effect)| at == last && matches!(effect, Effect::Block(_)));
        let filled = block
            && self
                .body
                .statements
                .last()
                .is_some_and(|statement| statement.c == Some(Name::MadeWord(last, 0)));
        let statement = self.body.statements.last()?;
        // `OpAssignsToC`: no store folds into an in-place update through an address.
        let assigns = Opcode::of(statement.op).is_some_and(|opcode| opcode.assigns_to_c());
        if value != made || !assigns || !(filled || statement.c == Some(made)) {
            return None;
        }
        if filled {
            self.body.effects.pop();
        }
        self.body.statements.last_mut()
    }

    /// `QCC_CollapseStore` (`opt_assignments`): the last statement, when it made `value`, to
    /// write its result into a store's target instead, unless its result is wider than the
    /// `words` stored (DIFF-14.11).
    pub(super) fn collapsed(&mut self, value: Name, words: u32) -> Option<&mut BodyStatement> {
        let wider = self
            .body
            .statements
            .last()
            .and_then(|last| Opcode::of(last.op))
            .is_some_and(|made| made.result_etype().words() > words);
        if wider { None } else { self.made_last(value) }
    }

    /// [`Self::collapsed`] for a store by `store`, of the words its first operand reads.
    pub(super) fn collapsed_by(&mut self, value: Name, store: Op) -> Option<&mut BodyStatement> {
        let [stored, _] = Opcode::of(store)?.operand_etypes();
        self.collapsed(value, stored.words())
    }

    /// The statement that made `value`, a temporary, when it is the last that took one: only a
    /// vector constructor's stores to its words follow it, which take none (FTE-18.12).
    pub(super) fn made_last_temporary(&mut self, value: Name) -> Option<&mut BodyStatement> {
        let words = self.body.statements.iter().rev().take_while(|statement| {
            statement.op == Op::StoreF && matches!(statement.b, Some(Name::MadeWord(..)))
        });
        let last = self
            .body
            .statements
            .len()
            .checked_sub(words.count())?
            .checked_sub(1)?;
        let made = Name::Made(u32::try_from(last).ok()?);
        let statement = self.body.statements.get_mut(last)?;
        (value == made && statement.c == Some(made)).then_some(statement)
    }

    /// Takes the statement `at` out of the body: every statement after it is one earlier, with
    /// the names that refer to them and the copies kept by them; what the statement made is
    /// made where it was.
    pub(super) fn remove_statement(&mut self, at: usize) {
        if at >= self.body.statements.len() {
            return;
        }
        let index = u32::try_from(at).unwrap_or(u32::MAX);
        let removed = self.body.statements.remove(at);
        for statement in self.body.statements.iter_mut().skip(at) {
            for operand in [&mut statement.a, &mut statement.b, &mut statement.c] {
                *operand = operand.map(|name| name.without_statement(index));
            }
        }
        for copy in &mut self.copies {
            *copy = copy.without_statement(index);
        }
        for (place, _) in &mut self.body.effects {
            if *place > index {
                *place = place.saturating_sub(1);
            }
        }
        let first = self
            .body
            .effects
            .iter()
            .position(|&(n, _)| n >= index)
            .unwrap_or(self.body.effects.len());
        let effects = removed.effects(StatementIndex::new(index));
        self.body.effects.splice(
            first..first,
            effects.into_iter().map(|effect| (index, effect)),
        );
    }

    /// `QCC_OpHasSideEffects` of the statement `at`: a call, or a statement that writes a
    /// definition that is not a temporary.
    pub(super) fn has_side_effects(&self, at: usize) -> bool {
        let Some(statement) = self.body.statements.get(at) else {
            return false;
        };
        let op = statement.op;
        if (Op::Call0..=Op::Call8).contains(&op) || (Op::Call1h..=Op::Call8h).contains(&op) {
            return true;
        }
        let named = |name: Option<Name>| {
            name.is_some_and(|name| !matches!(name, Name::Made(_) | Name::MadeWord(..)))
        };
        Opcode::of(op).is_some_and(|row| {
            (named(statement.c) && row.assigns_to_c()) || (named(statement.b) && row.assigns_to_b())
        })
    }

    /// `QCC_UngenerateStatements` back to `from`: the statements from it on dropped, what each
    /// made and the temporary it took still made, in order among what was recorded between
    /// them, all before the statement that follows (FTE-3.6). What follows is recorded where
    /// the last statement read started.
    pub(super) fn truncate(&mut self, from: usize) {
        let first = u32::try_from(from).unwrap_or(u32::MAX);
        let mut between = Vec::new();
        self.body.effects.retain(|&(at, effect)| {
            let moved = at >= first;
            if moved {
                between.push((at, effect));
            }
            !moved
        });
        let statements = self.body.statements.split_off(from);
        let mut between = between.into_iter().peekable();
        let mut dropped = Vec::new();
        for (index, statement) in (first..).zip(&statements) {
            while let Some((_, effect)) = between.next_if(|&(at, _)| at <= index) {
                dropped.push(effect.dropped());
            }
            dropped.extend(statement.effects(StatementIndex::new(index)));
        }
        dropped.extend(between.map(|(_, effect)| effect.dropped()));
        let kept = self.next();
        self.body
            .effects
            .extend(dropped.into_iter().map(|effect| (kept, effect)));
        // FTE-3.6: a `case` the dropped statements recorded is forgotten; one at the statement
        // rewound to is kept (DIFF-14.10).
        for cases in &mut self.switches {
            cases.retain(|case| case.at <= first);
        }
        for ended in &mut self.loops {
            ended.breaks.retain(|&at| at < from);
            ended.continues.retain(|&at| at < from);
        }
        if let Some(&(_, origin)) = self.body.origins.last() {
            self.body.origins.retain(|&(at, _)| at < kept);
            self.body.origins.push((kept, origin));
        }
    }

    /// FTEF-27.5: the opcode of the first statement the target at its source statement lacks,
    /// as `QCC_PR_Statement` checks each (`QCC_OPCodeValid`); statements before the first source
    /// statement are read at that statement's target.
    pub(super) fn invalid_opcode(&self) -> Option<Op> {
        let context = self.tree.context();
        let first = self.body.origins.first().map(|&(_, start)| start)?;
        self.body
            .statements
            .iter()
            .enumerate()
            .find_map(|(at, statement)| {
                let at = StatementIndex::new(u32::try_from(at).ok()?);
                let start = self.body.origin(at).unwrap_or(first);
                (!context.target_at(start).valid(statement.op)).then_some(statement.op)
            })
    }
}

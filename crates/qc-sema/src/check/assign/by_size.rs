// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_StoreSRefToRef, QCC_StoreToSRef

//! The store a type takes: one opcode for a value the target stores whole, or one for each piece.

use qc_diag::Span;
use qc_progs::Op;
use qc_syntax::ast::AstNode as _;
use qc_syntax::{SyntaxNode, ast};

use crate::VECTOR_WORDS_FLOAT;
use crate::check::constant::Constant;
use crate::check::etype::Etype;
use crate::check::expr::{Checker, Fatal};
use crate::check::member::WORD_ALIGNMENT;
use crate::check::{Fold, Reference, Value};
use crate::ty::Type;

/// One part of an initialiser's braces: a value, or braces of its own.
pub(super) enum Part {
    /// An expression.
    Value(ast::Expr),
    /// `{ ... }`.
    Braces(ast::AggregateInit),
}

impl Part {
    /// The part `node` of some braces is, none for a node that is neither.
    pub(super) fn of(node: SyntaxNode) -> Option<Self> {
        match ast::AggregateInit::cast(node.clone()) {
            Some(braces) => Some(Self::Braces(braces)),
            None => ast::Expr::cast(node).map(Self::Value),
        }
    }
}

/// What a compound assignment updates in place through an address (FTEF-29.17, FTEF-29.24).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Through {
    /// An entity's field, through `OP_ADDRESS` of the two.
    Field,
    /// What a pointer points at.
    Pointer,
    /// Neither: the left side is read, the operator applied and the result stored.
    Nothing,
}

impl Checker<'_> {
    /// FTE-6.4: a store to the field `lhs`, a compound one's and a postfix's too: its
    /// `ADDRESS` and `STOREP_*` of the field's type through it (FTEF-6.18), or on a target with
    /// `OP_STOREF_*` that one statement (FTEF-29.20), the value's words three at a time, then
    /// two where the target stores a pair, then one (FTEF-6.34). It makes no temporary a store
    /// folds into.
    pub(in crate::check) fn field_store(&mut self, lhs: &Value) {
        if self.global || !matches!(lhs.reference, Reference::Field(_)) {
            return;
        }
        self.wrote();
        self.emission.last_temp = None;
    }

    /// FTEF-31.37: `target` as a store writes it, a pointer's index made an integer once
    /// (`QCC_StoreSRefToRef`'s `QCC_SupplyConversion(dest->index, ev_integer, true)`), by
    /// [`Checker::store_to_ref`]. An index converted by emulation is not modelled: such a target
    /// has no store at an offset to write.
    pub(in crate::check) fn store_target(
        &mut self,
        target: &Value,
        span: Span,
    ) -> Result<Value, Fatal> {
        let Reference::Pointer(pointer) = &target.reference else {
            return Ok(target.clone());
        };
        let Some(index) = pointer
            .index
            .as_ref()
            .filter(|index| self.etype_of(&index.ty) != Some(Etype::Integer))
        else {
            return Ok(target.clone());
        };
        let index = self.supplied(index, &Type::Named("__int32".into()), span)?;
        let mut pointer = pointer.clone();
        pointer.index = Some(index);
        Ok(Value {
            reference: Reference::Pointer(pointer),
            ..target.clone()
        })
    }

    /// FTEF-29.13: the store of `stored` to the definition `lhs` of type `target` by a compound
    /// assignment or a postfix: folded into the statement that made the value
    /// (`opt_assignments`), else its `OP_STORE_*`.
    pub(in crate::check) fn definition_store(
        &mut self,
        lhs: &Value,
        stored: &Value,
        target: &Type,
        span: Span,
    ) -> Result<(), Fatal> {
        if self.global || lhs.reference != Reference::Global {
            return Ok(());
        }
        if stored.temp.is_some() && stored.temp == self.emission.last_temp {
            return Ok(());
        }
        let store = self.store_of(target, span);
        self.emit(store, stored, &Value::unknown(), span)?;
        Ok(())
    }

    /// FTEF-31.10: the store of `stored` to an element at a constant index, a word of
    /// the array's definition, stored as a definition is unless the value folds into the
    /// statement that made it (`folded`).
    pub(in crate::check) fn element_store(
        &mut self,
        stored: &Value,
        (target, span): (&Type, Span),
        fold: Fold,
    ) {
        let folded = fold == Fold::Folded;
        if self.global {
            return;
        }
        if folded {
            return;
        }
        // The element is its definition's words, stored as a definition is
        // ([`Checker::store_steps`]): a struct, or a 64-bit value where the target has no
        // `OP_STORE_I64`, by more statements than one.
        let by_size = self.copied_by_size(target);
        if self.store_steps(by_size, target, span).len() == 1 {
            self.wrote();
            self.emission.last_temp = None;
        } else {
            self.copy_steps(stored);
        }
    }

    /// A store of more statements than one, or of a type copied by its size, to a definition:
    /// its statements, each a word of [`Checker::store_steps`], read `stored`, whose temporary
    /// they free (FTEF-27.16), and make no temporary a store folds into (FTE-14.6, FTEF-6.31).
    pub(in crate::check) fn copy_steps(&mut self, stored: &Value) {
        if self.global {
            return;
        }
        if let Some(offset) = stored.temp {
            self.env.temps().free(offset);
        }
        self.emission.last_temp = None;
        self.wrote();
    }

    /// FTEF-19.78: a store to the element `lhs` at an index that is no constant, by the
    /// array's `ArraySet*` function: the index stored to its first parameter unless it folds,
    /// the value to its second, then `CALL2`.
    pub(in crate::check) fn array_set(
        &mut self,
        lhs: &Value,
        target: &Type,
        span: Span,
    ) -> Result<(), Fatal> {
        let Reference::Element(element) = &lhs.reference else {
            return Ok(());
        };
        if element.index.known().is_some() || self.global {
            return Ok(());
        }
        // FTEF-31.20, FTEF-31.39, FTEF-31.45: a target with `OP_GLOBALADDRESS` stores through
        // the array's address, and one with `OP_GSTOREP_F` through its global's number, not by
        // `ArraySet*`, as [`Checker::store_to_ref`] writes.
        let opcodes = self.env.target_at(span.start);
        if opcodes.valid(Op::Globaladdress) || opcodes.valid(Op::GstorepF) {
            return Ok(());
        }
        if element.vector {
            return Ok(());
        }
        // FTEF-32.25: a struct of more than a vector's words is the setter's argument in
        // pieces. A vector array's setter takes the element's index, its words' divided by 3:
        // the array's own type decides (`if (base.sym->type->type == ev_vector)`).
        if self.wide_words(target).is_none() && self.array_of_vectors(lhs) {
            let three = Value::constant(Constant::float(VECTOR_WORDS_FLOAT));
            self.emit(Op::DivF, &element.index, &three, span)?;
        }
        // The index and the value stored to the setter's parameters, or with `OP_CALL1H` its
        // operands (FTEF-32.19), then its call, which clobbers the return global.
        self.clobber_return();
        self.wrote();
        self.emission.last_temp = None;
        Ok(())
    }

    /// The words of a value of type `ty` when `QCC_StoreToSRef` has no case for its type and
    /// its `default:` copies it by its size: a struct, a union, a `__variant`, a double, an
    /// integer narrower than a word, which is `ev_bitfld` (its layout says so through a
    /// typedef), and an accessor (FTEF-2.13, FTEF-6.31, FTEF-10.15, FTEF-11.5). `None` for a
    /// type with a case of its own.
    pub(in crate::check) fn copied_by_size(&self, ty: &Type) -> Option<u32> {
        let layout = self.env.layout(ty)?;
        let narrow = layout.bits != 0 && layout.bits < WORD_ALIGNMENT;
        let no_case = self.env.is_accessor(ty)
            || match self.etype(ty) {
                Some(
                    Etype::Struct | Etype::Union | Etype::Enum | Etype::Variant | Etype::Double,
                ) => true,
                Some(Etype::Integer | Etype::Uint) => narrow,
                _ => false,
            };
        no_case.then_some(layout.words)
    }

    /// FTEF-32.25: the pieces a value of `words` words is copied in, each its opcode and the
    /// word it starts at: three words by `OP_STORE_V`, and what is left by `OP_STORE_I64` for
    /// two on a target with it, else a word at a time by `OP_STORE_F` (`asz = 3-(ofs%3)`,
    /// lowered while the target has no opcode of the size).
    pub(in crate::check) fn pieces(&self, words: u32, span: Span) -> Vec<(Op, u32)> {
        self.env.target_at(span.start).store_pieces(words)
    }

    /// The statements that store a value to a definition on this target, each its opcode and
    /// the word it starts at. A type copied by its size, `by_size` its words, is its pieces
    /// ([`Checker::pieces`]); any other is its type's case of `QCC_StoreToSRef`, one
    /// statement, but `OP_STORE_I64` on a target without it, which `QCC_PR_StatementFlags`
    /// writes as `OP_STORE_FLD` of each of its two words (FTEF-27.20).
    pub(super) fn store_steps(
        &self,
        by_size: Option<u32>,
        ty: &Type,
        span: Span,
    ) -> Vec<(Op, u32)> {
        if let Some(words) = by_size {
            return self.pieces(words, span);
        }
        match Checker::store_op(self.etype(ty)) {
            Op::StoreI64 if !self.env.target_at(span.start).valid(Op::StoreI64) => {
                vec![(Op::StoreFld, 0), (Op::StoreFld, 1)]
            }
            op => vec![(op, 0)],
        }
    }

    /// The one statement of [`Checker::store_steps`]; where there are more, `OP_STORE_F`
    /// stands for them all, since a site that writes one statement does not model the others.
    fn one_store(&mut self, by_size: Option<u32>, ty: &Type, span: Span) -> Op {
        match self.store_steps(by_size, ty, span).as_slice() {
            [(op, _)] => *op,
            _ => Op::StoreF,
        }
    }

    /// The one statement that stores a value of type `ty` to a definition
    /// ([`Checker::one_store`]).
    pub(super) fn store_of(&mut self, ty: &Type, span: Span) -> Op {
        let by_size = self.copied_by_size(ty);
        self.one_store(by_size, ty, span)
    }
}

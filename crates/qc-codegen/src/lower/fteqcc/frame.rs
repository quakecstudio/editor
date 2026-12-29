// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseImmediateStatements, PR_GenerateReturnOuts

//! What a function does around its statements: the parameters past the engine's slots, the variadic
//! arguments, and the out parameters written back where it returns.

use qc_progs::Op;
use qc_sema::tree::{Node, Stmt};
use qc_sema::{Etype, Type};

use super::Fteqcc;
use super::constants::float_immediate;
use super::function::RetLocal;
use super::gap::{Gap, Lowered};
use super::opcodes::stored_by;
use super::sizes::VA_SLOTS;
use super::sizes::{ENGINE_SLOTS, VECTOR_WORDS};
use crate::Internal;
use crate::ir::{BodyStatement, Name};

impl Fteqcc<'_, '_> {
    /// FTEF-32.24, `PR_GenerateReturnOuts`: where the function returns, each of its `__out`
    /// and `__inout` parameters stored from its local to its parameter's slot, a slot for each
    /// three words of the parameters before it: a type copied by its size piece by piece, each
    /// to its word of its slots (FTEF-32.25), any other by its type's store. One with no name,
    /// and one past the engine's slots, are not covered yet.
    pub(super) fn return_outs(&mut self) -> Lowered<()> {
        let gap = Gap::Frame;
        let function = self.function;
        let target = self.tree.context().target_at(function.start);
        let mut slot: u32 = 0;
        for (at, (param, label)) in function
            .ty
            .params
            .iter()
            .zip(function.ty.labels.0.iter())
            .enumerate()
        {
            let held = slot;
            let words = self
                .element_words(Some(param))
                .or_else(|| Some(function.index.struct_shape(param)?.words))
                .unwrap_or(1);
            slot = slot.saturating_add(
                words
                    .saturating_add(2)
                    .checked_div(VECTOR_WORDS)
                    .unwrap_or(1),
            );
            if !label.passing.comes_back() {
                continue;
            }
            if slot > ENGINE_SLOTS {
                return Err(gap.into());
            }
            let local = *function.own_parameters().get(at).ok_or(gap)?;
            let held = u8::try_from(held).map_err(|_| Internal::TooLarge)?;
            let etype = function.index.etype(param).ok_or(gap)?;
            if self.copied_by_size(param) {
                for (op, word) in target.store_pieces(words) {
                    let from = held
                        .checked_add(
                            u8::try_from(word.checked_div(VECTOR_WORDS).unwrap_or(0))
                                .map_err(|_| Internal::TooLarge)?,
                        )
                        .ok_or(Internal::TooLarge)?;
                    self.push(BodyStatement {
                        a: Some(Name::Def(local, word)),
                        b: Name::Parameter(from).word(word.checked_rem(VECTOR_WORDS).unwrap_or(0)),
                        ..BodyStatement::bare(op)
                    });
                }
                continue;
            }
            let store = stored_by(&target, etype).ok_or(gap)?;
            self.push(BodyStatement {
                a: Some(Name::Def(local, 0)),
                b: Some(Name::Parameter(held)),
                ..BodyStatement::bare(store)
            });
        }
        Ok(())
    }

    /// FTEF-18.7: `return = e;`: the value stored to the `ret*` local, as an assignment stores
    /// to a definition of the return type, with no cast (FTEF-34.1): a number converted to a
    /// number, any other value by the return type's store, or made in the local by the
    /// statement that made it when it is no wider; the body's end then returns the local
    /// (FTE-18.10).
    pub(super) fn return_set(&mut self, node: &Node) -> Lowered<()> {
        let gap = Gap::Stmt(Stmt::ReturnSet);
        let value = self.only_child(node)?;
        let ret = self.function.ty.ret.clone();
        let (Some(from), false) = (&value.typed.ty, ret == Type::Unknown) else {
            return Err(gap.into());
        };
        let index = self.function.index;
        let to = index.etype(&ret).ok_or(gap)?;
        let from_etype = index.etype(from).ok_or(gap)?;
        let read = self.value(value)?;
        let numbers = from_etype.is_number() && to.is_number();
        let read = if numbers && from_etype != to {
            self.converted(node, value, read, to, gap)?.0
        } else {
            read
        };
        let words = |etype: Etype, ty: &Type| match etype {
            Etype::Vector => Some(VECTOR_WORDS),
            Etype::Struct | Etype::Union => self.shape_of(ty).map(|shape| shape.words),
            _ => Some(1),
        };
        let (ret_words, value_words) = (words(to, &ret).ok_or(gap)?, words(from_etype, from));
        let store = match to {
            Etype::Struct | Etype::Union if ret_words == VECTOR_WORDS => Op::StoreV,
            Etype::Struct | Etype::Union if ret_words == 1 => Op::StoreF,
            _ => stored_by(&self.context_target(node), to).ok_or(gap)?,
        };
        let fits = value_words.is_some_and(|words| words <= ret_words);
        if fits && let Some(made) = self.made_last(read) {
            made.c = Some(Name::RetLocal);
        } else {
            self.push(BodyStatement {
                a: Some(read),
                b: Some(Name::RetLocal),
                ..BodyStatement::bare(store)
            });
        }
        self.ret_local = RetLocal::Returned;
        Ok(())
    }

    /// FTEF-32.26: the words of each parameter in a slot past the engine's eight copied from
    /// the slot's `$parmN` global, which the engine fills only for the first eight
    /// (`//extra parms need to be explicitly copied.`), a piece for each slot by its size; a
    /// parameter takes a slot for each three of its words, and at least one.
    pub(super) fn extra_parameters(&mut self) -> Lowered<()> {
        let function = self.function;
        let target = self.tree.context().target_at(function.start);
        let mut slot: u32 = 0;
        for (at, param) in function.ty.params.iter().enumerate() {
            let first = slot;
            // A type of no known size is a word, as any but a vector or a struct is.
            let words = self.element_words(Some(param)).or_else(|| {
                let shape = function.index.struct_shape(param)?;
                Some(shape.words)
            });
            let in_slots = words.unwrap_or(1).div_ceil(VECTOR_WORDS).max(1);
            slot = slot.saturating_add(in_slots);
            if slot <= ENGINE_SLOTS {
                continue;
            }
            let words = words.ok_or(Gap::Frame)?;
            let local = *function.own_parameters().get(at).ok_or(Gap::Frame)?;
            for (op, word) in target.store_pieces(words) {
                let from = first.saturating_add(word.checked_div(VECTOR_WORDS).unwrap_or(0));
                if from < ENGINE_SLOTS {
                    continue;
                }
                let within = word.checked_rem(VECTOR_WORDS).unwrap_or(0);
                let from = u8::try_from(from).map_err(|_| Gap::Frame)?;
                self.push(BodyStatement {
                    a: Name::Parameter(from).word(within),
                    b: Some(Name::Def(local, word)),
                    ..BodyStatement::bare(op)
                });
            }
        }
        Ok(())
    }

    /// FTEF-32.35: in a function with `...NAME`, `SUB_F` of the named parameters' number from
    /// `__va_count` into the local NAME, after the parameters are read.
    pub(super) fn arg_count(&mut self) -> Lowered<()> {
        let Some(count) = self.function.index.arg_count(self.function.def) else {
            return Ok(());
        };
        let named = u16::try_from(self.function.ty.params.len()).map_err(|_| Internal::TooLarge)?;
        self.push(BodyStatement {
            a: Some(Name::VaCount),
            b: Some(float_immediate(f32::from(named))),
            c: Some(Name::Def(count, 0)),
            ..BodyStatement::bare(Op::SubF)
        });
        Ok(())
    }

    /// FTE-18.6: `STORE_V` of each of the parameter slots after the named ones to its element
    /// of the function's `__va_list`.
    pub(super) fn variadic_prologue(&mut self) {
        let named = u8::try_from(self.function.ty.params.len()).unwrap_or(u8::MAX);
        for i in 0..VA_SLOTS {
            self.push(BodyStatement {
                a: named.checked_add(i).map(Name::Parameter),
                b: Some(Name::VaList(u32::from(i).saturating_mul(VECTOR_WORDS))),
                ..BodyStatement::bare(Op::StoreV)
            });
        }
    }
}

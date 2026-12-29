// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_MakeGAddress, QCC_PR_GenerateAddressOf

//! `&`: the address of a definition, an element, a field or a member.

use qc_preproc::FteFlag;
use qc_progs::Op;
use qc_sema::tree::{ConstType, Constant, Expr, Kind, Node, UnaryOp};
use qc_sema::{DefId, Etype};

use super::Fteqcc;
use super::constants::{element_bytes, element_index};
use super::element::IndexWord;
use super::field::vector_component;
use super::gap::{Gap, Lowered};
use super::sizes::{BYTE_BITS, VECTOR_WORDS, WORD_BITS, WORD_BYTES};
use crate::ir::{BodyStatement, Effect, Name};

impl Fteqcc<'_, '_> {
    /// FTEF-31.48: `&a`, by `OP_GLOBALADDRESS` into a temporary: of a definition named whole,
    /// or of an element of an array as [`Self::element`] reads it, the words to it an integer;
    /// FTEF-31.4: `&e.f`, `OP_ADDRESS` of the entity's field. A member of a struct and an
    /// address under `qccx` are not covered yet; on a target without `OP_GLOBALADDRESS` the
    /// checker refuses `&a`, so no written body has one.
    pub(super) fn address_of(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Unary(Some(UnaryOp::AddressOf)));
        let operand = self.only_child(node)?;
        let flags = self.tree.context().flags_at(node.span.start);
        if flags.has(FteFlag::Qccx) {
            return Err(gap.into());
        }
        if self.through_pointer(operand)? {
            return self.pointer_address(operand, gap);
        }
        if flags.has(FteFlag::Pointerrelocs)
            && let Some(address) = self.relocated(operand, gap)?
        {
            return Ok(address);
        }
        if let Some(address) = self.narrow_address(operand, gap)? {
            return Ok(address);
        }
        if operand.typed.bitfield.is_some() && operand.kind == Kind::Expr(Expr::Member) {
            return self.bitfield_address(operand, gap);
        }
        // FTEF-31.48: of an element at an index that is no constant, or a member of one, the
        // array's address at the index.
        let chained = operand.kind == Kind::Expr(Expr::Index)
            || (operand.kind == Kind::Expr(Expr::Member) && self.of_struct(operand)?);
        if chained
            && self.indexed_by_value(operand)?
            && !self.through_pointer(operand)?
            && self.character(operand)?.is_none()
        {
            let (def, at, mut word) = self.indexed(operand, gap)?;
            let at = self.integer(at, &mut word);
            return Ok(self.made(Op::Globaladdress, Name::Def(def, 0), at));
        }
        // FTEF-31.48: of a constant vector's component, by name or at a constant index, the
        // vector's own word, the vector made where it is read (FTEF-26.13).
        if let Some((def, vector, at)) = self.constant_component(operand)? {
            let made = self.next();
            let vector = Name::Immediate(vector.immediate().ok_or(gap)?);
            self.body.effects.push((made, Effect::Make(vector)));
            return self.global_address(def, at, gap);
        }
        // FTEF-31.32: of a struct's member, or an element of a member array, the definition's
        // address at its words.
        if operand.kind == Kind::Expr(Expr::Member) && self.of_struct(operand)? {
            let (def, None, words) = self.path(operand, gap)? else {
                return Err(gap.into());
            };
            return self.global_address(def, words, gap);
        }
        // FTEF-17.14: a class's member named bare is `this`'s field.
        if operand.kind == Kind::Expr(Expr::Member) || self.member_field(operand).is_some() {
            let (entity, field) = self.field_place(operand, gap)?;
            return Ok(self.made(Op::Address, entity, field));
        }
        let (base, index) = match operand.kind {
            Kind::Expr(Expr::Name) if let Some(def) = self.array_head(operand) => {
                (Name::Def(def, 0), None)
            }
            // An 8- or 16-bit definition is addressed, not read.
            Kind::Expr(Expr::Name) if self.narrow(operand).is_some() => {
                (self.place(operand)?, None)
            }
            Kind::Expr(Expr::Name) => match self.value(operand)? {
                name @ Name::Def(..) => (name, None),
                _ => return Err(gap.into()),
            },
            Kind::Expr(Expr::Index) => {
                // The element as it is read, its index scaled to words where it folds.
                let Name::Def(def, words) = self.element(operand)? else {
                    return Err(gap.into());
                };
                return self.global_address(def, words, gap);
            }
            _ => return Err(gap.into()),
        };
        let made = Name::Made(self.next());
        self.push(BodyStatement {
            a: Some(base),
            b: index,
            c: Some(made),
            ..BodyStatement::bare(Op::Globaladdress)
        });
        Ok(made)
    }

    /// A component of a constant vector named by its definition, `cv.y` or `cv[1]`: the
    /// definition, the vector and the component's word; `None` for any other node.
    fn constant_component(&self, node: &Node) -> Lowered<Option<(DefId, Constant, u32)>> {
        let (base, word) = match (node.kind, node.children.as_slice()) {
            (Kind::Expr(Expr::Member), &[base]) => (
                base,
                node.typed.member.as_deref().and_then(vector_component),
            ),
            (Kind::Expr(Expr::Index), &[base, index]) => (
                base,
                self.node(index)?
                    .typed
                    .constant
                    .and_then(|at| element_index(at, VECTOR_WORDS)),
            ),
            _ => return Ok(None),
        };
        let base = self.unparenthesised(self.node(base)?)?;
        let vector = base
            .typed
            .constant
            .filter(|c| c.const_type() == ConstType::Vector);
        Ok(match (base.kind, base.typed.def, vector, word) {
            (Kind::Expr(Expr::Name), Some(def), Some(vector), Some(word)) => {
                Some((def, vector, word))
            }
            _ => None,
        })
    }

    /// FTEF-31.4, FTEF-31.12: `&p[i]`, `&*p` or the address of a member through a pointer:
    /// `p + i` by `OP_ADD_PIW` of the pointer and [`Self::pointer_index`] made an integer, or
    /// of an 8- or 16-bit integer `OP_ADD_I` of the pointer and the index times its bytes;
    /// the pointer itself at no index or a constant 0 (FTEF-6.49).
    fn pointer_address(&mut self, operand: &Node, gap: Gap) -> Lowered<Name> {
        if let (Kind::Expr(Expr::Index), Some(narrow)) = (operand.kind, self.narrow(operand)) {
            let [base, at] = operand.children.as_slice() else {
                return Err(gap.into());
            };
            let (base, at) = (self.index_base(*base)?, self.node(*at)?);
            let pointer = self.value(base)?;
            let read = (self.value(at)?, at.typed.constant);
            let from = at.typed.etype.ok_or(gap)?;
            let index = self.convert(operand, read, from, Etype::Integer, gap)?;
            if index.1.is_some_and(|c| c.eval_int() == Some(0)) {
                return Ok(pointer);
            }
            let bytes = element_bytes(narrow.bits, gap)?;
            let offset = self.emit(operand, None, Op::MulI, bytes, Some(index), gap)?;
            return Ok(self
                .emit(operand, None, Op::AddI, (pointer, None), Some(offset), gap)?
                .0);
        }
        let (pointer, index) = self.pointer_index(operand, gap)?;
        let Some((at, word)) = index else {
            return Ok(pointer);
        };
        if at.1.is_some_and(|c| c.eval_int() == Some(0)) {
            return Ok(pointer);
        }
        let at = match word {
            IndexWord::Float => self.emit(operand, None, Op::ConvFtoi, at, None, gap)?,
            IndexWord::Integer => at,
        };
        // FTEF-6.53: a struct of 8- and 16-bit members is counted in bytes, its index times
        // its alignment's, `OP_ADD_I`.
        let narrow = self
            .narrow_shape(operand.typed.ty.as_ref())
            .map(|shape| shape.align)
            .filter(|&align| align != WORD_BITS);
        let (add, at) = match narrow {
            Some(align) => {
                let bytes = element_bytes(align, gap)?;
                (
                    Op::AddI,
                    self.emit(operand, None, Op::MulI, bytes, Some(at), gap)?,
                )
            }
            None => (Op::AddPiw, at),
        };
        Ok(self
            .emit(operand, None, add, (pointer, None), Some(at), gap)?
            .0)
    }

    /// FTEF-21.36: under `pointerrelocs` the address of an array's element at a constant index,
    /// the immediate `QCC_MakeGAddress` makes of the array and the element's bytes, relocated
    /// as the definition is laid out; an 8- or 16-bit element's bytes are its own. `None` for
    /// any other operand.
    fn relocated(&mut self, operand: &Node, gap: Gap) -> Lowered<Option<Name>> {
        let (Kind::Expr(Expr::Index), [base, index]) = (operand.kind, operand.children.as_slice())
        else {
            return Ok(None);
        };
        let (base, index) = (self.index_base(*base)?, self.node(*index)?);
        let (Some(def), Some(constant)) = (base.typed.def, index.typed.constant) else {
            return Ok(None);
        };
        if base.kind != Kind::Expr(Expr::Name) || self.function.index.array_len(def).is_none() {
            return Ok(None);
        }
        let at = u32::from_le_bytes(constant.eval_int().ok_or(gap)?.to_le_bytes());
        let bytes = match self.narrow(operand) {
            Some(narrow) => at.wrapping_mul(narrow.bits.checked_div(BYTE_BITS).ok_or(gap)?),
            None => {
                let words = self.element_words(self.element_type(operand)).ok_or(gap)?;
                at.wrapping_mul(words).wrapping_mul(WORD_BYTES)
            }
        };
        Ok(Some(Name::Address(def, bytes)))
    }

    /// FTEF-31.48: `OP_GLOBALADDRESS` of `def` at `words`, an integer immediate, into a
    /// temporary.
    pub(super) fn global_address(&mut self, def: DefId, words: u32, gap: Gap) -> Lowered<Name> {
        // FTEF-31.48: an index before the array's start is the statement's as it is written.
        let words = i32::from_le_bytes(words.to_le_bytes());
        let index = Constant::int(words).immediate().ok_or(gap)?;
        Ok(self.made(Op::Globaladdress, Name::Def(def, 0), Name::Immediate(index)))
    }
}

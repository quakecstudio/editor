// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_StoreSRefToRef, QCC_StoreToSRef

//! Assignments: the store each kind of target takes.

use qc_progs::Op;
use qc_sema::tree::{Constant, Expr, Kind, Node};
use qc_sema::{CScalar, Emulation, Etype, Opcode, Type, emulation};

use super::gap::{Gap, Lowered};
use super::sizes::VECTOR_WORDS;
use super::tree::as_stored;
use super::{Fteqcc, ValueUse};
use crate::Internal;
use crate::ir::{BodyStatement, Effect, Name};
use crate::lower::zeroes::Zeroes;

impl Fteqcc<'_, '_> {
    /// FTEF-29.13: `a = b`, the `OP_STORE_*` the check chose of the value to a definition of its
    /// type; the assignment's value is the value stored.
    pub(super) fn assign(&mut self, node: &Node, used: ValueUse) -> Lowered<Name> {
        let [target, value] = node.children.as_slice() else {
            return Err(Internal::Unlowered.into());
        };
        // A target in parentheses is the target they hold.
        let target = self.unparenthesised(self.node(*target)?)?;
        let value = self.node(*value)?;
        if let Some(accessor) = &target.typed.accessor {
            return self.accessor_set((target, value), accessor);
        }
        // FTEF-6.46: an 8- or 16-bit member of an element at an index that is no constant,
        // or a bitfield of one, stored through the array's address at its units.
        if let Some((def, offset, narrow)) = self.narrow_element_offset(target, Gap::Store)? {
            let mark = self.copies.len();
            let read = self.value(value)?;
            let to = target.typed.etype.ok_or(Gap::Store)?;
            let read = self.converted(node, value, read, to, Gap::Store)?;
            let offset = self.renamed(offset, mark);
            self.element_small_store(target, (def, offset, narrow), read)?;
            return Ok(read.0);
        }
        if let Some(packed) = self.packed(target, Gap::Store)? {
            return self.bit_store(node, (target, value), packed, used);
        }
        let target_etype = target.typed.etype;
        let by_words = self.assigned_by_words(node, target)?;
        let store = node.typed.opcode.filter(|_| !by_words);
        let Some(store) = store else {
            let value = self.struct_assign(node, (target, value))?;
            // FTEF-27.20: the two stores an `OP_STORE_I64` is written as do not free the value
            // (`STFL_PRESERVEA`), so the next statement copies a call's out of `RETURN`.
            let split = matches!(target_etype, Some(Etype::Int64 | Etype::Uint64))
                && !self.context_target(node).valid(Op::StoreI64);
            if split && value == Name::Return && used == ValueUse::Discarded {
                self.unfreed = self.returned;
            }
            return Ok(self.assigned(value, used));
        };
        // FTEF-27.9: an `OP_STORE_I` the target lacks is written as `OP_STORE_F`.
        let written = match emulation(store) {
            Emulation::Replaced(other) if !self.context_target(node).valid(store) => other,
            _ => store,
        };
        // A value of another type than the target's is converted first (FTEF-29.21); a truth
        // value is a float's.
        let (Some(to), Some(from)) = (&target.typed.ty, &value.typed.ty) else {
            return Err(Gap::Store.into());
        };
        let decayed;
        let from = if self.whole_member_array(value)? {
            decayed = Type::Pointer(from.clone().into());
            &decayed
        } else {
            from
        };
        let converts = !as_stored(from, to);
        let cast = target_etype.filter(|_| converts);
        // FTEF-23.8: a value stored to a boolean is compared with zero first; a boolean of
        // anything but a definition is not covered yet.
        let truth = to.fteqcc_scalar().is_some_and(CScalar::is_boolean);
        if truth
            && (target.kind != Kind::Expr(Expr::Name)
                || self.through_pointer(target)?
                || self.by_global_number(target)?
                || self.is_field(target)?
                || self.by_address(target)?)
        {
            return Err(Gap::Store.into());
        }
        // FTEF-24.18: an entity's field under `qccx`, the field and the entity, then the value,
        // stored as a field is.
        if self.qccx_field(target) {
            let (entity, field) = self.qccx_operands(target, Gap::Store)?;
            let mark = self.copies.len();
            let value = self.converted_value(node, value, cast)?;
            let (entity, field) = (self.renamed(entity, mark), self.renamed(field, mark));
            let through = target_etype
                .ok_or(Gap::Store)?
                .storep(&self.context_target(target));
            self.write_field(target, (entity, field), value, through);
            return Ok(value);
        }
        if self.through_pointer(target)? {
            let value = self.pointer_store(node, (target, value), cast)?;
            return Ok(self.assigned(value, used));
        }
        if target.kind == Kind::Expr(Expr::Index) && self.character(target)?.is_some() {
            return self.character_store(target, value);
        }
        if self.by_global_number(target)? {
            let value = self.global_store(node, (target, value), cast)?;
            return Ok(self.assigned(value, used));
        }
        // FTEF-31.34: and an element of a struct field's member array at an index that is no
        // constant.
        let rooted = match self.field_rooted(target)? {
            Some(entity) if self.rooted_by_value(target, entity)? => Some(entity),
            _ => None,
        };
        if let Some(entity) = self.member_element(target)?.or(rooted) {
            let (entity, field) = self.element_field(target, entity, Gap::Store)?;
            let value = self.converted_value(node, value, cast)?;
            let through = target_etype
                .ok_or(Gap::Store)?
                .storep(&self.context_target(target));
            self.write_field(target, (entity, field), value, through);
            return Ok(self.assigned(value, used));
        }
        // FTEF-31.33, FTEF-6.34: an element of an entity's array of fields, or a member of a
        // struct a field holds, is written as a field is.
        let field = self.is_field(target)? || self.field_rooted(target)?.is_some();
        // An index in the entity's own expression is the entity's, not the field's.
        let addressed = !field && self.by_address(target)?;
        let place = matches!(
            target.kind,
            Kind::Expr(Expr::Name | Expr::Paren | Expr::Index | Expr::Member | Expr::Call)
        ) && !field
            && !addressed;
        // FTEF-19.81: a 64-bit value is stored whole where the target has `OP_STORE_I64`.
        let wide = store == Op::StoreI64 && self.context_target(node).valid(store);
        let word = matches!(store, Op::StoreI | Op::StoreP) || wide;
        if !store.is_vanilla_store() && !((place || field || addressed) && word) {
            return Err(Gap::Store.into());
        }
        if converts && !place && !field && !addressed {
            return Err(Gap::Store.into());
        }
        if addressed {
            let value = self.indexed_store(node, (target, value), cast)?;
            return Ok(self.assigned(value, used));
        }
        if field {
            let value = self.field_store(node, (target, value), cast)?;
            return Ok(self.assigned(value, used));
        }
        if self.set_by_function(target)? {
            // FTEF-19.78: the assignment's value is the value stored, read again.
            return self.array_set((node, target), value, (store, used), cast);
        }
        let target = self.assigned_place(target)?;
        let read = self.value(value)?;
        let value = match target_etype {
            Some(to) if truth => {
                let from = value.typed.etype.ok_or(Gap::Store)?;
                let read = (read, value.typed.constant);
                self.stored_truth(node, read, (from, to), Gap::Store)?.0
            }
            _ => match cast {
                Some(to) => self.converted(node, value, read, to, Gap::Store)?.0,
                None => read,
            },
        };
        // `opt_assignments`: a value the statement before made is made in the target instead.
        if let Some(made) = self.collapsed_by(value, written) {
            made.c = Some(target);
            return Ok(target);
        }
        self.push(BodyStatement {
            a: Some(value),
            b: Some(target),
            ..BodyStatement::bare(written)
        });
        Ok(self.assigned(value, used))
    }

    /// Whether the assignment `node` copies its value to `target` by its words, whichever store
    /// the check gave it.
    fn assigned_by_words(&self, node: &Node, target: &Node) -> Lowered<bool> {
        // FTEF-6.31: a struct or a union is copied by its words to an element at a constant
        // index, whichever store the check gave the element,
        let constant_element = target.kind == Kind::Expr(Expr::Index)
            && match target.children.as_slice() {
                [_, index] => self.node(*index)?.typed.constant.is_some(),
                _ => false,
            };
        let structured = matches!(
            target.typed.etype,
            Some(
                Etype::Struct
                    | Etype::Union
                    | Etype::Int64
                    | Etype::Uint64
                    | Etype::Double
                    | Etype::Variant
            )
        );
        // FTEF-31.20: and stored word by word through an element's address.
        // FTEF-6.53: a struct of 8- and 16-bit members is copied by its words too.
        let narrow_struct = self.narrow_shape(target.typed.ty.as_ref()).is_some();
        let by_words =
            structured && (constant_element || narrow_struct || self.by_address(target)?);
        let accessor = target
            .typed
            .ty
            .as_ref()
            .and_then(|ty| self.accessor_words(ty))
            .is_some()
            && !self.is_field(target)?;
        Ok(by_words || accessor || self.copied_whole(node, target)?)
    }

    /// The value of an assignment, `value`. FTE-18.13: one that is read is still the call's, in
    /// `RETURN`.
    fn assigned(&mut self, value: Name, used: ValueUse) -> Name {
        if value == Name::Return && used == ValueUse::Read {
            self.live = self.returned;
        }
        value
    }

    /// The value of `value`, converted to `to` when it is given.
    fn converted_value(&mut self, node: &Node, value: &Node, to: Option<Etype>) -> Lowered<Name> {
        let read = self.value(value)?;
        match to {
            Some(to) => Ok(self.converted(node, value, read, to, Gap::Store)?.0),
            None => Ok(read),
        }
    }

    /// The element of an array that `target` is, or that it is a member of.
    fn target_element<'n>(&'n self, target: &'n Node) -> Lowered<Option<&'n Node>> {
        Ok(match target.kind {
            Kind::Expr(Expr::Member) => {
                Some(self.only_child(target)?).filter(|of| of.kind == Kind::Expr(Expr::Index))
            }
            Kind::Expr(Expr::Index) => Some(target),
            _ => None,
        })
    }

    /// Whether `target` is an element at an index that is no constant, which the array's setter
    /// stores.
    fn set_by_function(&self, target: &Node) -> Lowered<bool> {
        let Some(element) = self.target_element(target)? else {
            return Ok(false);
        };
        let [base, index] = element.children.as_slice() else {
            return Err(Internal::Unlowered.into());
        };
        if self.element_component_by_functions(element)? {
            return Err(Gap::Store.into());
        }
        // FTEF-5.6: an element of a row is stored by the setter when any index of the
        // chain is no constant.
        let base = self.index_base(*base)?;
        let chained = base.kind == Kind::Expr(Expr::Index) && self.indexed_by_value(base)?;
        Ok(self.node(*index)?.typed.constant.is_none() || chained)
    }

    /// The definition, or the word of one, that `target` names.
    fn assigned_place(&mut self, target: &Node) -> Lowered<Name> {
        match target.kind {
            Kind::Expr(Expr::Member) => self.struct_member(target, Gap::Store),
            Kind::Expr(Expr::Index) => self.element(target),
            // FTEF-29.27: a call's value is stored to as `RETURN`, which the store writes over.
            Kind::Expr(Expr::Call) => {
                let returned = self.call(target, Gap::Store)?;
                self.live = None;
                Ok(returned)
            }
            _ => self.place(target),
        }
    }

    /// FTEF-6.31: `a = b` of a struct or a union, `QCC_StoreToSRef`'s `default:`: `OP_STORE_V`
    /// for each three words, then `OP_STORE_I64` for each two where the target has it, then
    /// `OP_STORE_F` for the rest, from the value's words to the target's; the value is the
    /// target. FTEF-27.20: a 64-bit value or a variant is stored by its size, `OP_STORE_I64` as
    /// two `OP_STORE_FLD` where the target lacks it. A constant 0 is stored from the zero of
    /// each store's size (FTEF-27.21). One read or stored through an address is not covered
    /// yet.
    fn struct_assign(&mut self, node: &Node, (target, value): (&Node, &Node)) -> Lowered<Name> {
        let value = self.unparenthesised(value)?;
        // `QCC_StoreSRefToRef` makes a value of another type the target's number before it is
        // stored, whatever holds the target (FTEF-29.28).
        let number = target
            .typed
            .etype
            .filter(|to| matches!(to, Etype::Double | Etype::Int64 | Etype::Uint64));
        if self.through_pointer(target)? {
            return self.pointer_store(node, (target, value), number);
        }
        if self.by_address(target)? {
            return self.indexed_store(node, (target, value), number);
        }
        if self.by_global_number(target)? {
            return self.global_store(node, (target, value), number);
        }
        let words = self
            .element_type(self.unparenthesised(target)?)
            .and_then(|ty| self.shape_of(ty))
            .map(|shape| shape.words)
            .or_else(|| {
                let ty = target.typed.ty.as_ref();
                self.narrow_shape(ty)
                    .map(|shape| shape.words)
                    .or_else(|| ty.and_then(|ty| self.accessor_words(ty)))
            });
        let opcodes = self.context_target(node);
        let pieces: Vec<(Op, u32, Option<u32>)> = match (words, target.typed.etype) {
            (Some(words), _) => opcodes
                .store_pieces(words)
                .into_iter()
                .map(|(op, word)| (op, word, None))
                .collect(),
            (None, Some(etype @ (Etype::Int64 | Etype::Uint64))) => {
                opcodes.initialiser_pieces(etype.words(), etype.initialiser_store())
            }
            // `QCC_StoreToSRef` has no case of a double or a variant: copied by its size.
            (None, Some(etype @ (Etype::Double | Etype::Variant))) => opcodes
                .store_pieces(etype.words())
                .into_iter()
                .map(|(op, word)| (op, word, None))
                .collect(),
            // FTEF-2.12: an 8- or 16-bit integer a definition holds whole takes its word, stored
            // by `OP_STORE_F`.
            (None, Some(etype))
                if self.narrow(target).is_some() && target.kind == Kind::Expr(Expr::Name) =>
            {
                let place = self.place(target)?;
                let read = self.value(value)?;
                let value = self.converted(node, value, read, etype, Gap::Store)?.0;
                self.push(BodyStatement {
                    a: Some(value),
                    b: Some(place),
                    ..BodyStatement::bare(Op::StoreF)
                });
                return Ok(value);
            }
            (None, _) => return Err(Gap::Store.into()),
        };
        let to = self.struct_place(target)?;
        let null = value.typed.constant.is_some_and(Constant::null);
        // The words the pieces write, which no statement folded into the store may pass
        // (DIFF-14.11).
        let stored = pieces
            .iter()
            .filter_map(|&(op, word, _)| {
                let [piece, _] = Opcode::of(op)?.operand_etypes();
                Some(word.saturating_add(piece.words()))
            })
            .max()
            .unwrap_or(0);
        let from = if null {
            None
        } else if number.is_some() && number != value.typed.etype {
            let read = self.converted_value(node, value, number)?;
            if let Some(made) = self.collapsed(read, stored) {
                made.c = Some(to);
                return Ok(to);
            }
            Some(read)
        } else if self.is_field(value)?
            || self.through_pointer(value)?
            || self.indexed_by_value(value)?
        {
            // FTEF-6.34, FTEF-31.43: a struct a field holds, or one read through an address, of
            // one load's words is loaded into the target.
            let loaded = self.value(value)?;
            if let [_] = pieces.as_slice() {
                // A block of one word is that word's load.
                let word = loaded.word(0);
                if let Some(last) = self
                    .body
                    .statements
                    .last_mut()
                    .filter(|last| word.is_some() && last.c == word)
                {
                    last.c = Some(to);
                    self.body.effects.retain(|&(at, effect)| {
                        Name::Made(at) != loaded || !matches!(effect, Effect::Block(_))
                    });
                    return Ok(to);
                }
                if let Some(made) = self.collapsed(loaded, stored) {
                    made.c = Some(to);
                    return Ok(to);
                }
            }
            Some(loaded)
        } else if matches!(
            self.unparenthesised(value)?.kind,
            Kind::Expr(Expr::Name | Expr::Index | Expr::Member)
        ) {
            Some(self.struct_place(value)?)
        } else {
            // FTEF-27.20: any other value, a literal's immediate or a call's return, is copied
            // from its words; FTEF-29.13: a temporary the statement before made is that
            // statement's result instead (`opt_assignments`).
            let read = self.value(value)?;
            if let Some(made) = self.collapsed(read, stored) {
                made.c = Some(to);
                return Ok(to);
            }
            Some(read)
        };
        for (op, word, half) in pieces {
            let a = match from {
                Some(from) => from.word(word),
                None => Zeroes::OfAStore
                    .source(op, half.unwrap_or(0))
                    .or(Some(Zeroes::integer())),
            };
            self.push(BodyStatement {
                a,
                b: to.word(word),
                ..BodyStatement::bare(op)
            });
        }
        // `QCC_CollapseStore`: "if readable, returns source (or dest if the store was folded)".
        Ok(from.unwrap_or(to))
    }

    /// The words of a struct `node` names with no statement: a definition, or an element of
    /// an array at a constant index.
    pub(super) fn struct_place(&mut self, node: &Node) -> Lowered<Name> {
        match node.kind {
            Kind::Expr(Expr::Index) => self.element(node),
            Kind::Expr(Expr::Paren) => self.struct_place(self.only_child(node)?),
            Kind::Expr(Expr::Member) => self.struct_member(node, Gap::Store),
            _ => self.place(node),
        }
    }

    /// FTE-14.6, FTEF-6.31, FTEF-27.20: whether the `=` `node` stores to the definition `target`
    /// by its words, as `QCC_StoreToSRef` copies a type it has no case for, or a 64-bit value
    /// the target has no `OP_STORE_I64` for.
    fn copied_whole(&self, node: &Node, target: &Node) -> Lowered<bool> {
        let Some(ty) = target.typed.ty.as_ref() else {
            return Ok(false);
        };
        let split = matches!(target.typed.etype, Some(Etype::Int64 | Etype::Uint64))
            && !self.context_target(node).valid(Op::StoreI64);
        let definition = matches!(
            self.unparenthesised(target)?.kind,
            Kind::Expr(Expr::Name | Expr::Member)
        );
        // The basic type the check read the target as, which an unnamed struct's type has too.
        let by_size = matches!(
            target.typed.etype,
            Some(Etype::Struct | Etype::Union | Etype::Enum | Etype::Variant | Etype::Double)
        ) || self.copied_by_size(ty);
        Ok((split || by_size)
            && definition
            && !self.is_field(target)?
            && self.field_rooted(target)?.is_none()
            && !self.through_pointer(target)?
            && !self.by_address(target)?
            && !self.by_global_number(target)?)
    }

    /// FTEF-31.20: whether `target` is stored to through the array's address: an element at
    /// an index that is no constant on a target with `OP_GLOBALADDRESS`, or a struct's member of
    /// an element at such an index.
    pub(super) fn by_address(&self, target: &Node) -> Lowered<bool> {
        if !self.context_target(target).valid(Op::Globaladdress) {
            return Ok(false);
        }
        let element = match target.kind {
            Kind::Expr(Expr::Member) if self.of_struct(target)? => self.only_child(target)?,
            Kind::Expr(Expr::Index) => target,
            _ => return Ok(false),
        };
        self.indexed_by_value(element)
    }

    /// FTEF-31.45: whether `target`, an element at an index that is no constant or a member of
    /// one, is stored through its global's number: on DarkPlaces' target, with
    /// `OP_GSTOREP_*` and no `OP_GLOBALADDRESS`.
    pub(super) fn by_global_number(&self, target: &Node) -> Lowered<bool> {
        let opcodes = self.context_target(target);
        if opcodes.valid(Op::Globaladdress) || !opcodes.valid(Op::GstorepF) {
            return Ok(false);
        }
        let element = match target.kind {
            Kind::Expr(Expr::Member) if self.of_struct(target)? => self.only_child(target)?,
            Kind::Expr(Expr::Index) => target,
            _ => return Ok(false),
        };
        self.indexed_by_value(element)
    }

    /// FTEF-6.18: the words `target`, of basic type `etype`, is stored by one at a time through
    /// an address (`QCC_StoreToPointer`'s `default: case ev_struct: case ev_union:`): a struct's
    /// or a union's words, one of bits of its own too (FTEF-6.54), a variant's three; `None` for
    /// a type stored whole. A value narrower than a word is not covered yet.
    pub(super) fn stored_words(&self, target: &Node, etype: Etype) -> Lowered<Option<u32>> {
        let gap = Gap::Store;
        if self.narrow(target).is_some() {
            return Err(gap.into());
        }
        match etype {
            Etype::Struct | Etype::Union => {
                let shape =
                    (target.typed.ty.as_ref()).and_then(|ty| self.function.index.struct_shape(ty));
                Ok(Some(shape.ok_or(gap)?.words))
            }
            Etype::Variant => Ok(Some(VECTOR_WORDS)),
            // A strict enum and a boolean are no word type, stored word by word as a struct.
            Etype::Enum | Etype::Boolean => Ok(Some(
                self.element_words(target.typed.ty.as_ref()).ok_or(gap)?,
            )),
            Etype::Void => Err(gap.into()),
            _ => Ok(None),
        }
    }
}

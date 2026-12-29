// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_StoreSRefToRef, QCC_StoreToSRef

//! Compound assignments, `++` and `--`: the target read, changed and stored back.

use qc_progs::Op;
use qc_sema::tree::{Constant, Expr, Kind, Node, Step as PostfixStep, UnaryOp};
use qc_sema::{Bitfield, CScalar, DefId, Emulation, Etype, Opcode, SimpleType, Type, emulation};

use super::array_functions::{ArrayOf, IndexRead};
use super::constants::Val;
use super::element::IndexWord;
use super::gap::{Gap, Lowered};
use super::opcodes::{
    array_load_op, definition_store, field_load_op, global_load_op, global_store_op,
    small_store_op, stored_by,
};
use super::sizes::VECTOR_WORDS;
use super::{Fteqcc, ValueUse};
use crate::Internal;
use crate::ir::{BodyStatement, Name};

/// What an update does with the value its target had.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OldValue {
    /// Read where it is: the update's own value is the new one.
    InPlace,
    /// Copied to a temporary first: a postfix step whose value is read gives it (FTEF-29.13).
    Copied,
}

/// What an update stores its value to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Updated {
    /// A definition, or a word of one.
    Place(Name),
    /// The field of the entity, a definition or the value of an expression (FTEF-24.1).
    Field(Name, Name),
    /// A word and the bits of it the value is packed in (FTEF-6.15).
    Packed(Name, Bitfield),
    /// The element of an array read and stored by its accessors at an index (FTEF-29.14).
    Accessor(DefId, Name, ArrayOf),
    /// What a pointer points at, at an index of the word it is read by (FTEF-29.19).
    Pointer(Name, Option<(Val, IndexWord)>),
    /// The element of an array at an index that is no constant, the integer index, read by
    /// `OP_LOADA_*` and stored through the array's address (FTEF-31.20).
    Element(DefId, Name),
    /// The element of an array at an index that is no constant on DarkPlaces' target, the
    /// integer index, read by `OP_GLOAD_*` and stored by `OP_GSTOREP_*` through the number of
    /// its global, taken again for the store (FTEF-31.45).
    Global(DefId, Name),
    /// An 8- or 16-bit member of an element of the array at an index that is no constant, or a
    /// bitfield of one, its index in its units from the array's start, read and stored through
    /// the array's address, taken again for the store (FTEF-6.46).
    NarrowElement(DefId, Name, Bitfield),
}

/// FTEF-29.17: the opcodes that update what an address points at in place, each a compound
/// assignment's (`opcodes_addstorep` and the others).
const IN_PLACE: [Op; 19] = [
    Op::AddstorepF,
    Op::AddstorepV,
    Op::AddstorepI,
    Op::AddstorepIf,
    Op::AddstorepFi,
    Op::SubstorepF,
    Op::SubstorepV,
    Op::SubstorepI,
    Op::SubstorepIf,
    Op::SubstorepFi,
    Op::MulstorepF,
    Op::MulstorepVf,
    Op::MulstorepVi,
    Op::MulstorepI,
    Op::MulstorepIf,
    Op::MulstorepFi,
    Op::DivstorepF,
    Op::BitsetstorepF,
    Op::BitclrstorepF,
];

impl Fteqcc<'_, '_> {
    /// FTEF-29.2, FTEF-29.5: `a OP= b`, and `a++` or `a--` (`b` none, the step of 1 of the
    /// operator's type, -1 for `a--` added), whose value is discarded. FTEF-29.17: an entity's
    /// field the check updates in place is `OP_ADDRESS` of the field, then the in-place opcode
    /// of the value through it, which has a result unless it is right-associative
    /// (FTEF-29.18). Else the target is read, its entity first and its field after the value
    /// (FTE-6.4); the operator the check chose is emitted on what was read and the value
    /// converted to the operator's right operand, folded or emulated as a binary operator is;
    /// its result converted to the target's type; and stored back as an assignment stores
    /// (FTEF-29.13), into the statement that made it where it can be. What a pointer points
    /// at is updated in place through it, or loaded and stored back (FTEF-29.24, FTEF-29.19).
    /// A field of 8 or 16 bits is not covered yet.
    pub(super) fn update(
        &mut self,
        node: &Node,
        target: &Node,
        value: Option<&Node>,
        used: ValueUse,
        gap: Gap,
    ) -> Lowered<Name> {
        let etype = target.typed.etype.ok_or(gap)?;
        let (op, scale) = match node.typed.opcode {
            Some(op) => (op, 1),
            None if etype == Etype::Pointer && value.is_none() => {
                self.pointer_step(target).ok_or(gap)?
            }
            None => return Err(gap.into()),
        };
        let place = self.updated_place(target, etype, gap)?;
        let postfix = matches!(node.kind, Kind::Expr(Expr::Postfix(_)));
        let mark = self.copies.len();
        let [_, by] = Opcode::of(op).ok_or(gap)?.operand_etypes();
        // FTEF-6.44: an 8- or 16-bit place is loaded before the value is read.
        let narrow_place = self.narrow(target).is_some()
            && matches!(place, Updated::Pointer(..) | Updated::NarrowElement(..));
        let first = if narrow_place {
            None
        } else {
            Some(self.update_operand(node, value, (by, scale), gap)?)
        };
        // FTE-18.13: a call's value read first is copied out of `RETURN` before the getter's
        // call that reads the element overwrites it.
        let operand_mark = self.copies.len();
        if let Some((Name::Return, _)) = first {
            self.live = Some(if by == Etype::Vector { VECTOR_WORDS } else { 1 });
        }
        if let Some((operand, _)) = first
            && IN_PLACE.contains(&op)
            && let Some(value) = self.update_in_place(target, place, (op, operand), mark, gap)?
        {
            return Ok(value);
        }
        let old = if used == ValueUse::Read && postfix {
            OldValue::Copied
        } else {
            OldValue::InPlace
        };
        let (place, current) = self.read_updated(target, (place, mark), old, gap)?;
        let operand = match first {
            Some((operand, constant)) => (self.renamed(operand, operand_mark), constant),
            None => self.update_operand(node, value, (by, scale), gap)?,
        };
        let updated = self.emit(node, None, op, current, Some(operand), gap)?;
        // FTEF-29.2: a compound assignment's result is converted to the target's type; a
        // step's is stored as it is (FTEF-29.5).
        let updated = match value {
            Some(_) => {
                let result = self.result_etype(node, op).ok_or(gap)?;
                self.convert(node, updated, result, etype, gap)?.0
            }
            None => updated.0,
        };
        let new = match place {
            Updated::Place(place) => place,
            Updated::Packed(..)
            | Updated::Accessor(..)
            | Updated::Field(..)
            | Updated::Pointer(..)
            | Updated::Element(..)
            | Updated::Global(..)
            | Updated::NarrowElement(..) => updated,
        };
        self.write_updated(node, target, place, updated, gap)?;
        // FTEF-29.13: a step after its operand reads the old value, the copy, the field's load
        // or the definition; a step before it and a compound assignment the new one.
        Ok(if postfix { current.0 } else { new })
    }

    /// What an update of `target`, of the type `etype`, reads and stores: its entity, pointer or
    /// index read now.
    fn updated_place(&mut self, target: &Node, etype: Etype, gap: Gap) -> Lowered<Updated> {
        Ok(if self.is_field(target)? {
            let (entity, field) = self.field_place(target, gap)?;
            Updated::Field(entity, field)
        } else if let Some((def, offset, narrow)) = self.narrow_element_offset(target, gap)? {
            Updated::NarrowElement(def, offset, narrow)
        } else if let Some((word, bitfield)) = self.packed(target, gap)? {
            Updated::Packed(word, bitfield)
        } else if let Some(entity) = self.member_element(target)? {
            // FTEF-31.33: an element of an entity's array of fields is updated as its field.
            let (entity, field) = self.element_field(target, entity, gap)?;
            Updated::Field(entity, field)
        } else if let Some((def, index, of)) = self.accessed_element(target)? {
            // FTEF-29.14: the index first, then the value.
            Updated::Accessor(def, self.accessor_index(target, index, of, gap)?, of)
        } else if self.through_pointer(target)? {
            // An 8- or 16-bit integer is updated as its own units (FTEF-6.44); a struct's
            // words are not covered yet.
            let (pointer, index) = match self.narrow(target) {
                Some(narrow) => self.narrow_place(target, narrow, gap)?,
                None if self.stored_words(target, etype)?.is_some() => return Err(gap.into()),
                None => self.pointer_index(target, gap)?,
            };
            Updated::Pointer(pointer, index)
        } else if self.by_address(target)? {
            if self.stored_words(target, etype)?.is_some() {
                return Err(gap.into());
            }
            let (def, at, mut word) = self.indexed(target, gap)?;
            Updated::Element(def, self.integer(at, &mut word))
        } else if self.by_global_number(target)? {
            if self.stored_words(target, etype)?.is_some() {
                return Err(gap.into());
            }
            let (def, at, mut word) = self.indexed(target, gap)?;
            Updated::Global(def, self.integer(at, &mut word))
        } else {
            Updated::Place(self.update_place(target, gap)?)
        })
    }

    /// FTEF-29.17: `op` of `operand` into `place` through its address, and the update's value;
    /// `None` for a place that has none. `mark` is how many copies out of `RETURN` there were
    /// when the place was read.
    fn update_in_place(
        &mut self,
        target: &Node,
        place: Updated,
        (op, operand): (Op, Name),
        mark: usize,
        gap: Gap,
    ) -> Lowered<Option<Name>> {
        let address = match place {
            // A field an array's getter gave is copied out of `RETURN` by a call the value
            // makes.
            Updated::Field(entity, field) => {
                let (entity, field) = (self.renamed(entity, mark), self.renamed(field, mark));
                self.made(Op::Address, entity, field)
            }
            // FTEF-29.24: through the pointer, or `OP_ADD_PIW` of it and an index other than 0.
            Updated::Pointer(pointer, index) if self.narrow(target).is_none() => {
                let pointer = self.renamed(pointer, mark);
                let index = match index {
                    Some(((at, constant), word)) => {
                        let at = (self.renamed(at, mark), constant);
                        Some(self.index_integer(target, (at, word), gap)?)
                    }
                    None => None,
                };
                match index {
                    Some((_, Some(constant))) if constant.eval_int() == Some(0) => pointer,
                    Some((at, _)) => self.made(Op::AddPiw, pointer, at),
                    None => pointer,
                }
            }
            Updated::Pointer(..)
            | Updated::Place(_)
            | Updated::Packed(..)
            | Updated::Accessor(..)
            | Updated::Element(..)
            | Updated::Global(..)
            | Updated::NarrowElement(..) => return Ok(None),
        };
        let makes = Opcode::of(op).is_some_and(Opcode::makes_value);
        let made = makes.then(|| Name::Made(self.next()));
        self.push(BodyStatement {
            a: Some(operand),
            b: Some(address),
            c: made,
            ..BodyStatement::bare(op)
        });
        // FTEF-29.18: one with no result gives the value it was given.
        Ok(Some(made.unwrap_or(operand)))
    }

    /// Reads `place`, which `target` is, before the update: the place as it is stored to, and
    /// its value, kept as `old` says. `mark` is how many copies out of
    /// `RETURN` there were when the place was read.
    fn read_updated(
        &mut self,
        target: &Node,
        (place, mark): (Updated, usize),
        old: OldValue,
        gap: Gap,
    ) -> Lowered<(Updated, Val)> {
        let etype = target.typed.etype.ok_or(gap)?;
        Ok(match place {
            Updated::Field(entity, field) => {
                // A field an array's getter gave is copied out of `RETURN` by a call the value
                // makes.
                let (entity, field) = (self.renamed(entity, mark), self.renamed(field, mark));
                // FTEF-27.9: a load the target lacks by the load it is written as.
                let load = field_load_op(Some(etype)).ok_or(gap)?;
                let load = match emulation(load) {
                    Emulation::Replaced(other) if !self.context_target(target).valid(load) => other,
                    _ => load,
                };
                let loaded = self.made(load, entity, field);
                (Updated::Field(entity, field), (loaded, None))
            }
            // FTEF-29.13: a step whose value is read copies the definition's old value to a
            // temporary first, by the store of its type (`QCC_StoreToSRef(tmp, ret, ...)`), and
            // adds to the copy; FTEF-27.9: an `OP_STORE_I` or `OP_STORE_P` the target lacks by
            // the store it is written as.
            Updated::Place(place) if old == OldValue::Copied => {
                let store = match etype {
                    Etype::Pointer => Some(Op::StoreP),
                    etype => definition_store(etype),
                };
                let store = store.ok_or(gap)?;
                let copy = match emulation(store) {
                    Emulation::Replaced(other) if !self.context_target(target).valid(store) => {
                        other
                    }
                    _ => store,
                };
                let old = Name::Made(self.next());
                self.push(BodyStatement {
                    a: Some(place),
                    b: Some(old),
                    ..BodyStatement::bare(copy)
                });
                (Updated::Place(place), (old, None))
            }
            Updated::Place(place) => (Updated::Place(place), (place, target.typed.constant)),
            // FTEF-29.14: the element read by the getter; its old value, when it is the
            // update's, copied out of `RETURN` first.
            Updated::Accessor(def, at, of) => {
                let at = self.renamed(at, mark);
                let read =
                    self.getter_call(target, Name::ArrayGet(def), (at, of), IndexRead::Twice);
                let read = if old == OldValue::Copied {
                    let copy = Name::Made(self.next());
                    self.push(BodyStatement {
                        a: Some(read),
                        b: Some(copy),
                        ..BodyStatement::bare(of.store())
                    });
                    copy
                } else {
                    read
                };
                (Updated::Accessor(def, at, of), (read, None))
            }
            // FTEF-29.19: what a pointer points at is loaded by `OP_LOADP_*` at the index made an integer, its value the old one, and stored at
            // the index made an integer again.
            Updated::Pointer(pointer, index) => {
                let pointer = self.renamed(pointer, mark);
                let read = index.map(|(at, word)| ((self.renamed(at.0, mark), at.1), word));
                let index = match read {
                    Some((at, word)) => Some(self.index_integer(target, (at, word), gap)?),
                    None => None,
                };
                let narrow = self.narrow(target);
                if let Some(narrow) = narrow {
                    let loaded = self.narrow_load(target, narrow, (pointer, index), gap)?;
                    (Updated::Pointer(pointer, read), (loaded, None))
                } else {
                    let load = self.pointer_load_op(target, etype).ok_or(gap)?;
                    let loaded = Name::Made(self.next());
                    self.push(BodyStatement {
                        a: Some(pointer),
                        b: index.map(|(at, _)| at),
                        c: Some(loaded),
                        ..BodyStatement::bare(load)
                    });
                    // The store makes the index read an integer again, as the load did.
                    (Updated::Pointer(pointer, read), (loaded, None))
                }
            }
            // FTEF-6.48: a packed value is read from its bits and packed back into its word.
            Updated::Packed(word, bitfield) => {
                let read = self.extend(target, word, bitfield, gap)?;
                (Updated::Packed(word, bitfield), (read, None))
            }
            Updated::NarrowElement(def, offset, narrow) => {
                let offset = self.renamed(offset, mark);
                let read = self.narrow_element_load(target, (def, offset, narrow), gap)?;
                (Updated::NarrowElement(def, offset, narrow), (read, None))
            }
            // FTEF-31.19: the element loaded at the index, its value the old one.
            Updated::Element(def, at) => {
                let at = self.renamed(at, mark);
                let load = array_load_op(etype).ok_or(gap)?;
                let loaded = self.made(load, Name::Def(def, 0), at);
                (Updated::Element(def, at), (loaded, None))
            }
            // FTEF-31.46: the element loaded through its global's number.
            Updated::Global(def, at) => {
                let at = self.renamed(at, mark);
                let load = global_load_op(etype).ok_or(gap)?;
                let number = self.made(Op::AddI, Name::GlobalNumber(def), at);
                let loaded = self.made_from(load, number);
                (Updated::Global(def, at), (loaded, None))
            }
        })
    }

    /// Stores `updated` back to `place`, which `target` is.
    fn write_updated(
        &mut self,
        node: &Node,
        target: &Node,
        place: Updated,
        updated: Name,
        gap: Gap,
    ) -> Lowered<()> {
        let etype = target.typed.etype.ok_or(gap)?;
        match place {
            Updated::Packed(word, bitfield) => {
                self.pack(node, (updated, None), (word, bitfield), gap)?;
            }
            Updated::NarrowElement(def, offset, narrow) => {
                self.element_small_store(target, (def, offset, narrow), (updated, None))?;
            }
            Updated::Accessor(def, at, of) => self.setter_call(def, (at, of), updated),
            Updated::Pointer(pointer, index) => {
                let index = match index {
                    Some(index) => Some(self.index_integer(target, index, gap)?),
                    None => None,
                };
                match self.narrow(target) {
                    Some(narrow) => {
                        let op = small_store_op(narrow);
                        self.small_store(target, op, (updated, None), (pointer, index))?;
                    }
                    None => {
                        let index = index.map(|(at, _)| at);
                        self.store_through(target, (pointer, index), updated, (etype, None))?;
                    }
                }
            }
            Updated::Field(entity, field) => {
                let through = etype.storep(&self.context_target(target));
                self.write_field(target, (entity, field), updated, through);
            }
            Updated::Element(def, at) => {
                let at = (def, at, IndexWord::Integer);
                self.address_store(target, at, updated, (etype, None))?;
            }
            Updated::Global(def, at) => {
                let store = global_store_op(etype).ok_or(gap)?;
                let number = self.made(Op::AddI, Name::GlobalNumber(def), at);
                self.push(BodyStatement {
                    a: Some(updated),
                    b: Some(number),
                    ..BodyStatement::bare(store)
                });
            }
            Updated::Place(place) => {
                // `opt_assignments`: a value the statement before made is made in the target.
                let store = stored_by(&self.context_target(target), etype).ok_or(gap)?;
                if let Some(made) = self.collapsed_by(updated, store) {
                    made.c = Some(place);
                } else {
                    self.push(BodyStatement {
                        a: Some(updated),
                        b: Some(place),
                        ..BodyStatement::bare(store)
                    });
                }
            }
        }
        Ok(())
    }

    /// An update's operand: its value converted to the opcode's right operand (FTEF-29.2), or a
    /// step's 1, scaled by a pointer's step (FTEF-29.5).
    fn update_operand(
        &mut self,
        node: &Node,
        value: Option<&Node>,
        (by, scale): (Etype, i32),
        gap: Gap,
    ) -> Lowered<Val> {
        if let Some(value) = value {
            let read = self.value(value)?;
            return self.converted(node, value, read, by, gap);
        }
        let decrement = matches!(
            node.kind,
            Kind::Expr(
                Expr::Postfix(PostfixStep::Decrement) | Expr::Unary(Some(UnaryOp::PreDecrement))
            )
        );
        let step: i32 = if decrement { -1 } else { 1 };
        let step = match by {
            Etype::Float => Constant::float(f32::from(i8::try_from(step).map_err(|_| gap)?)),
            Etype::Integer | Etype::Uint => Constant::int(step.checked_mul(scale).ok_or(gap)?),
            _ => return Err(gap.into()),
        };
        Ok((Name::Immediate(step.immediate().ok_or(gap)?), Some(step)))
    }

    /// Whether every index of the chain of elements and members that `node` ends, down to its
    /// root, is a constant.
    pub(super) fn constant_chain(&self, node: &Node) -> Lowered<bool> {
        let mut at = self.unparenthesised(node)?;
        loop {
            match at.kind {
                Kind::Expr(Expr::Member) => at = self.unparenthesised(self.only_child(at)?)?,
                Kind::Expr(Expr::Index) => {
                    let [base, index] = at.children.as_slice() else {
                        return Err(Internal::Unlowered.into());
                    };
                    if self.node(*index)?.typed.constant.is_none() {
                        return Ok(false);
                    }
                    at = self.unparenthesised(self.node(*base)?)?;
                }
                _ => return Ok(true),
            }
        }
    }

    /// The definition, or the word of one, an update's `target` names: a definition, an
    /// element at a constant index, or a struct's member of either (FTEF-31.42).
    pub(super) fn update_place(&mut self, target: &Node, gap: Gap) -> Lowered<Name> {
        let element = match target.kind {
            Kind::Expr(Expr::Member) => {
                Some(self.only_child(target)?).filter(|of| of.kind == Kind::Expr(Expr::Index))
            }
            Kind::Expr(Expr::Index) => Some(target),
            _ => None,
        };
        let Some(element) = element else {
            return match target.kind {
                Kind::Expr(Expr::Member) => self.struct_member(target, gap),
                _ => self.place(target).map_err(|stop| stop.within(gap)),
            };
        };
        let [base, index] = element.children.as_slice() else {
            return Err(Internal::Unlowered.into());
        };
        let base = self.index_base(*base)?;
        if self.node(*index)?.typed.constant.is_none() || self.is_field(base)? {
            return Err(gap.into());
        }
        match target.kind {
            Kind::Expr(Expr::Member) => self.struct_member(target, gap),
            _ => self.element(target),
        }
    }

    /// FTEF-29.5: the step of a pointer `target`, the opcode adding it and the units of one,
    /// `inc *= ref->cast->aux_type->size`: a narrow type's bytes by `OP_ADD_I`, else words by `OP_ADD_PIW`,
    /// one for `void`; `None` for a pointee of no size the lowering knows.
    fn pointer_step(&self, target: &Node) -> Option<(Op, i32)> {
        let Some(Type::Pointer(pointee)) = target.typed.ty.as_ref() else {
            return None;
        };
        if **pointee == Type::Simple(SimpleType::Void) {
            return Some((Op::AddPiw, 1));
        }
        let pointee = self.function.index.alias(pointee).unwrap_or(pointee);
        match pointee.fteqcc_scalar() {
            Some(CScalar::Int8 | CScalar::Uint8) => return Some((Op::AddI, 1)),
            Some(CScalar::Int16 | CScalar::Uint16) => return Some((Op::AddI, 2)),
            _ => {}
        }
        let words = self.element_words(Some(pointee))?;
        Some((Op::AddPiw, i32::try_from(words).ok()?))
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_StoreSRefToRef, QCC_StoreToArray

//! Storing a value to what a reference names.

use qc_diag::{Code, Span};
use qc_progs::Op;

use super::narrow::narrow_bits;
use crate::VECTOR_WORDS_FLOAT;
use crate::check::constant::Constant;
use crate::check::etype::Etype;
use crate::check::expr::{Checker, Fatal};
use crate::check::pointer::IndexUnits;
use crate::check::{ElementRef, Fold, RefStore, Reference, Value};
use crate::ty::{SimpleType, Type};

impl Checker<'_> {
    /// `QCC_StoreSRefToRef`: the store of `stored` to `lhs`, of type `target`, by the kind of its
    /// reference, `how` saying what is written to a definition or an element at a constant
    /// index.
    ///
    /// A definition's store is an update's ([`Checker::definition_store`]), an assignment
    /// writing its own; an element at a constant index is its definition's word
    /// ([`Checker::element_store`]); neither is written when the value is packed into its word
    /// (FTEF-6.48). An entity's field is stored through its address
    /// ([`Checker::field_store`]), an 8- or 16-bit one by a small store (FTEF-2.12). A pointer's
    /// index is made an integer ([`Checker::store_target`]) and the value stored through it
    /// ([`Self::store_to_pointer`]).
    ///
    /// FTEF-31.5: an element at an index that is no constant (`QCC_StoreToArray`) is stored by
    /// its address when the target has `OP_GLOBALADDRESS` or `OP_GSTOREP_F`, the index made an
    /// integer; else by the `ArraySet` function ([`Checker::array_set`]), a value of another
    /// type than the element's the fatal error "Type mismatch on indexed assignment of NAME: A
    /// VALUE, needed B.", a vector's component index divided by 3, the index made a float. A
    /// string's character is stored by `OP_STOREP_C` or `OP_STOREP_I8`, emulated as a word's
    /// load, mask and or.
    pub(in crate::check) fn store_to_ref(
        &mut self,
        lhs: &Value,
        stored: &Value,
        (target, how): (&Type, RefStore),
        span: Span,
    ) -> Result<(), Fatal> {
        // FTEF-6.15, FTEF-6.51: a bitfield whose store does not pack it, through a pointer or
        // at an index that is no constant, stores no bit offset (`else if (dest->bitofs)`).
        let unpacked = match &lhs.reference {
            Reference::Pointer(pointer) => Some(&pointer.base),
            Reference::Element(element) if element.index.known().is_none() => Some(&element.base),
            _ => None,
        };
        if let Some(base) = unpacked
            && lhs.bit_offset() != 0
        {
            let message = format!("left operand ({base}) has a bit offset");
            self.env.report(Code::E0357, span, message);
        }
        match &lhs.reference {
            Reference::Global => match how {
                RefStore::Assigned(_) | RefStore::Packed => Ok(()),
                RefStore::Updated(_) => self.definition_store(lhs, stored, target, span),
            },
            Reference::Element(element) if element.index.known().is_some() => {
                let fold = match how {
                    RefStore::Packed => return Ok(()),
                    RefStore::Assigned(fold) | RefStore::Updated(Some(fold)) => fold,
                    RefStore::Updated(None)
                        if stored.temp.is_some() && stored.temp == self.emission.last_temp =>
                    {
                        Fold::Folded
                    }
                    RefStore::Updated(None) => Fold::Stored,
                };
                self.element_store(stored, (target, span), fold);
                Ok(())
            }
            Reference::Element(element) => {
                self.array_set(lhs, target, span)?;
                let ElementRef {
                    base,
                    index,
                    vector,
                } = element.as_ref();
                let target = self.env.target_at(span.start);
                // FTEF-31.45: with no `OP_GLOBALADDRESS`, DarkPlaces' store through the
                // global's number.
                if !target.valid(Op::Globaladdress) && target.valid(Op::GstorepF) {
                    let index = self.converted(index, Etype::Integer, span)?;
                    if self.global {
                        return Ok(());
                    }
                    return self.store_to_global_number(lhs, &index, stored, span);
                }
                if target.valid(Op::Globaladdress) {
                    // FTEF-31.20: on FTE's target, whose stores take an offset, the array's
                    // address, then the index made an integer, then the store of the value
                    // through the address at the index; on one whose stores take none, the
                    // address of the element, `OP_GLOBALADDRESS` of the array and the index,
                    // then the store through it (FTEF-31.39).
                    let through = target.valid(Op::Globaladdress) && !self.global;
                    let integer = |checker: &mut Self| {
                        if checker.etype_of(&index.ty) == Some(Etype::Integer) {
                            Ok(index.clone())
                        } else {
                            checker.converted(index, Etype::Integer, span)
                        }
                    };
                    if !(through && lhs.named()) {
                        integer(self)?;
                        return Ok(());
                    }
                    let index = if target.stores_at_offset() {
                        self.global_address(&lhs.ty);
                        Some(integer(self)?)
                    } else {
                        integer(self)?;
                        self.global_address(&lhs.ty);
                        None
                    };
                    // FTEF-6.44, FTEF-6.45, FTEF-31.20: the element is stored through the
                    // address as through a pointer, a value of no word type word by word
                    // (`QCC_StoreToPointer`).
                    return self.store_to_pointer(
                        lhs,
                        (index.as_ref(), IndexUnits::Words),
                        stored,
                        span,
                    );
                }
                let null = stored.known().is_some_and(Constant::null);
                if !null && self.etype_of(&stored.ty) != self.etype_of(&lhs.ty) {
                    let message = format!(
                        "Type mismatch on indexed assignment of {base}: {} {}, needed {}.",
                        self.env.type_name(&stored.ty),
                        stored.label(),
                        self.env.type_name(&lhs.ty)
                    );
                    return self.fatal(Code::E0337, span, message).map(|_| ());
                }
                let float = self.converted(index, Etype::Float, span)?;
                if *vector {
                    let three = Value::constant(Constant::float(VECTOR_WORDS_FLOAT));
                    self.emit(Op::DivF, &float, &three, span)?;
                }
                Ok(())
            }
            Reference::Character(index) => self.store_character(lhs, index, stored, span),
            Reference::Accessor(accessor) => self.accessor_set(lhs, accessor, stored, span),
            Reference::Field(_) => {
                self.field_store(lhs);
                // FTEF-2.12: a field of an 8- or 16-bit integer is stored through its address.
                match narrow_bits(&lhs.ty) {
                    Some(16) => self.small_store(Op::StorepI16, stored, None, span),
                    Some(_) => self.small_store(Op::StorepI8, stored, None, span),
                    None => Ok(()),
                }
            }
            Reference::ArrayHead(_) => Ok(()),
            Reference::Pointer(_) => {
                let lhs = self.store_target(lhs, span)?;
                let Reference::Pointer(pointer) = &lhs.reference else {
                    return Ok(());
                };
                let index = pointer.index.clone();
                self.store_to_pointer(&lhs, (index.as_ref(), IndexUnits::Aligned), stored, span)
            }
        }
    }

    /// A string's character at `index` stored (`QCC_StoreSRefToRef`, `case REF_STRING:`):
    /// `OP_STOREP_C` for a float when the target has it, else `OP_STOREP_I8` when it has that,
    /// else `OP_STOREP_C` or `OP_STOREP_I8`; the value made a float or an integer for it, and the
    /// index an integer, added to the string by `OP_ADD_I` on a target whose stores take no
    /// offset; then [`Self::small_store`].
    fn store_character(
        &mut self,
        lhs: &Value,
        index: &Value,
        stored: &Value,
        span: Span,
    ) -> Result<(), Fatal> {
        let target = self.env.target_at(span.start);
        let float = self.etype_of(&stored.ty) == Some(Etype::Float);
        let op = if (float && target.valid(Op::StorepC))
            || (!target.valid(Op::StorepI8) && target.valid(Op::StorepC))
        {
            Op::StorepC
        } else {
            Op::StorepI8
        };
        // `QCC_SupplyConversion(source, ...)`, then the index's, each refusing a type that does
        // not convert.
        let int = Type::Named("__int32".into());
        let to = if op == Op::StorepC {
            Type::Simple(SimpleType::Float)
        } else {
            int.clone()
        };
        let value = self.supplied(stored, &to, span)?;
        let index = self.supplied(index, &int, span)?;
        let string = Value {
            ty: Type::Simple(SimpleType::String),
            reference: Reference::Global,
            ..lhs.clone()
        };
        let index = if target.stores_at_offset() {
            Some(index)
        } else {
            self.emit(Op::AddI, &string, &index, span)?;
            None
        };
        self.small_store(op, &value, index.as_ref(), span)
    }
}

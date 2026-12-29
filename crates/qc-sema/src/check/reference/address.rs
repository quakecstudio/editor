// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_GenerateAddressOf

//! The address of a reference, `&name`.

use qc_diag::{Code, Span};
use qc_preproc::FteFlag;
use qc_progs::Op;

use super::narrow::{BYTE_BITS, element_bytes, narrow_bits};
use crate::check::constant::Constant;
use crate::check::etype::Etype;
use crate::check::expr::{Checked, Checker};
use crate::check::member::WORD_ALIGNMENT;
use crate::check::pointer::{WORD_BYTES, int};
use crate::check::{Constness, MemberArray, MemberStart, Reference, Sym, Value};
use crate::ty::{SimpleType, Type};

impl Checker<'_> {
    /// FTEF-31.4: `QCC_PR_GenerateAddressOf`: a field's address by `OP_ADDRESS`; a
    /// definition's, an element's or an array's by `OP_GLOBALADDRESS`, which a target without it
    /// refuses, the fatal error "Address-of operator is not supported in this form without
    /// extensions", with the warning for a local not `static` "Address-of operator on local TYPE
    /// NAME is unsafe if recursing" once per definition; a pointer's element by `OP_ADD_PIW`.
    pub(in crate::check) fn address_of(&mut self, value: &Value, span: Span) -> Checked {
        let pointer_to = |ty: &Type| Value::of(Type::Pointer(ty.clone().into()));
        match value.reference.clone() {
            // `OP_ADDRESS` of the entity and the field, into a temporary a store may fold.
            Reference::Field(_) if !self.global => {
                self.wrote();
                let temp = Some(self.env.temps().take(1));
                self.emission.last_temp = temp;
                Ok(Value {
                    temp,
                    ..pointer_to(&value.ty)
                })
            }
            Reference::Field(_) | Reference::Accessor(_) => Ok(pointer_to(&value.ty)),
            // FTEF-6.49: a member array through a pointer is `&(p[words])`, the pointer plus
            // the words to the member by `OP_ADD_PIW`; at no words, the pointer itself.
            Reference::ArrayHead(Some(MemberArray {
                through: Some(through),
                start,
                ..
            })) => {
                let address = pointer_to(&value.ty);
                let words = match start {
                    MemberStart::Word(word) => int(i32::try_from(word).unwrap_or(i32::MAX)),
                    MemberStart::Index(index) => self.converted(&index, Etype::Integer, span)?,
                };
                if words.known().is_some_and(|c| c.i() == 0) {
                    return Ok(self.pointer_itself(&value.ty, Some(&through)));
                }
                let sum = self.emit(Op::AddPiw, &address, &words, span)?;
                Ok(Value {
                    ty: address.ty,
                    ..sum
                })
            }
            Reference::Global | Reference::ArrayHead(_) | Reference::Element(_) => {
                self.definition_address(value, span)
            }
            Reference::Pointer(pointer) => {
                // FTEF-31.12: `&p[i]` of a pointee not word-aligned, an 8- or 16-bit integer or
                // a struct of them (FTEF-6.53), is `p + i` in bytes, by `OP_ADD_I`: the index
                // made an integer times its alignment's bytes, a constant's folded, as
                // `QCC_Eval_Int` of a constant index gives it.
                if let Some(index) = &pointer.index
                    && index.known().is_none_or(|c| c.i() != 0)
                    && let Some(bits) =
                        Some(self.align_of(&value.ty)).filter(|&a| a != WORD_ALIGNMENT)
                {
                    let address = pointer_to(&value.ty);
                    let index = self.converted(index, Etype::Integer, span)?;
                    let offset = self.emit(Op::MulI, &element_bytes(bits), &index, span)?;
                    let sum = self.emit(Op::AddI, &address, &offset, span)?;
                    return Ok(Value {
                        ty: address.ty,
                        ..sum
                    });
                }
                // `&p[i]` is `p + i`, by `OP_ADD_PIW`.
                if let Some(index) = &pointer.index
                    && index.known().is_none_or(|c| c.i() != 0)
                {
                    let index = self.converted(index, Etype::Integer, span)?;
                    let address = pointer_to(&value.ty);
                    let sum = self.emit(Op::AddPiw, &address, &index, span)?;
                    return Ok(Value {
                        ty: address.ty,
                        ..sum
                    });
                }
                // `&p[0]` and `&*p` are the pointer itself, `QCC_PR_GenerateAddressOf` giving
                // back the pointer's own reference (FTEF-6.49).
                Ok(self.pointer_itself(&value.ty, pointer.pointer.as_deref()))
            }
            Reference::Character(_) => {
                let message =
                    "Cannot use addressof operator ('&') on a global. Please use the FTE target.";
                self.fatal(Code::E0361, span, message.to_owned())
            }
        }
    }

    /// FTEF-31.48: the address of a definition, an array, an element or a member, by
    /// `OP_GLOBALADDRESS`, which a target without it refuses.
    fn definition_address(&mut self, value: &Value, span: Span) -> Checked {
        let pointer_to = |ty: &Type| Value::of(Type::Pointer(ty.clone().into()));
        if !self.env.target_at(span.start).valid(Op::Globaladdress) {
            let suggestion = if value.is_array_head() {
                "either '#pragma target fte' or '#pragma flag enable brokenarray'"
            } else {
                ": #pragma target fte"
            };
            let message = format!(
                "Address-of operator is not supported in this form without extensions. \
                 Consider the use of{}{suggestion}",
                if value.is_array_head() { " " } else { "" }
            );
            return self.fatal(Code::E0331, span, message);
        }
        if let Some(def) = value.sym.def()
            && self.env.is_local(def)
            && self.held.addressed.insert(def)
        {
            let message = format!(
                "Address-of operator on local {} {} is unsafe if recursing (and still \
                 bloated when not). Consider use of 'static' or 'auto'.",
                self.env.type_name(&value.ty),
                value.label()
            );
            self.env.report(Code::W0250, span, message);
        }
        // FTEF-31.48: the index is the reference's own, in words from the definition's
        // start. A constant one is the definition named whole and the words; one that is no
        // constant is of the definition at the words known. A definition named alone, a
        // parameter and a temporary are named as they are.
        let place = value.definition_place();
        let member = !value.returned
            && value.temp.is_none()
            && matches!(value.sym, Sym::Def(_, _, at) if at != 0);
        let (base, index) = match (&value.reference, place) {
            (Reference::ArrayHead(None), _) => (value.named(), None),
            (Reference::Global, _) if !member => (value.named(), None),
            (_, Some(place)) => match place.index() {
                Some(index) => (true, Some(self.converted(index, Etype::Integer, span)?)),
                None => (
                    true,
                    Some(int(i32::from_le_bytes(place.words().to_le_bytes()))),
                ),
            },
            // A constant vector's component folded to its immediate has no word of the
            // vector to address, and a member array through a pointer is not a definition's.
            (_, None) => (false, None),
        };
        let word = match value.sym {
            Sym::Def(_, _, word) => Some(word),
            Sym::Temp | Sym::Immediate(_) | Sym::Address(..) | Sym::GlobalNumber(_) => None,
        };
        // FTEF-21.36: under `pointerrelocs` an address at global scope, and in a function one
        // at a constant index, is the immediate `QCC_MakeGAddress` makes, relocated as the
        // definition is laid out; at global scope without it no statement is generated.
        let relocs = self.env.flags_at(span.start).has(FteFlag::Pointerrelocs);
        let indexed = matches!(
            value.reference,
            Reference::Element(_) | Reference::ArrayHead(Some(_))
        );
        if relocs
            && (self.global || indexed)
            && let Some(place) = value.definition_place().filter(|p| p.index().is_none())
        {
            let bytes = match narrow_bits(&value.ty).filter(|_| indexed) {
                Some(bits) => place
                    .words()
                    .wrapping_mul(bits.checked_div(BYTE_BITS).unwrap_or_default()),
                None => place.words().wrapping_mul(WORD_BYTES.unsigned_abs()),
            };
            return Ok(Value {
                constness: Constness::Opaque,
                sym: Sym::Address(place.def(), bytes),
                ..pointer_to(&value.ty)
            });
        }
        if self.global {
            let message = format!(
                "Unable to generate statements at global scope ({}).",
                Op::Globaladdress.name()
            );
            self.env.report(Code::E0345, span, message);
            return Ok(pointer_to(&value.ty));
        }
        if !base {
            return Ok(pointer_to(&value.ty));
        }
        // FTEF-31.40: an element of 8 or 16 bits is addressed in bytes, which
        // `OP_GLOBALADDRESS`'s index of words does not count: the array's address,
        // then `OP_ADD_I` of the index times the element's bytes.
        if let Some(bits) = narrow_bits(&value.ty) {
            // FTEF-6.47: a narrow member of a struct is the address of the definition whole
            // and the bytes to the member, its words' and its own (`if (operand->bitofs) ptr =
            // QCC_PR_Statement(&pr_opcodes[OP_ADD_I], ptr, QCC_MakeIntConst(operand->bitofs/8),
            // NULL)`).
            if let (Some(member), Some(place)) = (value.bitfield, value.definition_place())
                && place.index().is_none()
            {
                let bytes = place
                    .words()
                    .wrapping_mul(WORD_BYTES.unsigned_abs())
                    .wrapping_add(member.byte);
                let address = self.global_address(&value.ty);
                let bytes = int(i32::from_le_bytes(bytes.to_le_bytes()));
                let address = self.emit(Op::AddI, &address, &bytes, span)?;
                return Ok(Value {
                    ty: Type::Pointer(value.ty.clone().into()),
                    ..address
                });
            }
            // A narrow member array's index is in words: not modelled.
            let own = matches!(&value.reference, Reference::Element(element) if !element.vector)
                && value.bitfield.is_none()
                && word == Some(0);
            let Some(index) = index.as_ref().filter(|_| own) else {
                return Ok(self.global_address(&value.ty));
            };
            let array = self.global_address(&value.ty);
            let offset = self.emit(Op::MulI, index, &element_bytes(bits), span)?;
            let address = self.emit(Op::AddI, &array, &offset, span)?;
            return Ok(Value {
                ty: Type::Pointer(value.ty.clone().into()),
                ..address
            });
        }
        // `OP_GLOBALADDRESS` of the definition and the index
        // (`QCC_PR_Statement(&pr_opcodes[OP_GLOBALADDRESS], operand->base,
        // operand->index.cast?QCC_SupplyConversion(operand->index, ev_integer,
        // true):nullsref, NULL)`).
        Ok(self.global_address(&value.ty))
    }

    /// `OP_GLOBALADDRESS` into a temporary: a pointer to a `pointee`.
    pub(super) fn global_address(&mut self, pointee: &Type) -> Value {
        self.wrote();
        let temp = Some(self.env.temps().take(1));
        self.emission.last_temp = temp;
        Value {
            temp,
            ..Value::of(Type::Pointer(pointee.clone().into()))
        }
    }

    /// `&e` (`QCC_PR_RefTerm`): under `qccx` a float is a pointer to a float, and a string,
    /// field, entity or function a float; a temporary not reached through a pointer is the
    /// error "Address-of temp on line FILE:LINE" and stays the value it is; anything else is
    /// its address (FTEF-31.4).
    pub(in crate::check) fn address_term(&mut self, operand: Value, span: Span) -> Checked {
        if self.env.flags_at(span.start).has(FteFlag::Qccx) {
            match self.etype_of(&operand.ty) {
                // FTEF-31.13: "casts it to a (pre-dereferenced) pointer", a float read through
                // the value as an address.
                Some(Etype::Float) => {
                    return Ok(Value {
                        readonly: false,
                        reference: Reference::pointer(operand.label(), None, None),
                        ..Value::of(Type::Simple(SimpleType::Float))
                    });
                }
                // FTEF-31.17: the cast keeps the symbol, so the first field, at offset 0, is a
                // null constant (`QCC_SRef_IsNull`), which casts to any type with no warning.
                Some(Etype::Field)
                    if operand.reference == Reference::Global
                        && operand
                            .sym
                            .def()
                            .is_some_and(|def| self.env.first_field(def)) =>
                {
                    return Ok(Value {
                        ty: Type::Simple(SimpleType::Float),
                        ..Value::constant(Constant::float(0.0))
                    });
                }
                Some(Etype::String | Etype::Field | Etype::Entity | Etype::Function) => {
                    return Ok(Value::of(Type::Simple(SimpleType::Float)));
                }
                _ => {}
            }
        }
        let temporary = operand.sym == Sym::Temp
            && operand.name.is_none()
            && operand.reference == Reference::Global;
        if temporary {
            let message = format!("Address-of temp on line {}", self.env.file_line(span));
            self.env.report(Code::E0335, span, message);
            return Ok(operand);
        }
        self.address_of(&operand, span)
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_BitfieldToDef

//! Arrays of 8- and 16-bit elements and bitfields: which bits of a word a reference names, and
//! the steps that take them out.

use qc_diag::{Code, Span};
use qc_progs::Op;
use qc_syntax::c_scalar::CScalar;

use super::index::f32_index;
use crate::cast::ConstType;
use crate::check::constant::Constant;
use crate::check::expr::{Checked, Checker};
use crate::check::pointer::int;
use crate::check::{Bitfield, Reference, Sym, Value};
use crate::ty::Type;

/// The word of its array the narrow element at index `at` is in, and the bit of that word it
/// starts at: `bitofs>>5` and `bitofs&31` of `bitofs = at * bits` (FTEF-2.12).
fn narrow_position(at: i32, bits: u32) -> (u32, u32) {
    let bit = u32::from_le_bytes(at.to_le_bytes()).wrapping_mul(bits);
    (
        bit.checked_div(WORD_BITS).unwrap_or_default(),
        bit.checked_rem(WORD_BITS).unwrap_or_default(),
    )
}

/// The bytes of an element `bits` wide, as an integer constant (`QCC_MakeIntConst(align/8)`).
pub(super) fn element_bytes(bits: u32) -> Value {
    let bytes = bits
        .checked_div(BYTE_BITS)
        .and_then(|b| i32::try_from(b).ok());
    int(bytes.unwrap_or(1))
}

/// The bits of an 8- or 16-bit integer type, `ev_bitfld`'s `bits` (FTEF-2.12).
pub(in crate::check) fn narrow_bits(ty: &Type) -> Option<u32> {
    match ty.fteqcc_scalar() {
        Some(CScalar::Int8 | CScalar::Uint8) => Some(8),
        Some(CScalar::Int16 | CScalar::Uint16) => Some(16),
        _ => None,
    }
}

/// The bits of a word, which an 8- or 16-bit element is packed into.
const WORD_BITS: u32 = 32;

/// The bits of a byte, which the address of an 8- or 16-bit element counts in.
pub(super) const BYTE_BITS: u32 = 8;

impl Checker<'_> {
    /// FTEF-2.12: a definition of an 8- or 16-bit integer, `ev_bitfld`, read as a bitfield at bit
    /// 0 is ([`Self::extend_bits`]).
    pub(super) fn extend_narrow(&mut self, value: Value, span: Span) -> Checked {
        match narrow_bits(&value.ty) {
            Some(bits) if value.sym.def().is_some() => self.extend_bits(&value, 0, bits, span),
            Some(_) | None => Ok(value),
        }
    }

    /// FTEF-2.12: an element of an array of 8- or 16-bit integers: at a constant index the
    /// bitfield `index * bits` bits in, its word's offset `& 31` (`ret.ofs += bitofs>>5`); at
    /// another, read through its address (`QCC_PR_GenerateAddressOf`) by the narrow load.
    pub(super) fn narrow_element(
        &mut self,
        value: Value,
        index: &Value,
        bits: u32,
        span: Span,
    ) -> Checked {
        if let Some(constant) = index.known() {
            let at = if constant.ty == ConstType::Float {
                f32_index(constant.f())
            } else {
                constant.i()
            };
            let (word, offset) = narrow_position(at, bits);
            // The element's word of the array (`ret.ofs += bitofs>>5`), read at its bit.
            // A narrow member of a struct that is an element is at its own word already.
            let packed = if self.narrow_array(&value) {
                Value {
                    reference: Reference::Global,
                    sym: value.sym.at(word),
                    ..value
                }
            } else {
                value
            };
            return self.extend_bits(&packed, offset, bits, span);
        }
        self.address_of(&value, span)?;
        let narrow = Value {
            reference: Reference::Global,
            ..value
        };
        self.load_from_pointer(narrow, None, span)
    }

    /// Whether `value` is an element of a definition that is itself an array of 8- or 16-bit
    /// integers, whose index counts those elements (FTEF-2.12).
    fn narrow_array(&self, value: &Value) -> bool {
        value.bitfield.is_none()
            && value.sym.def().is_some_and(|def| {
                self.env.is_array(def)
                    && self
                        .env
                        .definition(def)
                        .is_some_and(|definition| narrow_bits(&definition.ty).is_some())
            })
    }

    /// FTEF-2.12: an element at a constant index of an array of 8- or 16-bit integers, or a
    /// field of one, as a store packs it (`QCC_StoreSRefToRef`, `dest->cast->type ==
    /// ev_bitfld`): a bitfield `index * bits` bits into its word, which is read as its
    /// `parentclass`; a field's index is "Unable to evaluate to numeric constant", and 0.
    pub(in crate::check) fn narrow_bitfield(&mut self, lhs: &Value, span: Span) -> Option<Value> {
        // A struct's member is at its own bit of its word already (FTEF-6.15).
        if lhs.bitfield.is_some() {
            return None;
        }
        let bits = narrow_bits(&lhs.ty)?;
        let at = match &lhs.reference {
            Reference::Element(element) => {
                let constant = element.index.known()?;
                if constant.ty == ConstType::Float {
                    f32_index(constant.f())
                } else {
                    constant.i()
                }
            }
            // `QCC_Eval_Int` of the field, which is no number.
            Reference::Field(_) => {
                let message = "Unable to evaluate to numeric constant".to_owned();
                self.env.report(Code::E0359, span, message);
                0
            }
            _ => return None,
        };
        let signed = matches!(lhs.ty.fteqcc_scalar(), Some(CScalar::Int8 | CScalar::Int16));
        let parent = if signed { "__int32" } else { "__uint32" };
        let (word, offset) = narrow_position(at, bits);
        let packed = Value {
            ty: Type::Named(parent.into()),
            bitfield: Some(Bitfield {
                bits,
                offset,
                word: 0,
                byte: 0,
                signed,
            }),
            ..lhs.clone()
        };
        // An element is the word of its array it is packed in (`ret.ofs += bitofs>>5`).
        // A narrow member of a struct that is an element, and a narrow member array's element,
        // whose index counts words, are not modelled.
        Some(match &lhs.reference {
            Reference::Element(_) if self.narrow_array(lhs) => Value {
                reference: Reference::Global,
                sym: lhs.sym.at(word),
                ..packed
            },
            Reference::Element(_) => packed,
            _ => packed,
        })
    }

    /// FTEF-2.12: a local of the 8- or 16-bit integer type `ty` as its initialiser packs it, a
    /// bitfield `offset` bits into a word of its `parentclass`.
    pub(in crate::check) fn narrow_local(&self, ty: &Type, offset: u32) -> Option<Value> {
        let bits = narrow_bits(ty)?;
        let signed = matches!(ty.fteqcc_scalar(), Some(CScalar::Int8 | CScalar::Int16));
        let parent = if signed { "__int32" } else { "__uint32" };
        Some(Value {
            bitfield: Some(Bitfield {
                bits,
                offset: offset & 31,
                word: 0,
                byte: 0,
                signed,
            }),
            ..Value::of(Type::Named(parent.into()))
        })
    }

    /// `QCC_BitfieldToDef`: a value of an 8- or 16-bit integer type `offset` bits into its word,
    /// extended by `OP_BITEXTEND_I`, or `OP_BITEXTEND_U` for an unsigned one, with
    /// `(offset<<8)|bits`, to its `parentclass`, `int` or `uint`.
    fn extend_bits(&mut self, value: &Value, offset: u32, bits: u32, span: Span) -> Checked {
        let signed = matches!(
            value.ty.fteqcc_scalar(),
            Some(CScalar::Int8 | CScalar::Int16)
        );
        let (op, parent) = if signed {
            (Op::BitextendI, "__int32")
        } else {
            (Op::BitextendU, "__uint32")
        };
        let mask = offset.checked_shl(8).map_or(bits, |high| high | bits);
        let extended = self.emit(op, value, &Value::constant(Constant::uint(mask)), span)?;
        Ok(Value {
            ty: Type::Named(parent.into()),
            sym: Sym::Temp,
            ..extended
        })
    }
}

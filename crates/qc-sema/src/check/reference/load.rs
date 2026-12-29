// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_LoadFromPointer

//! Reading what a pointer points at, and one component of it.

use qc_diag::{Code, Span};
use qc_progs::Op;
use qc_syntax::c_scalar::CScalar;

use super::word_type;
use crate::VECTOR_WORDS;
use crate::check::constant::Constant;
use crate::check::etype::Etype;
use crate::check::expr::{Checked, Checker, Fatal};
use crate::check::member::WORD_ALIGNMENT;
use crate::check::{PointerRef, Reference, Sym, Value};
use crate::ty::{SimpleType, Type};

impl Checker<'_> {
    /// FTEF-31.3: `QCC_LoadFromPointer`: the index made an integer, then the load of the
    /// pointee's type; a struct or union word by word (FTEF-6.14).
    pub(super) fn load_from_pointer(
        &mut self,
        value: Value,
        index: Option<&Value>,
        span: Span,
    ) -> Checked {
        // FTEF-6.15, FTEF-27.10: a bitfield and an 8- or 16-bit integer by `OP_LOADP_I8`,
        // `OP_LOADP_U8` and the 16-bit loads, the index 0 when there is none.
        let narrow = match value.bitfield {
            Some(bitfield) => Some((bitfield.bits, bitfield.signed)),
            None => match value.ty.fteqcc_scalar() {
                Some(CScalar::Int8) => Some((8, true)),
                Some(CScalar::Uint8) => Some((8, false)),
                Some(CScalar::Int16) => Some((16, true)),
                Some(CScalar::Uint16) => Some((16, false)),
                _ => None,
            },
        };
        if let Some(narrow) = narrow {
            let op = match narrow {
                (8, true) => Op::LoadpI8,
                (8, false) => Op::LoadpU8,
                (16, true) => Op::LoadpI16,
                (16, false) => Op::LoadpU16,
                _ => {
                    let message = "ptr-to-bitfld has unsupported bit depth".to_owned();
                    return self.fatal(Code::E0353, span, message);
                }
            };
            let pointer = Value::of(Type::Pointer(value.ty.clone().into()));
            let zero = Value::constant(Constant::uint(0));
            let loaded = self.emit(op, &pointer, index.unwrap_or(&zero), span)?;
            // The narrow loads give an `int` or a `uint` (`type_c`), a bitfield its own type.
            let ty = match (value.bitfield, narrow.1) {
                (Some(_), _) => word_type(&value.ty),
                (None, true) => Type::Named("__int32".into()),
                (None, false) => Type::Named("__uint32".into()),
            };
            return Ok(Value {
                ty,
                bitfield: None,
                ..loaded
            });
        }
        let Some(etype) = self.etype_of(&value.ty) else {
            return Ok(value);
        };
        if matches!(etype, Etype::Struct | Etype::Union) {
            // FTEF-6.14: read word by word into a block.
            self.load_words_from_pointer(&value.ty, index, span)?;
            return Ok(Value {
                reference: Reference::Global,
                sym: Sym::Temp,
                ..value
            });
        }
        let op = match etype {
            Etype::Int64 | Etype::Uint64 => Op::LoadpI64,
            Etype::Float => Op::LoadpF,
            Etype::String => Op::LoadpS,
            Etype::Vector => Op::LoadpV,
            Etype::Entity => Op::LoadpEnt,
            Etype::Field => Op::LoadpFld,
            Etype::Function => Op::LoadpFnc,
            Etype::Integer | Etype::Uint => Op::LoadpI,
            Etype::Pointer if self.env.target_at(span.start).valid(Op::LoadpP) => Op::LoadpP,
            Etype::Pointer => Op::LoadpI,
            Etype::Void | Etype::Variant => {
                let message = "ptr-to-variants must be cast to a different type before being read";
                return self.fatal(Code::E0336, span, message.to_owned());
            }
            // A double is loaded word by word with no check of the target.
            Etype::Struct | Etype::Union | Etype::Double | Etype::Enum | Etype::Boolean => {
                return Ok(Value {
                    reference: Reference::Global,
                    sym: Sym::Temp,
                    ..value
                });
            }
        };
        // `QCC_PR_StatementFlags(&pr_opcodes[op], source, idx, NULL, ...)`: the pointer and the
        // integer index, none when there is no index.
        let pointer = Value::of(Type::Pointer(value.ty.clone().into()));
        let at = index.cloned().unwrap_or_else(Value::unknown);
        let loaded = self.emit(op, &pointer, &at, span)?;
        Ok(Value {
            ty: value.ty,
            ..loaded
        })
    }

    /// FTEF-6.14: a struct or union of `ty` read through a pointer, `OP_LOADP_V` for each
    /// three words and `OP_LOADP_I` for each word after them (`QCC_PR_SimpleStatement`, whose
    /// opcode the target must have, a fatal error), each word's offset added to the index by
    /// `OP_ADD_I` when there is one.
    fn load_words_from_pointer(
        &mut self,
        ty: &Type,
        index: Option<&Value>,
        span: Span,
    ) -> Result<(), Fatal> {
        let Some(words) = self.env.layout(ty).map(|layout| layout.words) else {
            return Ok(());
        };
        let mut at: u32 = 0;
        while at < words {
            let vector = at.checked_add(2).is_some_and(|last| last < words);
            if let Some(index) = index {
                let offset = Value::constant(Constant::int(i32::try_from(at).unwrap_or(i32::MAX)));
                self.emit(Op::AddI, index, &offset, span)?;
            }
            let (op, step) = if vector {
                (Op::LoadpV, VECTOR_WORDS)
            } else {
                (Op::LoadpI, 1)
            };
            self.simple_statement(op, span)?;
            at = at.saturating_add(step);
        }
        Ok(())
    }

    /// FTEF-31.27: the vector `base` that is a call's value or a statement's result, at the
    /// constant index `constant`: that word of the return global or of the temporary; `None`
    /// for any other vector or index.
    pub(super) fn value_component(&self, base: &Value, constant: Option<i32>) -> Option<Value> {
        u32::try_from(constant?).ok()?;
        let value = base.reference == Reference::Global
            && !self.global
            && (base.returned || base.temp.is_some());
        value.then(|| Value {
            returned: base.returned,
            // No temporary of its own: a store of it is a statement of its own, never folded
            // into the one that made the vector, whose result is three words (DIFF-14.11).
            temp: None,
            readonly: base.readonly,
            // A message names it by the vector's type, as the vector is named.
            name: Some(base.label()),
            ..Value::of(Type::Simple(SimpleType::Float))
        })
    }

    /// FTEF-31.25: component `word` of the vector `base` reads through a pointer: the float at
    /// the vector's word plus `word`, through the same pointer.
    pub(in crate::check) fn pointer_component(
        &mut self,
        base: Value,
        word: u32,
        span: Span,
    ) -> Checked {
        let Reference::Pointer(pointer) = &base.reference else {
            return Ok(base);
        };
        let component = Some((word, WORD_ALIGNMENT));
        let index = self.member_index(pointer.index.as_ref(), component, WORD_ALIGNMENT, span)?;
        Ok(Value {
            readonly: base.readonly,
            reference: Reference::Pointer(Box::new(PointerRef {
                base: pointer.base.clone(),
                index: Some(index),
                pointer: pointer.pointer.clone(),
            })),
            name: base.name,
            ..Value::of(Type::Simple(SimpleType::Float))
        })
    }
}

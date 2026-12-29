// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_StatementFlags, QCC_MakeIntConst, QCC_StoreToPointer, QCC_PR_Statement_SmallStore

//! Pointer arithmetic, loads and stores through a pointer, as FTEQCC emulates them when the
//! target lacks their opcodes (FTEF-27.10, FTEF-6.18): an offset scaled by the size of what the
//! pointer points at, and a load or store of fewer than 32 bits made on the word that holds it.

use qc_diag::{Code, Span};
use qc_preproc::FteFlag;
use qc_progs::Op;
use qc_syntax::c_scalar::CScalar;

use crate::check::constant::Constant;
use crate::check::emulate::conversion_opcodes;
use crate::check::etype::Etype;
use crate::check::expr::{Checker, Fatal};
use crate::check::member::WORD_ALIGNMENT;
use crate::check::{Constness, Value, ValueUse};
use crate::ty::{SimpleType, Type};

/// `VMWORDSIZE`: the bytes of a word, by which `OP_ADD_PIW` scales its offset.
pub(super) const WORD_BYTES: i32 = 4;

/// What a pointer points at, as FTEQCC's pointer arithmetic sizes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pointee {
    /// `void`, counted in bytes.
    Void,
    /// A type narrower than a word (`aux_type->bits`): `__int8`, `__int16` and their unsigned
    /// kinds.
    Bits(i32),
    /// A type of whole words (`aux_type->size`); `None` for a type whose size the semantic
    /// model does not follow.
    Words(Option<i32>),
}

/// What an index of a type not word-aligned counts, which a store through a pointer scales
/// to bytes (FTEF-6.55).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum IndexUnits {
    /// The units of the type's alignment, as an index through a pointer counts (FTEF-6.53).
    Aligned,
    /// Words, as an index into a definition's array counts (FTEF-6.54).
    Words,
}

/// A narrow load: how many of a word's bytes it reads, and whether it extends the sign.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Narrow {
    /// 8 or 16.
    bits: i32,
    /// `OP_LOADP_I8` and `OP_LOADP_I16`.
    signed: bool,
}

impl Checker<'_> {
    /// `OP_ADD_PF`, `OP_ADD_FP`, `OP_ADD_PI`, `OP_ADD_IP`, `OP_ADD_PU`, `OP_ADD_UP`, `OP_SUB_PF`,
    /// `OP_SUB_PI` and `OP_SUB_PU`: the offset made an integer, scaled by what the pointer
    /// points at and added to it, as bytes for `void` and the narrow types, else by
    /// `OP_ADD_PIW`; a subtraction scales by the size negated, which `QCC_MakeIntConst` warns is
    /// truncated (FTEF-27.10).
    pub(super) fn pointer_offset(
        &mut self,
        op: Op,
        lhs: &Value,
        rhs: &Value,
        span: Span,
    ) -> Result<Value, Fatal> {
        let pointer_first = matches!(
            op,
            Op::AddPf | Op::AddPi | Op::AddPu | Op::SubPf | Op::SubPi | Op::SubPu
        );
        let (pointer, offset) = if pointer_first {
            (lhs, rhs)
        } else {
            (rhs, lhs)
        };
        let mut offset = offset.clone();
        if matches!(op, Op::AddPf | Op::AddFp | Op::SubPf) {
            for &conv in conversion_opcodes(Etype::Float, Etype::Integer) {
                offset = self.emit(conv, &offset, &Value::unknown(), span)?;
            }
        }
        let subtract = matches!(op, Op::SubPf | Op::SubPi | Op::SubPu);
        let bytewise = if subtract { Op::SubI } else { Op::AddI };
        let value = match self.pointee(&pointer.ty) {
            Pointee::Void => {
                self.undefined_word_size(span, "void* maths was disabled.");
                self.emit(bytewise, pointer, &offset, span)?
            }
            Pointee::Bits(bits) => {
                self.undefined_word_size(span, "pointer* maths was disabled on this type.");
                if bits != 8 {
                    offset = self.emit(Op::MulI, &offset, &bytes(bits), span)?;
                }
                self.emit(bytewise, pointer, &offset, span)?
            }
            Pointee::Words(words) => {
                let size = if subtract {
                    self.negated_size(words, span)
                } else {
                    words.map_or_else(opaque_int, int)
                };
                offset = self.emit(Op::MulI, &offset, &size, span)?;
                self.emit(Op::AddPiw, pointer, &offset, span)?
            }
        };
        Ok(Value {
            ty: pointer.ty.clone(),
            ..value
        })
    }

    /// `OP_SUB_PP`: two pointers of different types are "incompatible pointer types", a fatal
    /// error; else their difference in bytes, divided by the size of what they point at
    /// (FTEF-27.10).
    pub(super) fn pointer_difference(
        &mut self,
        lhs: &Value,
        rhs: &Value,
        span: Span,
    ) -> Result<Value, Fatal> {
        if !lhs.ty.fteqcc_same(&rhs.ty) {
            let message = "incompatible pointer types".to_owned();
            return self.fatal(Code::E0327, span, message);
        }
        let difference = self.emit(Op::SubI, lhs, rhs, span)?;
        let divisor = match self.pointee(&lhs.ty) {
            Pointee::Void => {
                self.undefined_word_size(span, "void* maths was disabled.");
                return Ok(difference);
            }
            Pointee::Bits(bits) => {
                self.undefined_word_size(span, "pointer sizes were marked as undefined.");
                bytes(bits)
            }
            Pointee::Words(words) => {
                let size = words.map_or_else(opaque_int, int);
                self.emit(Op::AddPiw, &int(0), &size, span)?
            }
        };
        self.emit(Op::DivI, &difference, &divisor, span)
    }

    /// FTEF-29.5: a postfix's step of a pointer: for a narrow type (`aux_type->bits`) the step
    /// in bytes added by `OP_ADD_I`, first, for a value read (`QCC_RefToDef`), under
    /// `undefwordsize` the fatal error "not allowed to make assumptions about pointer sizes.
    /// sorry."; else the step in words, `inc *= ref->cast->aux_type->size` (a word for `void`), added by
    /// `OP_ADD_PIW`. The value keeps the pointer's type.
    pub(super) fn pointer_step(
        &mut self,
        pointer: &Value,
        step: i8,
        value_use: ValueUse,
        span: Span,
    ) -> Result<Value, Fatal> {
        let typed = |value: Value| Value {
            ty: pointer.ty.clone(),
            ..value
        };
        let bytes = match self.pointee(&pointer.ty) {
            Pointee::Bits(bits) => bits.wrapping_div(8),
            // `type_size[ev_void]`, a word.
            Pointee::Void => {
                let step = int(i32::from(step));
                return self.emit(Op::AddPiw, pointer, &step, span).map(typed);
            }
            Pointee::Words(words) => {
                let step =
                    words.map_or_else(opaque_int, |w| int(i32::from(step).saturating_mul(w)));
                return self.emit(Op::AddPiw, pointer, &step, span).map(typed);
            }
        };
        if value_use == ValueUse::Read && self.env.flags_at(span.start).has(FteFlag::Undefwordsize)
        {
            let message = "not allowed to make assumptions about pointer sizes. sorry.";
            return self.fatal(Code::E0322, span, message.to_owned());
        }
        let step = int(i32::from(step).saturating_mul(bytes));
        self.emit(Op::AddI, pointer, &step, span).map(typed)
    }

    /// `OP_ADD_PIW`: the offset in words made bytes, `VMWORDSIZE *` it, and added
    /// (FTEF-27.10).
    pub(super) fn word_offset(
        &mut self,
        lhs: &Value,
        rhs: &Value,
        span: Span,
    ) -> Result<Value, Fatal> {
        let message = "Making assumptions about pointer sizes was blocked.";
        self.undefined_word_size(span, message);
        let offset = self.emit(Op::MulI, &int(WORD_BYTES), rhs, span)?;
        let value = self.emit(Op::AddI, lhs, &offset, span)?;
        Ok(Value {
            ty: lhs.ty.clone(),
            ..value
        })
    }

    /// `OP_LOADP_U8`, `OP_LOADP_I8`, `OP_LOADP_U16` and `OP_LOADP_I16`: the word that holds the
    /// value read with `OP_LOADP_I`, shifted up to drop the bytes above it and down to drop
    /// those below, extending the sign for a signed load; a signed byte is an unsigned one
    /// sign-extended when the target has `OP_LOADP_U8` (FTEF-27.10).
    pub(super) fn narrow_load(
        &mut self,
        op: Op,
        lhs: &Value,
        rhs: &Value,
        span: Span,
    ) -> Result<Value, Fatal> {
        let narrow = match op {
            Op::LoadpU8 => Narrow {
                bits: 8,
                signed: false,
            },
            Op::LoadpI8 => Narrow {
                bits: 8,
                signed: true,
            },
            Op::LoadpU16 => Narrow {
                bits: 16,
                signed: false,
            },
            _ => Narrow {
                bits: 16,
                signed: true,
            },
        };
        let target = self.env.target_at(span.start);
        if op == Op::LoadpI8 && target.valid(Op::LoadpU8) {
            let value = self.emit(Op::LoadpU8, lhs, rhs, span)?;
            return self.emit(Op::BitextendI, &value, &uint(8), span);
        }
        let (mask, words) = if narrow.bits == 8 { (3, 2) } else { (1, 1) };
        let (up, down) = if narrow.signed {
            (Op::LshiftI, Op::RshiftI)
        } else {
            (Op::LshiftU, Op::RshiftU)
        };
        let within = self.emit(Op::BitandI, rhs, &uint(mask), span)?;
        let index = self.emit(Op::RshiftI, rhs, &uint(words), span)?;
        let word = self.emit(Op::LoadpI, lhs, &index, span)?;
        let bit = self.emit(Op::MulI, &uint(narrow.bits), &within, span)?;
        let unused = 32_i32.saturating_sub(narrow.bits);
        let shift = self.emit(Op::SubI, &uint(unused), &bit, span)?;
        let high = self.emit(up, &word, &shift, span)?;
        self.emit(down, &high, &int(unused), span)
    }

    /// `OP_LOADP_F` and the other word loads through a pointer: a call of the program's
    /// `memgetval` with the offset made a float, else "memgetval function not defined: cannot
    /// emulate OP_LOADP_*" and the opcode refused (FTEF-27.10).
    pub(super) fn word_load(
        &mut self,
        op: Op,
        rhs: &Value,
        span: Span,
        result: Value,
    ) -> Result<Value, Fatal> {
        if !self.env.defines("memgetval") {
            let message = "memgetval function not defined: cannot emulate OP_LOADP_*";
            self.env.report(Code::W0235, span, message.to_owned());
            self.refuse_emitted(op, span);
            return Ok(result);
        }
        self.emit(Op::ConvItof, rhs, &Value::unknown(), span)?;
        Ok(result)
    }

    /// What the pointer type `ty` points at.
    pub(super) fn pointee(&self, ty: &Type) -> Pointee {
        let Type::Pointer(inner) = ty else {
            return Pointee::Words(Some(1));
        };
        if **inner == Type::Simple(SimpleType::Void) {
            return Pointee::Void;
        }
        match inner.fteqcc_scalar() {
            Some(CScalar::Int8 | CScalar::Uint8) => return Pointee::Bits(8),
            Some(CScalar::Int16 | CScalar::Uint16) => return Pointee::Bits(16),
            _ => {}
        }
        // `aux_type->size`, which the type's layout holds for every type the model follows.
        Pointee::Words(
            self.env
                .layout(inner)
                .and_then(|layout| i32::try_from(layout.words).ok()),
        )
    }

    /// `QCC_MakeIntConst(-var_c.cast->aux_type->size)`: the size is unsigned, so its negation is
    /// `2^32 - size`, which "will be truncated" to `-size`.
    pub(super) fn negated_size(&mut self, words: Option<i32>, span: Span) -> Value {
        let Some(words) = words else {
            return opaque_int();
        };
        let negated = words.wrapping_neg();
        let unsigned = 1_u64 << 32_u32;
        let promoted = unsigned.saturating_sub(u64::from(words.unsigned_abs()));
        let message = format!("Constant int operand {promoted} will be truncated to {negated}");
        self.env.report(Code::W0234, span, message);
        int(negated)
    }

    /// The type a store through a pointer stores, `lhs`'s, or `source`'s where `lhs` is a
    /// variant (`if (type->type == ev_variant) type = source.cast;`).
    pub(super) fn stored_type<'v>(&self, lhs: &'v Value, source: &'v Value) -> &'v Type {
        if self.env.shape(&lhs.ty).map(|s| s.etype) == Some(Etype::Variant) {
            &source.ty
        } else {
            &lhs.ty
        }
    }

    /// FTEF-6.18: whether a store of `ty` through a pointer is written word by word,
    /// `QCC_StoreToPointer`'s `default: case ev_struct: case ev_union:`, which takes every type
    /// that is not a word type: a struct, a union, a strict enum, a boolean, void and a variant.
    pub(super) fn stored_by_words(&self, ty: &Type) -> bool {
        matches!(
            self.env.shape(ty).map(|s| s.etype),
            Some(
                Etype::Struct
                    | Etype::Union
                    | Etype::Enum
                    | Etype::Boolean
                    | Etype::Void
                    | Etype::Variant
            )
        )
    }

    /// The bits a store of `source` through a pointer to `lhs` writes when it is narrower
    /// than a word, a bitfield's or a narrow integer's (`QCC_StoreToPointer`'s `ev_bitfld`).
    pub(super) fn small_bits(&self, lhs: &Value, source: &Value) -> Option<u32> {
        let ty = self.stored_type(lhs, source);
        lhs.bitfield.map(|bitfield| bitfield.bits).or_else(|| {
            match self.pointee(&Type::Pointer(ty.clone().into())) {
                Pointee::Bits(bits) => u32::try_from(bits).ok(),
                Pointee::Void | Pointee::Words(_) => None,
            }
        })
    }

    /// FTEF-6.18: a store of `source` to what a pointer points at, a `ty`, at `index`
    /// (`QCC_StoreToPointer`). A narrow type or a bitfield is stored by `OP_STOREP_I8` or
    /// `OP_STOREP_I16` ([`Self::small_store`]), any other width the fatal error `E0353`
    /// "ptr-to-bitfld has unsupported bit depth". With an index on a target whose stores take no
    /// offset, the index is added to the pointer by `OP_ADD_PIW`. A struct or union is stored
    /// word by word, a word type by its `OP_STOREP_*` (`OP_STOREP_I` or else `OP_STOREP_FLD` for
    /// an integer; `OP_STOREP_I64` or else two `OP_STOREP_FLD` for a 64-bit value; `OP_STOREP_P`,
    /// `OP_STOREP_I` or else `OP_STOREP_FLD` for a pointer), each a `QCC_PR_SimpleStatement`.
    pub(super) fn store_to_pointer(
        &mut self,
        lhs: &Value,
        (index, units): (Option<&Value>, IndexUnits),
        source: &Value,
        span: Span,
    ) -> Result<(), Fatal> {
        let ty = self.stored_type(lhs, source);
        if let Some(bits) = self.small_bits(lhs, source) {
            let op = match bits {
                8 => Op::StorepI8,
                16 => Op::StorepI16,
                _ => {
                    let message = "ptr-to-bitfld has unsupported bit depth".to_owned();
                    return self.fatal(Code::E0353, span, message).map(drop);
                }
            };
            return self.small_store(op, source, index, span);
        }
        let target = self.env.target_at(span.start);
        let pointer = Value::of(Type::Pointer(ty.clone().into()));
        let offset = target.stores_at_offset();
        let mut index = index.cloned();
        let structured = self.stored_by_words(ty);
        // FTEF-6.45: the pointer moved to the index, `dest = QCC_PR_StatementFlags(
        // &pr_opcodes[OP_ADD_PIW], dest, idx, ...)`, is what the store goes through; a
        // store word by word moves it for each piece itself (FTEF-6.50).
        if let Some(at) = index.take_if(|_| !offset && !structured) {
            self.moved_pointer(&pointer, &at, span)?;
        }
        let Some(etype) = self.env.shape(ty).map(|s| s.etype) else {
            return Ok(());
        };
        let op = match etype {
            Etype::Float => Op::StorepF,
            Etype::Vector => Op::StorepV,
            Etype::Entity => Op::StorepEnt,
            Etype::String => Op::StorepS,
            Etype::Function => Op::StorepFnc,
            Etype::Field => Op::StorepFld,
            Etype::Integer | Etype::Uint if target.valid(Op::StorepI) => Op::StorepI,
            Etype::Integer | Etype::Uint => Op::StorepFld,
            Etype::Double | Etype::Int64 | Etype::Uint64 if target.valid(Op::StorepI64) => {
                Op::StorepI64
            }
            Etype::Double | Etype::Int64 | Etype::Uint64 => {
                // FTEF-6.45: each word by `OP_STOREP_FLD`, the second at the index plus one,
                // or through the pointer moved on a word.
                self.simple_statement(Op::StorepFld, span)?;
                self.store_statement(source);
                if offset {
                    if let Some(at) = &index {
                        self.emit(Op::AddI, at, &int(1), span)?;
                    }
                } else {
                    self.moved_pointer(&pointer, &int(1), span)?;
                }
                self.simple_statement(Op::StorepFld, span)?;
                self.store_statement(source);
                return Ok(());
            }
            Etype::Pointer if target.valid(Op::StorepP) => Op::StorepP,
            Etype::Pointer if target.valid(Op::StorepI) => Op::StorepI,
            Etype::Pointer => Op::StorepFld,
            Etype::Void
            | Etype::Variant
            | Etype::Struct
            | Etype::Union
            | Etype::Enum
            | Etype::Boolean => {
                let ty = ty.clone();
                return self.store_words_to_pointer(
                    source,
                    &pointer,
                    (index.as_ref(), units),
                    &ty,
                    span,
                );
            }
        };
        self.simple_statement(op, span)?;
        self.store_statement(source);
        Ok(())
    }

    /// FTEF-6.45: `OP_ADD_PIW` of `pointer` and `words`, which no words fold away.
    fn moved_pointer(&mut self, pointer: &Value, words: &Value, span: Span) -> Result<(), Fatal> {
        if words.known().is_some_and(|c| c.i() == 0) {
            return Ok(());
        }
        self.emit(Op::AddPiw, pointer, words, span).map(drop)
    }

    /// A store through a pointer of `value`, a statement that makes no temporary a store folds
    /// into and reads a call's value out of the return global.
    pub(super) fn store_statement(&mut self, value: &Value) {
        if self.global {
            return;
        }
        self.wrote();
        self.emission.last_temp = None;
        if value.returned {
            self.emission.live_return = false;
        }
    }

    /// FTEF-6.18: `QCC_StoreToPointer`'s `case ev_struct: case ev_union:` and its `default`:
    /// `source`, a `ty`, stored word by word through the pointer `through`, whose value of this
    /// layer is `pointer`, at `index`. Each store is checked and written in turn. FTEF-6.55: a
    /// type not word-aligned first has its index, of its alignment's units, scaled to bytes and
    /// added to the pointer, which is stored through at no index.
    ///
    /// On a target whose stores take an offset, [`qc_progs::OpcodeTarget::offset_store_pieces`], each at its
    /// word's index: the word itself with no `index`, else `OP_ADD_I` of `index` and the word,
    /// which the first word folds away; an `OP_ADD_I` the target lacks is emulated for its
    /// diagnostics. A struct that is not whole words is checked as those steps and written,
    /// FTEF-6.55, as its whole words and then one small store of the 16 or 8 bits left; any
    /// other bits left are the fatal error "Underwrote".
    ///
    /// FTEF-6.50: on a target whose stores take none, the index is added to the pointer by
    /// `OP_ADD_PIW` first, then each of [`qc_progs::OpcodeTarget::moved_store_pieces`] is stored through the
    /// pointer moved to its word, a struct that is not whole words too (FTEF-6.55); an
    /// `OP_ADD_PIW` the target lacks is emulated for its diagnostics, and the body not
    /// followed.
    ///
    /// The body does not follow a store from a value whose words it cannot name, through a
    /// pointer or at an index it cannot name, or of a type of no layout.
    fn store_words_to_pointer(
        &mut self,
        source: &Value,
        pointer: &Value,
        (index, units): (Option<&Value>, IndexUnits),
        ty: &Type,
        span: Span,
    ) -> Result<(), Fatal> {
        let target = self.env.target_at(span.start);
        let word = |at: u32| int(i32::try_from(at).unwrap_or(i32::MAX));
        // FTEF-6.55: a type not word-aligned is stored through the pointer moved to its index.
        let align = self.align_of(ty);
        let moved = match index.filter(|_| align != WORD_ALIGNMENT) {
            Some(index) => Some(self.moved_to_units(pointer, (index, units), align, span)?),
            None => None,
        };
        let (pointer, index) = match &moved {
            Some(moved) => (moved, None),
            None => (pointer, index),
        };
        let layout = self.env.layout(ty);
        let words = layout.map_or(1, |layout| layout.words);
        if target.stores_at_offset() {
            // FTEF-6.55: its bits walked, the whole words of them, then 16 or 8 bits left by
            // one small store; any other bits left are the fatal error "Underwrote".
            // A layout has bits of its own exactly when it is not word-aligned.
            let bits = layout.map_or(0, |l| l.bits);
            let whole = layout.is_some_and(|l| l.bits == 0);
            let full = if whole {
                words
            } else {
                bits.checked_div(WORD_ALIGNMENT).unwrap_or(0)
            };
            let rest = if whole {
                0
            } else {
                bits.checked_rem(WORD_ALIGNMENT).unwrap_or(0)
            };
            for (offset, op) in target.offset_store_pieces(full) {
                // An `OP_ADD_I` the target lacks is emulated after the store it indexes, so
                // FTEF-27.24 does not take the index's scaling for the word's offset.
                if let Some(index) = index.filter(|_| !target.valid(Op::AddI)) {
                    self.wrote();
                    self.emit(Op::AddI, index, &word(offset), span)?;
                }
                self.simple_statement(op, span)?;
            }
            let small = [Op::StorepI16, Op::StorepI8]
                .into_iter()
                .find(|&op| u32::try_from(SmallStore::of(op).bits) == Ok(rest));
            match small {
                // QCD-4.86: bits left that no small store takes, `if (i != bits)`.
                None if rest != 0 => {
                    return self
                        .fatal(Code::E0382, span, "Underwrote".to_owned())
                        .map(|_| ());
                }
                None => {}
                Some(op) if index.is_none() => self.small_word_store(op, pointer, full, span)?,
                // The bits left at an index are not modelled.
                Some(_) => {}
            }
        } else {
            let emulated = !target.valid(Op::AddPiw);
            if let Some(index) = index.filter(|_| emulated) {
                self.emit(Op::AddPiw, pointer, index, span)?;
            }
            for (offset, op) in target.moved_store_pieces(words) {
                if emulated {
                    self.emit(Op::AddPiw, pointer, &word(offset), span)?;
                }
                self.simple_statement(op, span)?;
            }
        }
        self.store_statement(source);
        Ok(())
    }

    /// FTEF-6.55: the 8 or 16 bits a struct has past its whole words, stored by `op` through
    /// `pointer` at the word `word`: `op` itself where the target has it; else at the word
    /// itself, the word read by `OP_LOADP_I`, the bits masked and shifted by nothing, the word's
    /// bits cleared, the two joined by `OP_BITOR_I` and the word stored by `OP_STOREP_I`, or
    /// `OP_STOREP_F` where the target lacks it, each step checked as it is emitted.
    fn small_word_store(
        &mut self,
        op: Op,
        pointer: &Value,
        word: u32,
        span: Span,
    ) -> Result<(), Fatal> {
        let target = self.env.target_at(span.start);
        if target.valid(op) {
            return self.simple_statement(op, span);
        }
        let mask = SmallStore::of(op).mask();
        let at = uint(i32::try_from(word).unwrap_or(i32::MAX));
        let read = self.emit(Op::LoadpI, pointer, &at, span)?;
        let bits = Value::of(Type::Named("__int32".into()));
        let masked = self.emit(Op::BitandI, &bits, &uint(mask), span)?;
        let shifted = self.emit(Op::LshiftI, &masked, &uint(0), span)?;
        let cleared = self.emit(Op::BitandI, &read, &uint(!mask), span)?;
        self.emit(Op::BitorI, &cleared, &shifted, span)?;
        let store = if target.valid(Op::StorepI) {
            Op::StorepI
        } else {
            Op::StorepF
        };
        self.simple_statement(store, span)
    }

    /// FTEF-6.55: the pointer `pointer` moved to `index`, an index of
    /// `units`, which the stores' word indexes are not: the index scaled, `OP_MUL_I` by
    /// `32/align` of `align`, the stored type's alignment, for the units of the alignment
    /// (FTEF-6.53), or by a word's bytes for words (FTEF-6.54), and added to the pointer by
    /// `OP_ADD_I` (`if (type->align != 32)` of `QCC_StoreToPointer`).
    fn moved_to_units(
        &mut self,
        pointer: &Value,
        (index, units): (&Value, IndexUnits),
        align: u32,
        span: Span,
    ) -> Result<Value, Fatal> {
        let per_word = match units {
            IndexUnits::Aligned => WORD_ALIGNMENT
                .checked_div(align)
                .and_then(|per| i32::try_from(per).ok())
                .unwrap_or(1),
            IndexUnits::Words => WORD_BYTES,
        };
        let per_word = int(per_word);
        let bytes = self.emit(Op::MulI, index, &per_word, span)?;
        let base = Value::of(pointer.ty.clone());
        self.emit(Op::AddI, &base, &bytes, span)
    }

    /// FTEF-6.18: `QCC_PR_Statement_SmallStore`, a store of 8 or 16 bits through a pointer:
    /// `op` itself when the target has it; else, for `OP_STOREP_C` the value made a `uint`
    /// first, the index (0 when there is none) split into the word, `>>` 2 or 1, and the place
    /// in it, `& 3` or `& 1`; the word read by `OP_LOADP_I`, the value masked and shifted to its
    /// place, the word's bits there cleared and the two or-ed, and the word stored by
    /// `OP_STOREP_I`, or `OP_STOREP_F` when the target lacks it (FTEF-6.44).
    pub(super) fn small_store(
        &mut self,
        op: Op,
        value: &Value,
        index: Option<&Value>,
        span: Span,
    ) -> Result<(), Fatal> {
        let target = self.env.target_at(span.start);
        if target.valid(op) {
            self.store_statement(value);
            return Ok(());
        }
        let SmallStore { bits, shift, place } = SmallStore::of(op);
        let value = if op == Op::StorepC {
            self.converted(value, Etype::Uint, span)?
        } else {
            value.clone()
        };
        let zero = uint(0);
        let index = index.unwrap_or(&zero);
        let place = self.emit(Op::BitandI, index, &uint(place), span)?;
        let word_index = self.emit(Op::RshiftI, index, &uint(shift), span)?;
        let pointer = Value::of(Type::Pointer(Type::Named("__int32".into()).into()));
        let word = self.emit(Op::LoadpI, &pointer, &word_index, span)?;
        let bit = self.emit(Op::MulI, &place, &uint(bits), span)?;
        let mask = uint(SmallStore::of(op).mask());
        let shifted = self.emit(Op::BitandI, &value, &mask, span)?;
        let shifted = self.emit(Op::LshiftI, &shifted, &bit, span)?;
        let mask = self.emit(Op::LshiftI, &mask, &bit, span)?;
        let mask = self.emit(Op::BitnotI, &mask, &Value::unknown(), span)?;
        let word = self.emit(Op::BitandI, &word, &mask, span)?;
        let joined = self.emit(Op::BitorI, &word, &shifted, span)?;
        let store = if target.valid(Op::StorepI) {
            Op::StorepI
        } else {
            Op::StorepF
        };
        self.simple_statement(store, span)?;
        self.store_statement(&joined);
        Ok(())
    }

    /// Under `undefwordsize`, the error that pointer arithmetic assumes a size it may not.
    fn undefined_word_size(&mut self, span: Span, message: &str) {
        if self.env.flags_at(span.start).has(FteFlag::Undefwordsize) {
            self.env.report(Code::E0326, span, message.to_owned());
        }
    }
}

/// The bits of a byte.
const BYTE_BITS: i32 = 8;
/// The bits of a 16-bit integer.
const SHORT_BITS: i32 = 16;

/// How `QCC_PR_Statement_SmallStore` emulates a store of 8 or 16 bits (FTEF-6.18), which the
/// check of its opcodes and the body's statements both read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SmallStore {
    /// The bits stored.
    bits: i32,
    /// The shift that makes an index of them an index of words, `idxshift`.
    shift: i32,
    /// The mask that leaves an index's place in its word, `(32/bits)-1`.
    place: i32,
}

impl SmallStore {
    /// That of `op`: `OP_STOREP_I16`'s, or else a byte's.
    pub(super) fn of(op: Op) -> Self {
        /// A word's bits, which the bits stored divide.
        const WORD_BITS: i32 = 32;
        let bits = if op == Op::StorepI16 {
            SHORT_BITS
        } else {
            BYTE_BITS
        };
        // The values of a word: two 16-bit ones, four bytes.
        let in_word = WORD_BITS.checked_div(bits).unwrap_or(1);
        Self {
            bits,
            shift: i32::try_from(in_word.trailing_zeros()).unwrap_or(0),
            place: in_word.saturating_sub(1),
        }
    }

    /// The bits of a value it stores, `(1u<<bits)-1`.
    pub(super) fn mask(self) -> i32 {
        1_i32
            .checked_shl(self.bits.unsigned_abs())
            .map_or(i32::MAX, |high| high.saturating_sub(1))
    }
}

/// `QCC_MakeIntConst(value)`.
pub(super) fn int(value: i32) -> Value {
    Value::constant(Constant::int(value))
}

/// `QCC_MakeUIntConst(value)`.
fn uint(value: i32) -> Value {
    Value::constant(Constant::uint(value.unsigned_abs()))
}

/// The bytes of a type `bits` wide, `QCC_MakeIntConst(bits / 8)`.
fn bytes(bits: i32) -> Value {
    int(bits.checked_div(8).unwrap_or(0))
}

/// An integer constant whose value the model does not know.
pub(super) fn opaque_int() -> Value {
    Value {
        constness: Constness::Opaque,
        ..int(0)
    }
}

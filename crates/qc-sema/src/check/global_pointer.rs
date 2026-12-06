// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_DP_GlobalAddress, QCC_StoreToGPointer, QCC_StoreToArray, QCC_LoadFromArray

//! DarkPlaces' element access by a global's number (FTEF-31.44 to FTEF-31.46). On a target with
//! `OP_GSTOREP_*` and `OP_GLOAD_*` and neither `OP_GLOBALADDRESS` nor `OP_LOADA_*`, an element
//! at an index that is no constant is stored through, and read from, the number of the array's
//! first global with the index added to it, the global the opcodes take.

use qc_diag::{Code, Span};
use qc_progs::Op;

use crate::VECTOR_WORDS;
use crate::check::etype::Etype;
use crate::check::expr::{Checker, Fatal};
use crate::check::pointer::int;
use crate::check::reference::ArrayRead;
use crate::check::{Constness, Sym, Value};
use crate::ir;
use crate::ty::Type;

impl Checker<'_> {
    /// FTEF-31.44: `QCC_DP_GlobalAddress`: the number of the global `element` is at, an
    /// integer immediate of the array's first global (`QCC_MakeGAddress(type_integer,
    /// base.sym, 0, 0)`), the element's word in the definition added by `OP_ADD_I` when it is
    /// not the first, then `index` added by `OP_ADD_I`. `None`, not followed, for an element
    /// of no definition.
    fn global_number(
        &mut self,
        element: &Value,
        index: &Value,
        span: Span,
    ) -> Result<Option<Value>, Fatal> {
        let Sym::Def(def, _, word) = element.sym else {
            self.followed = false;
            return Ok(None);
        };
        let number = Value {
            constness: Constness::Opaque,
            sym: Sym::GlobalNumber(def),
            ..Value::of(Type::Named("__int32".into()))
        };
        let number = if word == 0 {
            number
        } else {
            let word = int(i32::try_from(word).unwrap_or(i32::MAX));
            self.emit(Op::AddI, &number, &word, span)?
        };
        // The number is a constant whose value is laid out later; with the index added it is a
        // temporary as any other, whose value nothing reads as a constant's.
        let number = self.emit(Op::AddI, &number, index, span)?;
        Ok(Some(Value {
            constness: Constness::Variable,
            ..number
        }))
    }

    /// FTEF-31.45: the store of `source` to the element `lhs` at `index`, an integer
    /// (`QCC_StoreToArray`'s `OP_GSTOREP_F` branch): the global's number
    /// ([`Self::global_number`]), taken before the type is looked at, then
    /// `QCC_StoreToGPointer`: a word type by its `OP_GSTOREP_*`, a struct, a union or a 64-bit
    /// value by `OP_GSTOREP_V` for each three words and `OP_GSTOREP_F` for each word left, each
    /// piece's global the number plus its word by `OP_ADD_I`. Any other type is the fatal error
    /// `E0380`.
    pub(super) fn store_to_global_number(
        &mut self,
        lhs: &Value,
        index: &Value,
        source: &Value,
        span: Span,
    ) -> Result<(), Fatal> {
        let Some(number) = self.global_number(lhs, index, span)? else {
            return Ok(());
        };
        let ty = self.stored_type(lhs, source).clone();
        // A type of no known shape is reported where it is named.
        let Some(etype) = self.etype_of(&ty) else {
            self.followed = false;
            return Ok(());
        };
        let op = match self.small_bits(lhs, source).is_none().then_some(etype) {
            Some(Etype::Float) => Some(Op::GstorepF),
            Some(Etype::Vector) => Some(Op::GstorepV),
            Some(Etype::Entity) => Some(Op::GstorepEnt),
            Some(Etype::String) => Some(Op::GstorepS),
            Some(Etype::Function) => Some(Op::GstorepFnc),
            Some(Etype::Field) => Some(Op::GstorepFld),
            Some(Etype::Integer | Etype::Uint | Etype::Pointer) => Some(Op::GstorepI),
            Some(Etype::Struct | Etype::Union | Etype::Double | Etype::Int64 | Etype::Uint64) => {
                None
            }
            Some(Etype::Void | Etype::Variant | Etype::Enum | Etype::Boolean) | None => {
                let message = "QCC_StoreToPointer doesn't know how to store to that type";
                return self.fatal(Code::E0380, span, message.to_owned()).map(drop);
            }
        };
        if let Some(op) = op {
            self.simple_statement(op, span)?;
            let operands = [self.name_of(source), self.name_of(&number)];
            self.store_statement(op, operands, None, source);
        } else {
            let words = self.env.layout(&ty).map_or(1, |layout| layout.words);
            // `newptr = QCC_PR_StatementFlags(&pr_opcodes[OP_ADD_I], dest,
            // QCC_MakeIntConst(i), NULL, STFL_PRESERVEA)`: the number is kept for each piece,
            // and its first piece's is the number itself, the addition of 0 folded away.
            let kept = Value {
                temp: None,
                ..number.clone()
            };
            let mut at: u32 = 0;
            while at < words {
                let (op, size) = if words.saturating_sub(at) >= VECTOR_WORDS {
                    (Op::GstorepV, VECTOR_WORDS)
                } else {
                    (Op::GstorepF, 1)
                };
                let piece = if at == 0 {
                    kept.clone()
                } else {
                    let word = int(i32::try_from(at).unwrap_or(i32::MAX));
                    self.emit(Op::AddI, &kept, &word, span)?
                };
                self.simple_statement(op, span)?;
                let operands = [self.piece_of(source, at), self.name_of(&piece)];
                self.store_statement(op, operands, None, source);
                if at != 0
                    && let Some(temp) = piece.temp
                {
                    self.env.temps().free(temp);
                }
                at = at.saturating_add(size);
            }
        }
        if let Some(temp) = number.temp {
            self.env.temps().free(temp);
        }
        Ok(())
    }

    /// FTEF-31.46: whether the target at `span` reads an element at an index that is no
    /// constant by DarkPlaces' `OP_GLOAD_*`, having them and no `OP_LOADA_*`.
    pub(super) fn reads_by_global_number(&self, span: Span) -> bool {
        let target = self.env.target_at(span.start);
        !target.valid(Op::LoadaF) && target.valid(Op::GloadF)
    }

    /// FTEF-31.46: the `OP_GLOAD_*` that reads `element`, by its type: `None` for one read word
    /// by word; for a type no opcode reads, a bitfield's own among them, the fatal error
    /// `E0381`.
    pub(super) fn global_load(&mut self, element: &Value, span: Span) -> Result<Option<Op>, Fatal> {
        let unable = |name: &str| format!("Unable to load type {name} with GLOAD... oops.");
        if element.bitfield.is_some() {
            return self
                .fatal(Code::E0381, span, unable("bitfield"))
                .map(|_| None);
        }
        // A type of no known shape is reported where it is named.
        let Some(etype) = self.etype_of(&element.ty) else {
            self.followed = false;
            return Ok(None);
        };
        Ok(match etype {
            Etype::String => Some(Op::GloadS),
            Etype::Float => Some(Op::GloadF),
            Etype::Vector => Some(Op::GloadV),
            Etype::Entity => Some(Op::GloadEnt),
            Etype::Field => Some(Op::GloadFld),
            Etype::Function => Some(Op::GloadFnc),
            Etype::Pointer | Etype::Integer => Some(Op::GloadI),
            Etype::Variant
            | Etype::Struct
            | Etype::Union
            | Etype::Int64
            | Etype::Uint64
            | Etype::Double => None,
            Etype::Void | Etype::Uint | Etype::Enum | Etype::Boolean => {
                let message = unable(etype.basic_name());
                return self.fatal(Code::E0381, span, message).map(|_| None);
            }
        })
    }

    /// FTEF-31.46: the read of the element `element` at `index`, an integer
    /// (`QCC_LoadFromArray`'s `accel == 3`): the global's number ([`Self::global_number`]),
    /// then a word type by its `OP_GLOAD_*`, the value it makes; a struct, a union, a variant
    /// or a 64-bit value into a block by `OP_GLOAD_V` for each three words and `OP_GLOAD_I` for
    /// each word left, the number moved on by `OP_ADD_I` after each, the last included
    /// ([`Self::global_load`]).
    pub(super) fn load_from_global_number(
        &mut self,
        element: &Value,
        index: &Value,
        span: Span,
    ) -> Result<ArrayRead, Fatal> {
        let Some(number) = self.global_number(element, index, span)? else {
            return Ok(ArrayRead::Indexed);
        };
        let op = self.global_load(element, span)?;
        if let Some(op) = op {
            let loaded = self.emit(op, &number, &Value::unknown(), span)?;
            return Ok(ArrayRead::Loaded(Box::new(loaded)));
        }
        let words = self
            .env
            .layout(&element.ty)
            .map_or(1, |layout| layout.words);
        let block = self.next_made();
        self.effects.push((block, ir::Effect::Block(words)));
        let mut at_global = self.name_of(&number);
        let mut at: u32 = 0;
        while at < words {
            let (op, size) = if words.saturating_sub(at) >= VECTOR_WORDS {
                (Op::GloadV, VECTOR_WORDS)
            } else {
                (Op::GloadI, 1)
            };
            self.generated.push(ir::BodyStatement {
                a: at_global,
                c: Some(ir::Name::MadeWord(block, at)),
                ..ir::BodyStatement::bare(op)
            });
            let step = ir::Name::Immediate(ir::Immediate {
                kind: ir::ImmediateKind::Integer,
                words: [size, 0, 0],
            });
            at_global = self
                .push_made(Op::AddI, at_global, Some(step))
                .map(ir::Name::Made);
            at = at.saturating_add(size);
        }
        if let Some(temp) = number.temp {
            self.env.temps().free(temp);
        }
        self.last_temp = None;
        Ok(ArrayRead::Block(block))
    }
}

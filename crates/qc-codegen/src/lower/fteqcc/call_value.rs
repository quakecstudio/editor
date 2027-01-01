// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_ClobberDef

//! What a call leaves in `RETURN`, and the store that copies it out.

use qc_progs::Op;
use qc_sema::{Etype, Opcode, Type};

use super::Fteqcc;

/// A call's value in `RETURN`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CallValue {
    store: Op,
    words: u32,
}

impl CallValue {
    /// One of a simple type.
    pub(super) const fn of(etype: Etype) -> Self {
        Self::with_words(etype, etype.words())
    }

    /// One of basic type `etype` in `words` words. `QCC_ClobberDef` copies a vector and a variant
    /// by `OP_STORE_V`, a 64-bit number by `OP_STORE_I64` and any other, a struct of any size
    /// too, by `OP_STORE_F` (FTE-18.5).
    const fn with_words(etype: Etype, words: u32) -> Self {
        let store = match etype {
            Etype::Vector | Etype::Variant => Op::StoreV,
            Etype::Int64 | Etype::Uint64 | Etype::Double => Op::StoreI64,
            _ => Op::StoreF,
        };
        Self { store, words }
    }

    /// The store that copies it: one word of a struct, a union or an accessor type, whatever
    /// its size (FTE-18.5).
    pub(super) const fn store(self) -> Op {
        self.store
    }

    /// Its words.
    pub(super) const fn words(self) -> u32 {
        self.words
    }

    /// Whether it has more words than its store copies.
    pub(super) fn exceeds_store(self) -> bool {
        Opcode::of(self.store).is_some_and(|store| {
            let [copied, _] = store.operand_etypes();
            self.words > copied.words()
        })
    }
}

impl Fteqcc<'_, '_> {
    /// What a call of a function that returns `ty` leaves in `RETURN`, nothing for `void`;
    /// `None` for a type the model does not follow.
    pub(super) fn call_value(&self, ty: &Type) -> Option<Option<CallValue>> {
        let index = self.function.index;
        if let Some(words) = self.accessor_words(ty) {
            return Some(Some(CallValue {
                store: Op::StoreF,
                words,
            }));
        }
        Some(match index.etype(ty)? {
            Etype::Void => None,
            etype @ (Etype::Struct | Etype::Union) => {
                Some(CallValue::with_words(etype, index.struct_shape(ty)?.words))
            }
            etype => Some(CallValue::of(etype)),
        })
    }
}

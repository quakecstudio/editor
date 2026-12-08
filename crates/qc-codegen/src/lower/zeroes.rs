// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_StoreToSRef, QCC_PR_GenerateInitializerType, QCC_PR_StatementFlags

//! The zeroes a store of a constant 0 reads, as FTEQCC's store functions choose them.

use qc_progs::Op;
use qc_sema::ir::{Immediate, ImmediateKind, Name};

/// Which of FTEQCC's functions stores a constant 0, each from zeroes of its own choosing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Zeroes {
    /// `QCC_StoreToSRef`'s `default:` and `QCC_PR_StatementFlags`: the zero vector for
    /// `OP_STORE_V` and the 64-bit zero for `OP_STORE_I64`, whose words an emulated one's two
    /// `OP_STORE_FLD` read.
    OfAStore,
    /// `QCC_PR_GenerateInitializerType`: the zero vector for `OP_STORE_V` and for
    /// `OP_STORE_I64` alike (`nullsource?QCC_MakeVectorConst(0,0,0):rhs`).
    OfAnInitialiser,
}

impl Zeroes {
    /// The zero a store of `op` reads, its word `word` for an emulated pair's `OP_STORE_FLD`;
    /// `None` for a store of one word, which reads [`Zeroes::integer`] or the constant itself.
    #[must_use]
    pub(super) fn source(self, op: Op, word: u32) -> Option<Name> {
        let zero = |kind| {
            Name::Immediate(Immediate {
                kind,
                words: [0, 0, 0],
            })
        };
        let pair = match self {
            Self::OfAStore => ImmediateKind::Int64,
            Self::OfAnInitialiser => ImmediateKind::Vector,
        };
        match op {
            Op::StoreV => Some(zero(ImmediateKind::Vector)),
            Op::StoreI64 => Some(zero(pair)),
            Op::StoreFld => zero(pair).word(word),
            _ => None,
        }
    }

    /// The integer 0, `QCC_MakeIntConst(0)`, a word's zero.
    #[must_use]
    pub(super) const fn integer() -> Name {
        Name::Immediate(Immediate {
            kind: ImmediateKind::Integer,
            words: [0, 0, 0],
        })
    }
}

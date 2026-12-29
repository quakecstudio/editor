// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_GenerateFunctionCallRef

//! An argument's load, held back until every argument is read.

use qc_progs::Op;

/// A load through an index, of an array's element or of what a pointer points at, by the
/// words it loads: what an argument loaded into its parameter's slot is read by (`copyop[2] =
/// OP_LOADA_V; copyop[1] = OP_LOADA_I64; copyop[0] = OP_LOADA_F;`, and `OP_LOADP_*` for
/// `REF_POINTER`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Loada {
    /// `OP_LOADA_*` of this size.
    Array(Loaded),
    /// `OP_LOADP_*` of this size.
    Pointer(Loaded),
    /// `OP_GLOBALADDRESS`, the pointer an array named bare is passed as.
    Address,
    /// `OP_LOADP_C`, a string's character.
    Character,
}

/// The words a load reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Loaded {
    /// One word.
    Word,
    /// Two words, a 64-bit value's.
    Pair,
    /// Three words, a vector's.
    Vector,
}

impl Loada {
    /// What `op` loads, if it is an `OP_LOADA_*` or an `OP_LOADP_*` of whole words.
    pub(super) const fn of(op: Op) -> Option<Self> {
        match op {
            Op::LoadaF | Op::LoadaS | Op::LoadaEnt | Op::LoadaFld | Op::LoadaFnc | Op::LoadaI => {
                Some(Self::Array(Loaded::Word))
            }
            Op::LoadaI64 => Some(Self::Array(Loaded::Pair)),
            Op::LoadaV => Some(Self::Array(Loaded::Vector)),
            Op::LoadpF | Op::LoadpS | Op::LoadpEnt | Op::LoadpFld | Op::LoadpFnc | Op::LoadpI => {
                Some(Self::Pointer(Loaded::Word))
            }
            Op::LoadpI64 => Some(Self::Pointer(Loaded::Pair)),
            Op::LoadpV => Some(Self::Pointer(Loaded::Vector)),
            Op::Globaladdress => Some(Self::Address),
            Op::LoadpC => Some(Self::Character),
            _ => None,
        }
    }

    /// The opcode that loads these words whatever they are.
    const fn by_size(self) -> Op {
        match self {
            Self::Array(Loaded::Word) => Op::LoadaF,
            Self::Array(Loaded::Pair) => Op::LoadaI64,
            Self::Array(Loaded::Vector) => Op::LoadaV,
            Self::Pointer(Loaded::Word) => Op::LoadpF,
            Self::Pointer(Loaded::Pair) => Op::LoadpI64,
            Self::Pointer(Loaded::Vector) => Op::LoadpV,
            Self::Address => Op::Globaladdress,
            Self::Character => Op::LoadpC,
        }
    }
}

/// FTEF-32.29: whether `op` is a load an argument's value is held back by until every argument
/// is read: an array's element's, what a pointer points at, an array's address or a string's
/// character.
#[must_use]
pub const fn held_load(op: Op) -> bool {
    Loada::of(op).is_some()
}

/// FTE-18.11, FTEF-32.29: the load that reads a held argument into its parameter's slot, by its
/// size whatever its type (`copyop[2] = OP_LOAD_V; copyop[0] = OP_LOAD_F;`, `OP_LOADA_*` and
/// `OP_LOADP_*` alike), for `op`, the argument's own load.
#[must_use]
pub const fn slot_load(op: Op) -> Op {
    match Loada::of(op) {
        Some(loada) => loada.by_size(),
        None if matches!(op, Op::LoadV) => Op::LoadV,
        None => Op::LoadF,
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_StoreToSRef, QCC_LoadFromArray, QCC_StoreToPointer

//! The opcode a type is loaded or stored by, one table for each way of reading and writing.

use qc_progs::{Op, OpcodeTarget};
use qc_sema::{Bitfield, Etype};

use super::sizes::BYTE_BITS;

/// `OP_STORE_*` of a value of basic type `etype` to a definition (FTE-14.9).
pub(super) const fn definition_store(etype: Etype) -> Option<Op> {
    match etype {
        Etype::Float => Some(Op::StoreF),
        Etype::Vector => Some(Op::StoreV),
        Etype::String => Some(Op::StoreS),
        Etype::Entity => Some(Op::StoreEnt),
        Etype::Field => Some(Op::StoreFld),
        Etype::Function => Some(Op::StoreFnc),
        Etype::Integer | Etype::Uint => Some(Op::StoreI),
        _ => None,
    }
}

/// FTEF-31.19: the `OP_LOADA_*` an element of basic type `etype` is read by; `None` for a type
/// read by more loads than one.
pub(super) const fn array_load_op(etype: Etype) -> Option<Op> {
    Some(match etype {
        Etype::Float => Op::LoadaF,
        Etype::Vector => Op::LoadaV,
        Etype::String => Op::LoadaS,
        Etype::Entity => Op::LoadaEnt,
        Etype::Field => Op::LoadaFld,
        Etype::Function => Op::LoadaFnc,
        Etype::Integer | Etype::Pointer => Op::LoadaI,
        _ => return None,
    })
}

/// FTEF-31.46: the `OP_GLOAD_*` an element of the word type `etype` is read by on
/// DarkPlaces' target; `None` for any other type.
pub(super) const fn global_load_op(etype: Etype) -> Option<Op> {
    Some(match etype {
        Etype::String => Op::GloadS,
        Etype::Float => Op::GloadF,
        Etype::Vector => Op::GloadV,
        Etype::Entity => Op::GloadEnt,
        Etype::Field => Op::GloadFld,
        Etype::Function => Op::GloadFnc,
        Etype::Pointer | Etype::Integer => Op::GloadI,
        _ => return None,
    })
}

/// FTEF-31.44: the `OP_GSTOREP_*` an element of the word type `etype` is stored by on
/// DarkPlaces' target; `None` for any other type.
pub(super) const fn global_store_op(etype: Etype) -> Option<Op> {
    Some(match etype {
        Etype::Float => Op::GstorepF,
        Etype::Vector => Op::GstorepV,
        Etype::Entity => Op::GstorepEnt,
        Etype::String => Op::GstorepS,
        Etype::Function => Op::GstorepFnc,
        Etype::Field => Op::GstorepFld,
        Etype::Integer | Etype::Uint | Etype::Pointer => Op::GstorepI,
        _ => return None,
    })
}

/// The one store of a value of basic type `etype` to a definition on `target`, its type's case
/// of `QCC_StoreToSRef`: `OP_STORE_I` written as `OP_STORE_F` where the target lacks it
/// (FTEF-27.9), a pointer's `OP_STORE_P`, a 64-bit integer's `OP_STORE_I64` where the target
/// has it; `None` for a type stored by more statements than one.
pub(super) fn stored_by(target: &OpcodeTarget, etype: Etype) -> Option<Op> {
    match definition_store(etype) {
        Some(Op::StoreI) if !target.valid(Op::StoreI) => Some(Op::StoreF),
        Some(store) => Some(store),
        None if etype == Etype::Pointer => Some(Op::StoreP),
        None if matches!(etype, Etype::Int64 | Etype::Uint64) && target.valid(Op::StoreI64) => {
            Some(Op::StoreI64)
        }
        None => None,
    }
}

/// The integer shift a float shift `op` is emulated by (FTEF-27.27).
pub(super) const fn integer_shift(op: Op) -> Option<Op> {
    match op {
        Op::LshiftF => Some(Op::LshiftI),
        Op::RshiftF => Some(Op::RshiftI),
        _ => None,
    }
}

/// FTEF-34.9, FTEF-24.2: `OP_LOAD_*` of a field of basic type `etype`: a variant's by
/// `OP_LOAD_FLD`, an integer's `OP_LOAD_I`, a pointer's `OP_LOAD_P` and a 64-bit value's
/// `OP_LOAD_I64`.
pub(super) const fn field_load_op(etype: Option<Etype>) -> Option<Op> {
    match etype {
        Some(Etype::Integer | Etype::Uint) => Some(Op::LoadI),
        Some(Etype::Pointer) => Some(Op::LoadP),
        Some(Etype::Int64 | Etype::Uint64 | Etype::Double) => Some(Op::LoadI64),
        Some(Etype::Float) => Some(Op::LoadF),
        Some(Etype::Vector) => Some(Op::LoadV),
        Some(Etype::String) => Some(Op::LoadS),
        Some(Etype::Entity) => Some(Op::LoadEnt),
        Some(Etype::Field | Etype::Variant) => Some(Op::LoadFld),
        Some(Etype::Function) => Some(Op::LoadFnc),
        _ => None,
    }
}

/// The store of an argument to a parameter slot of basic type `etype`, by its size
/// (FTEF-32.27), a variant's by its three words (FTE-18.9).
pub(super) const fn slot_store(etype: Etype) -> Option<Op> {
    match etype {
        Etype::Vector | Etype::Variant => Some(Op::StoreV),
        Etype::Float
        | Etype::String
        | Etype::Entity
        | Etype::Field
        | Etype::Function
        | Etype::Integer
        | Etype::Uint
        | Etype::Pointer => Some(Op::StoreF),
        _ => None,
    }
}

/// FTEF-29.20, `storef_opcode`: the `OP_STOREF_*` of a field of basic type `etype`, by its
/// own kind; `OP_STOREF_I` for every kind held as integers.
pub(super) const fn field_storef(etype: Option<Etype>) -> Option<Op> {
    match etype {
        Some(Etype::Float) => Some(Op::StorefF),
        Some(Etype::Vector) => Some(Op::StorefV),
        Some(Etype::String) => Some(Op::StorefS),
        Some(
            Etype::Entity
            | Etype::Field
            | Etype::Function
            | Etype::Pointer
            | Etype::Integer
            | Etype::Uint
            | Etype::Struct
            | Etype::Union
            | Etype::Enum
            | Etype::Int64
            | Etype::Uint64
            | Etype::Double,
        ) => Some(Op::StorefI),
        Some(Etype::Void | Etype::Variant | Etype::Boolean) | None => None,
    }
}

/// The store of the 8- or 16-bit integer `narrow` through a pointer, `OP_STOREP_I8` or
/// `OP_STOREP_I16` (FTEF-6.44).
pub(super) const fn small_store_op(narrow: Bitfield) -> Op {
    if narrow.bits == BYTE_BITS {
        Op::StorepI8
    } else {
        Op::StorepI16
    }
}

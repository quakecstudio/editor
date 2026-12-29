// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_Eval_Int, QCC_MakeUIntConst

//! Constants as statements name them, and what a constant is as a condition.

use qc_progs::Op;
use qc_sema::tree::{ConstType, Constant, Node};

use super::gap::{Gap, Lowered};
use super::sizes::BYTE_BITS;
use crate::ir::{Immediate, ImmediateKind, Name};

/// A value read: what names it, and the constant it is when it is one.
pub(super) type Val = (Name, Option<Constant>);

/// FTE-3.6: whether a constant condition is zero, `QCC_PR_ParseStatement`'s test of `if`: a
/// string's word is its offset in the string table, which no string has at 0; a float is
/// compared as one; anything else by its first word.
pub(super) fn constant_zero(constant: Constant) -> bool {
    let [word, ..] = constant.words();
    match constant.const_type() {
        ConstType::String => false,
        ConstType::Float => f32::from_bits(word) == 0.0,
        _ => word == 0,
    }
}

/// Whether a float condition is a constant zero, which it is tested as with no statement; `None`
/// for a condition that is no constant float.
pub(super) fn float_zero(condition: &Node) -> Option<bool> {
    let constant = condition.typed.constant?;
    if constant.const_type() != ConstType::Float {
        return None;
    }
    let [word, ..] = constant.words();
    Some(f32::from_bits(word) == 0.0)
}

/// FTEF-27.21: the zero a null is stored from by `store`, of the store's size: a vector's, a
/// 64-bit integer's, else the integer 0.
pub(super) const fn null_zero(store: Op) -> Name {
    let kind = match store {
        Op::StoreV => ImmediateKind::Vector,
        Op::StoreI64 => ImmediateKind::Int64,
        _ => ImmediateKind::Integer,
    };
    Name::Immediate(Immediate {
        kind,
        words: [0, 0, 0],
    })
}

/// The bytes of an alignment of `bits`, an 8- or 16-bit integer's or a struct of them, an
/// integer immediate (FTEF-31.12, FTEF-31.40).
pub(super) fn element_bytes(bits: u32, gap: Gap) -> Lowered<Val> {
    let bytes = bits.checked_div(BYTE_BITS).ok_or(gap)?;
    let bytes = Constant::int(i32::try_from(bytes).map_err(|_| gap)?);
    Ok((Name::Immediate(bytes.immediate().ok_or(gap)?), Some(bytes)))
}

/// FTEF-31.8: `QCC_Eval_Int` of the constant index `constant`, when it is below `limit`.
pub(super) fn element_index(constant: Constant, limit: u32) -> Option<u32> {
    let at = u32::try_from(constant.eval_int()?).ok()?;
    (at < limit).then_some(at)
}

/// The integer constant `value` as an operand, its immediate and its constant.
pub(super) fn int_value(value: u32) -> Option<Val> {
    let constant = Constant::int(i32::from_le_bytes(value.to_le_bytes()));
    Some((Name::Immediate(constant.immediate()?), Some(constant)))
}

/// The unsigned integer constant `value`, `QCC_MakeUIntConst`, as a value read.
pub(super) fn uint_value(value: u32) -> Option<Val> {
    let constant = Constant::uint(value);
    Some((Name::Immediate(constant.immediate()?), Some(constant)))
}

/// The integer immediate `value`, when it is one.
pub(super) fn int_immediate(value: u32) -> Option<Name> {
    i32::try_from(value).ok()?;
    Some(Name::Immediate(Immediate {
        kind: ImmediateKind::Integer,
        words: [value, 0, 0],
    }))
}

/// The float immediate `value`.
pub(super) const fn float_immediate(value: f32) -> Name {
    Name::Immediate(Immediate {
        kind: ImmediateKind::Float,
        words: [value.to_bits(), 0, 0],
    })
}

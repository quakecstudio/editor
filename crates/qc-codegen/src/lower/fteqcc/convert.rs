// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_SupplyConversion, QCC_PR_GenerateLogicalTruth

//! Conversions and casts between types, and a value made a truth value.

use qc_progs::Op;
use qc_sema::tree::{Constant, Expr, Node};
use qc_sema::{Emulation, Etype, Opcode, conversion_opcodes, emulation};

use super::Fteqcc;
use super::constants::Val;
use super::gap::{Gap, Lowered};
use crate::ir::Name;

impl Fteqcc<'_, '_> {
    /// FTEF-23.5, FTEF-27.8: the value of `node`, read as `value`, as an operand of the basic type
    /// `to` of the opcode at `at`: by the conversion opcodes from its type, each emitted in turn; a
    /// signed and an unsigned integer of one width keep the word (FTEF-23.9), a number made a
    /// vector is scaled by `'1 1 1'` (FTEF-19.55), and a null of no conversion, a variant and a
    /// value made one are kept (FTEF-29.7). A constant whose conversion does not fold, and any
    /// other cast, are not covered yet.
    pub(super) fn converted(
        &mut self,
        at: &Node,
        node: &Node,
        value: Name,
        to: Etype,
        gap: Gap,
    ) -> Lowered<Val> {
        let from = node.typed.etype.ok_or(gap)?;
        self.convert(at, (value, node.typed.constant), from, to, gap)
    }

    /// `value`, of basic type `from`, converted to `to` as [`Self::converted`] says.
    pub(super) fn convert(
        &mut self,
        at: &Node,
        value: Val,
        from: Etype,
        to: Etype,
        gap: Gap,
    ) -> Lowered<Val> {
        if from == to {
            return Ok(value);
        }
        let opcodes = conversion_opcodes(from, to);
        if opcodes.is_empty() {
            // FTEF-19.55: a number made a vector is multiplied by `'1 1 1'`, a null too.
            let scale = match (from, to) {
                (Etype::Integer | Etype::Uint, Etype::Integer | Etype::Uint)
                | (Etype::Int64 | Etype::Uint64, Etype::Int64 | Etype::Uint64) => {
                    return Ok(value);
                }
                // FTEF-19.31, FTEF-22.2: the casts "acceptable but probably an error", pointers,
                // strings, integers and functions among themselves, an integer to an entity and
                // back, and with `qccx` a float to an entity or a string and back, keep the word.
                (
                    Etype::Pointer | Etype::String | Etype::Integer | Etype::Uint | Etype::Function,
                    Etype::Pointer | Etype::String | Etype::Integer | Etype::Uint | Etype::Function,
                )
                | (Etype::Integer, Etype::Entity)
                | (Etype::Entity, Etype::Integer)
                | (Etype::Float, Etype::Entity | Etype::String)
                | (Etype::Entity | Etype::String, Etype::Float) => return Ok(value),
                (Etype::Float, Etype::Vector) => Op::MulFv,
                (Etype::Integer, Etype::Vector) => Op::MulIv,
                // FTEF-29.7: a null, or a variant or a value stored to one, is stored as it is.
                (Etype::Variant, _) | (_, Etype::Variant) => return Ok(value),
                _ if value.1.is_some_and(Constant::null) => return Ok(value),
                _ => return Err(gap.into()),
            };
            let ones = Constant::vector([1.0, 1.0, 1.0]);
            let ones = (Name::Immediate(ones.immediate().ok_or(gap)?), Some(ones));
            return self.emit(at, None, scale, value, Some(ones), gap);
        }
        let mut converted = value;
        for &conv in opcodes {
            converted = self.emit(at, None, conv, converted, None, gap)?;
        }
        if value.1.is_some() && converted.1.is_none() {
            return Err(gap.into());
        }
        Ok(converted)
    }

    /// FTEF-23.5: `(T)a`, the value by the conversion opcodes from its basic type to `T`'s,
    /// each emitted in turn, an entity's word made a float by `OP_CONV_ITOF` and a float's an
    /// entity by `OP_CONV_FTOI`; of types with none the value's words are `T`'s as they are.
    /// FTEF-23.8: a cast to a boolean is the comparison with zero the check recorded, its
    /// value converted to the boolean's parent type, the cast's. A cast of no basic type or of
    /// a list is not covered yet.
    pub(super) fn cast(&mut self, node: &Node) -> Lowered<Name> {
        let gap = Gap::Expr(Expr::Cast);
        let operand = self.only_child(node)?;
        let (Some(mut from), Some(to)) = (operand.typed.etype, node.typed.etype) else {
            return Err(gap.into());
        };
        let mut converted = (self.value(operand)?, operand.typed.constant);
        if node.typed.opcode.is_some() {
            (converted, from) = self.truth(node, converted, from, gap)?;
        }
        let opcodes: &[Op] = match (from, to) {
            (Etype::Entity, Etype::Float) => &[Op::ConvItof],
            (Etype::Float, Etype::Entity) => &[Op::ConvFtoi],
            _ => conversion_opcodes(from, to),
        };
        for &conv in opcodes {
            converted = self.emit(node, None, conv, converted, None, gap)?;
        }
        Ok(converted.0)
    }

    /// FTEF-23.8: `value`, of basic type `from`, compared with zero by the `!=` of its type
    /// (`QCC_PR_GenerateLogicalTruth`): the comparison's value and the basic type it is read as.
    pub(super) fn truth(
        &mut self,
        at: &Node,
        value: Val,
        from: Etype,
        gap: Gap,
    ) -> Lowered<(Val, Etype)> {
        let flags = self.tree.context().flags_at(at.span.start);
        let (op, zero) = from.truth(flags).ok_or(gap)?;
        let zero = zero.ok_or(gap)?;
        let zero = (Name::Immediate(zero.immediate().ok_or(gap)?), Some(zero));
        let compared = self.emit(at, None, op, value, Some(zero), gap)?;
        // FTEF-27.12: on a target without `OP_NE_I` its `OP_NE_FNC`'s value is read as that
        // opcode's; any other test emulated is not covered yet.
        let read = match emulation(op) {
            _ if self.context_target(at).valid(op) => op,
            Emulation::Instead(other) if op == Op::NeI => other,
            _ => return Err(gap.into()),
        };
        Ok((compared, Opcode::of(read).ok_or(gap)?.read_etype()))
    }

    /// FTEF-23.8, FTEF-29.21: `value`, of basic type `from`, made a truth value of basic type
    /// `parent`: compared with zero and the comparison converted to `parent`, once by the
    /// assignment's cast and again by the store (`QCC_StoreSRefToRef`), as FTEQCC compares it.
    pub(super) fn stored_truth(
        &mut self,
        at: &Node,
        value: Val,
        (from, parent): (Etype, Etype),
        gap: Gap,
    ) -> Lowered<Val> {
        let (compared, read) = self.truth(at, value, from, gap)?;
        let cast = self.convert(at, compared, read, parent, gap)?;
        let (compared, read) = self.truth(at, cast, parent, gap)?;
        self.convert(at, compared, read, parent, gap)
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_SupplyConversionForAssignment, QCC_TryEvaluateCast, QCC_EvaluateCast

//! Converting a value to the type it is stored to.

use qc_diag::{Code, Span};
use qc_preproc::FteFlag;
use qc_progs::Op;
use qc_syntax::ast;
use qc_syntax::c_scalar::CScalar;

use crate::check::Value;
use crate::check::constant::Constant;
use crate::check::emulate::conversion_opcodes;
use crate::check::etype::Etype;
use crate::check::expr::{Checked, Checker, Fatal};
use crate::check::truth::{Test, is_truth};
use crate::ty::{SimpleType, Type};

/// Whether the resolver's initialiser check reports the cast of `init`: a literal, a name, a
/// cast of a literal or `_()` (FTEF-32.4).
pub(super) fn resolver_casts(init: &ast::Expr) -> bool {
    match init {
        ast::Expr::Literal(_) | ast::Expr::Name(_) => true,
        ast::Expr::Cast(cast) => matches!(cast.operand(), Some(ast::Expr::Literal(_))),
        ast::Expr::Call(call) => matches!(
            call.callee(),
            Some(ast::Expr::Name(name)) if name.name().is_some_and(|t| t.text_lossless() == "_")
        ),
        _ => false,
    }
}

impl Checker<'_> {
    /// `QCC_EvaluateCast(value, to, true)`: the implicit cast's diagnostics, a refusal fatal,
    /// then the conversion opcodes it emits (FTEF-27.8); the value cast is a `to`, under `lax`
    /// too.
    pub(in crate::check) fn cast_to(&mut self, value: &Value, to: &Type, span: Span) -> Checked {
        if self.env.cast(self.cast_source(value), to, span) {
            return Err(Fatal);
        }
        let converted = self.convert_to(value, to, span)?;
        // FTEF-23.8: a value cast to a boolean is of the boolean's parent type.
        if matches!(to.fteqcc_scalar(), Some(CScalar::Bool | CScalar::BFloat)) {
            return Ok(converted);
        }
        // FTEF-31.18: a float cast to an unsigned integer is what `OP_CONV_FU` gives, which
        // `QCC_TryEvaluateCast` does not recast.
        if self.etype(&value.ty) == Some(Etype::Float) && self.etype(to) == Some(Etype::Uint) {
            return Ok(converted);
        }
        Ok(Value {
            ty: to.clone(),
            ..converted
        })
    }

    /// `value` converted to a `to` by the conversion opcodes for their basic types, each folded,
    /// emitted or emulated (FTEF-27.8).
    pub(in crate::check) fn convert_to(&mut self, value: &Value, to: &Type, span: Span) -> Checked {
        // FTEF-23.8: a cast to a `__bint` or `__bfloat` is `QCC_PR_GenerateLogicalTruth`'s
        // comparison with zero, then that cast to the boolean's parent type.
        let parent = match to.fteqcc_scalar() {
            Some(CScalar::Bool) => Some(Type::Named(CScalar::Integer.name().into())),
            Some(CScalar::BFloat) => Some(Type::Simple(SimpleType::Float)),
            _ => None,
        };
        if let Some(parent) = parent.clone()
            && let Some((op, zero)) = self
                .etype(&value.ty)
                .and_then(|e| Test::Truth.opcode(e, self.env.flags_at(span.start)))
        {
            let zero = Value {
                ty: value.ty.clone(),
                ..zero.map_or_else(Value::unknown, Value::constant)
            };
            let truth = self.emit(op, value, &zero, span)?;
            // `QCC_TryEvaluateCast(src, tmp->parentclass, implicit)`: the comparison's truth
            // value is read as its parent (`while (src.cast->type == ev_boolean) src.cast =
            // src.cast->parentclass;`), so the value is of the parent's type.
            let converted = self.convert_to(&truth, &parent, span)?;
            return Ok(Value {
                ty: parent,
                ..converted
            });
        }
        // `t == ev_void && flag_laxcasts`: "cast to boolean", then `OP_NE_F` (FTEF-23.11).
        if let Some(parent) = parent
            && self.etype(&value.ty) == Some(Etype::Void)
            && self.env.flags_at(span.start).has(FteFlag::Laxcasts)
        {
            let truth = self.test(Test::Truth, value, span, "cast to boolean")?;
            return self.convert_to(&truth, &parent, span);
        }
        // FTEF-19.55: a float or an integer cast to a vector is multiplied by `'1 1 1'`
        // (`OP_MUL_FV`, `OP_MUL_IV`).
        if self.etype(to) == Some(Etype::Vector) {
            let op = match self.etype(&value.ty) {
                Some(Etype::Float) => Some(Op::MulFv),
                Some(Etype::Integer) => Some(Op::MulIv),
                _ => None,
            };
            if let Some(op) = op {
                let ones = Value::constant(Constant::vector([1.0; 3]));
                return self.emit(op, value, &ones, span);
            }
        }
        let mut converted = value.clone();
        if let (Some(from), Some(to)) = (self.etype(&value.ty), self.etype(to)) {
            for &conv in conversion_opcodes(from, to) {
                converted = self.emit(conv, &converted, &Value::unknown(), span)?;
            }
        }
        Ok(converted)
    }

    /// FTEF-29.7: `QCC_StoreSRefToRef`'s check of the value stored: unless it is null, or its type
    /// or a parent's is the target's by `typecmp_lax`, or one is a `variant` or the value a
    /// `void*` or `variant*` stored into a pointer, a number is converted to the target's type and
    /// anything else is the warning "type mismatch: A NAME to B TARGET".
    pub(in crate::check) fn store_mismatch(
        &mut self,
        value: &Value,
        place: &str,
        target: &Type,
        span: Span,
    ) -> Result<(), Fatal> {
        if value.known().is_some_and(Constant::null) || self.env.typecmp_lax(&value.ty, target) {
            return Ok(());
        }
        let (Some(from), Some(to)) = (self.env.shape(&value.ty), self.env.shape(target)) else {
            return Ok(());
        };
        let untyped_pointer = from.etype == Etype::Pointer
            && to.etype == Etype::Pointer
            && matches!(from.holds, Some(Etype::Void | Etype::Variant));
        if untyped_pointer || from.etype == Etype::Variant || to.etype == Etype::Variant {
            return Ok(());
        }
        // A number is converted before it is stored ([`Checker::store_converted`]).
        if from.etype.is_number() && to.etype.is_number() {
            return Ok(());
        }
        let message = format!(
            "type mismatch: {} {} to {} {}",
            self.env.type_name(&value.ty),
            value.label(),
            self.env.type_name(target),
            place
        );
        self.env.report(Code::W0240, span, message);
        Ok(())
    }

    /// FTEF-29.21: `QCC_StoreSRefToRef`'s conversion of the value it stores: a number whose
    /// type, or a parent's, is not the target's by `typecmp_lax` is converted to the target's
    /// type (`QCC_SupplyConversion(source, dest->cast->type, true)`), and to a truth value by
    /// its comparison with zero and then to the truth value's parent
    /// (`QCC_SupplyConversion(QCC_PR_GenerateLogicalTruth(source, "cannot convert to
    /// boolean"), dest->cast->parentclass->type, true)`). A value the cast already made a
    /// number of the truth value's parent is compared again here, as FTEQCC compares it.
    pub(in crate::check) fn store_converted(
        &mut self,
        value: Value,
        target: &Type,
        span: Span,
    ) -> Checked {
        if value.known().is_some_and(Constant::null) {
            return Ok(value);
        }
        let (Some(from), Some(to)) = (self.env.shape(&value.ty), self.env.shape(target)) else {
            return Ok(value);
        };
        // `typecmp_lax`'s `if (a->type != b->type) ... return 1;`: a number the cast left of
        // a truth value's parent type is no truth value.
        let to_truth = is_truth(target) && !is_truth(&value.ty);
        if !to_truth && self.env.typecmp_lax(&value.ty, target) {
            return Ok(value);
        }
        if from.etype.is_number() && to.etype.is_number() {
            return self.convert_to(&value, target, span);
        }
        Ok(value)
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_StatementFlags

//! Opcodes done by a call of a QuakeC function the program defines.

use qc_diag::Span;
use qc_progs::Op;

use crate::DefId;
use crate::check::Value;
use crate::check::expr::{Checker, Fatal};
use crate::ty::{SimpleType, Type};

impl Checker<'_> {
    /// `QCC_PR_EmulationFunc` (FTE-19.8): the program's `function` called with the two
    /// operands, each stored to its parameter, its value the return; the value takes a
    /// temporary as the opcode's statement would (FTEF-27.16), which the warnings that name one
    /// count.
    pub(super) fn helper_call(
        &mut self,
        function: DefId,
        (lhs, rhs): (&Value, &Value),
        result: Value,
        span: Span,
    ) -> Value {
        let called = self.helper_statements(function, &[lhs, rhs], span);
        for offset in [lhs.temp, rhs.temp].into_iter().flatten() {
            self.env.temps().free(offset);
        }
        let temp = Some(self.env.temps().take(1));
        // In a function the value is the call's, in the return global, which no store folds
        // into.
        self.emission.last_temp = if called { None } else { temp };
        Value {
            temp,
            returned: called,
            ..result
        }
    }

    /// FTEF-27.18: a remainder of an `int` and a float, `op` saying which is which: the
    /// integer operand converted by `OP_CONV_FTOI`, as FTEQCC writes it, and `mod`, the helper
    /// `function`, called of the two, its value a float.
    pub(super) fn mixed_remainder(
        &mut self,
        op: Op,
        function: DefId,
        (lhs, rhs): (&Value, &Value),
        result: Value,
        span: Span,
    ) -> Result<Value, Fatal> {
        let integer = if op == Op::ModIf { lhs } else { rhs };
        let converted = self.emit(Op::ConvFtoi, integer, &Value::unknown(), span)?;
        let operands = if op == Op::ModIf {
            (&converted, rhs)
        } else {
            (lhs, &converted)
        };
        // `var_c.cast = type_float`.
        let result = Value {
            ty: Type::Simple(SimpleType::Float),
            ..result
        };
        Ok(self.helper_call(function, operands, result, span))
    }

    /// The value of the call of the helper `function` of `operands`, `result` in the return
    /// global (FTE-19.11).
    pub(in crate::check) fn helper_value(
        &mut self,
        function: DefId,
        operands: &[&Value],
        result: &Value,
        span: Span,
    ) -> Value {
        let called = self.helper_statements(function, operands, span);
        Value {
            returned: called,
            temp: None,
            ..result.clone()
        }
    }

    /// The statements of a call of the helper `function` with `operands`: each stored to its
    /// parameter, or with `OP_CALL1H` passed as the call's own (FTEF-32.19), then the call, its
    /// value then in the return global (FTE-18.12). Whether it is called: not at global scope.
    pub(super) fn helper_statements(
        &mut self,
        function: DefId,
        operands: &[&Value],
        span: Span,
    ) -> bool {
        if self.global {
            return false;
        }
        if operands.iter().any(|operand| operand.returned) {
            self.emission.live_return = false;
        }
        self.clobber_return();
        self.wrote();
        self.emission.live_return = true;
        self.record.helpers.insert((span.start, span.end), function);
        self.record.tree.set_helper(span, function);
        true
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseFunctionCall, QCC_PR_StatementFlags

//! `random`: the opcodes of a target that has them, and the call where it has none.

use qc_diag::{Code, Span};
use qc_progs::Op;
use qc_syntax::ast;
use qc_syntax::ast::AstNode as _;

use crate::VECTOR_WORDS;
use crate::check::Value;
use crate::check::etype::Etype;
use crate::check::expr::{Checked, Checker};
use crate::ty::{SimpleType, Type};

impl Checker<'_> {
    /// `random()`, `random(scale)` and `random(low, high)`: each argument made a float, of
    /// which another type is "type mismatch on parm N".
    pub(super) fn random(&mut self, args: &[ast::Expr], call: &ast::CallExpr) -> Checked {
        let span = call.syntax().span();
        let mut values = Vec::new();
        for (at, arg) in args.iter().take(2).enumerate() {
            let value = self.value(Some(arg.clone()))?;
            let supplied = self.supplied(
                &value,
                &Type::Simple(SimpleType::Float),
                arg.syntax().span(),
            )?;
            if self.etype_of(&value.ty).is_some_and(|e| e != Etype::Float)
                && self.etype_of(&value.ty) != Some(Etype::Integer)
            {
                let message = format!("type mismatch on parm {}", at.saturating_add(1));
                return self.fatal(Code::E0340, span, message);
            }
            values.push(supplied);
        }
        self.random_statements(&values, span)
    }

    /// FTEF-27.26: `randomv()`, `randomv(scale)` and `randomv(low, high)`, each argument a
    /// vector as it is, with no conversion. Where the target has no `OP_RANDV0` the function is
    /// called three times, each value written to a word of the return global, the last word
    /// first, multiplied by that word of the scale, `high - low` for two arguments, and `low`
    /// then added: the value is the return global's, or the sum's.
    pub(super) fn randomv(&mut self, args: &[ast::Expr], call: &ast::CallExpr) -> Checked {
        let span = call.syntax().span();
        let mut values = Vec::new();
        for (at, arg) in args.iter().take(2).enumerate() {
            let value = self.value(Some(arg.clone()))?;
            if self.etype_of(&value.ty).is_some_and(|e| e != Etype::Vector) {
                let message = format!("type mismatch on parm {}", at.saturating_add(1));
                return self.fatal(Code::E0340, span, message);
            }
            values.push(value);
        }
        let vector = Value::of(Type::Simple(SimpleType::Vector));
        if self.global {
            return Ok(vector);
        }
        // `if (QCC_OPCodeValid(&pr_opcodes[OP_RANDV0]))`: the target's own opcode, its value a
        // temporary taken before the arguments' are freed.
        let target = self.env.target_at(span.start);
        let op = match values.as_slice() {
            [] => Op::Randv0,
            [_] => Op::Randv1,
            [..] => Op::Randv2,
        };
        // The opcode of its arguments, which the call's node records, the target's or not.
        self.record.opcodes.insert((span.start, span.end), op);
        if target.valid(Op::Randv0) {
            if target.format().random_into_return() {
                return Ok(self.random_to_return(op, &values, vector, span));
            }
            return Ok(self.random_opcode(op, &values, vector, span));
        }
        let low = match values.as_slice() {
            [low, high, ..] => {
                // `high - low`, which folds when both are constants (`QCC_PR_StatementFlags`).
                match (high.known(), low.known()) {
                    (Some(_), Some(_)) => {
                        self.emit(Op::SubV, high, low, span)?;
                    }
                    _ => self.generate(Op::SubV, span),
                }
                true
            }
            _ => false,
        };
        self.clobber_return();
        for word in (0..VECTOR_WORDS).rev() {
            self.generate(Op::Call0, span);
            if values.is_empty() {
                if word > 0 {
                    self.generate(Op::StoreF, span);
                }
            } else {
                self.generate(Op::MulF, span);
            }
        }
        self.emission.last_temp = None;
        if !low {
            self.emission.live_return = true;
            return Ok(Value {
                returned: true,
                ..vector
            });
        }
        self.generate(Op::AddV, span);
        let temp = self.env.temps().take(VECTOR_WORDS);
        self.emission.last_temp = Some(temp);
        Ok(Value {
            temp: Some(temp),
            ..vector
        })
    }

    /// The statements of `random` with the arguments `args` in a function: the
    /// call of the builtin, then its value scaled, `* scale` for one argument and
    /// `low + (high - low) * value` for two; the value, the return global's with none.
    fn random_statements(&mut self, args: &[Value], span: Span) -> Checked {
        let float = Value {
            returned: args.is_empty(),
            ..Value::of(Type::Simple(SimpleType::Float))
        };
        if self.global {
            return Ok(float);
        }
        // `if (QCC_OPCodeValid(&pr_opcodes[OP_RAND0]))`: the target's own opcode.
        let target = self.env.target_at(span.start);
        if target.valid(Op::Rand0) {
            let op = match args {
                [] => Op::Rand0,
                [_] => Op::Rand1,
                [..] => Op::Rand2,
            };
            // The target's opcode, which the call's node records.
            self.record.opcodes.insert((span.start, span.end), op);
            // "hexen2 requires the output be def_ret": the opcode names no result, and the
            // value is the return global's, as a call's is.
            if target.format().random_into_return() {
                return Ok(self.random_to_return(op, args, float, span));
            }
            let float = Value {
                returned: false,
                ..float
            };
            return Ok(self.random_opcode(op, args, float, span));
        }
        // `random` is a call of the function, which the call's node records.
        self.record
            .opcodes
            .insert((span.start, span.end), Op::Call0);
        self.clobber_return();
        self.generate(Op::Call0, span);
        self.emission.last_temp = None;
        match args {
            [] => {
                self.emission.live_return = true;
                return Ok(float);
            }
            [_] => self.generate(Op::MulF, span),
            [low, high, ..] => {
                // `high - low`, which folds when both are constants (`QCC_PR_StatementFlags`).
                match (high.known(), low.known()) {
                    (Some(_), Some(_)) => {
                        self.emit(Op::SubF, high, low, span)?;
                    }
                    _ => self.generate(Op::SubF, span),
                }
                self.generate(Op::MulF, span);
                self.generate(Op::AddF, span);
            }
        }
        // A scaled value is its last statement's temporary, which a store may fold into.
        let temp = self.env.temps().take(1);
        self.emission.last_temp = Some(temp);
        Ok(Value {
            temp: Some(temp),
            ..float
        })
    }

    /// The target's own `OP_RAND*` or `OP_RANDV*`, `op` of `args`: its value, `of`, a
    /// temporary taken before the arguments' are freed.
    fn random_opcode(&mut self, op: Op, args: &[Value], of: Value, span: Span) -> Value {
        let words = self.env.layout(&of.ty).map_or(1, |l| l.words);
        let temp = self.env.temps().take(words);
        self.generate(op, span);
        for arg in args.iter().take(2).rev() {
            if let Some(offset) = arg.temp {
                self.env.temps().free(offset);
            }
        }
        self.emission.last_temp = Some(temp);
        Value {
            temp: Some(temp),
            ..of
        }
    }

    /// A Hexen II format's `OP_RAND*` or `OP_RANDV*`, `op` of `args`: "hexen2 requires the
    /// output be def_ret", so the return global is clobbered first
    /// (`QCC_ClobberDef(&def_ret)`), the statement names no result, and the value, `of`, is the
    /// return global's as a call's is.
    fn random_to_return(&mut self, op: Op, args: &[Value], of: Value, span: Span) -> Value {
        self.clobber_return();
        self.generate(op, span);
        for arg in args.iter().take(2).rev() {
            if let Some(offset) = arg.temp {
                self.env.temps().free(offset);
            }
        }
        self.emission.last_temp = None;
        self.emission.live_return = true;
        Value {
            returned: true,
            ..of
        }
    }
}

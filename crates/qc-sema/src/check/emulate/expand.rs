// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_StatementFlags

//! Opcodes written as others: a conversion and another opcode, or several in turn.

use qc_diag::{Code, Span};
use qc_preproc::FteFlag;
use qc_progs::Op;

use super::table::{Emulation, emulation, replaced};
use crate::VECTOR_WORDS;
use crate::check::constant::Constant;
use crate::check::expr::{Checker, Fatal};
use crate::check::{Constness, Value};
use crate::ty::Type;

impl Checker<'_> {
    /// `op` written as the opcode `other` of the same operands (`op = &pr_opcodes[OTHER]`), its
    /// value of `other`'s result type.
    fn replace(&mut self, op: Op, other: Op, span: Span) -> Value {
        self.generate(other, span);
        // FTEF-27.9: a pointer's comparison is the integer or entity one of the same
        // operands, whose value is its own temporary.
        let compares = matches!(
            op,
            Op::EqP | Op::NeP | Op::GtP | Op::GeP | Op::LeP | Op::LtP
        ) && !self.global;
        if compares {
            let temp = Some(self.env.temps().take(1));
            self.emission.last_temp = temp;
            return Value {
                temp,
                ..replaced(other)
            };
        }
        replaced(other)
    }

    /// FTEF-27.2: the emulation of `op`, which the target lacks.
    pub(super) fn emulate(
        &mut self,
        op: Op,
        lhs: &Value,
        rhs: &Value,
        span: Span,
        result: Value,
    ) -> Result<Value, Fatal> {
        let emulation = emulation(op);
        match emulation {
            Emulation::ConvertRight(conv, then) => {
                let rhs = self.emit(conv, rhs, &Value::unknown(), span)?;
                self.emit(then, lhs, &rhs, span)
            }
            Emulation::ConvertLeft(conv, then) => {
                let lhs = self.emit(conv, lhs, &Value::unknown(), span)?;
                self.emit(then, &lhs, rhs, span)
            }
            Emulation::Helper(names, what) => {
                if names.iter().any(|name| self.env.defines(name)) {
                    return Ok(result);
                }
                let name = names.first().copied().unwrap_or_default();
                let message = format!("{name} function not defined: cannot emulate {what}");
                self.env.report(Code::W0235, span, message);
                self.refuse_emitted(op, span);
                Ok(result)
            }
            Emulation::Expand(steps) => {
                let mut value = lhs.clone();
                for &step in steps {
                    value = self.emit(step, &value, rhs, span)?;
                }
                Ok(Value {
                    constness: Constness::Variable,
                    ..result
                })
            }
            Emulation::Words(compare, join) => {
                let int = Type::Named("__int32".into());
                let lhs = Value {
                    ty: int.clone(),
                    ..lhs.clone()
                };
                let rhs = Value {
                    ty: int,
                    ..rhs.clone()
                };
                let low = self.emit(compare, &lhs, &rhs, span)?;
                let high = self.emit(compare, &lhs, &rhs, span)?;
                self.emit(join, &low, &high, span)
            }
            Emulation::Remainder(helper, steps) => {
                if let Some(function) = self.env.helper(helper) {
                    // The layer holds the float remainder's call, whose value is a float; the
                    // integer ones' calls the code generator does not lower from it yet.
                    if op == Op::ModF {
                        return Ok(self.helper_call(function, (lhs, rhs), result, span));
                    }
                    if matches!(op, Op::ModIf | Op::ModFi) {
                        return self.mixed_remainder(op, function, (lhs, rhs), result, span);
                    }
                    return Ok(result);
                }
                let &[div, ref rest @ .., mul, sub] = steps else {
                    return Ok(result);
                };
                let mut quotient = self.emit(div, lhs, rhs, span)?;
                if let [floor] = rest {
                    quotient = self.emit(*floor, &quotient, &quotient, span)?;
                }
                let product = self.emit(mul, rhs, &quotient, span)?;
                self.emit(sub, lhs, &product, span)
            }
            Emulation::Complement(sub) => Ok(self.complement(sub, lhs, span)),
            Emulation::ByWord(_) => Ok(self.by_word(result)),
            Emulation::Xor {
                helper,
                not,
                and,
                or,
            } => self.xor(helper, [not, and, or], (lhs, rhs), span, result),
            Emulation::Reciprocal(div, then) => {
                let one = Constant::float(1.0);
                let reciprocal = self.emit(div, &Value::constant(one), rhs, span)?;
                self.emit(then, lhs, &reciprocal, span)
            }
            Emulation::Instead(_)
                if matches!(
                    op,
                    Op::AndI
                        | Op::AndFi
                        | Op::AndIf
                        | Op::AndAny
                        | Op::OrI
                        | Op::OrFi
                        | Op::OrIf
                        | Op::OrAny
                ) =>
            {
                self.logic(op, lhs, rhs, span)
            }
            Emulation::Instead(other) => {
                // `var_c.cast = type_uint;` (or `type_uint64`) after an unsigned operator's
                // signed one, a comparison's truth value included (FTEF-27.12).
                let value = self.emit(other, lhs, rhs, span)?;
                let ty = match op {
                    Op::EqU | Op::NeU => Type::Named("__uint32".into()),
                    Op::EqU64 | Op::NeU64 => Type::Named("__uint64".into()),
                    // FTEF-31.18: `OP_CONV_FU` as `OP_CONV_FTOI` is an `int`.
                    Op::ConvFu | Op::EqFld | Op::EqI | Op::NeFld | Op::NeI => value.ty.clone(),
                    _ => result.ty,
                };
                Ok(Value { ty, ..value })
            }
            Emulation::Swapped(other) => Ok(Value {
                ty: result.ty,
                ..self.emit(other, rhs, lhs, span)?
            }),
            Emulation::Replaced(other) => Ok(self.replace(op, other, span)),
            Emulation::Clear { and, sub, store } => self.clear([and, sub], store, (lhs, rhs), span),
            Emulation::Conversion => self.conversion(op, lhs, span, result),
            Emulation::Special => self.special(op, lhs, rhs, span, result),
            Emulation::Emitted => {
                self.generate(op, span);
                Ok(result)
            }
            // A plain statement is no `QCC_PR_StatementFlags`, which alone reports one at global
            // scope.
            Emulation::Simple(ops) => {
                for &plain in ops {
                    self.simple_statement(plain, span)?;
                }
                Ok(result)
            }
            Emulation::Refuse => {
                self.refuse_emitted(op, span);
                Ok(result)
            }
        }
    }

    /// A bit clear (`Emulation::Clear`): the `store` opcode when the target has it, its value
    /// the target it cleared (DIFF-14.13), else
    /// `a - (a & b)` of the `and` and `sub` opcodes: `var_b = (a & b); op = SUB`, the subtraction
    /// emitted as any statement (`QCC_PR_StatementFlags` after the `break`).
    fn clear(
        &mut self,
        [and, sub]: [Op; 2],
        store: Option<Op>,
        (lhs, rhs): (&Value, &Value),
        span: Span,
    ) -> Result<Value, Fatal> {
        let target = self.env.target_at(span.start);
        if let Some(store) = store.filter(|&store| target.valid(store)) {
            // DIFF-14.13: the opcode clears the target in place, whose value is the cleared
            // target; FTEQCC's is the mask.
            self.generate(store, span);
            self.emission.last_temp = None;
            return Ok(lhs.clone());
        }
        let masked = self.emit(and, lhs, rhs, span)?;
        self.generate(sub, span);
        Ok(self.statement_temps(sub, lhs, &masked, replaced(sub)))
    }

    /// `~a` as the subtraction `sub` of -1 and `a` (`Emulation::Complement`), its constant an
    /// immediate the lowering made.
    pub(super) fn complement(&mut self, sub: Op, lhs: &Value, span: Span) -> Value {
        let minus_one = if sub == Op::SubV {
            Constant::vector([-1.0; qc_types::PROGS_VECTOR_SLOTS])
        } else {
            Constant::float(-1.0)
        };
        self.generate(sub, span);
        self.statement_temps(sub, &Value::constant(minus_one), lhs, replaced(sub))
    }

    /// A vector operator written as its float one of each word (`Emulation::ByWord`):
    /// `result`, a vector temporary, its three words written in turn.
    fn by_word(&mut self, result: Value) -> Value {
        let temp = self.env.temps().take(VECTOR_WORDS);
        self.wrote();
        // A store of the vector folds into no word's statement (`opt_assignments` reads c).
        self.emission.last_temp = None;
        // Plain statements, which report nothing at global scope (FTEF-34.9).
        Value {
            temp: Some(temp),
            ..result
        }
    }

    /// `a ^ b` as `(a & ~b) | (b & ~a)` of the complement, `&` and `|` opcodes `ops`
    /// (`Emulation::Xor`), or `result`, a call of `helper` when the program defines it, which
    /// the intermediate layer does not hold yet.
    fn xor(
        &mut self,
        helper: Option<&str>,
        [not, and, or]: [Op; 3],
        (lhs, rhs): (&Value, &Value),
        span: Span,
        result: Value,
    ) -> Result<Value, Fatal> {
        if helper.is_some_and(|helper| self.env.defines(helper)) {
            return Ok(result);
        }
        let not_b = self.emit(not, rhs, &Value::unknown(), span)?;
        let left = self.emit(and, lhs, &not_b, span)?;
        let not_a = self.emit(not, lhs, &Value::unknown(), span)?;
        let right = self.emit(and, rhs, &not_a, span)?;
        self.emit(or, &left, &right, span)
    }

    /// FTEF-27.27: a conversion the target lacks: by the helper the program defines, else with
    /// the warning that denormals or big values are unsafe. With no unsigned helper,
    /// `OP_CONV_UF` is `OP_CONV_ITOF` first, then the warning.
    fn conversion(
        &mut self,
        op: Op,
        value: &Value,
        span: Span,
        result: Value,
    ) -> Result<Value, Fatal> {
        let (helpers, code, message): (&[&str], Code, String) = match op {
            Op::ConvItof | Op::StoreIf => (
                &["itof"],
                Code::W0237,
                format!("itof emulation: denormals are unsafe {}", value.at_offset()),
            ),
            Op::ConvFtoi | Op::StoreFi => (
                &["ftoi"],
                Code::W0237,
                "ftoi emulation: denormals are unsafe".to_owned(),
            ),
            Op::ConvUf => (
                &["utof", "quake_utof", "itof", "quake_itof"],
                Code::W0238,
                format!("utof emulation: will break if {} is big", value.at_offset()),
            ),
            _ => return Ok(result),
        };
        if helpers.iter().any(|name| self.env.defines(name)) {
            // FTE-19.8: a conversion opcode is the helper's call of the value; a store's
            // conversion is not modelled yet.
            let helper = helpers.iter().find_map(|name| self.env.helper(name));
            if let (Some(function), Op::ConvItof | Op::ConvFtoi | Op::ConvUf) = (helper, op) {
                let called = self.helper_statements(function, &[value], span);
                return Ok(Value {
                    returned: called,
                    temp: None,
                    ..result
                });
            }
            // A store's conversion is the call, then the store of its value, which the
            // assignment names the target of.
            if let (Some(function), Op::StoreIf | Op::StoreFi) = (helper, op)
                && self.helper_statements(function, &[value], span)
            {
                self.emission.live_return = false;
                self.wrote();
            }
            return Ok(result);
        }
        if op == Op::ConvUf {
            // The value is the `OP_CONV_ITOF`'s, which a store folds into (FTEF-29.13).
            let converted = self.emit(Op::ConvItof, value, &Value::unknown(), span)?;
            self.env.report(code, span, message);
            return Ok(converted);
        }
        self.env.report(code, span, message);
        // `5i / 1i` and `5.0 * 1i` of the integer constant 1 (`QCC_MakeIntConst(1)`), made
        // before the statement, into a temporary; then the store a `STORE_*` conversion is.
        let (arith, store) = match op {
            Op::ConvItof => (Op::DivF, None),
            Op::StoreIf => (Op::DivF, Some(Op::StoreF)),
            Op::ConvFtoi => (Op::MulF, None),
            Op::StoreFi => (Op::MulF, Some(Op::StoreI)),
            _ => return Ok(result),
        };
        // A store's conversion folds into the statement (FTEF-29.13), which the model does not
        // name yet.
        if let Some(store) = store {
            self.generate(arith, span);
            self.generate(store, span);
            return Ok(result);
        }
        self.generate(arith, span);
        // FTEF-27.16: the statement frees its operand's temporary and takes one for its value,
        // which a store folds into (FTEF-29.13).
        if let Some(offset) = value.temp {
            self.env.temps().free(offset);
        }
        let temp = Some(self.env.temps().take(1));
        self.emission.last_temp = temp;
        Ok(Value { temp, ..result })
    }

    /// FTEF-27.15: `OP_LSHIFT_I`, `OP_RSHIFT_I` and `OP_RSHIFT_U` on a target without them, by
    /// their helper functions when the module defines them, else as a product or quotient by a
    /// power of 2; a signed right shift tests the sign and shifts a negative value flipped.
    fn shift(
        &mut self,
        op: Op,
        lhs: &Value,
        rhs: &Value,
        span: Span,
        result: Value,
    ) -> Result<Value, Fatal> {
        let (helper, divide) = match op {
            Op::LshiftI => ("LShiftInt", Op::MulI),
            Op::RshiftI => {
                let target = self.env.target_at(span.start);
                (
                    "RShiftInt",
                    if target.valid(Op::DivU) {
                        Op::DivU
                    } else {
                        Op::DivI
                    },
                )
            }
            _ => ("RShiftUInt", Op::DivU),
        };
        if self.env.defines(helper) {
            return Ok(result);
        }
        // A shift by a constant is a product or quotient by `QCC_MakeIntConst(1<<n)`; by
        // a variable, by `2 *^ n`.
        let factor = match rhs.known() {
            Some(shift) => {
                let power = 1_i32.checked_shl(shift.u()).unwrap_or(0);
                Value::constant(Constant::int(power))
            }
            None => self.emit(Op::PowI, &Value::unknown(), rhs, span)?,
        };
        if op == Op::RshiftI {
            // `OP_LT_I` against `QCC_MakeFloatConst(0)`, the negative form by `~`, and
            // the positive form a plain statement of the division.
            // `QCC_Generate_OP_IFNOT` jumps past the negative form, which a
            // `QCC_Generate_OP_GOTO` ends (FTEF-27.15).
            let zero = Value::constant(Constant::float(0.0));
            self.emit(Op::LtI, lhs, &zero, span)?;
            self.generate(Op::IfnotI, span);
            let flipped = self.emit(Op::BitnotI, lhs, &Value::unknown(), span)?;
            let shifted = self.emit(divide, &flipped, &factor, span)?;
            // The positive form shifts into the temporary the negative form made.
            let negative = self.emit(Op::BitnotI, &shifted, &Value::unknown(), span)?;
            self.generate(Op::Goto, span);
            self.simple_statement(divide, span)?;
            self.wrote();
            // Both forms write the temporary, so no store folds into either (FTEF-27.28).
            self.emission.last_temp = None;
            return Ok(Value {
                ty: result.ty,
                ..negative
            });
        }
        let shifted = self.emit(divide, lhs, &factor, span)?;
        Ok(Value {
            ty: result.ty,
            ..shifted
        })
    }

    /// FTEF-27.3: a string or entity offset.
    fn special(
        &mut self,
        op: Op,
        lhs: &Value,
        rhs: &Value,
        span: Span,
        result: Value,
    ) -> Result<Value, Fatal> {
        let qccx = self.env.flags_at(span.start).has(FteFlag::Qccx);
        match op {
            Op::AddSf => {
                if self.env.defines("AddStringFloat") {
                    return Ok(result);
                }
                if lhs.constness == Constness::Variable {
                    let message = "OP_ADD_SF: string+float may be unsafe".to_owned();
                    self.env.report(Code::W0236, span, message);
                }
                let rhs = self.emit(Op::ConvFtoi, rhs, &Value::unknown(), span)?;
                self.emit(Op::AddI, lhs, &rhs, span)?;
                Ok(result)
            }
            Op::AddSi | Op::AddIs => {
                let message = "OP_ADD_SI: string+int may be unsafe".to_owned();
                self.env.report(Code::W0236, span, message);
                self.emit(Op::AddI, lhs, rhs, span)?;
                Ok(result)
            }
            Op::AddEf | Op::SubEf => {
                if qccx {
                    let message =
                        "OP_ADD_EF: qccx entity offsets are unsafe, and denormals are unsafe";
                    self.env.report(Code::W0237, span, message.to_owned());
                    let then = if op == Op::AddEf { Op::AddIf } else { Op::SubF };
                    self.emit(then, lhs, rhs, span)?;
                    return Ok(result);
                }
                let rhs = self.emit(Op::ConvFtoi, rhs, &Value::unknown(), span)?;
                let then = if op == Op::AddEf {
                    Op::AddEi
                } else {
                    Op::SubEi
                };
                self.emit(then, lhs, &rhs, span)?;
                Ok(result)
            }
            Op::AddEi | Op::SubEi => {
                if qccx {
                    let message = "qccx entity offsets are unsafe".to_owned();
                    self.env.report(Code::W0235, span, message);
                } else if !self.env.defines("nextent") {
                    let message = "the nextent builtin is not defined".to_owned();
                    self.env.report(Code::W0235, span, message);
                    self.refuse_emitted(op, span);
                    return Ok(result);
                } else {
                    self.emit(Op::MulI, &Value::unknown(), rhs, span)?;
                }
                // `(op==&pr_opcodes[OP_ADD_EF])?OP_ADD_I:OP_SUB_I`: never `OP_ADD_EF` here.
                self.emit(Op::SubI, lhs, rhs, span)?;
                Ok(result)
            }
            Op::LshiftI | Op::RshiftI | Op::RshiftU => self.shift(op, lhs, rhs, span, result),
            Op::LshiftF | Op::RshiftF => {
                let (int_op, what) = if op == Op::LshiftF {
                    (Op::LshiftI, "OP_LSHIFT_F*")
                } else {
                    (Op::RshiftI, "OP_RSHIFT_F*")
                };
                // FTEF-27.27: the integer shift's own value, `return
                // QCC_PR_StatementFlags(&pr_opcodes[OP_LSHIFT_I], var_a, var_b, NULL, 0);`.
                if self.env.target_at(span.start).valid(int_op) {
                    let lhs = self.emit(Op::ConvFtoi, lhs, &Value::unknown(), span)?;
                    let rhs = self.emit(Op::ConvFtoi, rhs, &Value::unknown(), span)?;
                    return self.emit(int_op, &lhs, &rhs, span);
                }
                // FTE-19.11: `floor(a * pow(2, b))` or `floor(a / pow(2, b))` with `powf` or
                // `pow` and `floor`; else `bitshift(a, b)` or `bitshift(a, 0 - b)`.
                let pow = self.env.helper("powf").or_else(|| self.env.helper("pow"));
                if let (Some(pow), Some(floor)) = (pow, self.env.helper("floor")) {
                    let two = Value::constant(Constant::float(2.0));
                    let power = self.helper_value(pow, &[&two, rhs], &result, span);
                    let scale = if op == Op::LshiftF {
                        Op::MulF
                    } else {
                        Op::DivF
                    };
                    let scaled = self.emit(scale, lhs, &power, span)?;
                    return Ok(self.helper_value(floor, &[&scaled], &result, span));
                }
                if let Some(bitshift) = self.env.helper("bitshift") {
                    if op == Op::LshiftF {
                        return Ok(self.helper_value(bitshift, &[lhs, rhs], &result, span));
                    }
                    let zero = Value::constant(Constant::float(0.0));
                    let negated = self.emit(Op::SubF, &zero, rhs, span)?;
                    return Ok(self.helper_value(bitshift, &[lhs, &negated], &result, span));
                }
                let message = format!("bitshift function not defined: cannot emulate {what}");
                self.env.report(Code::W0235, span, message);
                self.refuse_emitted(op, span);
                Ok(result)
            }
            Op::SpaceshipS => {
                if self.env.defines("strcmp") {
                    return Ok(result);
                }
                let message = "strcmp function not defined: cannot emulate string<=>string";
                self.env.report(Code::E0321, span, message.to_owned());
                Err(Fatal)
            }
            Op::AddPf
            | Op::AddFp
            | Op::AddPi
            | Op::AddIp
            | Op::AddPu
            | Op::AddUp
            | Op::SubPf
            | Op::SubPi
            | Op::SubPu => self.pointer_offset(op, lhs, rhs, span),
            Op::SubPp => self.pointer_difference(lhs, rhs, span),
            Op::AddPiw => self.word_offset(lhs, rhs, span),
            Op::LoadpU8 | Op::LoadpI8 | Op::LoadpU16 | Op::LoadpI16 => {
                self.narrow_load(op, lhs, rhs, span)
            }
            Op::LoadpF | Op::LoadpS | Op::LoadpEnt | Op::LoadpFld | Op::LoadpFnc | Op::LoadpI => {
                self.word_load(op, rhs, span, result)
            }
            Op::LtU | Op::LeU | Op::DivU | Op::BitextendI | Op::BitextendU => {
                self.unsigned(op, lhs, rhs, span, result)
            }
            Op::BitandD | Op::BitorD | Op::BitxorD | Op::BitnotI => {
                self.bitwise(op, lhs, rhs, span, result)
            }
            Op::IfF | Op::IfnotF | Op::IfS | Op::IfnotS | Op::NotI => self.truth(op, lhs, span),
            _ => {
                self.refuse_emitted(op, span);
                Ok(result)
            }
        }
    }

    /// FTEF-27.7: the unsigned comparisons, division and sign extension.
    fn unsigned(
        &mut self,
        op: Op,
        lhs: &Value,
        rhs: &Value,
        span: Span,
        result: Value,
    ) -> Result<Value, Fatal> {
        match op {
            Op::LtU | Op::LeU => {
                // FTEF-27.7: as floats when the target has no integer comparison, else biased
                // by 2^31 to compare as signed integers.
                let target = self.env.target_at(span.start);
                if !target.valid(Op::LtI) {
                    let lhs = self.emit(Op::ConvUf, lhs, &Value::unknown(), span)?;
                    let rhs = self.emit(Op::ConvUf, rhs, &Value::unknown(), span)?;
                    let then = if op == Op::LtU { Op::LtF } else { Op::LeF };
                    return self.emit(then, &lhs, &rhs, span);
                }
                let bias = Value::constant(Constant::uint(0x8000_0000));
                let lhs = self.emit(Op::SubU, lhs, &bias, span)?;
                let rhs = self.emit(Op::SubU, rhs, &bias, span)?;
                let then = if op == Op::LtU { Op::LtI } else { Op::LeI };
                self.emit(then, &lhs, &rhs, span)
            }
            Op::DivU => {
                let message = "OP_DIV_U emulation: assuming the high bit is not set...";
                self.env.report(Code::W0235, span, message.to_owned());
                Ok(Value {
                    ty: result.ty,
                    ..self.emit(Op::DivI, lhs, rhs, span)?
                })
            }
            Op::BitextendI | Op::BitextendU => {
                // FTEF-27.7: by shifts, when the width and offset are a constant.
                let Some(field) = rhs.known() else {
                    self.refuse_emitted(op, span);
                    return Ok(result);
                };
                let bits = field.u() & 0xff;
                let offset = field.u() >> 8;
                let (up, down) = if op == Op::BitextendI {
                    (Op::LshiftI, Op::RshiftI)
                } else {
                    (Op::LshiftU, Op::RshiftU)
                };
                let int = |value: u32| {
                    let value = 32_u32.wrapping_sub(value);
                    Value::constant(Constant::int(i32::from_le_bytes(value.to_le_bytes())))
                };
                let high = self.emit(up, lhs, &int(bits.wrapping_add(offset)), span)?;
                self.emit(down, &high, &int(bits), span)
            }
            _ => Ok(result),
        }
    }

    /// FTEF-27.7: the bitwise opcodes of doubles, by 64-bit integers; `^` of vectors and
    /// doubles, as `(a & ~b) | (b & ~a)`; and `~` of an integer, `-1 - a` (FTEF-27.2).
    fn bitwise(
        &mut self,
        op: Op,
        lhs: &Value,
        rhs: &Value,
        span: Span,
        result: Value,
    ) -> Result<Value, Fatal> {
        match op {
            Op::BitnotI => {
                // `-1 - a`, `op` already `OP_SUB_I` when it is refused.
                if self.env.target_at(span.start).valid(Op::SubI) {
                    let minus_one = Constant::int(-1);
                    return self.emit(Op::SubI, &Value::constant(minus_one), lhs, span);
                }
                if !self.env.defines("SubInt") {
                    let message = "SubInt function not defined: cannot emulate ~int";
                    self.env.report(Code::W0235, span, message.to_owned());
                    self.refuse_emitted(Op::SubI, span);
                }
                Ok(result)
            }
            Op::BitandD | Op::BitorD => {
                let lhs = self.emit(Op::ConvDi64, lhs, &Value::unknown(), span)?;
                let rhs = self.emit(Op::ConvDi64, rhs, &Value::unknown(), span)?;
                let then = if op == Op::BitandD {
                    Op::BitandI64
                } else {
                    Op::BitorI64
                };
                let value = self.emit(then, &lhs, &rhs, span)?;
                self.emit(Op::ConvI64d, &value, &Value::unknown(), span)
            }
            Op::BitxorD => {
                // `(a & ~b) | (b & ~a)`.
                let (not, and, or) = (Op::BitnotD, Op::BitandD, Op::BitorD);
                let not_b = self.emit(not, rhs, &Value::unknown(), span)?;
                let left = self.emit(and, lhs, &not_b, span)?;
                let not_a = self.emit(not, lhs, &Value::unknown(), span)?;
                let right = self.emit(and, rhs, &not_a, span)?;
                self.emit(or, &left, &right, span)
            }
            _ => Ok(Value::unknown()),
        }
    }

    /// FTEF-27.9: a float or string tested by comparing it with 0, then the integer test; `!` of
    /// an integer as `== 0`.
    pub(super) fn truth(&mut self, op: Op, lhs: &Value, span: Span) -> Result<Value, Fatal> {
        match op {
            Op::IfF | Op::IfnotF | Op::IfS | Op::IfnotS => {
                // A float or string tested by comparing it with 0, then the integer test.
                let (compare, zero) = if matches!(op, Op::IfF | Op::IfnotF) {
                    (Op::NeF, Constant::float(0.0))
                } else {
                    (Op::NeS, Constant::string(true))
                };
                self.emit(compare, lhs, &Value::constant(zero), span)?;
                Ok(replaced(if matches!(op, Op::IfF | Op::IfS) {
                    Op::IfI
                } else {
                    Op::IfnotI
                }))
            }
            Op::NotI => {
                let zero = Value::constant(Constant::int(0));
                self.emit(Op::EqFnc, lhs, &zero, span)
            }
            _ => Ok(Value::unknown()),
        }
    }
}

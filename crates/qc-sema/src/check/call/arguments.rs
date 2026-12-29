// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseFunctionCall

//! The slots a call's arguments take, and the values given for arguments the call does not write.

use qc_diag::{Code, Span};
use qc_progs::Op;
use qc_syntax::ast::{self, AstNode as _};
use qc_syntax::c_scalar::CScalar;

use crate::check::call::callee::Called;
use crate::check::call::held::held_load;
use crate::check::emulate::conversion_opcodes;
use crate::check::etype::Etype;
use crate::check::expr::{Checked, Checker, Fatal};
use crate::check::{ParamFacts, RefStore, Reference, Value};
use crate::ty::{FunctionType, Passing, Type, VarargFloats};
use crate::{MAX_PARMS, VECTOR_WORDS, tree};

/// `MAX_PARMS + MAX_EXTRA_PARMS`: the most arguments a call may pass.
const MAX_ARGUMENTS: usize = 136;

/// The arguments of a call, read and not yet passed.
#[derive(Default)]
pub(super) struct Passed {
    /// The reference each argument is, `None` for one left empty.
    pub(super) references: Vec<Option<Value>>,
    /// The value each argument passes.
    pub(super) values: Vec<Value>,
}

impl Checker<'_> {
    /// Reads the arguments written in `slots` of a call of `called`, in their order.
    pub(super) fn arguments(
        &mut self,
        called: &Called,
        slots: &[Option<ast::Expr>],
        span: Span,
    ) -> Result<Passed, Fatal> {
        let mut passed = Passed::default();
        for (at, slot) in slots.iter().enumerate() {
            let (reference, value) = if let Some(arg) = slot {
                let (reference, value) = self.argument(called, at, arg)?;
                (Some(reference), value)
            } else {
                (None, self.empty_argument(called, at, slots, span)?)
            };
            passed.references.push(reference);
            passed.values.push(value);
        }
        Ok(passed)
    }

    /// The argument at `at` of `slots`, left empty.
    fn empty_argument(
        &mut self,
        called: &Called,
        at: usize,
        slots: &[Option<ast::Expr>],
        span: Span,
    ) -> Checked {
        if at >= MAX_ARGUMENTS {
            let message = format!("More than {MAX_ARGUMENTS} parameters");
            return self.fatal(Code::E0338, span, message);
        }
        let value = self.implicit_argument(&called.function, &called.params, at, slots, span)?;
        let empty = tree::Kind::Expr(tree::Expr::Empty);
        self.record.tree.leaf(empty, span, tree::Typed::default());
        Ok(value)
    }

    /// Reads the argument `arg` of the parameter at `at`: the reference it is, and its value
    /// cast to the parameter's type.
    fn argument(
        &mut self,
        called: &Called,
        at: usize,
        arg: &ast::Expr,
    ) -> Result<(Value, Value), Fatal> {
        let function = &called.function;
        let arg_span = arg.syntax().span();
        if at >= MAX_ARGUMENTS {
            let message = format!("More than {MAX_ARGUMENTS} parameters");
            self.env.report(Code::E0338, arg_span, message);
            return Err(Fatal);
        }
        let reference = self.expr(arg)?;
        let extra = function.variadic;
        if extra && at >= usize::from(MAX_PARMS) {
            let message = format!("More than {MAX_PARMS} parameters on varargs function");
            self.env.report(Code::W0251, arg_span, message);
        } else if !extra && at >= function.params.len() {
            let message = format!(
                "too many parameters on call to {}, argument {} will be ignored",
                called.name,
                reference.ref_name()
            );
            self.env.report(Code::W0252, arg_span, message);
        }
        // FTEF-32.24: `__out args do not actually need to pass anything`: not read.
        if called
            .params
            .get(at)
            .is_some_and(|p| p.passing == Passing::Out)
        {
            let value = Value::of(reference.ty.clone());
            self.end_of_construct()?;
            return Ok((reference, value));
        }
        let mut value = self.read(reference.clone(), arg_span)?;
        let held = self.is_load_held(&reference, &value);
        if let Some(param) = function.params.get(at)
            && value.ty != Type::Unknown
            && !self.env.typecmp(&value.ty, param)
        {
            // FTEF-26.3: a float field of an `int` parameter is loaded straight into the
            // slot of `ftoi`, whose value is the argument; FTEF-32.20: any other converted
            // field argument is loaded where it is read and its value converted.
            // The helper stands for `OP_CONV_FTOI` only on a target without the opcode.
            let ftoi = (self.etype_of(&value.ty) == Some(Etype::Float)
                && self.etype_of(param) == Some(Etype::Integer)
                && !self.env.target_at(arg_span.start).valid(Op::ConvFtoi))
            .then(|| self.env.helper("ftoi"))
            .flatten();
            value = if ftoi.is_some() && held && !self.global {
                self.ftoi_field(param)
            } else {
                // A field whose type is not the parameter's is read where it is written, as any
                // value is, by its own type's load, and its value cast (FTEF-32.28): its load
                // reads the call's entity.
                if held
                    && !self.global
                    && let Reference::Field(field) = &reference.reference
                    && field.entity_returned
                {
                    self.emission.live_return = false;
                }
                self.cast_to(&value, param, arg_span)?
            };
        }
        // FTEF-21.37: `if (!p && e->cast->type == ev_float && t->vargtodouble)`: a float past
        // the parameters is cast to a double, a held field's load put back where it is read.
        if function.params.get(at).is_none()
            && function.varargs == VarargFloats::Doubles
            && self.etype_of(&value.ty) == Some(Etype::Float)
        {
            let double = Type::Named(CScalar::Double.name().into());
            value = self.cast_to(&value, &double, arg_span)?;
        }
        // A field argument of a call's entity stays referenced across later calls, which the
        // body does not follow (FTE-18.13).
        self.record_call_path(&called.name, at, arg);
        self.end_of_construct()?;
        Ok((reference, value))
    }

    /// Whether the load of the argument `reference`, whose value is `value`, is held until
    /// every argument is read.
    ///
    /// FTE-18.11, FTEF-32.29: a field argument, an array's element at an index no
    /// constant, what a pointer points at and the address an array named bare is passed
    /// as, are loaded straight into the slot after every argument is read, the load held.
    fn is_load_held(&mut self, reference: &Value, value: &Value) -> bool {
        match &reference.reference {
            Reference::Field(field) => {
                // FTE-18.13: an entity that is a call's value stays referenced until the
                // field is loaded, so a later call's clobber copies it first.
                if field.entity_returned {
                    self.emission.live_return = true;
                }
                true
            }
            Reference::Element(_)
            | Reference::Pointer(_)
            | Reference::ArrayHead(_)
            | Reference::Character(_) => {
                !self.global
                    && value.temp.is_some()
                    && value.temp == self.emission.last_temp
                    && self.emission.last_op.is_some_and(held_load)
            }
            Reference::Global | Reference::Accessor(_) => false,
        }
    }

    /// Reports the parameters that none of the `written` arguments gives a value.
    pub(super) fn warn_too_few(&mut self, called: &Called, written: usize, span: Span) {
        let Called {
            name,
            function,
            params,
        } = called;
        let count = called.count_with(written, |param| param.has_default);
        let expected = if params.get(count).is_some_and(|p| p.optional) {
            count
        } else {
            function.params.len()
        };
        if count < expected {
            let message = match params.get(count).and_then(|p| p.name.as_deref()) {
                Some(param) => {
                    format!("too few parameters on call to {name}, {param} will be UNDEFINED")
                }
                None => format!("too few parameters on call to {name}"),
            };
            self.env.report(Code::W0253, span, message);
        }
    }

    /// FTEF-32.24: `out` arguments are stored back after the call, each from its parameter's
    /// slot (`QCC_StoreSRefToRef(arglist[i], d, false, false)`), a slot for each three words
    /// of the parameters before it (`parm += (func.cast->params[i].type->size+2)/3`).
    pub(super) fn store_out_arguments(
        &mut self,
        called: &Called,
        passed: &Passed,
        span: Span,
    ) -> Result<(), Fatal> {
        let mut slot: u32 = 0;
        for (at, (reference, param)) in passed.references.iter().zip(&called.params).enumerate() {
            let words = called
                .function
                .params
                .get(at)
                .and_then(|ty| self.env.layout(ty))
                .map_or(1, |layout| layout.words);
            slot = slot.saturating_add(
                words
                    .saturating_add(2)
                    .checked_div(VECTOR_WORDS)
                    .unwrap_or(1),
            );
            let comes_back = param.passing.comes_back();
            let Some(reference) = reference.as_ref().filter(|_| comes_back) else {
                continue;
            };
            // An out parameter in a slot from the ninth on is not modelled: FTEQCC reads it
            // past the eight slots (`d.sym = &def_parms[parm]` with no `$parmN`).
            if slot > u32::from(MAX_PARMS) && !self.global {
                continue;
            }
            if reference.readonly {
                let message = "Unable to write to read-only out argument".to_owned();
                self.env.report(Code::E0339, span, message);
                continue;
            }
            let returned = Value::of(reference.ty.clone());
            // FTEF-32.25: one of more than a vector's words comes back a piece from each slot,
            // to a definition's words; FTEF-6.34: to an entity's field, its pieces from the
            // slots' words.
            if !self.global && self.wide_words(&reference.ty).is_some() {
                self.wrote();
                continue;
            }
            let ty = reference.ty.clone();
            self.store_to_ref(reference, &returned, (&ty, RefStore::Updated(None)), span)?;
        }
        Ok(())
    }

    /// FTEF-32.9: an argument left empty where no parameter takes it: the expression read
    /// there is missing, before the `,` or the `)` after the place `at` of `slots`.
    pub(super) fn missing_argument(
        &mut self,
        at: usize,
        slots: &[Option<ast::Expr>],
        span: Span,
    ) -> Checked {
        let found = if at.saturating_add(1) < slots.len() {
            ","
        } else {
            ")"
        };
        self.fatal(Code::E0201, span, format!("\"{found}\" - not a name"))
    }

    /// FTEF-32.9: the argument `at` left empty, which takes its parameter's default: the fatal
    /// error "Default value not specified for implicit argument N" for one with none, and, past
    /// the parameters, an expression that is not there (`QCC_PR_RefExpression`). The default's
    /// reference is freed twice, so FTEQCC warns "INTERNAL: over-freed refcount to NAME", the
    /// default as `QCC_VarAtOffset` prints it.
    pub(super) fn implicit_argument(
        &mut self,
        function: &FunctionType,
        params: &[ParamFacts],
        at: usize,
        slots: &[Option<ast::Expr>],
        span: Span,
    ) -> Checked {
        let Some(param) = function.params.get(at) else {
            return self.missing_argument(at, slots, span);
        };
        if !params.get(at).is_some_and(|p| p.has_default) {
            let message = format!(
                "Default value not specified for implicit argument {}",
                at.saturating_add(1)
            );
            return self.fatal(Code::E0375, span, message);
        }
        if let Some(default) = function.labels.0.get(at).and_then(|l| l.default.as_ref()) {
            let message = format!("INTERNAL: over-freed refcount to {default}");
            self.env.report(Code::W0319, span, message);
        }
        Ok(Value::of(param.clone()))
    }

    /// FTEF-32.25: the parameter slots the first `passed` of the arguments `values` take, one
    /// for an argument and one for each three words of one passed in pieces. FTEF-32.24: an
    /// `__out` argument, one of `unpassed`, passes nothing and takes one slot whatever its
    /// words.
    pub(super) fn argument_slots(
        &self,
        values: &[Value],
        passed: usize,
        unpassed: &[bool],
    ) -> usize {
        (0..passed)
            .map(|at| {
                values
                    .get(at)
                    .filter(|_| !unpassed.get(at).copied().unwrap_or(false))
                    .and_then(|value| self.wide_words(&value.ty))
                    .map_or(1, |words| {
                        usize::try_from(words.div_ceil(VECTOR_WORDS)).unwrap_or(1)
                    })
            })
            .fold(0, usize::saturating_add)
    }

    /// FTEF-32.25: the words of `ty` when it is a struct or union of more than a vector's,
    /// which is passed and stored back in pieces, a parameter's slot for each three words.
    pub(in crate::check) fn wide_words(&self, ty: &Type) -> Option<u32> {
        let aggregate = matches!(self.etype_of(ty), Some(Etype::Struct | Etype::Union));
        self.env
            .layout(ty)
            .map(|layout| layout.words)
            .filter(|&words| aggregate && words > VECTOR_WORDS)
    }

    /// `QCC_SupplyConversion(value, to, true)` (FTEF-22.3): `value` converted to the basic type
    /// of `to`, or the fatal error "Implicit type mismatch. Needed A, got B." for a type with no
    /// conversion.
    pub(in crate::check) fn supplied(&mut self, value: &Value, to: &Type, span: Span) -> Checked {
        if value.ty == Type::Unknown {
            return Ok(value.clone());
        }
        if self.env.supply(&value.ty, to, span) {
            return Err(Fatal);
        }
        let converted = match self.etype_of(to) {
            Some(etype) => self.converted(value, etype, span)?,
            None => value.clone(),
        };
        // `QCC_ShouldConvert` of 0 returns the value with its own type, as an `int` stays for a
        // function or a pointer (FTEF-28.4).
        let unconverted = match (self.etype_of(&value.ty), self.etype_of(to)) {
            (Some(from), Some(to)) => from != to && conversion_opcodes(from, to).is_empty(),
            _ => false,
        };
        Ok(Value {
            ty: if unconverted {
                value.ty.clone()
            } else {
                to.clone()
            },
            ..converted
        })
    }

    /// FTEF-26.3: the held field load `field` into the first slot, then `CALL1` of `ftoi`, whose
    /// value, an `int` of type `param`, is the argument.
    pub(super) fn ftoi_field(&mut self, param: &Type) -> Value {
        self.clobber_return();
        self.wrote();
        self.emission.last_temp = None;
        self.emission.live_return = true;
        Value {
            returned: true,
            ..Value::of(param.clone())
        }
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseFunctionCall, QCC_PR_GenerateFunctionCallRef

//! Calls as FTEQCC checks them (FTEF-32): the callee, the intrinsics a function with no
//! parameters stands for, each argument cast to its parameter's type, too many and too few
//! arguments, default values, and `out` arguments.

mod arguments;
mod callee;
mod held;
mod intrinsic;
mod random;
mod spawn;

use arguments::Passed;
use qc_diag::Span;
use qc_progs::Op;
use qc_syntax::ast::{self, AstNode as _};

use crate::check::assign::text::{lexed_string, string_bytes};
use crate::check::constant::Constant;
use crate::check::expr::{Checked, Checker};
use crate::check::{ParamFacts, PathList, Reference, Value, fold};
use crate::file_lists::Naming;
use crate::ty::{FunctionType, ParamLabels, Passing, SimpleType, Type, VarargCount, VarargFloats};
use crate::{MAX_PARMS, VECTOR_WORDS};

pub use held::{held_load, slot_load};

impl Checker<'_> {
    /// FTEF-32: the call `call`, in `QCC_PR_ParseFunctionCall`'s order: the callee is read, each
    /// argument after it, then the call is made and its `out` arguments are stored back.
    pub(super) fn call(&mut self, call: &ast::CallExpr) -> Checked {
        let span = call.syntax().span();
        let args: Vec<ast::Expr> = call.args().map_or_default(|a| a.args().collect());
        // `va_arg`'s type, written in its argument list (FTEF-32.7).
        let written = call
            .args()
            .and_then(|list| list.syntax().children().find_map(ast::Type::cast))
            .and_then(|ty| self.env.written_type(ty.syntax().span().start));
        // An intrinsic no definition names, which FTEQCC declares as it is called.
        if let Some(ast::Expr::Name(name)) = call.callee()
            && let Some(token) = name.name()
            && self.env.reference(token.span().start).is_none()
            && let Some(value) =
                self.intrinsic(&token.text_lossless(), &args, written.clone(), call)?
        {
            return Ok(value);
        }
        if let Some(value) = self.uncallable(call)? {
            return Ok(value);
        }
        let callee = self.callee(call)?;
        if callee.value.ty == Type::Unknown {
            for arg in &args {
                self.value(Some(arg.clone()))?;
            }
            return Ok(Value::unknown());
        }
        let Some(called) = self.called(&callee)? else {
            return self.variant_call(call);
        };
        // `!t->num_parms`, which counts no `...` (FTEF-32.10).
        if !callee.method && called.function.params.is_empty() {
            if called.name == "spawn"
                && let Some(list) = call.args()
                && let Some(value) = self.spawn(&list, &args, span)?
            {
                return Ok(value);
            }
            if let Some(value) = self.intrinsic(&called.name, &args, written, call)? {
                return Ok(value);
            }
        }
        let slots = call.args().map_or_default(|list| list.slots());
        let passed = self.arguments(&called, &slots, span)?;
        self.warn_too_few(&called, slots.len(), span);
        if let Some(folded) = self.folded_call(&callee.value, &called.name, &passed, span) {
            return Ok(folded);
        }
        self.verify_arguments(&called.name, &passed.values, span);
        self.generate_call(&passed.values, span);
        if callee.prior {
            self.record.tree.set_prior(callee.span);
        }
        // FTE-18.7, FTE-18.8: the parameters the code generator passes, each after the arguments
        // that takes a default it keeps.
        let passed_count = called.count_with(slots.len(), |param| param.kept_default);
        let unpassed: Vec<bool> = called
            .params
            .iter()
            .map(|p| p.passing == Passing::Out)
            .collect();
        self.record_call(
            &called.function,
            passed_count,
            (&passed.values, &unpassed, None),
            span,
        );
        self.store_out_arguments(&called, &passed, span)?;
        // FTEF-29.15: the value is an alias of `def_ret`, which may be assigned to, unless a
        // return larger than a vector is read back into a temporary.
        Ok(Value {
            returned: true,
            readonly: self.is_large(&called.function.ret),
            ..Value::of(called.function.ret.clone())
        })
    }

    /// A call of a `variant`, which takes any arguments, and no argument left empty (FTEF-32.9).
    fn variant_call(&mut self, call: &ast::CallExpr) -> Checked {
        let span = call.syntax().span();
        let slots = call.args().map_or_default(|list| list.slots());
        let mut values = Vec::new();
        for (at, slot) in slots.iter().enumerate() {
            let Some(arg) = slot else {
                return self.missing_argument(at, &slots, span);
            };
            values.push(self.value(Some(arg.clone()))?);
        }
        // Each argument is stored by its own size, then the call made (FTEF-34.9).
        self.generate_call(&values, span);
        Ok(Value::of(Type::Named("__variant".into())))
    }

    /// The value of a call of constants, which makes no call; `None` for any other.
    fn folded_call(
        &mut self,
        callee: &Value,
        name: &str,
        passed: &Passed,
        span: Span,
    ) -> Option<Value> {
        // FTEF-32.32: a call of a constant's value is folded before the arguments are checked.
        // The arguments are read as they are passed, cast to their parameters' types.
        let floats = passed
            .references
            .iter()
            .zip(&passed.values)
            .all(|(reference, value)| {
                reference.is_some() && value.ty == Type::Simple(SimpleType::Float)
            });
        // FTEF-32.17: only an argument read directly (`REF_GLOBAL`) is folded, which one cast
        // to its parameter's type is.
        let direct: Vec<Option<&Value>> = passed
            .references
            .iter()
            .zip(&passed.values)
            .map(|(reference, value)| match reference {
                Some(r) if r.reference != Reference::Global && r.ty == value.ty => None,
                Some(_) | None => Some(value),
            })
            .collect();
        let constants: Vec<_> = direct
            .iter()
            .map(|value| value.and_then(Value::known))
            .collect();
        // GMQ-33.3: a call of an intrinsic of constant arguments is C's `<math.h>` of them.
        if let Some(intrinsic) = callee.sym.def().and_then(|def| self.env.intrinsic_of(def)) {
            let floats: Option<Vec<f32>> = constants
                .iter()
                .map(|constant| {
                    constant.map(|c| {
                        let [word, ..] = c.words();
                        f32::from_bits(word)
                    })
                })
                .collect();
            if let Some(folded) = floats.and_then(|floats| intrinsic.fold(&floats)) {
                return Some(Value::constant(Constant::float(folded)));
            }
        }
        if let Some(folded) = fold::builtin_call(name, &constants, floats) {
            return Some(Value::constant(folded));
        }
        // FTEF-32.32: `strlen` and `stof` of a string constant.
        if let [Some(value)] = direct.as_slice()
            && value.known().is_some()
            && let Some(folded) = self
                .constant_string(value, span)
                .and_then(|bytes| fold::string_call(name, &bytes))
        {
            return Some(Value::constant(folded));
        }
        None
    }

    /// QC-18.3, FTE-18.6, FTEF-32.19: records on the call at `span` its `CALLn`, `n` the
    /// slots of the arguments written and of each parameter after them that takes its default
    /// (`count`), a slot for each three words of an argument in pieces (FTEF-32.25), at most
    /// eight; on a target with `OP_CALL1H`, `CALLnH`, which reads the first two from its
    /// operands. Every argument written is passed, one past the parameters too, which FTEQCC
    /// only warns of (FTEF-32.31). An argument of `unpassed` is an `__out` parameter's
    /// (FTEF-32.24). None is recorded at global scope.
    ///
    /// The call clobbers the return global: a call's value an argument reads is no longer
    /// live, except the argument `kept`, the value an accessor's store was given, which stays
    /// readable after it (FTEF-10.14); one still live is copied out first (FTE-18.13). The
    /// call's own value is live after it.
    pub(super) fn record_call(
        &mut self,
        function: &FunctionType,
        count: usize,
        (values, unpassed, kept): (&[Value], &[bool], Option<usize>),
        span: Span,
    ) {
        if self.global {
            return;
        }
        let count = count.max(values.len());
        let passed = if function.variadic {
            count
        } else {
            count.min(function.params.len()).max(values.len())
        };
        let slots = self.argument_slots(values, passed, unpassed);
        let calls = if self.env.target_at(span.start).valid(Op::Call1h) {
            Op::CALLS_BY_OPERANDS
        } else {
            Op::CALLS
        };
        if let Some(&call) = calls.get(slots.min(usize::from(MAX_PARMS))) {
            self.record.opcodes.insert((span.start, span.end), call);
        }
        let read_returned = values.iter().take(passed).enumerate().any(|(at, value)| {
            value.returned && kept != Some(at) && !unpassed.get(at).copied().unwrap_or(false)
        });
        if read_returned {
            self.emission.live_return = false;
        }
        self.clobber_return();
        self.wrote();
        self.emission.last_temp = None;
        let words = self.env.layout(&function.ret).map_or(1, |l| l.words);
        self.emission.live_return = words > 0 && function.ret != Type::Simple(SimpleType::Void);
    }

    pub(super) fn generate_call(&mut self, values: &[Value], span: Span) {
        if !self.global {
            return;
        }
        let target = self.env.target_at(span.start);
        let registers = target.valid(Op::Call1h);
        let mut parms: usize = 0;
        // The arguments of at most three words, by parameter, stored after every argument is
        // read (`QCC_RemapTemp`'s loop), from the third with `OP_CALL1H`.
        let mut simple: Vec<(usize, u32)> = Vec::new();
        for value in values {
            let words = self.env.layout(&value.ty).map_or(1, |l| l.words);
            if words <= 3 {
                simple.push((parms, words));
                parms = parms.saturating_add(1);
                continue;
            }
            // Copied as it is read, three words at a time, by the widest store the target has
            // for what is left of them, each three a parameter of its own.
            for (store, at) in self.pieces(words, span) {
                if at.is_multiple_of(VECTOR_WORDS) {
                    parms = parms.saturating_add(1);
                }
                self.generate(store, span);
            }
        }
        let first = if registers { 2 } else { 0 };
        for (_, words) in simple.into_iter().filter(|&(parm, _)| parm >= first) {
            let store = match words {
                3 => Op::StoreV,
                2 if target.valid(Op::StoreI64) => Op::StoreI64,
                2 => Op::StoreV,
                _ => Op::StoreF,
            };
            self.generate(store, span);
        }
        let calls = if registers {
            Op::CALLS_BY_OPERANDS
        } else {
            Op::CALLS
        };
        let call = calls
            .get(parms.min(usize::from(MAX_PARMS)))
            .copied()
            .unwrap_or(Op::Call8);
        self.generate(call, span);
    }

    /// FTEF-17.19: the path a call names by a constant string: a `precache_` function's first
    /// argument, `setmodel`'s and `localsound`'s second and `sound`'s third.
    fn record_call_path(&mut self, name: &str, at: usize, arg: &ast::Expr) {
        // FTEF-21.41: a `precache_` function's block is the byte after its kind,
        // `funcname[14]` of `precache_sound`.
        let precache = |kind: &str| Naming::Precache(name.as_bytes().get(kind.len()).copied());
        let (list, naming) = match (at, name) {
            (0, _) if name.starts_with("precache_sound") => {
                (PathList::Sound, precache("precache_sound"))
            }
            (0, _) if name.starts_with("precache_model") => {
                (PathList::Model, precache("precache_model"))
            }
            (0, _) if name.starts_with("precache_texture") => {
                (PathList::Texture, precache("precache_texture"))
            }
            (0, _) if name.starts_with("precache_file") => {
                (PathList::File, precache("precache_file"))
            }
            (1, "setmodel") => (PathList::Model, Naming::Used),
            (1, "localsound") | (2, "sound") => (PathList::Sound, Naming::Used),
            _ => return,
        };
        let flags = self.env.lex_flags_at(arg.syntax().span().start);
        let bytes = match arg {
            ast::Expr::Literal(_) => {
                string_bytes(arg, self.function_name(), (self.env.lex_dialect(), flags))
            }
            ast::Expr::Name(name) => name
                .name()
                .and_then(|t| self.env.reference(t.span().start))
                .and_then(|def| self.env.string_text(def))
                .and_then(|text| {
                    lexed_string(
                        format!("\"{text}\"").as_bytes(),
                        (self.env.lex_dialect(), flags),
                    )
                }),
            _ => None,
        };
        if let Some(bytes) = bytes {
            let path = String::from_utf8_lossy(&bytes);
            self.env
                .record_path(list, &path, naming, arg.syntax().span());
        }
    }
}

impl FunctionType {
    /// The type a `__variant` is called as in a body: of any arguments, each passed as it is,
    /// returning a variant (`t->aux_type = type_variant`, `extraparms = true; np = 0`).
    #[must_use]
    pub fn variant_call() -> Self {
        Self {
            ret: Type::Named("__variant".into()),
            params: Vec::new(),
            variadic: true,
            labels: ParamLabels::default(),
            varargs: VarargFloats::Floats,
            count: VarargCount::Uncounted,
        }
    }

    /// The parameters of the function type as a call reads them, from how each is
    /// written (`QCC_typeparam_s`, FTEF-6.25).
    fn call_params(&self) -> Vec<ParamFacts> {
        (0..self.params.len())
            .map(|at| {
                self.labels
                    .0
                    .get(at)
                    .map_or_else(ParamFacts::default, |label| ParamFacts {
                        name: label.name.clone(),
                        has_default: label.default.is_some(),
                        // The code generator passes a default it reads at the function's
                        // declaration only to a function called by name; a type's own is its
                        // constant.
                        kept_default: label.default_value.is_some(),
                        default_value: label.default_value,
                        optional: label.optional,
                        passing: label.passing,
                    })
            })
            .collect()
    }
}

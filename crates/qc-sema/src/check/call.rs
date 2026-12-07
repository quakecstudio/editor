// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseFunctionCall, QCC_PR_GenerateFunctionCallRef

//! Calls as FTEQCC checks them (FTEF-32): the callee, the intrinsics a function with no
//! parameters stands for, each argument cast to its parameter's type, too many and too few
//! arguments, default values, and `out` arguments.

use qc_diag::{Code, Span};
use qc_progs::Op;
use qc_syntax::ast::{self, AstNode as _};

use crate::DefKind;
use crate::check::assign::{lexed_string, string_bytes};
use crate::check::constant::Constant;
use crate::check::emulate::conversion_opcodes;
use crate::check::etype::Etype;
use crate::check::expr::{Checked, Checker, Fatal};
use crate::check::fold;
use crate::check::reference::expected_after;
use crate::check::term::string_immediate;
use crate::check::{
    Constness, CvarValue, ParamFacts, PathList, RefStore, Reference, Sym, Value, converts,
};
use crate::file_lists::Naming;
use crate::ir;
use crate::tree;
use crate::ty::{FunctionType, ParamLabels, Passing, SimpleType, Type, VarargFloats};
use crate::{MAX_PARMS, VECTOR_WORDS, VECTOR_WORDS_FLOAT, VECTOR_WORDS_INT};
use qc_syntax::c_scalar::CScalar;

/// `MAX_PARMS + MAX_EXTRA_PARMS`: the most arguments a call may pass.
const MAX_ARGUMENTS: usize = 136;
/// The parameters `OP_CALL1H` to `OP_CALL8H` take as their own operands (FTEF-32.19).
pub(super) const REGISTER_PARMS: usize = 2;

impl Checker<'_> {
    /// FTEF-32: the call `call`.
    #[expect(
        clippy::too_many_lines,
        reason = "one pass over QCC_PR_ParseFunctionCall's steps, read in its order"
    )]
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
        // FTEF-32.8: a call's value is no callee; the expression ends before the `(`.
        if let Some(ast::Expr::Call(inner)) = call.callee() {
            let value = self.call(&inner)?;
            let expected = expected_after(call.syntax());
            let message = format!("expected {expected}, found (");
            if self.pending.is_none() {
                self.pending = Some((message, span));
            }
            return Ok(value);
        }
        let callee = self.expr_of(call.callee())?;
        let callee_span = call.callee().map_or(span, |c| c.syntax().span());
        // FTEF-17.22: an intrinsic's global is made where its name is read, before its arguments.
        if let Some(def) = callee.sym.def()
            && !self.global
            && self.env.definition(def).is_some_and(|d| {
                d.generated && d.kind == DefKind::Global && matches!(d.ty, Type::Function(_))
            })
        {
            let at = self.next_made();
            self.effects
                .push((at, ir::Effect::Make(ir::Name::Def(def, 0))));
        }
        // A method's call is made with its object as `self` (`newself`), a member function named
        // bare in another with `this`. A non-virtual one names its definition, `CLASS::name`
        // (`QCC_RefToDef`), where a field's read, a virtual method's included, is a temporary
        // named by its type (FTEF-32.11).
        let member_def = match &callee.reference {
            Reference::Field(field) => field.def,
            _ => callee.sym.def(),
        };
        let member = member_def
            .and_then(|def| self.env.definition(def))
            .and_then(|d| Some((d.member_of?, d)));
        let method = member.is_some();
        let method_name = match &callee.reference {
            Reference::Field(field) if field.field.contains("::") => Some(field.field.clone()),
            _ => member
                .filter(|(_, d)| d.kind != DefKind::Field)
                .and_then(|(class, d)| {
                    Some(format!("{}::{}", self.env.definition(class)?.name, d.name))
                }),
        };
        // FTEF-15.11: in a `__wrap` body `prior`, which no definition names, is the function it
        // wraps, of the function's own type.
        let prior = match call.callee() {
            Some(ast::Expr::Name(name)) => name.name().is_some_and(|token| {
                token.text_lossless() == "prior" && self.env.reference(token.span().start).is_none()
            }),
            _ => false,
        };
        // FTEF-9.26: a method called through an object is called with the object as `self`; a
        // nonvirtual one is its function `CLASS::NAME`, no field read.
        let self_def = self.env.helper("self");
        let newself = match (&callee.reference, member) {
            // `if (newself.ofs != self.ofs || newself.sym != self.sym)`: `this`'s alias is
            // another symbol than `self`.
            (Reference::Field(field), Some(_)) => self
                .copied(field.entity, field.entity_call)
                .filter(|&object| {
                    field.object == super::Object::ThisAlias
                        || self_def.is_none_or(|def| object != ir::Name::Def(def, 0))
                }),
            _ => None,
        };
        // The callee's node names `self` as its helper when the call swaps it.
        if let (Some(_), Some(this)) = (newself, self_def) {
            self.tree.set_helper(callee_span, this);
        }
        let nonvirtual = member
            .filter(|(_, d)| d.kind == DefKind::Function)
            .map(|_| ());
        let mut func = match (self.function.own.clone().filter(|_| prior), member_def) {
            (Some(own), _) => Value::of(Type::Function(own.into())),
            (None, Some(def)) if nonvirtual.is_some() => {
                let ty = self
                    .env
                    .definition(def)
                    .map_or(Type::Unknown, |d| d.ty.clone());
                Value {
                    sym: Sym::Def(def, true, 0),
                    ..Value::of(ty)
                }
            }
            (None, _) => {
                let read = self.read(callee, callee_span)?;
                // FTEF-9.18: a scoped call of a virtual member, `super::m()` or `CLASS::m()`,
                // names its function `CLASS::NAME`, not the member's field.
                match read.sym {
                    Sym::Def(member, _, 0) => match self.env.virtual_function(member) {
                        Some(function) => Value {
                            sym: Sym::Def(function, true, 0),
                            ..read
                        },
                        None => read,
                    },
                    _ => read,
                }
            }
        };
        if method_name.is_some() {
            func.name = method_name;
        }
        if func.ty == Type::Unknown {
            for arg in &args {
                self.value(Some(arg.clone()))?;
            }
            return Ok(Value::unknown());
        }
        let function = match self.env.shape(&func.ty).map(|shape| shape.etype) {
            // FTEF-7.6: a value of a typedef'd function type is called as that type.
            Some(Etype::Function | Etype::Variant) => match self.env.unaliased(&func.ty) {
                Type::Function(function) => Some(function.as_ref().clone()),
                _ if !self.global => Some(FunctionType::variant_call()),
                _ => None,
            },
            Some(_) => return self.fatal(Code::E0256, callee_span, "not a function".to_owned()),
            None => None,
        };
        let name = func.label();
        // The function's own definition's parameters, else its type's (`QCC_typeparam_s`), a
        // struct's function member's included.
        let params = func
            .sym
            .def()
            .filter(|&def| self.env.definition(def).is_some_and(|d| d.ty.is_function()))
            .and_then(|def| self.env.params(def))
            .unwrap_or_else(|| {
                function
                    .as_ref()
                    .map_or_else(Vec::new, FunctionType::call_params)
            });
        let Some(function) = function else {
            // A `variant` takes any arguments, and no argument left empty (FTEF-32.9).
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
            return Ok(Value::of(Type::Named("__variant".into())));
        };
        // `!t->num_parms`, which counts no `...` (FTEF-32.10).
        if !method && function.params.is_empty() {
            if name == "spawn"
                && let Some(list) = call.args()
                && let Some(value) = self.spawn(&list, &args, span)?
            {
                return Ok(value);
            }
            if let Some(value) = self.intrinsic(&name, &args, written, call)? {
                return Ok(value);
            }
        }
        let slots = call.args().map_or_default(|list| list.slots());
        let mut passed = Vec::new();
        // FTE-18.11: a field argument is loaded straight into its slot after every argument is
        // read, so its load is held back from the generated statements until then.
        let mut field_loads: Vec<FieldLoad> = Vec::new();
        let mut values = Vec::new();
        for (at, slot) in slots.iter().enumerate() {
            let Some(arg) = slot else {
                if at >= MAX_ARGUMENTS {
                    let message = format!("More than {MAX_ARGUMENTS} parameters");
                    return self.fatal(Code::E0338, span, message);
                }
                let value = self.implicit_argument(&function, &params, at, &slots, span)?;
                let empty = tree::Kind::Expr(tree::Expr::Empty);
                self.tree.leaf(empty, span, tree::Typed::default());
                passed.push(None);
                values.push(value);
                continue;
            };
            let arg_span = arg.syntax().span();
            if at >= MAX_ARGUMENTS {
                let message = format!("More than {MAX_ARGUMENTS} parameters");
                return self.fatal(Code::E0338, arg_span, message);
            }
            let reference = self.expr(arg)?;
            let extra = function.variadic;
            if extra && at >= usize::from(MAX_PARMS) {
                let message = format!("More than {MAX_PARMS} parameters on varargs function");
                self.env.report(Code::W0251, arg_span, message);
            } else if !extra && at >= function.params.len() {
                let message = format!(
                    "too many parameters on call to {name}, argument {} will be ignored",
                    reference.ref_name()
                );
                self.env.report(Code::W0252, arg_span, message);
            }
            // FTEF-32.24: `__out args do not actually need to pass anything`: not read.
            if params.get(at).is_some_and(|p| p.passing == Passing::Out) {
                values.push(Value::of(reference.ty.clone()));
                passed.push(Some(reference));
                self.end_of_construct()?;
                continue;
            }
            let mark = self.generated.len();
            let mut value = self.read(reference.clone(), arg_span)?;
            let mut continue_after_conversion = false;
            if let Reference::Field(field) = &reference.reference {
                // A struct's loads are held back as one field's is, each to its slot's word,
                // which is not followed.
                if matches!(
                    self.etype_of(&reference.ty),
                    Some(Etype::Struct | Etype::Union)
                ) {
                    self.followed = false;
                }
                let load = self.generated.split_off(mark.min(self.generated.len()));
                // FTE-18.13: an entity that is a call's value stays referenced until the field is
                // loaded, so a later call's clobber copies it first.
                if let Some(call) = field.entity_call {
                    self.live_return = Some(1);
                    self.live_call = Some(call);
                }
                field_loads.push(FieldLoad {
                    slot: at,
                    load,
                    entity_call: field.entity_call,
                });
            } else if matches!(
                reference.reference,
                Reference::Element(_)
                    | Reference::Pointer(_)
                    | Reference::ArrayHead(_)
                    | Reference::Character(_)
            ) && !self.global
                && self.generated.len() > mark
                && let Some(load) = self.generated.last().copied()
                && held_load(load.op)
                && value.made.is_some()
                && load.c == value.made.map(ir::Name::Made)
            {
                // FTEF-32.29: an array's element at an index no constant, what a pointer
                // points at, and the address an array named bare is passed as, are made as
                // the arguments are stored, after `self` is set, as a field is loaded: the
                // index is read and checked where it is written, the `OP_LOADA_*`,
                // `OP_LOADP_*` or `OP_GLOBALADDRESS` held back.
                self.generated.pop();
                field_loads.push(FieldLoad {
                    slot: at,
                    load: vec![load],
                    entity_call: None,
                });
            }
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
                let held = field_loads.last().is_some_and(|field| field.slot == at);
                match ftoi.filter(|_| held && !self.global) {
                    Some(ftoi) => {
                        let field = field_loads.pop();
                        value = self.ftoi_field(field, ftoi, param);
                        continue_after_conversion = true;
                    }
                    None => {
                        let converted = match (self.etype_of(&value.ty), self.etype_of(param)) {
                            (Some(from), Some(to)) => converts(from, to),
                            _ => true,
                        };
                        // A field whose type is not the parameter's is read where it is
                        // written, as any value is, by its own type's load, and its value
                        // cast (`else if (p && typecmp(e->cast, p)) e = QCC_PR_BuildRef(...,
                        // QCC_EvaluateCast(QCC_RefToDef(e, true), p, true), ...)`): its held
                        // load goes back where it was, a class's entity passed as an `entity`
                        // by `OP_LOAD_ENT` among them (FTEF-32.28).
                        if held
                            && !self.global
                            && let Some(field) = field_loads.pop()
                        {
                            self.generated.extend(field.load);
                            // The load reads the call's entity, which no later call keeps.
                            if field.entity_call.is_some() && self.live_call == field.entity_call {
                                self.live_return = None;
                                self.live_call = None;
                            }
                        } else if converted && matches!(reference.reference, Reference::Field(_)) {
                            self.followed = false;
                        }
                    }
                }
                if !continue_after_conversion {
                    value = self.cast_to(&value, param, arg_span)?;
                }
            }
            // FTEF-21.37: `if (!p && e->cast->type == ev_float && t->vargtodouble)`: a float past
            // the parameters is cast to a double, a held field's load put back where it is read.
            if function.params.get(at).is_none()
                && function.varargs == VarargFloats::Doubles
                && self.etype_of(&value.ty) == Some(Etype::Float)
            {
                if !self.global
                    && field_loads.last().is_some_and(|field| field.slot == at)
                    && let Some(field) = field_loads.pop()
                {
                    self.generated.extend(field.load);
                }
                let double = Type::Named(CScalar::Double.name().into());
                value = self.cast_to(&value, &double, arg_span)?;
            }
            // A field argument of a call's entity stays referenced across later calls, which
            // the body does not follow (FTE-18.13).
            passed.push(Some(reference));
            self.record_call_path(&name, at, arg);
            values.push(value);
            self.end_of_construct()?;
        }
        let mut count = slots.len();
        while count < params.len()
            && params
                .get(count)
                .is_some_and(|p| p.has_default && !p.optional)
        {
            count = count.saturating_add(1);
        }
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
        // FTEF-32.32: a call of a constant's value is folded before the arguments are checked.
        // The arguments are read as they are passed, cast to their parameters' types.
        let floats = passed.iter().zip(&values).all(|(reference, value)| {
            reference.is_some() && value.ty == Type::Simple(SimpleType::Float)
        });
        // FTEF-32.17: only an argument read directly (`REF_GLOBAL`) is folded, which one cast
        // to its parameter's type is.
        let direct: Vec<Option<&Value>> = passed
            .iter()
            .zip(&values)
            .map(|(reference, value)| match reference {
                Some(r) if r.reference != Reference::Global && r.ty == value.ty => None,
                Some(_) | None => Some(value),
            })
            .collect();
        let constants: Vec<_> = direct
            .iter()
            .map(|value| value.and_then(Value::known))
            .collect();
        if let Some(folded) = fold::builtin_call(&name, &constants, floats) {
            return Ok(Value::constant(folded));
        }
        // FTEF-32.32: `strlen` and `stof` of a string constant.
        if let [Some(value)] = direct.as_slice()
            && value.known().is_some()
            && let Some(folded) = self
                .constant_string(value, span)
                .and_then(|bytes| fold::string_call(&name, &bytes))
        {
            return Ok(Value::constant(folded));
        }
        self.verify_arguments(&name, &values, span);
        self.generate_call(&values, span);
        let callee = if prior {
            Some(ir::Name::Prior)
        } else {
            func.name()
        };
        // FTE-18.7, FTE-18.8: the parameters the code generator passes, each after the arguments
        // that takes a default it keeps.
        let mut passed_count = slots.len();
        while passed_count < params.len()
            && params
                .get(passed_count)
                .is_some_and(|p| p.kept_default && !p.optional)
        {
            passed_count = passed_count.saturating_add(1);
        }
        // FTE-18.7: an empty slot is given its parameter's default.
        let defaulted: Vec<bool> = passed.iter().map(Option::is_none).collect();
        let unpassed: Vec<bool> = params.iter().map(|p| p.passing == Passing::Out).collect();
        let kept = self.call_statements(
            (&function, &params),
            passed_count,
            (callee, &values, &defaulted, &unpassed),
            (newself, &field_loads, None),
            span,
        );
        let call = self.last_made();
        // `self` restored from where it was kept.
        if let (Some(kept), Some(this)) = (kept, self_def) {
            self.generated.push(ir::BodyStatement {
                a: Some(ir::Name::Made(kept)),
                b: Some(ir::Name::Def(this, 0)),
                ..ir::BodyStatement::bare(Op::StoreEnt)
            });
        }
        // The call's value is live from here (`retval = QCC_GetAliasTemp(def_ret)` before the
        // outs), so a store back that calls copies it out of the return global first.
        let words = self.env.layout(&function.ret).map_or(1, |l| l.words);
        if !self.global && words > 0 && function.ret != Type::Simple(SimpleType::Void) {
            self.live_return = Some(words);
            self.live_call = call;
        }
        // FTEF-32.24: `out` arguments are stored back after the call, each from its parameter's
        // slot (`QCC_StoreSRefToRef(arglist[i], d, false, false)`), a slot for each three words
        // of the parameters before it (`parm += (func.cast->params[i].type->size+2)/3`).
        let mut slot: u32 = 0;
        for (at, (reference, param)) in passed.iter().zip(&params).enumerate() {
            let held = slot;
            let words = function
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
            // An out parameter in a slot from the ninth on is not followed: FTEQCC reads it
            // past the eight slots (`d.sym = &def_parms[parm]` with no `$parmN`).
            if slot > u32::from(MAX_PARMS) && !self.global {
                self.followed = false;
                continue;
            }
            if reference.readonly {
                let message = "Unable to write to read-only out argument".to_owned();
                self.env.report(Code::E0339, span, message);
                continue;
            }
            let returned = Value {
                parameter: u8::try_from(held).ok(),
                ..Value::of(reference.ty.clone())
            };
            // FTEF-32.25: one of more than a vector's words comes back a piece from each slot,
            // to a definition's words.
            let pieces = self
                .passed_in_pieces(&reference.ty, span)
                .filter(|_| !self.global);
            if let Some(pieces) = pieces {
                // FTEF-6.34: to an entity's field, its pieces from the slots' words.
                if matches!(reference.reference, Reference::Field(_)) {
                    self.field_store(reference, &returned, &reference.ty, span);
                    continue;
                }
                // A definition's words, or those of its element at a constant index.
                let to = match &reference.reference {
                    Reference::Global => reference
                        .name()
                        .filter(|name| matches!(name, ir::Name::Def(..))),
                    Reference::Element(element) if !element.vector => {
                        reference.definition_place().and_then(|place| place.word())
                    }
                    _ => None,
                };
                match (to, usize::try_from(held)) {
                    (Some(to), Ok(held)) => {
                        for (op, word) in pieces {
                            self.generated.push(ir::BodyStatement {
                                a: Checker::slot_word(held, word),
                                b: to.word(word),
                                ..ir::BodyStatement::bare(op)
                            });
                        }
                    }
                    _ => self.followed = false,
                }
                continue;
            }
            let ty = reference.ty.clone();
            self.store_to_ref(reference, &returned, (&ty, RefStore::Updated(None)), span)?;
        }
        // FTEF-29.15: the value is an alias of `def_ret`, which may be assigned to, unless a
        // return larger than a vector is read back into a temporary.
        Ok(Value {
            returned: true,
            call,
            readonly: self.is_large(&function.ret),
            ..Value::of(function.ret.clone())
        })
    }

    /// FTEF-32.9: an argument left empty where no parameter takes it: the expression read
    /// there is missing, before the `,` or the `)` after the place `at` of `slots`.
    fn missing_argument(&mut self, at: usize, slots: &[Option<ast::Expr>], span: Span) -> Checked {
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
    fn implicit_argument(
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

    /// QC-18.3, FTE-18.9, FTE-18.11, FTE-18.12: the statements a call of `function` generates
    /// in a function: each field argument loaded into its slot, then each other argument a
    /// parameter takes stored to its slot by its size, `STORE_V` for three words or a variant's
    /// and `STORE_F` for one, the first folded into the statement that made it, then each
    /// default a parameter takes, then `CALLn` of the callee; its value the return global.
    /// FTEF-9.26: called with `newself`, the object a method is called through when it is not
    /// `self`, `self` is kept and set to it first; the temporary that kept it is returned, for
    /// `self` to be restored from after the call. `kept_value` is the argument whose value is
    /// read again after the call, an accessor's store's (FTEF-10.14); an argument of `unpassed`
    /// is an `__out` parameter's, which nothing is passed for (FTEF-32.24).
    pub(super) fn call_statements(
        &mut self,
        (function, params): (&FunctionType, &[ParamFacts]),
        count: usize,
        (callee, values, defaulted, unpassed): (Option<ir::Name>, &[Value], &[bool], &[bool]),
        (newself, field_loads, kept_value): (Option<ir::Name>, &[FieldLoad], Option<usize>),
        span: Span,
    ) -> Option<u32> {
        // The arguments written and each parameter after them that takes its default
        // (FTE-18.7), of which a parameter takes its own.
        let count = count.max(values.len());
        // Every argument written is passed, one past the parameters too, which FTEQCC only
        // warns of ("too many parameters on call to %s, argument %s will be ignored") and
        // then stores and counts as any other (FTEF-32.31).
        let passed = if function.variadic {
            count
        } else {
            count.min(function.params.len()).max(values.len())
        };
        // In a function, the statements of the call: each argument a parameter takes stored to
        // its slot unless the statement before made it (FTE-18.12), then the call.
        if self.global {
            return None;
        }
        let (wide, slot_of, slots) = self.argument_slots(values, passed, unpassed);
        let slot_at = |at: usize| slot_of.get(at).copied().unwrap_or(at);
        // FTEF-9.26: an argument that names `self` names the kept one.
        let kept = self.keep_self(newself);
        let renamed = |name: Option<ir::Name>| match (name, kept) {
            (Some(ir::Name::Def(def, 0)), Some((this, kept))) if def == this => {
                Some(ir::Name::Made(kept))
            }
            _ => name,
        };
        // FTEF-32.19: on a target with `OP_CALL1H` the first two parameters of at most three
        // words are the call's own operands, read where they are, with no store.
        let registers = self.env.target_at(span.start).valid(Op::Call1h);
        let mut operands: [Option<ir::Name>; REGISTER_PARMS] = [None; REGISTER_PARMS];
        // `copyop[2] = OP_LOAD_V; copyop[0] = OP_LOAD_F;`: by the field's size, not its type.
        for field in field_loads.iter().filter(|field| field.slot < passed) {
            let register = registers
                .then(|| operands.get_mut(slot_at(field.slot)))
                .flatten();
            let slot = match &register {
                // The field is loaded to a value of its own, which the call reads.
                Some(_) => {
                    let last = field.load.len().saturating_sub(1);
                    u32::try_from(self.generated.len().saturating_add(last))
                        .ok()
                        .map(ir::Name::Made)
                }
                None => u8::try_from(slot_at(field.slot))
                    .ok()
                    .map(ir::Name::Parameter),
            };
            let in_register = register.is_some();
            if let Some(register) = register {
                *register = slot;
            }
            // The entity read, a copy of a call's value when a later call copied it.
            let by_size: Vec<ir::BodyStatement> = field
                .load
                .iter()
                .map(|&s| ir::BodyStatement {
                    // A register's is the field's own load, `QCC_RefToDef` (FTEF-32.19); a
                    // slot's is by its size, on any target (FTE-18.11).
                    op: if in_register { s.op } else { slot_load(s.op) },
                    a: renamed(self.copied(s.a, field.entity_call)),
                    c: slot,
                    ..s
                })
                .collect();
            self.generated.extend(by_size);
            // The load reads the entity, which is no longer referenced after it.
            if field.entity_call.is_some() && self.live_call == field.entity_call {
                self.live_return = None;
                self.live_call = None;
            }
        }
        // FTE-18.12: only the first store can fold, into the statement that made its
        // value; every later one follows a store or a load.
        // The stores of `self` a method's call makes follow the arguments' statements too, so
        // no store folds past them (FTEF-9.26).
        let mut first = kept.is_none() && field_loads.iter().all(|field| field.slot >= passed);
        // FTEF-32.25: an argument in pieces is copied as it is read, before the others are
        // stored.
        for (at, value) in values.iter().take(passed).enumerate() {
            let pieces = wide.get(at).copied().flatten();
            if let Some(words) = pieces.filter(|_| !unpassed.get(at).copied().unwrap_or(false)) {
                let from = renamed(self.name_of(value));
                let registers = registers.then_some(&mut operands);
                self.wide_argument(from, words, slot_at(at), registers, span);
                first = false;
            }
        }
        for (at, value) in values.iter().take(passed).enumerate() {
            let slot = slot_at(at);
            if unpassed.get(at).copied().unwrap_or(false) {
                // `args[parm++].ref = nullsref;`: an operand of the call's is written as none.
                if let Some(register) = registers.then(|| operands.get_mut(slot)).flatten() {
                    *register = Some(ir::Name::Count(0));
                }
                continue;
            }
            // FTEF-10.14: the value an accessor's store was given stays readable after the
            // call, so a call's value is copied out of the return global before it.
            if value.returned && kept_value != Some(at) {
                self.live_return = None;
            }
            if field_loads.iter().any(|field| field.slot == at) {
                continue;
            }
            if wide.get(at).copied().flatten().is_some() {
                continue;
            }
            let words = self.env.layout(&value.ty).map_or(1, |l| l.words);
            if let Some(register) = registers.then(|| operands.get_mut(slot)).flatten() {
                *register = if defaulted.get(at).copied().unwrap_or(false) {
                    u8::try_from(at).ok().map(ir::Name::Default)
                } else {
                    renamed(self.name_of(value))
                };
                continue;
            }
            let store = if function.is_variant_parameter(at) {
                Op::StoreV
            } else {
                self.argument_store(words, span)
            };
            let folded = first && value.temp.is_some() && value.temp == self.last_temp;
            first = false;
            if folded {
                let slot = u8::try_from(slot).ok().map(ir::Name::Parameter);
                self.fold_into(value, slot);
            }
            if !folded {
                // An empty slot's value is its parameter's default, which the code generator
                // reads (FTE-18.7).
                let from = if defaulted.get(at).copied().unwrap_or(false) {
                    params.get(at).and_then(|param| param.default_name(at))
                } else {
                    // FTEF-27.21: a constant 0 is read from a zero of the store's size.
                    renamed(self.store_source(store, value))
                };
                self.generated.push(ir::BodyStatement {
                    a: from,
                    b: u8::try_from(slot).ok().map(ir::Name::Parameter),
                    ..ir::BodyStatement::bare(store)
                });
            }
        }
        let after = (values.len()..passed).map(|at| (at, slot_at(at)));
        self.default_arguments(
            (function, params),
            after,
            registers.then_some(&mut operands),
        );
        let call = if registers {
            Op::CALLS_BY_OPERANDS
        } else {
            Op::CALLS
        };
        // The call's count is its slots, more than its arguments where one took several, and
        // at most eight: the slots after them are `$parmN` globals (FTE-18.6).
        let count = slots.min(usize::from(MAX_PARMS));
        if let Some(&call) = call.get(count) {
            // The opcode chosen, which the call's node records.
            self.opcodes.insert((span.start, span.end), call);
            self.clobber_return();
            let [b, c] = operands;
            self.generated.push(ir::BodyStatement {
                a: callee,
                b,
                c,
                ..ir::BodyStatement::bare(call)
            });
            self.last_temp = None;
        }
        kept.map(|(_, kept)| kept)
    }

    /// FTE-18.7: each parameter of `function` after the arguments that takes its default,
    /// `after` its place and its slot, is stored it, named as the default, which the code
    /// generator reads; which defaults it keeps under autoprototyping (FTE-18.8) the model
    /// does not know. One whose slot is one of the call's operands, `registers`, is read
    /// where it is.
    fn default_arguments(
        &mut self,
        (function, params): (&FunctionType, &[ParamFacts]),
        after: impl Iterator<Item = (usize, usize)>,
        mut registers: Option<&mut [Option<ir::Name>; REGISTER_PARMS]>,
    ) {
        for (at, slot) in after {
            let words = function
                .params
                .get(at)
                .and_then(|param| self.env.layout(param))
                .map_or(1, |l| l.words);
            let vector = words == VECTOR_WORDS || function.is_variant_parameter(at);
            let default = params.get(at).and_then(|param| param.default_name(at));
            let register = registers
                .as_mut()
                .and_then(|operands| operands.get_mut(slot));
            if let Some(register) = register {
                *register = default;
                continue;
            }
            self.generated.push(ir::BodyStatement {
                a: default,
                b: u8::try_from(slot).ok().map(ir::Name::Parameter),
                ..ir::BodyStatement::bare(if vector { Op::StoreV } else { Op::StoreF })
            });
        }
    }

    /// FTEF-9.26: `oself = self; self = object;` before a call through `object`, an object
    /// that is not `self`: `self`'s definition and the statement that kept it, from which it
    /// is restored after the call (`arglist[i]->base = oself`).
    fn keep_self(&mut self, object: Option<ir::Name>) -> Option<(crate::DefId, u32)> {
        let (object, this) = (object?, self.env.helper("self")?);
        let kept = self.next_made();
        self.generated.push(ir::BodyStatement {
            a: Some(ir::Name::Def(this, 0)),
            b: Some(ir::Name::Made(kept)),
            ..ir::BodyStatement::bare(Op::StoreEnt)
        });
        self.generated.push(ir::BodyStatement {
            a: Some(object),
            b: Some(ir::Name::Def(this, 0)),
            ..ir::BodyStatement::bare(Op::StoreEnt)
        });
        Some((this, kept))
    }

    /// FTEF-32.25: for the first `passed` of the arguments `values`, the words of each that
    /// is passed in pieces, the parameter slot each starts at, one for an argument and one
    /// for each three words of one in pieces, and the slots they take together.
    ///
    /// FTEF-32.24: an `__out` argument, one of `unpassed`, passes nothing and takes one slot
    /// whatever its words.
    fn argument_slots(
        &self,
        values: &[Value],
        passed: usize,
        unpassed: &[bool],
    ) -> (Vec<Option<u32>>, Vec<usize>, usize) {
        let wide: Vec<Option<u32>> = (0..passed)
            .map(|at| {
                values
                    .get(at)
                    .filter(|_| !unpassed.get(at).copied().unwrap_or(false))
                    .and_then(|value| self.wide_words(&value.ty))
            })
            .collect();
        let mut slot_of: Vec<usize> = Vec::with_capacity(passed);
        let mut slots: usize = 0;
        for words in &wide {
            slot_of.push(slots);
            let taken = words.map_or(1, |words| {
                usize::try_from(words.div_ceil(VECTOR_WORDS)).unwrap_or(1)
            });
            slots = slots.saturating_add(taken);
        }
        (wide, slot_of, slots)
    }

    /// FTEF-32.25: the argument `from` of `words` words copied a piece to a slot from `slot`
    /// on: to a value of its own where the slot is one of the call's operands, `registers`,
    /// which the pieces of the slot are each stored to their word of. One that is no
    /// definition's or statement's words is not followed.
    fn wide_argument(
        &mut self,
        from: Option<ir::Name>,
        words: u32,
        slot: usize,
        mut registers: Option<&mut [Option<ir::Name>; REGISTER_PARMS]>,
        span: Span,
    ) {
        let from = from.filter(|name| matches!(name, ir::Name::Def(..) | ir::Name::Made(_)));
        let Some(from) = from else {
            self.followed = false;
            return;
        };
        // The value a call's operand is, by its slot: the statement it is made at.
        let mut values: [Option<u32>; REGISTER_PARMS] = [None; REGISTER_PARMS];
        for (op, word) in self.pieces(words, span) {
            let at = Checker::slot_of_word(slot, word);
            let within = word.checked_rem(VECTOR_WORDS).unwrap_or(0);
            let to = match registers.as_mut().and_then(|operands| operands.get_mut(at)) {
                Some(register) => {
                    let value = values.get_mut(at).and_then(|value| {
                        if value.is_none() {
                            *value = u32::try_from(self.generated.len()).ok();
                        }
                        *value
                    });
                    // The words of the value left for the slot: a piece of fewer is one of
                    // several that write the value's words.
                    let left = words.saturating_sub(word).min(VECTOR_WORDS);
                    let stored = match op {
                        Op::StoreV => VECTOR_WORDS,
                        Op::StoreI64 => 2,
                        _ => 1,
                    };
                    let whole = within == 0 && stored == left;
                    if within == 0 {
                        *register = value.map(ir::Name::Made);
                        if let Some(value) = value.filter(|_| !whole) {
                            self.effects.push((value, ir::Effect::Block(left)));
                        }
                    }
                    if whole {
                        *register
                    } else {
                        value.map(|value| ir::Name::MadeWord(value, within))
                    }
                }
                None => Checker::slot_word(slot, word),
            };
            self.generated.push(ir::BodyStatement {
                a: from.word(word),
                b: to,
                ..ir::BodyStatement::bare(op)
            });
        }
        self.last_temp = None;
    }

    /// FTEF-32.27: `QCC_PR_GenerateFunctionCallRef`'s store of an argument of `words` words to
    /// its slot, by its size: `OP_STORE_V` for three, for two `OP_STORE_I64` or else
    /// `OP_STORE_V` (`else if (args[i].ref.cast->size == 2) ...
    /// QCC_OPCodeValid(&pr_opcodes[OP_STORE_I64])?OP_STORE_I64:OP_STORE_V`), and `OP_STORE_F`
    /// for one.
    pub(super) fn argument_store(&self, words: u32, span: Span) -> Op {
        match words {
            VECTOR_WORDS => Op::StoreV,
            2 if self.env.target_at(span.start).valid(Op::StoreI64) => Op::StoreI64,
            2 => Op::StoreV,
            _ => Op::StoreF,
        }
    }

    /// The slot the word `word` of a value passed from the slot `first` on falls in, three
    /// words to a slot.
    fn slot_of_word(first: usize, word: u32) -> usize {
        let slots = word.checked_div(VECTOR_WORDS).unwrap_or(0);
        usize::try_from(slots).map_or(first, |slots| first.saturating_add(slots))
    }

    /// The word `word` of a value passed from the slot `first` on: its slot's first word, or
    /// the word of the slot it falls in (FTEF-32.25).
    pub(super) fn slot_word(first: usize, word: u32) -> Option<ir::Name> {
        let within = word.checked_rem(VECTOR_WORDS).unwrap_or(0);
        u8::try_from(Checker::slot_of_word(first, word))
            .ok()
            .map(ir::Name::Parameter)
            .and_then(|name| name.word(within))
    }

    /// The pieces a value of type `ty` is passed and stored back in when it is more
    /// statements than one, with its words: a struct or union of more than a vector's words
    /// (FTEF-32.25), or a type copied by its size whose copy is more pieces than one on this
    /// target, two words with no `OP_STORE_I64` (FTEF-2.13).
    pub(super) fn passed_in_pieces(&self, ty: &Type, span: Span) -> Option<Vec<(Op, u32)>> {
        let words = self.copied_by_size(ty)?;
        let pieces = self.pieces(words, span);
        (pieces.len() > 1).then_some(pieces)
    }

    /// FTEF-32.25, FTEF-19.78: the value an array's setter stores, a struct `from` of `words`
    /// words, copied to its slots, the setter's second parameter's on.
    pub(super) fn setter_argument(
        &mut self,
        from: Option<ir::Name>,
        words: u32,
        registers: Option<&mut [Option<ir::Name>; REGISTER_PARMS]>,
        span: Span,
    ) {
        self.wide_argument(from, words, SETTER_VALUE_SLOT, registers, span);
    }

    /// FTEF-32.25: the words of `ty` when it is a struct or union of more than a vector's,
    /// which is passed and stored back in pieces, a parameter's slot for each three words.
    pub(super) fn wide_words(&self, ty: &Type) -> Option<u32> {
        let aggregate = matches!(self.etype_of(ty), Some(Etype::Struct | Etype::Union));
        self.env
            .layout(ty)
            .map(|layout| layout.words)
            .filter(|&words| aggregate && words > VECTOR_WORDS)
    }

    /// FTEF-32.25: the pieces a value of `words` words is copied in, each its opcode and the
    /// word it starts at: three words by `OP_STORE_V`, and what is left by `OP_STORE_I64` for
    /// two on a target with it, else a word at a time by `OP_STORE_F` (`asz = 3-(ofs%3)`,
    /// lowered while the target has no opcode of the size).
    pub(super) fn pieces(&self, words: u32, span: Span) -> Vec<(Op, u32)> {
        self.env.target_at(span.start).store_pieces(words)
    }

    /// `random()`, `random(scale)` and `random(low, high)`: each argument made a float, of
    /// which another type is "type mismatch on parm N".
    fn random(&mut self, args: &[ast::Expr], call: &ast::CallExpr) -> Checked {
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
        let callee = match call.callee() {
            Some(ast::Expr::Name(name)) => name
                .name()
                .and_then(|token| self.env.reference(token.span().start))
                .map(|def| ir::Name::Def(def, 0)),
            _ => None,
        };
        self.random_statements(callee, &values, span)
    }

    /// FTEF-27.26: `randomv()`, `randomv(scale)` and `randomv(low, high)`, each argument a
    /// vector as it is, with no conversion. Where the target has no `OP_RANDV0` the function is
    /// called three times, each value written to a word of the return global, the last word
    /// first, multiplied by that word of the scale, `high - low` for two arguments, and `low`
    /// then added: the value is the return global's, or the sum's.
    fn randomv(&mut self, args: &[ast::Expr], call: &ast::CallExpr) -> Checked {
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
        let (op, a, b) = match values.as_slice() {
            [] => (Op::Randv0, None, None),
            [scale] => (Op::Randv1, scale.name(), None),
            [low, high, ..] => (Op::Randv2, low.name(), high.name()),
        };
        // The opcode of its arguments, which the call's node records, the target's or not.
        self.opcodes.insert((span.start, span.end), op);
        if target.valid(Op::Randv0) {
            if matches!(
                target.format(),
                qc_progs::TargetFormat::Hexen2 | qc_progs::TargetFormat::Uhexen2
            ) {
                return Ok(self.random_to_return(op, (a, b), &values, vector, VECTOR_WORDS));
            }
            let temp = self.env.temps().take(VECTOR_WORDS);
            let made = self.push_made(op, a, b);
            for value in values.iter().rev() {
                if let Some(offset) = value.temp {
                    self.env.temps().free(offset);
                }
                self.read_returned(value);
            }
            self.last_temp = Some(temp);
            return Ok(Value {
                made,
                temp: Some(temp),
                ..vector
            });
        }
        let callee = match call.callee() {
            Some(ast::Expr::Name(name)) => name
                .name()
                .and_then(|token| self.env.reference(token.span().start))
                .map(|def| ir::Name::Def(def, 0)),
            _ => None,
        };
        let (low, scale) = match values.as_slice() {
            [] => (None, None),
            [scale] => (None, Some(scale.name())),
            [low, high, ..] => {
                let range = match (high.known(), low.known()) {
                    (Some(_), Some(_)) => self.emit(Op::SubV, high, low, span)?.name(),
                    _ => self
                        .push_made(Op::SubV, high.name(), low.name())
                        .map(ir::Name::Made),
                };
                (Some(low.name()), Some(range))
            }
        };
        if callee.is_none() || scale == Some(None) || low == Some(None) {
            self.followed = false;
        }
        self.clobber_return();
        let mut called = None;
        for word in (0..VECTOR_WORDS).rev() {
            called = u32::try_from(self.generated.len()).ok();
            self.generated.push(ir::BodyStatement {
                a: callee,
                ..ir::BodyStatement::bare(Op::Call0)
            });
            let to = ir::Name::Return.word(word);
            match scale.flatten() {
                Some(scale) => self.generated.push(ir::BodyStatement {
                    a: Some(ir::Name::Return),
                    b: scale.word(word),
                    c: to,
                    ..ir::BodyStatement::bare(Op::MulF)
                }),
                None if word > 0 => self.generated.push(ir::BodyStatement {
                    a: Some(ir::Name::Return),
                    b: to,
                    ..ir::BodyStatement::bare(Op::StoreF)
                }),
                None => {}
            }
        }
        for value in values.iter().rev() {
            self.read_returned(value);
        }
        self.last_temp = None;
        let Some(low) = low.flatten() else {
            self.live_return = Some(VECTOR_WORDS);
            self.live_call = called;
            return Ok(Value {
                returned: true,
                call: called,
                ..vector
            });
        };
        let made = self.push_made(Op::AddV, Some(ir::Name::Return), Some(low));
        let temp = self.env.temps().take(VECTOR_WORDS);
        self.last_temp = Some(temp);
        Ok(Value {
            made,
            temp: Some(temp),
            ..vector
        })
    }

    /// The statements of `random` of `callee` with the arguments `args` in a function: the
    /// call of the builtin, then its value scaled, `* scale` for one argument and
    /// `low + (high - low) * value` for two; the value, the return global's with none.
    fn random_statements(
        &mut self,
        callee: Option<ir::Name>,
        args: &[Value],
        span: Span,
    ) -> Checked {
        let float = Value {
            returned: args.is_empty(),
            ..Value::of(Type::Simple(SimpleType::Float))
        };
        if self.global {
            return Ok(float);
        }
        // `if (QCC_OPCodeValid(&pr_opcodes[OP_RAND0]))`: the target's own opcode, its value a
        // temporary taken before the arguments' are freed.
        let target = self.env.target_at(span.start);
        if target.valid(Op::Rand0) {
            let (op, a, b) = match args {
                [] => (Op::Rand0, None, None),
                [scale] => (Op::Rand1, scale.name(), None),
                [low, high, ..] => (Op::Rand2, low.name(), high.name()),
            };
            // The target's opcode, which the call's node records.
            self.opcodes.insert((span.start, span.end), op);
            // "hexen2 requires the output be def_ret": the opcode names no result, and the
            // value is the return global's, as a call's is.
            if matches!(
                target.format(),
                qc_progs::TargetFormat::Hexen2 | qc_progs::TargetFormat::Uhexen2
            ) {
                return Ok(self.random_to_return(op, (a, b), args, float, 1));
            }
            let temp = self.env.temps().take(1);
            let made = self.push_made(op, a, b);
            for arg in args.iter().take(2).rev() {
                if let Some(offset) = arg.temp {
                    self.env.temps().free(offset);
                }
                // The opcode reads a call's value, which no later call then copies.
                self.read_returned(arg);
            }
            self.last_temp = Some(temp);
            return Ok(Value {
                made,
                temp: Some(temp),
                returned: false,
                ..float
            });
        }
        // `random` is a call of the function, which the call's node records.
        self.opcodes.insert((span.start, span.end), Op::Call0);
        self.clobber_return();
        self.generated.push(ir::BodyStatement {
            a: callee,
            ..ir::BodyStatement::bare(Op::Call0)
        });
        let call = self.last_made();
        self.last_temp = None;
        let made = match args {
            [] => {
                self.live_return = Some(1);
                self.live_call = call;
                None
            }
            [scale] => self.push_made(Op::MulF, Some(ir::Name::Return), scale.name()),
            [low, high, ..] => {
                // `high - low`, which folds when both are constants (`QCC_PR_StatementFlags`).
                let range = match (high.known(), low.known()) {
                    (Some(_), Some(_)) => self.emit(Op::SubF, high, low, span)?.name(),
                    _ => self
                        .push_made(Op::SubF, high.name(), low.name())
                        .map(ir::Name::Made),
                };
                let scaled = self.push_made(Op::MulF, Some(ir::Name::Return), range);
                self.push_made(Op::AddF, scaled.map(ir::Name::Made), low.name())
            }
        };
        // A scaled value is its last statement's temporary, which a store may fold into.
        let temp = made.map(|_| self.env.temps().take(1));
        if temp.is_some() {
            self.last_temp = temp;
        }
        Ok(Value {
            made,
            call,
            temp,
            ..float
        })
    }

    /// A Hexen II format's `OP_RAND*` or `OP_RANDV*`, `op` of the operands `a` and `b` read
    /// from `args`: "hexen2 requires the output be def_ret", so the return global is clobbered
    /// first (`QCC_ClobberDef(&def_ret)`), the statement names no result, and the value, `of`
    /// with `words` words, is the return global's as a call's is.
    fn random_to_return(
        &mut self,
        op: Op,
        (a, b): (Option<ir::Name>, Option<ir::Name>),
        args: &[Value],
        of: Value,
        words: u32,
    ) -> Value {
        self.clobber_return();
        let made = u32::try_from(self.generated.len()).ok();
        self.generated.push(ir::BodyStatement {
            a,
            b,
            // `out = nullsref;`: the result operand is written as none.
            c: Some(ir::Name::Count(0)),
            ..ir::BodyStatement::bare(op)
        });
        for arg in args.iter().take(2).rev() {
            if let Some(offset) = arg.temp {
                self.env.temps().free(offset);
            }
            self.read_returned(arg);
        }
        self.last_temp = None;
        self.live_return = Some(words);
        self.live_call = made;
        Value {
            returned: true,
            call: made,
            ..of
        }
    }

    /// Generates `op` of `a` and `b` into a value of its own; the statement's index.
    pub(super) fn push_made(
        &mut self,
        op: Op,
        a: Option<ir::Name>,
        b: Option<ir::Name>,
    ) -> Option<u32> {
        let made = u32::try_from(self.generated.len()).ok();
        self.generated.push(ir::BodyStatement {
            a,
            b,
            c: made.map(ir::Name::Made),
            ..ir::BodyStatement::bare(op)
        });
        made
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

    /// The bytes of the string constant `value` is: a literal's, as it was read, or a constant
    /// definition's initial value, read as FTEQCC's lexer reads one string with the flags in
    /// force at `span`, where it is used (FTEF-12.12).
    fn constant_string(&self, value: &Value, span: Span) -> Option<Vec<u8>> {
        if let Some(bytes) = value
            .string
            .and_then(|at| self.strings.get(usize::try_from(at).ok()?))
        {
            return Some(bytes.clone());
        }
        let text = value.text.as_deref()?;
        let flags = self.env.lex_flags_at(span.start);
        lexed_string(format!("\"{text}\"").as_bytes(), flags)
    }

    /// FTEF-32.10: the intrinsics a call of a function with no parameters stands for, by the
    /// function's name: `_`, which takes only a string immediate; `random` and `randomv`, whose
    /// arguments are made floats; `alloca`, whose size is made an integer, rounded up to words and
    /// pushed by `OP_PUSH`, a plain statement; `va_arg`; and
    /// `used_sound`, `used_model`, which take a string immediate. `None` for any other name.
    fn intrinsic(
        &mut self,
        name: &str,
        args: &[ast::Expr],
        written: Option<Type>,
        call: &ast::CallExpr,
    ) -> Result<Option<Value>, Fatal> {
        let value = self.intrinsic_value(name, args, written, call)?;
        // Of the intrinsics only `random`, `randomv`, `_` and `autocvar` are followed statement by
        // statement.
        if value.is_some() && !matches!(name, "random" | "randomv" | "_" | "autocvar") {
            self.followed = false;
        }
        Ok(value)
    }

    /// [`Checker::intrinsic`]'s value, before it is known whether the call was one.
    #[expect(
        clippy::too_many_lines,
        reason = "one match over FTEQCC's intrinsics, in the order QCC_PR_ParseFunctionCall tests them"
    )]
    fn intrinsic_value(
        &mut self,
        name: &str,
        args: &[ast::Expr],
        written: Option<Type>,
        call: &ast::CallExpr,
    ) -> Result<Option<Value>, Fatal> {
        let span = call.syntax().span();
        let string = || Value::of(Type::Simple(SimpleType::String));
        // `QCC_PR_Expression` reads their first argument whatever follows the `(`.
        if args.is_empty() && matches!(name, "alloca" | "used_sound" | "used_model") {
            let message = "\")\" - not a name".to_owned();
            return self.fatal(Code::E0201, span, message).map(Some);
        }
        // `!QCC_PR_CheckToken(")")` takes the `)` of `entnum()` and `autocvar()`, so the call's
        // argument is read from what follows it (FTEF-32.12).
        if args.is_empty() && matches!(name, "entnum" | "autocvar") {
            let message = format!("\"{}\" - not a name", expected_after(call.syntax()));
            return self.fatal(Code::E0201, span, message).map(Some);
        }
        match name {
            "_" => {
                let immediate = args.first().is_some_and(is_string_literal);
                if !immediate {
                    let message = "_() intrinsic accepts only a string immediate".to_owned();
                    return self.fatal(Code::E0340, span, message).map(Some);
                }
                // FTEF-32.22: the value is the `dotranslate_N` global of the literal, no
                // constant.
                let translated = match args.first() {
                    Some(ast::Expr::Literal(literal)) => {
                        let string = self.literal(literal).string;
                        if let Some(index) = string {
                            let start = literal.syntax().span().start;
                            self.translated_at.push((index, start));
                        }
                        string
                    }
                    _ => None,
                };
                Ok(Some(Value {
                    operand: translated
                        .map(|index| ir::Name::Translated(ir::StringIndex::new(index))),
                    ..string()
                }))
            }
            "randomv" => self.randomv(args, call).map(Some),
            "entnum" => {
                // `(e / 1i) / (nextent(world) / 1i)`, by the `nextent` builtin.
                let entity = self.value(args.first().cloned())?;
                let one = Value::constant(Constant::int(1));
                let index = self.emit(qc_progs::Op::DivI, &entity, &one, span)?;
                if !self.env.defines("nextent") {
                    let message = "the nextent builtin is not defined".to_owned();
                    return self.fatal(Code::E0347, span, message).map(Some);
                }
                self.generate_call(std::slice::from_ref(&entity), span);
                let first = Value::of(Type::Simple(SimpleType::Entity));
                let first = self.emit(qc_progs::Op::DivI, &first, &one, span)?;
                let number = self.emit(qc_progs::Op::DivI, &index, &first, span)?;
                Ok(Some(number))
            }
            "random" => self.random(args, call).map(Some),
            "alloca" => {
                if let Some(arg) = args.first() {
                    let size = self.value(Some(arg.clone()))?;
                    let size = self.supplied(&size, &Type::Named("__int32".into()), span)?;
                    let three = Value::constant(Constant::int(VECTOR_WORDS_INT));
                    let four = Value::constant(Constant::int(4));
                    let rounded = self.emit(qc_progs::Op::AddI, &size, &three, span)?;
                    self.emit(qc_progs::Op::DivI, &rounded, &four, span)?;
                }
                // `push_words((sz+3)/4)`, a plain statement.
                self.simple_statement(qc_progs::Op::Push, span)?;
                Ok(Some(Value::of(Type::Pointer(
                    Type::Simple(SimpleType::Void).into(),
                ))))
            }
            "va_arg" | "..." => {
                let index = self.value(args.first().cloned())?;
                let arg_span = args.first().map_or(span, |a| a.syntax().span());
                if index.ty != Type::Unknown {
                    if self.etype_of(&index.ty) == Some(Etype::Float) {
                        let three = Value::constant(Constant::float(VECTOR_WORDS_FLOAT));
                        self.emit(qc_progs::Op::MulF, &index, &three, arg_span)?;
                    } else {
                        let int = Type::Named("__int32".into());
                        let index = self.supplied(&index, &int, arg_span)?;
                        let three = Value::constant(Constant::int(VECTOR_WORDS_INT));
                        self.emit(qc_progs::Op::MulI, &index, &three, arg_span)?;
                    }
                }
                let ty = written.unwrap_or(Type::Unknown);
                if !self.function.variadic {
                    let message = "va_arg() intrinsic only works inside varadic functions";
                    return self.fatal(Code::E0346, span, message.to_owned()).map(Some);
                }
                Ok(Some(Value::of(ty)))
            }
            // FTEF-17.17: `autocvar(name, default[, "description"])` is the global
            // `autocvar_name`, of the default's type and given its value.
            "autocvar" => {
                // FTEF-32.12: a name, a `,`, the default, and at most a description.
                if args.len() < 2 || args.len() > 3 {
                    let message = if args.len() < 2 {
                        "expected ,, found )"
                    } else {
                        "expected ), found ,"
                    };
                    return self.fatal(Code::E0204, span, message.to_owned()).map(Some);
                }
                let Some(ast::Expr::Name(name)) = args.first() else {
                    return Ok(None);
                };
                let Some(name) = name.name().map(|t| t.text_lossless()) else {
                    return Ok(None);
                };
                let default = args.get(1).cloned();
                let value = self.value(default.clone())?;
                let cvar = match (
                    value.known(),
                    default
                        .as_ref()
                        .and_then(|e| string_immediate(e, self.function_name())),
                ) {
                    (_, Some(text)) => CvarValue::Text(text),
                    (Some(constant), None) => CvarValue::Number(constant),
                    (None, None) => CvarValue::Unknown,
                };
                if value.constness == Constness::Variable {
                    let message = "autocvar default value is not constant".to_owned();
                    self.env.report(Code::E0367, span, message);
                }
                if self.env.autocvar(&name, &value.ty, cvar, span) {
                    return Err(Fatal);
                }
                // The value is the `autocvar_NAME` global, given the default if it has none.
                let def = self.env.helper(&format!("autocvar_{name}"));
                // FTEF-21.41: a description written as a string immediate is the global's
                // comment when it has none (`if (!d.sym->comment) d.sym->comment = desc;`).
                if let (Some(def), Some(desc @ ast::Expr::Literal(_))) = (def, args.get(2)) {
                    let flags = self.env.lex_flags_at(desc.syntax().span().start);
                    if let Some(text) = string_bytes(desc, self.function_name(), flags) {
                        self.env.describe(def, text);
                    }
                }
                if let Some(def) = def.filter(|_| !self.global) {
                    let at = self.next_made();
                    self.effects
                        .push((at, ir::Effect::Autocvar(ir::Name::Def(def, 0))));
                }
                Ok(Some(Value {
                    sym: def.map_or(Sym::Temp, |def| Sym::Def(def, false, 0)),
                    ..Value::of(value.ty)
                }))
            }
            "used_sound" | "used_model" => {
                let list = if name == "used_sound" {
                    PathList::Sound
                } else {
                    PathList::Model
                };
                if let Some(bytes) = args.first().and_then(|arg| {
                    let flags = self.env.lex_flags_at(arg.syntax().span().start);
                    string_bytes(arg, self.function_name(), flags)
                }) {
                    let path = String::from_utf8_lossy(&bytes);
                    self.env.record_path(list, &path, Naming::Used, span);
                }
                if !args.first().is_some_and(is_string_literal) {
                    let message =
                        format!("Argument to {name} intrinsic was not a string immediate.");
                    self.env.report(Code::E0340, span, message);
                }
                Ok(Some(string()))
            }
            _ => Ok(None),
        }
    }

    /// FTEF-17.20: `spawn(CLASS, field: value, ...)` and `spawn(e, CLASS, ...)`, the class's
    /// value. `QCC_PR_ParseType` reads the class, else an expression, a `,` and the class; a type
    /// that is no entity's ends at the token after it (`QCC_PR_ParseName`), as does a class that
    /// is no type ("Spawn operator with undefined class: NAME"). Each argument after the class is
    /// a field of it, its members first (`QCC_PR_ParseValue(rettype, ...)`), named before `:` or
    /// `=`. `None` for `spawn()`, which is a call as any other.
    fn spawn(
        &mut self,
        list: &ast::ArgList,
        args: &[ast::Expr],
        span: Span,
    ) -> Result<Option<Value>, Fatal> {
        let named: Vec<ast::NamedArg> = list.named().collect();
        let Some(first) = args.first() else {
            return Ok(None);
        };
        let type_of = |checker: &Self, arg: &ast::Expr| match arg {
            ast::Expr::Name(name) => name
                .name()
                .and_then(|t| checker.env.reference(t.span().start))
                .and_then(|def| checker.env.type_named(def)),
            _ => None,
        };
        let (class, at): (Type, usize) = match type_of(self, first) {
            Some(class) => (class, 1),
            None => {
                self.value(Some(first.clone()))?;
                match args.get(1).map(|arg| (type_of(self, arg), arg)) {
                    Some((Some(class), _)) => (class, 2),
                    Some((None, arg)) => {
                        // `QCC_PR_ParseName` reads the argument's first token.
                        let token = arg
                            .syntax()
                            .descendants_with_tokens()
                            .find_map(|e| match e {
                                qc_syntax::SyntaxElement::Token(t) if !t.kind().is_trivia() => {
                                    Some(t)
                                }
                                qc_syntax::SyntaxElement::Token(_)
                                | qc_syntax::SyntaxElement::Node(_) => None,
                            });
                        let span = token
                            .as_ref()
                            .map_or_else(|| arg.syntax().span(), |t| t.span());
                        let shown = token.map_or_else(String::new, |t| t.text_lossless());
                        let message = format!("Spawn operator with undefined class: {shown}");
                        return self.fatal(Code::E0373, span, message).map(Some);
                    }
                    None => match named.first().and_then(ast::NamedArg::name) {
                        Some(token) => {
                            let message = format!(
                                "Spawn operator with undefined class: {}",
                                token.text_lossless()
                            );
                            return self.fatal(Code::E0373, token.span(), message).map(Some);
                        }
                        None => {
                            let message = "expected ,, found )".to_owned();
                            return self
                                .fatal(Code::E0204, list.syntax().span(), message)
                                .map(Some);
                        }
                    },
                }
            }
        };
        let class_arg = args
            .get(at.saturating_sub(1))
            .map_or_else(|| list.syntax().span(), |a| a.syntax().span());
        if self.env.shape(&class).map(|s| s.etype) != Some(Etype::Entity) {
            let found = if args.len() > at || !named.is_empty() {
                ","
            } else {
                ")"
            };
            let message = format!("\"{found}\" - not a name");
            return self.fatal(Code::E0201, class_arg, message).map(Some);
        }
        let base = Value::of(class.clone());
        if let Some(extra) = args.get(at) {
            self.value(Some(extra.clone()))?;
            let message = "Named field is not a field.".to_owned();
            return self
                .fatal(Code::E0374, extra.syntax().span(), message)
                .map(Some);
        }
        for arg in &named {
            let Some(token) = arg.name() else {
                continue;
            };
            let name = token.text_lossless();
            let span = token.span();
            // A class's member is a field of its type (`QCC_PR_ParseEntClass`).
            let field = self.env.class_member(&class, &name, span.start).is_some()
                || match self.env.reference(span.start) {
                    Some(def) => self.env.definition(def).is_some_and(|d| {
                        let ty = d.ty.clone();
                        self.env.shape(&ty).is_some_and(|s| s.etype == Etype::Field)
                    }),
                    None => {
                        self.unknown_field(&base, &name, span);
                        false
                    }
                };
            if !field {
                let message = "Named field is not a field.".to_owned();
                return self.fatal(Code::E0374, span, message).map(Some);
            }
            if arg.equals() {
                self.env
                    .report(Code::W0318, span, "That = should be a :".to_owned());
            }
            self.value(arg.value())?;
        }
        if !named.is_empty() || at != 1 {
            self.followed = false;
            return Ok(Some(base));
        }
        Ok(Some(self.spawn_statements(&class, base, span)))
    }

    /// FTEF-9.23: the statements of `spawn(Class)` in a function, as FTEQCC's `spawn`
    /// intrinsic writes them: the call of `spawn`, then `spawnfunc_Class` called with the new
    /// entity as `self` (`QCC_PR_GenerateFunctionCallRef(result, func, NULL, 0)`): `self` kept
    /// in a temporary, the entity stored to `self`, the entity copied out of the return global
    /// before the call (`QCC_ClobberDef`), the call, and `self` restored. Its value is the
    /// entity, as the class. The tree records the call at `span` as `spawnfunc_Class`'s, of
    /// the helper `self`.
    fn spawn_statements(&mut self, class: &Type, base: Value, span: Span) -> Value {
        if self.global {
            return base;
        }
        let spawnfunc = self
            .env
            .class_name(class)
            .and_then(|name| self.env.helper(&format!("spawnfunc_{name}")));
        let (Some(spawn), Some(this), Some(spawnfunc)) =
            (self.env.helper("spawn"), self.env.helper("self"), spawnfunc)
        else {
            self.followed = false;
            return base;
        };
        self.spawns.insert((span.start, span.end), spawnfunc);
        self.helpers.insert((span.start, span.end), this);
        let def = |def| Some(ir::Name::Def(def, 0));
        self.clobber_return();
        self.generated.push(ir::BodyStatement {
            a: def(spawn),
            ..ir::BodyStatement::bare(Op::Call0)
        });
        let call = self.last_made();
        self.live_return = Some(1);
        self.live_call = call;
        let spawned = Value {
            returned: true,
            call,
            ..base
        };
        // `oself = self`, then `self = result`.
        let kept = self.next_made();
        self.generated.push(ir::BodyStatement {
            a: def(this),
            b: Some(ir::Name::Made(kept)),
            ..ir::BodyStatement::bare(Op::StoreEnt)
        });
        self.generated.push(ir::BodyStatement {
            a: self.name_of(&spawned),
            b: def(this),
            ..ir::BodyStatement::bare(Op::StoreEnt)
        });
        self.clobber_return();
        self.generated.push(ir::BodyStatement {
            a: def(spawnfunc),
            ..ir::BodyStatement::bare(Op::Call0)
        });
        self.generated.push(ir::BodyStatement {
            a: Some(ir::Name::Made(kept)),
            b: def(this),
            ..ir::BodyStatement::bare(Op::StoreEnt)
        });
        self.last_temp = None;
        spawned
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
            ast::Expr::Literal(_) => string_bytes(arg, self.function_name(), flags),
            ast::Expr::Name(name) => name
                .name()
                .and_then(|t| self.env.reference(t.span().start))
                .and_then(|def| self.env.string_text(def))
                .and_then(|text| lexed_string(format!("\"{text}\"").as_bytes(), flags)),
            _ => None,
        };
        if let Some(bytes) = bytes {
            let path = String::from_utf8_lossy(&bytes);
            self.env
                .record_path(list, &path, naming, arg.syntax().span());
        }
    }

    /// `QCC_SupplyConversion(value, to, true)` (FTEF-22.3): `value` converted to the basic type
    /// of `to`, or the fatal error "Implicit type mismatch. Needed A, got B." for a type with no
    /// conversion.
    pub(super) fn supplied(&mut self, value: &Value, to: &Type, span: Span) -> Checked {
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
    fn ftoi_field(&mut self, field: Option<FieldLoad>, ftoi: crate::DefId, param: &Type) -> Value {
        if let Some(field) = field {
            for statement in field.load {
                self.generated.push(ir::BodyStatement {
                    op: Op::LoadF,
                    a: self.copied(statement.a, field.entity_call),
                    c: Some(ir::Name::Parameter(0)),
                    ..statement
                });
            }
        }
        self.clobber_return();
        self.generated.push(ir::BodyStatement {
            a: Some(ir::Name::Def(ftoi, 0)),
            ..ir::BodyStatement::bare(Op::Call1)
        });
        let call = self.last_made();
        self.last_temp = None;
        self.live_return = Some(1);
        self.live_call = call;
        Value {
            returned: true,
            call,
            ..Value::of(param.clone())
        }
    }
}

/// Whether `expr` is a string literal.
fn is_string_literal(expr: &ast::Expr) -> bool {
    matches!(expr, ast::Expr::Literal(l) if l.kind() == Some(ast::LiteralKind::String))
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

    /// FTE-18.9: whether the function type's parameter `slot` is a variant or a field of one,
    /// which an argument is stored to by three words, its `size`.
    #[must_use]
    pub fn is_variant_parameter(&self, slot: usize) -> bool {
        self.params.get(slot).is_some_and(|param| {
            let held = match param {
                Type::Field(inner) => inner.as_ref(),
                other => other,
            };
            matches!(held, Type::Named(name) if &**name == "__variant")
        })
    }
}

/// The slot of the value an array's setter stores, `ArraySet*NAME(index, value)`'s second.
pub(super) const SETTER_VALUE_SLOT: usize = 1;

/// `CALL0` to `CALL8`, the call of `passed` arguments, the opcode of the count (QC-18.3).
pub(super) fn call_opcode(passed: usize) -> Option<Op> {
    Op::CALLS.get(passed).copied()
}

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
    const fn of(op: Op) -> Option<Self> {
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

/// A field argument's load, held back until every argument is read (FTE-18.11): its parameter
/// slot, its statements, and the call whose value its entity is, if it is one.
pub(super) struct FieldLoad {
    slot: usize,
    load: Vec<ir::BodyStatement>,
    entity_call: Option<u32>,
}

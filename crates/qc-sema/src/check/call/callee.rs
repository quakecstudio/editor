// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseFunctionCall

//! What a call calls: a function, a method with its object, or a value that holds a function.

use qc_diag::{Code, Span};
use qc_syntax::ast::{self, AstNode as _};

use crate::DefKind;
use crate::check::etype::Etype;
use crate::check::expr::{Checker, Fatal};
use crate::check::reference::expected_after;
use crate::check::{Object, ParamFacts, Reference, Sym, Value};
use crate::ty::{FunctionType, Type};

/// What a call calls, read before the arguments.
pub(super) struct Callee {
    /// Its value.
    pub(super) value: Value,
    /// Where it is written.
    pub(super) span: Span,
    /// Whether it is a member function of a class.
    pub(super) method: bool,
    /// Whether it is `prior`, the function a `__wrap` body wraps (FTEF-15.11).
    pub(super) prior: bool,
}

/// The function a call calls, as its type and its definition describe it.
pub(in crate::check) struct Called {
    /// Its name, as a diagnostic prints it.
    pub(super) name: String,
    /// Its type.
    pub(super) function: FunctionType,
    /// Its parameters.
    pub(super) params: Vec<ParamFacts>,
}

impl Called {
    /// How many parameters have a value when `written` arguments are written: those, and each
    /// parameter after them, up to the first that is optional or that `defaulted` says has no
    /// default.
    pub(super) fn count_with(
        &self,
        written: usize,
        defaulted: impl Fn(&ParamFacts) -> bool,
    ) -> usize {
        let after = self
            .params
            .iter()
            .skip(written)
            .take_while(|param| defaulted(param) && !param.optional);
        written.saturating_add(after.count())
    }
}

impl Checker<'_> {
    /// The value the expression ends with when what is written before the `(` of `call` cannot
    /// be called; `None` when it can.
    ///
    /// FTEF-32.8, FTEF-32.40: under FTEQCC a call's value, and a field or an element read from
    /// it with no parentheses between, is no callee; the expression ends before the `(`. GMQCC
    /// calls it (GMQ-24.4).
    pub(super) fn uncallable(&mut self, call: &ast::CallExpr) -> Result<Option<Value>, Fatal> {
        let mut root = call.callee();
        loop {
            root = match &root {
                Some(ast::Expr::Field(field)) => field.base(),
                Some(ast::Expr::Index(index)) => index.base(),
                _ => break,
            };
        }
        if !self.env.gmqcc() && matches!(root, Some(ast::Expr::Call(_))) {
            let value = self.expr_of(call.callee())?;
            let expected = expected_after(call.syntax());
            let message = format!("expected {expected}, found (");
            if self.held.pending.is_none() {
                self.held.pending = Some((message, call.syntax().span()));
            }
            return Ok(Some(value));
        }
        Ok(None)
    }

    /// Reads what `call` calls, and records on its node the object a method is called with.
    pub(super) fn callee(&mut self, call: &ast::CallExpr) -> Result<Callee, Fatal> {
        let callee = self.expr_of(call.callee())?;
        let span = call
            .callee()
            .map_or_else(|| call.syntax().span(), |c| c.syntax().span());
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
            (Reference::Field(field), Some(_)) => {
                field.object == Object::ThisAlias
                    || self_def
                        .is_none_or(|def| !matches!(field.entity, Sym::Def(d, _, 0) if d == def))
            }
            _ => false,
        };
        // The callee's node names `self` as its helper when the call swaps it.
        if let (true, Some(this)) = (newself, self_def) {
            self.record.tree.set_helper(span, this);
        }
        let nonvirtual = member
            .filter(|(_, d)| d.kind == DefKind::Function)
            .map(|_| ());
        let mut value = match (self.function.own.clone().filter(|_| prior), member_def) {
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
                let read = self.read(callee, span)?;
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
            value.name = method_name;
        }
        Ok(Callee {
            value,
            span,
            method,
            prior,
        })
    }

    /// The function `callee` is; `None` for a `variant` with no function type, and an error for
    /// a value that is no function.
    pub(super) fn called(&mut self, callee: &Callee) -> Result<Option<Called>, Fatal> {
        let func = &callee.value;
        let function = match self.env.shape(&func.ty).map(|shape| shape.etype) {
            // FTEF-7.6: a value of a typedef'd function type is called as that type.
            Some(Etype::Function | Etype::Variant) => match self.env.unaliased(&func.ty) {
                Type::Function(function) => Some(function.as_ref().clone()),
                _ if !self.global => Some(FunctionType::variant_call()),
                _ => None,
            },
            Some(_) => {
                self.env
                    .report(Code::E0256, callee.span, "not a function".to_owned());
                return Err(Fatal);
            }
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
        Ok(function.map(|function| Called {
            name,
            function,
            params,
        }))
    }
}

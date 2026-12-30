// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73: qcc/pr_comp.c, PR_ParseImmediateStatements, PR_ParseState
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseImmediateStatements, QCC_PR_ParseState

//! Function bodies: parameters, locals, aliases, state headers and the names a body uses
//! (QC-12.5, QC-13, FTEF-19.1, FTEF-19.14, FTEF-20.5).

mod aliases;
mod folds;
mod locals;
mod uses;

use qc_diag::{Code, Span};
use qc_syntax::ast::{self, AstNode as _};

use crate::cast::{Kind, Source, Supply};
use crate::check::check_body;
use crate::lower::{RawBody, RawDecl, StatePart, ValueKind};
use crate::resolve::check_env::{BodyEnv, FunctionName};
use crate::resolve::global::DeclFacts;
use crate::resolve::global::initialiser::Init;
use crate::resolve::resolver::Resolver;
use crate::resolve::scope::Scope;
use crate::symbol::{DefId, DefKind, Definition, FileId, Reference};
use crate::ty::{SimpleType, Type};

pub(in crate::resolve) use folds::SizeRead;
pub(in crate::resolve) use locals::ScopedFacts;

/// A function body waiting to be resolved: its file, its function, its class and the
/// declaration it is the body of.
pub(in crate::resolve) type Pending<'a> = (
    FileId,
    DefId,
    Option<DefId>,
    &'a RawBody,
    Option<&'a RawDecl>,
);

impl<'a> Resolver<'a> {
    /// Declares, or checks, the next-think name of a state header (QC-13.6).
    ///
    /// If the name does not exist it is declared as a global `void()`. If it exists with a
    /// different type it is a type mismatch (QCD-3.5). The checker finds the definition at the
    /// name.
    pub(in crate::resolve) fn declare_next_think(
        &mut self,
        file: FileId,
        class: Option<DefId>,
        name: &str,
        span: Span,
    ) {
        let void_fn = Type::void_function();
        let location = self.at(file, span);
        // FTEF-19.42: in a member function the name is a member function of the class or its
        // parents first, which must be a `void()`.
        let earlier = |d: &Definition| {
            d.location.file != location.file || d.location.span.start <= span.start
        };
        if let Some(def) = class
            .and_then(|c| self.member_in(c, name))
            .filter(|def| self.index.def(*def).is_some_and(earlier))
        {
            let member_ty = self.index.def(def).map(|d| d.ty.clone());
            if let Some(member_ty) = member_ty
                && !member_ty.fteqcc_same(&void_fn)
            {
                self.report(
                    Code::E0309,
                    location,
                    format!(
                        "Type mismatch: {}, should be void()",
                        member_ty.fteqcc_name()
                    ),
                );
            }
            self.index.refs.push(Reference { location, def });
            self.use_defs.insert(span.start, def);
            return;
        }
        // FTEF-19.33: a name found in any case under `-Fcaseinsens` is that definition.
        let found = self
            .lookup_global(name)
            .or_else(|| self.lookup_any_case(None, name));
        // FTEF-7.5: a next function declared through a typedef has the typedef's type, which
        // must be a `void()` (FTEF-19.42).
        if let Some(d) = found.and_then(|d| self.index.def(d))
            && matches!(&d.ty, Type::Named(_) | Type::Function(_))
        {
            let resolved = self.resolved(&d.ty);
            if resolved.is_function() && !resolved.fteqcc_same(&void_fn) {
                self.report(
                    Code::E0309,
                    location,
                    format!(
                        "Type mismatch: {}, should be void()",
                        resolved.fteqcc_name()
                    ),
                );
                return;
            }
        }
        // FTEF-19.90: FTEQCC reads the name as an expression, so a global of any other type is
        // that global, which the check stage compares with `void()`.
        if self.profile.fteqcc_diagnostics()
            && let Some(def) = found
            && self
                .index
                .def(def)
                .is_some_and(|d| !self.resolved(&d.ty).is_function())
        {
            self.index.refs.push(Reference { location, def });
            self.use_defs.insert(span.start, def);
            return;
        }
        let name = found
            .and_then(|d| self.index.def(d))
            .map_or_else(|| name.to_owned(), |d| d.name.clone());
        let name = name.as_str();
        let facts = DeclFacts {
            constant: true,
            ..DeclFacts::default()
        };
        let def = self.declare_global_with(
            name,
            &void_fn,
            DefKind::Function,
            location,
            Init::Uninitialized,
            &facts,
        );
        // The name in the header is a reference to the think function.
        self.index.refs.push(Reference { location, def });
        self.use_defs.insert(span.start, def);
    }

    /// Resolves a body for its diagnostics alone: what it adds to the index, its locals and
    /// references, is taken out again (FTEF-12.19).
    pub(in crate::resolve) fn resolve_discarded(&mut self, pending: Pending<'a>) {
        let (defs, refs) = (self.index.defs.len(), self.index.refs.len());
        self.resolve_pending(pending);
        self.index.defs.truncate(defs);
        self.defs.facts.truncate(defs);
        self.index.refs.truncate(refs);
        // A body may define a global (an `autocvar_` local, FTEF-19.16), which is cut off too.
        for ids in self.defs.globals.values_mut() {
            ids.retain(|id| id.index() < defs);
        }
    }

    pub(in crate::resolve) fn resolve_pending(
        &mut self,
        (file, def, class, body, decl): Pending<'a>,
    ) {
        // A body is read in its own unit (FTEF-19.12).
        self.reading.unit = file;
        self.types.body_typedefs.clone_from(&body.typedefs);
        self.resolve_body(file, def, class, body, decl, FunctionName::Named);
        self.types.body_typedefs.clear();
    }

    /// Resolves one function body: its parameters, its state header, its locals and name
    /// uses (QC-12.1, QC-12.5), in the class `class` when it is a member function's
    /// (FTEF-17.2). `decl` is the declaration the body defines, whose state header names the
    /// next think function.
    pub(in crate::resolve) fn resolve_body(
        &mut self,
        file: FileId,
        owner: DefId,
        class: Option<DefId>,
        body: &RawBody,
        decl: Option<&RawDecl>,
        naming: FunctionName,
    ) {
        // Record where this function's locals start, so lookups in it see only its own.
        let scope = Scope {
            owner,
            file,
            locals_start: self.index.defs.len(),
            class,
            at: 0,
            // FTEF-18.40: a nested function is read where it stands in the function around it.
            inline_member: self.defs.enclosing.get(&owner).map_or_else(
                || class.is_some() && decl.is_none(),
                |e| e.scope.inline_member,
            ),
        };
        let reported = self.index.diagnostics.len();
        self.report_header(file, owner, body);
        self.declare_parameters(scope, body, decl);
        // The body's name uses, the state header's first: its frame and next function.
        self.use_defs.clear();
        // FTEF-19.14: the state header's frame is read before its next function is declared.
        self.resolve_uses(file, Some(scope), &body.state_uses);
        if self.profile.body_checks() {
            self.check_state_literals(file, body);
        }
        if let Some(decl) = decl
            && let Some((next_name, next_span)) = &decl.next_think
        {
            self.declare_next_think(file, scope.class, next_name, *next_span);
        }
        // FTEF-20.5: a `state` statement declares its next think function as a header does.
        for (next_name, next_span) in &body.next_thinks {
            self.settle(next_span.start);
            self.declare_next_think(file, scope.class, next_name, *next_span);
        }
        let nested = self.declare_locals(scope, body);
        for alias in &body.aliases {
            self.declare_alias(file, scope, alias);
        }
        // QC-12.5: resolve each name use against globals and this function's own locals.
        self.resolve_uses(file, Some(scope), &body.uses);
        if let Some(syntax) = &body.syntax {
            let mut uses = std::mem::take(&mut self.use_defs);
            let mut env = BodyEnv {
                resolver: self,
                file,
                owner: Some(owner),
                reported,
                in_class: class.is_some(),
                inline_member: scope.inline_member,
                uses: &mut uses,
                flags: &body.flags,
                lex: &body.lex_flags,
                written: &body.written_types,
                locals: &body.locals,
                naming,
            };
            // GMQ-34.1: GMQCC makes the function when its body starts.
            env.resolver
                .gmqcc
                .generated
                .push(super::generation::Generated::Body(owner, file));
            let typed = check_body(&mut env, syntax);
            if let Some(earlier) = self.index.bodies.insert(owner, typed) {
                self.index.earlier_bodies.push((owner, earlier));
            }
        }
        self.resolve_nested(file, reported, nested);
    }

    /// Reports what the parser found in the body, and the parameters it gives no name.
    fn report_header(&mut self, file: FileId, owner: DefId, body: &RawBody) {
        // `f->name`, a member function's `CLASS::NAME`.
        let function = self.index.def(owner).map_or_else(String::new, |d| {
            match d.member_of.and_then(|class| self.index.def(class)) {
                Some(class) => format!("{}::{}", class.name, d.name),
                None => d.name.clone(),
            }
        });
        for d in &body.diagnostics {
            self.settle(d.span.start);
            let location = self.at(file, d.span);
            // `QCC_PR_ParseError(..., "%s: function contains illegal ...", f->name)`.
            let message = if matches!(d.code, Code::E0244 | Code::E0245 | Code::E0259) {
                format!("{function}: {}", d.message)
            } else {
                d.message.clone()
            };
            self.report(d.code, location, message);
        }
        if self.profile.body_checks() {
            let function = self.index.def(owner).map_or_default(|d| d.name.clone());
            for (number, span) in &body.unnamed_params {
                self.settle(span.start);
                let location = self.at(file, *span);
                self.report(
                    Code::W0222,
                    location,
                    format!("Parameter {number} of {function} is not named"),
                );
            }
        }
    }

    /// Declares the function's parameters, and the count of its variadic arguments.
    fn declare_parameters(&mut self, scope: Scope, body: &RawBody, decl: Option<&RawDecl>) {
        let Scope { file, owner, .. } = scope;
        let mut previous: Option<DefId> = None;
        // FTEF-7.5: a definition of a typedef'd function type has the typedef's parameters.
        let typedef_params = decl
            .filter(|_| body.params.is_empty())
            .and_then(|d| d.ty.type_name())
            .and_then(|n| self.types.typedef_params.get(&self.type_key(n)).cloned())
            .unwrap_or_default();
        let mut own = Vec::new();
        for param in body.params.iter().chain(&typedef_params) {
            self.settle(param.span.start);
            let location = self.at(file, param.span);
            let def = self.declare_scoped(scope, &param.name, &param.ty, DefKind::Param, location);
            own.extend(def);
            // QC-13.5: `PR_ParseImmediateStatements` stops at a parameter whose global lies
            // below the one before it, "bad parm order".
            if self.profile.checks_parameter_order()
                && let (Some(def), Some(before)) = (def, previous)
                && self.below(def, before)
            {
                self.report(Code::E0404, location, "bad parm order".to_owned());
            }
            previous = def;
        }
        if let Some(syntax) = &body.syntax {
            let start = ast::AstNode::syntax(syntax).span().start;
            self.index.body_params.insert((owner, start), own);
        }
        // FTEF-15.3: the variadic arguments' count is a `float` local after the parameters.
        if let Some((name, span)) = &body.arg_count {
            self.settle(span.start);
            let location = self.at(file, *span);
            let float = Type::Simple(SimpleType::Float);
            if let Some(count) = self.declare_scoped(scope, name, &float, DefKind::Local, location)
            {
                self.index.arg_counts.insert(owner, count);
            }
        }
    }

    /// FTEF-18.2: the functions a body defines, resolved once the body is, each as a function
    /// of its own: its scope starts at its own parameters, so the outer locals are not seen
    /// but for the `static` ones declared before it, and in a member function its class's
    /// members are (FTEF-18.40).
    /// FTEF-34.17: one an error of the outer definition at or before its end ended, reported
    /// from `reported` on, is never finished and not checked.
    fn resolve_nested(
        &mut self,
        file: FileId,
        reported: usize,
        nested: Vec<(DefId, &RawBody, FunctionName)>,
    ) {
        for (def, inner, naming) in nested {
            let end = inner.syntax.as_ref().map(|b| b.syntax().span().end);
            let unfinished = end.is_some_and(|end| {
                self.index.diagnostics.get(reported..).is_some_and(|found| {
                    found.iter().any(|d| {
                        d.file == file
                            && d.diagnostic.is_error()
                            && d.diagnostic.code != Code::E0125
                            && d.diagnostic.span.start <= end
                    })
                })
            });
            if !unfinished {
                let class = self.defs.enclosing.get(&def).and_then(|e| e.scope.class);
                self.resolve_body(file, def, class, inner, None, naming);
            }
        }
    }

    /// FTEF-19.14: FTEQCC converts a state header's frame to a float with
    /// `QCC_SupplyConversion` (FTEF-22.3), and requires its next function to be a `void()`,
    /// "Type mismatch" for a literal but 0. A cycle's frame that `lax` let through unconverted
    /// is "state type mismatch", once both frames are converted. A fatal error ends the header.
    pub(in crate::resolve) fn check_state_literals(&mut self, file: FileId, body: &RawBody) {
        let mut unconverted = None;
        for (part, value) in &body.state_literals {
            let ValueKind::Literal(literal) = &value.kind else {
                continue;
            };
            let location = self.at(file, value.span);
            match part {
                StatePart::Frame | StatePart::CycleFrame => {
                    let source = Source::Literal(*literal);
                    match self.supply_value(source, Kind::Float, value, location) {
                        Supply::Converted => {}
                        Supply::Lax => {
                            if *part == StatePart::CycleFrame {
                                unconverted = Some(location);
                            }
                        }
                        Supply::Explicit | Supply::Mismatch => return,
                    }
                }
                StatePart::Next => {
                    if !literal.null {
                        self.report(
                            Code::E0309,
                            location,
                            format!("Type mismatch: {}, should be void()", literal.ty.name()),
                        );
                    }
                }
            }
        }
        // `if (s1.cast->type != ev_float || def.cast->type != ev_float)`, after both.
        if let Some(location) = unconverted {
            self.report(Code::E0238, location, "state type mismatch".to_owned());
        }
    }
}

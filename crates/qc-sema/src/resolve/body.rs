// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73: qcc/pr_comp.c, PR_ParseImmediateStatements, PR_ParseState, PR_ParseValue
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseImmediateStatements, QCC_PR_ParseState, QCC_PR_ParseRefValue

//! Function bodies: parameters, locals, aliases, state headers and the names a body uses
//! (QC-12.5, QC-13, FTEF-19.1, FTEF-19.14, FTEF-20.5).

use crate::resolve::resolver::Resolver;
use qc_diag::{Code, Span};
use qc_preproc::FteFlag;
use qc_syntax::CompilerFlags;
use qc_syntax::ast::{self, AstNode as _};

use crate::InitialValue;
use crate::cast::{Kind, Source, Supply};
use crate::check::{SizeReader, array_length, check_body, is_function_name};
use crate::lower::{
    ArrayDim, Qualifier, RawAlias, RawBody, RawDecl, RawLocal, RawUse, RawValue, StatePart,
    UseKind, ValueKind,
};
use crate::resolve::AliasKind;
use crate::resolve::AliasOf;
use crate::resolve::COMPONENTS;
use crate::resolve::aggregate::{AggregateSite, Initialised};
use crate::resolve::check_env::{BodyEnv, FunctionName};
use crate::resolve::global::{DeclFacts, Init, Origin, Redeclaration};
use crate::resolve::init::Holder;
use crate::resolve::scope::{Enclosing, Found, Scope};
use crate::resolve::types::ExpansionScope;
use crate::symbol::{DefId, DefKind, Definition, FileId, Location, Reference};
use crate::ty::{SimpleType, Type};

/// What FTEQCC's rules read of a parameter or local.
#[derive(Clone, Copy, Default)]
pub(in crate::resolve) struct ScopedFacts {
    /// Where it comes from.
    pub(in crate::resolve) origin: Origin,
    /// The first array dimension (FTEF-19.8).
    pub(in crate::resolve) array: Option<ArrayDim>,
    /// `static` (FTEF-19.12).
    pub(in crate::resolve) statics: bool,
    /// `extern`, a lookup of a definition made elsewhere rather than a new one (FTEF-19.59).
    pub(in crate::resolve) external: bool,
    /// Whether `subscope` is on where it is declared, so a local of the name found again is
    /// a new one (FTEF-21.12).
    pub(in crate::resolve) subscope: bool,
}

/// A function body waiting to be resolved: its file, its function, its class and the
/// declaration it is the body of.
pub(in crate::resolve) type Pending<'a> = (
    FileId,
    DefId,
    Option<DefId>,
    &'a RawBody,
    Option<&'a RawDecl>,
);

/// How an array's size is read: by which of FTEQCC's readers, under the compiler flags in force
/// at it, with the types its casts and `sizeof`s write by where each starts.
pub(in crate::resolve) struct SizeRead<'a> {
    /// The reader.
    pub reader: SizeReader,
    /// The flags at the size.
    pub flags: CompilerFlags,
    /// The written types.
    pub written: &'a [(usize, Type)],
}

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
            let uses = std::mem::take(&mut self.use_defs);
            let mut env = BodyEnv {
                resolver: self,
                file,
                owner: Some(owner),
                reported,
                in_class: class.is_some(),
                inline_member: scope.inline_member,
                uses: &uses,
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

    /// Declares the body's locals, in order. Returns the functions defined among them, each with
    /// its body.
    fn declare_locals<'b>(
        &mut self,
        scope: Scope,
        body: &'b RawBody,
    ) -> Vec<(DefId, &'b RawBody, FunctionName)> {
        let file = scope.file;
        // QC-11.10, QC-11.9: locals; a local field or function is an error (QCD-3.8 is the
        // parser's; the semantic check is QC-11.9).
        for (ty, span) in &body.type_only {
            let location = self.at(file, *span);
            self.check_type_names(ty, &body.typedefs, span.start, location);
        }
        // FTEF-6.40: `.union { ... };` and `.struct { ... };` declare their members' fields as
        // the function's locals, in their place among the other locals.
        let expands = self.profile.type_declarations();
        let mut expansions = body.type_only.iter().filter(|_| expands).peekable();
        let mut bare_reported: Option<usize> = None;
        let mut nested = Vec::new();
        for local in &body.locals {
            while let Some((ty, span)) = expansions.next_if(|(_, at)| at.start < local.span.start) {
                self.expand_local_union((file, scope), ty, *span);
            }
            self.settle(local.span.start);
            let location = self.at(file, local.span);
            if local.bad_field_or_function {
                self.report(
                    Code::E0208,
                    location,
                    "Fields and functions must be global".to_owned(),
                );
                continue;
            }
            if self.is_bare_type(scope, body, local, &mut bare_reported) {
                continue;
            }
            // FTEF-19.20: a type name no type has is "not a type", and no local is made.
            if self.profile.type_declarations()
                && self.check_type_names(&local.ty, &body.typedefs, local.span.start, location)
            {
                continue;
            }
            let made = self.index.defs.len();
            let at = Scope {
                at: local.span.start,
                ..scope
            };
            self.declare_local(file, at, local, location);
            // The checker finds the local at its name, where an initialiser stores to it.
            if let Some(def) = self.lookup_in_scope_exactly(at, &local.name) {
                self.use_defs.insert(local.span.start, def);
            }
            if let Some(inner) = &local.nested
                && let Some(def) = self.lookup_in_scope_exactly(at, &local.name)
            {
                let end = self.index.defs.len();
                self.defs
                    .enclosing
                    .insert(def, Enclosing { scope: at, end });
                let naming = if local.is_static() {
                    FunctionName::Named
                } else {
                    FunctionName::Nameless
                };
                nested.push((def, &**inner, naming));
            }
            // FTEF-19.19: what the declaration made new leaves scope with its `for`; a local
            // it found again stays.
            if let Some(end) = local.scope_end {
                for f in self.defs.facts.iter_mut().skip(made) {
                    f.scope_end = Some(end);
                }
            }
        }
        for (ty, span) in expansions {
            self.expand_local_union((file, scope), ty, *span);
        }
        nested
    }

    /// FTEF-19.74: whether `local` is declared with a name that is no type, which is an
    /// expression and no declaration. Reports it once for each such name, whose place
    /// `reported` keeps.
    fn is_bare_type(
        &mut self,
        scope: Scope,
        body: &RawBody,
        local: &RawLocal,
        reported: &mut Option<usize>,
    ) -> bool {
        let file = scope.file;
        let location = self.at(file, local.span);
        // FTEF-19.74: `T x;` with `T` no type is the expression `T`, then `x` where the
        // statement wants its `;`.
        if let Some((name, type_span)) = &local.bare_type
            && self.profile.fteqcc_diagnostics()
            && self
                .unknown_type_name(&local.ty, &body.typedefs, local.span.start)
                .is_some()
        {
            if *reported != Some(type_span.start) {
                *reported = Some(type_span.start);
                let type_location = self.at(file, *type_span);
                if self.lookup_in_scope(scope, name).is_none() {
                    let message = format!("Unknown value \"{name}\".");
                    self.report(Code::E0301, type_location, message);
                    self.define_variant(name, Some(scope.owner), type_location);
                }
                let found = &local.name;
                self.report(Code::W0205, location, "Expected punctuation".to_owned());
                let message = "Statement does not do anything".to_owned();
                self.report(Code::W0313, type_location, message);
                self.report(Code::E0204, location, format!("expected ;, found {found}"));
            }
            return true;
        }
        false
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

    /// FTEF-19.62: `QCC_PR_ParseDefArray`'s size of a global array that is an expression, read
    /// at global scope before the definition is made, its names resolved first: the size it
    /// folds to, or "Array length is not a constant". The uses left to resolve with the rest.
    pub(in crate::resolve) fn fold_array_length<'u>(
        &mut self,
        file: FileId,
        decl: &'u RawDecl,
    ) -> (Option<u32>, Vec<&'u RawUse>) {
        let all = decl.uses.iter().collect();
        if !self.profile.fteqcc_diagnostics() || decl.array != Some(ArrayDim::Unknown) {
            return (None, all);
        }
        let Some(expr) = decl.size_expr.clone() else {
            return (None, all);
        };
        let within = expr.syntax().span();
        let (size_uses, rest): (Vec<&RawUse>, Vec<&RawUse>) = decl
            .uses
            .iter()
            .partition(|u| u.span.start >= within.start && u.span.end <= within.end);
        let size_uses: Vec<RawUse> = size_uses.into_iter().cloned().collect();
        let read = SizeRead {
            reader: SizeReader::DefArray,
            flags: decl.flags,
            written: &decl.size_types,
        };
        let size = self.fold_size(file, &expr, &size_uses, &read);
        (size, rest)
    }

    /// GMQ-15.2: GMQCC's builtin number written as an expression, `parse_expression_leave`
    /// of a constant, folded before the definition is made, its names resolved at global
    /// scope; the uses of `uses` outside it, which are resolved later.
    pub(in crate::resolve) fn fold_builtin_number<'u>(
        &mut self,
        file: FileId,
        decl: &'u RawDecl,
        uses: Vec<&'u RawUse>,
    ) -> Vec<&'u RawUse> {
        let Some(expr) = decl.builtin_expr.clone() else {
            return uses;
        };
        let within = expr.syntax().span();
        let (number_uses, rest): (Vec<&RawUse>, Vec<&RawUse>) = uses
            .into_iter()
            .partition(|u| u.span.start >= within.start && u.span.end <= within.end);
        let number_uses: Vec<RawUse> = number_uses.into_iter().cloned().collect();
        let read = SizeRead {
            reader: SizeReader::BuiltinNumber,
            flags: decl.flags,
            written: &[],
        };
        let at = expr
            .syntax()
            .parent()
            .map_or(within.start, |builtin| builtin.span().start);
        if let Some(number) = self.fold_size(file, &expr, &number_uses, &read) {
            self.index.builtin_numbers.insert((file, at), number);
        }
        rest
    }

    /// FTEF-19.62, FTEF-6.36: the integer the size expression `expr` folds to, its names
    /// `uses` resolved at global scope, read as `read` says.
    pub(in crate::resolve) fn fold_size(
        &mut self,
        file: FileId,
        expr: &ast::Expr,
        uses: &[RawUse],
        read: &SizeRead<'_>,
    ) -> Option<u32> {
        self.resolve_uses(file, None, uses);
        let uses = self.use_defs.clone();
        let flags = [(0, read.flags)];
        let reported = self.index.diagnostics.len();
        let mut env = BodyEnv {
            resolver: self,
            file,
            owner: None,
            reported,
            in_class: false,
            inline_member: false,
            uses: &uses,
            flags: &flags,
            lex: &[],
            written: read.written,
            locals: &[],
            naming: FunctionName::Named,
        };
        array_length(&mut env, expr, read.reader)
    }

    /// FTEF-34.9: an initialiser of a global that is an expression, read at global scope,
    /// where every statement it generates is an error, then cast to the global's type, and no
    /// constant "is not constant".
    pub(in crate::resolve) fn check_global_initialiser(&mut self, file: FileId, decl: &RawDecl) {
        if !self.profile.fteqcc_diagnostics() || decl.body().is_some() {
            return;
        }
        let Some(value) = decl.value.as_ref() else {
            return;
        };
        let Some(expr) = value.syntax.clone() else {
            return;
        };
        let checked = match &value.kind {
            // FTEF-19.80: `nil` with no definition is the integer 0, folded as a constant is.
            ValueKind::Name(source) if source == "nil" && self.lookup_global(source).is_none() => {
                true
            }
            ValueKind::Name(source) => {
                self.converted_variable(source, &decl.ty)
                    || self.converted_constant(source, &decl.ty)
            }
            ValueKind::Cast(cast) => self.cast_checked(cast),
            _ => true,
        };
        if !checked {
            return;
        }
        let Some(owner) = self.lookup_global(&decl.name) else {
            return;
        };
        if let Some(value) = self.fold_global(file, owner, (&expr, value), &decl.ty, decl.flags) {
            self.index.initial_values.insert(owner, value);
        }
    }

    /// FTEF-34.9: folds each item of `decl`'s aggregate initialiser in `items`, an expression
    /// with the type of the element it initialises, which a compiler writes in its place.
    pub(in crate::resolve) fn fold_aggregate_items(
        &mut self,
        file: FileId,
        decl: &RawDecl,
        items: Vec<(RawValue, Type)>,
    ) {
        let Some(owner) = self.lookup_global(&decl.name) else {
            return;
        };
        for (value, ty) in items {
            let Some(expr) = value.syntax.clone() else {
                continue;
            };
            if let Some(folded) = self.fold_global(file, owner, (&expr, &value), &ty, decl.flags) {
                self.index
                    .item_values
                    .insert((file, value.span.start), folded);
            }
        }
    }

    /// FTEF-34.9: what `expr`, the value `value` written for the global `owner` with type `ty`,
    /// folds to, read at global scope under `flags`, as `QCC_PR_ParseInitializerType` evaluates
    /// it.
    /// FTEF-19.10: what `expr`, an enum item's value, folds to as `ty` at global scope, as
    /// [`Self::fold_global`] folds a global's initialiser.
    pub(in crate::resolve) fn fold_expression(
        &mut self,
        file: FileId,
        (expr, value): (&ast::Expr, &RawValue),
        ty: &Type,
    ) -> Option<InitialValue> {
        let written = value.written_types.clone();
        let uses = self.use_defs.clone();
        let flags = [(0, CompilerFlags::default())];
        let reported = self.index.diagnostics.len();
        let mut env = BodyEnv {
            resolver: self,
            file,
            owner: None,
            reported,
            in_class: false,
            inline_member: false,
            uses: &uses,
            flags: &flags,
            lex: &[],
            written: &written,
            locals: &[],
            naming: FunctionName::Named,
        };
        ty.check_initialiser(&mut env, expr, "")
    }

    pub(in crate::resolve) fn fold_global(
        &mut self,
        file: FileId,
        owner: DefId,
        (expr, value): (&ast::Expr, &RawValue),
        ty: &Type,
        flags: CompilerFlags,
    ) -> Option<InitialValue> {
        let written = value.written_types.clone();
        let name = self.index.def(owner)?.name.clone();
        let uses = self.use_defs.clone();
        let flags = [(0, flags)];
        let reported = self.index.diagnostics.len();
        let mut env = BodyEnv {
            resolver: self,
            file,
            owner: Some(owner),
            reported,
            in_class: false,
            inline_member: false,
            uses: &uses,
            flags: &flags,
            lex: &[],
            written: &written,
            locals: &[],
            naming: FunctionName::Named,
        };
        ty.check_initialiser(&mut env, expr, &name)
    }

    /// A definition the attribute `alias(TARGET)` gives (FTEF-21.9): `QCC_PR_GetDef (NULL,
    /// aliasof, externfnc?NULL:pr_scope, false, ...)` finds the definition `TARGET` names, in
    /// `scope` or among the globals, else "TARGET not yet defined, cannot create NAME as an
    /// alias"; it is referenced, and `QCC_PR_DummyDef` makes `name` of type `ty` a new
    /// definition with no lookup, which "alias NAME may not be initialised".
    pub(in crate::resolve) fn declare_alias_def(
        &mut self,
        scope: Option<Scope>,
        name: &str,
        ty: &Type,
        target: &str,
        initialized: bool,
        location: Location,
    ) {
        let found = match scope {
            Some(scope) => self.lookup_in_scope(scope, target),
            None => self.lookup_global(target),
        };
        let Some(found) = found else {
            self.report(
                Code::E0234,
                location,
                format!("{target} not yet defined, cannot create {name} as an alias"),
            );
            return;
        };
        if let Some(f) = self.fact_mut(found) {
            f.referenced = true;
        }
        let kind = if scope.is_some() {
            DefKind::Local
        } else {
            DefKind::Global
        };
        let id = self.push_def(Definition {
            name: name.to_owned(),
            ty: ty.clone(),
            kind,
            location,
            owner: scope.map(|s| s.owner),
            initialized: false,
            member_of: None,
            generated: false,
        });
        if let (Some(scope), Some(f)) = (scope, self.fact_mut(id)) {
            f.scope_start = Some(scope.at);
        }
        let kind_of_alias = if self.profile.gmqcc() {
            AliasKind::Name
        } else {
            AliasKind::Record
        };
        self.index.def_aliases.insert(
            id,
            AliasOf {
                target: found,
                word: 0,
                kind: kind_of_alias,
            },
        );
        // FTEF-21.48: `QCC_PR_DummyDef` makes a vector's `_x`, `_y` and `_z` at its words, an
        // alias's too; GMQ-16.6: GMQCC makes each the other name of the target's component.
        if let Some(component) = self.component(ty) {
            for (word, suffix) in (0..).zip(COMPONENTS) {
                let target_name = format!("{target}{suffix}");
                let found_component = match scope {
                    Some(scope) => self.lookup_in_scope(scope, &target_name),
                    None => self.lookup_global(&target_name),
                };
                let of = found_component.map_or(
                    AliasOf {
                        target: found,
                        word,
                        kind: kind_of_alias,
                    },
                    |component| AliasOf {
                        target: component,
                        word: 0,
                        kind: kind_of_alias,
                    },
                );
                let component_id = self.push_def(Definition {
                    name: format!("{name}{suffix}"),
                    ty: component.clone(),
                    kind,
                    location,
                    owner: scope.map(|s| s.owner),
                    initialized: false,
                    member_of: None,
                    generated: false,
                });
                if let (Some(scope), Some(f)) = (scope, self.fact_mut(component_id)) {
                    f.scope_start = Some(scope.at);
                }
                self.index.def_aliases.insert(component_id, of);
            }
        }
        if initialized {
            self.report(
                Code::E0235,
                location,
                format!("alias {name} may not be initialised"),
            );
        }
    }

    /// One alias of a `using` statement (FTEF-20.5): the definition its target names, found as
    /// a value is, else "NAME is not defined" (`ERR_NOTDEFINED`); the alias a local of its type
    /// that `QCC_PR_DummyDef` makes, with no lookup, until the statement ends.
    pub(in crate::resolve) fn declare_alias(
        &mut self,
        file: FileId,
        scope: Scope,
        alias: &RawAlias,
    ) {
        let (target, target_span) = &alias.target;
        self.settle(target_span.start);
        let target_location = self.at(file, *target_span);
        let at = Scope {
            at: target_span.start,
            ..scope
        };
        let Some(def) = self.lookup_in_scope(at, target) else {
            self.report(
                Code::E0313,
                target_location,
                format!("{target} is not defined"),
            );
            return;
        };
        if let Some(f) = self.fact_mut(def) {
            f.referenced = true;
        }
        self.index.refs.push(Reference {
            location: target_location,
            def,
        });
        let ty = self.index.def(def).map_or(Type::Unknown, |d| d.ty.clone());
        let (name, span) = &alias.alias;
        self.settle(span.start);
        let location = self.at(file, *span);
        let id = self.push_def(Definition {
            name: name.clone(),
            ty,
            kind: DefKind::Local,
            location,
            owner: Some(scope.owner),
            initialized: false,
            member_of: None,
            generated: false,
        });
        if let Some(f) = self.fact_mut(id) {
            f.referenced = true;
            f.scope_start = Some(span.start);
            f.scope_end = alias.scope_end;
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

    /// Resolves name uses in a function's scope, or with no scope in the global scope (an
    /// initialiser or a default value, FTE-10.2, FTE-18.2), as references; a value that
    /// resolves to nothing is "Unknown value" (QCD-4.1).
    pub(in crate::resolve) fn resolve_uses(
        &mut self,
        file: FileId,
        scope: Option<Scope>,
        uses: &[RawUse],
    ) {
        for use_ in uses {
            self.settle(use_.span.start);
            let location = self.at(file, use_.span);
            let scope = scope.map(|s| Scope {
                at: use_.span.start,
                ..s
            });
            match self.find_use(scope, use_, location) {
                Found::Def(def) => self.refer_to(def, use_, location),
                Found::Nothing => {}
                Found::Intrinsic => {
                    let id = self.define_intrinsic(&use_.name, location);
                    if let Some(f) = self.fact_mut(id) {
                        f.scope_start = Some(use_.span.start);
                    }
                    self.use_defs.insert(use_.span.start, id);
                    self.index.refs.push(Reference { location, def: id });
                }
                Found::Error(code, message) => self.report(code, location, message),
                // FTEF-14.82: `__FUNC__` is the name of the function it is written in, which
                // the check stage gives it.
                Found::Unknown
                    if use_.scope.is_none()
                        && self.profile.fteqcc_diagnostics()
                        && is_function_name(&use_.name) => {}
                Found::Unknown => self.report_unknown(scope, use_, location),
            }
        }
    }

    /// What the name use `use_`, at `location`, is.
    fn find_use(&mut self, scope: Option<Scope>, use_: &RawUse, location: Location) -> Found {
        let found = match (&use_.scope, use_.kind) {
            (Some(prefix), UseKind::Value | UseKind::Member | UseKind::TypeOrValue)
                if self.profile.name_use_checks() =>
            {
                self.resolve_scoped(scope, prefix, &use_.name)
            }
            (_, UseKind::Value) => self.resolve_value(scope, &use_.name, false),
            (_, UseKind::TypeOrValue) => self.resolve_value(scope, &use_.name, true),
            (_, UseKind::CastTo { from }) => {
                // FTEF-6.12: in a body the check stage refuses the cast as it reads it.
                if scope.is_none() && self.struct_type_name(&use_.name).is_some() {
                    let message = format!("Cannot cast from {from} to struct {}", use_.name);
                    self.report(Code::E0213, location, message);
                }
                Found::Nothing
            }
            (_, UseKind::TypeName) => {
                let ty = Type::Named(use_.name.as_str().into());
                let typedefs = self.types.body_typedefs.clone();
                self.check_type_names(&ty, &typedefs, use_.span.start, location);
                Found::Nothing
            }
            // FTEF-16.15: `QCC_PR_ParseType` finds no type of the name, so `(x)` is the
            // value in parentheses, which the check stage reads with what follows.
            (_, UseKind::CastName) => {
                let ty = Type::Named(use_.name.as_str().into());
                let typedefs = self.types.body_typedefs.clone();
                if self
                    .unknown_type_name(&ty, &typedefs, use_.span.start)
                    .is_none()
                {
                    Found::Nothing
                } else {
                    self.resolve_value(scope, &use_.name, false)
                }
            }
            (_, UseKind::Member) => self.resolve_member(scope, use_),
            (_, UseKind::NamedField) => {
                let def = self.lookup(scope, &use_.name);
                def.map_or(Found::Nothing, Found::Def)
            }
        };
        // FTEF-24.1: in a body, what a member names when it is no field is the check
        // stage's to judge from the base's type, as is a member no definition has
        // (`QCC_PR_ParseField`); the definition is passed on, with no reference made.
        let found = match (found, scope) {
            (Found::Nothing | Found::Unknown, Some(at))
                if use_.kind == UseKind::Member && self.profile.name_use_checks() =>
            {
                if let Some(def) = self.lookup_in_scope(at, &use_.name) {
                    self.use_defs.insert(use_.span.start, def);
                }
                Found::Nothing
            }
            (found, _) => found,
        };
        // GMQ-33.2: under GMQCC a name no definition has may name an intrinsic.
        match found {
            Found::Unknown if use_.scope.is_none() && self.profile.gmqcc() => {
                self.gmqcc_intrinsic(&use_.name, location)
            }
            found => found,
        }
    }

    /// Makes the use `use_` a reference to `def`, with a warning when `def` is deprecated
    /// (FTEF-19.13).
    fn refer_to(&mut self, def: DefId, use_: &RawUse, location: Location) {
        if let Some(f) = self.fact_mut(def) {
            f.referenced = true;
        }
        if self.profile.name_use_checks()
            && let Some(reason) = self
                .defs
                .facts
                .get(def.index())
                .and_then(|f| f.deprecated.clone())
        {
            let name = &use_.name;
            let message = if reason.is_empty() {
                format!("Variable \"{name}\" is deprecated")
            } else {
                format!("Variable \"{name}\" is deprecated: {reason}")
            };
            self.report(Code::W0314, location, message);
        }
        self.use_defs.insert(use_.span.start, def);
        self.index.refs.push(Reference { location, def });
        self.name_intrinsic(def, location);
    }

    /// Reports that `use_` names nothing (QCD-4.1), and under FTEQCC defines the name so that
    /// its later uses find it (FTEF-19.69).
    fn report_unknown(&mut self, scope: Option<Scope>, use_: &RawUse, location: Location) {
        // FTEF-19.45: FTEQCC makes an unknown name a `variant` and reports it with a
        // full stop, `QCC_PR_ParseWarning (ERR_UNKNOWNVALUE, "Unknown value
        // \"%s\".", name)`; a scoped name has none.
        let message = match &use_.scope {
            Some(prefix) => format!("Unknown value \"{prefix}::{}\"", use_.name),
            None if self.profile.fteqcc_diagnostics() => {
                // FTEF-19.60: the lookup passed over another unit's `static` of
                // the name (`foundstatic && !allocate`).
                if self.static_elsewhere(&use_.name) {
                    let message = format!("{} defined static", use_.name);
                    self.report(Code::W0315, location, message);
                }
                // The `variant` is made by `QCC_PR_GetDef`, which warns of an
                // `autocvar_` name in a body (FTEF-19.16) and of a keyword's name
                // (FTEF-20.4) first.
                if scope.is_some() && use_.name.starts_with("autocvar_") {
                    let message = format!(
                        "Autocvar \"{}\" defined with local scope. promoting to \
                         global.",
                        use_.name
                    );
                    self.report(Code::W0213, location, message);
                }
                if self.profile.warns_keyword_names()
                    && self
                        .reading
                        .keywords
                        .named_definition(&use_.name, false)
                        .is_some()
                {
                    let what = if self.reading.keywords.coexist() {
                        "coexisting"
                    } else {
                        "disabling"
                    };
                    let message =
                        format!("\"{}\" keyword used as variable name - {what}", use_.name);
                    self.report(Code::W0221, location, message);
                }
                format!("Unknown value \"{}\".", use_.name)
            }
            None => format!("Unknown value \"{}\"", use_.name),
        };
        self.report(Code::E0301, location, message);
        // FTEF-19.69: `QCC_PR_GetSRef(type_variant, name, pr_scope, true, ...)`
        // defines the name in the function, or at global scope a global (FTEF-19.71),
        // which its later uses find and the check stage reads as a `variant`.
        if use_.scope.is_none() && self.profile.fteqcc_diagnostics() {
            let id = self.define_variant(&use_.name, scope.map(|s| s.owner), location);
            if let Some(f) = self.fact_mut(id) {
                f.scope_start = Some(use_.span.start);
            }
            self.use_defs.insert(use_.span.start, id);
        }
    }

    /// FTEF-17.22: the global `QCC_PR_ParseRefValue` defines for an intrinsic no definition
    /// names, `QCC_PR_GetSRef(type_function, name, NULL, true, 0, false)`, of `void()`, and for
    /// `random` of `type_floatfunction`, `float()`; referenced, never initialised.
    fn define_intrinsic(&mut self, name: &str, location: Location) -> DefId {
        let ret = if name == "random" {
            SimpleType::Float
        } else {
            SimpleType::Void
        };
        let id = self.push_def(Definition {
            name: name.to_owned(),
            ty: Type::function(Type::Simple(ret), Vec::new()),
            kind: DefKind::Global,
            location,
            owner: None,
            initialized: false,
            member_of: None,
            generated: true,
        });
        if let Some(f) = self.fact_mut(id) {
            f.referenced = true;
        }
        id
    }

    /// FTEF-19.69, FTEF-19.71: the `variant` `QCC_PR_GetSRef(type_variant, name, pr_scope,
    /// true, ...)` defines for an unknown name, a local of the function `owner` or a global.
    pub(in crate::resolve) fn define_variant(
        &mut self,
        name: &str,
        owner: Option<DefId>,
        location: Location,
    ) -> DefId {
        let id = self.push_def(Definition {
            name: name.to_owned(),
            ty: Type::Named("__variant".into()),
            kind: if owner.is_some() {
                DefKind::Local
            } else {
                DefKind::Global
            },
            location,
            owner,
            initialized: false,
            member_of: None,
            generated: true,
        });
        if let Some(f) = self.fact_mut(id) {
            f.referenced = true;
        }
        id
    }

    /// FTEF-19.61: `QCC_PR_ParseDefs`'s checks of a local's qualifiers, as of a global's:
    /// "Conflicting storage classes." and "Conflicting constness.", and a `static` `__auto`
    /// allocated by `memalloc` or `malloc`, the fatal error without either. Whether that error
    /// ended the declaration.
    fn warn_local_qualifiers(&mut self, local: &RawLocal, location: Location) -> bool {
        let alias = local
            .qualifiers
            .iter()
            .any(|q| matches!(q, Qualifier::Alias(_)));
        let storage = [Qualifier::Auto, Qualifier::Shared]
            .iter()
            .filter(|q| local.has(q))
            .count()
            .saturating_add(usize::from(local.is_static()))
            .saturating_add(usize::from(alias));
        if storage > 1 {
            let message = "Conflicting storage classes.".to_owned();
            self.report(Code::W0214, location, message);
        }
        if local.has(&Qualifier::Const) && local.has(&Qualifier::Var) {
            self.report(Code::W0214, location, "Conflicting constness.".to_owned());
        }
        if local.has(&Qualifier::Auto)
            && local.is_static()
            && self.lookup_global("memalloc").is_none()
            && self.lookup_global("malloc").is_none()
        {
            let message = format!(
                "memalloc not yet defined, cannot define __auto {} at global scope",
                local.name
            );
            self.report(Code::E0365, location, message);
            return true;
        }
        false
    }

    /// Declares a local of a function body (QC-11.10, FTEF-19.1), with its initialiser's
    /// checks. Under FTEQCC an `autocvar_` local is a global (FTEF-19.16), and a `static` or
    /// `const` local is a constant whose initialiser FTEQCC compares as a global's.
    /// FTEF-6.40: the `.union { ... };` or `.struct { ... };` of the field type `ty` at `span`
    /// of a body of `file`, expanded to locals of `scope`.
    fn expand_local_union(&mut self, (file, scope): (FileId, Scope), ty: &Type, span: Span) {
        let Type::Field(inner) = ty else {
            return;
        };
        let location = self.at(file, span);
        let scope = Scope {
            at: span.start,
            ..scope
        };
        let at = (ExpansionScope::Local(scope), location);
        self.expand_union_to_fields((file, span), inner, at);
    }

    pub(in crate::resolve) fn declare_local(
        &mut self,
        file: FileId,
        scope: Scope,
        local: &RawLocal,
        location: Location,
    ) {
        if self.profile.qualifiers() && self.warn_local_qualifiers(local, location) {
            return;
        }
        if self.profile.qualifiers() && local.name.starts_with("autocvar_") {
            self.report(
                Code::W0213,
                location,
                format!(
                    "Autocvar \"{}\" defined with local scope. promoting to global.",
                    local.name
                ),
            );
            let kind = local.ty.top_level_kind();
            let init = if local.initialized {
                Init::given(local.literal.as_ref())
            } else {
                Init::Uninitialized
            };
            self.declare_global(&local.name, &local.ty, kind, location, init);
            return;
        }
        if self.profile.body_checks() && local.global_function {
            // FTEF-21.10: a C function declared in a body is a global constant, its body
            // elsewhere unless one follows it there.
            let init = if local.initialized {
                Init::Opaque
            } else {
                Init::Uninitialized
            };
            self.declare_global(&local.name, &local.ty, DefKind::Function, location, init);
            return;
        }
        if self.profile.qualifiers()
            && let Some(target) = local.qualifiers.iter().find_map(|q| match q {
                Qualifier::Alias(name) => Some(name.as_str()),
                _ => None,
            })
        {
            self.declare_alias_def(
                Some(scope),
                &local.name,
                &local.ty,
                target,
                local.initialized,
                location,
            );
            return;
        }
        let statics = self.profile.qualifiers() && local.is_static();
        let constant = self.profile.qualifiers() && local.has(&Qualifier::Const);
        let compared = constant || statics;
        let holder = if !self.profile.qualifiers() {
            Holder::Local(scope)
        } else if statics {
            Holder::Static(scope)
        } else if constant {
            Holder::Const(scope)
        } else {
            Holder::Local(scope)
        };
        // `PR_GetDef` and `QCC_PR_GetDef` find or make the definition before the initialiser
        // is read, and a type mismatch ends the declaration.
        let def = self.declare_scoped_with(
            scope,
            &local.name,
            &local.ty,
            DefKind::Local,
            location,
            ScopedFacts {
                origin: Origin::Source,
                array: local.array,
                statics,
                external: local.has(&Qualifier::Extern),
                subscope: self.profile.body_checks() && local.flags.has(FteFlag::PrSubscopedlocals),
            },
        );
        let Some(def) = def else {
            return;
        };
        // FTEF-21.41: `def->isstatic`, written so or made so by `#pragma defaultstatic`.
        if statics {
            self.index.statics.insert(def);
        }
        if let Some(f) = self.fact_mut(def) {
            f.constant |= constant;
        }
        if !local.initialized {
            return;
        }
        // QC-11.13: under the vanilla profile a local, or the global it reuses (QC-12.3), may
        // be initialised once, which `PR_ParseDefs` checks at the `=`; FTEQCC compares a
        // constant's or static's second initialiser as a global's (FTE-22.6), and keeps no
        // other local initialised.
        let initialised_before = self.index.def(def).is_some_and(|d| d.initialized);
        if !self.profile.reinitialise_with_same_value() && initialised_before {
            self.report(Code::E0206, location, format!("{} redeclared", local.name));
            return;
        }
        if self.profile.definition_checks()
            && self.check_array_value(file, local.array, &local.ty, local.value.as_ref())
        {
            return;
        }
        if self.profile.fteqcc_diagnostics()
            && let Some(aggregate) = &local.aggregate
            && self
                .check_aggregate(
                    file,
                    aggregate,
                    &local.ty,
                    Initialised {
                        name: &local.name,
                        holder,
                    },
                    AggregateSite::Local,
                )
                .is_err()
        {
            return;
        }
        let value = local
            .value
            .as_ref()
            .filter(|value| !local.ty.string_of_chars(local.array, value));
        let Ok(value) = self.check_value(file, &local.name, &local.ty, value, holder) else {
            return;
        };
        let literal = value.or_else(|| local.literal.clone());
        let tracked = !self.profile.reinitialise_with_same_value() || compared;
        if !tracked {
            return;
        }
        if initialised_before {
            let same = literal
                .as_ref()
                .is_some_and(|l| self.same_value(def, &local.name, l));
            if !same && literal.is_some() {
                // FTE-22.6: a constant's other words are "incompatible redeclaration".
                let message = "incompatible redeclaration".to_owned();
                self.report(Code::E0363, location, message);
            }
            return;
        }
        self.mark_initialized(def);
        if let Some(literal) = literal {
            self.defs.literals.insert(def, literal);
        }
    }

    /// Declares a parameter or local, and the components of a new vector (QC-11.7); returns
    /// the definition its name is, if any.
    pub(in crate::resolve) fn declare_scoped(
        &mut self,
        scope: Scope,
        name: &str,
        ty: &Type,
        kind: DefKind,
        location: Location,
    ) -> Option<DefId> {
        self.declare_scoped_with(scope, name, ty, kind, location, ScopedFacts::default())
    }

    /// [`Resolver::declare_scoped`]. A name the function already declared is that definition
    /// again, or a type mismatch (QC-11.5), and under FTEQCC a parameter again is "Duplicate
    /// definition" and a local again a warning (FTEF-19.1). In vanilla a name that is a global
    /// reuses the global (QC-12.3); in an FTEQCC profile the local is new and shadows it
    /// (FTE-22.1), with a warning when the global's type is of the same kind (FTEF-19.1). A
    /// `component` (QC-11.7) that reuses a global is not warned about, since the source never
    /// names it.
    pub(in crate::resolve) fn declare_scoped_with(
        &mut self,
        scope: Scope,
        name: &str,
        ty: &Type,
        kind: DefKind,
        location: Location,
        facts: ScopedFacts,
    ) -> Option<DefId> {
        let existing = self.lookup_local(scope, name).or_else(|| {
            if self.profile.locals_shadow_globals() {
                None
            } else {
                self.lookup_global(name)
            }
        });
        // FTEF-21.12: under `subscope` a local found again is passed over, `assume it was
        // defined in a different subscope`, for a type mismatch, and for any other but a
        // `static` (`subscopes mean that the later one replaces the first, hopefully.`).
        let existing = existing.filter(|&found| {
            let replaced = facts.subscope
                && kind == DefKind::Local
                && (!facts.statics
                    || self
                        .index
                        .def(found)
                        .is_some_and(|d| !self.same_type(&d.ty, ty)));
            !replaced
        });
        // GMQ-23.1: GMQCC compares no parameter names, and a use finds the first parameter of
        // its name, so another of the name is a parameter of its own that no use finds. Its
        // components are locals, which a use finds first, the newest of a name (GMQ-23.2).
        let duplicate_param = kind == DefKind::Param
            && self.profile.repeated_parameter_names()
            && existing.is_some_and(|found| {
                self.index
                    .def(found)
                    .is_some_and(|d| d.kind == DefKind::Param)
            });
        let existing = existing.filter(|_| !duplicate_param);
        if let Some(existing) = existing {
            let def = self.index.defs.get(existing.index())?;
            let global = def.kind.is_global();
            if !self.same_type(&def.ty, ty) {
                let old = def.ty.clone();
                self.mismatch(name, location, &old, ty);
                return None;
            }
            if self.profile.redeclaration_by_typecmp() && facts.origin == Origin::Source {
                let redeclaration = Redeclaration {
                    existing,
                    name,
                    ty,
                    location,
                    init: Init::Uninitialized,
                    params: &[],
                    array: facts.array,
                };
                if self.check_array(&redeclaration, true) {
                    return Some(existing);
                }
                let was_static = self
                    .defs
                    .facts
                    .get(existing.index())
                    .is_some_and(|f| f.static_local);
                if kind == DefKind::Param {
                    self.report(
                        Code::E0215,
                        location,
                        format!("Duplicate definition of {name}."),
                    );
                } else if !facts.statics {
                    let message = if was_static {
                        format!("nonstatic redeclaration of {name} ignored")
                    } else {
                        format!("{name} duplicate definition ignored")
                    };
                    self.report(Code::W0207, location, message);
                } else if !was_static && !global && !facts.external {
                    // FTEF-19.59: `QCC_PR_GetDef`'s `(flags & GDF_STATIC) && !def->isstatic`.
                    let message =
                        format!("static redefinition of {name} follows non-static definition.");
                    self.report(Code::E0364, location, message);
                    return None;
                }
            } else if self.profile.components_initialised() && kind == DefKind::Param {
                // A parameter's vector components are made with no lookup (FTEF-19.1).
                return Some(existing);
            }
            if global && facts.origin == Origin::Source {
                // QCD-7.3: warn that the local name is the global.
                self.report(
                    Code::W0201,
                    location,
                    format!("local {name} is the global {name}"),
                );
            }
            // The declaration is a reference to the definition it reuses.
            self.index.refs.push(Reference {
                location,
                def: existing,
            });
            return Some(existing);
        }
        if self.profile.locals_shadow_globals()
            && facts.origin == Origin::Source
            && let Some(global) = self.lookup_global(name)
            && self.index.def(global).is_some_and(|g| {
                g.ty.fteqcc_kind() == ty.fteqcc_kind() && ty.fteqcc_kind() != Kind::Opaque
            })
        {
            // FTEF-19.1: WARN_SAMENAMEASGLOBAL, for a global of the same kind of type only.
            self.report(
                Code::W0208,
                location,
                format!("Local \"{name}\" hides global with same name and type"),
            );
        }
        let id = self.push_def(Definition {
            name: name.to_owned(),
            ty: ty.clone(),
            kind,
            location,
            owner: Some(scope.owner),
            initialized: false,
            member_of: None,
            generated: false,
        });
        if let Some(f) = self.fact_mut(id) {
            f.array = facts.array;
            f.static_local = facts.statics;
            // FTEF-21.12: a local is found from where it is made, so one made beside another of
            // its name hides it from there on, as `QCC_PR_GetDef` makes each as it reads it.
            f.scope_start = Some(scope.at);
            if duplicate_param && facts.origin == Origin::Source {
                f.scope_end = Some(scope.at);
            }
        }
        // QC-11.7: a new vector local or parameter has its components too.
        if facts.array.is_none()
            && let Some(component) = self.component(ty)
        {
            for suffix in COMPONENTS {
                let component_name = format!("{name}{suffix}");
                let component_facts = ScopedFacts {
                    origin: Origin::Component,
                    subscope: facts.subscope,
                    ..ScopedFacts::default()
                };
                self.declare_scoped_with(
                    scope,
                    &component_name,
                    &component,
                    kind,
                    location,
                    component_facts,
                );
            }
        }
        Some(id)
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseDefs, QCC_PR_ParseInitializerType_Internal

//! The constants a declaration outside a body needs: array sizes, builtin numbers and
//! initialisers.

use qc_syntax::ast::AstNode as _;
use qc_syntax::{CompilerFlags, ast};

use crate::InitialValue;
use crate::check::{SizeReader, array_length};
use crate::lower::{ArrayDim, RawDecl, RawUse, RawValue, ValueKind};
use crate::resolve::check_env::{BodyEnv, FunctionName};
use crate::resolve::resolver::Resolver;
use crate::symbol::{DefId, FileId};
use crate::ty::Type;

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

impl Resolver<'_> {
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
        let mut uses = self.use_defs.clone();
        let flags = [(0, read.flags)];
        let reported = self.index.diagnostics.len();
        let mut env = BodyEnv {
            resolver: self,
            file,
            owner: None,
            reported,
            in_class: false,
            inline_member: false,
            uses: &mut uses,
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
        let mut uses = self.use_defs.clone();
        let flags = [(0, CompilerFlags::default())];
        let reported = self.index.diagnostics.len();
        let mut env = BodyEnv {
            resolver: self,
            file,
            owner: None,
            reported,
            in_class: false,
            inline_member: false,
            uses: &mut uses,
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
        let mut uses = self.use_defs.clone();
        let flags = [(0, flags)];
        let reported = self.index.diagnostics.len();
        let mut env = BodyEnv {
            resolver: self,
            file,
            owner: Some(owner),
            reported,
            in_class: false,
            inline_member: false,
            uses: &mut uses,
            flags: &flags,
            lex: &[],
            written: &written,
            locals: &[],
            naming: FunctionName::Named,
        };
        ty.check_initialiser(&mut env, expr, &name)
    }
}

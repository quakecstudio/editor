// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseDefs, QCC_PR_GenerateInitializerType

//! A local's declaration in a body, with its initialiser.

use qc_diag::Code;
use qc_syntax::ast::AstNode as _;
use qc_syntax::{SyntaxNode, ast};

use super::conversion::resolver_casts;
use super::text::string_bytes;
use crate::check::constant::Constant;
use crate::check::etype::Etype;
use crate::check::expr::{Checker, Fatal};
use crate::check::{Sym, Value};
use crate::tree;
use crate::ty::Type;

/// The size an array suffix `[N]` writes, when N is an integer literal.
fn array_size(suffix: &SyntaxNode) -> Option<usize> {
    let Some(ast::Expr::Literal(literal)) = suffix.children().find_map(ast::Expr::cast) else {
        return None;
    };
    literal.token()?.text_lossless().parse().ok()
}

impl Checker<'_> {
    /// FTEF-32.4: a local's initialiser, `QCC_PR_ParseDefs`'s store to the new local: the value
    /// read and converted to the local's type, its cast reported here for an expression the
    /// resolver's initialiser check does not read (a literal, `_()`, a name, a cast of a
    /// literal or an element it reports itself, FTEF-19.31).
    pub(in crate::check) fn local(&mut self, local: &ast::LocalDecl) -> Result<(), Fatal> {
        // FTEF-6.40: a `.union { ... };`'s fields are the function's locals, made here.
        if let Some(ty) = local.ty()
            && let span = ty.syntax().span()
            && self.env.field_expansion(span).is_some()
        {
            // The fields are a node of the tree as a declarator is, of no definition.
            let kind = tree::Kind::Local(tree::Init::Other);
            self.record.tree.leaf(kind, span, tree::Typed::default());
        }
        for declarator in local.declarators() {
            // The declarator is a node of the tree, its initialiser's its child.
            let open = self.record.tree.open();
            let checked = self.local_declarator(&declarator);
            let def = declarator
                .name()
                .and_then(|name| self.env.reference(name.span().start));
            // The local's basic type, which its value is converted to.
            let etype = declarator
                .name()
                .and_then(|name| self.env.local_type(name.span().start))
                .and_then(|ty| self.etype(&ty));
            // A helper the initialiser's conversion called, at the initialiser's span.
            let helper = match declarator.initializer() {
                Some(ast::Initializer::Value(init)) => {
                    let span = init.syntax().span();
                    self.record.helpers.get(&(span.start, span.end)).copied()
                }
                _ => None,
            };
            let typed = tree::Typed {
                def,
                etype,
                helper,
                ..tree::Typed::default()
            };
            let init = checked.as_ref().map_or(tree::Init::Other, |&init| init);
            let kind = tree::Kind::Local(init);
            self.record
                .tree
                .close(open, kind, declarator.syntax().span(), typed);
            let stray = self.held.stray.take();
            checked?;
            // FTEF-18.38: the definition ends at the `[`, which starts a statement of its own.
            if let Some((span, _)) = stray {
                let message = "Missing semicolon at end of definition".to_owned();
                self.env.report(Code::W0203, span, message);
                let message = "Statement does not do anything".to_owned();
                self.env.report(Code::W0313, span, message);
                return Err(Fatal);
            }
        }
        Ok(())
    }

    /// Whether `declarator`'s local is static: written so, or made so by `#pragma
    /// defaultstatic` (`isstatic=defaultstatic`, FTEF-21.14), as the resolver records it.
    fn is_static(&self, declarator: &ast::Declarator) -> bool {
        declarator
            .name()
            .is_some_and(|name| self.env.local_static(name.span().start))
    }

    /// FTEF-34.20: a constant local's constant value is its initial value too, copied when
    /// the program is written (`if (basedef && (!basedef->scope || basedef->constant ||
    /// basedef->isstatic))`, with a value that is `constant`); one whose value is no constant
    /// is stored as the function runs (`goto finalnotconst;`). Whether `value`, the
    /// initialiser of `declarator`'s local, was such a value.
    fn constant_local_value(&mut self, declarator: &ast::Declarator, value: &Value) -> bool {
        let local = declarator
            .name()
            .and_then(|name| self.env.reference(name.span().start));
        let constant = !self.global
            && value.known().is_some()
            && declarator.array_suffixes().next().is_none()
            && local.is_some_and(|def| self.env.constant(def));
        if !constant {
            return false;
        }
        self.emission.last_temp = None;
        true
    }

    /// [`Checker::local`] of one declarator: its size, then its value cast to its type; how it
    /// was initialised.
    fn local_declarator(&mut self, declarator: &ast::Declarator) -> Result<tree::Init, Fatal> {
        // The local is declared before its value is read, where the next statement goes.
        self.local_size(declarator)?;
        match declarator.initializer() {
            Some(ast::Initializer::Aggregate(aggregate)) => {
                return self
                    .vector_aggregate(declarator, &aggregate)
                    .map(|()| tree::Init::Other);
            }
            // FTEF-18.2: a nested function is compiled after this one, its number stored to its
            // local each time the function runs, or a `static` local's value.
            Some(ast::Initializer::Body(_))
                if self.env.fteqcc() && !self.global && !self.is_static(declarator) =>
            {
                self.wrote();
            }
            // A builtin local and a nested function elsewhere are compiled from the syntax tree.
            Some(ast::Initializer::Body(_) | ast::Initializer::Builtin(_)) => {}
            Some(ast::Initializer::Value(_)) | None => {}
        }
        let Some(ast::Initializer::Value(init)) = declarator.initializer() else {
            return Ok(match declarator.initializer() {
                Some(ast::Initializer::Body(_)) if self.is_static(declarator) => {
                    tree::Init::StaticBody
                }
                Some(ast::Initializer::Body(_)) => tree::Init::Body,
                Some(_) => tree::Init::Other,
                None => tree::Init::Absent,
            });
        };
        let value = self.value(Some(init.clone()))?;
        let Some(ty) = declarator
            .name()
            .and_then(|name| self.env.local_type(name.span().start))
        else {
            return Ok(tree::Init::Other);
        };
        if value.ty == Type::Unknown {
            return Ok(tree::Init::Other);
        }
        // FTE-14.9: a struct's or a union's initialiser of its own type is copied by
        // `QCC_PR_GenerateInitializerType`'s statements; any
        // other is not modelled.
        if matches!(self.etype(&ty), Some(Etype::Struct | Etype::Union)) {
            let local = declarator
                .name()
                .filter(|name| !self.env.local_static(name.span().start))
                .and_then(|name| self.env.reference(name.span().start));
            // The value a definition holds, or a statement made, whose words are its own; a
            // call's value in the return global is not modelled yet.
            let own_words = !value.returned && matches!(value.sym, Sym::Def(..) | Sym::Temp);
            if local.is_some()
                && self.env.typecmp(&value.ty, &ty)
                && !self.global
                && own_words
                && declarator.array_suffixes().next().is_none()
            {
                self.wrote();
                self.emission.last_temp = None;
                return Ok(tree::Init::Copied);
            }
        }
        let span = init.syntax().span();
        let resolver_casts = resolver_casts(&init);
        let value = self.initialiser_cast(&value, &init, &ty)?;
        // FTEF-19.70: a `static` local's value is a constant, which the resolver checks of a
        // name and an element of one.
        let element = matches!(
            &init,
            ast::Expr::Index(index)
                if matches!(index.base(), Some(ast::Expr::Name(base)) if base.scope().is_none())
        );
        if let Some(name) = declarator.name()
            && !resolver_casts
            && !element
            && self.env.local_static(name.span().start)
        {
            self.constant_initialiser(&value, &name.text_lossless(), span);
        }
        // FTEF-29.13: a local's value is stored to it unless it folds into the statement that
        // made it (`opt_assignments`); a `static` one is its initial value instead.
        let is_static = declarator
            .name()
            .is_some_and(|name| self.env.local_static(name.span().start));
        if !is_static && self.constant_local_value(declarator, &value) {
            return Ok(tree::Init::Value);
        }
        // FTEF-19.91: a `static` local's constant value is its initial value, converted to its
        // type, and no statement.
        if is_static
            && declarator.array_suffixes().next().is_none()
            && value.known().is_some()
            && self.narrow_local(&ty, 0).is_none()
        {
            return Ok(tree::Init::Value);
        }
        let mut init_kind = tree::Init::Other;
        if !self.global && !is_static && declarator.array_suffixes().next().is_none() {
            // Stored as the function runs, converted to the local's type.
            init_kind = tree::Init::Stored;
            if value.returned {
                self.emission.live_return = false;
            }
            if value.temp.is_none() || value.temp != self.emission.last_temp {
                self.wrote();
                self.emission.last_temp = None;
            }
        }
        // FTEF-2.12: an 8- or 16-bit local is initialised as a bitfield at bit 0
        // (`QCC_PR_GenerateInitializerType`), packed into its word; an array of 8-bit ones
        // by a string, a character, then zeros, to each element.
        let mut suffixes = declarator.array_suffixes();
        let flags = self.env.lex_flags_at(init.syntax().span().start);
        match (
            suffixes.next(),
            string_bytes(&init, self.function_name(), (self.env.lex_dialect(), flags)),
        ) {
            (None, _) => {
                if let Some(local) = self.narrow_local(&ty, 0) {
                    init_kind = tree::Init::Other;
                    self.bit_copy(&value, &local, span)?;
                }
            }
            (Some(suffix), Some(bytes)) if self.narrow_local(&ty, 0).is_some() => {
                let size = array_size(&suffix).unwrap_or_else(|| bytes.len().saturating_add(1));
                let mut offset: u32 = 0;
                for at in 0..size {
                    let byte = bytes.get(at).copied().unwrap_or(0);
                    let character = Value::constant(Constant::int(i32::from(byte)));
                    if let Some(element) = self.narrow_local(&ty, offset) {
                        self.bit_copy(&character, &element, span)?;
                    }
                    offset = offset.wrapping_add(8);
                }
            }
            (Some(_), _) => {}
        }
        Ok(init_kind)
    }
}

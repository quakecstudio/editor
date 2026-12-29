// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73: qcc/pr_comp.c, PR_ParseDefs
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_IntConstExpr

//! The declarations of a file: its variables with their initial values, its enumerations, and the
//! default values of its functions' parameters.

use qc_sema::lower::Qualifier;
use qc_sema::order::{Declaration, Declarator, Enumeration, Init, ValueForm};
use qc_sema::{DefId, DefKind, FileId, order};
use qc_types::Etype;

use super::Compiler;
use super::abort::{Abort, At, Lowered};
use super::function::{FunctionInit, Written};
use crate::Internal;
use crate::program::{Literal, Program, Reloc, ValueType};

impl<'a> Compiler<'a> {
    /// `PR_ParseDefs` at file level (QC-11): each name is made or found, and an initialiser
    /// defines a function (QC-13) or stores a constant (QC-11.6).
    pub(super) fn declaration(&mut self, declaration: &'a Declaration) -> Lowered<()> {
        let written = Written {
            wrap: declaration.qualifiers.contains(&Qualifier::Wrap),
            nested: false,
        };
        if let Some(ty) = declaration.ty
            && let Some(expansion) = self.index.field_expansion(self.file, ty)
        {
            self.program.expand_fields(self.index, expansion).at(ty)?;
        }
        for declarator in &declaration.declarators {
            let name = declarator.name.as_ref().at(declaration.span)?;
            let id = self.declared(name)?;
            self.record_defaults(id, declarator);
            self.array_size_immediates(declarator)?;
            let place = self.program.get_def(self.index, id).at(name.span)?;
            // FTEF-15.5: a weak definition of what is already initialised, and a weak wrap of
            // what is not, is read and left out, its body's statements with it ("if weak,
            // only use the first non-weak version of the function ... ignore the code and
            // stuff").
            let initialised = self
                .index
                .virtual_function(id)
                .map_or(Some(place), |function| self.program.place(function));
            // A function is initialised once its definition holds its number.
            let initialised = initialised
                .and_then(|place| self.program.def(place))
                .is_some_and(|def| def.initialized || self.program.word(def.ofs) != 0);
            if self.options.dialect.has_fteqcc_extensions()
                && declarator.init.is_some()
                && declaration.qualifiers.contains(&Qualifier::Weak)
                && (initialised || written.wrap)
            {
                continue;
            }
            match &declarator.init {
                None => {}
                Some(Init::Value(expr)) => {
                    let span = expr.span;
                    // FTEF-19.79: under FTEQCC a definition already initialised keeps its value
                    // when initialised again: the model has judged a differing value (FTE-22.6),
                    // and one of a `#pragma noref 1` definition is dropped without a word.
                    if self.options.dialect.has_fteqcc_extensions()
                        && self.program.def(place).is_some_and(|def| def.initialized)
                    {
                        continue;
                    }
                    // A literal is stored as it is (QC-20); under FTEQCC an expression is the
                    // value the semantic model folded it to (FTEF-34.9).
                    if let Some(other) = self.field_alias(place, expr)? {
                        self.program
                            .alias_field(self.index, place, other)
                            .at(span)?;
                    } else if let Some(words) = self.wide_value(place, id) {
                        // FTEF-19.81: a 64-bit integer's or a double's two words, as the
                        // model folded them.
                        self.program.initialise_words(place, &words).at(span)?;
                    } else if let Some(words) = self.scalar_literal(place, expr) {
                        self.program.initialise_words(place, &words).at(span)?;
                    } else if let Some(literal) = self.translated_literal(expr) {
                        // FTEF-32.22: the string itself, and a `dotranslate_N` record of it.
                        self.program.initialise(place, &literal).at(span)?;
                        self.program
                            .alias_translation(place, (self.file, span.start))
                            .at(span)?;
                    } else if let Some(literal) = self.literal_of(expr) {
                        self.program.initialise(place, &literal).at(span)?;
                        // FTE-15.9: the literal's `IMMEDIATE` record follows the constant's.
                        if self.options.dialect.has_fteqcc_extensions() && self.constant(place) {
                            self.program.alias_immediate(place).at(span)?;
                        }
                    } else if let Some(value) = self.index.initial_value(id) {
                        self.program
                            .initialise_words(place, value.words())
                            .at(span)?;
                        // FTEF-21.36: an address is relocated by its definition's offset.
                        if let Some(target) = value.relocated_by() {
                            let target = self.program.get_def(self.index, target).at(span)?;
                            let ofs = self.program.def(place).at(span)?.ofs;
                            let bytes = value.words().first().copied().unwrap_or_default();
                            self.program
                                .relocate(ofs, target, Reloc::Address, bytes)
                                .at(span)?;
                        }
                    } else {
                        // FTEF-19.58: a constant of the same type named, a string's or a
                        // vector's, gives its words.
                        let ty = self.program.def(place).at(span)?.ty.clone();
                        let words = self.constant_words(&ty, expr)?;
                        self.program.initialise_words(place, &words).at(span)?;
                    }
                }
                Some(Init::Body(body)) => {
                    // FTEF-9.29: a virtual member's body is the function `CLASS::NAME`.
                    let place = match self.index.virtual_function(id) {
                        Some(function) => {
                            self.program.get_def(self.index, function).at(name.span)?
                        }
                        None => place,
                    };
                    self.function(
                        (&written, declarator),
                        name,
                        (id, place),
                        FunctionInit::Body(body),
                    )?;
                }
                Some(Init::Builtin(builtin)) => {
                    self.function(
                        (&written, declarator),
                        name,
                        (id, place),
                        FunctionInit::Builtin(builtin),
                    )?;
                }
                Some(Init::Aggregate(aggregate)) => {
                    let span = aggregate.span;
                    let def = self.program.def(place).at(span)?;
                    let (ty, count) = (def.ty.clone(), def.count);
                    let words = self.aggregate_words(&ty, count, aggregate)?;
                    self.program.initialise_words(place, &words).at(span)?;
                }
            }
        }
        Ok(())
    }

    /// FTE-13.16: under FTEQCC an array's size is read as an expression
    /// (`QCC_PR_IntConstExpr`), so each literal in it is an immediate made before the array's
    /// globals, in the order written.
    pub(super) fn array_size_immediates(&mut self, declarator: &Declarator) -> Lowered<()> {
        if !self.options.dialect.has_fteqcc_extensions() {
            return Ok(());
        }
        for value in &declarator.size_literals {
            if let Some(literal) = self.literal_of(value) {
                self.program.immediate(&literal).at(value.span)?;
            }
        }
        Ok(())
    }

    /// FTEF-19.76: under FTEQCC, the field `value` names when the definition at `place`, a
    /// field, is defined with it as its value; `None` for any other value.
    fn field_alias(&mut self, place: usize, value: &order::Value) -> Lowered<Option<usize>> {
        let is_field = |program: &Program, place: usize| {
            program
                .def(place)
                .is_some_and(|def| def.ty.field_inner().is_some())
        };
        if !self.options.dialect.has_fteqcc_extensions() || !is_field(&self.program, place) {
            return Ok(None);
        }
        let ValueForm::Name { name, .. } = &value.form else {
            return Ok(None);
        };
        let name = name.as_ref().at(value.span)?;
        let other = self.declare(name)?;
        Ok(is_field(&self.program, other).then_some(other))
    }

    /// FTEF-8.9: the items of each enum written inside `declaration`'s type, a parameter's
    /// `enumflags:float{A, B}` among them, defined with their values before the declaration,
    /// as FTEQCC defines them where it reads the type.
    pub(super) fn nested_enumerations(&mut self, declaration: &Declaration) -> Lowered<()> {
        declaration
            .enumerations
            .iter()
            .try_for_each(|enumeration| self.enumeration(enumeration))
    }

    /// FTE-15.5: an `enum`'s items, each a constant global made in turn and initialised with
    /// its value.
    pub(super) fn enumeration(&mut self, enumeration: &Enumeration) -> Lowered<()> {
        let items = match enumeration {
            Enumeration::Items(items) => items,
            Enumeration::Declared(span) => {
                return Err(Abort::new(Internal::Unsupported, *span));
            }
        };
        for item in items {
            let name = item.name.as_ref().at(item.span)?;
            // FTE-15.9: under FTEQCC a float item's value is made an immediate first
            // (`QCC_MakeFloatConst`, one shared by value) and the item a name for its global,
            // so the `IMMEDIATE` record comes before the item's and the two share the slot.
            let id = self.def_of(name)?;
            let value = self.index.initial_value(id).at(name.span)?;
            if self.options.dialect.has_fteqcc_extensions()
                && self.program.place(id).is_none()
                && let [word] = value.words()
                && self.enum_item_is_float(id)
            {
                let immediate = self
                    .program
                    .immediate(&Literal::Float(f32::from_bits(*word)))
                    .at(name.span)?;
                self.program
                    .alias_def(self.index, id, immediate)
                    .at(name.span)?;
                continue;
            }
            let place = self.declare(name)?;
            self.program
                .initialise_words(place, value.words())
                .at(name.span)?;
        }
        Ok(())
    }

    /// Whether the enum item `id` is a float, as a plain `enum`'s items are (FTE-15.6), rather
    /// than an `int` or another C scalar (FTE-15.7).
    fn enum_item_is_float(&self, id: DefId) -> bool {
        let Some(definition) = self.index.def(id) else {
            return false;
        };
        let written = &definition.ty;
        let ty = match self.index.alias(written) {
            Some(alias) => alias.clone(),
            None => written.clone(),
        };
        ty.fteqcc_scalar().is_none() && ValueType::Of(ty).etype() == Etype::Float
    }

    /// FTE-18.7: the default values the parameters of function `id` are declared with, from
    /// the declarator's own list or its type's, kept with the file they are written in.
    pub(super) fn record_defaults(&mut self, id: DefId, declarator: &'a Declarator) {
        let Some(list) = &declarator.defaults else {
            return;
        };
        // FTE-18.8: with autoprototyping a default the first pass did not find initialised, any
        // but a literal or a field, is no default.
        let kept = |value: &order::Value| {
            !self.options.autoproto || {
                let mut value = value;
                while let ValueForm::Cast(Some(operand)) = &value.form {
                    value = operand;
                }
                match &value.form {
                    ValueForm::Literal(_) => true,
                    ValueForm::Name { name, .. } => name
                        .as_ref()
                        .and_then(|name| self.names.def(self.file, name.span, None))
                        .and_then(|id| self.index.def(id))
                        .is_some_and(|def| def.kind == DefKind::Field),
                    _ => false,
                }
            }
        };
        let defaults: Vec<Option<(FileId, &'a order::Value)>> = list
            .iter()
            .map(|value| {
                value
                    .as_ref()
                    .filter(|value| kept(value))
                    .map(|value| (self.file, value))
            })
            .collect();
        if defaults.iter().any(Option::is_some) {
            self.defaults.insert(id, defaults);
        }
    }

    /// The definition a top-level declarator's name `name` makes or redeclares.
    pub(super) fn declared(&self, name: &order::Name) -> Lowered<DefId> {
        match self.names.def(self.file, name.span, None) {
            Some(id) => Ok(id),
            None => self
                .names
                .global(&name.text)
                .ok_or(Internal::Unresolved)
                .at(name.span),
        }
    }
}

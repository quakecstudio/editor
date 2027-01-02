// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73: qcc/pr_comp.c, PR_GetDef, PR_ParseDefs
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_GetDef, QCC_PR_ParseDefs

//! Declaring a module's top-level definitions and their redeclaration (QC-11, FTEF-17,
//! FTEF-19): the definition list, `qcc`'s and FTEQCC's type comparison of a redeclaration,
//! qualifiers, `extern`, and the functions left undefined at the end (QC-11.8).

pub(super) mod initialiser;
mod qualifiers;
mod redeclaration;
mod undefined;

pub(in crate::resolve) use initialiser::Init;

use std::rc::Rc;

use qc_diag::Code;
use qc_syntax::ast::AstNode;
use redeclaration::TypeCheck;

use crate::lower::{ArrayDim, LiteralValue, Qualifier, RawDecl, RawParamInfo};
use crate::resolve::COMPONENTS;
use crate::resolve::body::Pending;
use crate::resolve::init::Fatal;
use crate::resolve::resolver::{Facts, Resolver};
use crate::resolve::types::{ExpansionScope, MAX_TYPEDEF_DEPTH};
use crate::symbol::{DefId, DefKind, Definition, FileId, Location};
use crate::ty::{FunctionType, Type};

pub(in crate::resolve) use redeclaration::{REPLACEABLE_BUILTINS, Redeclaration};

/// Where a definition being declared comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::resolve) enum Origin {
    /// A declaration in the source.
    #[default]
    Source,
    /// A component `_x`, `_y` or `_z` of a vector being declared (QC-11.7).
    Component,
}

/// What FTEQCC's rules read of a declaration when they make or redeclare its definition.
#[derive(Default)]
pub(in crate::resolve) struct DeclFacts<'d> {
    /// Where it comes from.
    pub(in crate::resolve) origin: Origin,
    /// Whether the caller made the type and array checks of a redeclaration already.
    pub(in crate::resolve) checked: bool,
    /// `GDF_CONST` (FTEF-19.3).
    pub(in crate::resolve) constant: bool,
    /// `GDF_SAVED` (FTEF-19.82): a declaration of the program's with no `nosave`.
    pub(in crate::resolve) saved: bool,
    /// The first array dimension (FTEF-19.8).
    pub(in crate::resolve) array: Option<ArrayDim>,
    /// The function type's parameters (FTEF-19.6).
    pub(in crate::resolve) params: &'d [RawParamInfo],
    /// The unit of a `static` (FTEF-19.12).
    pub(in crate::resolve) statics: Option<FileId>,
    /// The `deprecated` reason (FTEF-19.13).
    pub(in crate::resolve) deprecated: Option<&'d str>,
}

/// What [`Resolver::declare_special`] did with a top-level declaration.
pub(in crate::resolve) enum Special<'a> {
    /// It declared it, with the function bodies it brings.
    Declared(Vec<Pending<'a>>),
    /// It is a plain definition, whose qualifiers' warnings ended it when `qualifier_fatal`.
    Plain { qualifier_fatal: bool },
}

/// How deep a vector's type is read for its components: the type, and a field's type.
const COMPONENT_TYPEDEF_DEPTH: usize = 2;

impl<'a> Resolver<'a> {
    pub(in crate::resolve) fn fact_mut(&mut self, def: DefId) -> Option<&mut Facts> {
        self.defs.facts.get_mut(def.index())
    }

    /// Adds a definition and returns its id. A class member is not a global by its name.
    pub(in crate::resolve) fn push_def(&mut self, def: Definition) -> DefId {
        // FTEF-20.4: `QCC_PR_DummyDef` warns of a definition named as a keyword that is on,
        // which keeps its meaning beside it with `kce` on and is turned off with it off.
        // A class's members are made by `QCC_PR_ParseEntClass`, not as definitions named so,
        // and a type's name, which `declare_special` defines with no type, as a type.
        // An unknown name's `variant` (FTEF-19.69) is warned of where the name is reported.
        let type_name = (def.ty == Type::Unknown && self.types.names.contains(&def.name))
            || def.generated && def.kind == DefKind::Local;
        if self.profile.warns_keyword_names()
            && def.member_of.is_none()
            && !type_name
            && self
                .reading
                .keywords
                .named_definition(&def.name, def.ty.is_function())
                .is_some()
        {
            let what = if self.reading.keywords.coexist() {
                "coexisting"
            } else {
                "disabling"
            };
            let message = format!("\"{}\" keyword used as variable name - {what}", def.name);
            self.report(Code::W0221, def.location, message);
        }
        let id = DefId::new(self.index.defs.len());
        if def.kind.is_global() && def.member_of.is_none() {
            self.defs
                .globals
                .entry(def.name.clone())
                .or_default()
                .push(id);
        }
        self.index.defs.push(def);
        self.defs.facts.push(Facts::default());
        id
    }

    /// A type with the typedef names it holds resolved to the types they name (FTEF-19.9),
    /// as `QCC_TypeForName` gives a typedef's real type.
    pub(in crate::resolve) fn resolved(&self, ty: &Type) -> Type {
        let mut ty = ty.clone();
        for _ in 0..MAX_TYPEDEF_DEPTH {
            let Type::Named(name) = &ty else {
                return ty;
            };
            match self.named(&self.types.typedefs, name.as_ref()) {
                Some(aliased) => ty = aliased.clone(),
                None => return ty,
            }
        }
        ty
    }

    /// The type of a vector's components, or of a `.vector` field's, with the typedefs that
    /// name either read through (FTEF-19.92): `QCC_PR_DummyDef` tests the type a typedef
    /// names.
    pub(in crate::resolve) fn component(&self, ty: &Type) -> Option<Type> {
        self.resolved_deep(ty, COMPONENT_TYPEDEF_DEPTH).component()
    }

    /// `ty` with every typedef in it resolved, what a pointer points to, a field holds and a
    /// function takes and returns included, as FTEQCC's types are once `QCC_PR_ParseType` has
    /// read them; `depth` bounds a typedef that names itself through a pointer.
    pub(in crate::resolve) fn resolved_deep(&self, ty: &Type, depth: usize) -> Type {
        let ty = self.resolved(ty);
        let Some(depth) = depth.checked_sub(1) else {
            return ty;
        };
        match ty {
            Type::Pointer(inner) => Type::Pointer(Rc::new(self.resolved_deep(&inner, depth))),
            Type::Field(inner) => Type::Field(Rc::new(self.resolved_deep(&inner, depth))),
            Type::Function(func) => Type::Function(Rc::new(FunctionType {
                ret: self.resolved_deep(&func.ret, depth),
                params: func
                    .params
                    .iter()
                    .map(|p| self.resolved_deep(p, depth))
                    .collect(),
                variadic: func.variadic,
                labels: func.labels.clone(),
                varargs: func.varargs,
                count: func.count,
            })),
            Type::Unknown | Type::Simple(_) | Type::Named(_) => ty,
        }
    }

    /// Declares, or redeclares, a global-scope name (QC-11.5), and the components of a
    /// vector or vector field it declares anew (QC-11.7).
    ///
    /// A name already in scope with the same type refers to the same definition; declaring
    /// it with a different type is QCD-3.5; initialising it a second time is QCD-3.6
    /// (QC-11.5), unless FTE-22.6 accepts it. Returns the [`DefId`] the name resolves to.
    pub(in crate::resolve) fn declare_global(
        &mut self,
        name: &str,
        ty: &Type,
        kind: DefKind,
        location: Location,
        init: Init<'_>,
    ) -> DefId {
        self.declare_global_with(name, ty, kind, location, init, &DeclFacts::default())
    }

    /// [`Resolver::declare_global`] with what FTEQCC's redeclaration rules read of the
    /// declaration (FTEF-19).
    pub(in crate::resolve) fn declare_global_with(
        &mut self,
        name: &str,
        ty: &Type,
        kind: DefKind,
        location: Location,
        init: Init<'_>,
        decl: &DeclFacts<'_>,
    ) -> DefId {
        // FTEF-14.95: a merged definition of the name is found only by a declaration.
        let found = self
            .lookup_global(name)
            .or_else(|| self.claim_merged(name, ty, kind, location, decl));
        if let Some(existing) = found {
            // QC-11.5: a name declared again names the definition it redeclares, unless
            // FTEQCC replaces that definition below.
            let at = self.index.redeclarations.len();
            self.redeclared(location, existing);
            let redeclaration = Redeclaration {
                existing,
                name,
                ty,
                location,
                init,
                params: decl.params,
                array: decl.array,
            };
            if decl.checked {
                self.redeclare(&redeclaration);
                return existing;
            }
            match self.check_redeclared_type(&redeclaration, decl.origin) {
                TypeCheck::Same => {
                    if !self.check_array(&redeclaration, false) {
                        self.redeclare(&redeclaration);
                    }
                    return existing;
                }
                TypeCheck::Ignored => {
                    self.redeclare(&redeclaration);
                    return existing;
                }
                TypeCheck::Mismatch => return existing,
                TypeCheck::Replaced => {
                    self.index.redeclarations.truncate(at);
                    if let Some(defs) = self.defs.globals.get_mut(name) {
                        defs.retain(|d| *d != existing);
                    }
                }
            }
        }
        let id = self.push_def(Definition {
            name: name.to_owned(),
            ty: ty.clone(),
            kind,
            location,
            owner: None,
            initialized: init.is_initialized(),
            member_of: None,
            generated: false,
        });
        let constant = decl.constant;
        let statics = decl.statics;
        // FTEF-21.41: `def->isstatic`.
        if statics.is_some() {
            self.index.statics.insert(id);
        }
        let field_component = decl.origin == Origin::Component
            && self.profile.field_components_typed_apart()
            && kind == DefKind::Field;
        if let Some(facts) = self.fact_mut(id) {
            facts.constant = constant;
            facts.saved = decl.saved;
            facts.array = decl.array;
            facts.params = decl.params.to_vec();
            facts.field_component = field_component;
            facts.statics = statics;
            facts.deprecated = decl.deprecated.map(str::to_owned);
        }
        if let Init::Literal(literal) = init {
            self.note_builtin_function(id, name, literal);
            self.defs.literals.insert(id, literal.clone());
        }
        // QC-11.7: `PR_GetDef` makes `name_x`, `name_y` and `name_z` for a new vector, and
        // `.float` fields of the same names for a new `.vector` field. QC-11.11: the vector's
        // initialiser does not initialise them under the vanilla profile; FTEQCC gives them
        // the vector's initialised state and its words (FTEF-19.58).
        // FTEF-19.92: a typedef naming `vector` makes them too, as `QCC_PR_DummyDef` tests the
        // type the typedef names.
        if decl.array.is_none()
            && let Some(component) = self.component(ty)
        {
            let component_kind = component.top_level_kind();
            let words = match init {
                Init::Literal(LiteralValue::Vector(words)) => Some(*words),
                Init::Literal(_) | Init::Opaque | Init::Uninitialized => None,
            };
            for (index, suffix) in COMPONENTS.iter().enumerate() {
                let component_name = format!("{name}{suffix}");
                let word = words
                    .and_then(|w| w.get(index).copied())
                    .map(LiteralValue::Float);
                let component_init =
                    if init.is_initialized() && self.profile.components_initialised() {
                        Init::given(word.as_ref())
                    } else {
                        Init::Uninitialized
                    };
                let facts = DeclFacts {
                    origin: Origin::Component,
                    constant,
                    statics,
                    ..DeclFacts::default()
                };
                if self.profile.components_initialised()
                    && self.lookup_global(&component_name).is_some()
                {
                    // FTEF-19.58: FTEQCC makes the components with `QCC_PR_DummyDef`, which
                    // looks for no earlier definition, so an earlier one of the name stays.
                    continue;
                }
                self.declare_global_with(
                    &component_name,
                    &component,
                    component_kind,
                    location,
                    component_init,
                    &facts,
                );
            }
        }
        id
    }

    /// Records that the declaration at `location` declares `def` again (QC-11.5); returns
    /// `def`.
    /// Marks `def` initialised (QC-11.5).
    pub(in crate::resolve) fn mark_initialized(&mut self, def: DefId) {
        if let Some(d) = self.index.defs.get_mut(def.index()) {
            d.initialized = true;
        }
    }

    /// Records the builtin function FTEQCC makes for `def` when `literal` is a builtin, unless
    /// one with its number and engine name was made before (FTE-23.17).
    pub(in crate::resolve) fn note_builtin_function(
        &mut self,
        def: DefId,
        name: &str,
        literal: &LiteralValue,
    ) {
        if let Some(key) = literal.builtin_function(name) {
            self.defs.builtin_functions.entry(key).or_insert(def);
        }
    }

    /// What [`Resolver::declare_top_level`] declares before a plain definition: a type's
    /// name, an enum's item, a `Class::member` and a definition `alias` gives (FTEF-21.9), each
    /// of its own; a declaration whose type names no type, nothing; and the warnings of the
    /// qualifiers.
    pub(in crate::resolve) fn declare_special(
        &mut self,
        file: FileId,
        decl: &'a RawDecl,
        location: Location,
    ) -> Special<'a> {
        if let Some(kind) = decl.type_kind {
            self.types.names.insert(decl.name.clone());
            self.declare_type_name(kind, decl, location);
            // FTEF-17.1: a type's name may be declared again, a class first forward and then
            // with its body, and a typedef in more than one header.
            let def = self.declare_global(
                &decl.name,
                &Type::Unknown,
                DefKind::Global,
                location,
                Init::Uninitialized,
            );
            // FTEF-21.41: `QCC_PR_NewType` makes the type once, where its name is first read.
            if self.types.type_defs.insert(def) {
                self.index.type_names.push(def);
            }
            if let Some(class) = &decl.class {
                return Special::Declared(self.declare_class(file, def, class));
            }
            return Special::Declared(Vec::new());
        }
        if decl.type_only {
            self.check_type_names(&decl.ty, &[], decl.span.start, location);
            // FTEF-6.40: `.union { ... };` and `.struct { ... };` declare their members' fields.
            if self.profile.type_declarations()
                && let Type::Field(inner) = &decl.ty
            {
                let at = (ExpansionScope::Global, location);
                self.expand_union_to_fields((file, decl.span), inner, at);
            }
            return Special::Declared(Vec::new());
        }
        if self.profile.type_declarations()
            && let Some(item) = &decl.enum_item
        {
            self.declare_enum_item(file, decl, item, location);
            return Special::Declared(Vec::new());
        }
        if self.profile.type_declarations()
            && self.check_type_names(&decl.ty, &[], decl.span.start, location)
        {
            return Special::Declared(Vec::new());
        }
        let qualifier_fatal = self.profile.qualifiers() && self.warn_qualifiers(decl, location);
        if let Some(scope) = &decl.scope
            && self.profile.type_declarations()
        {
            return Special::Declared(self.define_member(file, scope, decl, location));
        }
        if self.profile.qualifiers()
            && let Some(target) = decl.alias()
        {
            self.declare_alias_def(
                None,
                &decl.name,
                &decl.ty,
                target,
                decl.initialized(),
                location,
            );
            return Special::Declared(Vec::new());
        }
        Special::Plain { qualifier_fatal }
    }

    /// Declares one top-level declaration, and returns the function bodies it brings, to
    /// resolve now or, with autoprototyping, after every declaration (FTE-22.3).
    pub(in crate::resolve) fn declare_top_level(
        &mut self,
        file: FileId,
        decl: &'a RawDecl,
    ) -> Vec<Pending<'a>> {
        let location = self.at(file, decl.span);
        // FTEF-19.66: `if (!strcmp(classname, name)) ; else QCC_PR_ParseWarning(ERR_NOTATYPE,
        // ...)`, an error that does not end the definition.
        if decl.untyped && decl.scope.as_deref() != Some(decl.name.as_str()) {
            let class = decl.scope.as_deref().unwrap_or_default();
            let message = format!(
                "no type specified for {class}::{}. this is only allowed for constructors",
                decl.name
            );
            self.report(Code::E0376, location, message);
        }
        // FTEF-19.67: `if (inlinefunction) QCC_PR_ParseWarning(WARN_UNSAFEFUNCTIONRETURNTYPE,
        // ...)`, for a typedef too.
        if decl.returns_function {
            let message =
                "Function returning function. Is this what you meant? (suggestion: use typedefs)";
            self.report(Code::W0320, location, message.to_owned());
        }
        let qualifier_fatal = match self.declare_special(file, decl, location) {
            Special::Declared(pending) => return pending,
            Special::Plain { qualifier_fatal } => qualifier_fatal,
        };
        if self.profile.qualifiers() {
            self.warn_autocvar(decl, location);
        }
        // FTEF-6.37: a field whose type is a struct with no body so far reads the struct's size
        // that is not there ("type NAME not fully defined yet").
        if self.profile.type_declarations()
            && let Type::Field(inner) = &decl.ty
            && self.incomplete_struct(inner, None)
        {
            let message = format!("type {} not fully defined yet", inner.fteqcc_name());
            self.report(Code::E0255, location, message);
            return Vec::new();
        }
        // FTE-11, FTEF-15.5: a `var` of function type holds a function; it defines none.
        let resolved_ty = self.resolved(&decl.ty);
        // FTE-17.7: an array of functions is a global holding functions, no function.
        // A `const` C function pointer is a constant, the function itself (FTEF-21.7).
        let pointer_var = decl.pointer_var && !decl.has(&Qualifier::Const);
        let kind = if (decl.has(&Qualifier::Var) || pointer_var || decl.array.is_some())
            && resolved_ty.is_function()
        {
            DefKind::Global
        } else {
            resolved_ty.top_level_kind()
        };
        let pending = |def: DefId| {
            decl.body()
                .map_or_default(|body| vec![(file, def, None, body, Some(decl))])
        };
        // FTEF-19.6: the default values are read with the type, before the name, so a fatal
        // error in one ends the declaration before it defines or checks the name.
        if self.profile.definition_checks() && self.check_defaults(file, decl) {
            return Vec::new();
        }
        // FTEF-14.95: `QCC_PR_GetDef` claims a merged definition of the name before the
        // initialiser is checked, so a body for a merged function is a redeclaration of one.
        if self.lookup_global(&decl.name).is_none() {
            let facts = DeclFacts {
                constant: Self::constant_at_file_level(decl),
                ..DeclFacts::default()
            };
            self.claim_merged(&decl.name, &decl.ty, kind, location, &facts);
        }
        let existing = match self.find_existing(decl, location) {
            Ok(existing) => existing,
            Err(found) => return pending(found),
        };
        let mut aborted = qualifier_fatal;
        // FTEF-19.12: `static` on a name another file defined is "can't redefine non-static
        // as static".
        if self.profile.qualifiers()
            && decl.is_static()
            && let Some(existing) = existing
            && self
                .index
                .def(existing)
                .is_some_and(|d| d.location.file != location.file)
        {
            self.report(
                Code::E0231,
                location,
                "can't redefine non-static as static".to_owned(),
            );
            aborted = true;
        }
        let literal = if aborted {
            Err(Fatal)
        } else {
            self.read_initialiser(file, decl, existing)
        };
        let aborted = literal.is_err();
        // FTEF-15.5: a definition marked `wrap`, `weak` or `accumulate`, or one after such a
        // definition, is given again without "NAME redeclared"; an `extern` one has its body
        // elsewhere.
        let replaces =
            decl.redefinable() || existing.is_some_and(|d| self.defs.redefinable.contains(&d));
        let external = self.is_extern(decl) && self.resolved(&decl.ty).is_function();
        let shared = decl.has(&Qualifier::Shared);
        let initialized = decl.initialized() || external || (self.profile.qualifiers() && shared);
        let marks_only = (external || shared) && !decl.initialized();
        let init = if aborted || (replaces && existing.is_some()) || marks_only || !initialized {
            Init::Uninitialized
        } else {
            Init::given(literal.as_ref().ok().and_then(Option::as_ref))
        };
        // FTEF-17.9: a builtin given for a function that has a body is a warning, and the
        // function keeps its body.
        if self.profile.definition_checks()
            && !aborted
            && decl.is_builtin()
            && let Some(existing) = existing
            && self.defs.bodies.contains(&existing)
            && !self.defs.unused.contains(&existing)
        {
            self.report(
                Code::W0206,
                location,
                "incompatible redeclaration. Ignoring replacement of qc function with builtin."
                    .to_owned(),
            );
            self.redeclared(location, existing);
            return Vec::new();
        }
        let statics = (self.profile.qualifiers() && decl.is_static()).then_some(self.reading.unit);
        let facts = DeclFacts {
            origin: Origin::Source,
            checked: true,
            constant: Self::constant_at_file_level(decl),
            // `if (!nosave) gd_flags |= GDF_SAVED;`
            saved: !decl.has(&Qualifier::Nosave),
            array: self.array_of(decl),
            params: &decl.params,
            statics,
            deprecated: decl.deprecated(),
        };
        let def = self.declare_global_with(&decl.name, &decl.ty, kind, location, init, &facts);
        self.note_declaration(file, decl, def);
        if aborted {
            return pending(def);
        }
        if (replaces && initialized) || marks_only {
            self.mark_initialized(def);
        }
        self.note_definition(file, decl, def);
        pending(def)
    }

    /// Records what the declaration `decl` says of the definition `def` it makes or declares
    /// again, `aborted` or not.
    fn note_declaration(&mut self, file: FileId, decl: &RawDecl, def: DefId) {
        let shared = decl.has(&Qualifier::Shared);
        // FTEF-21.41: the comment after the declaration's `;` is the last definition's.
        if let Some(semicolon) = decl.semicolon {
            let at = self.at(file, semicolon);
            self.index.comment_marks.push((def, at));
        }
        // FTEF-21.41: `def->s_line` is set where the definition is first made.
        if let Some(made) = decl.made_at {
            let at = self.at(file, made);
            self.index.made_places.entry(def).or_insert(at);
        }
        if let Some(f) = self.fact_mut(def) {
            f.shared |= shared;
            f.accumulate |= decl.has(&Qualifier::Accumulate);
            // FTEQCC's `noref` marks a definition referenced too (`def->referenced = true;`).
            f.referenced |= decl.is_noref();
            if let Some(aggregate) = &decl.aggregate {
                f.elements = Some(aggregate.init.elements.len());
            }
        }
        if decl.has(&Qualifier::Accumulate) {
            self.index.accumulated.insert(def);
        }
        if decl.has(&Qualifier::Used) {
            self.index.kept.insert(def);
        }
        if shared {
            self.index.shared.insert(def);
        }
    }

    /// Records that `decl` defines `def`: its body, and whether a later definition may replace
    /// this one (FTEF-15.5).
    fn note_definition(&mut self, file: FileId, decl: &RawDecl, def: DefId) {
        // FTEF-22.5: `if (externfnc && !pr_scope) { ... def->isextern = true; }`.
        // `QCC_PR_FinishCompilation` checks the constant ones, every function but a `var` one.
        let external = self.is_extern(decl) && self.resolved(&decl.ty).is_function();
        let constant = !decl.has(&Qualifier::Var) && !decl.pointer_var;
        if self.profile.qualifiers() && external && constant {
            self.index.externs.insert(def);
        }
        if let Some(f) = self.fact_mut(def) {
            f.builtin |= decl.is_builtin();
        }
        if let Some(body) = decl.body() {
            self.defs.bodies.insert(def);
            // FTEF-21.41: `func->line = pr_source_line;` where the body starts.
            if let Some(syntax) = &body.syntax {
                let start = AstNode::syntax(syntax).span().start;
                let at = self.at(file, qc_diag::Span::new(start, start));
                self.index.body_starts.insert(def, at);
            }
        }
        if decl.has(&Qualifier::Weak) || decl.has(&Qualifier::Accumulate) || decl.accessor_body {
            self.defs.redefinable.insert(def);
        } else if decl.initialized()
            && !self
                .defs
                .facts
                .get(def.index())
                .is_some_and(|f| f.accumulate)
        {
            self.defs.redefinable.remove(&def);
        }
    }

    /// The first array dimension of `decl`, its size folded when it is an expression
    /// (FTEF-19.62).
    pub(in crate::resolve) fn array_of(&self, decl: &RawDecl) -> Option<ArrayDim> {
        match (decl.array, self.folded_sizes.get(&decl.span.start)) {
            (Some(ArrayDim::Unknown), Some(&size)) => Some(ArrayDim::Sized(size)),
            (array, _) => array,
        }
    }
}

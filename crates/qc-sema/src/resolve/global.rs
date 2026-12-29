// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73: qcc/pr_comp.c, PR_GetDef, PR_ParseDefs
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_GetDef, QCC_PR_ParseDefs
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, typecmp, typecmp_lax
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qccmain.c, QCC_PR_FinishCompilation

//! Declaring a module's top-level definitions and their redeclaration (QC-11, FTEF-17,
//! FTEF-19): the definition list, `qcc`'s and FTEQCC's type comparison of a redeclaration,
//! qualifiers, `extern`, and the functions left undefined at the end (QC-11.8).

use crate::resolve::resolver::Facts;
use crate::resolve::resolver::Resolver;
use std::collections::HashSet;
use std::rc::Rc;

use qc_diag::Code;
use qc_syntax::ast::AstNode;
use qc_syntax::c_scalar::CScalar;

use crate::lower::{
    ArrayDim, Binum, ExternBase, LiteralValue, Qualifier, RawAggregate, RawDecl, RawParamInfo,
};
use crate::resolve::COMPONENTS;
use crate::resolve::FileDiagnostic;
use crate::resolve::aggregate::{AggregateSite, Initialised};
use crate::resolve::body::Pending;
use crate::resolve::init::Fatal;
use crate::resolve::init::Holder;
use crate::resolve::types::{ExpansionScope, MAX_TYPEDEF_DEPTH};
use crate::symbol::{DefId, DefKind, Definition, FileId, Location, Reference};
use crate::ty::{FunctionType, Type};

/// The builtins FTEQCC keeps the first declaration of when a later one gives another type,
/// with a warning (FTEF-19.7): `QCC_PR_GetDef`'s "selfish lazy hack".
pub(in crate::resolve) const MISDECLARED_BUILTINS: [&str; 3] =
    ["droptofloor", "callfunction", "trailparticles"];

/// The functions a body may replace a builtin of with a warning, not an error (FTEF-19.57).
pub(in crate::resolve) const REPLACEABLE_BUILTINS: [&str; 2] = ["anglemod", "crossproduct"];

/// The initialiser of a declaration, as redeclaration sees it (QC-11.5, FTE-22.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::resolve) enum Init<'a> {
    /// It has none.
    Uninitialized,
    /// It has one whose value FTEQCC does not compare: an expression, an aggregate, a body,
    /// or any under the vanilla profile (QCD-3.6).
    Opaque,
    /// It has a single literal value.
    Literal(&'a LiteralValue),
}

impl<'a> Init<'a> {
    /// An initialiser that is given, with `literal` its value when it is a literal.
    pub(in crate::resolve) const fn given(literal: Option<&'a LiteralValue>) -> Self {
        match literal {
            None => Self::Opaque,
            Some(literal) => Self::Literal(literal),
        }
    }

    /// Whether the declaration has an initialiser.
    pub(in crate::resolve) const fn is_initialized(self) -> bool {
        !matches!(self, Self::Uninitialized)
    }

    /// The literal value, when it is one.
    pub(in crate::resolve) const fn literal(self) -> Option<&'a LiteralValue> {
        match self {
            Self::Literal(literal) => Some(literal),
            Self::Uninitialized | Self::Opaque => None,
        }
    }
}

/// Whether two function types' parameter lists are the same under FTEQCC's `typecmp`, beside
/// the types the model compares: two default values, where both have one, must be equal
/// (FTEF-19.6).
pub(in crate::resolve) fn defaults_agree(a: &[RawParamInfo], b: &[RawParamInfo]) -> bool {
    a.iter()
        .zip(b)
        .all(|(a, b)| match (&a.default_literal, &b.default_literal) {
            (Some(x), Some(y)) => x == y,
            _ => true,
        })
}

/// A redeclaration of a name already defined: what the earlier definition is, and what the
/// new declaration says.
pub(in crate::resolve) struct Redeclaration<'r> {
    pub(in crate::resolve) existing: DefId,
    pub(in crate::resolve) name: &'r str,
    pub(in crate::resolve) ty: &'r Type,
    pub(in crate::resolve) location: Location,
    pub(in crate::resolve) init: Init<'r>,
    pub(in crate::resolve) params: &'r [RawParamInfo],
    pub(in crate::resolve) array: Option<ArrayDim>,
}

/// What a redeclaration's type check concluded (FTEF-19.7).
pub(in crate::resolve) enum TypeCheck {
    /// The types agree, or FTEQCC accepts the difference.
    Same,
    /// FTEQCC keeps the first declaration and ignores this one.
    Ignored,
    /// The earlier definition is replaced by a new one (a `noref` variable).
    Replaced,
    /// A type mismatch, reported.
    Mismatch,
}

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

    /// Whether a redeclaration's type `ty` matches the earlier `old` (QC-11.5): equal, or
    /// either unknown; under FTEQCC also when the model does not follow either (FTEF-17.21).
    pub(in crate::resolve) fn same_type(&self, old: &Type, ty: &Type) -> bool {
        if self.profile.redeclaration_by_typecmp() {
            self.typecmp(old, ty)
        } else {
            old.redeclares_in_qcc(ty)
        }
    }

    /// FTEQCC's `typecmp_lax` of a redeclaration (FTEF-19.7, FTEF-19.70): of a function, the
    /// return types and the parameters both lists have the same, a class's or struct's by its
    /// name, and every parameter one list has beyond the other `optional`, whether either is
    /// variadic not mattering; of any other type, `typecmp_lax`, which takes an accessor for its
    /// base.
    pub(in crate::resolve) fn lax_same(
        &self,
        old: &Type,
        old_params: &[RawParamInfo],
        ty: &Type,
        params: &[RawParamInfo],
    ) -> bool {
        let (Type::Function(a), Type::Function(b)) = (old, ty) else {
            return self.typecmp_lax(old, ty);
        };
        if !self.typecmp_lax(&a.ret, &b.ret) {
            return false;
        }
        let shared = a.params.len().min(b.params.len());
        let types_agree = a
            .params
            .iter()
            .zip(&b.params)
            .all(|(x, y)| self.same_param(x, y, MAX_TYPEDEF_DEPTH));
        let outs_agree = old_params
            .iter()
            .zip(params)
            .all(|(x, y)| x.passing.comes_back() == y.passing.comes_back());
        let optional_beyond = |list: &[Type], info: &[RawParamInfo]| {
            (shared..list.len()).all(|i| info.get(i).is_some_and(|p| p.optional))
        };
        types_agree
            && outs_agree
            && defaults_agree(old_params, params)
            && optional_beyond(&a.params, old_params)
            && optional_beyond(&b.params, params)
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

    fn redeclared(&mut self, location: Location, def: DefId) -> DefId {
        self.index.redeclarations.push(Reference { location, def });
        def
    }

    /// The type check of a redeclaration (QC-11.5, FTEF-19.7), with FTEQCC's rules for the
    /// differences it accepts, for a declaration from `origin`.
    pub(in crate::resolve) fn check_redeclared_type(
        &mut self,
        r: &Redeclaration<'_>,
        origin: Origin,
    ) -> TypeCheck {
        let Some(def) = self.index.defs.get(r.existing.index()) else {
            return TypeCheck::Mismatch;
        };
        let old = def.ty.clone();
        let kind = def.kind;
        let facts = self.defs.facts.get(r.existing.index());
        let field_component = facts.is_some_and(|f| f.field_component);
        let referenced = facts.is_some_and(|f| f.referenced);
        let params = facts.map_or(&[][..], |f| f.params.as_slice());
        let defaults_ok = defaults_agree(params, r.params);
        let resolved_old = self.resolved(&old);
        let resolved_ty = self.resolved(r.ty);
        let lax = self.lax_same(&resolved_old, params, &resolved_ty, r.params);
        // QC-11.12: a vector field's component has `qcc`'s `type_floatfield`, which no `.float`
        // written in the source is, and only another component's lookup has.
        if self.profile.field_components_typed_apart()
            && field_component != (origin == Origin::Component)
            && kind == DefKind::Field
        {
            self.mismatch(r.name, r.location, &old, r.ty);
            return TypeCheck::Mismatch;
        }
        let same =
            self.same_type(&old, r.ty) && (!self.profile.redeclaration_by_typecmp() || defaults_ok);
        if same {
            return TypeCheck::Same;
        }
        if !self.profile.redeclaration_by_typecmp() {
            self.mismatch(r.name, r.location, &old, r.ty);
            return TypeCheck::Mismatch;
        }
        let (old, ty) = (resolved_old, resolved_ty);
        // FTEF-19.7: at file level a difference only in optional arguments is a warning, and
        // a declaration with more parameters gives the definition its type.
        if lax {
            let silent = match (&old, &ty) {
                (Type::Function(a), Type::Function(b)) => {
                    a.params.len() == b.params.len() && a.variadic && !b.variadic
                }
                _ => false,
            };
            if !silent {
                self.report(
                    Code::W0209,
                    r.location,
                    format!(
                        "Optional arguments differ on redeclaration of {}. {}, should be {}",
                        r.name,
                        self.type_name(&ty),
                        self.type_name(&old)
                    ),
                );
            }
            if let (Type::Function(a), Type::Function(b)) = (&old, &ty)
                && b.params.len() > a.params.len()
            {
                let new_ty = r.ty.clone();
                if let Some(def) = self.index.defs.get_mut(r.existing.index()) {
                    def.ty = new_ty;
                }
                let params = r.params.to_vec();
                if let Some(facts) = self.fact_mut(r.existing) {
                    facts.params = params;
                }
            }
            return TypeCheck::Same;
        }
        if MISDECLARED_BUILTINS.contains(&r.name) {
            self.report(
                Code::W0210,
                r.location,
                format!(
                    "{} builtin was wrongly redefined as {}. ignoring later definition",
                    r.name,
                    ty.fteqcc_name()
                ),
            );
            return TypeCheck::Ignored;
        }
        if self.inputs.extensions.contains(&r.location.file) && old.is_function() {
            self.report(
                Code::W0210,
                r.location,
                format!(
                    "{} builtin was redefined as {}. ignoring alternative definition",
                    r.name,
                    ty.fteqcc_name()
                ),
            );
            return TypeCheck::Ignored;
        }
        if self.defs.unused.contains(&r.existing) && !referenced {
            self.report(
                Code::W0211,
                r.location,
                format!(
                    "Type redeclaration of {} {} replaces existing variable",
                    ty.fteqcc_name(),
                    r.name
                ),
            );
            return TypeCheck::Replaced;
        }
        // FTEF-19.7: "c89-style dumb redeclarations": `T(...)` of a function already declared.
        if let (Type::Function(_), Type::Function(b)) = (&old, &ty)
            && b.variadic
            && b.params.is_empty()
        {
            return TypeCheck::Ignored;
        }
        self.mismatch(r.name, r.location, &old, r.ty);
        TypeCheck::Mismatch
    }

    /// The checks of a global's initialiser before its value is read: what `QCC_PR_ParseDefs`
    /// reports at the `=` (FTEF-19.57), an array's value and dimensions (FTEF-19.8) and a braced
    /// initialiser read against the type (FTEF-19.47). Returns whether the declaration was
    /// aborted.
    fn check_initialiser_shape(
        &mut self,
        file: FileId,
        decl: &RawDecl,
        existing: Option<DefId>,
        location: Location,
    ) -> bool {
        if self.profile.definition_checks()
            && (self.check_initialisation(decl, existing, location)
                || self.check_array_value(file, self.array_of(decl), &decl.ty, decl.value.as_ref())
                || self.check_array_declaration(file, decl, location))
        {
            return true;
        }
        let Some(aggregate) = decl
            .aggregate
            .as_ref()
            .filter(|_| self.profile.fteqcc_diagnostics())
        else {
            return false;
        };
        let def = Initialised {
            name: &decl.name,
            holder: Holder::Global,
        };
        // FTEF-19.62: a folded size bounds the initialiser as a written one does.
        let sized;
        let aggregate = match (self.array_of(decl), aggregate.sizes.split_first()) {
            (Some(ArrayDim::Sized(size)), Some((None, rest))) => {
                let mut sizes = vec![Some(size)];
                sizes.extend_from_slice(rest);
                sized = RawAggregate {
                    sizes,
                    ..aggregate.clone()
                };
                &sized
            }
            _ => aggregate,
        };
        self.check_aggregate(file, aggregate, &decl.ty, def, AggregateSite::Global)
            .is_err()
    }

    pub(in crate::resolve) fn mismatch(
        &mut self,
        name: &str,
        location: Location,
        old: &Type,
        ty: &Type,
    ) {
        // QCD-3.5: `PR_GetDef` finds the earlier definition with another type.
        // FTEF-23.8: `TypeName` prints `type_bint` by its own name, which a cast does not.
        let shown = |ty: &Type| match ty.fteqcc_scalar() {
            Some(CScalar::Bool) => "__bint".to_owned(),
            _ => self.type_name(ty),
        };
        let message = if self.profile.fteqcc_diagnostics() {
            format!(
                "Type mismatch on redeclaration of {name}. {}, should be {}",
                shown(ty),
                shown(old)
            )
        } else {
            format!("Type mismatch on redeclaration of {name}")
        };
        self.report(Code::E0205, location, message);
    }

    /// FTEF-19.8: under FTEQCC a redeclaration gives the same array size as the definition,
    /// where it gives a size: `QCC_PR_GetDef` compares `def->arraysize != arraysize &&
    /// arraysize>=0`. An unsized definition takes the size. `local` spaces its message as
    /// FTEQCC's local branch does. Returns whether the sizes differ, a fatal error.
    pub(in crate::resolve) fn check_array(&mut self, r: &Redeclaration<'_>, local: bool) -> bool {
        if !self.profile.definition_checks() {
            return false;
        }
        let size = |dim: Option<ArrayDim>| match dim {
            None => Some(0),
            Some(ArrayDim::Sized(n)) => Some(n),
            Some(ArrayDim::Unsized | ArrayDim::Unknown) => None,
        };
        let old = self
            .defs
            .facts
            .get(r.existing.index())
            .and_then(|f| f.array);
        let (Some(new), Some(was)) = (size(r.array), size(old)) else {
            if matches!(old, Some(ArrayDim::Unsized))
                && let Some(facts) = self.fact_mut(r.existing)
            {
                facts.array = r.array;
            }
            return false;
        };
        if new != was {
            let message = if local {
                format!(
                    "Array sizes for redecleration of {} do not match ({was} -> {new})",
                    r.name
                )
            } else {
                format!(
                    "Array sizes for redecleration of {} do not match ({was}->{new})",
                    r.name
                )
            };
            self.report(Code::E0220, r.location, message);
            return true;
        }
        false
    }

    /// Handles the initialiser of a redeclaration of an existing definition (QC-11.5).
    pub(in crate::resolve) fn redeclare(&mut self, r: &Redeclaration<'_>) {
        let Some(def) = self.index.defs.get(r.existing.index()) else {
            return;
        };
        if !r.init.is_initialized() {
            return;
        }
        let literal = r.init.literal();
        let existing = r.existing;
        let name = r.name;
        if def.initialized {
            // FTE-22.6: FTEQCC compares a second initialiser with the first and accepts it
            // when the two are the same value; FTEF-17.8: it does not compare them when the
            // first is `noref`.
            let same = self.profile.reinitialise_with_same_value()
                && (literal.is_some_and(|literal| self.same_value(existing, name, literal))
                    || self.defs.unused.contains(&existing));
            if !same
                && self.profile.reinitialise_with_same_value()
                && self.parseentitydata(existing, name)
            {
                self.report(
                    Code::W0223,
                    r.location,
                    "incompatible redeclaration. Please validate builtin numbers. \
                     parseentitydata is #613"
                        .to_owned(),
                );
                return;
            }
            if !same {
                // FTE-23.17: FTEQCC makes a new builtin function for a builtin it reuses none
                // for.
                if let Some(literal) = literal {
                    self.note_builtin_function(existing, name, literal);
                }
                if !self.profile.reinitialise_with_same_value() {
                    // QCD-3.6: initialising a name that is already initialised.
                    self.report(Code::E0206, r.location, format!("{name} redeclared"));
                } else if literal.is_some() || matches!(r.ty, Type::Function(_)) {
                    // FTE-22.6: a constant's other words are "incompatible redeclaration"; a
                    // value that is no constant was "not constant" and is not compared.
                    let message = "incompatible redeclaration".to_owned();
                    self.report(Code::E0363, r.location, message);
                }
            }
            return;
        }
        self.mark_initialized(existing);
        if let Some(literal) = literal {
            self.note_builtin_function(existing, name, literal);
            self.defs.literals.insert(existing, literal.clone());
        }
    }

    /// FTEF-19.58: FTEQCC accepts `parseentitydata` given another builtin after `#608` or
    /// `#613`, "dpextensions is WRONG", and makes it `#613`.
    pub(in crate::resolve) fn parseentitydata(&mut self, existing: DefId, name: &str) -> bool {
        if name != "parseentitydata" {
            return false;
        }
        let Some(LiteralValue::Builtin { number, .. }) = self.defs.literals.get_mut(&existing)
        else {
            return false;
        };
        if !matches!(number.get(), 608 | 613) {
            return false;
        }
        *number = Binum::new(613);
        true
    }

    /// Whether `literal`, initialising `existing` (named `name`) again, is the value it has
    /// (FTE-22.6, FTEF-17.10). A builtin is when FTEQCC reuses `existing`'s builtin function
    /// for it (FTE-23.17): the one it made first with the same number and engine name, the
    /// definition's own name standing in for none.
    pub(in crate::resolve) fn same_value(
        &self,
        existing: DefId,
        name: &str,
        literal: &LiteralValue,
    ) -> bool {
        let Some(first) = self.defs.literals.get(&existing) else {
            return false;
        };
        match (first.builtin_function(name), literal.builtin_function(name)) {
            (Some(first), Some(key)) => {
                first == key && self.defs.builtin_functions.get(&key) == Some(&existing)
            }
            _ => first == literal,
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

    /// FTEF-19.3: whether FTEQCC makes a new definition of `decl` a constant: `const`, or, at
    /// file level and not `var`, initialised, a function or a field (`GDF_CONST`). An
    /// `autocvar_` never is (FTEF-19.16).
    pub(in crate::resolve) fn constant_at_file_level(decl: &RawDecl) -> bool {
        !decl.name.starts_with("autocvar_")
            && Self::constness(decl, decl.initialized() || decl.skipped_init)
    }

    /// FTEF-19.3: the constness `QCC_PR_ParseDefs` gives a file-level declaration, initialised
    /// or not: `const`, or not `var` and initialised, a function or a field; FTEF-21.11: an
    /// initialised one not under `assumevar`; FTEF-21.7: C's function pointer is a `var`.
    pub(in crate::resolve) fn constness(decl: &RawDecl, initialised: bool) -> bool {
        decl.has(&Qualifier::Const)
            || (!decl.has(&Qualifier::Var)
                && !decl.pointer_var
                && ((initialised && !decl.assumevar)
                    || decl.ty.is_function()
                    || decl.ty.is_field()))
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

    /// Checks the initialiser of `decl`, which redeclares `existing`, and returns its value when
    /// it is a literal or names a constant; `Err` for a fatal error.
    fn read_initialiser(
        &mut self,
        file: FileId,
        decl: &RawDecl,
        existing: Option<DefId>,
    ) -> Result<Option<LiteralValue>, Fatal> {
        let location = self.at(file, decl.span);
        let was_initialized =
            existing.is_some_and(|d| self.index.def(d).is_some_and(|d| d.initialized));
        if self.check_initialiser_shape(file, decl, existing, location) {
            return Err(Fatal);
        }
        let reported = self.index.diagnostics.len();
        // QC-11.5: id's qcc reports "NAME redeclared" at the `=`, before it reads the value.
        let value = if !self.profile.reinitialise_with_same_value()
            && was_initialized
            && decl.initialized()
        {
            None
        } else {
            let value = decl
                .value
                .as_ref()
                .filter(|value| !decl.ty.string_of_chars(self.array_of(decl), value));
            self.check_value(file, &decl.name, &decl.ty, value, Holder::Global)?
        };
        // FTE-22.6: a value FTEQCC found no constant is not compared with the first.
        let not_constant = self
            .index
            .diagnostics
            .get(reported..)
            .is_some_and(|new| new.iter().any(|d| d.diagnostic.code == Code::E0214));
        if not_constant && self.profile.reinitialise_with_same_value() {
            return Ok(None);
        }
        Ok(value.or_else(|| decl.literal().cloned()))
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
    }

    /// Records that `decl` defines `def`: its body, and whether a later definition may replace
    /// this one (FTEF-15.5).
    fn note_definition(&mut self, file: FileId, decl: &RawDecl, def: DefId) {
        // FTEF-22.5: `if (externfnc && !pr_scope) { ... def->isextern = true; }`.
        // `QCC_PR_FinishCompilation` checks the constant ones, every function but a `var` one.
        let external = self.is_extern(decl) && self.resolved(&decl.ty).is_function();
        let constant = !decl.has(&Qualifier::Var) && !decl.pointer_var;
        if self.profile.qualifiers() && external && constant {
            self.defs.externs.insert(def);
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

    /// QC-11.5, FTEF-19.7, FTEF-19.8: the definition a top-level declaration redeclares, found
    /// and checked as `PR_GetDef` and `QCC_PR_GetDef` find it, before any initialiser is read;
    /// `None` for a new one, and `Err` with the definition when the declaration is refused.
    pub(in crate::resolve) fn find_existing(
        &mut self,
        decl: &RawDecl,
        location: Location,
    ) -> Result<Option<DefId>, DefId> {
        let Some(found) = self.lookup_global(&decl.name) else {
            return Ok(None);
        };
        let redeclaration = Redeclaration {
            existing: found,
            name: &decl.name,
            ty: &decl.ty,
            location,
            init: Init::Uninitialized,
            params: &decl.params,
            array: self.array_of(decl),
        };
        // QC-11.5: a refused redeclaration still names the definition.
        match self.check_redeclared_type(&redeclaration, Origin::Source) {
            TypeCheck::Mismatch => Err(self.redeclared(location, found)),
            TypeCheck::Replaced => {
                if let Some(defs) = self.defs.globals.get_mut(&decl.name) {
                    defs.retain(|d| *d != found);
                }
                Ok(None)
            }
            TypeCheck::Same | TypeCheck::Ignored => {
                if self.check_array(&redeclaration, false) {
                    Err(self.redeclared(location, found))
                } else {
                    Ok(Some(found))
                }
            }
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

    /// FTEF-19.16: an `autocvar_` defined as a constant or static is made neither, with a
    /// warning.
    pub(in crate::resolve) fn warn_autocvar(&mut self, decl: &RawDecl, location: Location) {
        if !decl.name.starts_with("autocvar_") {
            return;
        }
        let what = if Self::constness(decl, decl.initialized() || decl.skipped_init) {
            "constant"
        } else if decl.is_static() {
            "static"
        } else {
            return;
        };
        self.report(
            Code::W0213,
            location,
            format!(
                "Autocvar \"{}\" defined as {what}. attempting to correct that for you.",
                decl.name
            ),
        );
    }

    /// Whether `QCC_PR_ParseDefs` keeps the `extern` of a declaration whose base type is `base`
    /// (FTEF-21.10): when the type, its typedefs read, is a function's, or one the model does not
    /// know.
    pub(in crate::resolve) fn extern_kept(&self, base: &ExternBase) -> bool {
        let ty = self.resolved(&base.ty);
        ty.is_function() || ty == Type::Unknown
    }

    /// Whether `decl` is `extern` once `QCC_PR_ParseDefs` has tested it against its base type
    /// (FTEF-21.10).
    pub(in crate::resolve) fn is_extern(&self, decl: &RawDecl) -> bool {
        decl.has(&Qualifier::Extern)
            && decl
                .extern_base
                .as_ref()
                .is_none_or(|base| self.extern_kept(base))
    }

    /// FTEF-19.13 and the warnings of `QCC_PR_ParseDefs` about qualifiers it ignores
    /// (FTEF-19.16): `extern` on what is no function, conflicting storage classes or
    /// constness, a function modifier on what is no function, and `accumulate` on what is no
    /// function, an error.
    pub(in crate::resolve) fn warn_qualifiers(
        &mut self,
        decl: &RawDecl,
        location: Location,
    ) -> bool {
        let function = decl.ty.is_function();
        // FTEF-21.10: an `extern` on a base type that is no function's is dropped, with its
        // warning when `qcfuncs` is on.
        if decl
            .extern_base
            .as_ref()
            .is_some_and(|base| base.qcfuncs && !self.extern_kept(base))
        {
            self.report(
                Code::W0214,
                location,
                "extern keyword may only apply to qc functions.".to_owned(),
            );
        }
        // `istypedef+externfnc+isauto+isstatic+shared+(aliasof!=NULL)>1`, `isstatic` with its
        // `#pragma defaultstatic` default (FTEF-21.14).
        let storage = [Qualifier::Auto, Qualifier::Shared]
            .iter()
            .filter(|q| decl.has(q))
            .count()
            .saturating_add(usize::from(self.is_extern(decl)))
            .saturating_add(usize::from(decl.is_static()))
            .saturating_add(usize::from(decl.alias().is_some()));
        if storage > 1 {
            self.report(
                Code::W0214,
                location,
                "Conflicting storage classes.".to_owned(),
            );
        }
        // `isconstant+isvar>1`, C's function pointer a `var` (`isvar |= isptr>0`, FTEF-21.7).
        if decl.has(&Qualifier::Const) && (decl.has(&Qualifier::Var) || decl.pointer_var) {
            self.report(Code::W0214, location, "Conflicting constness.".to_owned());
        }
        let modifier = [
            Qualifier::Inline,
            Qualifier::Wrap,
            Qualifier::Weak,
            Qualifier::Accumulate,
        ]
        .iter()
        .any(|q| decl.has(q));
        if modifier && !function {
            self.report(
                Code::W0214,
                location,
                "function modifier on non-function.".to_owned(),
            );
        }
        if decl.has(&Qualifier::Accumulate) && !function {
            self.report(
                Code::E0230,
                location,
                format!("accumulate applies only to functions, not {}", decl.name),
            );
            return true;
        }
        // FTEF-19.61: a global `__auto` is allocated by `memalloc`, or `malloc`, which
        // `QCC_PR_EmulationFunc` finds by name.
        if decl.has(&Qualifier::Auto)
            && self.lookup_global("memalloc").is_none()
            && self.lookup_global("malloc").is_none()
        {
            let message = format!(
                "memalloc not yet defined, cannot define __auto {} at global scope",
                decl.name
            );
            self.report(Code::E0365, location, message);
            return true;
        }
        false
    }

    /// QC-11.8, QCD-3.11: every global function must be defined; report those that are not.
    /// Under FTEQCC one marked `noref`, by its qualifier or `#pragma noref 1`, that the module
    /// does not refer to is not reported (FTEF-17.11): FTEQCC's check skips a definition `if
    /// (d->unused && !d->used)`.
    ///
    /// FTEF-22.5: in the same pass, definition by definition, an `extern` function is an error
    /// on a target with no `extern`. Like the undefined functions, and unlike FTEQCC's check,
    /// which a module with errors never reaches, it is reported whatever else was (QCD-1.4).
    pub(in crate::resolve) fn check_undefined_functions(&mut self) {
        let used: HashSet<DefId> = self.index.refs.iter().map(|r| r.def).collect();
        let externs_refused = self
            .profile
            .target()
            .is_some_and(|target| !target.supports_extern());
        let mut undefined: Vec<FileDiagnostic> = Vec::new();
        for (index, def) in self.index.defs.iter().enumerate() {
            let id = DefId::new(index);
            if externs_refused
                && self.defs.externs.contains(&id)
                && self.resolved(&def.ty).is_function()
            {
                undefined.push(FileDiagnostic::new(
                    Code::E0239,
                    def.location,
                    "extern is not supported with this target format".to_owned(),
                ));
            }
            let skipped =
                self.profile.qualifiers() && self.defs.unused.contains(&id) && !used.contains(&id);
            // FTEF-19.41: a member function a class declares and nothing defines has no body
            // either, a virtual one among them, which is a field of function type.
            let var_member = def
                .member_of
                .is_some_and(|c| self.classes.var_members.contains(&(c, def.name.clone())));
            // An array of member functions is an array of fields, which no body defines.
            let member_array = self
                .defs
                .facts
                .get(id.index())
                .is_some_and(|f| f.array.is_some());
            let member_function = def.member_of.is_some()
                && !var_member
                && !member_array
                && (def.kind == DefKind::Function
                    || (def.kind == DefKind::Field && self.resolved(&def.ty).is_function()));
            let function =
                (def.kind == DefKind::Function && def.member_of.is_none()) || member_function;
            if function && !def.initialized && !def.generated && !skipped {
                // FTEF-17.11: FTEQCC's `QCC_PR_Warning(ERR_NOFUNC, ..., "function %s has no
                // body", d->name)`.
                let message = if self.profile.fteqcc_diagnostics() {
                    // A member function is named `CLASS::NAME`, as FTEQCC defines it.
                    let class = def.member_of.and_then(|c| self.index.defs.get(c.index()));
                    match class {
                        Some(class) => format!("function {}::{} has no body", class.name, def.name),
                        None => format!("function {} has no body", def.name),
                    }
                } else {
                    format!("function {} was not defined", def.name)
                };
                undefined.push(FileDiagnostic::new(Code::E0211, def.location, message));
            }
        }
        self.index.diagnostics.extend(undefined);
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73: qcc/pr_comp.c, PR_ParseDefs, PR_GetDef
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseDefs, QCC_PR_GetDef

//! The definitions a body's declarations make, and the scopes they are found in.

use qc_diag::{Code, Span};
use qc_preproc::FteFlag;

use crate::cast::Kind;
use crate::lower::{ArrayDim, Qualifier, RawBody, RawLocal};
use crate::resolve::COMPONENTS;
use crate::resolve::aggregate::{AggregateSite, Initialised};
use crate::resolve::check_env::FunctionName;
use crate::resolve::global::initialiser::Init;
use crate::resolve::global::{Origin, Redeclaration};
use crate::resolve::init::Holder;
use crate::resolve::resolver::Resolver;
use crate::resolve::scope::{Enclosing, Scope};
use crate::resolve::types::ExpansionScope;
use crate::symbol::{DefId, DefKind, Definition, FileId, Location, Reference};
use crate::ty::Type;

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

impl Resolver<'_> {
    /// Declares the body's locals, in order. Returns the functions defined among them, each with
    /// its body.
    pub(super) fn declare_locals<'b>(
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

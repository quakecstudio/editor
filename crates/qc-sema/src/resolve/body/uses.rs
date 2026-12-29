// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73: qcc/pr_comp.c, PR_ParseValue
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseRefValue, QCC_PR_GetSRef

//! The names an expression uses, each found or reported.

use qc_diag::Code;

use crate::check::is_function_name;
use crate::lower::{RawUse, UseKind};
use crate::resolve::resolver::Resolver;
use crate::resolve::scope::{Found, Scope};
use crate::symbol::{DefId, DefKind, Definition, FileId, Location, Reference};
use crate::ty::{SimpleType, Type};

impl Resolver<'_> {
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
}

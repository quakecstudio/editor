// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_DummyDef, QCC_PR_GetDef

//! Aliases: a second name for a definition.

use qc_diag::Code;

use crate::lower::RawAlias;
use crate::resolve::resolver::Resolver;
use crate::resolve::scope::Scope;
use crate::resolve::{AliasKind, AliasOf, COMPONENTS};
use crate::symbol::{DefKind, Definition, FileId, Location, Reference};
use crate::ty::Type;

impl Resolver<'_> {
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
}

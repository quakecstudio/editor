// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73: qcc/pr_comp.c, PR_GetDef
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_GetDef
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, typecmp, typecmp_lax

//! A definition declared again: whether its type, its array and its value agree with the first.

use qc_diag::Code;
use qc_syntax::c_scalar::CScalar;

use super::Origin;
use crate::lower::{ArrayDim, Binum, LiteralValue, RawDecl, RawParamInfo};
use crate::resolve::global::initialiser::Init;
use crate::resolve::resolver::Resolver;
use crate::resolve::types::MAX_TYPEDEF_DEPTH;
use crate::symbol::{DefId, DefKind, Location, Reference};
use crate::ty::Type;

/// The builtins FTEQCC keeps the first declaration of when a later one gives another type,
/// with a warning (FTEF-19.7): `QCC_PR_GetDef`'s "selfish lazy hack".
pub(in crate::resolve) const MISDECLARED_BUILTINS: [&str; 3] =
    ["droptofloor", "callfunction", "trailparticles"];

/// The functions a body may replace a builtin of with a warning, not an error (FTEF-19.57).
pub(in crate::resolve) const REPLACEABLE_BUILTINS: [&str; 2] = ["anglemod", "crossproduct"];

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

impl Resolver<'_> {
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

    pub(super) fn redeclared(&mut self, location: Location, def: DefId) -> DefId {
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
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73: qcc/pr_comp.c, PR_ParseDefs
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseDefs

//! A top-level declaration's initialiser, checked and read.

use qc_diag::Code;

use crate::lower::{ArrayDim, LiteralValue, RawAggregate, RawDecl};
use crate::resolve::aggregate::{AggregateSite, Initialised};
use crate::resolve::init::{Fatal, Holder};
use crate::resolve::resolver::Resolver;
use crate::symbol::{DefId, FileId, Location};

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

impl Resolver<'_> {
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

    /// Checks the initialiser of `decl`, which redeclares `existing`, and returns its value when
    /// it is a literal or names a constant; `Err` for a fatal error.
    pub(super) fn read_initialiser(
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
}

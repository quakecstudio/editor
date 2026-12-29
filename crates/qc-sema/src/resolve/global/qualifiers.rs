// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseDefs

//! What a declaration's qualifiers say of the definition, and the warnings about them.

use qc_diag::Code;

use crate::lower::{ExternBase, Qualifier, RawDecl};
use crate::resolve::resolver::Resolver;
use crate::symbol::Location;
use crate::ty::Type;

impl Resolver<'_> {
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
}

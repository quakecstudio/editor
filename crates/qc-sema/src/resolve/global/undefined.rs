// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73: qcc/qcc.c, PR_FinishCompilation
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qccmain.c, QCC_PR_FinishCompilation

//! The functions a module declares and never defines, checked when every file is read.

use std::collections::HashSet;

use qc_diag::Code;

use crate::resolve::FileDiagnostic;
use crate::resolve::resolver::Resolver;
use crate::symbol::{DefId, DefKind};

impl Resolver<'_> {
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
                && self.index.externs.contains(&id)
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

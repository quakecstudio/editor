// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2012, 2013, 2014, 2015 Dale Weiler, Wolfgang Bumiller
// Copyright (C) 2026 QuakeC Studio contributors

//! The GMQCC intrinsics a module names (GMQ-33): a name no definition has that is an
//! intrinsic's is the intrinsic's function once its file declares it, and until then is wanted,
//! so the module is analysed again with the files that make it.

use crate::resolve::resolver::Resolver;
use qc_diag::{Code, Span};

use super::ModuleIndex;
use super::generation::Generated;
use crate::intrinsic::{DEBUG_TYPESTRING, Intrinsic, IntrinsicFiles, Intrinsics, Spelling};
use crate::resolve::generation;
use crate::resolve::scope::Found;
use crate::symbol::{DefId, FileId, Location};

/// What GMQCC adds: its intrinsics and the functions it generates.
pub(in crate::resolve) struct Gmqcc {
    /// Whether the first file declares the GMQCC intrinsics (GMQ-33.1).
    pub(in crate::resolve) intrinsics: Intrinsics,
    /// Each GMQCC intrinsic the module names that no file declares, where it is first named
    /// (GMQ-33.1).
    pub(in crate::resolve) wanted: Vec<(Intrinsic, Location)>,
    /// Under GMQCC, what the command line sets for its code generation's checks (GMQ-34).
    pub(in crate::resolve) codegen: qc_preproc::GmqccCodegen,
    /// The functions GMQCC generates, in the order it made them (GMQ-34.1).
    pub(in crate::resolve) generated: Vec<generation::Generated>,
}

impl Resolver<'_> {
    /// GMQ-33.2: what `name`, which no definition has, is under GMQCC (`intrin::func` in
    /// `parse_sya_operand`): an intrinsic's function, with the warning "using implicitly
    /// defined builtin" when it is named by its alias; or, before its file declares it, wanted
    /// and not checked; or unknown.
    pub(in crate::resolve) fn gmqcc_intrinsic(&mut self, name: &str, location: Location) -> Found {
        // GMQ-33.6: `__builtin_debug_typestring`, which a call reads as its argument's type.
        if name == DEBUG_TYPESTRING {
            return Found::Intrinsic;
        }
        let Some((intrinsic, spelling)) = Intrinsic::called(name) else {
            return Found::Unknown;
        };
        let Some(def) = self.intrinsic_def(intrinsic) else {
            self.want_intrinsic(intrinsic, location);
            return Found::Nothing;
        };
        if spelling == Spelling::Alias {
            let message =
                format!("using implicitly defined builtin `__builtin_{name}' for `{name}'");
            self.report(Code::W0323, location, message);
        }
        Found::Def(def)
    }

    /// The file that declares the intrinsics, as a definition's location names it: the
    /// module's first.
    fn intrinsics_file(&self) -> Option<FileId> {
        match self.gmqcc.intrinsics {
            Intrinsics::Undeclared => None,
            Intrinsics::DeclaredFirst => Some(self.at(FileId::new(0), Span::new(0, 0)).file),
        }
    }

    /// The function of `intrinsic`, if the intrinsics' file declares it.
    pub(in crate::resolve) fn intrinsic_def(&self, intrinsic: Intrinsic) -> Option<DefId> {
        let file = self.intrinsics_file()?;
        let def = self.lookup_global(&intrinsic.name())?;
        (self.index.def(def)?.location.file == file).then_some(def)
    }

    /// The intrinsic `def` is the function of, declared by the intrinsics' file.
    pub(in crate::resolve) fn intrinsic_of(&self, def: DefId) -> Option<Intrinsic> {
        let definition = self.index.def(def)?;
        if Some(definition.location.file) != self.intrinsics_file() {
            return None;
        }
        Intrinsic::of_function(&definition.name)
    }

    /// Notes that the module names `intrinsic` at `location`, the first place kept.
    pub(in crate::resolve) fn want_intrinsic(&mut self, intrinsic: Intrinsic, location: Location) {
        if self.gmqcc.wanted.iter().all(|&(i, _)| i != intrinsic) {
            self.gmqcc.wanted.push((intrinsic, location));
        }
    }

    /// GMQ-34.1: a reference at `location` to `def`, the function of an intrinsic, makes it
    /// there the first time, so it is generated after the function naming it.
    pub(in crate::resolve) fn name_intrinsic(&mut self, def: DefId, location: Location) {
        if !self.profile.gmqcc() {
            return;
        }
        let Some(intrinsic) = self.intrinsic_of(def) else {
            return;
        };
        let named = self
            .gmqcc
            .generated
            .iter()
            .any(|g| matches!(*g, Generated::Intrinsic(i, _) if i == intrinsic));
        if !named {
            self.gmqcc
                .generated
                .push(Generated::Intrinsic(intrinsic, location));
        }
    }

    /// GMQ-33.1, GMQ-33.4: the files that make each wanted intrinsic and those it calls,
    /// `func_self` taking the program's builtin of a name first; or the errors of those it
    /// cannot make, each at the place its intrinsic is first named.
    pub(in crate::resolve) fn make_intrinsics(&mut self) {
        if self.gmqcc.wanted.is_empty() {
            return;
        }
        let wanted: Vec<Intrinsic> = self.gmqcc.wanted.iter().map(|&(i, _)| i).collect();
        let builtin = |name: &str| {
            self.lookup_global(name)
                .is_some_and(|def| self.defs.builtin_functions.values().any(|&b| b == def))
        };
        let (files, unmade) = IntrinsicFiles::make(&wanted, &builtin);
        for (root, why) in unmade {
            let location = self
                .gmqcc
                .wanted
                .iter()
                .find(|&&(i, _)| i == root)
                .map(|&(_, location)| location);
            if let Some(location) = location {
                self.report(Code::E0383, location, why.message());
            }
        }
        if !files.declarations.is_empty() {
            self.index.intrinsic_files = Some(files);
        }
    }
}

impl ModuleIndex {
    /// The files that make the GMQCC intrinsics the module names and no file declares
    /// (GMQ-33.1); `None` when it names none, or none can be made.
    #[must_use]
    pub fn intrinsic_files(&self) -> Option<&IntrinsicFiles> {
        self.intrinsic_files.as_ref()
    }
}

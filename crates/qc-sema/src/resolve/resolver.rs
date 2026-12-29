// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73: qcc/pr_comp.c, PR_ParseDefs
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseDefs

//! The resolver: what it knows of the module as it reads it, and one pass over the files.

use std::collections::{HashMap, HashSet};

use qc_preproc::WarningSettings;
use qc_syntax::Keywords;
use qc_syntax::ast::AstNode as _;

use super::ResolveOptions;
use super::index::ModuleIndex;
use super::sources::{FilePlace, FileSource, Pass, Sources};
use crate::check::Temps;
use crate::lower::{
    ArrayDim, BuiltinFunction, FileDecls, LiteralValue, RawDecl, RawParamInfo, RawUse, RawValue,
};
use crate::resolve::body::Pending;
use crate::resolve::intrinsics::Gmqcc;
use crate::resolve::merge::Merges;
use crate::resolve::profile::Profile;
use crate::resolve::scope::Enclosing;
use crate::resolve::types::classes::Classes;
use crate::resolve::types::enums::{EnumCursor, Enums};
use crate::resolve::types::{AccessorFacts, NamedTypes};
use crate::symbol::{DefId, FileId};
use crate::ty::Type;

pub(in crate::resolve) struct Resolver<'a> {
    /// What the module's resolution is, filled as the files are read.
    pub(in crate::resolve) index: ModuleIndex,
    /// FTEQCC's temporaries, across the module's functions (FTEF-27.16).
    pub(in crate::resolve) temps: Temps,
    /// The dialect profile and its rules.
    pub(in crate::resolve) profile: Profile,
    /// The definition each name of the body being resolved resolved to, by where the name
    /// starts in its file's text, for the check stage.
    pub(in crate::resolve) use_defs: HashMap<usize, DefId>,
    /// The size each global array whose size is an expression folds to, by where its
    /// declaration's name starts (FTEF-19.62).
    pub(in crate::resolve) folded_sizes: HashMap<usize, u32>,
    /// The items of the global being declared's aggregate initialiser that are expressions,
    /// each with its type, folded once the global's uses are resolved (FTEF-34.9).
    pub(in crate::resolve) aggregate_items: Vec<(RawValue, Type)>,
    /// What the resolver reads beside the declarations, the same through every pass.
    pub(in crate::resolve) inputs: Inputs<'a>,
    /// Where the resolver reads, and what is in force there.
    pub(in crate::resolve) reading: Reading,
    /// What the resolver knows of the module's definitions beyond the index.
    pub(in crate::resolve) defs: Defs,
    /// The classes defined so far.
    pub(in crate::resolve) classes: Classes,
    /// The structs, typedefs and accessors defined so far, and every name that is a type.
    pub(in crate::resolve) types: NamedTypes,
    /// The enums defined so far, and the one being read.
    pub(in crate::resolve) enums: Enums,
    /// The `#merge`s and forced CRCs run so far.
    pub(in crate::resolve) merges: Merges,
    /// What GMQCC adds: its intrinsics and the functions it generates.
    pub(in crate::resolve) gmqcc: Gmqcc,
}

/// What the resolver reads beside the declarations, the same through every pass.
pub(in crate::resolve) struct Inputs<'a> {
    /// What was read with each compiled file; empty when the files were parsed as written.
    pub(in crate::resolve) sources: &'a [FileSource<'a>],
    /// Each source file's name and lines.
    pub(in crate::resolve) places: &'a HashMap<FileId, FilePlace>,
    /// The source files named `*extensions.qc` (FTEF-19.7).
    pub(in crate::resolve) extensions: &'a HashSet<FileId>,
}

/// Where the resolver reads, and what is in force there.
pub(in crate::resolve) struct Reading {
    /// The compiled file, the unit a `static` is visible in (FTEF-19.12).
    pub(in crate::resolve) unit: FileId,
    /// Under FTEQCC, the warning settings in force where the resolver reads (FTEF-19.22).
    pub(in crate::resolve) settings: Option<WarningSettings>,
    /// The keywords in force where the resolver reads (FTEF-20.17).
    pub(in crate::resolve) keywords: Keywords,
    /// Whether FTEQCC's `autoprototype` is on where the pass reads (FTE-22.3, FTEF-12.18).
    pub(in crate::resolve) autoproto: bool,
    /// The flags in force at the end of the last file read, what FTEQCC's work after every file
    /// reads (FTEF-21.31).
    pub(in crate::resolve) end_flags: qc_syntax::CompilerFlags,
}

/// What the resolver knows of the module's definitions beyond the index.
#[derive(Debug, Default)]
pub(in crate::resolve) struct Defs {
    /// For each definition, what [`Facts`] holds.
    pub(in crate::resolve) facts: Vec<Facts>,
    /// The first global definition of each name (QC-12.2), so a global lookup is direct.
    pub(in crate::resolve) globals: HashMap<String, Vec<DefId>>,
    /// The literal each initialised global was given, for FTE-22.6.
    pub(in crate::resolve) literals: HashMap<DefId, LiteralValue>,
    /// For each builtin number and engine name, the definition whose builtin function FTEQCC
    /// made first with them: the one a redeclaration with them reuses (FTE-23.17).
    pub(in crate::resolve) builtin_functions: HashMap<BuiltinFunction, DefId>,
    /// The definitions whose last initialiser was `weak` or that are `accumulate`, which the
    /// next may replace (FTEF-15.5): FTEQCC's `def->weak`, which gives the next initialiser
    /// `PIF_STRONGER`, and `def->accumulate`.
    pub(in crate::resolve) redefinable: HashSet<DefId>,
    /// The definitions marked `noref`, by qualifier or `#pragma noref`, whose initialiser a
    /// later one may replace (FTEF-17.8).
    pub(in crate::resolve) unused: HashSet<DefId>,
    /// The functions defined with a body, which a later builtin does not replace (FTEF-17.9).
    pub(in crate::resolve) bodies: HashSet<DefId>,
    /// The functions an `extern` at file level made, `def->isextern` (FTEF-22.5).
    pub(in crate::resolve) externs: HashSet<DefId>,
    /// Each nested function's enclosing scope, whose `static` locals it sees (FTEF-18.40).
    pub(in crate::resolve) enclosing: HashMap<DefId, Enclosing>,
}

/// What the resolver knows of a definition beyond its [`Definition`](crate::Definition), as `qcc` and FTEQCC keep
/// it in their `def_t`.
#[derive(Clone, Debug, Default)]
pub(in crate::resolve) struct Facts {
    /// FTEQCC's `def->constant`, which the first declaration fixes (FTEF-19.3).
    pub(in crate::resolve) constant: bool,
    /// FTEQCC's `def->saved`, which the declaration that makes it fixes (FTEF-19.82).
    pub(in crate::resolve) saved: bool,
    /// FTEQCC's `def->arraysize`: `None` for no array (FTEF-19.8).
    pub(in crate::resolve) array: Option<ArrayDim>,
    /// The elements its braced initialiser gives, GMQCC's `m_initlist.size()` (GMQ-28.2).
    pub(in crate::resolve) elements: Option<usize>,
    /// The parameters of its function type (FTEF-19.6).
    pub(in crate::resolve) params: Vec<RawParamInfo>,
    /// Under the vanilla profile, a `.vector` field's component, of `qcc`'s `type_floatfield`
    /// (QC-11.12).
    pub(in crate::resolve) field_component: bool,
    /// `shared` (FTEF-19.11).
    pub(in crate::resolve) shared: bool,
    /// `static` (FTEF-19.12), and the unit it is static in.
    pub(in crate::resolve) statics: Option<FileId>,
    /// A `static` local (FTEF-19.1).
    pub(in crate::resolve) static_local: bool,
    /// The `deprecated` reason (FTEF-19.13).
    pub(in crate::resolve) deprecated: Option<String>,
    /// FTEQCC's `def->referenced`: a use, or a `noref` mark (FTEF-19.7).
    pub(in crate::resolve) referenced: bool,
    /// `accumulate` (FTEF-15.5).
    pub(in crate::resolve) accumulate: bool,
    /// Initialised with a builtin (FTEF-17.9).
    pub(in crate::resolve) builtin: bool,
    /// For a local a `for` statement defines, the byte offset where the statement ends and
    /// the local leaves `localstable` (FTEF-19.19).
    pub(in crate::resolve) scope_end: Option<usize>,
    /// For a `using` alias, the byte offset of its name, before which it is not found
    /// (FTEF-20.5).
    pub(in crate::resolve) scope_start: Option<usize>,
}

impl<'a> Resolver<'a> {
    /// A resolver of `files`, read from `sources`, that has read nothing yet.
    pub(super) fn new(
        sources: &'a Sources<'a>,
        files: &[FileDecls],
        options: ResolveOptions,
        profile: Profile,
    ) -> Self {
        Self {
            index: ModuleIndex::default(),
            temps: Temps::default(),
            profile,
            use_defs: HashMap::new(),
            folded_sizes: HashMap::new(),
            aggregate_items: Vec::new(),
            inputs: Inputs {
                sources: sources.files,
                places: &sources.places,
                extensions: &sources.extensions,
            },
            reading: Reading {
                unit: FileId::new(0),
                settings: None,
                keywords: Keywords::default(),
                autoproto: false,
                end_flags: qc_syntax::CompilerFlags::default(),
            },
            defs: Defs::default(),
            classes: Classes::default(),
            types: NamedTypes {
                members: files
                    .iter()
                    .flat_map(|f| f.members.iter().cloned())
                    .collect(),
                ..NamedTypes::default()
            },
            enums: Enums::default(),
            merges: Merges::default(),
            gmqcc: Gmqcc {
                intrinsics: options.intrinsics,
                wanted: Vec::new(),
                codegen: options.gmqcc,
                generated: Vec::new(),
            },
        }
    }

    /// One FTEQCC pass over `files`, whose declarations `prototyped` replaces where it holds
    /// one (FTEF-12.18). The second pass, or the only one, is the one the module is compiled by: its bodies stay in
    /// the index and its lowering diagnostics are reported. The first of two leaves in the index
    /// only the declarations (FTEF-12.19), and the diagnostics it found, which the second
    /// finds again and [`Self::drop_repeats`] removes.
    pub(super) fn pass(
        &mut self,
        files: &'a [FileDecls],
        prototyped: &'a [Vec<Option<RawDecl>>],
        pass: Pass,
    ) {
        self.enums.next = EnumCursor::Start;
        for (index, file) in files.iter().enumerate() {
            let file_id = FileId::new(index);
            self.reading.unit = file_id;
            if pass == Pass::Second {
                for d in &file.diagnostics {
                    self.settle(d.span.start);
                    let location = self.at(file_id, d.span);
                    self.report(d.code, location, d.message.clone());
                }
            }
            self.declare_accessors(file);
            let protos = prototyped.get(index);
            let mut tags = file.struct_tags.iter().peekable();
            let mut structs = file.structs.iter().peekable();
            for (at, written) in file.decls.iter().enumerate() {
                let proto = protos.and_then(|p| p.get(at)).and_then(Option::as_ref);
                let decl = proto.unwrap_or(written);
                self.reading.autoproto = proto.is_some();
                // FTEF-19.20: a struct's tag is a type from where it is written.
                while let Some((tag, _)) = tags.next_if(|(_, from)| *from < decl.span.end) {
                    self.types.names.insert(tag.clone());
                }
                self.declare_structs_before(file_id, &mut structs, decl.span.end);
                self.run_merges(file_id, decl.span.start);
                self.force_crcs(file_id, file, decl.span.start);
                self.settle(decl.span.start);
                let pending = self.read_declaration(file_id, decl, pass);
                // FTEF-6.37: the structs a body writes are made as it is read, before its
                // statements are checked.
                if let Some(body) = decl.body().and_then(|body| body.syntax.as_ref()) {
                    self.declare_structs_before(file_id, &mut structs, body.syntax().span().end);
                }
                for pending in pending {
                    if pass == Pass::Second {
                        self.resolve_pending(pending);
                    } else {
                        self.resolve_discarded(pending);
                    }
                }
            }
            // The structs a last body writes, and any after the last declaration.
            self.declare_structs_before(file_id, &mut structs, usize::MAX);
            // A `#merge` after the file's last declaration.
            self.run_merges(file_id, usize::MAX);
            self.reading.end_flags = file.end_flags;
            self.force_crcs(file_id, file, usize::MAX);
        }
        self.reading.autoproto = false;
    }

    /// Declares `decl` of `file`, resolves the names it uses outside a body and, in the second
    /// `pass`, checks and folds its initialiser. Returns the bodies it brings, to be resolved.
    fn read_declaration(
        &mut self,
        file_id: FileId,
        decl: &'a RawDecl,
        pass: Pass,
    ) -> Vec<Pending<'a>> {
        // FTEF-12.6: `noref` marks a definition found again unused before its
        // initialiser is read (`if (noref) def->unused = true;`), so no initialiser it had
        // is compared with the new one.
        if decl.is_noref()
            && let Some(def) = self.lookup_global(&decl.name)
        {
            self.defs.unused.insert(def);
        }
        // FTEF-19.62: the size is read, and folded, before the definition is made.
        let (size, uses) = if pass == Pass::Second {
            self.fold_array_length(file_id, decl)
        } else {
            (None, decl.uses.iter().collect())
        };
        if let Some(size) = size {
            self.folded_sizes.insert(decl.span.start, size);
        }
        // GMQ-15.2: a builtin number written as an expression is folded too.
        let uses = if pass == Pass::Second {
            self.fold_builtin_number(file_id, decl, uses)
        } else {
            uses
        };
        let pending = self.declare_top_level(file_id, decl);
        // FTEF-14.93: a body or a builtin makes a function.
        if !self.reading.autoproto
            && (decl.body().is_some()
                || decl.reacc_function
                || matches!(decl.literal(), Some(LiteralValue::Builtin { .. })))
        {
            self.merges.functions_made = true;
        }
        // FTEF-12.6: `#pragma noref` holds from where it stands to the next one,
        // across files, as the definition's flags hold it.
        if decl.is_noref()
            && let Some(def) = self.lookup_global(&decl.name)
        {
            self.defs.unused.insert(def);
        }
        if decl.enum_item.is_none() {
            let uses: Vec<RawUse> = uses.into_iter().cloned().collect();
            self.resolve_uses(file_id, None, &uses);
            let items = std::mem::take(&mut self.aggregate_items);
            if pass == Pass::Second {
                self.check_global_initialiser(file_id, decl);
                self.fold_aggregate_items(file_id, decl, items);
            }
        }
        pending
    }

    /// Records the `get` and `set` members of the accessors and classes of `file` (FTEF-10.3).
    fn declare_accessors(&mut self, file: &FileDecls) {
        for accessor in &file.accessors {
            let facts = self
                .types
                .accessors
                .entry((accessor.owner.clone(), accessor.name.clone()))
                .or_insert_with(|| AccessorFacts {
                    ty: accessor.ty.clone(),
                    set_ty: accessor.ty.clone(),
                    get: false,
                    set: false,
                    indexer: accessor.indexer.clone(),
                    getter: None,
                    setter: None,
                });
            if facts.indexer.is_none() {
                facts.indexer.clone_from(&accessor.indexer);
            }
            if accessor.set {
                facts.set = true;
                facts.set_ty = accessor.ty.clone();
                facts.setter.clone_from(&accessor.function);
            } else {
                facts.get = true;
                facts.getter.clone_from(&accessor.function);
            }
        }
    }

    /// Removes the references after the first `earlier` that are among them, which the last
    /// pass made again.
    pub(super) fn drop_repeated_refs(&mut self, earlier: usize) {
        let later = self.index.refs.split_off(earlier);
        let found = self.index.refs.clone();
        self.index
            .refs
            .extend(later.into_iter().filter(|r| !found.contains(r)));
    }

    /// Removes the diagnostics after the first `earlier` that are among them, which the last
    /// pass found again.
    pub(super) fn drop_repeats(&mut self, earlier: usize) {
        let later = self.index.diagnostics.split_off(earlier);
        let found = self.index.diagnostics.clone();
        self.index
            .diagnostics
            .extend(later.into_iter().filter(|d| !found.contains(d)));
    }

    pub(super) fn finish(mut self) -> ModuleIndex {
        self.check_undefined_functions();
        self.make_intrinsics();
        self.generate_functions();
        self.record_shapes();
        let parents: HashMap<DefId, DefId> = self
            .classes
            .names
            .values()
            .filter_map(|&class| Some((class, self.parent_of(class)?)))
            .collect();
        self.index.class_names = self.classes.names.clone();
        self.index.class_parents = parents;
        self.write_spawn_functions();
        self.index
    }
}

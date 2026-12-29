// SPDX-License-Identifier: GPL-3.0-or-later

//! What a module is resolved from: its files' declarations, where their text came from, and the
//! passes that are made over them.

use std::collections::{HashMap, HashSet};

use qc_preproc::{ForcedCrc, FrameRate, WarningSettings};
use qc_progs::OpcodeTarget;
use qc_syntax::Keywords;

use super::ResolveOptions;
use super::index::ModuleIndex;
use super::resolver::Resolver;
use crate::expand::{MergeMark, OriginMap, ProtoPlan};
use crate::lower::{FileDecls, RawDecl};
use crate::resolve::profile::Profile;
use crate::symbol::FileId;
use crate::ty::Type;

/// What one compiled file's analysis read it at, for [`resolve_module_at_targets`](crate::resolve_module_at_targets): its output
/// targets (FTEF-25) and frame rates (FTEF-14.88), each with the offset it holds from.
#[derive(Clone, Copy, Debug, Default)]
pub struct FileBuild<'a> {
    /// The output targets, as [`crate::Db::expanded_targets`] gives them.
    pub targets: &'a [(usize, OpcodeTarget)],
    /// The frame rates, as [`crate::Db::expanded_frame_rates`] gives them.
    pub frame_rates: &'a [(usize, FrameRate)],
    /// The `#merge`s, as [`crate::Db::expanded_merges`] gives them (FTEF-14.93).
    pub merges: &'a [(usize, MergeMark)],
    /// The `#forcecrc`s, as [`crate::Db::expanded_forced_crcs`] gives them (FTEF-12.5).
    pub forced_crcs: &'a [(usize, ForcedCrc)],
}

/// What [`Sources::resolve_mapped`] knows of where the files' declarations came from.
#[derive(Default)]
pub(crate) struct Sources<'a> {
    /// For each entry of the files, what was read with it. With none a span is in the file of
    /// its entry.
    pub(crate) files: &'a [FileSource<'a>],
    /// The source files whose name ends in `extensions.qc`, where FTEQCC keeps a function's
    /// first declaration (FTEF-19.7).
    pub(crate) extensions: HashSet<FileId>,
    /// Each source file's name as a message prints it, and where its lines start (FTEF-31.4).
    pub(crate) places: HashMap<FileId, FilePlace>,
    /// What the first pass prototypes (FTEF-12.18): with a second pass the first pass's
    /// [`Self::first`], else the only pass. `None` when it prototypes nothing.
    pub(crate) plan: Option<&'a ProtoPlan>,
    /// With a second pass, the first pass's files, as it read them. Without it the first pass
    /// is the files themselves, all prototyped.
    pub(crate) first: Option<FirstPass<'a>>,
}

impl Sources<'_> {
    /// [`resolve_module`](crate::resolve_module) for files the parser read after preprocessing, located through
    /// These sources, so every location in the index is a span of a source file.
    ///
    /// With autoprototyping FTEQCC reads the module twice (FTE-22.3, FTEF-12.18): the first pass,
    /// where `autoprototype` is on, only declares what it reads, and the second compiles it all
    /// with every name declared. A `#pragma autoproto` turns the flag on part way through the first
    /// pass, so what it reads before is compiled in full, and again in the second pass.
    pub(crate) fn resolve_mapped(
        &self,
        files: &[FileDecls],
        options: ResolveOptions,
    ) -> ModuleIndex {
        let profile = Profile::new(options);
        let two = profile.two_passes();
        let plan = match self.plan {
            Some(plan) if profile.reads_autoproto_pragmas() => Prototyping::Plan(plan),
            Some(_) | None => Prototyping::Off,
        };
        // The first pass of two is the files themselves, all prototyped, unless the preprocessor
        // kept it.
        let first_files = self.first.as_ref().map_or(files, |first| first.files);
        let first_plan = if two && self.first.is_none() {
            Prototyping::On
        } else {
            plan
        };
        let prototyped = if two || matches!(plan, Prototyping::Plan(_)) {
            prototyped(first_files, first_plan)
        } else {
            Vec::new()
        };
        let mut r = Resolver::new(self, files, options, profile);
        if two {
            // FTE-22.3: the first pass reads only the definitions, so the second, which compiles
            // the bodies, finds every top-level name already declared.
            match &self.first {
                Some(first) => {
                    r.inputs.sources = first.sources;
                    r.pass(first.files, &prototyped, Pass::First);
                    r.inputs.sources = self.files;
                }
                None => r.pass(files, &prototyped, Pass::First),
            }
            let first_pass = (r.index.diagnostics.len(), r.index.refs.len());
            r.pass(files, &[], Pass::Second);
            r.drop_repeats(first_pass.0);
            r.drop_repeated_refs(first_pass.1);
        } else {
            r.pass(files, &prototyped, Pass::Second);
        }
        r.finish()
    }
}

/// A source file's name as a message prints it, `s_filen`, and the offsets its lines start at.
#[derive(Clone, Debug, Default)]
pub(crate) struct FilePlace {
    /// The file's name.
    pub(crate) name: String,
    /// The offset each line starts at, the first 0.
    pub(crate) lines: Vec<usize>,
}

impl FilePlace {
    /// The line of offset `at`, counted from 1.
    pub(crate) fn line(&self, at: usize) -> usize {
        self.lines.partition_point(|&start| start <= at)
    }
}

/// The first pass of a two-pass compile, read with the flags, warning settings and keywords
/// the first pass had (FTEF-12.11, FTEF-14.72).
pub(crate) struct FirstPass<'a> {
    /// The lowered declarations of each compiled file.
    pub(crate) files: &'a [FileDecls],
    /// What was read with each file, as the first pass read it.
    pub(crate) sources: &'a [FileSource<'a>],
}

/// What resolution reads of one compiled file besides its declarations.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FileSource<'a> {
    /// Where each span of its rendered text came from (QC-9.7).
    pub(crate) origins: Option<&'a OriginMap>,
    /// Under FTEQCC, the warning settings and the offsets they hold from (FTEF-19.22).
    pub(crate) warnings: &'a [(usize, WarningSettings)],
    /// The keywords its parser read each token with, from each offset (FTEF-20.17).
    pub(crate) keywords: &'a [(usize, Keywords)],
    /// Under FTEQCC, the output target and the opcodes it has, and the offsets they hold from
    /// (FTEF-25).
    pub(crate) targets: &'a [(usize, OpcodeTarget)],
    /// Under FTEQCC, `qcc_framerate` and the offsets it holds from (FTEF-14.88).
    pub(crate) frame_rates: &'a [(usize, FrameRate)],
    /// Under FTEQCC, the `#merge`s and the offsets they stand before (FTEF-14.93).
    pub(crate) merges: &'a [(usize, MergeMark)],
    /// Under FTEQCC, the `#forcecrc`s and `#pragma forcecrc`s and the offsets they stand before
    /// (FTEF-12.5).
    pub(crate) forced_crcs: &'a [(usize, ForcedCrc)],
    /// Under FTEQCC, the file name and line offset FTEQCC's messages give, from each offset
    /// (FTEF-14.43).
    pub(crate) message_places: &'a [(usize, String, i64)],
}

/// Which pass of FTEQCC's two-pass compile a file is read for (FTEF-12.18).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pass {
    /// The first of two, read with its own flags.
    First,
    /// The second, or the only one.
    Second,
}

/// Whether FTEQCC's `autoprototype` is on where a pass reads a declaration (FTEF-12.18).
#[derive(Clone, Copy)]
enum Prototyping<'a> {
    /// Never: the second pass, or a module without autoprototyping.
    Off,
    /// Always: the first pass of a module that autoprototypes from its first token.
    On,
    /// As the pragmas of the first pass set it.
    Plan(&'a ProtoPlan),
}

impl Prototyping<'_> {
    /// Whether it is on at the rendered offset `at` of compiled file `file`.
    pub(super) fn at(self, file: usize, at: usize) -> bool {
        match self {
            Self::Off => false,
            Self::On => true,
            Self::Plan(plan) => plan.proto_at(file, at),
        }
    }
}

/// Each declaration of `files` as FTEQCC reads it with `autoprototype` as `proto` says: only the
/// ones it is on for, prototyped (FTEF-12.18), the others `None`.
fn prototyped(files: &[FileDecls], proto: Prototyping<'_>) -> Vec<Vec<Option<RawDecl>>> {
    // The fields declared so far, in compilation order, which a default may name (FTEF-12.22).
    let mut fields = HashSet::new();
    let mut prototyped = Vec::with_capacity(files.len());
    for (index, file) in files.iter().enumerate() {
        let mut decls = Vec::with_capacity(file.decls.len());
        for decl in &file.decls {
            decls.push(
                proto
                    .at(index, decl.span.start)
                    .then(|| decl.prototyped(&fields)),
            );
            if matches!(decl.ty, Type::Field(_)) && !decl.type_only {
                fields.insert(decl.name.clone());
            }
        }
        prototyped.push(decls);
    }
    prototyped
}

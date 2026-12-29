// SPDX-License-Identifier: GPL-3.0-or-later

//! A salsa-style incremental query database for the semantic model.
//!
//! The editor re-runs the semantic model on every keystroke, so it must recompute only what
//! an edit changed (GOAL-1, the incremental model; the design doc, "Semantic model"). This
//! database holds each file's source text as an *input*, and memoizes the *derived* queries
//! built on top: [`Db::parse`] for one file, `Db::lower` for one file's declarations, and
//! [`Db::module_index`] for a whole module's resolved symbol table.
//!
//! Incrementality follows salsa's model in miniature. Every input carries a *revision*, the
//! value of a monotonic clock when it last changed. A memoized query records the highest
//! input revision it read; when asked again it recomputes only if one of the files it
//! depends on has a newer revision. Editing one file bumps only that file's revision, so a
//! module whose other files are unchanged re-parses and re-lowers only the edited file, and
//! re-resolves the module from the mix of fresh and cached per-file results.
//!
//! [`Db::analyze_module`] reads a module as the compiler does: it preprocesses the module's
//! files in compilation order (QC-9), parses and lowers each file's expansion, and resolves the
//! module, mapping every location back to a span of a source file through the expansion
//! origins (QC-9.7). Its per-file results are memoized on the expanded text, salsa's early
//! cutoff: an edit is preprocessed again, but only a file whose expansion changed is parsed
//! and lowered again, so editing a macro's definition re-parses the files that use it and no
//! others. [`Db::parse`] stays the tree of the file as written, the editing view.
//!
//! There is no crate dependency on `salsa`: the engine is small, and the project builds its
//! foundations itself. Every query the database answers also ticks a counter
//! ([`QueryCounts`]), so a test can assert that an edit re-ran only the dependent queries
//! (the issue's second acceptance criterion).

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use qc_diag::{Code, Diagnostic, Severity};
use qc_syntax::Parse;

use crate::expand::ModuleMacro;
use crate::expand::{
    Files, MergeMark, ModuleInput, OriginMap, Preprocessed, ProtoPlan, Rendered, preprocess,
    settings_at,
};
use crate::intrinsic::Intrinsics;
use crate::lower::{FileDecls, lower_file};
use crate::order::FileOrder;
use crate::resolve::{
    FileDiagnostic, FilePlace, FileSource, FirstPass, ModuleIndex, Pass, ResolveOptions, Sources,
    resolve_module,
};
use crate::symbol::{FileId, Location};

/// The ids of the files that make the GMQCC intrinsics a module names (GMQ-33.1), their
/// declarations and their definitions, past any a caller gives a file of its module graph.
const INTRINSIC_FILES: [FileId; 2] = [FileId::new(usize::MAX - 1), FileId::new(usize::MAX)];

/// The paths of the intrinsics' files, which a diagnostic or a function's `s_file` names.
const INTRINSIC_DECLARATIONS: &str = "<gmqcc intrinsics>";
const INTRINSIC_DEFINITIONS: &str = "<gmqcc intrinsic definitions>";

/// How many times each memoized query actually ran, as opposed to being served from cache.
///
/// The counts only ever rise. A test records them, makes an edit, and checks the deltas to
/// prove an edit re-ran only the queries that depended on the changed file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QueryCounts {
    /// Times [`Db::parse`] parsed a file from scratch.
    pub parse: u64,
    /// Times `Db::lower` lowered a file from scratch.
    pub lower: u64,
    /// Times [`Db::module_index`] or [`Db::analyze_module`] resolved a module from scratch.
    pub module_index: u64,
    /// Times [`Db::analyze_module`] preprocessed a module.
    pub preprocess: u64,
}

/// A module read as the compiler reads it: resolved from its files' expansions
/// ([`Db::analyze_module`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModuleAnalysis {
    /// The resolved module, every location a span of a source file.
    pub index: ModuleIndex,
    /// The preprocessor's, lexer's and parser's diagnostics, each at a span of a source file.
    pub syntax: Vec<FileDiagnostic>,
    /// The options the module was resolved with, which a compiler resolving the expansion
    /// again uses too.
    pub options: ResolveOptions,
    /// The files compiled, in order: the input's, and under GMQCC the intrinsics' files
    /// before and after them when the module names any (GMQ-33.1).
    pub compiled: Vec<FileId>,
}

impl ModuleAnalysis {
    /// Every diagnostic: the syntax diagnostics, then the semantic ones.
    pub fn diagnostics(&self) -> impl Iterator<Item = &FileDiagnostic> {
        self.syntax.iter().chain(&self.index.diagnostics)
    }
}

/// The parse and lowering of one compiled file's expansion, kept while the expansion's text
/// and the lexer's flags in it are the same.
#[derive(Clone, Debug)]
struct ExpandedFile {
    text: Vec<u8>,
    /// The pragmas' changes to the compiler flags, from each rendered offset (FTEF-21.1).
    flags: Vec<(usize, qc_preproc::FlagEdit)>,
    /// The pragmas' changes to the keywords, from each rendered offset (FTEF-20.17).
    keywords: Vec<(usize, qc_preproc::KeywordEdit)>,
    /// The rendered offsets of the strings FTEQCC's lexer did not join to the one before them
    /// (FTEF-21.17).
    seams: Vec<usize>,
    /// What the files before it left its parse: the types they declared (FTEF-16.2) and the
    /// reacc block open (FTEF-35.4).
    before: qc_syntax::Before,
    parse: Parse,
    decls: FileDecls,
}

/// A monotonic revision stamp. A larger value is later.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Revision(u64);

/// One input file: its text and the revision at which it last changed.
#[derive(Clone, Debug)]
struct InputFile {
    text: Vec<u8>,
    revision: Revision,
}

/// A memoized derived value, with the input revision it was computed at.
#[derive(Clone, Debug)]
struct Memo<T> {
    value: T,
    /// The highest revision of any input this value read.
    computed_at: Revision,
}

/// The value memoized for `file` in `memos`, when no input it read has changed since
/// `revision`.
fn fresh<T: Clone>(
    memos: &HashMap<FileId, Memo<T>>,
    file: FileId,
    revision: Revision,
) -> Option<T> {
    memos
        .get(&file)
        .filter(|memo| memo.computed_at >= revision)
        .map(|memo| memo.value.clone())
}

/// A query [`QueryCounts`] counts.
#[derive(Clone, Copy)]
enum Query {
    Parse,
    Lower,
    Preprocess,
    ModuleIndex,
}

/// The incremental semantic database.
///
/// Set a file's text with [`Db::set_file_text`], then ask for [`Db::parse`], `Db::lower`
/// or [`Db::module_index`]. The database is single-threaded: the syntax tree it caches is
/// built on `Rc` (`qc_syntax::SyntaxNode`), matching the editor's analysis thread.
#[derive(Debug, Default)]
pub struct Db {
    /// The current clock. Bumped each time an input changes.
    clock: Revision,
    /// The dialect every file is parsed in (PRJ-2.17). Vanilla by default.
    dialect: qc_syntax::Dialect,
    /// Whether modules resolve with FTEQCC's autoprototyping (FTE-22.3). Off by default.
    autoproto: bool,
    /// The input files, by id.
    files: HashMap<FileId, InputFile>,
    /// Memoized per-file parses.
    parses: HashMap<FileId, Memo<Parse>>,
    /// The files that are a module's source in source form, a `progs.src` whose own text
    /// FTEQCC compiles, parsed past a first `#!` line (PRJ-4.10, FTEF-19.27).
    module_sources: HashSet<FileId>,
    /// Memoized per-file lowerings.
    lowerings: HashMap<FileId, Memo<FileDecls>>,
    /// The memoized module index over an ordered list of files.
    module: Option<Memo<(Vec<FileId>, Rc<ModuleIndex>)>>,
    /// Each file's path, for the preprocessor (QC-9.2).
    paths: HashMap<FileId, PathBuf>,
    /// The parse and lowering of each compiled file's last expansion, by the pass it is of:
    /// `true` for FTEQCC's first pass when a second follows.
    expanded: HashMap<(FileId, bool), ExpandedFile>,
    /// Where each span of each compiled file's last expansion came from (QC-9.7).
    origins: HashMap<FileId, OriginMap>,
    /// Under FTEQCC, each compiled file's output targets and the offsets of its last expansion
    /// they hold from (FTEF-25), as the analysis read them.
    targets: HashMap<FileId, Vec<(usize, qc_progs::OpcodeTarget)>>,
    /// Under FTEQCC, each compiled file's `qcc_framerate` and the offsets of its last expansion
    /// it holds from (FTEF-14.88), as the analysis read them.
    frame_rates: HashMap<FileId, Vec<(usize, qc_preproc::FrameRate)>>,
    /// Under FTEQCC, each compiled file's `#merge`s and the offsets of its last expansion they
    /// stand before (FTEF-14.93), as the analysis read them.
    merges: HashMap<FileId, Vec<(usize, MergeMark)>>,
    forced_crcs: HashMap<FileId, Vec<(usize, qc_preproc::ForcedCrc)>>,
    /// Under FTEQCC, the files each compiled file adds to the zip after the progs (FTEF-14.94,
    /// FTEF-21.40), as the analysis read them.
    embedded: HashMap<FileId, Vec<(qc_preproc::FileKind, qc_preproc::BuildFile)>>,
    /// Under FTEQCC, what FTEQCC prints as it reads each compiled file (FTEF-21.44,
    /// FTEF-21.45), as the analysis read them.
    printed: HashMap<FileId, Vec<(usize, Vec<u8>)>>,
    /// The macros the module's files defined that are defined once every file is read
    /// (FTEF-21.41), as the analysis read them.
    macros: Vec<ModuleMacro>,
    /// The memoized analysis of a module read through the preprocessor.
    analysis: Option<Memo<(ModuleInput, Rc<ModuleAnalysis>)>>,
    /// Query-run counters.
    counts: Cell<QueryCounts>,
}

impl Db {
    /// A new, empty database.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The dialect files are parsed in.
    #[must_use]
    pub fn dialect(&self) -> qc_syntax::Dialect {
        self.dialect
    }

    /// Sets the dialect every file is parsed in (PRJ-2.17), selecting the vanilla or an FTEQCC
    /// profile. Changing it invalidates every cached parse, lowering and module index, since
    /// they depend on the dialect; set it once before adding files in the common case.
    pub fn set_dialect(&mut self, dialect: qc_syntax::Dialect) {
        if self.dialect == dialect {
            return;
        }
        self.dialect = dialect;
        self.clock.0 = self.clock.0.saturating_add(1);
        self.parses.clear();
        self.lowerings.clear();
        self.module = None;
        self.expanded.clear();
        self.analysis = None;
        // Stamp every file with the new revision so dependent queries recompute.
        for file in self.files.values_mut() {
            file.revision = self.clock;
        }
    }

    /// Sets whether modules resolve with FTEQCC's autoprototyping, `-Fautoproto` (FTE-22.3):
    /// every top-level declaration visible to every function body. It changes only the
    /// module index, so only that is recomputed.
    pub fn set_autoproto(&mut self, autoproto: bool) {
        if self.autoproto != autoproto {
            self.autoproto = autoproto;
            self.module = None;
            self.analysis = None;
        }
    }

    /// The query-run counters so far.
    #[must_use]
    pub fn counts(&self) -> QueryCounts {
        self.counts.get()
    }

    /// Sets, or replaces, the text of file `file`.
    ///
    /// This is an input change: it bumps the clock and stamps the file with the new
    /// revision, so queries that read this file recompute on their next call and queries
    /// that do not are served from cache. Setting the same bytes a file already has is still
    /// a change: the revision advances. Callers that want to avoid needless recomputation
    /// compare the bytes themselves before calling.
    pub fn set_file_text(&mut self, file: FileId, text: Vec<u8>) {
        self.clock.0 = self.clock.0.saturating_add(1);
        self.files.insert(
            file,
            InputFile {
                text,
                revision: self.clock,
            },
        );
    }

    /// Sets, or replaces, the path and text of file `file`: the path is how the preprocessor
    /// finds it ([`Db::analyze_module`]), as a file a module lists or one it `#include`s.
    pub fn set_file(&mut self, file: FileId, path: PathBuf, text: Vec<u8>) {
        self.paths.insert(file, path);
        self.set_file_text(file, text);
    }

    /// The path of file `file`, if it was set with [`Db::set_file`].
    #[must_use]
    pub fn file_path(&self, file: FileId) -> Option<&Path> {
        self.paths.get(&file).map(PathBuf::as_path)
    }

    /// The bytes of file `file`, or an empty slice if it has none.
    #[must_use]
    pub fn file_text(&self, file: FileId) -> &[u8] {
        self.files.get(&file).map_or(&[], |f| f.text.as_slice())
    }

    /// The revision at which file `file` last changed.
    fn file_revision(&self, file: FileId) -> Revision {
        self.files.get(&file).map_or(Revision(0), |f| f.revision)
    }

    /// Counts one computation of `query` from scratch.
    fn bump(&self, query: Query) {
        let mut c = self.counts.get();
        let count = match query {
            Query::Parse => &mut c.parse,
            Query::Lower => &mut c.lower,
            Query::Preprocess => &mut c.preprocess,
            Query::ModuleIndex => &mut c.module_index,
        };
        *count = count.saturating_add(1);
        self.counts.set(c);
    }

    /// The parse of file `file`, memoized.
    ///
    /// Recomputes only when the file's text has changed since the cached parse.
    pub fn parse(&mut self, file: FileId) -> Parse {
        let revision = self.file_revision(file);
        if let Some(value) = fresh(&self.parses, file, revision) {
            return value;
        }
        self.bump(Query::Parse);
        let value = if self.module_sources.contains(&file) {
            qc_syntax::parse_module_source(self.file_text(file), self.dialect)
        } else {
            qc_syntax::parse_with(self.file_text(file), self.dialect)
        };
        self.parses.insert(
            file,
            Memo {
                value: value.clone(),
                computed_at: revision,
            },
        );
        value
    }

    /// The lowered declarations of file `file`, memoized.
    ///
    /// Depends only on the file's parse, so it recomputes only when the file changed.
    pub(crate) fn lower(&mut self, file: FileId) -> FileDecls {
        let revision = self.file_revision(file);
        if let Some(value) = fresh(&self.lowerings, file, revision) {
            return value;
        }
        let parse = self.parse(file);
        self.bump(Query::Lower);
        let value = lower_file(&parse, self.dialect, file);
        self.lowerings.insert(
            file,
            Memo {
                value: value.clone(),
                computed_at: revision,
            },
        );
        value
    }

    /// The resolved semantic index of the module made of `files`, in compilation order
    /// (QC-23.3), memoized.
    ///
    /// Recomputes only when the file list changes or one of its files does. The per-file
    /// `Db::lower` results it reads are themselves cached, so an edit to one file
    /// re-lowers only that file and then re-resolves the module from the cached rest.
    pub fn module_index(&mut self, files: &[FileId]) -> Rc<ModuleIndex> {
        let max_revision = files
            .iter()
            .map(|&f| self.file_revision(f))
            .max()
            .unwrap_or(Revision(0));
        if let Some(memo) = &self.module
            && memo.value.0 == files
            && memo.computed_at >= max_revision
        {
            return Rc::clone(&memo.value.1);
        }
        let lowered: Vec<FileDecls> = files.iter().map(|&f| self.lower(f)).collect();
        self.bump(Query::ModuleIndex);
        let options = ResolveOptions {
            dialect: self.dialect,
            autoproto: self.autoproto,
            case_insensitive: false,
            qcfuncs_off: false,
            target: None,
            intrinsics: Intrinsics::Undeclared,
            gmqcc: qc_preproc::GmqccCodegen::default(),
        };
        let index = Rc::new(resolve_module(&lowered, options));
        self.module = Some(Memo {
            value: (files.to_vec(), Rc::clone(&index)),
            computed_at: max_revision,
        });
        index
    }

    /// FTEF-31.4: each file's name and lines, which "Address-of temp on line" prints.
    fn places(&self) -> HashMap<FileId, FilePlace> {
        self.paths
            .iter()
            .map(|(&id, path)| {
                let text = self.files.get(&id).map_or(&[][..], |f| f.text.as_slice());
                let lines = std::iter::once(0)
                    .chain(
                        text.iter()
                            .enumerate()
                            .filter(|&(_, &b)| b == b'\n')
                            .map(|(at, _)| at.saturating_add(1)),
                    )
                    .collect();
                let name = path.to_string_lossy().into_owned();
                (id, FilePlace { name, lines })
            })
            .collect()
    }

    /// The module `input` read as the compiler reads it, memoized: its files preprocessed in
    /// compilation order (QC-9, QC-23.3; twice with autoprototyping, FTE-22.4), each file's
    /// expansion parsed and lowered, and the module resolved, with every definition,
    /// reference and diagnostic at a span of a source file (QC-9.7).
    ///
    /// Recomputes when any file with a path changes. Preprocessing then runs again, but a
    /// file whose expansion is the same text as before is not parsed or lowered again: an
    /// edit re-parses only the files whose expansion it changed. The analysis is shared with
    /// the memo, not copied: a module's index is large, and an editor asks for it at every
    /// pause in typing.
    ///
    /// GMQ-33.1: under GMQCC, a module that names intrinsics no file declares is analysed
    /// again with the files that make them, their declarations before its first file and their
    /// definitions after its last; [`ModuleAnalysis::compiled`] lists the files then read.
    pub fn analyze_module(&mut self, input: &ModuleInput) -> Rc<ModuleAnalysis> {
        let max_revision = self.input_revision();
        if let Some(memo) = &self.analysis
            && memo.value.0 == *input
            && memo.computed_at >= max_revision
        {
            return Rc::clone(&memo.value.1);
        }
        let mut analysis = self.analyze(input, Intrinsics::Undeclared);
        let files = analysis.index.intrinsic_files().cloned();
        match files {
            Some(files) => {
                let [declarations, definitions] = INTRINSIC_FILES;
                self.set_intrinsic_file(declarations, INTRINSIC_DECLARATIONS, files.declarations);
                self.set_intrinsic_file(definitions, INTRINSIC_DEFINITIONS, files.definitions);
                let mut compiled = Vec::with_capacity(input.compiled.len().saturating_add(2));
                compiled.push(declarations);
                compiled.extend(input.compiled.iter().copied());
                compiled.push(definitions);
                let with_intrinsics = ModuleInput {
                    compiled,
                    ..input.clone()
                };
                analysis = self.analyze(&with_intrinsics, Intrinsics::DeclaredFirst);
                // The intrinsics' own warnings, of names their parameters hide, are GMQCC's
                // code's, which it does not print.
                let own = |d: &FileDiagnostic| {
                    INTRINSIC_FILES.contains(&d.file)
                        && d.diagnostic.code.severity() == Severity::Warning
                };
                analysis.syntax.retain(|d| !own(d));
                analysis.index.diagnostics.retain(|d| !own(d));
            }
            None => {
                for file in INTRINSIC_FILES {
                    self.paths.remove(&file);
                    self.files.remove(&file);
                }
            }
        }
        let analysis = Rc::new(analysis);
        self.analysis = Some(Memo {
            value: (input.clone(), Rc::clone(&analysis)),
            computed_at: max_revision,
        });
        analysis
    }

    /// The latest revision of a file with a path, the intrinsics' files aside, which the
    /// analysis makes itself.
    fn input_revision(&self) -> Revision {
        self.paths
            .keys()
            .filter(|file| !INTRINSIC_FILES.contains(file))
            .map(|&f| self.file_revision(f))
            .max()
            .unwrap_or(Revision(0))
    }

    /// Sets the intrinsics' file `file`, at `path`, to `text`, unless it has it already, so an
    /// unchanged one is not read again.
    fn set_intrinsic_file(&mut self, file: FileId, path: &str, text: String) {
        if self.paths.contains_key(&file) && self.file_text(file) == text.as_bytes() {
            return;
        }
        self.set_file(file, PathBuf::from(path), text.into_bytes());
    }

    /// The module `input` analysed once, with its first file declaring the intrinsics or not.
    fn analyze(&mut self, input: &ModuleInput, intrinsics: Intrinsics) -> ModuleAnalysis {
        // FTEF-19.27: the prelude's files are the source form's `progs.src`, parsed as a
        // module's source; a file that is one no longer, or newly, is parsed again.
        let sources: HashSet<FileId> = input.prelude.iter().copied().collect();
        if sources != self.module_sources {
            for file in sources.symmetric_difference(&self.module_sources) {
                self.parses.remove(file);
                self.lowerings.remove(file);
            }
            self.module = None;
            self.module_sources = sources;
        }
        self.bump(Query::Preprocess);
        let preprocessed = {
            let mut files = Files {
                texts: HashMap::new(),
                ids: HashMap::new(),
                paths: HashMap::new(),
            };
            // The preprocessor names a file by its normalized path (QC-9.2), so the files are
            // looked up by theirs. A file included more than once has an id for each: its
            // lowest names it here, as it does to the editor, which keeps that id's text.
            for (&id, path) in &self.paths {
                let path = qc_project::normalize(path);
                let named = files.ids.entry(path.clone()).or_insert(id);
                *named = id.min(*named);
                files.paths.insert(id, path);
            }
            for (path, &id) in &files.ids {
                files.texts.insert(path.clone(), self.file_text(id));
            }
            preprocess(&files, input, self.dialect, self.autoproto)
        };
        let mut syntax = preprocessed.diagnostics.clone();
        let mut decls = Vec::with_capacity(input.compiled.len());
        let mut keywords = Vec::with_capacity(input.compiled.len());
        let mut relexed = Vec::new();
        let preprocessor_count = syntax.len();
        // FTEF-16.2, FTEF-35.4: a file is parsed knowing the types the files before it declared
        // and the reacc block they left open.
        let mut before = qc_syntax::Before::default();
        for (&id, rendered) in input.compiled.iter().zip(&preprocessed.files) {
            let file = self.expanded_file(id, rendered, Pass::Second, &before);
            before = file.parse.after().clone();
            keywords.push(file.parse.keywords().to_vec());
            // FTEF-21.17: the tokens an `extern` block lexed with other flags have the parser's
            // lexical errors and warnings, not the preprocessor's.
            relexed.extend(
                file.parse
                    .relexed()
                    .iter()
                    .filter_map(|&span| rendered.origins.locate(span)),
            );
            // FTEF-12.19: a single pass that prototypes part of the module skips those
            // initialisers as the first of two does.
            let skipped = match (&preprocessed.plan, preprocessed.autoproto) {
                (Some(plan), false) => plan.prototyped_initialisers(&file.parse, decls.len()),
                (Some(_) | None, _) => Vec::new(),
            };
            syntax.extend(rendered.parse_diagnostics(&file.parse, id, &skipped));
            decls.push(file.decls);
        }
        let FirstRead {
            decls: first_decls,
            keywords: first_keywords,
            relexed: first_relexed,
            syntax: first_syntax,
        } = self.read_first_pass(input, &preprocessed);
        if !relexed.is_empty() {
            let mut index = 0_usize;
            syntax.retain(|d| {
                let from_preprocessor = index < preprocessor_count;
                index = index.saturating_add(1);
                let lexical = lexer_code(d.diagnostic.code);
                let at = qc_diag::Span::new(d.diagnostic.span.start, d.diagnostic.span.start);
                !(from_preprocessor
                    && lexical
                    && relexed
                        .iter()
                        .any(|l| l.file == d.file && l.span.contains(at)))
            });
        }
        // The first pass found its own, which the second finds again unless its flags differ.
        for d in first_syntax {
            let at = qc_diag::Span::new(d.diagnostic.span.start, d.diagnostic.span.start);
            let relexed_there = lexer_code(d.diagnostic.code)
                && first_relexed
                    .iter()
                    .any(|l| l.file == d.file && l.span.contains(at));
            if !relexed_there && !syntax.contains(&d) {
                syntax.push(d);
            }
        }
        // FTEF-19.7: FTEQCC keeps a function's first declaration against one in a file named
        // `*extensions.qc`.
        let extensions = self
            .paths
            .iter()
            .filter(|(_, path)| {
                path.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.to_ascii_lowercase().ends_with("extensions.qc"))
            })
            .map(|(&id, _)| id)
            .collect();
        let places = self.places();
        let files = file_sources(&preprocessed.files, &keywords, &preprocessed.files);
        // The first pass reads the targets and message places of the second (FTEF-25,
        // FTEF-14.43).
        let first_sources = file_sources(&preprocessed.first, &first_keywords, &preprocessed.files);
        let sources = Sources {
            files: &files,
            extensions,
            places,
            plan: preprocessed.plan.as_ref(),
            first: preprocessed.autoproto.then_some(FirstPass {
                files: &first_decls,
                sources: &first_sources,
            }),
        };
        self.bump(Query::ModuleIndex);
        let command_line_flags = input
            .command_line
            .flags(qc_preproc::FlagSettings::default());
        let options = ResolveOptions {
            dialect: self.dialect,
            autoproto: preprocessed.autoproto,
            // FTEF-19.33, FTEF-19.28: only the command line sets `caseinsens`, and `qcfuncs`
            // before the core types are named.
            case_insensitive: command_line_flags.is_on(qc_preproc::FteFlag::Caseinsensitive),
            qcfuncs_off: !command_line_flags.is_on(qc_preproc::FteFlag::Qcfuncs),
            target: Some(preprocessed.target),
            intrinsics,
            gmqcc: qc_preproc::GmqccCodegen::of(&input.command_line),
        };
        let analysis = ModuleAnalysis {
            index: sources.resolve_mapped(&decls, options),
            syntax,
            options,
            compiled: input.compiled.clone(),
        };
        self.macros = preprocessed.macros;
        self.remember_origins(input, preprocessed.files);
        analysis
    }

    /// Keeps where each span of each compiled file's expansion came from (QC-9.7), for
    /// [`Db::expanded_origins`].
    fn remember_origins(&mut self, input: &ModuleInput, files: Vec<Rendered>) {
        self.origins.clear();
        self.targets.clear();
        self.frame_rates.clear();
        self.merges.clear();
        self.forced_crcs.clear();
        self.embedded.clear();
        self.printed.clear();
        for (&file, rendered) in input.compiled.iter().zip(files) {
            self.origins.insert(file, rendered.origins);
            self.targets.insert(file, rendered.targets);
            self.frame_rates.insert(file, rendered.frame_rates);
            self.merges.insert(file, rendered.merges);
            self.forced_crcs.insert(file, rendered.forced_crcs);
            self.embedded.insert(file, rendered.embedded);
            self.printed.insert(file, rendered.printed);
        }
    }

    /// FTEF-12.18: the first pass of a two-pass compile, read with its own flags, warning
    /// settings and keywords: each compiled file's declarations and keywords, the spans its
    /// `extern` blocks lexed otherwise, and the diagnostics the second pass may not find again.
    fn read_first_pass(&mut self, input: &ModuleInput, preprocessed: &Preprocessed) -> FirstRead {
        if preprocessed.first.is_empty() {
            self.expanded.retain(|(_, first), _| !*first);
        }
        let mut read = FirstRead {
            syntax: preprocessed
                .first_diagnostics
                .iter()
                .filter(|d| lexer_code(d.diagnostic.code))
                .cloned()
                .collect(),
            ..FirstRead::default()
        };
        let mut before = qc_syntax::Before::default();
        for (&id, rendered) in input.compiled.iter().zip(&preprocessed.first) {
            let file = self.expanded_file(id, rendered, Pass::First, &before);
            before = file.parse.after().clone();
            read.keywords.push(file.parse.keywords().to_vec());
            read.relexed.extend(
                file.parse
                    .relexed()
                    .iter()
                    .filter_map(|&span| rendered.origins.locate(span)),
            );
            // FTEF-12.19: what the first pass skips over, FTEQCC's parser does not read.
            let skipped = preprocessed
                .plan
                .as_ref()
                .map_or_default(|plan| plan.prototyped_initialisers(&file.parse, read.decls.len()));
            read.syntax
                .extend(rendered.parse_diagnostics(&file.parse, id, &skipped));
            read.decls.push(file.decls);
        }
        read
    }

    /// The lowered declarations of compiled file `file` as [`Db::analyze_module`] last read
    /// it, from its expansion (QC-9.7, QC-9.16); `None` before a module that compiles it has
    /// been analysed.
    #[must_use]
    pub fn expanded_decls(&self, file: FileId) -> Option<&FileDecls> {
        self.expanded
            .get(&(file, false))
            .map(|expanded| &expanded.decls)
    }

    /// The parse of compiled file `file`'s expansion as [`Db::analyze_module`] last read it,
    /// the tree the compiler lowers (QC-9.16), whose spans are those of
    /// [`Db::expanded_decls`]; `None` before a module that compiles it has been analysed.
    #[must_use]
    pub fn expanded_parse(&self, file: FileId) -> Option<&Parse> {
        self.expanded
            .get(&(file, false))
            .map(|expanded| &expanded.parse)
    }

    /// The declarations of compiled file `file`'s expansion in the order it writes them, with
    /// what the code generator reads of each (ADR-0032), at the spans of
    /// [`Db::expanded_decls`]; `None` before a module that compiles it has been analysed.
    #[must_use]
    pub fn declarations(&self, file: FileId) -> Option<FileOrder> {
        self.expanded_parse(file)
            .map(|parse| FileOrder::of(parse, self.dialect()))
    }

    /// Where each span of compiled file `file`'s expansion came from, as
    /// [`Db::analyze_module`] last read it (QC-9.7): a span of [`Db::expanded_parse`] located
    /// in a source file; `None` before a module that compiles it has been analysed.
    #[must_use]
    pub fn expanded_origins(&self, file: FileId) -> Option<&OriginMap> {
        self.origins.get(&file)
    }

    /// The compiler flags in force at offset `at` of source file `file` (FTEF-21.1): those at
    /// the first token of an expansion, of the compiled file with the lowest index, that came
    /// from `file` at or after `at`, as [`Db::analyze_module`] last read it; `None` when no
    /// expansion has one.
    #[must_use]
    pub fn flags_at_source(&self, file: FileId, at: usize) -> Option<qc_preproc::CompilerFlags> {
        let mut compiled: Vec<&FileId> = self.origins.keys().collect();
        compiled.sort_unstable();
        compiled.into_iter().find_map(|&unit| {
            let offset = self.origins.get(&unit)?.rendered_at(file, at)?;
            Some(self.expanded_parse(unit)?.flags_at(offset))
        })
    }

    /// Under FTEQCC, the output targets compiled file `file`'s expansion was read with and the
    /// offsets they hold from (FTEF-25), as [`Db::analyze_module`] last read it; empty before a
    /// module that compiles it has been analysed, or under vanilla.
    #[must_use]
    pub fn expanded_targets(&self, file: FileId) -> &[(usize, qc_progs::OpcodeTarget)] {
        self.targets.get(&file).map_or(&[][..], Vec::as_slice)
    }

    /// Under FTEQCC, the frame rates compiled file `file`'s expansion was read with and the
    /// offsets they hold from (FTEF-14.88), as [`Db::analyze_module`] last read it; empty before
    /// a module that compiles it has been analysed, or under vanilla.
    #[must_use]
    pub fn expanded_frame_rates(&self, file: FileId) -> &[(usize, qc_preproc::FrameRate)] {
        self.frame_rates.get(&file).map_or(&[][..], Vec::as_slice)
    }

    /// Under FTEQCC, compiled file `file`'s `#merge`s and the offsets of its last expansion they
    /// stand before (FTEF-14.93), as [`Db::analyze_module`] last read it; empty before a module
    /// that compiles it has been analysed, or under vanilla.
    #[must_use]
    pub fn expanded_merges(&self, file: FileId) -> &[(usize, MergeMark)] {
        self.merges.get(&file).map_or(&[][..], Vec::as_slice)
    }

    /// Under FTEQCC, compiled file `file`'s `#forcecrc`s and `#pragma forcecrc`s and the offsets
    /// of its last expansion they stand before (FTEF-12.5), as [`Db::analyze_module`] last read
    /// it; empty before a module that compiles it has been analysed, or under vanilla.
    #[must_use]
    pub fn expanded_forced_crcs(&self, file: FileId) -> &[(usize, qc_preproc::ForcedCrc)] {
        self.forced_crcs.get(&file).map_or(&[][..], Vec::as_slice)
    }

    /// The macros the module's files defined that are defined once every file is read, as
    /// [`Db::analyze_module`] last read them (FTEF-21.41).
    #[must_use]
    pub fn module_macros(&self) -> &[ModuleMacro] {
        &self.macros
    }

    /// Under FTEQCC, what FTEQCC prints as it reads compiled file `file`: each `#message` and,
    /// under `debugmacros`, each use of a macro with parameters (FTEF-21.44, FTEF-21.45), as
    /// [`Db::analyze_module`] last read it; empty under vanilla.
    #[must_use]
    pub fn expanded_printed(&self, file: FileId) -> &[(usize, Vec<u8>)] {
        self.printed.get(&file).map_or(&[][..], Vec::as_slice)
    }

    /// Under FTEQCC, the files compiled file `file` adds to the zip after the progs, in order:
    /// each `#datafile`'s (FTEF-14.94) and each file it includes (FTEF-21.40), as
    /// [`Db::analyze_module`] last read it; empty before a module that compiles it has been
    /// analysed, or under vanilla.
    #[must_use]
    pub fn expanded_embedded(
        &self,
        file: FileId,
    ) -> &[(qc_preproc::FileKind, qc_preproc::BuildFile)] {
        self.embedded.get(&file).map_or(&[][..], Vec::as_slice)
    }

    /// The parse and lowering of compiled file `file` whose expansion is `rendered`: the cached
    /// ones when the expansion and the lexer's flags and keywords in it are unchanged, otherwise
    /// parsed and lowered again.
    fn expanded_file(
        &mut self,
        file: FileId,
        rendered: &Rendered,
        pass: Pass,
        before: &qc_syntax::Before,
    ) -> ExpandedFile {
        let first = pass == Pass::First;
        let text = rendered.text.as_slice();
        // The first pass read as the second was, with the same text, flags, keywords and
        // types, is that parse again.
        if first
            && let Some(second) = self.expanded.get(&(file, false))
            && second.text == text
            && second.flags == rendered.flags
            && second.keywords == rendered.keywords
            && second.before == *before
        {
            return second.clone();
        }
        if let Some(cached) = self.expanded.get(&(file, first))
            && cached.text == text
            && cached.flags == rendered.flags
            && cached.keywords == rendered.keywords
            && cached.seams == rendered.seams
            && cached.before == *before
        {
            return cached.clone();
        }
        self.bump(Query::Parse);
        let parse = qc_syntax::parse_preprocessed_after(
            text,
            self.dialect,
            &rendered.flags,
            &rendered.keywords,
            &rendered.seams,
            before,
        );
        self.bump(Query::Lower);
        let decls = lower_file(&parse, self.dialect, file);
        let value = ExpandedFile {
            text: text.to_vec(),
            flags: rendered.flags.clone(),
            keywords: rendered.keywords.clone(),
            seams: rendered.seams.clone(),
            before: before.clone(),
            parse,
            decls,
        };
        self.expanded.insert((file, first), value.clone());
        value
    }
}

/// Whether the lexer gives `code` as it lexes a token's text, which lexing the token again with
/// other flags gives again or not (QCD-2, FTEF-12.12, FTEF-21.17): the lexical errors and the
/// lexer's own warnings, not the preprocessor's, such as a stale macro or a macro in a string.
const fn lexer_code(code: Code) -> bool {
    matches!(
        code,
        Code::E0101
            | Code::E0102
            | Code::E0103
            | Code::E0104
            | Code::E0105
            | Code::E0123
            | Code::E0124
            | Code::W0110
            | Code::W0111
            | Code::W0112
            | Code::W0118
            | Code::W0119
            | Code::W0120
            | Code::W0121
            | Code::W0123
    )
}

/// What [`Db::read_first_pass`] reads of the first pass.
#[derive(Default)]
struct FirstRead {
    /// Each compiled file's declarations.
    decls: Vec<FileDecls>,
    /// Each compiled file's keywords at each offset.
    keywords: Vec<Vec<(usize, qc_syntax::Keywords)>>,
    /// The spans its `extern` blocks lexed with other flags.
    relexed: Vec<Location>,
    /// Its diagnostics.
    syntax: Vec<FileDiagnostic>,
}

impl Rendered {
    /// The diagnostics of the parse of compiled file `id`, whose expansion is this expansion, at
    /// their source spans (QC-9.7), each warning as the settings where it stands report it
    /// (FTEF-19.22).
    fn parse_diagnostics<'a>(
        &'a self,
        parse: &'a Parse,
        id: FileId,
        skipped: &'a [qc_diag::Span],
    ) -> impl Iterator<Item = FileDiagnostic> + 'a {
        parse.diagnostics().iter().filter_map(move |d| {
            if skipped.iter().any(|s| s.contains(d.span)) {
                return None;
            }
            let settings = settings_at(&self.warnings, d.span.start);
            let code = settings.map_or(Some(d.code), |s| s.reported_code(d.code))?;
            let d = Diagnostic {
                code,
                message: d.message.clone(),
                span: d.span,
            };
            Some(locate_diagnostic(&self.origins, id, &d))
        })
    }
}

impl ProtoPlan {
    /// The spans of the initialisers, function bodies among them, of the declarations that FTEQCC's
    /// first pass reads with `autoprototype` on, in compiled file number `file` (FTEF-12.19): it
    /// skips over them.
    fn prototyped_initialisers(&self, parse: &Parse, file: usize) -> Vec<qc_diag::Span> {
        use qc_syntax::ast::AstNode;

        let Some(tree) = parse.tree() else {
            return Vec::new();
        };
        tree.declarations()
            .flat_map(|declaration| declaration.declarators().collect::<Vec<_>>())
            .filter_map(|declarator| {
                let start = declarator.name()?.span().start;
                let initialiser = declarator.initializer()?;
                self.proto_at(file, start)
                    .then(|| initialiser.syntax().span())
            })
            .collect()
    }
}

/// A parser diagnostic of a file's expansion, at the source span it came from (QC-9.7).
fn locate_diagnostic(origins: &OriginMap, file: FileId, d: &Diagnostic) -> FileDiagnostic {
    FileDiagnostic::new(d.code, origins.locate_or(file, d.span), d.message.clone())
}

/// What resolution reads with each of `files`, in order: its origins, warning settings and
/// `keywords`, and the targets and message places of the second pass's file of its index.
fn file_sources<'r>(
    files: &'r [Rendered],
    keywords: &'r [Vec<(usize, qc_syntax::Keywords)>],
    second: &'r [Rendered],
) -> Vec<FileSource<'r>> {
    files
        .iter()
        .enumerate()
        .map(|(index, rendered)| {
            let second = second.get(index);
            FileSource {
                origins: Some(&rendered.origins),
                warnings: &rendered.warnings,
                keywords: keywords.get(index).map_or(&[][..], Vec::as_slice),
                targets: second.map_or(&[][..], |r| r.targets.as_slice()),
                frame_rates: second.map_or(&[][..], |r| r.frame_rates.as_slice()),
                merges: second.map_or(&[][..], |r| r.merges.as_slice()),
                forced_crcs: second.map_or(&[][..], |r| r.forced_crcs.as_slice()),
                message_places: second.map_or(&[][..], |r| r.places.as_slice()),
            }
        })
        .collect()
}

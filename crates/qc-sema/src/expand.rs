// SPDX-License-Identifier: GPL-3.0-or-later

//! A module's files as the compiler reads them: after the preprocessor (QC-9).
//!
//! The parser cannot read a file as written when the file uses a macro as a statement
//! (`INHIBIT_COOP` in `rerelease-mg1`) or keeps code under a conditional that the build does
//! not take. So the semantic model preprocesses the module's files in compilation order
//! (`qc_preproc`), renders each file's tokens back to text, and parses and resolves that
//! text. Every token of the rendered text keeps the place it came from in the source: its own
//! span for an ordinary token, the outermost macro use for a token produced by expansion
//! (QC-9.7). [`OriginMap::locate`] maps a span of the rendered text back through those
//! origins, so every definition, reference and diagnostic is reported at a span of a source
//! file, while the lossless tree of the file as written stays the editing view.

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use qc_diag::{Code, Span};
use qc_lexer::TokenKind;
use qc_preproc::{
    CommandLine, FileRules, FileSpan, Loader, PpToken, Preprocessor, WarningSettings, stored_among,
};
use qc_project::{FileGraph, Form, Module, Via};

use crate::resolve::FileDiagnostic;
use crate::symbol::{FileId, Location};

/// Which files of a module the semantic model reads, and how (QC-23.3, PRJ-5).
///
/// Every id names a file whose path and text are in the [`crate::Db`]
/// ([`crate::Db::set_file`]). An `#include`d file is not listed: the preprocessor reads it
/// through its path when a listed file includes it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ModuleInput {
    /// Files preprocessed only for the macros they define, before the compiled files: the
    /// `progs.src` of FTEQCC's source form, whose own lines are the graph's (PRJ-4.4, PRJ-5).
    pub prelude: Vec<FileId>,
    /// The files compiled, in compilation order (QC-23.3).
    pub compiled: Vec<FileId>,
    /// What a `#pragma autoproto` of a list-form `progs.src` asks for (FTEF-12.18), which the
    /// graph reads, since that file is not preprocessed here.
    pub autoproto: Option<bool>,
    /// The module's include directories (PRJ-5.2), FTEQCC's `-I` options (FTEF-14.49).
    pub include_dirs: Vec<PathBuf>,
    /// The module's defines, each name and its body, defined before the first file
    /// (PRJ-5.4); none by default.
    pub defines: Vec<(String, String)>,
    /// FTEQCC's command line, whose `-W`, `-F` and `-K` options set the warnings and compiler
    /// flags the module is read with (FTEF-14.72); none by default.
    pub command_line: CommandLine,
    /// The name the compiler is given each file of [`Self::prelude`] and [`Self::compiled`] by,
    /// the graph's under FTEQCC (PRJ-6.7), which `__FILE__` writes and an `#include` is joined
    /// to (FTEF-14.74, FTEF-14.75). A file with none is named by its path.
    pub names: BTreeMap<FileId, String>,
    /// The directory the name an `#include` is joined to is the file of, FTEQCC's working
    /// directory, the graph's when it names its files (PRJ-6.8); empty by default, so a name is
    /// the file of that path.
    pub dir: PathBuf,
    /// Why each file the graph could not read was not read (PRJ-4.15), so the preprocessor's
    /// E0111 gives the reason; none by default.
    pub unread: BTreeMap<PathBuf, String>,
    /// How the module's names open its files (PRJ-7); as the host does by default.
    pub file_rules: FileRules,
    /// The module's fixed names (PRJ-5.19); none by default.
    pub fixed: Vec<String>,
    /// The module's compiler options (PRJ-2.18), which under FTEQCC's dialects are
    /// [`Self::command_line`] after the dialect's own, and under id's are what `qcc` does after
    /// compiling; none by default.
    pub options: Vec<String>,
    /// The bytes of each file a `#merge` or `#datafile` names, by its path, which the graph
    /// read (FTEF-14.93, FTEF-14.94); none by default.
    pub build_files: BTreeMap<PathBuf, Vec<u8>>,
    /// Under FTEQCC, the module's source as `QCC_LoadFile` keeps it for the zip after the
    /// progs (FTEF-21.40), which the graph read; none by default.
    pub source: Option<qc_preproc::BuildFile>,
}

impl ModuleInput {
    /// The input for a module's file graph, each file named by its index in
    /// `graph.files` (as [`Location::file`] is): the root `progs.src` of the source form is
    /// the prelude, and every file the graph lists but did not reach by an `#include` of
    /// another file is compiled, in the graph's order, by the graph's name for it, in the graph's
    /// directory (FTEF-14.75).
    #[must_use]
    pub fn from_graph(graph: &FileGraph) -> Self {
        let mut input = Self {
            autoproto: graph.autoproto,
            unread: graph.unread.clone(),
            build_files: graph.build_files.clone(),
            source: graph.source.clone(),
            ..Self::default()
        };
        for (index, file) in graph.files.iter().enumerate() {
            let id = FileId::new(index);
            match file.via {
                // PRJ-5.2: a file included by a compiled file is read where that file includes
                // it; one a list-form `progs.src` includes is compiled at that point.
                Via::Include if file.parent.is_some() => continue,
                Via::Include => input.compiled.push(id),
                Via::Root if graph.form == Some(Form::Source) => input.prelude.push(id),
                Via::Root | Via::Listed | Via::IncludeList => input.compiled.push(id),
            }
            if let Some(name) = &file.name {
                input.names.insert(id, name.clone());
            }
        }
        if !input.names.is_empty() {
            input.dir.clone_from(&graph.dir);
        }
        input
    }

    /// The input for `module`: its file graph's ([`Self::from_graph`]) with its include
    /// directories and its defines (PRJ-5.4).
    #[must_use]
    pub fn from_module(module: &Module) -> Self {
        let mut input = Self {
            include_dirs: module.include_dirs.clone(),
            defines: module
                .defines
                .iter()
                .map(|d| (d.name.clone(), d.value.clone()))
                .collect(),
            ..Self::from_graph(&module.graph)
        };
        // PRJ-4.13: GMQCC has no source form; a source that is QuakeC is the file it compiles,
        // its `#include`s read where they stand, as it compiles a file named on its command line.
        // PRJ-4.14: and the module is read as FTEQCC reads GMQCC's code, with `-std=gmqcc`.
        let mut args: Vec<String> = Vec::new();
        if module.dialect == qc_project::Dialect::Gmqcc {
            let mut compiled = core::mem::take(&mut input.prelude);
            compiled.append(&mut input.compiled);
            input.compiled = compiled;
            args.push("-std=gmqcc".to_owned());
        }
        // PRJ-2.17: a PreQCC module is read as FTEQCC reads it with `-std=preqcc`.
        if module.dialect == qc_project::Dialect::Preqcc {
            args.push("-std=preqcc".to_owned());
        }
        // PRJ-2.18: the module's own options follow the dialect's.
        if module.dialect != qc_project::Dialect::Vanilla {
            args.extend(module.options.iter().cloned());
        }
        input.command_line = CommandLine::new(&args);
        input.options.clone_from(&module.options);
        input.file_rules = module.dialect.file_rules();
        input.fixed.clone_from(&module.fixed);
        input
    }
}

/// Where each byte range of a rendered file came from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OriginMap {
    /// For each token of the rendered text, in order: the offset it starts at and its origin.
    origins: Vec<(usize, Location)>,
}

impl OriginMap {
    /// [`Self::locate`] of `span`, or `span` in `file` itself, the rendered file, when it has
    /// no origin.
    #[must_use]
    pub(crate) fn locate_or(&self, file: FileId, span: Span) -> Location {
        self.locate(span).unwrap_or(Location { file, span })
    }

    /// The source location of the span `span` of the rendered text (QC-9.7): from the origin
    /// of the token it starts in to the end of the origin of the token it ends in, when the
    /// two are in the same file and in order, and otherwise the first token's origin alone.
    /// `None` when the rendered text has no token at or before `span.start`.
    #[must_use]
    pub fn locate(&self, span: Span) -> Option<Location> {
        let first = self.origin_at(span.start)?;
        let last_byte = span.end.checked_sub(1).filter(|&e| e > span.start);
        let Some(last) = last_byte.and_then(|e| self.origin_at(e)) else {
            return Some(first);
        };
        if last.file == first.file && last.span.end >= first.span.start {
            return Some(Location {
                file: first.file,
                span: first.span.to(last.span),
            });
        }
        Some(first)
    }

    /// The rendered offset of the first token from source file `file` that starts at or after
    /// its offset `at`; `None` when the rendered text has none.
    #[must_use]
    pub fn rendered_at(&self, file: FileId, at: usize) -> Option<usize> {
        self.origins
            .iter()
            .find(|(_, origin)| origin.file == file && origin.span.start >= at)
            .map(|(offset, _)| *offset)
    }

    /// A map from `(offset, origin)` pairs in rendered order.
    #[cfg(test)]
    pub(crate) fn from_origins(origins: Vec<(usize, Location)>) -> Self {
        Self { origins }
    }

    /// The origin of the token the rendered offset `offset` belongs to.
    fn origin_at(&self, offset: usize) -> Option<Location> {
        let at = self.origins.partition_point(|(start, _)| *start <= offset);
        let index = at.checked_sub(1)?;
        self.origins.get(index).map(|(_, location)| *location)
    }
}

/// One compiled file after preprocessing: the text the parser reads and its origins.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Rendered {
    /// The rendered tokens.
    pub(crate) text: Vec<u8>,
    /// Where each token came from.
    pub(crate) origins: OriginMap,
    /// The rendered offset each token starts at, every token's, in order: the preprocessor
    /// marks pragmas by token index, and a token with no source location has no origin.
    pub(crate) starts: Vec<usize>,
    /// Under FTEQCC, the changes to the compiler flags the pragmas make: the rendered offset
    /// from which each holds, and the change (FTEF-12.12, FTEF-21.1); empty under the vanilla
    /// dialect.
    pub(crate) flags: Vec<(usize, qc_preproc::FlagEdit)>,
    /// Under FTEQCC, the warning settings: the rendered offset from which each holds, and the
    /// settings (FTEF-14.63, FTEF-19.22); empty under the vanilla dialect.
    pub(crate) warnings: Vec<(usize, WarningSettings)>,
    /// Under FTEQCC, the output target and the opcodes it has: the rendered offset from which
    /// each holds, and the target (FTEF-25); empty under the vanilla dialect.
    pub(crate) targets: Vec<(usize, qc_progs::OpcodeTarget)>,
    /// Under FTEQCC, `qcc_framerate`: the rendered offset from which each holds, and the rate
    /// (FTEF-14.88); empty under the vanilla dialect.
    pub(crate) frame_rates: Vec<(usize, qc_preproc::FrameRate)>,
    /// Under FTEQCC, the changes to the keywords the pragmas make: the rendered offset from
    /// which each holds, and the change (FTEF-20.17); empty under the vanilla dialect.
    pub(crate) keywords: Vec<(usize, qc_preproc::KeywordEdit)>,
    /// Under FTEQCC, each `#pragma autoproto` of the file: the rendered offset from which it
    /// holds and the setting it makes (FTEF-12.18); empty under the vanilla dialect.
    pub(crate) pragmas: Vec<(usize, bool)>,
    /// Under FTEQCC, where FTEQCC's messages say the text is: from each rendered offset, the
    /// file's name and how far its line numbers are from the source's (FTEF-14.43).
    pub(crate) places: Vec<(usize, String, i64)>,
    /// The rendered offset of each string token that follows a string token it does not make
    /// one string with: FTEQCC's lexer joins the parts of a string written in one text, not a
    /// macro's string and the one beside it (FTEF-21.17).
    pub(crate) seams: Vec<usize>,
    /// Under FTEQCC, each `#merge` of the file: the rendered offset of the token after it, the
    /// progs it read and where it stands (FTEF-14.93).
    pub(crate) merges: Vec<(usize, MergeMark)>,
    /// Under FTEQCC, each `#forcecrc` and `#pragma forcecrc` of the file: the rendered offset of
    /// the token after it and the CRC it forces (FTEF-12.5).
    pub(crate) forced_crcs: Vec<(usize, qc_preproc::ForcedCrc)>,
    /// Under FTEQCC, the files the file adds to the zip after the progs, in order: each
    /// `#datafile`'s (FTEF-14.94) and each file it includes (FTEF-21.40).
    pub(crate) embedded: Vec<(qc_preproc::FileKind, qc_preproc::BuildFile)>,
    /// Under FTEQCC, what FTEQCC prints as it reads the file, each at the offset in the
    /// expansion of the first token after it (FTEF-21.44, FTEF-21.45).
    pub(crate) printed: Vec<(usize, Vec<u8>)>,
}

/// A `#merge` the preprocessor ran (FTEF-14.93): the progs it read and the directive's place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeMark {
    /// The progs.
    pub file: Rc<qc_preproc::BuildFile>,
    /// The directive, where an error about it is reported.
    pub location: Location,
}

/// FTEQCC's `autoprototype` flag over the first pass: whether it is on where each compiled file
/// starts and from which rendered offset each `#pragma autoproto` of the file sets it
/// (FTEF-12.18). A declaration read while it is on is only prototyped, with no body and no
/// value (FTEF-12.18).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ProtoPlan {
    /// For each compiled file, in order: the flag where the file starts, and its changes.
    files: Vec<(bool, Vec<(usize, bool)>)>,
    /// The flag after the last file, which decides whether FTEQCC makes a second pass.
    last: bool,
}

impl ProtoPlan {
    /// The plan for `initial`, the flag before the first file, and the first pass's `files`.
    fn new(initial: bool, files: &[Rendered]) -> Self {
        let mut state = initial;
        let mut plan = Vec::with_capacity(files.len());
        for file in files {
            plan.push((state, file.pragmas.clone()));
            state = file.pragmas.last().map_or(state, |&(_, on)| on);
        }
        Self {
            files: plan,
            last: state,
        }
    }

    /// Whether FTEQCC prototypes what it reads at the rendered offset `at` of compiled file
    /// `file`: the flag as the last pragma that holds from at or before `at` set it.
    pub(crate) fn proto_at(&self, file: usize, at: usize) -> bool {
        let Some((start, pragmas)) = self.files.get(file) else {
            return false;
        };
        let held = pragmas.partition_point(|&(from, _)| from <= at);
        held.checked_sub(1)
            .and_then(|i| pragmas.get(i))
            .map_or(*start, |&(_, on)| on)
    }

    /// Whether any token of `files` is read while the flag is on.
    fn any_proto(&self, files: &[Rendered]) -> bool {
        files
            .iter()
            .enumerate()
            .any(|(index, file)| file.starts.iter().any(|&start| self.proto_at(index, start)))
    }
}

/// The settings among `warnings`, each the offset it holds from, in force at `at`: the last
/// that starts at or before it; `None` when there are none, as under the vanilla dialect.
pub(crate) fn settings_at(
    warnings: &[(usize, WarningSettings)],
    at: usize,
) -> Option<WarningSettings> {
    warnings
        .iter()
        .take_while(|(from, _)| *from <= at)
        .last()
        .or_else(|| warnings.first())
        .map(|(_, settings)| *settings)
}

/// The preprocessed module: each compiled file rendered, and the preprocessor's diagnostics
/// at their source spans.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Preprocessed {
    /// The compiled files' renderings, in the order of [`ModuleInput::compiled`].
    pub(crate) files: Vec<Rendered>,
    /// Lexical and preprocessor diagnostics.
    pub(crate) diagnostics: Vec<FileDiagnostic>,
    /// Whether FTEQCC makes a second pass (FTE-22.3): `autoprototype` is on when the first pass
    /// ends, by the caller or by the last `#pragma autoproto` of the module (FTEF-12.18). Then
    /// [`Self::files`] is the second pass's rendering and [`Self::first`] the first's.
    pub(crate) autoproto: bool,
    /// With a second pass, the first pass's rendering of the compiled files.
    pub(crate) first: Vec<Rendered>,
    /// With a second pass, the first pass's lexical and preprocessor diagnostics.
    pub(crate) first_diagnostics: Vec<FileDiagnostic>,
    /// What the first pass prototypes (FTEF-12.18), when it prototypes anything or a second
    /// pass follows it; `None` for a single pass that prototypes nothing.
    pub(crate) plan: Option<ProtoPlan>,
    /// The output format once the last file is read (FTEF-22.5).
    pub(crate) target: qc_progs::TargetFormat,
    /// The macros the files defined that are defined once the last file is read (FTEF-21.41).
    pub(crate) macros: Vec<ModuleMacro>,
}

/// A macro a file of the module defined that is defined once every file is read, which
/// `dumptags` lists (FTEF-21.41).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleMacro {
    /// Its name as defined.
    pub name: String,
    /// Where its name is written.
    pub location: Location,
    /// The number it was added to FTEQCC's table by, the last added the highest.
    pub order: u64,
}

/// Reads files out of the database by path, so the preprocessor sees the editor's buffers
/// rather than the disk.
struct DbLoader<'a> {
    texts: &'a HashMap<PathBuf, &'a [u8]>,
    /// The files a `#merge` or `#datafile` reads (FTEF-14.93, FTEF-14.94).
    build_files: &'a BTreeMap<PathBuf, Vec<u8>>,
    /// Why the graph did not read each file it could not (PRJ-4.15).
    unread: &'a BTreeMap<PathBuf, String>,
}

impl Loader for DbLoader<'_> {
    /// Among the database's files, so PRJ-7.4's names find the files the graph found.
    fn stored_name(&mut self, path: &Path) -> Option<OsString> {
        let names = self.texts.keys().chain(self.build_files.keys());
        stored_among(path, names.map(PathBuf::as_path))
    }

    fn load(&mut self, path: &Path) -> io::Result<Vec<u8>> {
        if let Some(text) = self.texts.get(path) {
            return Ok(text.to_vec());
        }
        if let Some(bytes) = self.build_files.get(path) {
            return Ok(bytes.clone());
        }
        // The graph did not read it: its reason, missing or not a regular file, or else that it
        // could not be read, which holds of every file the graph has not.
        let reason = self
            .unread
            .get(path)
            .map_or("it could not be read", String::as_str);
        Err(io::Error::new(io::ErrorKind::NotFound, reason.to_owned()))
    }
}

/// The files of the database the preprocessor can read: each path's text and id.
pub(crate) struct Files<'a> {
    /// Each file's text by its path.
    pub(crate) texts: HashMap<PathBuf, &'a [u8]>,
    /// Each file's id by its path.
    pub(crate) ids: HashMap<PathBuf, FileId>,
    /// Each file's path by its id.
    pub(crate) paths: HashMap<FileId, PathBuf>,
}

/// Preprocesses the module `input` in `dialect` (QC-9, QC-23.3), and with FTEQCC's
/// autoprototyping twice, as FTEQCC reads the files twice (FTE-22.3, FTE-22.4).
/// `autoproto` is FTEQCC's `-Fautoproto`, the flag `autoprototype` starts with. A `#pragma
/// autoproto` anywhere in the first pass sets it from there on, since `numpr_globals` is
/// `RESERVED_OFS` until the compile ends, and FTEQCC makes the second pass when it is on at the
/// end of the first (FTEF-12.18). The second pass skips the pragma (`if (!autoprototyped)`).
pub(crate) fn preprocess(
    files: &Files<'_>,
    input: &ModuleInput,
    dialect: qc_lexer::Dialect,
    autoproto: bool,
) -> Preprocessed {
    let loader = DbLoader {
        texts: &files.texts,
        build_files: &input.build_files,
        unread: &input.unread,
    };
    let mut pp = Preprocessor::new(loader)
        .with_dialect(dialect)
        .with_command_line(input.command_line.clone())
        .with_include_dirs(&input.include_dirs)
        .with_defines(&input.defines)
        .with_fixed(&input.fixed)
        .with_file_rules(input.file_rules)
        .with_working_dir(&input.dir);
    let (mut pass, prelude) = files.run(&mut pp, input);
    // FTEF-14.72: the command line's `-Fautoproto` sets `autoprototype` before the first pass.
    let flagged = dialect.has_fteqcc_extensions()
        && input
            .command_line
            .flags(qc_preproc::FlagSettings::default())
            .is_on(qc_preproc::FteFlag::Autoprototype);
    let initial = prelude.or(input.autoproto).unwrap_or(autoproto || flagged);
    let plan = ProtoPlan::new(initial, &pass.files);
    if !plan.last {
        if plan.any_proto(&pass.files) {
            pass.plan = Some(plan);
        }
        pass.macros = files.macros(&pp);
        return pass;
    }
    pp.restart();
    let (mut again, _) = files.run(&mut pp, input);
    again.autoproto = true;
    again.first = pass.files;
    again.first_diagnostics = pass.diagnostics;
    again.plan = Some(plan);
    again.macros = files.macros(&pp);
    again
}

impl Files<'_> {
    /// One pass over the prelude and the compiled files, and the setting of the last `#pragma
    /// autoproto` of the prelude, which holds before the first compiled file (FTEF-12.18).
    fn run<L: Loader>(
        &self,
        pp: &mut Preprocessor<L>,
        input: &ModuleInput,
    ) -> (Preprocessed, Option<bool>) {
        let mut out = Preprocessed::default();
        let mut pragma = None;
        let listed = input
            .prelude
            .iter()
            .map(|id| (id, false))
            .chain(input.compiled.iter().map(|id| (id, true)));
        for (id, compiled) in listed {
            let read = match self.paths.get(id) {
                Some(path) => {
                    // FTEF-14.75: the preprocessor is given the file's name where the input has
                    // one.
                    // PRJ-4.10: the prelude is the module's source, read as `QCC_main` reads it.
                    let output = match (input.names.get(id), compiled) {
                        (Some(name), true) => pp.preprocess_file_named(path, name.as_bytes()),
                        (Some(name), false) => pp.preprocess_source_named(path, name.as_bytes()),
                        (None, true) => pp.preprocess_file(path),
                        (None, false) => pp.preprocess_source(path),
                    };
                    output.map_err(|err| format!("{}: {err}", path.display()))
                }
                None => Err(format!("file {} has no path", id.index())),
            };
            let output = match read {
                Ok(output) => output,
                Err(err) => {
                    // QCD-5.2: a listed file that cannot be read (QC-23.5).
                    let location = Location {
                        file: *id,
                        span: Span::new(0, 0),
                    };
                    out.diagnostics.push(FileDiagnostic::new(
                        Code::E0402,
                        location,
                        format!("Error opening {err}"),
                    ));
                    if compiled {
                        out.files.push(Rendered::default());
                    }
                    continue;
                }
            };
            if !compiled {
                if let Some(&(_, on, _)) = output.autoproto.last() {
                    pragma = Some(on);
                }
                continue;
            }
            for d in output.diagnostics {
                let Some(location) = self.source_location(pp, d.span) else {
                    continue;
                };
                out.diagnostics
                    .push(FileDiagnostic::new(d.code, location, d.message));
            }
            let mut rendered = self.render(pp, &output.tokens);
            let offset_of = |rendered: &Rendered, token: usize| {
                rendered
                    .starts
                    .get(token)
                    .copied()
                    .unwrap_or(rendered.text.len())
            };
            rendered.flags = output
                .flags
                .iter()
                .map(|&(token, flags)| (offset_of(&rendered, token), flags))
                .collect();
            rendered.warnings = output
                .warnings
                .iter()
                .map(|&(token, settings)| (offset_of(&rendered, token), settings))
                .collect();
            rendered.targets = output
                .targets
                .iter()
                .map(|&(token, target)| (offset_of(&rendered, token), target))
                .collect();
            rendered.frame_rates = output
                .frame_rates
                .iter()
                .map(|&(token, rate)| (offset_of(&rendered, token), rate))
                .collect();
            rendered.keywords = output
                .keywords
                .iter()
                .map(|&(token, edit)| (offset_of(&rendered, token), edit))
                .collect();
            rendered.pragmas = output
                .autoproto
                .iter()
                .map(|&(token, on, _)| (offset_of(&rendered, token), on))
                .collect();
            rendered.places = output
                .places
                .iter()
                .map(|(token, name, delta)| {
                    let name = String::from_utf8_lossy(name).into_owned();
                    (offset_of(&rendered, *token), name, *delta)
                })
                .collect();
            rendered.forced_crcs = output
                .forced_crcs
                .iter()
                .map(|&(token, crc)| (offset_of(&rendered, token), crc))
                .collect();
            rendered.merges = output
                .merges
                .into_iter()
                .filter_map(|(token, file, span)| {
                    let location = self.source_location(pp, span)?;
                    let mark = MergeMark {
                        file: Rc::new(file),
                        location,
                    };
                    Some((offset_of(&rendered, token), mark))
                })
                .collect();
            rendered.embedded = output.embedded;
            rendered.printed = output
                .printed
                .into_iter()
                .map(|(token, text)| (offset_of(&rendered, token), text))
                .collect();
            out.files.push(rendered);
        }
        out.target = pp.target();
        (out, pragma)
    }

    /// The database location of a preprocessor span: the database file with the same path, and the
    /// bytes of it the span's text came from (FTEF-14.64).
    /// The macros the files defined that are defined now, at their places in the database's
    /// files (FTEF-21.41).
    fn macros<L: Loader>(&self, pp: &Preprocessor<L>) -> Vec<ModuleMacro> {
        pp.defined_macros()
            .into_iter()
            .filter_map(|defined| {
                Some(ModuleMacro {
                    location: self.source_location(pp, defined.at)?,
                    name: defined.name,
                    order: defined.order,
                })
            })
            .collect()
    }

    fn source_location<L: Loader>(&self, pp: &Preprocessor<L>, span: FileSpan) -> Option<Location> {
        let source = pp.sources().file(span.file)?;
        let file = *self.ids.get(&source.path)?;
        Some(Location {
            file,
            span: source.file_span(span.span),
        })
    }

    /// Renders a preprocessed file as text: each token's own bytes (a resolved frame reference
    /// as its number), a line break wherever the token's origin moves to another line, and a
    /// space otherwise. A token that starts its line indented stays indented, since the parser's
    /// recovery treats a token in column 0 as the start of a top-level declaration (QCD-1.4).
    fn render<L: Loader>(&self, pp: &Preprocessor<L>, tokens: &[PpToken]) -> Rendered {
        let mut out = Rendered::default();
        let mut last_line = None;
        let mut last: Option<&PpToken> = None;
        // The database file of the last token's source, which the next token nearly always shares:
        // looking each token's file up by its whole path was a fifth of a recompile (#966).
        let mut known: Option<(qc_preproc::FileId, Option<FileId>)> = None;
        for token in tokens {
            let origin = pp.origin(token);
            let line = pp.sources().line(origin);
            if line != last_line {
                if !out.text.is_empty() {
                    out.text.push(b'\n');
                }
                let file = pp.sources().file(origin.file);
                let indented = file
                    .and_then(|f| origin.span.start.checked_sub(1).and_then(|i| f.text.get(i)))
                    .is_some_and(|b| *b != b'\n');
                if indented {
                    out.text.push(b' ');
                }
            } else if !last.is_some_and(|last| adjacent(pp, last, token)) {
                out.text.push(b' ');
            }
            last_line = line;
            if last.is_some_and(|last| unjoined_strings(last, token)) {
                out.seams.push(out.text.len());
            }
            last = Some(token);
            out.starts.push(out.text.len());
            let file = match known {
                Some((id, file)) if id == origin.file => file,
                _ => {
                    let file = pp
                        .sources()
                        .file(origin.file)
                        .and_then(|source| self.ids.get(&source.path).copied());
                    known = Some((origin.file, file));
                    file
                }
            };
            if let (Some(file), Some(source)) = (file, pp.sources().file(origin.file)) {
                let location = Location {
                    file,
                    span: source.file_span(origin.span),
                };
                out.origins.origins.push((out.text.len(), location));
            }
            let own = token
                .spelling
                .as_deref()
                .map(str::as_bytes)
                .or_else(|| pp.sources().text(token.span))
                .unwrap_or_default();
            match token.kind {
                TokenKind::Float(value) if own.first() == Some(&b'$') => {
                    out.text.extend_from_slice(value.to_string().as_bytes());
                }
                _ => out.text.extend_from_slice(own),
            }
        }
        out
    }
}

/// Whether `last` and `next` are strings that `QCC_PR_LexString` does not read into one: it
/// joins the parts written in the text it is reading, a macro's text or a file's, so strings of
/// two expansions, or of an expansion and the source, or of two files, are two tokens.
fn unjoined_strings(last: &PpToken, next: &PpToken) -> bool {
    matches!(last.kind, TokenKind::String(_))
        && matches!(next.kind, TokenKind::String(_))
        && match (last.expansion, next.expansion) {
            (None, None) => last.span.file != next.span.file,
            (from, to) => from != to,
        }
}

/// Whether `next` comes right after `last` in the text the compiler reads, both rendered as
/// those bytes (QC-9.16): they touch ([`PpToken::touches`]: in the source, in a macro's body,
/// in one argument, or under FTEQCC an argument and the body token it is written against), and
/// neither is a built-in constant's value in the source nor a frame reference rendered as its
/// number. The two are rendered with no space between, since a rule may depend on it: a C
/// label is a name with its `:` right after it (FTEF-18.23), and an FTEQCC `#` opens a
/// builtin only right before its number or string (FTE-23.1).
fn adjacent<L: Loader>(pp: &Preprocessor<L>, last: &PpToken, next: &PpToken) -> bool {
    // QC-9.16: a token an expansion made, a `##` paste or a `#` string, is its text there.
    let as_written = |token: &PpToken| match &token.spelling {
        Some(_) => token.expansion.is_some(),
        None => pp
            .sources()
            .text(token.span)
            .is_some_and(|text| text.first() != Some(&b'$')),
    };
    next.touches(last) && as_written(last) && as_written(next)
}

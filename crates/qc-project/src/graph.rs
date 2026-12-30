// SPDX-License-Identifier: GPL-3.0-or-later

//! A module's ordered file graph (PRJ-4, PRJ-5, PRJ-6).
//!
//! The source is read a line at a time, and under the FTEQCC and GMQCC dialects each QuakeC
//! file with the preprocessor's directive reader (PRJ-5.13, PRJ-5.15). Only the directives
//! that decide which files are read are followed; everything else is the preprocessor's (QC-9)
//! and the dialect profiles' work.

mod cursor;
mod find;
mod follow;
mod form;
mod line;
mod missing;

use cursor::{Base, Cursor};
use find::{IncludeDir, Marked};
use form::{progs_text, source_form};
use line::{code_line, com_parse_words, directive, list_words};
pub use missing::MissingSource;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use qc_lexer::{Code, Dialect};
use qc_lexer::{is_name_char, is_name_start};
use qc_preproc::{
    BuildFile, FileRules, FileStart, Loader, ModuleState, normalize, qcc_cached_text,
};

/// Most entries a module's file graph may hold (PRJ-6.4).
///
/// `PRJ_MAX_FILES` in `docs/spec/project-file.md`: a bound on graphs that bring files in
/// exponentially often, such as each file including the next one twice.
pub const PRJ_MAX_FILES: usize = 65_536;

/// Most files a graph may be reading at once, the module's source included (PRJ-6.3).
///
/// `PRJ_MAX_DEPTH` in `docs/spec/project-file.md`: a bound on files that bring themselves in
/// with no `#pragma once`.
pub(crate) const PRJ_MAX_DEPTH: usize = 200;

/// The UTF-8 byte order mark, skipped at the start of a file (PRJ-5.1).
const UTF8_BOM: &[u8] = b"\xef\xbb\xbf";

/// How a module's source is read (PRJ-4.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// id's list: the output, then the source files (QC-23, PRJ-4.12).
    List,
    /// FTEQCC's source form: the file is QuakeC and is compiled first (PRJ-4.4).
    Source,
}

/// How a file came into the graph (PRJ-6.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Via {
    /// The module's source, read in source form.
    Root,
    /// An entry of a list-form `progs.src`.
    Listed,
    /// An entry of an `#includelist`.
    IncludeList,
    /// An `#include`.
    Include,
}

/// One entry of a file graph: a file compiled at this point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphFile {
    /// The file, as resolved.
    pub path: PathBuf,
    /// Under FTEQCC the file's name as the compiler is given it (PRJ-6.7): the name
    /// `progs.src`, an `#includelist` or an `#include` gives, joined to the name of the file it
    /// was found beside or of the include directory it was found in, relative to
    /// [`FileGraph::dir`]. `__FILE__` writes it (FTEF-14.74). `None` under the other dialects.
    pub name: Option<String>,
    /// How it came in.
    pub via: Via,
    /// The entry of the file that brought it in; `None` for the root and for list entries.
    pub parent: Option<GraphIndex>,
}

/// The place of an entry in [`FileGraph::files`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GraphIndex(usize);

impl GraphIndex {
    /// The entry at `index`.
    #[must_use]
    pub const fn new(index: usize) -> Self {
        Self(index)
    }

    /// Its index in [`FileGraph::files`].
    #[must_use]
    pub const fn index(self) -> usize {
        self.0
    }
}

/// A problem found while building a graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// Its code (QCD-5, QCD-8).
    pub code: Code,
    /// The message, with the names filled in.
    pub message: String,
    /// The file holding the directive or list entry that raised it.
    pub file: PathBuf,
    /// The 1-based line of the directive or entry, or 0 for the whole source (PRJ-6.5).
    pub line: u32,
}

/// The files one module compiles, in order (PRJ-6.1).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileGraph {
    /// How the source was read; `None` when it could not be read.
    pub form: Option<Form>,
    /// The directory the files' names are relative to, the module's source's own, where FTEQCC
    /// is run (PRJ-6.7, PRJ-6.8).
    pub dir: PathBuf,
    /// The files compiled, in compilation order.
    pub files: Vec<GraphFile>,
    /// The output the source declares (PRJ-4.12, PRJ-5.6).
    pub declared_output: Option<PathBuf>,
    /// The other programs' sources it registers with `#pragma sourcefile` (PRJ-5.7).
    pub sourcefiles: Vec<PathBuf>,
    /// What a `#pragma autoproto [N]` in a list-form `progs.src` asks for, which comes
    /// before every definition of the module (FTEF-12.18); `None` when there is none.
    pub autoproto: Option<bool>,
    /// The problems found.
    pub diagnostics: Vec<Diagnostic>,
    /// Each file a list entry or a directive named that could not be read, the first place it
    /// was looked for, and why: missing, or not a regular file (PRJ-4.15). The compiler, which
    /// reads only what the graph read, gives the same reason.
    pub unread: BTreeMap<PathBuf, String>,
    /// The bytes of each file a `#merge` or `#datafile` names that could be read, by its path
    /// in [`Self::dir`], where FTEQCC opens it (FTEF-14.93, FTEF-14.94): the compiler reads
    /// them from here.
    pub build_files: BTreeMap<PathBuf, Vec<u8>>,
    /// Under FTEQCC, the module's source as `QCC_LoadFile` keeps it for the zip after the
    /// progs, by its name (FTEF-21.40); `None` under the other dialects, or when it could not
    /// be read.
    pub source: Option<BuildFile>,
    /// The files that have code after an `#includelist`, their own or one of a file they
    /// `#include`: the files of their lists are read where they stand (PRJ-6.9).
    pub in_place: BTreeSet<GraphIndex>,
}

impl FileGraph {
    /// The file that is compiled while the file `index` is read: the file itself, or the one an
    /// `#include` brought it into (PRJ-5.2).
    fn unit_of(&self, index: GraphIndex) -> GraphIndex {
        let mut unit = index;
        while let Some(parent) = self
            .files
            .get(unit.0)
            .filter(|file| file.via == Via::Include)
            .and_then(|file| file.parent)
        {
            unit = parent;
        }
        unit
    }

    /// The files compiled on their own, in order. Every other file is read where it stands in one
    /// of them: an `#include`d one (PRJ-5.2) and one of a list read in place (PRJ-6.9).
    #[must_use]
    pub fn units(&self) -> Vec<GraphIndex> {
        let mut units = BTreeSet::new();
        for (index, file) in self.files.iter().enumerate() {
            let inside = match (file.via, file.parent) {
                (Via::Include, parent) => parent.is_some(),
                (Via::IncludeList, Some(parent)) => {
                    let unit = self.unit_of(parent);
                    self.in_place.contains(&unit) || !units.contains(&unit)
                }
                (Via::Root | Via::Listed | Via::IncludeList, _) => false,
            };
            if !inside {
                units.insert(GraphIndex(index));
            }
        }
        units.into_iter().collect()
    }

    /// Whether the graph is a list of programs rather than a module (PRJ-1.5): a source file
    /// alone, naming no output and registering other source files.
    #[must_use]
    pub(crate) fn is_program_list(&self) -> bool {
        self.form == Some(Form::Source)
            && self.files.len() == 1
            && self.declared_output.is_none()
            && !self.sourcefiles.is_empty()
    }
}

/// A macro defined before a module's first file (PRJ-2.6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Define {
    /// Its name.
    pub name: String,
    /// Its body; empty for `NAME` alone.
    pub value: String,
}

impl Define {
    /// Parses `NAME` or `NAME=VALUE`, where `NAME` is a QuakeC name (QC-3.1).
    #[must_use]
    pub fn parse(entry: &str) -> Option<Self> {
        let (name, value) = entry.split_once('=').unwrap_or((entry, ""));
        let mut bytes = name.bytes();
        let first = bytes.next()?;
        let is_name = is_name_start(first) && bytes.all(is_name_char);
        is_name.then(|| Self {
            name: name.to_owned(),
            value: value.to_owned(),
        })
    }
}

fn dir_of(path: &Path) -> PathBuf {
    path.parent().map_or_default(Path::to_path_buf)
}

fn lossy(bytes: Option<&[u8]>) -> String {
    String::from_utf8_lossy(bytes.unwrap_or_default()).into_owned()
}

struct Builder<'l, L> {
    loader: &'l mut L,
    root_dir: PathBuf,
    /// The macros, and under FTEQCC and GMQCC its count of open sides (PRJ-5.4, PRJ-5.13,
    /// PRJ-5.15).
    state: ModuleState,
    include_dirs: Vec<IncludeDir>,
    once: HashSet<Marked>,
    stack: Vec<Cursor>,
    /// The compiled files a list of which was read (PRJ-6.9).
    listing: BTreeSet<GraphIndex>,
    graph: FileGraph,
    /// The module's dialect, which decides how an `#if` reads (PRJ-5.5, FTEF-14.33).
    dialect: Dialect,
    /// How the module's names open its files (PRJ-7).
    files: FileRules,
}

/// What a module's dialect and manifest decide of how its files are read, beyond its defines
/// and include directories.
#[derive(Clone, Copy, Debug, Default)]
pub struct ModuleRules<'a> {
    /// How its names open its files (PRJ-7.1, PRJ-7.4).
    pub files: FileRules,
    /// Its fixed names (PRJ-5.19).
    pub fixed: &'a [String],
    /// What it reads when its source cannot be opened (PRJ-4.16).
    pub missing: MissingSource,
}

/// Bytes of a name as text, each byte that is no UTF-8 replaced.
fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

impl<'l, L: Loader> Builder<'l, L> {
    /// A graph with no file yet, of a module whose source is in `root_dir`.
    fn new(
        loader: &'l mut L,
        root_dir: PathBuf,
        defines: &[Define],
        include_dirs: &[PathBuf],
        dialect: Dialect,
        rules: ModuleRules<'_>,
    ) -> Self {
        let defines = defines.iter().map(|d| (d.name.clone(), d.value.clone()));
        let state = if dialect == Dialect::Fteqcc {
            ModuleState::fteqcc(defines)
        } else {
            ModuleState::new(defines)
        };
        Self {
            loader,
            state: state.with_fixed(rules.fixed),
            include_dirs: include_dirs
                .iter()
                .map(|dir| IncludeDir::given(dir, &root_dir, dialect))
                .collect(),
            once: HashSet::new(),
            stack: Vec::new(),
            listing: BTreeSet::new(),
            graph: FileGraph {
                dir: root_dir.clone(),
                ..FileGraph::default()
            },
            root_dir,
            dialect,
            files: rules.files,
        }
    }

    /// The path and the bytes of the module's source `src`, or of what is read instead of one that
    /// cannot be opened. `None` when there is neither, which is reported.
    fn read_source(
        &mut self,
        src: PathBuf,
        name: Option<&String>,
        missing: MissingSource,
    ) -> Option<(PathBuf, Vec<u8>)> {
        let err = match self.files.open(self.loader, &src) {
            Ok((src, text)) => {
                // FTEF-21.40: `QCC_LoadFile (qccmprogsdat, ...)` keeps the source for the zip.
                self.graph.source = name.map(|name| BuildFile {
                    name: name.clone().into_bytes(),
                    bytes: qcc_cached_text(text.clone()),
                });
                return Some((src, text));
            }
            Err(err) => err,
        };
        match missing.instead(self.loader, &self.root_dir) {
            Ok(text) => Some((src, text)),
            Err(why) => {
                let message =
                    why.unwrap_or_else(|| format!("Error opening {}: {err}", src.display()));
                self.report(Code::E0402, message, &src, 0);
                None
            }
        }
    }

    /// Tells the form of the source `src` and puts it on the stack to be read.
    fn start(&mut self, src: PathBuf, name: Option<String>, text: Vec<u8>) {
        let fte_reader = self.dialect.has_fteqcc_extensions();
        let listed = progs_text(&text, self.dialect);
        let form = source_form(&listed, self.dialect);
        self.graph.form = Some(form.unwrap_or(Form::List));
        let cursor = match form {
            Some(Form::Source) => {
                self.graph.files.push(GraphFile {
                    path: src.clone(),
                    name: name.clone(),
                    via: Via::Root,
                    parent: None,
                });
                if fte_reader {
                    Cursor::fteqcc(src, name, text, Some(0), FileStart::Source)
                } else {
                    Cursor::vanilla(src, name, text, Some(0))
                }
            }
            // PRJ-4.9: FTEQCC reads a list with no word, an empty output name and no file, as it
            // reads any other list.
            Some(Form::List) | None if fte_reader => Cursor::fteqcc_list(src, name, text),
            Some(Form::List) => Cursor::list(src, name, listed),
            None => {
                let message = "No destination filename.  qcc -help for info.".to_owned();
                self.report(Code::E0401, message, &src, 0);
                return;
            }
        };
        self.stack.push(cursor);
    }

    /// The compiled file being read; `None` in a list-form `progs.src`.
    fn unit(&self) -> Option<GraphIndex> {
        let entry = self.stack.last()?.entry?;
        Some(self.graph.unit_of(GraphIndex(entry)))
    }

    fn report(&mut self, code: Code, message: String, file: &Path, line: u32) {
        self.graph.diagnostics.push(Diagnostic {
            code,
            message,
            file: file.to_path_buf(),
            line,
        });
    }

    /// Reads the files on the stack, the innermost first, until none is left.
    fn run(&mut self) {
        while let Some(cursor) = self.stack.last_mut() {
            if let Some((word, line, via)) = cursor.pending.pop_front() {
                self.bring_in(&word, line, via);
            } else if let Some(reader) = &mut cursor.fte {
                let event = reader.next(&mut self.state);
                self.fte_event(event);
            } else if let Some((text, number)) = cursor.next_line() {
                self.line(text, number);
            } else if let Some(done) = self.stack.pop() {
                self.end_file(&done);
            }
        }
    }

    /// Reports what was still open at the end of a file.
    fn end_file(&mut self, done: &Cursor) {
        // QC-23.9: id's `COM_Parse` reads on past the end of the text for the closing quote; this
        // profile ends the list with an error.
        if let Some((_, opened)) = done.quote {
            let message = "EOF inside quote".to_owned();
            self.report(Code::E0101, message, &done.path, opened);
        }
        if let Some(opened) = done.include_list {
            let message = "#includelist without #endlist".to_owned();
            self.report(Code::E0406, message, &done.path, opened);
        }
    }

    /// Reads one line of the innermost file: a directive, or the words of a list.
    fn line(&mut self, text: Vec<u8>, number: u32) {
        let Some(cursor) = self.stack.last_mut() else {
            return;
        };
        if !cursor.in_comment && cursor.quote.is_none() && directive(&text).is_some() {
            self.directive_line(text, number);
            return;
        }
        if !cursor.taking() {
            return;
        }
        let (words, in_comment, via) = match (cursor.include_list, cursor.base) {
            (Some(_), _) => {
                let (words, c) = list_words(&text, cursor.in_comment);
                (words, c, Via::IncludeList)
            }
            (None, Base::Progs { .. }) => {
                let (bytes, opened) = cursor.quote.take().unzip();
                let ending = cursor.ending;
                let (words, c, still) = com_parse_words(&text, ending, cursor.in_comment, bytes);
                cursor.quote = still.map(|bytes| (bytes, opened.unwrap_or(number)));
                (words, c, Via::Listed)
            }
            (None, Base::Code) => (Vec::new(), code_line(&text, cursor.in_comment), Via::Root),
        };
        cursor.in_comment = in_comment;
        for word in words {
            if let Base::Progs { output_seen: false } = cursor.base
                && cursor.include_list.is_none()
            {
                cursor.base = Base::Progs { output_seen: true };
                self.graph.declared_output = Some(normalize(&dir_of(&cursor.path).join(word)));
            } else {
                cursor.pending.push_back((word, number, via));
            }
        }
    }

    /// Follows the directive of the line `text`, and of the lines a `\\` at its end joins to it.
    fn directive_line(&mut self, mut text: Vec<u8>, number: u32) {
        let Some(cursor) = self.stack.last_mut() else {
            return;
        };
        while text.last() == Some(&b'\\') {
            text.pop();
            match cursor.next_line() {
                Some((more, _)) => {
                    text.push(b'\n');
                    text.extend_from_slice(&more);
                }
                None => break,
            }
        }
        if let Some((name, operand)) = directive(&text) {
            self.directive(&name, operand, number);
        }
        if let Some(cursor) = self.stack.last_mut() {
            cursor.in_comment = cursor.taking() && code_line(&text, false);
        }
    }
}

/// Builds the file graph of the module whose source is `src` (PRJ-4 to PRJ-7).
///
/// `defines` are defined before the first file (PRJ-5.4) and `include_dirs` are searched
/// after the including file's directory (PRJ-5.2); an `#if` is read as `dialect` reads it
/// (PRJ-5.5, FTEF-14.33); `rules` say which names no file changes and how names open files
/// (PRJ-5.19, PRJ-7). Implements PRJ-4 to PRJ-7; the list form follows QC-23.
pub fn build_graph<L: Loader>(
    loader: &mut L,
    src: &Path,
    defines: &[Define],
    include_dirs: &[PathBuf],
    dialect: Dialect,
    rules: ModuleRules<'_>,
) -> FileGraph {
    let src = normalize(src);
    // PRJ-6.7: FTEQCC is run in the source's directory, so it names the source by its file
    // name, `compilingrootfile`.
    let name = (dialect == Dialect::Fteqcc).then(|| {
        src.file_name()
            .unwrap_or(src.as_os_str())
            .to_string_lossy()
            .into_owned()
    });
    let mut builder = Builder::new(loader, dir_of(&src), defines, include_dirs, dialect, rules);
    if let Some((src, text)) = builder.read_source(src, name.as_ref(), rules.missing) {
        builder.start(src, name, text);
    }
    builder.run();
    builder.graph
}

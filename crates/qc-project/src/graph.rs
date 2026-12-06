// SPDX-License-Identifier: GPL-3.0-or-later

//! A module's ordered file graph (PRJ-4, PRJ-5, PRJ-6).
//!
//! The source is read a line at a time, and under the FTEQCC and GMQCC dialects each QuakeC
//! file with the preprocessor's directive reader (PRJ-5.13, PRJ-5.15). Only the directives
//! that decide which files are read are followed; everything else is the preprocessor's (QC-9)
//! and the dialect profiles' work.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::io;
use std::path::{Component, Path, PathBuf};

use qc_lexer::{Code, Dialect, is_whitespace};
use qc_lexer::{Directive, Pragma, is_name_char, is_name_start};
use qc_preproc::{
    BuildFile, FileRules, FileStart, FteEvent, FteFileReader, Loader, ModuleState, com_parse, cond,
    include_dir_name, join_paths, normalize, pragma_include_dir, qcc_cached_text, qcc_load_as,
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
}

impl FileGraph {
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

/// Whether `byte` is one of the bytes `COM_Parse` makes a token of its own, which ends a word
/// (QC-23.2).
const fn single_token(byte: u8) -> bool {
    matches!(byte, b'{' | b'}' | b'(' | b')' | b'\'' | b':')
}

/// The name a quoted word of `quoted` bytes opens: its text up to a NUL in it, as the token is
/// a C string (QC-23.7).
fn quoted_name(quoted: &[u8]) -> String {
    lossy(quoted.split(|b| *b == 0).next())
}

/// What a line scan meets at a byte (PRJ-5.1): the end of a `/* */` comment it is inside, which
/// it goes on after; the line ending inside one; a `//` comment, which ends the line; a `/*`,
/// which it goes on after as inside one; the line's end; or a byte of code.
enum Step {
    At(usize),
    InComment,
    LineComment,
    End,
    Code(u8),
}

/// The step of a line scan at byte `i` of `line`, `in_comment` saying it is inside a `/* */`
/// comment, which the step updates.
fn comment_step(line: &[u8], i: usize, in_comment: &mut bool) -> Step {
    if *in_comment {
        return match find(line, i, b"*/") {
            Some(end) => {
                *in_comment = false;
                Step::At(end.saturating_add(2))
            }
            None => Step::InComment,
        };
    }
    match (line.get(i), line.get(i.saturating_add(1))) {
        (None, _) => Step::End,
        (Some(b'/'), Some(b'/')) => Step::LineComment,
        (Some(b'/'), Some(b'*')) => {
            *in_comment = true;
            Step::At(i.saturating_add(2))
        }
        (Some(&byte), _) => Step::Code(byte),
    }
}

/// Splits `line`, which ends with the bytes `ending`, into tokens as `COM_Parse` does (QC-23.2),
/// skipping `/* */` comments too (PRJ-4.2), `quote` the bytes of a quoted word the lines before
/// left open, which runs on to its closing quote whatever lines it takes (QC-23.9). Returns the
/// tokens, whether the line ends inside a `/* */` comment, and the bytes of a quoted word it
/// leaves open, its line's ending among them.
fn com_parse_words(
    line: &[u8],
    ending: &[u8],
    mut in_comment: bool,
    quote: Option<Vec<u8>>,
) -> (Vec<String>, bool, Option<Vec<u8>>) {
    let mut words = Vec::new();
    let mut i = 0_usize;
    let open = |mut bytes: Vec<u8>, from: &[u8]| {
        bytes.extend_from_slice(from);
        bytes.extend_from_slice(ending);
        bytes
    };
    if let Some(mut bytes) = quote {
        let Some(close) = line.iter().position(|b| *b == b'"') else {
            return (words, in_comment, Some(open(bytes, line)));
        };
        bytes.extend_from_slice(line.get(..close).unwrap_or_default());
        words.push(quoted_name(&bytes));
        i = close.saturating_add(1);
    }
    loop {
        let byte = match comment_step(line, i, &mut in_comment) {
            Step::At(at) => {
                i = at;
                continue;
            }
            Step::InComment => return (words, true, None),
            Step::LineComment => break,
            Step::End => break,
            Step::Code(byte) => byte,
        };
        let next = line.get(i.saturating_add(1)).copied();
        match (byte, next) {
            // QC-23.8: `while ( (c = *data) <= ' ')` with a signed `char`.
            _ if is_whitespace(byte) => i = i.saturating_add(1),
            (b'"', _) => {
                let start = i.saturating_add(1);
                let rest = line.get(start..).unwrap_or_default();
                let Some(len) = rest.iter().position(|b| *b == b'"') else {
                    return (words, in_comment, Some(open(Vec::new(), rest)));
                };
                let end = start.saturating_add(len);
                words.push(quoted_name(line.get(start..end).unwrap_or_default()));
                i = end.saturating_add(1);
            }
            _ if single_token(byte) => {
                words.push(char::from(byte).to_string());
                i = i.saturating_add(1);
            }
            _ => {
                let start = i;
                while let Some(&b) = line.get(i) {
                    // QC-23.8: `} while (c>32);` ends the word at a byte of 0x80 or more too.
                    if is_whitespace(b) || single_token(b) {
                        break;
                    }
                    i = i.saturating_add(1);
                }
                words.push(lossy(line.get(start..i)));
            }
        }
    }
    (words, in_comment, None)
}

/// Splits an `#includelist` line into words (PRJ-5.3). Returns the words and whether the line
/// ends inside a `/* */` comment.
fn list_words(line: &[u8], mut in_comment: bool) -> (Vec<String>, bool) {
    let mut words = Vec::new();
    let mut i = 0_usize;
    loop {
        let byte = match comment_step(line, i, &mut in_comment) {
            Step::At(at) => {
                i = at;
                continue;
            }
            Step::InComment => return (words, true),
            Step::LineComment => break,
            Step::End => break,
            Step::Code(byte) => byte,
        };
        let next = line.get(i.saturating_add(1)).copied();
        match (byte, next) {
            _ if byte <= b' ' || matches!(byte, b',' | b';' | b'(' | b')' | b']') => {
                i = i.saturating_add(1);
            }
            _ => {
                let start = i;
                while let Some(&b) = line.get(i) {
                    let comment = b == b'/' && line.get(i.saturating_add(1)) == Some(&b'/');
                    if b <= b' ' || matches!(b, b',' | b';' | b'(' | b')' | b']') || comment {
                        break;
                    }
                    i = i.saturating_add(1);
                }
                let word = lossy(line.get(start..i));
                let word = word
                    .strip_prefix('"')
                    .and_then(|w| w.strip_suffix('"'))
                    .map_or_else(|| word.clone(), str::to_owned);
                if !word.is_empty() {
                    words.push(word);
                }
            }
        }
    }
    (words, in_comment)
}

/// Scans a line of QuakeC for comments, skipping string and character literals (PRJ-5.1).
/// Returns whether the line ends inside a `/* */` comment.
fn code_line(line: &[u8], mut in_comment: bool) -> bool {
    let mut i = 0_usize;
    loop {
        let byte = match comment_step(line, i, &mut in_comment) {
            Step::At(at) => {
                i = at;
                continue;
            }
            Step::InComment => return true,
            Step::LineComment => return false,
            Step::End => break,
            Step::Code(byte) => byte,
        };
        let next = line.get(i.saturating_add(1)).copied();
        match (byte, next) {
            (b'"' | b'\'', _) => {
                i = i.saturating_add(1);
                while let Some(&b) = line.get(i) {
                    i = i.saturating_add(1);
                    if b == b'\\' {
                        i = i.saturating_add(1);
                    } else if b == byte {
                        break;
                    }
                }
            }
            _ => i = i.saturating_add(1),
        }
    }
    in_comment
}

fn find(haystack: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    haystack
        .get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .and_then(|at| from.checked_add(at))
}

fn lossy(bytes: Option<&[u8]>) -> String {
    String::from_utf8_lossy(bytes.unwrap_or_default()).into_owned()
}

/// The directive on a line, if it is one (PRJ-5.1): its name and the text after the name.
fn directive(line: &[u8]) -> Option<(String, &[u8])> {
    let blank = |b: &u8| *b == b' ' || *b == b'\t';
    let start = line.iter().position(|b| !blank(b))?;
    let rest = line.get(start..)?.strip_prefix(b"#")?;
    let skip = rest.iter().take_while(|b| blank(b)).count();
    let rest = rest.get(skip..)?;
    let first = rest.first()?;
    if !is_name_start(*first) {
        return None;
    }
    let len = rest.iter().take_while(|b| is_name_char(**b)).count();
    Some((lossy(rest.get(..len)), rest.get(len..).unwrap_or_default()))
}

/// The operand of `#include`, `#output` and similar: the text of a `"..."` or `<...>`.
fn quoted(operand: &[u8]) -> Option<String> {
    let operand = operand.trim_ascii_start();
    let close = match operand.first()? {
        b'"' => b'"',
        b'<' => b'>',
        _ => return None,
    };
    let body = operand.get(1..)?;
    let len = body.iter().position(|b| *b == close)?;
    Some(lossy(body.get(..len)))
}

/// The first name in `text`, after blanks.
fn first_name(text: &[u8]) -> Option<String> {
    let text = text.trim_ascii_start();
    let len = text.iter().take_while(|b| is_name_char(**b)).count();
    (len > 0).then(|| lossy(text.get(..len)))
}

/// What the words of a line are, in the file being read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Base {
    /// QuakeC: words are ignored.
    Code,
    /// A list-form `progs.src`: the first word is the output, the rest are files.
    Progs { output_seen: bool },
}

#[derive(Debug)]
struct Cursor {
    path: PathBuf,
    /// The file's name (PRJ-6.7).
    name: Option<String>,
    /// The file being compiled while this one is read, FTEQCC's `compilingfile`: the file
    /// itself, or for an `#include`d one the file that included it is read for.
    unit: PathBuf,
    /// The name of [`Self::unit`].
    unit_name: Option<String>,
    text: Vec<u8>,
    pos: usize,
    line: u32,
    entry: Option<usize>,
    base: Base,
    include_list: Option<u32>,
    /// The conditional blocks open in the file (PRJ-5.5).
    conds: cond::CondStack<()>,
    in_comment: bool,
    /// In a list, the bytes of a quoted word open at the end of the line read last, and the line
    /// it opened on (QC-23.9).
    quote: Option<(Vec<u8>, u32)>,
    /// The bytes that ended the line read last: `\r\n`, `\n`, or none at the end of the text.
    ending: &'static [u8],
    pending: VecDeque<(String, u32, Via)>,
    /// Under the FTEQCC and GMQCC dialects, the reader of a QuakeC file, which reads it in place
    /// of the lines above (PRJ-5.13, PRJ-5.15).
    fte: Option<FteFileReader>,
}

impl Cursor {
    fn new(
        path: PathBuf,
        name: Option<String>,
        text: Vec<u8>,
        entry: Option<usize>,
        base: Base,
    ) -> Self {
        Self {
            unit: path.clone(),
            path,
            unit_name: name.clone(),
            name,
            pos: if text.starts_with(UTF8_BOM) {
                UTF8_BOM.len()
            } else {
                0
            },
            text,
            line: 0,
            entry,
            base,
            include_list: None,
            conds: cond::CondStack::default(),
            in_comment: false,
            quote: None,
            ending: b"",
            pending: VecDeque::new(),
            fte: None,
        }
    }

    /// A list-form `progs.src` whose text is `text`, as [`progs_text`] gives it.
    fn list(path: PathBuf, name: Option<String>, text: Vec<u8>) -> Self {
        let base = Base::Progs { output_seen: false };
        // Reading starts at the text's start: `new` of no text gives no mark to pass over.
        Self {
            text,
            ..Self::new(path, name, Vec::new(), None, base)
        }
    }

    /// A QuakeC file of a vanilla module, of `bytes`: its text ends at its first NUL byte, as
    /// id's `LoadFile` and the lexer end it (QC-1.1, PRJ-5.1).
    fn vanilla(
        path: PathBuf,
        name: Option<String>,
        mut bytes: Vec<u8>,
        entry: Option<usize>,
    ) -> Self {
        if let Some(nul) = bytes.iter().position(|&b| b == 0) {
            bytes.truncate(nul);
        }
        Self::new(path, name, bytes, entry, Base::Code)
    }

    /// A list-form `progs.src` of an FTEQCC or GMQCC module, of `bytes`, read as FTEQCC reads it
    /// (PRJ-4.9).
    fn fteqcc_list(path: PathBuf, name: Option<String>, bytes: Vec<u8>) -> Self {
        let base = Base::Progs { output_seen: true };
        let mut cursor = Self::new(path, name, Vec::new(), None, base);
        cursor.fte = Some(FteFileReader::progs(bytes));
        cursor
    }

    /// A QuakeC file of an FTEQCC or GMQCC module, read as FTEQCC reads it from `start`
    /// (PRJ-5.13, PRJ-5.15).
    fn fteqcc(
        path: PathBuf,
        name: Option<String>,
        text: Vec<u8>,
        entry: Option<usize>,
        start: FileStart,
    ) -> Self {
        let mut cursor = Self::new(path, name, Vec::new(), entry, Base::Code);
        cursor.fte = Some(FteFileReader::new(text, start));
        cursor
    }

    fn taking(&self) -> bool {
        self.conds.taking()
    }

    /// The next line without its line break, with its 1-based number.
    fn next_line(&mut self) -> Option<(Vec<u8>, u32)> {
        let rest = self.text.get(self.pos..).filter(|r| !r.is_empty())?;
        let len = rest.iter().position(|b| *b == b'\n');
        let line = rest.get(..len.unwrap_or(rest.len()))?;
        let crlf = len.is_some() && line.ends_with(b"\r");
        self.ending = match (len, crlf) {
            (Some(_), true) => b"\r\n",
            (Some(_), false) => b"\n",
            (None, _) => b"",
        };
        let line = line.strip_suffix(b"\r").unwrap_or(line).to_vec();
        self.pos = match len {
            Some(len) => self.pos.saturating_add(len).saturating_add(1),
            None => self.text.len(),
        };
        self.line = self.line.saturating_add(1);
        Some((line, self.line))
    }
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

/// What a module whose source cannot be opened reads instead (PRJ-4.16).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MissingSource {
    /// Nothing: the source that cannot be opened is the module's error.
    #[default]
    Nothing,
    /// FTEQCC's `-Facc` with no source (`QCC_FindQCFiles`): a list whose output is
    /// `progs.dat` and whose files are the `.qc` files of the source's directory, in the
    /// order of their names ignoring case.
    QcFiles,
}

/// The output `QCC_FindQCFiles` writes first in the list it makes (`strcat(qccmsrc,
/// "progs.dat\n")`).
const FOUND_OUTPUT: &[u8] = b"progs.dat";
/// The extension `QCC_FindQCFiles` lists (`FindFirstFile("*.qc", &fd)`).
const QC_EXTENSION: &[u8] = b".qc";

impl MissingSource {
    /// The text read instead of the source in `dir`, or why there is none: FTEQCC's error when
    /// the directory has no `.qc` file, else `None` for the open error itself.
    fn instead<L: Loader>(self, loader: &mut L, dir: &Path) -> Result<Vec<u8>, Option<String>> {
        if self == Self::Nothing {
            return Err(None);
        }
        // `FindFirstFile` matches the pattern ignoring case; `stricmp` orders the names, and
        // two that differ only in case, which Windows cannot hold, keep the order of their bytes.
        let mut names: Vec<Vec<u8>> = loader
            .file_names(dir)
            .into_iter()
            .map(|name| name.as_encoded_bytes().to_vec())
            .filter(|name| {
                name.len() > QC_EXTENSION.len()
                    && name
                        .get(name.len().saturating_sub(QC_EXTENSION.len())..)
                        .is_some_and(|tail| tail.eq_ignore_ascii_case(QC_EXTENSION))
            })
            .collect();
        if names.is_empty() {
            return Err(Some("Couldn't find any qc files.".to_owned()));
        }
        names.sort_by(|a, b| {
            a.to_ascii_lowercase()
                .cmp(&b.to_ascii_lowercase())
                .then_with(|| a.cmp(b))
        });
        let mut text = FOUND_OUTPUT.to_vec();
        text.push(b'\n');
        for name in names {
            text.extend_from_slice(&name);
            text.push(b'\n');
        }
        Ok(text)
    }
}

/// An include directory: under FTEQCC its name, which a file found in it is named by
/// (PRJ-6.7), and its path.
#[derive(Debug)]
struct IncludeDir {
    name: Option<String>,
    path: PathBuf,
}

/// What `#pragma once` marks (PRJ-5.9): under FTEQCC the name of the file being compiled, which
/// `QCC_FindBestInclude` compares with the name it finds (`if (!strcmp(onced->name, fullname))`,
/// PRJ-6.8); under the other dialects the file.
#[derive(Debug, PartialEq, Eq, Hash)]
enum Marked {
    Name(String),
    Path(PathBuf),
}

impl Marked {
    /// The mark of the file at `path` named `name`: its name when it has one.
    fn of(name: Option<&String>, path: &Path) -> Self {
        name.map_or_else(|| Self::Path(path.to_path_buf()), |n| Self::Name(n.clone()))
    }
}

/// Bytes of a name as text, each byte that is no UTF-8 replaced.
fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Whether FTEQCC's `QCC_JoinPaths` takes `word` as it is: it starts with `/` or `\`.
fn absolute(word: &str) -> bool {
    word.starts_with(['/', '\\'])
}

impl<L: Loader> Builder<'_, L> {
    /// The file FTEQCC opens for the name `name`: the one of that name in the directory it is
    /// run in, the source's (PRJ-6.8).
    fn open_path(&self, name: &str) -> PathBuf {
        normalize(&self.root_dir.join(name))
    }

    /// The name and the file of `word` found beside the file at `base`, named `base_name`
    /// under FTEQCC (PRJ-6.7, PRJ-6.8), or under the other dialects in `base`'s directory with
    /// no name (PRJ-5.2).
    fn beside(
        &self,
        word: &str,
        base_name: Option<&String>,
        base: &Path,
    ) -> (Option<String>, PathBuf) {
        match base_name {
            Some(base_name) => {
                let name = text(&join_paths(word.as_bytes(), base_name.as_bytes()));
                let path = self.open_path(&name);
                (Some(name), path)
            }
            None => (None, normalize(&dir_of(base).join(word))),
        }
    }

    /// The name and the file of `word` found in the include directory `dir` (PRJ-6.7): under
    /// FTEQCC the word after the directory's name, the file in the directory's path, or the
    /// word alone and its file when `QCC_JoinPaths` takes it as it is.
    fn in_dir(&self, word: &str, dir: &IncludeDir) -> (Option<String>, PathBuf) {
        match &dir.name {
            Some(_) if absolute(word) => (Some(word.to_owned()), self.open_path(word)),
            Some(dir_name) => {
                let name = text(&join_paths(word.as_bytes(), dir_name.as_bytes()));
                (Some(name), normalize(&dir.path.join(word)))
            }
            None => (None, normalize(&dir.path.join(word))),
        }
    }

    fn report(&mut self, code: Code, message: String, file: &Path, line: u32) {
        self.graph.diagnostics.push(Diagnostic {
            code,
            message,
            file: file.to_path_buf(),
            line,
        });
    }

    fn run(&mut self) {
        while let Some(cursor) = self.stack.last_mut() {
            if let Some((word, line, via)) = cursor.pending.pop_front() {
                self.bring_in(&word, line, via);
                continue;
            }
            if let Some(reader) = &mut cursor.fte {
                let event = reader.next(&mut self.state);
                self.fte_event(event);
                continue;
            }
            let Some((mut text, number)) = cursor.next_line() else {
                let Some(done) = self.stack.pop() else {
                    continue;
                };
                // QC-23.9: id's `COM_Parse` reads on past the end of the text for the closing
                // quote; this profile ends the list with an error.
                if let Some((_, opened)) = done.quote {
                    let message = "EOF inside quote".to_owned();
                    self.report(Code::E0101, message, &done.path, opened);
                }
                if let Some(opened) = done.include_list {
                    let message = "#includelist without #endlist".to_owned();
                    self.report(Code::E0406, message, &done.path, opened);
                }
                continue;
            };
            let in_quote = cursor.quote.is_some();
            let is_directive = !cursor.in_comment && !in_quote && directive(&text).is_some();
            if !cursor.taking() && !is_directive {
                continue;
            }
            if is_directive {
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
                    let operand = operand.to_vec();
                    self.directive(&name, &operand, number);
                }
                if let Some(cursor) = self.stack.last_mut() {
                    cursor.in_comment = cursor.taking() && code_line(&text, false);
                }
                continue;
            }
            let (words, in_comment, via) = match (cursor.include_list, cursor.base) {
                (Some(_), _) => {
                    let (words, c) = list_words(&text, cursor.in_comment);
                    (words, c, Via::IncludeList)
                }
                (None, Base::Progs { .. }) => {
                    let (bytes, opened) = cursor.quote.take().unzip();
                    let ending = cursor.ending;
                    let (words, c, still) =
                        com_parse_words(&text, ending, cursor.in_comment, bytes);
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
    }

    /// Acts on what the FTEQCC reader of the innermost file met, or ends the file (PRJ-5.13).
    fn fte_event(&mut self, event: Option<FteEvent>) {
        let Some(event) = event else {
            self.stack.pop();
            return;
        };
        match event {
            FteEvent::Include { name, line } => {
                self.bring_in(&lossy(Some(&name)), line, Via::Include)
            }
            FteEvent::ListEntry { name, line } => {
                self.bring_in(&lossy(Some(&name)), line, Via::IncludeList);
            }
            FteEvent::Output { name, .. } => {
                if let Some(cursor) = self.stack.last() {
                    let path = dir_of(&cursor.path).join(lossy(Some(&name)));
                    self.graph.declared_output = Some(normalize(&path));
                }
            }
            FteEvent::BuildFile { name, .. } => {
                let path = normalize(&self.graph.dir.join(lossy(Some(&name))));
                if let Ok((_, bytes)) = self.files.open_whole(self.loader, &path) {
                    self.graph.build_files.insert(path, bytes);
                }
            }
            FteEvent::Listed { name, line } => {
                self.bring_in(&lossy(Some(&name)), line, Via::Listed)
            }
            FteEvent::Error {
                code,
                message,
                line,
            } => {
                if let Some(file) = self.stack.last().map(|cursor| cursor.path.clone()) {
                    self.report(code, message.to_owned(), &file, line);
                }
            }
            FteEvent::Pragma { name, text, .. } => self.pragma(&lossy(Some(&name)), &text),
            FteEvent::UnclosedList { line } => {
                if let Some(cursor) = self.stack.last() {
                    let file = cursor.path.clone();
                    let message = "#includelist without #endlist".to_owned();
                    self.report(Code::E0406, message, &file, line);
                }
            }
        }
    }

    fn directive(&mut self, name: &str, operand: &[u8], line: u32) {
        let Some(cursor) = self.stack.last_mut() else {
            return;
        };
        let parent = cursor.taking();
        let directive = Directive::from_word(name);
        match directive {
            Some(Directive::Ifdef | Directive::Ifndef) => {
                let defined = first_name(operand).is_some_and(|n| self.state.is_defined(&n));
                cursor
                    .conds
                    .open(defined == (directive == Some(Directive::Ifdef)), ());
            }
            Some(Directive::If) => {
                let value = parent
                    && cond::eval(
                        &lossy(Some(operand)),
                        &|n| self.state.value(n).map(str::to_owned),
                        self.dialect,
                    );
                cursor.conds.open(value, ());
            }
            Some(Directive::Elif | Directive::Elifdef | Directive::Elifndef) => {
                let state = &self.state;
                let dialect = self.dialect;
                cursor.conds.elif(|| match directive {
                    Some(Directive::Elif) => cond::eval(
                        &lossy(Some(operand)),
                        &|n| state.value(n).map(str::to_owned),
                        dialect,
                    ),
                    _ => {
                        let defined = first_name(operand).is_some_and(|n| state.is_defined(&n));
                        defined == (directive == Some(Directive::Elifdef))
                    }
                });
            }
            Some(Directive::Else) => cursor.conds.otherwise(),
            Some(Directive::Endif) => {
                cursor.conds.close();
            }
            _ if !parent => {}
            Some(Directive::Define) => {
                if let Some(macro_name) = first_name(operand) {
                    let body = operand
                        .trim_ascii_start()
                        .get(macro_name.len()..)
                        .unwrap_or_default();
                    self.state
                        .define(macro_name, lossy(Some(body.trim_ascii())));
                }
            }
            Some(Directive::Undef) => {
                if let Some(macro_name) = first_name(operand) {
                    self.state.undefine(&macro_name);
                }
            }
            Some(Directive::Include) => {
                if let Some(path) = quoted(operand) {
                    cursor.pending.push_back((path, line, Via::Include));
                }
            }
            Some(Directive::IncludeList) => cursor.include_list = Some(line),
            Some(Directive::EndList) => cursor.include_list = None,
            Some(Directive::Output) => {
                if let Some(path) = quoted(operand) {
                    self.graph.declared_output = Some(normalize(&dir_of(&cursor.path).join(path)));
                }
            }
            Some(Directive::Pragma) => {
                let operand = operand.trim_ascii_start();
                let len = operand
                    .iter()
                    .take_while(|b| !matches!(b, b' ' | b'\t' | b'('))
                    .count();
                let name = lossy(operand.get(..len));
                self.pragma(&name, operand.get(len..).unwrap_or_default());
            }
            // The rest choose no file and no side of a block.
            Some(
                Directive::Append
                | Directive::Eof
                | Directive::Error
                | Directive::Warning
                | Directive::Message
                | Directive::Copyright
                | Directive::Package
                | Directive::Pack
                | Directive::ForceCrc
                | Directive::Merge
                | Directive::DataFile,
            )
            | None => {}
        }
    }

    /// The pragmas of PRJ-5.6 to PRJ-5.9: the pragma `name`, with the text `args` after it.
    fn pragma(&mut self, name: &str, args: &[u8]) {
        let Some(cursor) = self.stack.last() else {
            return;
        };
        let (args, _, _) = com_parse_words(args, b"", false, None);
        // FTEF-14.70: FTEQCC joins an include directory to the file being compiled and marks
        // that file with `#pragma once`; GMQCC's reading uses the file holding it (PRJ-5.12).
        let (marked, marked_name) = if self.dialect == Dialect::Fteqcc {
            (&cursor.unit, cursor.unit_name.as_ref())
        } else {
            (&cursor.path, cursor.name.as_ref())
        };
        let here = dir_of(marked);
        match Pragma::from_word(name.as_bytes()) {
            Some(Pragma::ProgsDat) => {
                if let Some(path) = args.first() {
                    self.graph.declared_output = Some(normalize(&here.join(path)));
                }
            }
            Some(Pragma::SourceFile) => {
                for name in args {
                    let path = normalize(&self.root_dir.join(name));
                    if !self.graph.sourcefiles.contains(&path) {
                        self.graph.sourcefiles.push(path);
                    }
                }
            }
            Some(Pragma::IncludeDir) => {
                if let Some(dir) = args.first() {
                    // FTEF-14.70: the token with a `/`, joined to the file being compiled.
                    let (name, path) = match marked_name {
                        Some(base) => {
                            let name = text(&pragma_include_dir(dir.as_bytes(), base.as_bytes()));
                            let path = self.open_path(&name);
                            (Some(name), path)
                        }
                        None => (None, normalize(&here.join(dir))),
                    };
                    self.include_dirs.push(IncludeDir { name, path });
                }
            }
            Some(Pragma::Once) => {
                self.once.insert(Marked::of(marked_name, marked));
            }
            // FTEF-12.18: `autoprototype = *msg?!!atoi(msg):true;`. FTEQCC reads a list-form
            // `progs.src` with its preprocessor, so the pragma there holds for the module.
            Some(Pragma::Autoproto) if matches!(cursor.base, Base::Progs { .. }) => {
                let on = args
                    .first()
                    .is_none_or(|n| cond::fte_atoi(n.as_bytes()) != 0);
                self.graph.autoproto = Some(on);
            }
            // The rest name no file (PRJ-5.6 to PRJ-5.9), as does `autoproto` in a source file
            // or a `progs.src` that is not a list.
            Some(
                Pragma::Autoproto
                | Pragma::DontCompileThisFile
                | Pragma::Copyright
                | Pragma::Compress
                | Pragma::ForceCrc
                | Pragma::Framerate
                | Pragma::File
                | Pragma::Line
                | Pragma::Noref
                | Pragma::Nosave
                | Pragma::DefaultStatic
                | Pragma::Wrasm
                | Pragma::Optimise
                | Pragma::Optimize
                | Pragma::Target
                | Pragma::ProgsSrc
                | Pragma::Opcode
                | Pragma::Keyword
                | Pragma::Flag
                | Pragma::Warning,
            )
            | None => {}
        }
    }

    /// The components of `path` that the name `name` spells, as the directories holding them
    /// spell them, joined with `/`, when one differs from the name's (PRJ-7.2). The
    /// directory the name was resolved against is not compared.
    fn stored_spelling(&mut self, name: &Path, path: &Path) -> Option<String> {
        let spelt = normalize(name)
            .components()
            .filter(|c| matches!(c, Component::Normal(_)))
            .count();
        let components: Vec<Component<'_>> = path.components().collect();
        let first = components.len().saturating_sub(spelt);
        let mut prefix: PathBuf = components.iter().take(first).collect();
        let mut differs = false;
        let mut stored = Vec::new();
        for component in components.iter().skip(first) {
            prefix.push(component);
            let name = component.as_os_str();
            let on_disk = self
                .loader
                .stored_name(&prefix)
                .unwrap_or_else(|| name.to_os_string());
            differs |= on_disk != name;
            stored.push(on_disk.to_string_lossy().into_owned());
        }
        differs.then(|| stored.join("/"))
    }

    /// Finds `word` (PRJ-5.2) and starts reading it. Under FTEQCC an `#include` or an
    /// `#includelist` entry is found beside the file being compiled, not the file it is in
    /// (PRJ-5.11, FTEF-14.40); under GMQCC an `#include` is found beside the file it is in and
    /// then beside the file being compiled (PRJ-5.12). Each candidate is named as PRJ-6.7 says,
    /// and under FTEQCC is the file of its name (PRJ-6.8).
    fn bring_in(&mut self, word: &str, line: u32, via: Via) {
        let Some(cursor) = self.stack.last() else {
            return;
        };
        let from = cursor.path.clone();
        let here = (cursor.name.as_ref(), from.as_path());
        let unit = (cursor.unit_name.as_ref(), cursor.unit.as_path());
        let beside: Vec<(Option<&String>, &Path)> = match (self.dialect, via) {
            (Dialect::Gmqcc, Via::Include) => vec![here, unit],
            (Dialect::Fteqcc, Via::Include | Via::IncludeList) => vec![unit],
            (Dialect::Vanilla, _)
            | (Dialect::Fteqcc, Via::Root | Via::Listed)
            | (Dialect::Gmqcc, Via::Root | Via::Listed | Via::IncludeList) => vec![here],
        };
        let parent = cursor.entry;
        let relative = Path::new(word);
        let mut candidates: Vec<(Option<String>, PathBuf)> = Vec::new();
        let mut add = |(name, path): (Option<String>, PathBuf)| {
            if !candidates.iter().any(|(_, known)| *known == path) {
                candidates.push((name, path));
            }
        };
        for (base_name, base) in beside {
            add(self.beside(word, base_name, base));
        }
        // `QCC_FindBestInclude` tries every include directory; an absolute word is the same file
        // in each, which is tried once.
        for dir in &self.include_dirs {
            add(self.in_dir(word, dir));
        }
        let mut first_error: Option<io::Error> = None;
        let mut found = None;
        for (name, candidate) in &candidates {
            match self.files.open(self.loader, candidate) {
                Ok((path, bytes)) => {
                    found = Some((name.clone(), path, bytes));
                    break;
                }
                Err(err) => {
                    first_error.get_or_insert(err);
                }
            }
        }
        let Some((name, path, bytes)) = found else {
            let shown = candidates.first().map_or_default(|(_, path)| path.clone());
            let reason = first_error.map_or_else(String::new, |e| e.to_string());
            self.graph.unread.insert(shown.clone(), reason.clone());
            let (code, message) = if via == Via::Include {
                (
                    Code::E0111,
                    format!("cannot include {}: {reason}", shown.display()),
                )
            } else {
                (
                    Code::E0402,
                    format!("Error opening {}: {reason}", shown.display()),
                )
            };
            self.report(code, message, &from, line);
            return;
        };
        // PRJ-7.4: under DOS's rules the name opens the stored one on every host.
        if self.files == FileRules::Host
            && let Some(stored) = self.stored_spelling(relative, &path)
        {
            let message = format!("{word} differs in case from the file it opens, {stored}");
            self.report(Code::W0402, message, &from, line);
        }
        if self.once.contains(&Marked::of(name.as_ref(), &path)) {
            return;
        }
        if self.stack.len() >= PRJ_MAX_DEPTH {
            let message = format!("files nested too deeply to read {}", path.display());
            self.report(Code::E0408, message, &from, line);
            return;
        }
        if self.graph.files.len() >= PRJ_MAX_FILES {
            let message = "too many files in the project graph".to_owned();
            self.report(Code::E0407, message, &from, line);
            self.stack.clear();
            return;
        }
        let entry = self.graph.files.len();
        self.graph.files.push(GraphFile {
            path: path.clone(),
            name: name.clone(),
            via,
            parent: parent.map(GraphIndex::new),
        });
        let mut cursor = if self.dialect.has_fteqcc_extensions() {
            let start = if via == Via::Include {
                FileStart::Included
            } else {
                FileStart::Compiled
            };
            Cursor::fteqcc(path, name, bytes, Some(entry), start)
        } else {
            Cursor::vanilla(path, name, bytes, Some(entry))
        };
        // `QCC_Include(fullname, newunit)`: only a file read as a new unit is compiled.
        if via == Via::Include
            && let Some(including) = self.stack.last()
        {
            cursor.unit.clone_from(&including.unit);
            cursor.unit_name.clone_from(&including.unit_name);
        }
        self.stack.push(cursor);
    }
}

/// The text of a module's source that its form is told from and a list is read from: under
/// the FTEQCC and GMQCC dialects the text FTEQCC's `QCC_LoadFile` gives (PRJ-4.6, FTEF-14.64)
/// past a `#!` first line (PRJ-4.10), under the vanilla dialect its bytes past a UTF-8 byte order
/// mark (PRJ-5.1) up to the NUL byte id's `COM_Parse` ends it at (PRJ-4.11).
fn progs_text(bytes: &[u8], dialect: Dialect) -> Vec<u8> {
    if dialect.has_fteqcc_extensions() {
        qcc_load_as(bytes.to_vec(), FileStart::Source).0
    } else {
        let text = bytes.strip_prefix(UTF8_BOM).unwrap_or(bytes);
        text.get(..com_parse_end(text)).unwrap_or(text).to_vec()
    }
}

/// Where id's `COM_Parse` ends the text of a list, read token by token as it reads them, with no
/// `/* */` comments: at the first NUL byte it meets between tokens or that ends a word or a `//`
/// comment, as at the NUL `LoadFile` writes after the file's bytes (QC-23.7). A quoted token runs
/// on past a NUL in it, and across lines, to its closing quote (QC-23.9). The end of `text` when
/// it has no such NUL.
fn com_parse_end(text: &[u8]) -> usize {
    let until = |from: usize, stop: fn(u8) -> bool| {
        let rest = text.get(from..).unwrap_or_default();
        rest.iter()
            .position(|&b| stop(b))
            .map_or(text.len(), |len| from.saturating_add(len))
    };
    let mut i = 0_usize;
    while let Some(&byte) = text.get(i) {
        let next = i.saturating_add(1);
        i = match (byte, text.get(next)) {
            (0, _) => return i,
            (b'/', Some(&b'/')) => until(next, |b| b == 0 || b == b'\n'),
            (b'"', _) => until(next, |b| b == b'"').saturating_add(1),
            _ if is_whitespace(byte) || single_token(byte) => next,
            _ => until(next, |b| is_whitespace(b) || single_token(b)),
        };
    }
    text.len()
}

/// The form of a `progs.src` whose text is `text`: [`Form::Source`] when its first token, split
/// as `COM_Parse` splits (QC-23.2) with `/* */` comments skipped, starts with `#` (PRJ-4.1),
/// under the FTEQCC and GMQCC dialects the first word `QCC_COM_Parse` reads (PRJ-4.9), and
/// [`Form::List`] otherwise; `None` when there is no token.
fn source_form(text: &[u8], dialect: Dialect) -> Option<Form> {
    let form = |source: bool| if source { Form::Source } else { Form::List };
    if dialect.has_fteqcc_extensions() {
        return com_parse(text, 0).map(|(word, _)| form(word.first() == Some(&b'#')));
    }
    let mut in_comment = false;
    let mut quote = None;
    for line in text.split(|b| *b == b'\n') {
        let (words, still, open) = com_parse_words(line, b"\n", in_comment, quote);
        in_comment = still;
        quote = open;
        if let Some(first) = words.first() {
            return Some(form(first.starts_with('#')));
        }
    }
    None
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
    let fteqcc = dialect == Dialect::Fteqcc;
    let root_name = fteqcc.then(|| {
        src.file_name()
            .unwrap_or(src.as_os_str())
            .to_string_lossy()
            .into_owned()
    });
    let root_dir = dir_of(&src);
    let include_dirs = include_dirs
        .iter()
        .map(|dir| {
            if fteqcc {
                let name = text(&include_dir_name(dir.as_os_str().as_encoded_bytes()));
                IncludeDir {
                    name: Some(name),
                    path: normalize(&root_dir.join(dir)),
                }
            } else {
                IncludeDir {
                    name: None,
                    path: normalize(dir),
                }
            }
        })
        .collect();
    let mut builder = Builder {
        loader,
        root_dir: root_dir.clone(),
        state: {
            let defines = defines.iter().map(|d| (d.name.clone(), d.value.clone()));
            if dialect == Dialect::Fteqcc {
                ModuleState::fteqcc(defines)
            } else {
                ModuleState::new(defines)
            }
            .with_fixed(rules.fixed)
        },
        include_dirs,
        once: HashSet::new(),
        stack: Vec::new(),
        graph: FileGraph {
            dir: root_dir,
            ..FileGraph::default()
        },
        dialect,
        files: rules.files,
    };
    let (src, text) = match rules.files.open(builder.loader, &src) {
        Ok((src, text)) => {
            // FTEF-21.40: `QCC_LoadFile (qccmprogsdat, ...)` keeps the source for the zip.
            builder.graph.source = root_name.clone().map(|name| BuildFile {
                name: name.into_bytes(),
                bytes: qcc_cached_text(text.clone()),
            });
            (src, text)
        }
        Err(err) => match rules.missing.instead(builder.loader, &builder.root_dir) {
            Ok(text) => (src, text),
            Err(why) => {
                let message =
                    why.unwrap_or_else(|| format!("Error opening {}: {err}", src.display()));
                builder.report(Code::E0402, message, &src, 0);
                return builder.graph;
            }
        },
    };
    let listed = progs_text(&text, dialect);
    let fte_reader = dialect.has_fteqcc_extensions();
    match source_form(&listed, dialect) {
        Some(Form::Source) => {
            builder.graph.form = Some(Form::Source);
            builder.graph.files.push(GraphFile {
                path: src.clone(),
                name: root_name.clone(),
                via: Via::Root,
                parent: None,
            });
            let cursor = if fte_reader {
                Cursor::fteqcc(src, root_name, text, Some(0), FileStart::Source)
            } else {
                Cursor::vanilla(src, root_name, text, Some(0))
            };
            builder.stack.push(cursor);
        }
        // PRJ-4.9: FTEQCC reads a list with no word, an empty output name and no file, as it
        // reads any other list.
        Some(Form::List) | None if fte_reader => {
            builder.graph.form = Some(Form::List);
            builder
                .stack
                .push(Cursor::fteqcc_list(src, root_name, text));
        }
        Some(Form::List) => {
            builder.graph.form = Some(Form::List);
            builder.stack.push(Cursor::list(src, root_name, listed));
        }
        None => {
            builder.graph.form = Some(Form::List);
            let message = "No destination filename.  qcc -help for info.".to_owned();
            builder.report(Code::E0401, message, &src, 0);
            return builder.graph;
        }
    }
    builder.run();
    builder.graph
}

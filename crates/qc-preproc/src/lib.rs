// SPDX-License-Identifier: GPL-3.0-or-later

//! The QuakeC preprocessor.
//!
//! Turns the source files of one `progs.src` into the token streams the parser reads: it runs
//! the directives of QC-9 (`#include`, `#define`, `#undef`, `#ifdef`, `#ifndef`, `#else`,
//! `#endif`), expands macros, and resolves frame macro references against each source file's
//! `$frame` list (QC-8). Every token produced by expansion records the macro use it came from
//! and where its text is in the definition (QC-9.7), so a diagnostic can point at either.
//!
//! id's `qcc` has no preprocessor, so for vanilla code (where no line starts with `#` and a
//! name, QC-9.1) the only change is frame macro resolution. The directive set is this
//! project's own definition; FTEQCC's pragmas come with the dialect profiles. In an FTEQCC
//! dialect the preprocessor reads FTEQCC's directives as FTEQCC's `QCC_PR_Precompiler` does,
//! as bytes, wherever FTEQCC meets one (`docs/spec/dialect-fteqcc.md`, FTEF-14.33 to FTEF-14.96,
//! `fte_directive`), and its macros as text (FTEF-14.13 to FTEF-14.74, `fte_macro`).

mod build_env;
mod build_file;
mod compiler_flags;
pub mod cond;
mod forced_crc;
mod frame_rate;
mod fte_cmdline;
mod fte_comment;
mod fte_directive;
mod fte_keywords;
mod fte_line;
mod fte_macro;
mod fte_options;
mod fte_pragma;
mod fte_print;
pub(crate) mod fte_tables;
mod fte_warning;
mod gmqcc_config;
mod gmqcc_options;
mod source;

#[cfg(test)]
mod tests;

pub use build_env::{BuildEnv, BuildTime, CRandom, GitConstant, GitSource};
pub use build_file::{BuildFile, FileKind, MergeRefusal};
pub use compiler_flags::{CompilerFlags, FlagEdit, PragmaDefault, Priorities};
pub use forced_crc::ForcedCrc;
pub use frame_rate::FrameRate;
pub use fte_cmdline::{CommandLineMessage, FTEQCC_HELP, HELP_OPTIONS};
pub use fte_comment::qcc_lex_comment;
pub use fte_directive::{
    FileStart, FteEvent, FteFileReader, ModuleState, com_parse, include_dir_name, join_paths,
    pragma_include_dir, qcc_cached_text, qcc_load_as, qcc_load_in_place, skip_script_line,
};
pub use fte_keywords::{Enabled, Keyword, KeywordEdit, Keywords};
pub use fte_line::{fte_directive_end, relex_from};
pub use fte_options::{CommandLine, Limits};
pub use fte_pragma::FlagSettings;
pub use fte_print::{MessageStyle, Verbosity};
pub use fte_tables::{FteFlag, is_opcode_name};
pub use fte_warning::{FteWarning, WarningAction, WarningSettings};
pub use gmqcc_config::{GMQCC_CONFIG_FILES, GmqccConfig, GmqccConfigMessage};
pub use gmqcc_options::{DeadCodeFolding, GmqccCodegen, GmqccReport, LogicJumps};
pub use source::TextOrigin;
pub use source::{
    FileId, FileRules, FileSpan, FsLoader, Loader, MemoryLoader, SourceFile, SourceMap,
    stored_among,
};

use qc_progs::{OpcodeTarget, TargetFormat};

use fte_directive::{Bytes, FteState, Position, Resume, TextStart, first_nul};
use fte_macro::{ChunkReader, Text, ends_word};
use std::borrow::Cow;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::io;
use std::ops::Range;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use qc_lexer::{
    Code, Dialect, Directive, FrameCommand, LexFlag, LexFlags, Punct, Span, Token, TokenKind,
    lex_flagged,
};

/// Most frames one source file may define.
///
/// `LIMIT_QCC_MAX_FRAMES` in `docs/spec/limits.md`, from `MAX_FRAMES` in `qcc/pr_lex.c`. More
/// is an error (QC-27.5).
pub const LIMIT_QCC_MAX_FRAMES: usize = 256;

/// Most frame macros an FTEQCC program may define, over all its files.
///
/// `MAX_FRAMES` in FTEQCC's `qcc_pr_lex.c`, `#define MAX_FRAMES 8192`: defining the last
/// one is "Too many frame macros defined" (FTEF-18.17).
pub(crate) const FTE_MAX_FRAMES: usize = 8192;

/// One macro expansion: which macro, where it was used, and the use it sits inside.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Expansion {
    /// The macro's name.
    pub name: String,
    /// The use: the macro's name, through the closing `)` for a function-like macro.
    pub use_span: FileSpan,
    /// The macro's name in its `#define`.
    pub definition: FileSpan,
    /// The expansion the use itself came from, when the use was produced by another macro.
    pub parent: Option<ExpansionId>,
}

/// Index of an `Expansion` in `Preprocessor::expansions`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ExpansionId(usize);

impl ExpansionId {
    /// The id of the expansion at `index` in `Preprocessor::expansions`.
    pub(crate) const fn new(index: usize) -> Self {
        Self(index)
    }

    /// Its index in the preprocessor's table of expansions.
    #[must_use]
    pub(crate) const fn index(self) -> usize {
        self.0
    }
}

/// A token after preprocessing.
#[derive(Clone, Debug, PartialEq)]
pub struct PpToken {
    /// What it is. A resolved frame macro reference is a [`TokenKind::Float`]; one that
    /// could not be resolved stays a [`TokenKind::FrameRef`], and its error is reported.
    pub kind: TokenKind,
    /// Where its text is: in the source for an ordinary token or a macro argument, in the
    /// `#define` for a token of a macro body (QC-9.7).
    pub span: FileSpan,
    /// The expansion that produced it, if any.
    pub expansion: Option<ExpansionId>,
    /// Its text when that is not the bytes at [`PpToken::span`]: a token `##` pasted, a string
    /// `#` made, or a built-in constant's value (FTEF-14.14, FTEF-14.31, FTEF-14.82).
    pub spelling: Option<String>,
    /// In an expansion, the span of the token of the same expansion that the expansion's text
    /// has right before this one with nothing between them, if any (QC-9.16). Always `None`
    /// for a token of no expansion, whose place in the source says what it touches
    /// ([`PpToken::touches`]).
    pub follows: Option<FileSpan>,
}

impl PpToken {
    /// Whether this token comes right after `last`, with nothing between them, in the text the
    /// compiler reads (QC-9.16): two tokens of no expansion that touch in the source, or two
    /// of one expansion, this one [`PpToken::follows`] `last`. A token of an expansion never
    /// touches one of another expansion or of none, nor one that came to stand before it
    /// because the tokens between them expanded to nothing.
    #[must_use]
    pub fn touches(&self, last: &Self) -> bool {
        match self.expansion {
            None => {
                last.expansion.is_none()
                    && last.span.file == self.span.file
                    && last.span.span.end == self.span.span.start
            }
            Some(_) => last.expansion == self.expansion && self.follows == Some(last.span),
        }
    }
}

/// A preprocessor or lexical error or warning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// Its code (QCD-1.1).
    pub code: Code,
    /// The message, with the names filled in.
    pub message: String,
    /// The primary span (QCD-1.3).
    pub span: FileSpan,
}

/// The tokens of one source file, its includes expanded, and the diagnostics found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileOutput {
    /// The tokens the parser reads, in order.
    pub tokens: Vec<PpToken>,
    /// Lexical and preprocessor diagnostics.
    pub diagnostics: Vec<Diagnostic>,
    /// In an FTEQCC dialect, each `#pragma autoproto [N]` in the file: the index of the first
    /// token after it, whether it asks for autoprototyping, and the directive's span
    /// (FTEF-12.18).
    pub autoproto: Vec<(usize, bool, FileSpan)>,
    /// In an FTEQCC dialect, FTEQCC's warning settings where the file starts, at token 0, and
    /// after each `#pragma warning` that changes them: the index of the first token after it and
    /// the settings from there on (FTEF-14.63), for the warnings the parser and the semantic
    /// model report.
    pub warnings: Vec<(usize, WarningSettings)>,
    /// In an FTEQCC dialect, the compiler flags the lexer, the parser and the semantic model read
    /// where the file starts, at token 0, and each change a `#pragma flag`, `noref`, `nosave` or
    /// `defaultstatic` makes to them: the index of the first token after it and the change, which
    /// sets only what the pragma names (FTEF-12.6, FTEF-12.12, FTEF-21.1, FTEF-21.14), for a
    /// parser that lexes the tokens' text again.
    pub flags: Vec<(usize, FlagEdit)>,
    /// In an FTEQCC dialect, the keywords the parser reads where the file starts, at token 0, and
    /// each change a `#pragma keyword`, `#pragma flag` or `#pragma TARGET` makes to them: the
    /// index of the first token after it and the change, which sets only what the pragma names
    /// (FTEF-20.17).
    pub keywords: Vec<(usize, KeywordEdit)>,
    /// In an FTEQCC dialect, the output target and the opcodes it has where the file starts, at
    /// token 0, and after each `#pragma TARGET` and `#pragma opcode`: the index of the first token
    /// after it and the target from there on (FTEF-25), which the check stage reads.
    pub targets: Vec<(usize, OpcodeTarget)>,
    /// In an FTEQCC dialect, `qcc_framerate` where the file starts, at token 0, and after each
    /// `#pragma framerate`: the index of the first token after it and the rate from there on
    /// (FTEF-14.88), which the check stage reads.
    pub frame_rates: Vec<(usize, FrameRate)>,
    /// In an FTEQCC dialect, where FTEQCC's messages say a token is: from the token at each
    /// index on, the file's name, `s_filen`, and how far `pr_source_line` is from the token's
    /// line, which `#pragma file` and `#pragma line` change (FTEF-14.32, FTEF-14.43).
    pub places: Vec<(usize, Vec<u8>, i64)>,
    /// In an FTEQCC dialect, each `#merge` the file runs: the index of the first token after it,
    /// the progs it read and the directive's span (FTEF-14.93).
    pub merges: Vec<(usize, BuildFile, FileSpan)>,
    /// In an FTEQCC dialect, the files the file adds to the zip after the progs, in the order
    /// it adds them: each `#datafile`'s (FTEF-14.94) and each file an `#include` reads
    /// (FTEF-21.40).
    pub embedded: Vec<(FileKind, BuildFile)>,
    /// In an FTEQCC dialect, what FTEQCC prints as it reads the file, each with the index of the
    /// first token after it: each `#message`, and each use of a macro with parameters under
    /// `debugmacros` (FTEF-21.44, FTEF-21.45).
    pub printed: Vec<(usize, Vec<u8>)>,
    /// In an FTEQCC dialect, each `#forcecrc` and `#pragma forcecrc` the file runs: the index of
    /// the first token after it and the CRC it forces (FTEF-12.5).
    pub forced_crcs: Vec<(usize, ForcedCrc)>,
}

/// The macros defined, searched by name as FTEQCC's `compconstantstable` is (FTEF-14.73): by the
/// name as written, or under `-Fcaseinsens` in any case.
#[derive(Debug, Default)]
struct MacroTable {
    /// Each macro under its name, in lower case when the table is searched in any case, with the
    /// spelling it was defined with.
    entries: HashMap<String, (String, Rc<Macro>, u64)>,
    /// How many macros have been added, which numbers the next: FTEQCC's `Hash_Add` puts it at
    /// the head of its bucket (FTEF-21.41).
    added: u64,
    any_case: bool,
    /// The module's fixed names (PRJ-5.19), which no `#define` or `#undef` changes.
    fixed: HashSet<String>,
}

impl MacroTable {
    /// Searches the table in any case from now on, or not (`pHash_Get`). The built-in macros
    /// were added before the search was switched, to the buckets of the name as written, which
    /// the search in any case does not reach: none is found then (FTEF-14.73).
    fn set_any_case(&mut self, on: bool) {
        self.any_case = on;
        if on {
            self.entries.clear();
        }
    }

    /// Defines a built-in macro, which `QCC_PR_BeginCompilation` adds with the search of the name
    /// as written: not found once the table is searched in any case.
    fn insert_builtin(&mut self, name: &str, mac: Rc<Macro>) {
        if !self.any_case {
            self.insert(name.to_owned(), mac);
        }
    }

    fn key<'n>(&self, name: &'n str) -> Cow<'n, str> {
        if self.any_case && name.bytes().any(|b| b.is_ascii_uppercase()) {
            Cow::Owned(name.to_ascii_lowercase())
        } else {
            Cow::Borrowed(name)
        }
    }

    fn get(&self, name: &str) -> Option<&Rc<Macro>> {
        self.entries.get(&*self.key(name)).map(|(_, mac, _)| mac)
    }

    fn contains_key(&self, name: &str) -> bool {
        self.entries.contains_key(&*self.key(name))
    }

    /// Whether `name` is one of the module's fixed names (PRJ-5.19).
    fn is_fixed(&self, name: &str) -> bool {
        // As the table searches now, which `caseinsensitive` may change after the names are
        // fixed (FTEF-14.73).
        if self.any_case {
            self.fixed
                .iter()
                .any(|fixed| fixed.eq_ignore_ascii_case(name))
        } else {
            self.fixed.contains(name)
        }
    }

    /// Defines `name`, replacing the macro a name of any case in the search named, unless it
    /// is fixed (PRJ-5.19).
    fn insert(&mut self, name: String, mac: Rc<Macro>) {
        if !self.is_fixed(&name) {
            self.insert_module(name, mac);
        }
    }

    /// Defines the module's define `name` (PRJ-5.4), fixed or not.
    fn insert_module(&mut self, name: String, mac: Rc<Macro>) {
        let order = self.added;
        self.added = self.added.wrapping_add(1);
        self.entries
            .insert(self.key(&name).into_owned(), (name, mac, order));
    }

    /// `#undef`: whether the table has the macro, and whether `name` is its spelling, which removes it.
    /// `QCC_PR_UndefineName` finds it with `pHash_Get` but removes it with `Hash_Remove`, which
    /// compares the name exactly and hashes it as written; a macro written in another case is
    /// kept, and one with an upper case letter is looked for in a bucket it is not in
    /// (FTEF-14.73).
    /// A fixed name is kept, defined or not, with no warning (PRJ-5.19).
    fn remove(&mut self, name: &str) -> Undef {
        if self.is_fixed(name) {
            return Undef::Kept;
        }
        let key = self.key(name).into_owned();
        match self.entries.get(&key) {
            None => Undef::Absent,
            Some((spelling, _, _)) if spelling != name => Undef::Kept,
            Some(_) => {
                self.entries.remove(&key);
                Undef::Removed
            }
        }
    }

    fn clear(&mut self) {
        self.entries.clear();
    }

    /// The macros a file defined, each with the number it was added by.
    fn defined(&self) -> Vec<DefinedMacro> {
        self.entries
            .values()
            .filter(|(_, mac, _)| mac.file != FileId::new(u32::MAX))
            .map(|(name, mac, order)| DefinedMacro {
                name: name.clone(),
                at: FileSpan {
                    file: mac.file,
                    span: mac.name_span,
                },
                order: *order,
            })
            .collect()
    }
}

/// A macro a file defined, as `QCC_DumpPreProcTags` reads `compconstantstable` once every file
/// is read (FTEF-21.41): a built-in or command-line macro, which has no `fromfile`, is none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DefinedMacro {
    /// Its name as defined.
    pub name: String,
    /// Where its name is written.
    pub at: FileSpan,
    /// The number it was added to the table by, the last added the highest.
    pub order: u64,
}

/// What `#undef` did to the macro table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Undef {
    /// No macro has the name.
    Absent,
    /// A macro has it in another spelling, which `Hash_Remove` does not match, or the name is
    /// fixed (PRJ-5.19).
    Kept,
    /// The macro was removed.
    Removed,
}

#[derive(Debug)]
struct Macro {
    /// The parameters' names, as bytes, for FTEQCC compares them bytewise (FTEF-14.23).
    params: Option<Vec<Vec<u8>>>,
    /// Whether the parameter list ends in `...` (FTEF-14.5).
    variadic: Variadic,
    body: Body,
    file: FileId,
    name_span: Span,
    /// Under FTEQCC, `cnst->evil`: the body holds a directive (FTEF-14.46), so FTEQCC gives no
    /// "is not a macro parameter" warning for it (FTEF-14.78).
    evil: bool,
    /// The text a module's define gives, whose tokens are at no file's bytes, so each token is
    /// spelled from it (PRJ-5.4); `None` for a macro a file defines.
    spelled: Option<Rc<str>>,
}

/// Whether a macro's parameter list ends in `...`, taking the arguments after the named ones
/// (FTEF-14.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Variadic {
    No,
    Yes,
}

/// A macro's body as each dialect keeps it.
#[derive(Debug)]
enum Body {
    /// The vanilla dialect's: the body's tokens, each with the file it is in.
    Tokens(Vec<(FileId, Token)>),
    /// FTEQCC's: the text `QCC_PR_PreProcessor_Define` stored, an `#append`ed part included
    /// (FTEF-14.39, FTEF-14.24).
    Text(std::rc::Rc<Text>),
}

impl Macro {
    /// The body's tokens, under the vanilla dialect.
    fn tokens(&self) -> &[(FileId, Token)] {
        match &self.body {
            Body::Tokens(tokens) => tokens,
            Body::Text(_) => &[],
        }
    }

    /// The body's stored text, under FTEQCC.
    fn text(&self) -> Option<&std::rc::Rc<Text>> {
        match &self.body {
            Body::Text(text) => Some(text),
            Body::Tokens(_) => None,
        }
    }
}

/// The names a token may no longer expand to: the macros whose expansion produced it.
type Hide = Option<Rc<HideNode>>;

/// One macro name's counter of the live hide-set nodes that name it, one counter per name in
/// [`Run::live`], so the counter also stands for the name. A name no live node names is in no
/// token's hide set, so [`hidden`] answers without walking the set (QC-9.17).
type Live = Rc<Cell<usize>>;

struct HideNode {
    /// The macro this node hides, as its counter.
    live: Live,
    next: Hide,
}

impl Drop for HideNode {
    fn drop(&mut self) {
        self.live.set(self.live.get().saturating_sub(1));
        // QC-9.17: the nodes only this one holds are unlinked in a loop, not by the recursive
        // drop of `next`, which would take one stack frame per nested expansion.
        let mut next = self.next.take();
        while let Some(node) = next {
            next = Rc::try_unwrap(node)
                .ok()
                .and_then(|mut node| node.next.take());
        }
    }
}

fn hidden(live: &HashMap<String, Live>, hide: &Hide, name: &str) -> bool {
    let Some(mut node) = hide.as_deref() else {
        return false;
    };
    let Some(count) = live.get(name).filter(|count| count.get() != 0) else {
        return false;
    };
    loop {
        if Rc::ptr_eq(&node.live, count) {
            return true;
        }
        let Some(next) = node.next.as_deref() else {
            return false;
        };
        node = next;
    }
}

fn hide_with(hide: &Hide, live: &Live) -> Hide {
    live.set(live.get().saturating_add(1));
    Some(Rc::new(HideNode {
        live: Rc::clone(live),
        next: hide.clone(),
    }))
}

/// A token and its hide set. It has no `Debug`: a derived one would print the hide set by
/// recursion, one frame per nested expansion (QC-9.17).
#[derive(Clone)]
struct Item {
    tok: PpToken,
    hide: Hide,
    /// Where the token was read, for the text after it (FTEF-14.13, FTEF-14.22).
    place: Place,
}

/// Where a token was read: under FTEQCC, the text a macro's name in it reads on in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// A file's text, or under the vanilla dialect anywhere.
    File,
    /// An expansion's chunk, the token ending at this offset in its text.
    Chunk(usize),
    /// A built-in constant's text, a chunk of its own that holds nothing a macro's name in it
    /// could read on in (FTEF-14.17, FTEF-14.74).
    Builtin,
}

/// The tokens lexed from one text, a file's or an FTEQCC expansion's, and where reading
/// stands in them.
#[derive(Debug, Default)]
struct TokenStream {
    tokens: Vec<Token>,
    pos: usize,
    diagnostics: Vec<qc_lexer::Diagnostic>,
    /// Where reading last went on after text read otherwise than as these tokens, a directive's
    /// or a use's arguments ([`Self::resume_at`]); 0 before it has.
    read_on: usize,
    /// How the tokens from where reading stands were lexed ([`Lexing::key`]).
    key: LexKey,
}

/// How a text is lexed: in its dialect and, under FTEQCC, with the compiler flags in force and
/// the macros a string's `#NAME` reads under `macroinstrings` (FTEF-12.12).
#[derive(Clone, Copy)]
pub(crate) struct Lexing<'a> {
    dialect: Dialect,
    flags: LexFlags,
    macros: Option<&'a MacroTable>,
    /// How many times the macros have changed, which matters under `macroinstrings` only.
    edits: u64,
}

/// What decides how [`Lexing`] lexes a text, besides the text: two lexings of one key lex it
/// alike.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct LexKey {
    flags: LexFlags,
    edits: u64,
}

impl Lexing<'_> {
    /// The lexing of `dialect` with FTEQCC's default flags and no macro.
    pub(crate) fn plain(dialect: Dialect) -> Self {
        Self {
            dialect,
            flags: LexFlags::default(),
            macros: None,
            edits: 0,
        }
    }

    fn key(self) -> LexKey {
        LexKey {
            flags: self.flags,
            edits: if self.flags.has(LexFlag::MacroInStrings) {
                self.edits
            } else {
                0
            },
        }
    }

    /// The tokens and lexical errors of `text`.
    fn lex(self, text: &[u8]) -> qc_lexer::Lexed {
        let macros = self.macros;
        let lookup = move |name: &[u8]| {
            let mac = macros?.get(&String::from_utf8_lossy(name))?;
            Some(mac.text().map_or_default(|text| text.bytes().to_vec()))
        };
        lex_flagged(text, self.dialect, self.flags, &lookup)
    }
}

/// `lexed`, the lexing of a text from its byte `offset`, with its spans moved to the text's.
fn shifted(lexed: qc_lexer::Lexed, offset: usize) -> qc_lexer::Lexed {
    let shift = |span: Span| {
        Span::new(
            span.start.saturating_add(offset),
            span.end.saturating_add(offset),
        )
    };
    qc_lexer::Lexed {
        tokens: lexed
            .tokens
            .into_iter()
            .map(|mut token| {
                token.span = shift(token.span);
                token.kind = moved_frames(token.kind, shift);
                token
            })
            .collect(),
        diagnostics: lexed
            .diagnostics
            .into_iter()
            .map(|mut d| {
                d.span = shift(d.span);
                d
            })
            .collect(),
    }
}

/// The tokens and lexical errors of the bytes `range` of `text`, their spans from the range's
/// start, as reading on at that byte reads them (FTEF-14.22): it starts a line only where only
/// white space comes before it on its line, so in the middle of a line a `#` there starts no
/// directive and a `#warning` after it no raw text. In the middle of a line the bytes are lexed
/// after a `;`, a token of its own that changes nothing after it, which is then dropped.
fn lex_from(text: &[u8], range: Range<usize>, lexing: Lexing<'_>) -> qc_lexer::Lexed {
    let part = text.get(range.clone()).unwrap_or_default();
    let line_start = text
        .get(..range.start)
        .unwrap_or_default()
        .iter()
        .rev()
        .take_while(|&&b| b != b'\n')
        .all(|&b| lexing.dialect.is_whitespace(b));
    if line_start {
        return lexing.lex(part);
    }
    let mut after_token = Vec::with_capacity(part.len().saturating_add(1));
    after_token.push(b';');
    after_token.extend_from_slice(part);
    let lexed = lexing.lex(&after_token);
    let back = |span: Span| Span::new(span.start.saturating_sub(1), span.end.saturating_sub(1));
    qc_lexer::Lexed {
        tokens: lexed
            .tokens
            .into_iter()
            .skip(1)
            .map(|mut token| {
                token.span = back(token.span);
                token.kind = moved_frames(token.kind, back);
                token
            })
            .collect(),
        diagnostics: lexed
            .diagnostics
            .into_iter()
            .map(|mut d| {
                d.span = back(d.span);
                d
            })
            .collect(),
    }
}

/// `kind` with the spans of the frame names it holds, if any, moved by `place`: a token lexed
/// from part of a text stands where `place` says its bytes are (FTEF-14.22, QC-9.7).
fn moved_frames(kind: TokenKind, place: impl Fn(Span) -> Span) -> TokenKind {
    match kind {
        TokenKind::Frames(names) => TokenKind::Frames(
            names
                .into_iter()
                .map(|mut name| {
                    name.span = place(name.span);
                    name
                })
                .collect(),
        ),
        other => other,
    }
}

impl TokenStream {
    /// The tokens of `text` as `lexing` lexes it, read from the first.
    fn lex(text: &[u8], lexing: Lexing<'_>) -> Self {
        let lexed = lexing.lex(text);
        Self {
            tokens: lexed.tokens,
            pos: 0,
            diagnostics: lexed.diagnostics,
            read_on: 0,
            key: lexing.key(),
        }
    }

    /// Under FTEQCC, the text `text` from where reading stands lexed again when its tokens were
    /// lexed otherwise than `lexing` lexes it (FTEF-12.12): since a `#pragma flag` changed the
    /// flags the lexer reads, or under `macroinstrings` the macros changed. FTEQCC lexes each
    /// token as it reads it, with the flags and macros of that moment.
    fn refresh(&mut self, text: &[u8], lexing: Lexing<'_>) {
        let key = lexing.key();
        if key == self.key {
            return;
        }
        // A change of the macros alone matters only to a string with a `#` in it.
        let macros_only = key.flags == self.key.flags;
        self.key = key;
        let hashed = |t: &Token| match t.kind {
            TokenKind::String(_) => text.get(t.span.range()).is_some_and(|b| b.contains(&b'#')),
            _ => false,
        };
        if macros_only
            && !self
                .tokens
                .get(self.pos..)
                .unwrap_or_default()
                .iter()
                .any(hashed)
        {
            return;
        }
        let offset = self.read_offset().min(text.len());
        let rest = shifted(lex_from(text, offset..text.len(), lexing), offset);
        // The tokens not read yet are those from `pos`, which start at or after where reading
        // stands, so they are the ones lexed again.
        self.tokens.truncate(self.pos);
        self.tokens.extend(rest.tokens);
        self.diagnostics.retain(|d| d.span.start < offset);
        self.diagnostics.extend(rest.diagnostics);
    }

    /// Where reading stands: after the last token read, or where reading went on after a
    /// directive or a use's arguments when that is later.
    fn read_offset(&self) -> usize {
        let token_end = self
            .pos
            .checked_sub(1)
            .and_then(|before| self.tokens.get(before))
            .map_or(0, |token| token.span.end);
        token_end.max(self.read_on)
    }

    /// Where the code before the token at `hash`, the next to be read, is read from: the end of
    /// the token before it, or where reading went on after a directive or a use's arguments
    /// when that is later (FTEF-14.53).
    fn code_start(&self, hash: usize) -> usize {
        let token_end = self
            .pos
            .checked_sub(1)
            .and_then(|before| self.tokens.get(before))
            .map_or(0, |token| token.span.end);
        token_end.max(self.read_on).min(hash)
    }

    /// Reading goes on at the byte `offset` of `text`, the text these tokens were lexed from,
    /// where FTEQCC's reading goes on after a use's arguments or a `#define` (FTEF-14.22,
    /// FTEF-14.24): from the first token at or after it, and the text from `offset` lexed
    /// again unless only white space stands between the token before it and `offset`, so
    /// that no token or comment of the text as first lexed stands across it, and its tokens
    /// and lexical errors are those of the text from there. The text is lexed again only as far
    /// as a token of the first lexing that the new lexing reaches as that one did
    /// ([`Relexed`]), so a file of many such uses is not lexed again whole for each.
    /// Returns how many bytes were lexed again.
    fn resume_at(&mut self, text: &[u8], offset: usize, lexing: Lexing<'_>) -> usize {
        let lexed_from = core::mem::replace(&mut self.read_on, offset);
        let next = self.tokens.partition_point(|t| t.span.start < offset);
        // The tokens from `read` on are those not read yet, or read again from here.
        let read = self.pos.min(next);
        self.pos = next;
        let Some(relexed) = Relexed::from(&self.tokens, text, offset, lexed_from, lexing) else {
            return 0;
        };
        let Relexed {
            kept,
            resumed,
            tokens,
            diagnostics,
        } = relexed;
        // The new tokens go in the places before `kept` that hold tokens read or replaced, so
        // the tokens after them do not move; places left over between hold a token of no text
        // at `offset`, which keeps the tokens in order and is never read.
        match kept.checked_sub(tokens.len()).filter(|&at| at >= read) {
            Some(at) => {
                let unread = Token {
                    kind: TokenKind::Punct(Punct::Semicolon),
                    span: Span::new(offset, offset),
                    line_start: false,
                };
                let places = self.tokens.get_mut(next..at).unwrap_or_default();
                places.fill(unread);
                let places = self.tokens.get_mut(at..kept).unwrap_or_default();
                for (place, token) in places.iter_mut().zip(tokens) {
                    *place = token;
                }
                self.pos = at;
            }
            None => {
                self.tokens.splice(next..kept, tokens);
            }
        }
        merge_errors(&mut self.diagnostics, offset, resumed, diagnostics);
        resumed.min(text.len()).saturating_sub(offset)
    }
}

/// The tokens and lexical errors of a text from a byte where reading goes on, lexed again as
/// [`TokenStream::resume_at`] lexes them: in place of the tokens of the first lexing from the
/// one that ends after that byte up to the token `kept`, which starts at `resumed`.
struct Relexed {
    kept: usize,
    resumed: usize,
    tokens: Vec<Token>,
    diagnostics: Vec<qc_lexer::Diagnostic>,
}

impl Relexed {
    /// The text from `offset` of `text`, whose first lexing under `dialect` is `tokens`,
    /// lexed again (FTEF-14.22): `None` when only white space stands between the token before
    /// `offset` and `offset`, as then no token or comment of the first lexing stands across
    /// it. Otherwise only as far as a token of the first lexing that the new lexing reaches as
    /// that one did ([`Relexed::window`]), so a text of many such places is not lexed again
    /// whole for each. `lexed_from` is where reading last went on: the tokens after it were
    /// lexed from there, so a token of an earlier lexing that stands across it ends no gap.
    fn from(
        tokens: &[Token],
        text: &[u8],
        offset: usize,
        lexed_from: usize,
        lexing: Lexing<'_>,
    ) -> Option<Self> {
        let dialect = lexing.dialect;
        let next = tokens.partition_point(|t| t.span.start < offset);
        let before = next.checked_sub(1).and_then(|last| tokens.get(last));
        let gap_start = before.map_or(0, |t| {
            if t.span.start < lexed_from && lexed_from < t.span.end {
                lexed_from
            } else {
                t.span.end
            }
        });
        // FTEF-13.18: under FTEQCC a line ending in the gap was read by `QCC_PR_LexComment`,
        // which reading on reads otherwise, so the text after it is lexed again.
        let clean = gap_start <= offset
            && text.get(gap_start..offset).is_some_and(|gap| {
                gap.iter().all(|&b| dialect.is_whitespace(b))
                    && !(dialect.has_fteqcc_extensions()
                        && gap.iter().any(|&b| b == b'\n' || b == b'\r'))
            });
        if clean {
            return None;
        }
        let window = (next..tokens.len())
            .take(RESYNC_TRIES)
            .find_map(|kept| Some(kept).zip(Self::window(tokens, text, offset, kept, lexing)));
        let (kept, rest) =
            window.unwrap_or_else(|| (tokens.len(), lex_from(text, offset..text.len(), lexing)));
        let rest = shifted(rest, offset);
        Some(Self {
            kept,
            resumed: tokens.get(kept).map_or(usize::MAX, |t| t.span.start),
            tokens: rest.tokens,
            diagnostics: rest.diagnostics,
        })
    }

    /// The text from `offset` to the token `kept` of `tokens`, the first lexing, lexed again,
    /// when lexing the whole text from `offset` would reach that token as the first lexing did,
    /// so the tokens from it on stand: the new tokens end before it with only white space after
    /// them, none is a string (which may join the next, QC-13) or a `#` that may start a
    /// directive (whose `#warning` text is read raw, FTEF-14.38), nor is the kept token a
    /// string. A lexical error then needs no check of its own: one in a token ends with the
    /// token, and one outside any token (an unclosed comment, a stray byte) is no white space
    /// after the last token, so none runs on into the kept token.
    fn window(
        tokens: &[Token],
        text: &[u8],
        offset: usize,
        kept: usize,
        lexing: Lexing<'_>,
    ) -> Option<qc_lexer::Lexed> {
        let dialect = lexing.dialect;
        let resume = tokens
            .get(kept)
            .filter(|t| !matches!(t.kind, TokenKind::String(_)))?
            .span
            .start;
        let window = text.get(offset..resume)?;
        let lexed = lex_from(text, offset..resume, lexing);
        let last_end = lexed.tokens.last().map_or(0, |t| t.span.end);
        let lands = lexed.tokens.last().is_none_or(|last| {
            !matches!(last.kind, TokenKind::String(_)) && last.span.end < window.len()
        }) && window
            .get(last_end..)
            .is_some_and(|after| after.iter().all(|&b| dialect.is_whitespace(b)))
            && !lexed
                .tokens
                .iter()
                .any(|t| t.kind == TokenKind::Punct(Punct::Hash) && t.line_start);
        lands.then_some(lexed)
    }
}

/// The lexical errors after the text from `offset` was lexed again up to the byte `resumed`
/// ([`Relexed`]): the first lexing's errors before `offset` and from `resumed` on stand; those
/// between are `again`, the new lexing's.
fn merge_errors(
    errors: &mut Vec<qc_lexer::Diagnostic>,
    offset: usize,
    resumed: usize,
    again: Vec<qc_lexer::Diagnostic>,
) {
    let mut after = Vec::new();
    for d in std::mem::take(errors) {
        if d.span.start < offset {
            errors.push(d);
        } else if d.span.start >= resumed {
            after.push(d);
        }
    }
    errors.extend(again);
    errors.extend(after);
}

/// One file being read: listed in `progs.src` or included.
#[derive(Debug)]
struct Cursor {
    file: FileId,
    path: PathBuf,
    /// Under FTEQCC, the file's name as FTEQCC has it, `s_filen`, which `__FILE__` writes
    /// (FTEF-14.74): as its `progs.src` or `#include` wrote it, or as a `#pragma file` gave it.
    name: Vec<u8>,
    /// The file's name as it was read, which no `#pragma file` changes: what a GMQCC
    /// `#include` and `#pragma` in it are joined to (PRJ-5.12).
    read_as: Vec<u8>,
    stream: TokenStream,
    /// Under the vanilla dialect, the conditionals open (QC-9.6); FTEQCC skips a side at once.
    /// The vanilla conditional blocks open in the file, each with its directive (QC-9.6).
    conds: cond::CondStack<Span>,
    skipped: Vec<Span>,
    skip_start: Option<usize>,
    /// How the file starts, for a directive on its first line (FTEF-14.52).
    start: TextStart,
    /// Under FTEQCC, the line a `#pragma line` gave the file's line starting at this offset
    /// (FTEF-14.43).
    line_base: Option<(usize, i32)>,
    /// Under FTEQCC, the warning settings from each offset of the file on, the first at 0, so
    /// its lexical warnings are reported as the settings where FTEQCC read them say
    /// (FTEF-14.63).
    warnings: Vec<(usize, WarningSettings)>,
}

impl Cursor {
    fn taking(&self) -> bool {
        self.conds.taking()
    }
}

/// The frame macros of the file being preprocessed, as its dialect keeps them, chosen once.
#[derive(Debug)]
enum FrameMacros {
    /// `qcc`'s: the file's `$frame` names, each numbered by its place (QC-8.2), and whether
    /// "too many frames" was reported.
    Vanilla { names: Vec<String>, full: bool },
    /// FTEQCC's: the number the next frame name gets, `pr_macrovalue`, 0 at the start of each
    /// file (FTEF-18.17); the macros themselves are the module's
    /// ([`Preprocessor::carried_frames`], FTE-22.4).
    Fteqcc { next: i32 },
}

impl Default for FrameMacros {
    fn default() -> Self {
        Self::Vanilla {
            names: Vec::new(),
            full: false,
        }
    }
}

impl FrameMacros {
    /// The frame macros a file starts with in `dialect`.
    fn for_dialect(dialect: Dialect) -> Self {
        if dialect.has_fteqcc_extensions() {
            Self::Fteqcc { next: 0 }
        } else {
            Self::default()
        }
    }

    /// FTEQCC's `pr_macrovalue`; 0 under the vanilla dialect, which has none.
    const fn next(&self) -> i32 {
        match self {
            Self::Fteqcc { next } => *next,
            Self::Vanilla { .. } => 0,
        }
    }

    /// Sets FTEQCC's `pr_macrovalue`; nothing under the vanilla dialect.
    fn set_next(&mut self, value: i32) {
        if let Self::Fteqcc { next } = self {
            *next = value;
        }
    }
}

/// The state of preprocessing one source file of `progs.src`.
#[derive(Default)]
struct Run {
    /// The name of the source file of `progs.src` being preprocessed, as the caller gave it:
    /// FTEQCC's `compilingfile`, which an `#include`d file's name is joined to (FTEF-14.74).
    unit: Vec<u8>,
    cursors: Vec<Cursor>,
    pending: Vec<Item>,
    /// The file's frame macros, as its dialect keeps them.
    frames: FrameMacros,
    /// How the dialect keeps a macro from expanding inside itself, chosen once.
    guard: Guard,
    /// The macro expansions this file has made (FTEF-14.28, QC-9.18).
    expanded: Expanded,
    /// Under FTEQCC, how many directives are being run inside another reading (FTEF-14.96).
    nested_directives: usize,
    /// Under FTEQCC, how many directives have been run inside another reading, so that a
    /// macro use's scan knows whether its arguments ran any (FTEF-14.45).
    directives_run: usize,
    /// Under FTEQCC, its warning settings now, which every warning reported goes through
    /// (FTEF-14.63); `None` under the vanilla dialect.
    warnings: Option<WarningSettings>,
    /// The code and span of every diagnostic [`Run::report`] and [`Run::report_also`] have
    /// put in `out`, so that a rule broken at one place is reported there once (QCD-1.6,
    /// FTEF-14.79). `E0120`, given at most once a file (`Expanded::report`), is not in it.
    reported: HashSet<(Code, FileSpan)>,
    /// The code, as reported, and span of the diagnostic the last report gave, `None` when the
    /// last report gave nothing: a directive's further warning there may follow it (QCD-1.6).
    last_report: Option<(Code, FileSpan)>,
    out: FileOutput,
}

/// The work a file's macro expansions have done, against the bound of FTEF-14.28 and QC-9.18.
#[derive(Debug, Default)]
struct Expanded {
    expansions: usize,
    tokens: usize,
    /// `E0120` was reported, which happens once a file.
    reported: bool,
}

impl Expanded {
    fn over_bound(&self) -> bool {
        self.expansions >= FTE_MAX_EXPANSIONS || self.tokens >= FTE_MAX_EXPANDED_TOKENS
    }

    /// Reports `E0120` at the use `span` (QCD-8.13), the first time in the file.
    fn report(&mut self, span: FileSpan, diagnostics: &mut Vec<Diagnostic>) {
        if !std::mem::replace(&mut self.reported, true) {
            diagnostics.push(Diagnostic {
                code: Code::E0120,
                message: "macro expansion too large".to_owned(),
                span,
            });
        }
    }
}

/// How a dialect keeps a macro from expanding inside its own expansion, chosen once from the
/// dialect.
enum Guard {
    /// `qcc`'s: each token's hide set, and for each macro name how many live hide-set nodes
    /// name it (QC-9.17).
    HideSets(HashMap<String, Live>),
    /// FTEQCC's: the chunks open where reading stands, outermost first, the expansion being
    /// read and those it was used in, and how many of them each macro has, `c->inside`
    /// (FTEF-14.17).
    Chunks {
        open: Vec<ChunkReader>,
        inside: HashMap<String, usize>,
    },
}

impl Default for Guard {
    fn default() -> Self {
        Self::HideSets(HashMap::new())
    }
}

impl Guard {
    /// The guard of `dialect`.
    fn for_dialect(dialect: Dialect) -> Self {
        if dialect.has_fteqcc_extensions() {
            Self::Chunks {
                open: Vec::new(),
                inside: HashMap::new(),
            }
        } else {
            Self::default()
        }
    }
}

impl Run {
    /// The chunks open where reading stands, outermost first; none under `qcc`'s guard.
    pub(crate) fn chunks(&self) -> &[ChunkReader] {
        match &self.guard {
            Guard::Chunks { open, .. } => open,
            Guard::HideSets(_) => &[],
        }
    }

    /// The chunk being read, if one is open.
    pub(crate) fn chunk_mut(&mut self) -> Option<&mut ChunkReader> {
        match &mut self.guard {
            Guard::Chunks { open, .. } => open.last_mut(),
            Guard::HideSets(_) => None,
        }
    }

    /// Takes the chunk being read off the open ones.
    fn pop_chunk(&mut self) -> Option<ChunkReader> {
        match &mut self.guard {
            Guard::Chunks { open, .. } => open.pop(),
            Guard::HideSets(_) => None,
        }
    }

    /// The open chunks, set aside so that a chunk opened now is read alone (GMQ-21.6); the
    /// count of each macro's open chunks stays, so a macro is not expanded inside itself.
    pub(crate) fn set_aside_chunks(&mut self) -> Vec<ChunkReader> {
        match &mut self.guard {
            Guard::Chunks { open, .. } => std::mem::take(open),
            Guard::HideSets(_) => Vec::new(),
        }
    }

    /// Puts back the chunks [`Run::set_aside_chunks`] set aside, under any still open.
    pub(crate) fn restore_chunks(&mut self, mut outer: Vec<ChunkReader>) {
        if let Guard::Chunks { open, .. } = &mut self.guard {
            outer.append(open);
            *open = outer;
        }
    }

    /// The open chunk `k`, from the first opened.
    pub(crate) fn chunk_at_mut(&mut self, k: usize) -> Option<&mut ChunkReader> {
        match &mut self.guard {
            Guard::Chunks { open, .. } => open.get_mut(k),
            Guard::HideSets(_) => None,
        }
    }

    /// Puts `chunk` back as the one being read.
    fn push_chunk(&mut self, chunk: ChunkReader) {
        if let Guard::Chunks { open, .. } = &mut self.guard {
            open.push(chunk);
        }
    }

    /// Opens `chunk`, one more of its macro's (`cnst->inside++`).
    pub(crate) fn open_chunk(&mut self, chunk: ChunkReader) {
        if let Guard::Chunks { open, inside } = &mut self.guard {
            let count = inside.entry(chunk.name.clone()).or_default();
            *count = count.saturating_add(1);
            open.push(chunk);
        }
    }

    /// Counts a chunk of the macro `name` closed (`currentchunk->cnst->inside--`).
    pub(crate) fn closed_chunk(&mut self, name: &str) {
        if let Guard::Chunks { inside, .. } = &mut self.guard
            && let Some(count) = inside.get_mut(name)
        {
            *count = count.saturating_sub(1);
        }
    }

    /// How many chunks of the macro `name` are open.
    pub(crate) fn chunks_of(&self, name: &str) -> usize {
        match &self.guard {
            Guard::Chunks { inside, .. } => inside.get(name).copied().unwrap_or(0),
            Guard::HideSets(_) => 0,
        }
    }

    /// Reports a diagnostic, under FTEQCC as its warning settings now say (FTEF-14.63), unless
    /// one with its code at its span was reported before (QCD-1.6, FTEF-14.79).
    fn report(&mut self, code: Code, message: impl Into<String>, span: FileSpan) {
        let settings = self.warnings;
        self.report_under(settings.as_ref(), code, message, span);
    }

    /// Reports a directive's further warning at a span it has just warned at, as FTEQCC gives
    /// it: the second `W0115` of an `#append` that defines the macro anew (FTEF-14.58), and a
    /// pragma's warning for each further NAME (FTEF-12.11). It is given only right after the
    /// directive's first warning there was, its code as the warning settings make it, and not
    /// when it repeats a text of that run; otherwise it is reported as [`Run::report`] reports,
    /// so a directive in a body used again gives nothing more at the body's span (QCD-1.6,
    /// ADR-0022, FTEF-14.79).
    fn report_also(&mut self, code: Code, message: impl Into<String>, span: FileSpan) {
        let settings = self.warnings;
        let Some(reported) = settings.map_or(Some(code), |s| s.reported_code(code)) else {
            return;
        };
        if self.last_report != Some((reported, span)) {
            self.report(code, message, span);
            return;
        }
        let message = message.into();
        let repeat = self
            .out
            .diagnostics
            .iter()
            .rev()
            .take_while(|d| d.code == reported && d.span == span)
            .any(|d| d.message == message);
        if !repeat {
            self.out.diagnostics.push(Diagnostic {
                code: reported,
                message,
                span,
            });
        }
    }

    /// Reports the warnings `messages` of one directive, all at `span`: the first as
    /// [`Run::report`] does, the rest as [`Run::report_also`].
    fn report_each(&mut self, code: Code, messages: Vec<String>, span: FileSpan) {
        let mut first = true;
        for message in messages {
            if std::mem::replace(&mut first, false) {
                self.report(code, message, span);
            } else {
                self.report_also(code, message, span);
            }
        }
    }

    /// Reports a diagnostic as the warning settings `settings` say, if any (FTEF-14.63).
    fn report_under(
        &mut self,
        settings: Option<&WarningSettings>,
        code: Code,
        message: impl Into<String>,
        span: FileSpan,
    ) {
        let Some(code) = settings.map_or(Some(code), |s| s.reported_code(code)) else {
            self.last_report = None;
            return;
        };
        // QCD-1.6, FTEF-14.79: a diagnostic already given with this code at this span adds
        // nothing, as when a stored macro body holding an unknown `$name` is used twice.
        if !self.reported.insert((code, span)) {
            self.last_report = None;
            return;
        }
        self.last_report = Some((code, span));
        self.out.diagnostics.push(Diagnostic {
            code,
            message: message.into(),
            span,
        });
    }
}

/// The longest frame macro name FTEQCC keeps: its `pr_framemacro[].name` is `char name[64]`,
/// and `QCC_PR_MacroFrame` reports a name `if (strlen(name)+1 > sizeof(pr_framemacro[0].name))`
/// (FTEF-18.29).
const FTE_MAX_FRAME_NAME: usize = 63;

/// The most chunks of one macro FTEQCC has open at once, `if (c->inside >= 8)` in
/// `QCC_PR_CheckCompConst` (FTEF-14.17).
const FTE_MAX_OPEN_CHUNKS: usize = 8;

/// The tokens of the first lexing [`TokenStream::resume_at`] tries, one after another, to lex
/// again only as far as, before it lexes the rest of the text again (FTEF-14.22).
const RESYNC_TRIES: usize = 8;

/// The most macro expansions the preprocessor makes in one file, under either dialect
/// (FTEF-14.28, QC-9.18).
const FTE_MAX_EXPANSIONS: usize = 1 << 20;

/// The most tokens the preprocessor's macro expansions write in one file, under either dialect
/// (FTEF-14.28, QC-9.18).
const FTE_MAX_EXPANDED_TOKENS: usize = 1 << 22;

/// What FTEQCC's `s_filen` is while a frame macro is defined or used: one reading of a source
/// file, a new one for each compiled file and each `#include` of a file, or one macro
/// expansion, which `QCC_PR_IncludeChunkEx` gives a name of its own (FTEF-18.29).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FrameFile {
    file: FileId,
    expansion: Option<ExpansionId>,
}

impl FrameFile {
    const fn of(token: &PpToken) -> Self {
        Self {
            file: token.span.file,
            expansion: token.expansion,
        }
    }
}

/// A vanilla directive's line as [`Preprocessor::directive`] reads it once (QC-9.1): its file,
/// its tokens from the `#`, and the span from the `#` to its last token.
#[derive(Clone, Copy)]
struct DirectiveLine<'t> {
    file: FileId,
    tokens: &'t [Token],
    whole: Span,
}

/// What [`Preprocessor::collect_args`] read of a vanilla macro's arguments (QC-9.10): every token
/// but the closing `)`, the arguments, and the `)`, `None` when the text ends first.
struct CollectedArgs {
    collected: Vec<Item>,
    args: Vec<Vec<Item>>,
    close: Option<Item>,
}

/// What defines an FTEQCC frame macro (FTEF-18.29): a name of a `$frame` list, or the
/// `$modelname` that a later one ends, which `QCC_PR_MacroFrame` is called for with `force`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FrameSource {
    /// A `$frame` or `$framesave` name.
    FrameList,
    /// The name of the `$modelname` before.
    ModelName,
}

/// A frame macro FTEQCC keeps from file to file (FTE-22.4): its value and the reading of a
/// file that last defined it.
#[derive(Debug)]
struct CarriedFrame {
    value: i32,
    file: FrameFile,
    /// Where it stands in FTEQCC's `pr_framemacro` table, which is searched from the last.
    order: usize,
}

/// Where an FTEQCC frame macro is defined or used: the span to report at and the reading of a
/// file it is in.
type Here = (FileSpan, FrameFile);

/// The preprocessor for one `progs.src`: macros run on from one file to the next (QC-9.8).
#[derive(Debug)]
pub struct Preprocessor<L> {
    loader: L,
    dialect: Dialect,
    sources: SourceMap,
    macros: MacroTable,
    expansions: Vec<Expansion>,
    /// In an FTEQCC dialect, every frame macro defined so far (FTE-22.4).
    carried_frames: HashMap<String, CarriedFrame>,
    /// In an FTEQCC dialect, the name of the last `$modelname`, FTEQCC's
    /// `pr_framemodelname` (FTEF-18.16).
    model_name: String,
    /// Whether FTEQCC's frame macro table is full (FTEF-18.17), so the error is given once.
    frames_full: bool,
    /// In an FTEQCC dialect, what FTEQCC's directives keep from file to file.
    fte: FteState,
    /// The module's include directories, FTEQCC's `-I` options (FTEF-14.49), as FTEQCC keeps
    /// them, as bytes.
    command_line_dirs: Vec<Vec<u8>>,
    /// In an FTEQCC dialect, the command line's options that set the warnings and the compiler
    /// flags, read again each time the settings are reset (FTEF-14.72).
    command_line: CommandLine,
    /// The same directories as given, where the vanilla dialect looks for an `#include`
    /// (QC-9.20).
    include_dirs: Vec<PathBuf>,
    /// The directory the name an `#include` is joined to is opened in, FTEQCC's working
    /// directory (PRJ-6.8); empty by default, so a name is opened as it is.
    working_dir: PathBuf,
    /// How many times a macro has been defined or undefined, so a text lexed under
    /// `macroinstrings` is lexed again after it (FTEF-12.12).
    macro_edits: u64,
    /// The module's defines (PRJ-5.4), defined again at each restart.
    defines: Vec<(String, String)>,
    /// How the module's names open its files (PRJ-7).
    file_rules: FileRules,
    /// What the build reads of the machine: its time, `rand`, and `git` (FTEF-14.83 to
    /// FTEF-14.87); kept apart so a built-in constant drawn while a macro is read draws it.
    build: core::cell::RefCell<BuildEnv>,
}

/// The path with `.` removed and `..` folded into the component before it, so one file has
/// one name on the include stack.
#[must_use]
pub fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                let parent_is_name =
                    matches!(out.components().next_back(), Some(Component::Normal(_)));
                if parent_is_name {
                    out.pop();
                } else {
                    out.push(component);
                }
            }
            Component::Prefix(_) | Component::RootDir | Component::Normal(_) => {
                out.push(component);
            }
        }
    }
    out
}

impl<L: Loader> Preprocessor<L> {
    /// A preprocessor that reads files through `loader`, with no macros defined.
    pub fn new(loader: L) -> Self {
        Self {
            loader,
            dialect: Dialect::Vanilla,
            sources: SourceMap::default(),
            macros: MacroTable::default(),
            expansions: Vec::new(),
            carried_frames: HashMap::new(),
            model_name: String::new(),
            frames_full: false,
            fte: FteState::default(),
            command_line_dirs: Vec::new(),
            command_line: CommandLine::default(),
            include_dirs: Vec::new(),
            working_dir: PathBuf::new(),
            macro_edits: 0,
            defines: Vec::new(),
            file_rules: FileRules::Host,
            build: core::cell::RefCell::new(BuildEnv::of_machine()),
        }
    }

    /// Takes what the build reads of the machine from `build` instead of the machine
    /// (FTEF-14.83 to FTEF-14.87).
    #[must_use]
    pub fn with_build_env(self, build: BuildEnv) -> Self {
        Self {
            build: core::cell::RefCell::new(build),
            ..self
        }
    }

    /// The text of the built-in constant `name` at `line` of the file named `file`: those of the
    /// text being read, then those of the machine (FTEF-14.82 to FTEF-14.87).
    fn builtin_text(&self, name: &[u8], line: i32, file: &[u8]) -> Option<Vec<u8>> {
        fte_macro::builtin_text(name, line, file).or_else(|| {
            self.build
                .borrow_mut()
                .builtin_text(name, &self.working_dir)
        })
    }

    /// Gives the module's defines, `NAME` and its body, defined before the first file and again
    /// before the second autoprototyping pass (PRJ-5.4), as FTEQCC's `-D` options are. Each is a
    /// macro of no file; under FTEQCC its body is the text, else the text's tokens.
    #[must_use]
    pub fn with_defines(mut self, defines: &[(String, String)]) -> Self {
        self.defines = defines.to_vec();
        self.define_module_names();
        self
    }

    /// Defines [`Self::with_defines`]'s names (PRJ-5.4).
    fn define_module_names(&mut self) {
        let nowhere = FileId::new(u32::MAX);
        // GMQ-30: under GMQCC `ftepp_create`'s macros come first.
        let mut defines = if self.dialect == Dialect::Gmqcc {
            gmqcc_options::GmqccOptions::new(&self.command_line).predefined()
        } else {
            Vec::new()
        };
        defines.extend(self.defines.iter().cloned());
        for (name, value) in defines {
            let body = if self.dialect.has_fteqcc_extensions() {
                let at = FileSpan {
                    file: nowhere,
                    span: Span::new(0, 0),
                };
                Body::Text(Rc::new(fte_macro::Text::made(value.as_bytes(), at)))
            } else {
                let tokens = qc_lexer::lex(value.as_bytes()).tokens;
                Body::Tokens(tokens.into_iter().map(|t| (nowhere, t)).collect())
            };
            let mac = Macro {
                params: None,
                variadic: Variadic::No,
                body,
                file: nowhere,
                name_span: Span::new(0, 0),
                evil: false,
                spelled: Some(value.as_str().into()),
            };
            self.macros.insert_module(name, Rc::new(mac));
        }
        self.macros_changed();
    }

    /// Fixes the module's names `fixed` (PRJ-5.19): each keeps the value
    /// [`Self::with_defines`] gives it, or stays undefined when that gives none, and no
    /// `#define`, `#append` or `#undef` of it in the module's files changes it.
    #[must_use]
    pub fn with_fixed(mut self, fixed: &[String]) -> Self {
        self.macros.fixed = fixed.iter().cloned().collect();
        self
    }

    /// Opens the module's files as `rules` says (PRJ-7.1, PRJ-7.4); as the host does by
    /// default.
    #[must_use]
    pub fn with_file_rules(mut self, rules: FileRules) -> Self {
        self.file_rules = rules;
        self
    }

    /// How a text is lexed from here: in the dialect and, under FTEQCC, with the compiler flags
    /// in force and the macros defined (FTEF-12.12).
    pub(crate) fn lexing(&self) -> Lexing<'_> {
        if !self.dialect.has_fteqcc_extensions() {
            return Lexing::plain(self.dialect);
        }
        Lexing {
            dialect: self.dialect,
            flags: self.fte.flags.lex_flags(),
            macros: Some(&self.macros),
            edits: self.macro_edits,
        }
    }

    /// Notes that a macro was defined or undefined (FTEF-12.12).
    pub(crate) fn macros_changed(&mut self) {
        self.macro_edits = self.macro_edits.wrapping_add(1);
    }

    /// Starts FTEQCC's second autoprototyping pass, `-Fautoproto` (FTE-22.3, FTE-22.4): every
    /// `#define` is forgotten, as FTEQCC's `QCC_SetDefaultProperties` makes a new macro table
    /// between the passes, and the frame macros of the first pass are kept, since nothing
    /// between the passes clears them. In an FTEQCC dialect it also clears the include
    /// directories but the module's, the `#pragma once` marks and F303's setting
    /// (`QCC_PR_CloseProcessor`), keeping the count of open sides, and under FTEQCC, not GMQCC,
    /// defines `FTEQCC` and `__FTEQCC__` again (FTEF-14.48, FTEF-14.49, PRJ-5.15). The module's
    /// defines are defined again in every dialect (PRJ-5.4).
    /// The files are then preprocessed again in order.
    pub fn restart(&mut self) {
        self.macros.clear();
        self.macros_changed();
        if self.dialect.has_fteqcc_extensions() {
            self.fte_default_properties();
        }
        self.define_module_names();
    }

    /// `qcc_targetformat` as the files read so far leave it: the command line's, then each
    /// `#pragma TARGET`'s (FTEF-20.4), which `QCC_PR_FinishCompilation` reads once every file is
    /// compiled (FTEF-22.5).
    #[must_use]
    pub const fn target(&self) -> TargetFormat {
        self.fte.target
    }

    /// Sets the dialect this preprocessor accepts (PRJ-2.17). In an FTEQCC dialect the
    /// FTEQCC `#pragma` directive (FTE-16) is accepted rather than reported as an unknown
    /// directive (QC-9.9), and under FTEQCC, not GMQCC, `FTEQCC` and `__FTEQCC__` are defined
    /// (FTEF-14.48, PRJ-5.15). Vanilla is the default.
    #[must_use]
    pub fn with_dialect(mut self, dialect: Dialect) -> Self {
        self.dialect = dialect;
        if dialect.has_fteqcc_extensions() {
            self.fte_default_properties();
        }
        self
    }

    /// Gives FTEQCC's command line, whose `-W`, `-F` and `-K` options set the warnings and the
    /// compiler flags (FTEF-14.72), after the dialect: they hold from the first file, and are
    /// read again each time `QCC_SetDefaultProperties` resets the settings. Under the vanilla
    /// dialect they change nothing.
    #[must_use]
    pub fn with_command_line(mut self, command_line: CommandLine) -> Self {
        self.command_line = command_line;
        if self.dialect.has_fteqcc_extensions() {
            self.fte.warnings = self.command_line.warnings(WarningSettings::default());
            self.fte.flags = self.command_line.flags(self.fte.flags);
            // FTEF-14.73: `pHash_Get = &Hash_GetInsensitive;` searches the macro table in any case.
            self.macros
                .set_any_case(self.fte.flags.is_on(FteFlag::Caseinsensitive));
            // FTEF-21.4: `QCC_PR_BeginCompilation` calls `QCC_PrioritiseOpcodes` once the
            // command line is read.
            self.fte.flags.prioritise();
            self.fte.target = self.command_line.target();
            self.fte.opcodes = self.command_line.opcode_target();
            self.fte.frame_rate = self.command_line.frame_rate();
        }
        self
    }

    /// Gives the module's include directories, FTEQCC's `-I` options (PRJ-5.2). In an FTEQCC
    /// dialect they are the first include directories, before any `#pragma includedir` one,
    /// and are given again before the second autoprototyping pass (FTEF-14.49); in the vanilla
    /// dialect an `#include` not found beside the file holding it is looked for in them, in
    /// order (QC-9.20).
    #[must_use]
    pub fn with_include_dirs(mut self, dirs: &[PathBuf]) -> Self {
        self.include_dirs = dirs.to_vec();
        self.command_line_dirs = dirs
            .iter()
            .map(|dir| dir.as_os_str().as_encoded_bytes().to_vec())
            .collect();
        if self.dialect.has_fteqcc_extensions() {
            // FTEF-14.91: FTEQCC prints a `-I` option's warning against no file, "cmdline".
            for dir in &self.command_line_dirs {
                let _ = self.fte.add_include_dir(dir);
            }
        }
        self
    }

    /// Gives the directory the name of an `#include`d file is opened in, FTEQCC's working
    /// directory (PRJ-6.8): FTEQCC opens a name with `fopen(fname, "rb")` (`QCC_FileSize`,
    /// `qcctui.c`), so a relative name is the file of that name in the directory it runs in, `\`
    /// a separator only where the host's is. The name `__FILE__` writes is still the name as
    /// joined (FTEF-14.74). Empty by default, so a name is opened as it is.
    #[must_use]
    pub fn with_working_dir(mut self, dir: &Path) -> Self {
        self.working_dir = dir.to_path_buf();
        self
    }

    /// The path of the file named `name`: in the working directory, normalized
    /// ([`Self::with_working_dir`], FTEF-14.75).
    pub(crate) fn open_path(&self, name: &Path) -> PathBuf {
        normalize(&self.working_dir.join(name))
    }

    /// Every file read so far.
    #[must_use]
    pub const fn sources(&self) -> &SourceMap {
        &self.sources
    }

    /// The macros the files defined that are defined now (FTEF-21.41).
    #[must_use]
    pub fn defined_macros(&self) -> Vec<DefinedMacro> {
        self.macros.defined()
    }

    /// Every expansion made so far, indexed by [`ExpansionId`]; the tests read it.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn expansions(&self) -> &[Expansion] {
        &self.expansions
    }

    /// Whether `name` is a defined macro now.
    #[must_use]
    pub fn is_defined(&self, name: &str) -> bool {
        self.macros.contains_key(name)
    }

    /// Where a token stands in the file being compiled: its own span for an ordinary token,
    /// the outermost macro use for a token produced by expansion (QC-9.7).
    #[must_use]
    pub fn origin(&self, token: &PpToken) -> FileSpan {
        let mut span = token.span;
        let mut next = token.expansion;
        while let Some(id) = next.map(ExpansionId::index) {
            let Some(expansion) = self.expansions.get(id) else {
                break;
            };
            span = expansion.use_span;
            next = expansion.parent;
        }
        span
    }

    /// Preprocesses one source file of `progs.src`, after the ones before it (QC-23.3).
    ///
    /// Implements QC-9 and the frame macro rules of QC-8: the frame list starts empty for
    /// each call (QC-8.3), macros carry over (QC-9.8). In an FTEQCC dialect the frame macros
    /// carry over too (FTE-22.4).
    ///
    /// # Errors
    ///
    /// The loader's error when the file itself cannot be read; a project reports that as
    /// QCD-5.2. Every other problem is a diagnostic in the output.
    ///
    /// Under FTEQCC the file's name, which `__FILE__` writes (FTEF-14.74), is `path` as given,
    /// so a caller gives it as `progs.src` wrote it.
    pub fn preprocess_file(&mut self, path: &Path) -> io::Result<FileOutput> {
        let name = path.as_os_str().as_encoded_bytes().to_vec();
        self.preprocess(path, name, FileStart::Compiled)
    }

    /// [`Self::preprocess_file`] of the file at `path` named `name`, the name FTEQCC gives it,
    /// which `__FILE__` writes and an `#include` is joined to (FTEF-14.74, FTEF-14.75).
    ///
    /// # Errors
    ///
    /// The loader's error when the file itself cannot be read, as [`Self::preprocess_file`].
    pub fn preprocess_file_named(&mut self, path: &Path, name: &[u8]) -> io::Result<FileOutput> {
        self.preprocess(path, name.to_vec(), FileStart::Compiled)
    }

    /// Preprocesses a module's source in source form, the `progs.src` that is itself QuakeC
    /// (PRJ-4.4), as [`Self::preprocess_file`] does, but in an FTEQCC dialect with a first line
    /// that starts with `#!` passed over, as FTEQCC's `QCC_main` passes over it (PRJ-4.10).
    ///
    /// # Errors
    ///
    /// The loader's error when the file itself cannot be read, as [`Self::preprocess_file`].
    pub fn preprocess_source(&mut self, path: &Path) -> io::Result<FileOutput> {
        let name = path.as_os_str().as_encoded_bytes().to_vec();
        self.preprocess(path, name, FileStart::Source)
    }

    /// [`Self::preprocess_source`] of the source at `path` named `name`, as
    /// [`Self::preprocess_file_named`] names a file.
    ///
    /// # Errors
    ///
    /// The loader's error when the file itself cannot be read, as [`Self::preprocess_file`].
    pub fn preprocess_source_named(&mut self, path: &Path, name: &[u8]) -> io::Result<FileOutput> {
        self.preprocess(path, name.to_vec(), FileStart::Source)
    }

    /// [`Self::preprocess_file`] of the file at `path`, named `name`, that starts as `start`
    /// says.
    fn preprocess(
        &mut self,
        path: &Path,
        name: Vec<u8>,
        start: FileStart,
    ) -> io::Result<FileOutput> {
        let (path, bytes) = self.file_rules.open(&mut self.loader, &normalize(path))?;
        let warnings = self
            .dialect
            .has_fteqcc_extensions()
            .then_some(self.fte.warnings);
        let mut run = Run {
            unit: name.clone(),
            warnings,
            frames: FrameMacros::for_dialect(self.dialect),
            guard: Guard::for_dialect(self.dialect),
            ..Run::default()
        };
        run.out.warnings.extend(warnings.map(|w| (0, w)));
        if self.dialect.has_fteqcc_extensions() {
            run.out
                .flags
                .push((0, FlagEdit::whole(self.fte.flags.compiler_flags())));
            run.out
                .keywords
                .push((0, KeywordEdit::whole(self.fte.keywords())));
            run.out.targets.push((0, self.fte.opcodes));
            run.out.frame_rates.push((0, self.fte.frame_rate));
        }
        let file = self.add_source(&mut run, path.clone(), bytes, start);
        let cursor = self.cursor(file, path, name, start.text_start());
        run.cursors.push(cursor);
        while let Some(item) = self.next_item(&mut run) {
            let Some(item) = self.explicit_use(&mut run, item) else {
                continue;
            };
            // FTEF-12.13: `if (flag_hashonly || !QCC_PR_CheckCompConst()) QCC_PR_LexName ();`, so
            // under `hashonly` only a name after a `#` is a macro's or a built-in constant's.
            let hash_only = self.dialect.has_fteqcc_extensions() && self.fte.flags.hash_only();
            if hash_only && matches!(item.tok.kind, TokenKind::Name(_)) {
                self.emit(&mut run, item.tok);
                continue;
            }
            if let Some(item) = self.try_expand(&mut run, item) {
                self.emit(&mut run, item.tok);
            }
        }
        Ok(run.out)
    }

    /// Adds the file at `path`, of `bytes`, to the files read: in an FTEQCC dialect the text
    /// FTEQCC's `QCC_LoadFile` hands its lexer (FTEF-14.64), past a `#!` first line in a
    /// module's source (PRJ-4.10), in the vanilla dialect the bytes (QC-1.1).
    fn add_source(
        &mut self,
        run: &mut Run,
        path: PathBuf,
        bytes: Vec<u8>,
        start: FileStart,
    ) -> FileId {
        let fteqcc = self.dialect.has_fteqcc_extensions();
        let nul = fteqcc.then(|| first_nul(&bytes)).flatten();
        let (text, origin) = if fteqcc {
            qcc_load_as(bytes, start)
        } else {
            (bytes, TextOrigin::Bytes)
        };
        let file = self.sources.add(path, text, origin);
        // FTEF-14.64: "file contains null bytes %u/%zu", once a file.
        if let Some((at, len)) = nul {
            let span = FileSpan {
                file,
                span: Span::new(at, at.saturating_add(1)),
            };
            run.report(
                Code::W0117,
                format!("file contains null bytes {at}/{len}"),
                span,
            );
        }
        file
    }

    /// In an FTEQCC dialect, a `#` right before the name of a macro it may expand is that
    /// macro's expansion with no `#` (FTE-23.10), as `QCC_PR_Lex` skips the `#` and
    /// `QCC_PR_CheckCompConst` expands the word after it. Returns `item` when it is not such a
    /// `#`, which the parser then reads as it is; `None` when the `#` is gone, or when it went
    /// out with the name after it. The name is the one that touches the `#` in the text FTEQCC
    /// reads, a macro's body's as FTEQCC stored it included (QC-9.16).
    /// GMQ-21.10: GMQCC's preprocessor writes such a `#` out as it is.
    fn explicit_use(&mut self, run: &mut Run, item: Item) -> Option<Item> {
        if self.dialect != Dialect::Fteqcc || item.tok.kind != TokenKind::Punct(Punct::Hash) {
            return Some(item);
        }
        // In the source a `#` before white space or a stop byte names nothing, and nothing
        // needs reading after it.
        let ends_at_hash = item.tok.expansion.is_none()
            && self
                .sources
                .file(item.tok.span.file)
                .and_then(|file| file.text.get(item.tok.span.span.end))
                .is_none_or(|&b| ends_word(b));
        if ends_at_hash {
            return Some(item);
        }
        let Some(next) = self.next_item(run) else {
            return Some(item);
        };
        // FTEF-14.13: the name touches the `#` in the text FTEQCC reads, and `try_expand` sees
        // that its word ends with it.
        let names_word =
            matches!(&next.tok.kind, TokenKind::Name(_)) && next.tok.touches(&item.tok);
        if !names_word {
            run.pending.push(next);
            return Some(item);
        }
        // A use `try_expand` refused, a function-like macro's with no or a bad argument list,
        // goes out as it is: tried again, it would report its error again.
        let next = self.try_expand(run, next)?;
        // FTEF-14.52: a `#` before a word that names no macro is FTEQCC's "Explicit precompiler
        // usage when not defined NAME", which the parser reports where it reads the `#`, as
        // E0209 in a builtin initialiser (FTE-23.10, QC-9.19).
        self.emit(run, item.tok);
        self.emit(run, next.tok);
        None
    }

    fn cursor(&self, file: FileId, path: PathBuf, name: Vec<u8>, start: TextStart) -> Cursor {
        let text = self.sources.file(file).map_or(&[][..], |f| &f.text[..]);
        Cursor {
            file,
            path,
            read_as: name.clone(),
            name,
            stream: TokenStream::lex(text, self.lexing()),
            conds: cond::CondStack::default(),
            skipped: Vec::new(),
            skip_start: None,
            start,
            line_base: None,
            warnings: vec![(0, self.fte.warnings)],
        }
    }

    fn line(&self, file: FileId, offset: usize) -> u32 {
        self.sources.file(file).map_or(0, |f| f.lines.line(offset))
    }

    /// The next token after directives and skipped blocks: from the pushed-back tokens first,
    /// then under FTEQCC from the chunk being read, each chunk closed when reading goes past
    /// its last token (FTEF-14.17), then from the file. Under FTEQCC a `#` that starts a line
    /// of the chunk or the file is a directive there (FTEF-14.52, FTEF-14.46).
    fn next_item(&mut self, run: &mut Run) -> Option<Item> {
        if let Some(item) = run.pending.pop() {
            return Some(item);
        }
        let fte = self.dialect.has_fteqcc_extensions();
        while let Some(mut chunk) = run.pop_chunk() {
            chunk.refresh(self.lexing());
            if fte && let Some(hash) = chunk.directive_at() {
                let bytes = chunk.bytes();
                run.push_chunk(chunk);
                let resume = self.fte_directive(run, &bytes, hash, Position::Line);
                chunk = run.pop_chunk()?;
                if let Some(resume) = resume {
                    chunk.resume(hash, resume, self.lexing());
                    run.push_chunk(chunk);
                    continue;
                }
            }
            if let Some(item) = chunk.next_item(self.macro_strings()) {
                run.push_chunk(chunk);
                return Some(item);
            }
            Self::close_chunk(run, &chunk);
        }
        loop {
            let cursor = run.cursors.last_mut()?;
            if let Some(file) = self.sources.file(cursor.file) {
                cursor.stream.refresh(&file.text, self.lexing());
            }
            let Some(token) = cursor.stream.tokens.get(cursor.stream.pos).cloned() else {
                self.finish_cursor(run);
                continue;
            };
            let file = cursor.file;
            if fte {
                // An `#include` reads the file it names next, in a cursor of its own above
                // this one, so this one is found by its place.
                let index = run.cursors.len().saturating_sub(1);
                if let Some(resume) = self.fte_file_directive(run, file, &token) {
                    self.resume_cursor(run, index, token.span.start, resume);
                    continue;
                }
                let cursor = run.cursors.last_mut()?;
                cursor.stream.pos = cursor.stream.pos.saturating_add(1);
                return Some(self.fte_file_item(file, token));
            }
            if let Some(end) = self.directive_end(cursor) {
                let stream = &mut cursor.stream;
                let line: Vec<Token> = stream
                    .tokens
                    .get(stream.pos..end)
                    .unwrap_or_default()
                    .to_vec();
                stream.pos = end;
                self.directive(run, &line);
                continue;
            }
            cursor.stream.pos = cursor.stream.pos.saturating_add(1);
            if !cursor.taking() {
                continue;
            }
            return Some(Self::file_item(file, token));
        }
    }

    /// Whether strings are lexed under `macroinstrings` from here (FTEF-12.12).
    fn macro_strings(&self) -> bool {
        self.lexing().flags.has(LexFlag::MacroInStrings)
    }

    /// [`Self::file_item`] under FTEQCC, with the spelling of a string a `#NAME` in it wrote
    /// to under `macroinstrings` (FTEF-12.12).
    fn fte_file_item(&self, file: FileId, token: Token) -> Item {
        let source = self
            .sources
            .file(file)
            .and_then(|f| f.text.get(token.span.range()))
            .unwrap_or_default();
        let spelling = fte_macro::macro_string_spelling(&token.kind, source, self.macro_strings());
        let mut item = Self::file_item(file, token);
        item.tok.spelling = spelling;
        item
    }

    /// The token `token` of the file `file`, as the file's text has it.
    fn file_item(file: FileId, token: Token) -> Item {
        Item {
            tok: PpToken {
                kind: token.kind,
                span: FileSpan {
                    file,
                    span: token.span,
                },
                expansion: None,
                spelling: None,
                follows: None,
            },
            hide: None,
            place: Place::File,
        }
    }

    /// Under FTEQCC, the directive `token` starts in the file `file` the top cursor reads, when
    /// it is a `#` that starts a line there (FTEF-14.52, FTEF-14.53), run; where reading goes on
    /// after it.
    fn fte_file_directive(&mut self, run: &mut Run, file: FileId, token: &Token) -> Option<Resume> {
        if token.kind != TokenKind::Punct(Punct::Hash) {
            return None;
        }
        let cursor = run.cursors.last()?;
        let start = cursor.start;
        let hash = token.span.start;
        let from = cursor.stream.code_start(hash);
        let text = Rc::clone(&self.sources.file(file)?.text);
        if !fte_directive::starts_line(&text, from, hash, start) {
            return None;
        }
        self.fte_directive(run, &Bytes::File(file, text), hash, Position::Line)
    }

    /// Reading of the file of the cursor `index` goes on at `resume`, after the directive whose
    /// `#` is at `hash`; the directive's text is read as no code.
    fn resume_cursor(&self, run: &mut Run, index: usize, hash: usize, resume: Resume) {
        let Some(cursor) = run.cursors.get_mut(index) else {
            return;
        };
        let Some(text) = self.sources.file(cursor.file).map(|f| Rc::clone(&f.text)) else {
            return;
        };
        let end = match resume {
            Resume::At(end) => {
                cursor.stream.resume_at(&text, end, self.lexing());
                end
            }
            Resume::End => {
                cursor.stream.pos = cursor.stream.tokens.len();
                text.len()
            }
        };
        cursor.skipped.push(Span::new(hash, end));
    }

    /// If the cursor is at a directive (QC-9.1), the index one past its last token: the
    /// vanilla dialect's directives end with their line.
    fn directive_end(&self, cursor: &Cursor) -> Option<usize> {
        let stream = &cursor.stream;
        let hash = stream.tokens.get(stream.pos)?;
        if hash.kind != TokenKind::Punct(Punct::Hash) || !hash.line_start {
            return None;
        }
        let line = self.line(cursor.file, hash.span.start);
        let name = stream.tokens.get(stream.pos.checked_add(1)?)?;
        if !matches!(name.kind, TokenKind::Name(_))
            || self.line(cursor.file, name.span.start) != line
        {
            return None;
        }
        let len = stream
            .tokens
            .get(stream.pos..)?
            .iter()
            .take_while(|t| self.line(cursor.file, t.span.start) == line)
            .count();
        stream.pos.checked_add(len)
    }

    /// Ends the innermost file: open blocks are reported and closed (QC-9.6, QC-9.12), and
    /// its lexical diagnostics outside skipped blocks are reported.
    fn finish_cursor(&self, run: &mut Run) {
        let Some(mut cursor) = run.cursors.pop() else {
            return;
        };
        let len = self.sources.file(cursor.file).map_or(0, |f| f.text.len());
        if let Some(start) = cursor.skip_start.take() {
            cursor.skipped.push(Span::new(start, len));
        }
        for d in cursor.stream.diagnostics {
            let skipped = cursor
                .skipped
                .iter()
                .any(|s| s.start <= d.span.start && d.span.start < s.end);
            if !skipped {
                // FTEF-14.63: as the settings where FTEQCC read the bytes say.
                let settings = run.warnings.and_then(|_| {
                    cursor
                        .warnings
                        .iter()
                        .rev()
                        .find(|(from, _)| *from <= d.span.start)
                        .map(|&(_, settings)| settings)
                });
                run.report_under(
                    settings.as_ref(),
                    d.code,
                    d.message,
                    FileSpan {
                        file: cursor.file,
                        span: d.span,
                    },
                );
            }
        }
        for opened in cursor.conds.into_open() {
            let span = FileSpan {
                file: cursor.file,
                span: opened,
            };
            run.report(Code::E0110, "#ifdef or #ifndef without #endif", span);
        }
    }

    /// Runs one directive line; `line[0]` is the `#` and `line[1]` the name.
    fn directive(&mut self, run: &mut Run, line: &[Token]) {
        let (
            Some(hash),
            Some(Token {
                kind: TokenKind::Name(name),
                span: name_span,
                ..
            }),
        ) = (line.first(), line.get(1))
        else {
            return;
        };
        let Some(cursor) = run.cursors.last_mut() else {
            return;
        };
        let file = cursor.file;
        let whole = hash.span.to(line.last().map_or(*name_span, |t| t.span));
        let directive_line = DirectiveLine {
            file,
            tokens: line,
            whole,
        };
        let at = |span: Span| FileSpan { file, span };
        let was_taking = cursor.taking();
        let operand = match line.get(2) {
            Some(Token {
                kind: TokenKind::Name(n),
                ..
            }) => Some(n.as_str()),
            _ => None,
        };
        let directive = Directive::from_word(name);
        match directive {
            Some(Directive::Ifdef | Directive::Ifndef) => {
                let defined = directive == Some(Directive::Ifdef);
                let value = operand.is_some_and(|n| self.macros.contains_key(n) == defined);
                cursor.conds.open(value, whole);
                if was_taking && operand.is_none() {
                    run.report(
                        Code::E0114,
                        format!("#{name} expects a macro name"),
                        at(whole),
                    );
                }
            }
            Some(Directive::Else | Directive::Endif) => {
                let closed = if directive == Some(Directive::Else) {
                    cursor.conds.flip()
                } else {
                    cursor.conds.close().is_some()
                };
                if !closed {
                    run.report(
                        Code::E0109,
                        format!("#{name} without #ifdef or #ifndef"),
                        at(whole),
                    );
                }
            }
            _ if !was_taking => {}
            Some(Directive::Define) => self.define(run, &directive_line),
            Some(Directive::Undef) => {
                if let Some(n) = operand {
                    self.macros.remove(n);
                } else {
                    run.report(Code::E0114, "#undef expects a macro name", at(whole));
                }
            }
            Some(Directive::Include) => self.include(run, &directive_line),
            // QC-9.1: `qcc` knows only the directives above; FTEQCC's others are unknown here.
            Some(
                Directive::Append
                | Directive::If
                | Directive::Elif
                | Directive::Elifdef
                | Directive::Elifndef
                | Directive::EndList
                | Directive::Eof
                | Directive::Error
                | Directive::Warning
                | Directive::Message
                | Directive::Copyright
                | Directive::Package
                | Directive::Pack
                | Directive::ForceCrc
                | Directive::Merge
                | Directive::IncludeList
                | Directive::DataFile
                | Directive::Output
                | Directive::Pragma,
            )
            | None => run.report(Code::E0108, format!("unknown directive #{name}"), at(whole)),
        }
        let Some(cursor) = run.cursors.iter_mut().rev().find(|c| c.file == file) else {
            return;
        };
        let taking = cursor.taking();
        match (was_taking, taking) {
            (true, false) => cursor.skip_start = Some(whole.end),
            (false, true) => {
                let start = cursor.skip_start.take().unwrap_or(whole.start);
                cursor.skipped.push(Span::new(start, whole.start));
            }
            (true, true) | (false, false) => {}
        }
    }

    /// `#define` in the vanilla dialect (QC-9.3), with the operand errors of QC-9.9; under
    /// FTEQCC [`Self::fte_define`] reads it.
    fn define(&mut self, run: &mut Run, directive: &DirectiveLine<'_>) {
        let DirectiveLine {
            file,
            tokens: line,
            whole,
        } = *directive;
        let at = |span: Span| FileSpan { file, span };
        let Some(Token {
            kind: TokenKind::Name(name),
            span: name_span,
            ..
        }) = line.get(2)
        else {
            run.report(Code::E0114, "#define expects a macro name", at(whole));
            return;
        };
        let mut body_start = 3;
        let mut params = None;
        if let Some(open) = line.get(3)
            && open.kind == TokenKind::Punct(Punct::LParen)
            && open.span.start == name_span.end
        {
            let Some((list, after)) = parse_params(line, 4) else {
                run.report(
                    Code::E0115,
                    format!("bad parameter list for macro {name}"),
                    at(whole),
                );
                return;
            };
            params = Some(list);
            body_start = after;
        }
        let body: Vec<(FileId, Token)> = line
            .get(body_start..)
            .unwrap_or_default()
            .iter()
            .map(|t| (file, t.clone()))
            .collect();
        // PRJ-5.19: a fixed name's definition changes nothing, and is no redefinition.
        if self.macros.is_fixed(name) {
            return;
        }
        if let Some(old) = self.macros.get(name) {
            let old_body = old.tokens();
            let same_body = old_body.len() == body.len()
                && old_body
                    .iter()
                    .zip(&body)
                    .all(|(a, b)| a.1.kind == b.1.kind);
            if old.params != params || !same_body {
                run.report(
                    Code::W0102,
                    format!("macro {name} redefined"),
                    at(*name_span),
                );
            }
        }
        let mac = Macro {
            params,
            variadic: Variadic::No,
            body: Body::Tokens(body),
            file,
            name_span: *name_span,
            evil: false,
            spelled: None,
        };
        self.macros.insert(name.clone(), Rc::new(mac));
    }

    /// `#include` in the vanilla dialect (QC-9.2, QC-9.20), with the errors of QC-9.9 and
    /// QC-9.11; under FTEQCC `fte_directive` reads it (FTEF-14.40).
    fn include(&mut self, run: &mut Run, directive: &DirectiveLine<'_>) {
        let DirectiveLine {
            file,
            tokens: line,
            whole,
        } = *directive;
        let Some(current) = run.cursors.last() else {
            return;
        };
        let Some(Token {
            kind: TokenKind::String(bytes),
            ..
        }) = line.get(2)
        else {
            run.report(
                Code::E0113,
                "#include expects a file name in quotes",
                FileSpan { file, span: whole },
            );
            return;
        };
        let relative = PathBuf::from(String::from_utf8_lossy(bytes).into_owned());
        let beside = current.path.parent().map_or_default(Path::to_path_buf);
        // QC-9.20: beside the including file, then in each include directory in order.
        let mut candidates = vec![normalize(&beside.join(&relative))];
        if relative.is_relative() {
            for dir in &self.include_dirs {
                candidates.push(normalize(&dir.join(&relative)));
            }
        }
        let mut first_error = None;
        let mut found = None;
        for candidate in &candidates {
            match self.file_rules.open(&mut self.loader, candidate) {
                Ok(opened) => {
                    found = Some(opened);
                    break;
                }
                Err(err) => {
                    first_error.get_or_insert(err);
                }
            }
        }
        let Some((path, bytes)) = found else {
            let shown = candidates.first().cloned().unwrap_or_default();
            let reason = first_error.map_or_default(|e| e.to_string());
            let message = format!("cannot include {}: {reason}", shown.display());
            run.report(Code::E0111, message, FileSpan { file, span: whole });
            return;
        };
        if run.cursors.iter().any(|c| c.path == path) {
            let message = format!("recursive #include of {}", path.display());
            run.report(Code::E0112, message, FileSpan { file, span: whole });
            return;
        }
        let included = self.add_source(run, path.clone(), bytes, FileStart::Included);
        let name = path.as_os_str().as_encoded_bytes().to_vec();
        let cursor = self.cursor(included, path, name, TextStart::Included);
        run.cursors.push(cursor);
    }

    /// Expands `item` if it names a macro it may expand to (QC-9.4, QC-9.10), or in an FTEQCC
    /// dialect a built-in constant (FTEF-14.82), which [`Self::fte_try_expand`] does. Returns
    /// the item when it is not replaced. A use past the bound on a file's expansions (QC-9.18)
    /// is left as written, with `E0120` the first time.
    fn try_expand(&mut self, run: &mut Run, item: Item) -> Option<Item> {
        if self.dialect.has_fteqcc_extensions() {
            return self.fte_try_expand(run, item);
        }
        let TokenKind::Name(name) = &item.tok.kind else {
            return Some(item);
        };
        let Guard::HideSets(live) = &run.guard else {
            return Some(item);
        };
        if hidden(live, &item.hide, name) {
            return Some(item);
        }
        let Some(mac) = self.macros.get(name).cloned() else {
            return Some(item);
        };
        let name = name.clone();
        let mut use_span = item.tok.span;
        let mut args = Vec::new();
        // What a use that is not expanded after all gives back, its arguments read.
        let mut collected_back = Vec::new();
        if let Some(params) = &mac.params {
            let open = match self.next_item(run) {
                Some(next) if next.tok.kind == TokenKind::Punct(Punct::LParen) => next,
                Some(next) => {
                    run.pending.push(next);
                    return Some(item);
                }
                None => return Some(item),
            };
            let read = self.collect_args(run, open);
            let mut collected = read.collected;
            args = read.args;
            let Some(close) = read.close else {
                run.report(
                    Code::E0117,
                    format!("unterminated argument list for macro {name}"),
                    item.tok.span,
                );
                run.pending.extend(collected.into_iter().rev());
                return Some(item);
            };
            if params.is_empty() && args.len() == 1 && args.first().is_some_and(Vec::is_empty) {
                args.clear();
            }
            if close.tok.span.file == use_span.file
                && close.tok.span.span.end >= use_span.span.start
            {
                use_span.span.end = close.tok.span.span.end;
            }
            collected.push(close);
            if args.len() != params.len() {
                let message = format!(
                    "macro {name} expects {} arguments, found {}",
                    params.len(),
                    args.len()
                );
                run.report(Code::E0116, message, use_span);
                run.pending.extend(collected.into_iter().rev());
                return Some(item);
            }
            collected_back = collected;
        }
        let Guard::HideSets(lives) = &mut run.guard else {
            return Some(item);
        };
        let live = Rc::clone(lives.entry(name.clone()).or_default());
        let hide = hide_with(&item.hide, &live);
        let id = ExpansionId::new(self.expansions.len());
        let limit = FTE_MAX_EXPANDED_TOKENS.saturating_sub(run.expanded.tokens);
        let result = (!run.expanded.over_bound())
            .then(|| Self::substitute(&mac, &args, id, (&hide, &live), limit))
            .flatten();
        let Some(result) = result else {
            run.expanded.tokens = FTE_MAX_EXPANDED_TOKENS;
            run.expanded.report(use_span, &mut run.out.diagnostics);
            run.pending.extend(collected_back.into_iter().rev());
            return Some(item);
        };
        run.expanded.expansions = run.expanded.expansions.saturating_add(1);
        run.expanded.tokens = run.expanded.tokens.saturating_add(result.len());
        self.expansions.push(Expansion {
            name,
            use_span,
            definition: FileSpan {
                file: mac.file,
                span: mac.name_span,
            },
            parent: item.tok.expansion,
        });
        run.pending.extend(result.into_iter().rev());
        None
    }

    /// The tokens of an argument, `items`, as the expansion `id` writes them, each as it
    /// touches the one before it (QC-9.16), with a hide set made from `live`.
    fn argument_pieces(items: &[Item], id: ExpansionId, live: &Live) -> Vec<Item> {
        let mut pieces: Vec<Item> = Vec::with_capacity(items.len());
        let mut before: Option<&Item> = None;
        for a in items {
            let follows = before
                .filter(|before| a.tok.touches(&before.tok))
                .and_then(|_| pieces.last().map(|item| item.tok.span));
            pieces.push(Item {
                tok: PpToken {
                    kind: a.tok.kind.clone(),
                    span: a.tok.span,
                    expansion: Some(id),
                    spelling: a.tok.spelling.clone(),
                    follows,
                },
                hide: hide_with(&a.hide, live),
                place: Place::File,
            });
            before = Some(a);
        }
        pieces
    }

    /// The body of `mac` with its parameters replaced by `args` (QC-9.4) in the vanilla
    /// dialect: a body token follows the one before it where the two touch in the body, an
    /// argument's tokens follow each other as they touch, and an argument stays apart from the
    /// body (QC-9.16). `None`, with nothing written, when it would hold more than `limit`
    /// tokens (QC-9.18): each body token is one and each parameter its argument's. Under
    /// FTEQCC [`Self::fte_try_expand`] writes the expansion.
    fn substitute(
        mac: &Macro,
        args: &[Vec<Item>],
        id: ExpansionId,
        (hide, live): (&Hide, &Live),
        limit: usize,
    ) -> Option<Vec<Item>> {
        let params = mac.params.as_deref().unwrap_or_default();
        let param_of = |token: &Token| match &token.kind {
            TokenKind::Name(n) => params.iter().position(|p| p.as_slice() == n.as_bytes()),
            _ => None,
        };
        let size = mac.tokens().iter().fold(0_usize, |size, (_, token)| {
            let written = param_of(token).map_or(1, |arg| args.get(arg).map_or(0, Vec::len));
            size.saturating_add(written)
        });
        if size > limit {
            return None;
        }
        let mut result: Vec<Item> = Vec::with_capacity(size);
        let mut last_in_body: Option<FileSpan> = None;
        let mut after_argument = false;
        for (file, token) in mac.tokens() {
            let here = FileSpan {
                file: *file,
                span: token.span,
            };
            let touches = !after_argument
                && last_in_body
                    .is_some_and(|last| last.file == here.file && last.span.end == here.span.start);
            last_in_body = Some(here);
            if let Some(arg) = param_of(token) {
                let items = args.get(arg).map_or_default(Vec::as_slice);
                result.extend(Self::argument_pieces(items, id, live));
                after_argument = true;
                continue;
            }
            after_argument = false;
            let follows = touches
                .then(|| result.last().map(|item| item.tok.span))
                .flatten();
            result.push(Item {
                tok: PpToken {
                    kind: token.kind.clone(),
                    span: here,
                    expansion: Some(id),
                    spelling: mac
                        .spelled
                        .as_ref()
                        .and_then(|text| text.get(token.span.range()))
                        .map(str::to_owned),
                    follows,
                },
                hide: hide.clone(),
                place: Place::File,
            });
        }
        Some(result)
    }

    /// Reads a vanilla function-like macro's arguments after its `(`, `open`, up to the matching
    /// `)` (QC-9.10).
    fn collect_args(&mut self, run: &mut Run, open: Item) -> CollectedArgs {
        let mut read = CollectedArgs {
            collected: vec![open],
            args: Vec::new(),
            close: None,
        };
        let mut depth = 0_usize;
        let mut current = Vec::new();
        loop {
            let Some(item) = self.next_item(run) else {
                return read;
            };
            match item.tok.kind {
                TokenKind::Punct(Punct::RParen) if depth == 0 => {
                    read.args.push(current);
                    read.close = Some(item);
                    return read;
                }
                TokenKind::Punct(Punct::Comma) if depth == 0 => {
                    read.args.push(std::mem::take(&mut current));
                }
                TokenKind::Punct(Punct::LParen) => {
                    depth = depth.saturating_add(1);
                    current.push(item.clone());
                }
                TokenKind::Punct(Punct::RParen) => {
                    depth = depth.saturating_sub(1);
                    current.push(item.clone());
                }
                _ => current.push(item.clone()),
            }
            read.collected.push(item);
        }
    }

    /// Records an FTEQCC frame macro (FTE-22.4), as `QCC_PR_MacroFrame` does: a name another
    /// reading of a file defined takes the new value, and a name this one already defined
    /// keeps its first value (QC-8.7) with the warning "Duplicate macro defined (NAME). Rename
    /// it." unless it is a `$modelname`'s, which FTEQCC passes with `force` (FTEF-18.29). A new
    /// name of more than 63 bytes is the error "Name for frame macro NAME is too long" and is
    /// not defined (FTEF-18.29); a new name past `FTE_MAX_FRAMES` is an error (FTEF-18.17).
    fn carry_frame(
        &mut self,
        run: &mut Run,
        (name, source): (&str, FrameSource),
        value: i32,
        at: Here,
    ) {
        let (at, here) = at;
        match self.carried_frames.get_mut(name) {
            Some(frame) if frame.file == here && source == FrameSource::FrameList => {
                // `if (pr_framemacro[i].file == s_filen && !force) QCC_PR_ParseWarning(
                // WARN_DUPLICATEMACRO, "Duplicate macro defined (%s). Rename it.", pr_token);`
                run.report(
                    Code::W0106,
                    format!("Duplicate macro defined ({name}). Rename it."),
                    at,
                );
            }
            Some(frame) => {
                frame.value = value;
                frame.file = here;
            }
            None if name.len() > FTE_MAX_FRAME_NAME => {
                // `QCC_PR_ParseWarning(ERR_TOOMANYFRAMEMACROS, "Name for frame macro %s is
                // too long", name);`, an error code, which FTEQCC prints as an error.
                run.report(
                    Code::E0119,
                    format!("Name for frame macro {name} is too long"),
                    at,
                );
            }
            None => {
                let frame = CarriedFrame {
                    value,
                    file: here,
                    order: self.carried_frames.len(),
                };
                self.carried_frames.insert(name.to_owned(), frame);
                // `if (pr_nummacros >= MAX_FRAMES) QCC_PR_ParseError(ERR_TOOMANYFRAMEMACROS,
                // "Too many frame macros defined");`
                if self.carried_frames.len() >= FTE_MAX_FRAMES && !self.frames_full {
                    self.frames_full = true;
                    run.report(Code::E0504, "too many frames", at);
                }
            }
        }
    }

    /// The value of the FTEQCC frame macro `name`, as `QCC_PR_FindMacro` finds it: the macro
    /// of that name, or else the last one defined whose name differs only in case, with the
    /// warning "Case insensitive frame macro (using NAME)" at `at` (FTEF-18.21). A macro
    /// another reading of a file defined is the warning "Stale macro used (NAME, defined in
    /// FILE)" (FTEF-18.29).
    fn find_frame(&self, run: &mut Run, name: &str, at: Here) -> Option<i32> {
        let (at, here) = at;
        let frame = if let Some(frame) = self.carried_frames.get(name) {
            frame
        } else {
            let (found, frame) = self
                .carried_frames
                .iter()
                .filter(|(other, _)| other.eq_ignore_ascii_case(name))
                .max_by_key(|(_, frame)| frame.order)?;
            run.report(
                Code::W0104,
                format!("Case insensitive frame macro (using {found})"),
                at,
            );
            frame
        };
        // `if (pr_framemacro[i].file != s_filen) QCC_PR_ParseWarning(WARN_STALEMACRO,
        // "Stale macro used (%s, defined in %s)", pr_token, pr_framemacro[i].file);`
        if frame.file != here {
            let defined = self
                .sources
                .file(frame.file.file)
                .map_or_default(|f| f.path.display().to_string());
            run.report(
                Code::W0105,
                format!("Stale macro used ({name}, defined in {defined})"),
                at,
            );
        }
        Some(frame.value)
    }

    /// The number the FTEQCC frame macro `name` expands to, as `QCC_PR_ExpandMacro` takes it
    /// for a reference or a `$framerestore`: [`Self::find_frame`]'s value, with its warnings,
    /// when it is 0 or more, and none otherwise, as for a name with no macro (`if (i < 0)
    /// QCC_PR_ParseError (ERR_BADFRAMEMACRO, "Unknown frame macro $%s", pr_token);`,
    /// FTEF-18.30).
    fn expand_frame(&self, run: &mut Run, name: &str, at: Here) -> Option<i32> {
        self.find_frame(run, name, at).filter(|value| *value >= 0)
    }

    /// Applies an FTEQCC `$` command to the frame numbering (FTEF-18.16).
    fn frame_command(&mut self, run: &mut Run, command: &FrameCommand, at: Here) {
        match command {
            FrameCommand::Flush => run.frames.set_next(0),
            FrameCommand::Reset => {
                self.carried_frames.clear();
                run.frames.set_next(0);
            }
            FrameCommand::Value(word) => {
                // FTEF-14.55: `pr_macrovalue = atoi(pr_token);`, FTEQCC's `int`.
                run.frames.set_next(cond::fte_atoi(word.as_bytes()));
            }
            FrameCommand::Restore(name) => match self.expand_frame(run, name, at) {
                Some(value) => run.frames.set_next(value),
                None => run.report(Code::E0106, format!("Unknown frame macro ${name}"), at.0),
            },
            FrameCommand::ModelName(name) => {
                if !self.model_name.is_empty() {
                    let previous = std::mem::take(&mut self.model_name);
                    self.carry_frame(
                        run,
                        (&previous, FrameSource::ModelName),
                        run.frames.next(),
                        at,
                    );
                }
                // `if (!QC_strlcpy(pr_framemodelname, pr_token, sizeof(pr_framemodelname)))
                // QCC_PR_ParseWarning (WARN_STRINGTOOLONG, "$modelname name too long");`: the
                // name is cut to the 63 bytes `char pr_framemodelname[64]` holds (FTEF-18.29).
                let kept = name.floor_char_boundary(FTE_MAX_FRAME_NAME);
                if kept < name.len() {
                    run.report(Code::W0107, "$modelname name too long", at.0);
                }
                let name = name.get(..kept).unwrap_or_default();
                name.clone_into(&mut self.model_name);
                // `i = QCC_PR_FindMacro(pr_framemodelname); if (i) pr_macrovalue = i;`, where
                // a name with no macro is -1.
                let found = self.find_frame(run, name, at).unwrap_or(-1);
                if found != 0 {
                    run.frames.set_next(found);
                }
            }
        }
    }

    /// Adds a token to the output, applying the frame macros of QC-8, and in an FTEQCC
    /// dialect those carried from earlier files (FTE-22.4) and its further `$` commands
    /// (FTEF-18.16, FTEF-18.17).
    fn emit(&mut self, run: &mut Run, mut tok: PpToken) {
        match &tok.kind {
            TokenKind::Frames(names) => {
                let here = FrameFile::of(&tok);
                for frame in names {
                    let at = FileSpan {
                        file: tok.span.file,
                        span: frame.span,
                    };
                    match &mut run.frames {
                        FrameMacros::Fteqcc { next } => {
                            let value = *next;
                            *next = next.wrapping_add(1);
                            self.carry_frame(
                                run,
                                (&frame.name, FrameSource::FrameList),
                                value,
                                (at, here),
                            );
                        }
                        FrameMacros::Vanilla { names, full } => {
                            if names.len() < LIMIT_QCC_MAX_FRAMES {
                                names.push(frame.name.clone());
                            } else if !*full {
                                *full = true;
                                run.report(Code::E0504, "too many frames", at);
                            }
                        }
                    }
                }
                return;
            }
            TokenKind::FrameCommand(command) => {
                let command = command.clone();
                self.frame_command(run, &command, (tok.span, FrameFile::of(&tok)));
                return;
            }
            TokenKind::FrameRef(word) => {
                let value = match &run.frames {
                    FrameMacros::Fteqcc { .. } => {
                        self.expand_frame(run, word, (tok.span, FrameFile::of(&tok)))
                    }
                    FrameMacros::Vanilla { names, .. } => {
                        let index = names.iter().position(|f| f == word);
                        index.map(|i| i32::try_from(i).unwrap_or(i32::MAX))
                    }
                };
                if let Some(value) = value {
                    tok.kind = TokenKind::Float(frame_float(value));
                } else {
                    run.report(
                        Code::E0106,
                        format!("Unknown frame macro ${word}"),
                        tok.span,
                    );
                }
            }
            TokenKind::Name(_)
            | TokenKind::Float(_)
            | TokenKind::Vector(_)
            | TokenKind::String(_)
            | TokenKind::Punct(_) => {}
        }
        // FTEF-14.32, FTEF-14.43: under FTEQCC a token from a file keeps the name and line its
        // messages give.
        if self.dialect.has_fteqcc_extensions() && tok.expansion.is_none() {
            let at = tok.span.span.start;
            let name = Self::fte_file_name(run).to_vec();
            let line = i64::from(self.fte_line(run, tok.span.file, at));
            let delta = line.saturating_sub(i64::from(self.line(tok.span.file, at)));
            if run
                .out
                .places
                .last()
                .is_none_or(|(_, known, by)| *known != name || *by != delta)
            {
                run.out.places.push((run.out.tokens.len(), name, delta));
            }
        }
        run.out.tokens.push(tok);
    }
}

/// A frame number as the float it expands to: `pr_immediate._float = (float)i;`, the integer
/// rounded to the nearest float.
fn frame_float(value: i32) -> f32 {
    qc_lexer::int_to_f32(i64::from(value))
}

/// Parses `name, name, ...)` from `line[start..]`; returns the names and the index after `)`.
fn parse_params(line: &[Token], start: usize) -> Option<(Vec<Vec<u8>>, usize)> {
    let mut params = Vec::new();
    let mut i = start;
    if line
        .get(i)
        .is_some_and(|t| t.kind == TokenKind::Punct(Punct::RParen))
    {
        return Some((params, i.checked_add(1)?));
    }
    loop {
        match &line.get(i)?.kind {
            TokenKind::Name(name) => params.push(name.clone().into_bytes()),
            // FTEF-14.5: the vanilla dialect has no `...` parameter.
            _ => return None,
        }
        i = i.checked_add(1)?;
        match &line.get(i)?.kind {
            TokenKind::Punct(Punct::Comma) => i = i.checked_add(1)?,
            TokenKind::Punct(Punct::RParen) => return Some((params, i.checked_add(1)?)),
            TokenKind::Name(_)
            | TokenKind::Float(_)
            | TokenKind::Vector(_)
            | TokenKind::String(_)
            | TokenKind::Punct(_)
            | TokenKind::FrameRef(_)
            | TokenKind::Frames(_)
            | TokenKind::FrameCommand(_) => return None,
        }
    }
}

/// `bytes` as a QuakeC string literal, the spelling of a string an FTEQCC expansion made
/// (QC-9.16, FTEF-14.31, FTEF-14.74): `"`, `\`, a line break and a carriage return escaped,
/// and a byte of 0x80 or more written as `\x` and its two hex digits, which an FTEQCC string
/// reads back as that byte (FTEF-13.11), so the spelling is UTF-8 and reads back as `bytes`.
fn quote_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().saturating_add(2));
    out.push('"');
    for &b in bytes {
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            0x80..=0xff => _ = write!(out, "\\x{b:02x}"),
            _ => out.push(char::from(b)),
        }
    }
    out.push('"');
    out
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! `cargo xtask engines [--check]`: generates the engine-target database tables of
//! `qc-engines` (P2-04, LANG-6) from the fact sources pinned in
//! `crates/qc-engines/sources.toml`.
//!
//! Each source file is fetched at its pinned commit and checked, with its repository's license
//! file, against the recorded SHA-256, then read once for each module kind it has a table
//! for: a QuakeC source with that table's macros defined (ENGT-2.3, ENGT-2.10), a C source
//! from the array and columns the table names (`c`, ENGT-2.11 to ENGT-2.17). Only facts are
//! extracted (ENGT-2): each builtin's number or engine name, its QuakeC name and its
//! signature, and extension names. No comment text and no code is copied: a QuakeC source's
//! comments are read only to find an extension name that stands alone on a line or follows
//! `Part of`, and that name is all that is kept; a C source's comments are not read. The
//! tables are
//! written to `crates/qc-engines/src/tables.rs`, formatted with `rustfmt`; `--check` writes
//! nothing and fails when the checked-in file differs, which is the regeneration check CI
//! runs. The extraction rules are `docs/spec/engine-targets.md`, ENGT-2 to ENGT-4.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

use serde::Deserialize;

mod c;
mod limits;

use crate::corpus::manifest::Manifest;
use crate::download::{CURL, Net};
use crate::oracles::sha256::hex_digest;

/// The pinned sources, relative to the workspace root.
pub(crate) const SOURCES: &str = "crates/qc-engines/sources.toml";
/// The generated tables, relative to the workspace root.
pub(crate) const TABLES: &str = "crates/qc-engines/src/tables.rs";
/// FTEQW's run-time tables, relative to the workspace root.
const RUN_TIME_TABLES: &str = "crates/qc-builtins/src/fte/table.rs";
/// The corpus manifest whose rerelease pin the rerelease source must match.
const MANIFEST: &str = "corpus/manifest.toml";
/// The corpus source the rerelease pin must agree with.
const RERELEASE_CORPUS_SOURCE: &str = "quake-rerelease-qc";

/// The module kinds a table may be for (PRJ-3.1): server, client and menu QuakeC.
const KINDS: [&str; 3] = ["ssqc", "csqc", "menuqc"];

/// Words before a builtin's type that only mark it deprecated (ENGT-2.5); each may take a
/// parenthesised argument, which is dropped with it.
const MODIFIERS: [&str; 4] = ["DEP", "DEP_CSQC", "FTEDEP", "__deprecated"];

/// `sources.toml`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Sources {
    pub(crate) source: Vec<Pin>,
    /// The files of each engine's map limits (ENGT-5).
    #[serde(default)]
    pub(crate) limit_file: Vec<limits::LimitFile>,
    /// FTEQW's builtin tables as its engine reads them (FTEBI-1).
    pub(crate) run_time: RunTime,
}

/// The builtin tables that an engine reads when it runs a program.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RunTime {
    /// The source whose repository, commit and license the files have.
    source: String,
    /// The macros the engine's standard build defines, of those the tables test.
    defines: BTreeSet<String>,
    tables: Vec<RunTimeTable>,
    /// The extensions that a program can ask about.
    #[serde(default)]
    extensions: Option<Extensions>,
}

/// The file of FTE's extensions.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Extensions {
    path: String,
    sha256: String,
    /// The macros that say what this engine has, of those the list tests.
    defines: BTreeSet<String>,
}

/// One of the tables of a [`RunTime`].
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RunTimeTable {
    /// The constant it is written as.
    name: String,
    path: String,
    sha256: String,
    /// The columns of a row that are numbers.
    numbers: usize,
}

impl RunTime {
    /// The generated module of the tables, fetched at the pin of `pins` they belong to.
    fn generate(&self, root: &Path, pins: &[Pin], net: &dyn Net) -> Result<String, String> {
        let pin = pins
            .iter()
            .find(|p| p.id == self.source)
            .ok_or_else(|| format!("{SOURCES}: no source {:?}", self.source))?;
        let mut read = Vec::new();
        for table in &self.tables {
            let text = fetch(net, pin, &table.path, &table.sha256)?;
            let rows = c::run_time::rows(&text, &self.defines, table.numbers)
                .map_err(|e| format!("{}: {e}", table.path))?;
            read.push((table.name.as_str(), table.path.as_str(), rows));
        }
        let extensions = match &self.extensions {
            Some(list) => {
                let text = fetch(net, pin, &list.path, &list.sha256)?;
                let read = c::run_time::extensions(&text, &list.defines)
                    .map_err(|e| format!("{}: {e}", list.path))?;
                Some((list.path.as_str(), read))
            }
            None => None,
        };
        rustfmt(
            root,
            &c::run_time::render(&read, extensions.as_ref(), &pin.commit)?,
        )
    }
}

/// One pinned source file.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Pin {
    pub(crate) id: String,
    pub(crate) repo: String,
    pub(crate) commit: String,
    pub(crate) path: String,
    pub(crate) sha256: String,
    pub(crate) license: String,
    pub(crate) license_file: String,
    pub(crate) license_sha256: String,
    /// The release the pinned commit is, or is nearest (ENGT-1.6).
    #[serde(default)]
    pub(crate) release: Option<String>,
    pub(crate) tables: Vec<Table>,
}

/// One reading of a source file: the module kind its builtins are for and, for a QuakeC
/// source, the macros defined before it is read (ENGT-2.3, ENGT-2.10), or, for a C source,
/// the array it reads and that array's columns (ENGT-2.13 to ENGT-2.17).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Table {
    pub(crate) kind: String,
    #[serde(default)]
    pub(crate) defines: Option<Vec<String>>,
    /// The C array whose initialiser lists the builtins.
    #[serde(default)]
    pub(crate) array: Option<String>,
    /// The functions that stand for no builtin, such as `PF_Fixme`.
    #[serde(default)]
    pub(crate) absent: Vec<String>,
    /// The column of a row's name; without it the array is positional (ENGT-2.14).
    #[serde(default)]
    pub(crate) name: Option<usize>,
    /// The column of a row's function for this module kind.
    #[serde(default)]
    pub(crate) function: Option<usize>,
    /// The column of a row's builtin number.
    #[serde(default)]
    pub(crate) number: Option<usize>,
    /// The column of a row's type string.
    #[serde(default)]
    pub(crate) signature: Option<usize>,
    /// The column of a row's extension name.
    #[serde(default)]
    pub(crate) extension: Option<usize>,
    /// The column of a name patch's target statement (ENGT-2.16).
    #[serde(default)]
    pub(crate) target: Option<usize>,
    /// The earlier source whose table of this kind the patches' targets are looked up in.
    #[serde(default)]
    pub(crate) target_of: Option<String>,
    /// The C array whose rows list the extension names (ENGT-2.17).
    #[serde(default)]
    pub(crate) extension_array: Option<String>,
}

impl Table {
    /// Whether any column of a C reading is set.
    fn has_c_columns(&self) -> bool {
        self.array.is_some()
            || !self.absent.is_empty()
            || self.name.is_some()
            || self.function.is_some()
            || self.number.is_some()
            || self.signature.is_some()
            || self.extension.is_some()
            || self.target.is_some()
            || self.target_of.is_some()
            || self.extension_array.is_some()
    }
}

impl Pin {
    fn url(&self, path: &str) -> String {
        format!(
            "https://raw.githubusercontent.com/{}/{}/{path}",
            self.repo, self.commit
        )
    }
}

/// How a progs names a builtin to the engine (ENGT-2.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    /// `#N`, with `N` at least 1.
    Number(u32),
    /// `#0:NAME`: looked up by name.
    Name(String),
}

/// One builtin a source declares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    pub(crate) key: Key,
    pub(crate) name: String,
    pub(crate) signature: String,
    pub(crate) extensions: Vec<String>,
}

/// The facts of one source file.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Facts {
    pub(crate) builtins: Vec<Item>,
    pub(crate) extensions: Vec<String>,
}

/// `cargo xtask engines [--check]`.
#[derive(clap::Parser, Debug)]
pub(crate) struct Args {
    /// Check the tables instead of writing them.
    #[arg(long)]
    check: bool,
}

pub(crate) fn main(root: &Path, args: &Args) -> Result<bool, String> {
    run(root, args.check, &CURL)
}

fn run(root: &Path, check: bool, net: &dyn Net) -> Result<bool, String> {
    let Sources {
        source: pins,
        limit_file: limit_files,
        run_time,
    } = load(root)?;
    agree_with_corpus(root, &pins)?;
    let mut all: Vec<(Pin, Vec<(String, Facts)>)> = Vec::new();
    for pin in &pins {
        let text = fetch(net, pin, &pin.path, &pin.sha256)?;
        fetch(net, pin, &pin.license_file, &pin.license_sha256)?;
        let mut tables = Vec::new();
        for table in &pin.tables {
            let facts = match &table.defines {
                Some(defines) => extract(&text, defines),
                None => {
                    let targets = table.target_of.as_ref().and_then(|id| {
                        all.iter()
                            .filter(|(p, _)| &p.id == id)
                            .flat_map(|(_, t)| t)
                            .find(|(kind, _)| *kind == table.kind)
                            .map(|(_, facts)| facts)
                    });
                    c::extract(&text, table, targets)
                }
            }
            .map_err(|e| format!("{} {}: {e}", pin.id, table.kind))?;
            tables.push((table.kind.clone(), facts));
        }
        all.push((pin.clone(), tables));
    }
    let mut read = Vec::new();
    for file in &limit_files {
        let pin = pins
            .iter()
            .find(|p| p.id == file.source)
            .ok_or_else(|| format!("{SOURCES}: no source {:?}", file.source))?;
        let text = fetch(net, pin, &file.path, &file.sha256)?;
        read.push((file.clone(), limits::read(file, &text)?));
    }
    let files = [
        (TABLES, rustfmt(root, &render(&all, &read))?),
        (RUN_TIME_TABLES, run_time.generate(root, &pins, net)?),
    ];
    let mut ok = true;
    for (name, tables) in files {
        ok &= written(root, name, &tables, check)?;
    }
    Ok(ok)
}

/// Writes `tables` as the file `name`, or with `check` says whether it is what the file holds.
fn written(root: &Path, name: &str, tables: &str, check: bool) -> Result<bool, String> {
    let path = root.join(name);
    if check {
        let current = fs::read_to_string(&path).map_err(|e| format!("{name}: {e}"))?;
        if current == tables {
            eprintln!("engines: {name} matches its sources");
            return Ok(true);
        }
        eprintln!("engines: {name} differs from what its sources give; run cargo xtask engines");
        return Ok(false);
    }
    fs::write(&path, tables).map_err(|e| format!("{name}: {e}"))?;
    eprintln!("engines: wrote {name}");
    Ok(true)
}

/// Reads `sources.toml`. Each source has at least one table, each for a module kind of
/// [`KINDS`] and no kind twice (ENGT-2.10); a table of a QuakeC source gives its `defines` and
/// no C column, and a table of a C source its `array` and no `defines`, with a name patch's
/// `target` looked up in an earlier source (ENGT-2.11, ENGT-2.16).
pub(crate) fn load(root: &Path) -> Result<Sources, String> {
    let text = fs::read_to_string(root.join(SOURCES)).map_err(|e| format!("{SOURCES}: {e}"))?;
    let sources: Sources = toml::from_str(&text).map_err(|e| format!("{SOURCES}: {e}"))?;
    for (index, pin) in sources.source.iter().enumerate() {
        let earlier = sources.source.get(..index).unwrap_or_default();
        for table in &pin.tables {
            check_table(pin, table, earlier)?;
        }
        if pin.tables.is_empty() {
            return Err(format!("{SOURCES}: {} has no table", pin.id));
        }
        let mut seen = BTreeSet::new();
        for table in &pin.tables {
            if !KINDS.contains(&table.kind.as_str()) {
                return Err(format!(
                    "{SOURCES}: {} has a table of unknown kind {:?}",
                    pin.id, table.kind
                ));
            }
            if !seen.insert(table.kind.as_str()) {
                return Err(format!(
                    "{SOURCES}: {} has two {} tables",
                    pin.id, table.kind
                ));
            }
        }
    }
    for file in &sources.limit_file {
        limits::check(file, &sources.source).map_err(|e| format!("{SOURCES}: {e}"))?;
    }
    Ok(sources)
}

/// Checks that a table's fields suit its source's language (ENGT-2.11, ENGT-2.16).
fn check_table(pin: &Pin, table: &Table, earlier: &[Pin]) -> Result<(), String> {
    let what = format!("{SOURCES}: {} {}", pin.id, table.kind);
    if Path::new(&pin.path).extension().is_some_and(|e| e == "qc") {
        if table.defines.is_none() {
            return Err(format!("{what}: a QuakeC source's table needs defines"));
        }
        if table.has_c_columns() {
            return Err(format!("{what}: a QuakeC source's table has no C columns"));
        }
        return Ok(());
    }
    if !Path::new(&pin.path).extension().is_some_and(|e| e == "c") {
        return Err(format!("{what}: {} is neither QuakeC nor C", pin.path));
    }
    if table.defines.is_some() {
        return Err(format!("{what}: a C source's table has no defines"));
    }
    if table.array.is_none() {
        return Err(format!("{what}: a C source's table needs an array"));
    }
    if table.target.is_some() || table.target_of.is_some() {
        let found = table.target_of.as_ref().is_some_and(|id| {
            earlier
                .iter()
                .any(|p| &p.id == id && p.tables.iter().any(|t| t.kind == table.kind))
        });
        if table.target.is_none() || table.name.is_none() || table.number.is_none() || !found {
            return Err(format!(
                "{what}: name patches need name, number and target columns and a \
                 target_of naming an earlier source with a {} table",
                table.kind
            ));
        }
    }
    Ok(())
}

/// The rerelease pin must be the corpus manifest's (ENGT-1.3).
fn agree_with_corpus(root: &Path, pins: &[Pin]) -> Result<(), String> {
    let manifest = Manifest::load(&root.join(MANIFEST))?;
    let corpus = manifest
        .source(RERELEASE_CORPUS_SOURCE)
        .ok_or_else(|| format!("{MANIFEST} has no source {RERELEASE_CORPUS_SOURCE}"))?;
    let pin = pins
        .iter()
        .find(|p| corpus.url.ends_with(&format!("/{}", p.repo)))
        .ok_or_else(|| format!("{SOURCES} has no source from {}", corpus.url))?;
    let same = pin.commit == corpus.commit
        && corpus.checksums.get(&pin.path) == Some(&pin.sha256)
        && corpus.checksums.get(&pin.license_file) == Some(&pin.license_sha256);
    if same {
        Ok(())
    } else {
        Err(format!(
            "{SOURCES}: {} does not match {RERELEASE_CORPUS_SOURCE} in {MANIFEST}",
            pin.id
        ))
    }
}

fn fetch(net: &dyn Net, pin: &Pin, path: &str, sha256: &str) -> Result<String, String> {
    let url = pin.url(path);
    let bytes = net.get(&url)?;
    let got = hex_digest(&bytes);
    if got != sha256 {
        return Err(format!("{url}: SHA-256 is {got}, expected {sha256}"));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Splits one physical line into its code and its comment text, carrying whether a `/*`
/// comment is open across lines. String literals stay in the code.
fn split_line(line: &str, in_block: &mut bool) -> (String, String) {
    let mut code = String::new();
    let mut comment = String::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if *in_block {
            if c == '*' && chars.peek() == Some(&'/') {
                chars.next();
                *in_block = false;
                code.push(' ');
            } else {
                comment.push(c);
            }
            continue;
        }
        match (c, chars.peek()) {
            ('/', Some('/')) => {
                chars.next();
                comment.extend(chars.by_ref());
                break;
            }
            ('/', Some('*')) => {
                chars.next();
                *in_block = true;
            }
            ('"', _) => {
                code.push(c);
                while let Some(s) = chars.next() {
                    code.push(s);
                    if s == '\\' {
                        if let Some(escaped) = chars.next() {
                            code.push(escaped);
                        }
                    } else if s == '"' {
                        break;
                    }
                }
            }
            _ => code.push(c),
        }
    }
    (code, comment)
}

/// Whether `word` has the shape of an extension name: upper-case letters, digits and
/// underscores, with an underscore after a leading letter (ENGT-2.6).
pub(crate) fn is_extension_name(word: &str) -> bool {
    let mut chars = word.chars();
    chars.next().is_some_and(|c| c.is_ascii_uppercase())
        && word.contains('_')
        && !word.ends_with('_')
        && word
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// The names after `Part of` in a comment (ENGT-2.7).
fn part_of(comment: &str) -> Vec<String> {
    let Some((_, rest)) = comment.split_once("Part of ") else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for word in rest.split(',') {
        let word = word.trim();
        let (word, last) = match word.split_once(|c: char| c.is_whitespace() || c == '.') {
            Some((first, _)) => (first, true),
            None => (word, false),
        };
        let name_like = !word.is_empty()
            && word.chars().any(|c| c.is_ascii_uppercase())
            && word
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_' || c == '?');
        if !name_like {
            break;
        }
        names.push(word.to_owned());
        if last {
            break;
        }
    }
    names
}

/// Evaluates a `#if` expression over the defined macros (ENGT-2.3).
fn eval(expr: &str, defined: &BTreeSet<String>) -> Result<bool, String> {
    let tokens = tokenize(expr)?;
    let mut p = Cond {
        tokens: &tokens,
        at: 0,
        defined,
    };
    let value = p.or()?;
    if p.at == tokens.len() {
        Ok(value)
    } else {
        Err(format!("cannot read #if {expr}"))
    }
}

fn tokenize(expr: &str) -> Result<Vec<String>, String> {
    let mut tokens = Vec::new();
    let mut chars = expr.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
        } else if c.is_ascii_alphanumeric() || c == '_' {
            let mut word = String::new();
            while let Some(&w) = chars
                .peek()
                .filter(|w| w.is_ascii_alphanumeric() || **w == '_')
            {
                word.push(w);
                chars.next();
            }
            tokens.push(word);
        } else if c == '&' || c == '|' {
            chars.next();
            if chars.next() != Some(c) {
                return Err(format!("cannot read #if {expr}"));
            }
            tokens.push(format!("{c}{c}"));
        } else if matches!(c, '!' | '(' | ')') {
            chars.next();
            tokens.push(c.to_string());
        } else {
            return Err(format!("cannot read #if {expr}"));
        }
    }
    Ok(tokens)
}

struct Cond<'a> {
    tokens: &'a [String],
    at: usize,
    defined: &'a BTreeSet<String>,
}

impl Cond<'_> {
    fn peek(&self) -> Option<&str> {
        self.tokens.get(self.at).map(String::as_str)
    }

    fn take(&mut self) -> Result<&str, String> {
        let token = self
            .tokens
            .get(self.at)
            .map(String::as_str)
            .ok_or("#if ends early")?;
        self.at = self.at.saturating_add(1);
        Ok(token)
    }

    fn expect(&mut self, want: &str) -> Result<(), String> {
        let got = self.take()?;
        if got == want {
            Ok(())
        } else {
            Err(format!("#if: expected {want}, found {got}"))
        }
    }

    fn or(&mut self) -> Result<bool, String> {
        let mut value = self.and()?;
        while self.peek() == Some("||") {
            self.at = self.at.saturating_add(1);
            value |= self.and()?;
        }
        Ok(value)
    }

    fn and(&mut self) -> Result<bool, String> {
        let mut value = self.unary()?;
        while self.peek() == Some("&&") {
            self.at = self.at.saturating_add(1);
            value &= self.unary()?;
        }
        Ok(value)
    }

    fn unary(&mut self) -> Result<bool, String> {
        match self.take()? {
            "!" => Ok(!self.unary()?),
            "(" => {
                let value = self.or()?;
                self.expect(")")?;
                Ok(value)
            }
            "defined" => {
                let paren = self.peek() == Some("(");
                if paren {
                    self.at = self.at.saturating_add(1);
                }
                let name = self.take()?.to_owned();
                if paren {
                    self.expect(")")?;
                }
                Ok(self.defined.contains(&name))
            }
            word if word.chars().all(|c| c.is_ascii_digit()) => Ok(word != "0"),
            word => Err(format!("#if: cannot read {word}")),
        }
    }
}

/// Where the code read so far ends its statements (ENGT-2.9): at a `;` outside a string
/// literal, or at a `}` outside parentheses that closes the statement's outermost brace, so a
/// function body with no `;` after it still ends.
#[derive(Default)]
struct Statements {
    parens: usize,
    braces: usize,
    in_string: bool,
    escaped: bool,
}

impl Statements {
    /// Appends `code` to `pending` and returns the statements it completes, leaving the
    /// unfinished rest in `pending`.
    fn feed(&mut self, code: &str, pending: &mut String) -> Vec<String> {
        let mut done = Vec::new();
        self.in_string = false;
        self.escaped = false;
        for c in code.chars() {
            if self.in_string {
                pending.push(c);
                if self.escaped {
                    self.escaped = false;
                } else if c == '\\' {
                    self.escaped = true;
                } else if c == '"' {
                    self.in_string = false;
                }
                continue;
            }
            match c {
                ';' => {
                    done.push(std::mem::take(pending));
                    continue;
                }
                '"' => self.in_string = true,
                '(' => self.parens = self.parens.saturating_add(1),
                ')' => self.parens = self.parens.saturating_sub(1),
                '{' if self.parens == 0 => self.braces = self.braces.saturating_add(1),
                '}' if self.parens == 0 && self.braces > 0 => {
                    self.braces = self.braces.saturating_sub(1);
                    if self.braces == 0 {
                        pending.push(c);
                        done.push(std::mem::take(pending));
                        continue;
                    }
                }
                _ => {}
            }
            pending.push(c);
        }
        done
    }

    /// Whether a statement is unfinished: some text is pending, or a brace or parenthesis is
    /// open.
    fn open(&self, pending: &str) -> bool {
        !pending.trim().is_empty() || self.braces > 0 || self.parens > 0
    }
}

/// One open conditional block.
struct Block {
    /// Whether the lines around the block are read.
    outer: bool,
    /// Whether the current branch is read.
    active: bool,
}

/// Extracts the facts of one source file, read with `defines` defined (ENGT-2).
pub(crate) fn extract(text: &str, defines: &[String]) -> Result<Facts, String> {
    let mut defined: BTreeSet<String> = defines.iter().cloned().collect();
    let mut facts = Facts::default();
    let mut blocks: Vec<Block> = Vec::new();
    let mut in_block = false;
    let mut pending = String::new();
    let mut statements = Statements::default();
    let mut heading: Option<String> = None;
    for (index, line) in text.lines().enumerate() {
        let number = index.saturating_add(1);
        let (code, comment) = split_line(line, &mut in_block);
        let active = blocks.last().is_none_or(|b| b.active);
        let trimmed = code.trim();
        if let Some(directive) = trimmed.strip_prefix('#') {
            directive_line(directive, &mut blocks, active, &mut defined, &mut facts)
                .map_err(|e| format!("line {number}: {e}"))?;
            continue;
        }
        if !active {
            continue;
        }
        let note = comment.trim();
        if trimmed.is_empty() && !statements.open(&pending) && is_extension_name(note) {
            if !facts.extensions.iter().any(|e| e == note) {
                facts.extensions.push(note.to_owned());
            }
            heading = Some(note.to_owned());
            continue;
        }
        pending.push(' ');
        for statement in statements.feed(&code, &mut pending) {
            if let Some(item) = builtin(&statement, &comment, heading.as_ref())
                .map_err(|e| format!("line {number}: {e}"))?
                && !facts.builtins.iter().any(|b| b.key == item.key)
            {
                facts.builtins.push(item);
            }
        }
    }
    if !blocks.is_empty() {
        return Err("a conditional block has no #endif".to_owned());
    }
    Ok(facts)
}

fn directive_line(
    directive: &str,
    blocks: &mut Vec<Block>,
    active: bool,
    defined: &mut BTreeSet<String>,
    facts: &mut Facts,
) -> Result<(), String> {
    let directive = directive.trim();
    let (word, rest) = directive
        .split_once(char::is_whitespace)
        .unwrap_or((directive, ""));
    let rest = rest.trim();
    match word {
        "ifdef" | "ifndef" | "if" => {
            let value = match word {
                "ifdef" => defined.contains(rest),
                "ifndef" => !defined.contains(rest),
                _ => active && eval(rest, defined)?,
            };
            blocks.push(Block {
                outer: active,
                active: active && value,
            });
        }
        "else" => {
            let block = blocks.last_mut().ok_or("#else without #if")?;
            block.active = block.outer && !block.active;
        }
        "endif" => {
            blocks.pop().ok_or("#endif without #if")?;
        }
        "define" if active => {
            let (name, body) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            let (name, params) = name.split_once('(').unwrap_or((name, ""));
            if body.trim().is_empty()
                && params.is_empty()
                && is_extension_name(name)
                && !facts.extensions.iter().any(|e| e == name)
            {
                facts.extensions.push(name.to_owned());
            }
            defined.insert(name.to_owned());
        }
        "undef" if active => {
            defined.remove(rest);
        }
        "define" | "undef" | "pragma" => {}
        _ => return Err(format!("unknown directive #{word}")),
    }
    Ok(())
}

/// Reads one statement as a builtin declaration, `TYPE NAME = #N` or `TYPE NAME = #0:NAME`
/// (ENGT-2.4); any other statement is `None`.
fn builtin(
    statement: &str,
    comment: &str,
    heading: Option<&String>,
) -> Result<Option<Item>, String> {
    let statement = statement.split_whitespace().collect::<Vec<_>>().join(" ");
    let Some((lhs, rhs)) = statement.rsplit_once('=') else {
        return Ok(None);
    };
    let Some(target) = rhs.trim().strip_prefix('#') else {
        return Ok(None);
    };
    let (digits, alias) = match target.split_once(':') {
        Some((digits, alias)) => (digits.trim(), Some(alias.trim())),
        None => (target.trim(), None),
    };
    let number: u32 = digits
        .parse()
        .map_err(|_| format!("bad builtin number in {statement}"))?;
    let key = match (number, alias) {
        (0, Some(alias)) if is_word(alias) => Key::Name(alias.to_owned()),
        (n, None) if n > 0 => Key::Number(n),
        _ => return Err(format!("bad builtin in {statement}")),
    };
    let (name, signature) = name_and_signature(strip_modifiers(lhs.trim()))
        .ok_or_else(|| format!("cannot read the builtin {statement}"))?;
    let mut extensions = part_of(comment);
    if extensions.is_empty() {
        extensions.extend(heading.cloned());
    }
    Ok(Some(Item {
        key,
        name,
        signature,
        extensions,
    }))
}

/// Splits a declaration into its name and its function type, in either form QuakeC compilers
/// accept: `float(string s) strlen` or `float strlen(string s)`, both giving the signature
/// `float(string s)` (ENGT-2.4).
fn name_and_signature(lhs: &str) -> Option<(String, String)> {
    let (head, name) = split_trailing_word(lhs);
    if is_word(name) {
        let signature = head.trim();
        return signature
            .ends_with(')')
            .then(|| (name.to_owned(), signature.to_owned()))
            .filter(|(_, s)| !s.contains('\u{fffd}'));
    }
    let params = lhs.strip_suffix(')')?;
    let mut depth = 1_usize;
    let mut open = None;
    for (i, c) in params.char_indices().rev() {
        match c {
            ')' => depth = depth.saturating_add(1),
            '(' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    open = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let (before, group) = lhs.split_at(open?);
    let (ret, name) = split_trailing_word(before.trim_end());
    let ret = ret.trim();
    if !is_word(name) || ret.is_empty() || group.contains('\u{fffd}') || ret.contains('\u{fffd}') {
        return None;
    }
    Some((name.to_owned(), format!("{ret}{group}")))
}

/// `text` split before its trailing identifier characters.
fn split_trailing_word(text: &str) -> (&str, &str) {
    let split = text
        .char_indices()
        .rev()
        .find(|(_, c)| !(c.is_ascii_alphanumeric() || *c == '_'))
        .map_or(0, |(i, c)| i.saturating_add(c.len_utf8()));
    text.split_at(split)
}

pub(crate) fn is_word(word: &str) -> bool {
    word.chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && word.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Drops the deprecation markers before a builtin's type (ENGT-2.5).
fn strip_modifiers(mut lhs: &str) -> &str {
    loop {
        let word_end = lhs
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(lhs.len());
        let (word, rest) = lhs.split_at(word_end);
        if !MODIFIERS.contains(&word) {
            return lhs;
        }
        let rest = rest.trim_start();
        lhs = match rest.strip_prefix('(') {
            Some(inner) => skip_group(inner).trim_start(),
            None => rest,
        };
    }
}

/// The text after the `)` that closes a group whose `(` has been read, skipping strings.
fn skip_group(text: &str) -> &str {
    let mut depth = 1_usize;
    let mut in_string = false;
    for (i, c) in text.char_indices() {
        match c {
            '"' => in_string = !in_string,
            '(' if !in_string => depth = depth.saturating_add(1),
            ')' if !in_string => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return text.get(i.saturating_add(1)..).unwrap_or("");
                }
            }
            _ => {}
        }
    }
    ""
}

/// The Rust constant each source's tables are written to.
fn const_name(id: &str) -> String {
    id.to_ascii_uppercase().replace('-', "_")
}

/// Writes the tables as Rust source (before `rustfmt`): for each source, one builtin table
/// and one extension list per module kind it is read for.
pub(crate) fn render(
    all: &[(Pin, Vec<(String, Facts)>)],
    read: &[(limits::LimitFile, limits::FileFacts)],
) -> String {
    let mut out = String::new();
    out.push_str(
        "// SPDX-License-Identifier: GPL-3.0-or-later\n\n\
         //! The engine-target database tables, generated by `cargo xtask engines` from the fact\n\
         //! sources pinned in `crates/qc-engines/sources.toml`; do not edit. Only facts are\n\
         //! extracted: builtin numbers, engine names, QuakeC names and signatures, and extension\n\
         //! names (ENGT-2), and each engine's map and model limits (ENGT-5). ADR-0015 and ADR-0016 record\n\
         //! the legal basis.\n\n\
         use crate::limits::{Applies, Bsp2, LimitFact, MapLimit, Past};\n\
         use crate::model_limits::{ModelLimit, ModelLimitFact};\n\
         use crate::{Builtin, BuiltinKey, Source};\n\n",
    );
    out.push_str("/// The pinned sources, with the SHA-256 of each file (ENGT-1).\n");
    out.push_str("pub const SOURCES: &[Source] = &[\n");
    for (pin, _) in all {
        _ = writeln!(
            out,
            "Source {{ id: {:?}, repo: {:?}, commit: {:?}, path: {:?}, sha256: {:?}, \
             license: {:?}, license_file: {:?}, license_sha256: {:?}, release: {:?} }},",
            pin.id,
            pin.repo,
            pin.commit,
            pin.path,
            pin.sha256,
            pin.license,
            pin.license_file,
            pin.license_sha256,
            pin.release
        );
    }
    out.push_str("];\n\n");
    out.push_str(
        "/// The pinned files of the engines' map limits, with the SHA-256 of each (ENGT-5.1).\n",
    );
    out.push_str("pub const LIMIT_SOURCES: &[Source] = &[\n");
    for (file, _) in read {
        if let Some((pin, _)) = all.iter().find(|(p, _)| p.id == file.source) {
            _ = writeln!(
                out,
                "Source {{ id: {:?}, repo: {:?}, commit: {:?}, path: {:?}, sha256: {:?}, \
                 license: {:?}, license_file: {:?}, license_sha256: {:?}, release: {:?} }},",
                pin.id,
                pin.repo,
                pin.commit,
                file.path,
                file.sha256,
                pin.license,
                pin.license_file,
                pin.license_sha256,
                pin.release
            );
        }
    }
    out.push_str("];\n\n");
    for (pin, tables) in all {
        for (kind, facts) in tables {
            render_table(&mut out, pin, kind, facts);
        }
    }
    limits::render(&mut out, read);
    out
}

/// Writes one table of [`render`].
fn render_table(out: &mut String, pin: &Pin, kind: &str, facts: &Facts) {
    let name = format!("{}_{}", const_name(&pin.id), const_name(kind));
    _ = writeln!(
        out,
        "/// The {kind} builtins of `{}`, `{}` (ENGT-2), in file order.\n\
         pub(crate) const {name}_BUILTINS: &[Builtin] = &[",
        pin.id, pin.path
    );
    for item in &facts.builtins {
        let key = match &item.key {
            Key::Number(n) => format!("BuiltinKey::Number({n})"),
            Key::Name(alias) => format!("BuiltinKey::Name({alias:?})"),
        };
        _ = writeln!(
            out,
            "Builtin {{ key: {key}, name: {:?}, signature: {:?}, extensions: &{:?} }},",
            item.name, item.signature, item.extensions
        );
    }
    out.push_str("];\n\n");
    // A C reading lists extension names only from its `extension_array` (ENGT-2.17).
    let lists_extensions = pin
        .tables
        .iter()
        .find(|t| t.kind == kind)
        .is_none_or(|t| t.defines.is_some() || t.extension_array.is_some());
    if lists_extensions {
        _ = writeln!(
            out,
            "/// The {kind} extension names of `{}` (ENGT-2.6, ENGT-2.17), in file order.\n\
             pub(crate) const {name}_EXTENSIONS: &[&str] = &{:?};\n",
            pin.id, facts.extensions
        );
    }
}

/// Formats `source` with the workspace's `rustfmt` settings.
fn rustfmt(root: &Path, source: &str) -> Result<String, String> {
    let mut child = Command::new("rustfmt")
        .args(["--edition", "2024", "--emit", "stdout"])
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot run rustfmt: {e}"))?;
    child
        .stdin
        .take()
        .ok_or("rustfmt has no stdin")?
        .write_all(source.as_bytes())
        .map_err(|e| format!("rustfmt: {e}"))?;
    let output = child
        .wait_with_output()
        .map_err(|e| format!("rustfmt: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "rustfmt: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    String::from_utf8(output.stdout).map_err(|e| format!("rustfmt: {e}"))
}

#[cfg(test)]
mod tests;

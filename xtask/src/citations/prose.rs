// SPDX-License-Identifier: GPL-3.0-or-later

//! The citations in a file's prose: a Rust file's comments, or a document.

use super::c;

/// What a name of an upstream's starts with, up to its underscore.
const PREFIXES: [&str; 53] = [
    "AAS", "BSP", "CL", "COM", "Cache", "Chase", "Cmd", "Con", "Cvar", "D", "Draw", "ED", "EmitTo",
    "FS", "Fog", "GL", "Hash", "Host", "Hunk", "IN", "Info", "Inv", "Key", "M", "MIDI", "MSG",
    "Master", "Mod", "NET", "Netchan", "PF", "PM", "PR", "Pmove", "Q", "QCC", "R", "S", "SB",
    "SCR", "SND", "SNDDMA", "SV", "SZ", "Sbar", "Sky", "Sys", "TP", "TexMgr", "V", "VID", "Z",
    "Datagram",
];
const PORTED_FROM: &str = "Ported from ";
const COMMIT_LEN: usize = 40;
/// What a name of an example in QuakeC is shorter than.
const EXAMPLE_LEN: usize = 4;
/// The longer names the examples in QuakeC use.
const EXAMPLE_WORDS: [&str; 5] = ["TEMP", "index", "local", "member", "sarr"];
/// The fewest characters of a statement worth looking for.
const STATEMENT_LEN: usize = 6;

/// Whether `text` is a commit's whole hash.
pub(super) fn is_commit(text: &str) -> bool {
    text.len() == COMMIT_LEN
        && text
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

/// The spans between pairs of backticks in `text`.
pub(super) fn backticked(text: &str) -> impl Iterator<Item = &str> {
    text.split('`').skip(1).step_by(2)
}

/// A part of a paragraph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part<'t> {
    /// The text between two spans of code.
    Gap(&'t str),
    /// A span of code: what is between two runs of as many backticks.
    Code(&'t str),
    /// Backticks that no run of as many follows. What is after them is read as text.
    Unpaired(&'t str),
}

/// The parts of `text`, by the rule of Markdown's code spans.
fn parts(text: &str) -> Vec<Part<'_>> {
    let mut parts = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find('`') {
        let (gap, ticked) = rest.split_at(at);
        parts.push(Part::Gap(gap));
        if gap.ends_with('\\')
            && let Some(after) = ticked.strip_prefix('`')
        {
            // An escaped backtick is a character of the text.
            rest = after;
            continue;
        }
        let after = ticked.trim_start_matches('`');
        let (run, _) = ticked.split_at(ticked.len().saturating_sub(after.len()));
        let Some((code, next)) = closed(after, run.len()) else {
            parts.push(Part::Unpaired(run));
            rest = after;
            continue;
        };
        // One space inside each end lets the code start or end with a backtick.
        let inner = code
            .strip_prefix(' ')
            .and_then(|code| code.strip_suffix(' '));
        parts.push(Part::Code(inner.unwrap_or(code)));
        rest = next;
    }
    parts.push(Part::Gap(rest));
    parts
}

/// `text` before and after its first run of exactly `ticks` backticks.
fn closed(text: &str, ticks: usize) -> Option<(&str, &str)> {
    let mut from = 0_usize;
    loop {
        let start = from.saturating_add(text.get(from..)?.find('`')?);
        let after = text.get(start..)?.trim_start_matches('`');
        let end = text.len().saturating_sub(after.len());
        if end.saturating_sub(start) == ticks {
            return Some((text.get(..start)?, after));
        }
        from = end;
    }
}

/// A paragraph: its text and the line it starts at.
struct Paragraph {
    line: usize,
    text: String,
}

/// A file's prose.
pub(super) struct Prose {
    path: String,
    paragraphs: Vec<Paragraph>,
}

/// What a citation says of a name and the file beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Asks {
    /// The file defines it: `` `pr_edict.c`, `ED_NewString` ``.
    Definition,
    /// The file has it, if only to call it: `` `ED_NewString` in `pr_edict.c` ``.
    Mention,
}

/// One thing the prose cites, at `place`, its file and line.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Cited<'t> {
    /// A `Ported from` line.
    Ported {
        place: String,
        repo: &'t str,
        commit: &'t str,
        path: &'t str,
        functions: Vec<&'t str>,
    },
    /// A name after the file it is in.
    InFile {
        place: String,
        file: &'t str,
        name: &'t str,
        asks: Asks,
    },
    /// A name spelled as an upstream's; one that ends in `*` is the start of several.
    Name { place: String, name: &'t str },
    /// A backtick with no pair, which would hide what follows it.
    Unpaired { place: String },
    /// The statements of a quotation.
    Quote {
        place: String,
        statements: Vec<&'t str>,
    },
}

impl<'t> Cited<'t> {
    pub(super) fn place(&self) -> &str {
        match self {
            Self::Ported { place, .. }
            | Self::InFile { place, .. }
            | Self::Name { place, .. }
            | Self::Unpaired { place }
            | Self::Quote { place, .. } => place,
        }
    }

    pub(super) const fn rule(&self) -> &'static str {
        match self {
            Self::Ported { .. } => "C1",
            Self::InFile { .. } => "C2",
            Self::Name { .. } => "C3",
            Self::Quote { .. } => "C4",
            Self::Unpaired { .. } => "C5",
        }
    }

    /// The words to look for in the sources.
    pub(super) fn words(&self) -> Vec<&'t str> {
        match self {
            Self::Ported { .. } | Self::InFile { .. } | Self::Unpaired { .. } => Vec::new(),
            Self::Name { name, .. } => vec![name],
            Self::Quote { statements, .. } => statements.iter().flat_map(|s| c::words(s)).collect(),
        }
    }
}

impl Prose {
    /// The prose of the file `path`, whose text `read` gives; `None` for a file that has none.
    pub(super) fn of(
        path: &str,
        read: impl FnOnce() -> Result<String, String>,
    ) -> Result<Option<Self>, String> {
        let mut paragraphs = Vec::new();
        if path.ends_with(".rs") {
            let text = read()?;
            gather(&mut paragraphs, unfenced(text.lines().map(comment)));
        } else if path.ends_with(".md") {
            // A table's row writes `|` as `\|`.
            let text = read()?.replace("\\|", "|");
            gather(&mut paragraphs, unfenced(text.lines().map(Some)));
        } else if path.ends_with(".tsv") || path.ends_with(".yaml") {
            let text = read()?;
            gather(&mut paragraphs, text.lines().map(Some));
        } else {
            return Ok(None);
        }
        Ok(Some(Self {
            path: path.to_owned(),
            paragraphs,
        }))
    }

    /// Adds what the prose cites to `found`.
    pub(super) fn cited<'t>(&'t self, found: &mut Vec<Cited<'t>>) {
        for paragraph in &self.paragraphs {
            for (number, line) in paragraph.text.lines().enumerate() {
                if self.path.ends_with(".rs")
                    && let Some(ported) = ported(line)
                {
                    let (repo, commit, path, functions) = ported;
                    found.push(Cited::Ported {
                        place: self.place(paragraph.line.saturating_add(number)),
                        repo,
                        commit,
                        path,
                        functions,
                    });
                }
            }
            self.spans(paragraph, found);
        }
    }

    /// The citations in the paragraph's backticks.
    fn spans<'t>(&self, paragraph: &'t Paragraph, found: &mut Vec<Cited<'t>>) {
        // The file named last, while only names follow it, and those names. A name before "of" or
        // "in" and a file belongs to that file: "`a.c` and `F` of `b.c`".
        let mut file: Option<&str> = None;
        let mut names: Vec<(String, &str)> = Vec::new();
        let mut asks = Asks::Definition;
        let mut of_next = false;
        let mut line = paragraph.line;
        let mut started = false;
        for part in parts(&paragraph.text) {
            let place = || self.place(line);
            let span = match part {
                Part::Gap(text) | Part::Code(text) | Part::Unpaired(text) => text,
            };
            if let Part::Unpaired(_) = part {
                found.push(Cited::Unpaired { place: place() });
            } else if let Part::Gap(_) = part {
                let gap = span.trim();
                of_next = matches!(gap, "of" | "in");
                if gap == "(" {
                    asks = Asks::Mention;
                } else if of_next {
                    // Whose the names are, the next span says.
                    file = None;
                } else if started && !matches!(gap, "," | "and" | ", and" | "'s") {
                    in_file(file.take(), asks, &mut names, found);
                    asks = Asks::Definition;
                }
            } else {
                let name = span.strip_suffix("()").unwrap_or(span);
                if is_file(span) {
                    if of_next {
                        in_file(Some(span), Asks::Mention, &mut names, found);
                    } else {
                        in_file(file, asks, &mut names, found);
                    }
                    file = Some(span);
                    asks = Asks::Definition;
                } else if is_name(name) {
                    names.push((place(), name));
                    if is_upstream_name(name) {
                        found.push(Cited::Name {
                            place: place(),
                            name,
                        });
                    }
                } else {
                    in_file(file.take(), asks, &mut names, found);
                    asks = Asks::Definition;
                    if !span.contains('`') && reads_through_a_pointer(span) && !is_example(span) {
                        found.push(Cited::Quote {
                            place: place(),
                            statements: statements(span),
                        });
                    }
                }
            }
            started = true;
            line = line.saturating_add(span.matches('\n').count());
        }
        in_file(file, asks, &mut names, found);
    }

    fn place(&self, line: usize) -> String {
        format!("{}:{line}", self.path)
    }
}

/// Adds the citations of `names` in `file`, if one is named, and empties `names`. A file's
/// mention is asked only for names of an upstream's: the rest may be the text's own.
fn in_file<'t>(
    file: Option<&'t str>,
    asks: Asks,
    names: &mut Vec<(String, &'t str)>,
    found: &mut Vec<Cited<'t>>,
) {
    for (place, name) in names.drain(..) {
        if let Some(file) = file
            && !is_commit(name)
            && (asks == Asks::Definition || is_upstream_name(name))
        {
            found.push(Cited::InFile {
                place,
                file,
                name,
                asks,
            });
        }
    }
}

/// Whether `span` names a source file, or a makefile, which holds no name to check.
fn is_file(span: &str) -> bool {
    span.eq_ignore_ascii_case("makefile")
        || (c::is_source(span)
            && !span.starts_with('.')
            && span.chars().all(|c| c::is_word(c) || "./-".contains(c)))
}

/// `lines` without their fenced blocks of code.
fn unfenced<'l>(
    lines: impl Iterator<Item = Option<&'l str>>,
) -> impl Iterator<Item = Option<&'l str>> {
    let mut fenced = false;
    lines.map(move |line| {
        let fence = line.is_some_and(|line| {
            line.trim_start()
                .strip_prefix("```")
                .is_some_and(|info| !info.contains('`'))
        });
        fenced = line.is_some() && (fenced ^ fence);
        line.filter(|_| !fenced && !fence)
    })
}

/// Whether a line starts an item of a list or is a heading, which no span of code runs into.
fn starts_block(line: &str) -> bool {
    let line = line.trim_start();
    let numbered = line.trim_start_matches(|c: char| c.is_ascii_digit());
    let titled = line.trim_start_matches('#');
    (titled.len() < line.len() && titled.starts_with(' '))
        || ["- ", "* ", "+ "].iter().any(|mark| line.starts_with(mark))
        || (numbered.len() < line.len() && numbered.starts_with(". "))
}

/// Adds the paragraphs of `lines`, a `None` or an empty line ending one, and a line of a table
/// one of its own.
fn gather<'l>(paragraphs: &mut Vec<Paragraph>, lines: impl Iterator<Item = Option<&'l str>>) {
    let mut open = false;
    for (number, line) in lines.enumerate() {
        let Some(line) = line.filter(|line| !line.trim().is_empty()) else {
            open = false;
            continue;
        };
        let cells = line.trim_start().strip_prefix('|');
        let row =
            cells.is_some_and(|cells| !cells.starts_with('|') && line.trim_end().ends_with('|'));
        match paragraphs
            .last_mut()
            .filter(|_| open && !row && !starts_block(line))
        {
            Some(paragraph) => {
                paragraph.text.push('\n');
                paragraph.text.push_str(line);
            }
            None => paragraphs.push(Paragraph {
                line: number.saturating_add(1),
                text: line.to_owned(),
            }),
        }
        open = !row;
    }
}

/// What a line that is a comment says.
fn comment(line: &str) -> Option<&str> {
    let text = line.trim_start().strip_prefix("//")?;
    Some(text.strip_prefix(['/', '!']).unwrap_or(text))
}

/// The parts of a `Ported from` line: the repository, the commit, the file and the functions.
fn ported(line: &str) -> Option<(&str, &str, &str, Vec<&str>)> {
    let (repo, rest) = line
        .trim_start()
        .strip_prefix(PORTED_FROM)?
        .split_once('@')?;
    let (commit, rest) = rest.split_once(": ")?;
    let mut parts = rest.split(',').map(str::trim);
    let path = parts.next()?;
    is_commit(commit).then(|| (repo, commit, path, parts.collect()))
}

/// Whether `span` is a name, or the start of several with a `*` after it.
fn is_name(span: &str) -> bool {
    let name = span.strip_suffix('*').unwrap_or(span);
    !name.is_empty()
        && name.chars().all(c::is_word)
        && !name.starts_with(|c: char| c.is_ascii_digit())
}

/// Whether a name is spelled as an upstream's function is: `SV_LinkEdict`, and no constant.
fn is_upstream_name(name: &str) -> bool {
    name.split_once('_').is_some_and(|(prefix, rest)| {
        PREFIXES.contains(&prefix) && rest.chars().any(|c| c.is_ascii_lowercase())
    })
}

/// Whether `span` is an example in FTEQCC's QuakeC, which has pointers too: its names are all
/// short (`` `ps->a = 2` ``), or ones of [`EXAMPLE_WORDS`].
fn is_example(span: &str) -> bool {
    c::words(span).all(|word| word.len() < EXAMPLE_LEN || EXAMPLE_WORDS.contains(&word))
}

/// Whether `span` is C that reads a member through a pointer, `a->b`: Rust has no such
/// expression, and an arrow in prose has spaces.
fn reads_through_a_pointer(span: &str) -> bool {
    span.match_indices("->").any(|(at, arrow)| {
        let before = span.get(..at).unwrap_or("");
        let after = span.get(at.saturating_add(arrow.len())..).unwrap_or("");
        before.ends_with(|c| c::is_word(c) || c == ')' || c == ']')
            && after.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
    })
}

/// The statements of a quotation, without what `...` stands for.
fn statements(quote: &str) -> Vec<&str> {
    quote
        .split("...")
        .flat_map(|part| part.split(';'))
        .filter(|statement| c::squeeze(statement).len() >= STATEMENT_LEN)
        .collect()
}

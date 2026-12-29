// SPDX-License-Identifier: GPL-3.0-or-later

//! The editor's own diagnostics and the quick fixes for the common ones (P4-34, UI-18).
//!
//! The diagnostics are the editor's, not the compiler's (QCD-7.115, QCD-7.125): a local no
//! expression names (`W0321`), and a model or sound a call uses that no precache call names
//! (`W0322`), which id's engine refuses at run time. The quick fixes are rust-analyzer's and VS
//! Code's: each a titled edit for one diagnostic at the caret, as `textDocument/codeAction`
//! offers them:
//!
//! - an unknown name that is a builtin of the module's engine is declared with its number and
//!   signature from the engine-target database, at the top of the file (`E0301`);
//! - an unknown field is replaced by the field of the module nearest it in spelling, within two
//!   edits (`E0301`, `E0318`, `E0319`);
//! - an unused local's declaration is removed (`W0321`);
//! - a missing precache is added at the start of `worldspawn`'s body (`W0322`).

mod precache;

pub(crate) use precache::ConstantStrings;
pub use precache::{Precache, Precached};
use precache::{calls, string_literal};

use std::collections::BTreeSet;
use std::path::Path;

use qc_diag::{Code, Diagnostic, Span};
use qc_engines::BuiltinKey;
use qc_project::Loader;
use qc_sema::{DefKind, FileDiagnostic, FileId, ModuleIndex};
use qc_syntax::Parse;

use crate::host::AnalysisHost;
use crate::rename::FileEdit;

/// The words of a declaration of one local alone: `local`, its type and its name.
const LOCAL_WORDS: usize = 3;

/// A quick fix: what it does and the edits that do it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeAction {
    /// What it does, as the editor's picker lists it.
    pub title: String,
    /// The diagnostic it fixes.
    pub code: Code,
    /// The edit, in one file.
    pub edit: FileEdit,
}

/// The editor's diagnostics of a module (QCD-7.115, QCD-7.125): unused locals, and models and
/// sounds used and never precached.
pub(crate) fn editor_diagnostics(index: &ModuleIndex, parses: &[Parse]) -> Vec<FileDiagnostic> {
    let mut out = Vec::new();
    let named: BTreeSet<_> = index.refs().iter().map(|r| r.def).collect();
    // A vector's components are locals of their own, written where the vector is (QC-11.7):
    // the places a named local was declared at, so a vector any component of which is named
    // is used, and a component is never reported on its own.
    let used_at: BTreeSet<_> = index
        .definitions()
        .filter(|(id, def)| def.kind == DefKind::Local && named.contains(id))
        .map(|(_, def)| (def.location.file, def.location.span.start))
        .collect();
    let mut reported = BTreeSet::new();
    for (_, def) in index.definitions() {
        let at = (def.location.file, def.location.span.start);
        if def.kind == DefKind::Local
            && !def.generated
            && def.member_of.is_none()
            && !used_at.contains(&at)
            && reported.insert(at)
        {
            out.push(FileDiagnostic {
                file: def.location.file,
                diagnostic: Diagnostic {
                    code: Code::W0321,
                    message: format!("Local {} is never used", def.name),
                    span: def.location.span,
                },
            });
        }
    }
    // QCD-7.124: a precache names its file by a literal or a constant string global, as
    // W0327 reads it.
    let constants = ConstantStrings::of(index, parses);
    let mut precached: BTreeSet<(Precached, String)> = BTreeSet::new();
    for (file, parse) in parses.iter().enumerate() {
        for (kind, name, _) in constants.precaches(parse, FileId::new(file)) {
            precached.insert((kind, name));
        }
    }
    for (index, parse) in parses.iter().enumerate() {
        for (callee, args) in calls(parse) {
            let Some((kind, at)) = Precached::of_call(&callee) else {
                continue;
            };
            let Some((text, span)) = args.get(at).and_then(string_literal) else {
                continue;
            };
            // The empty name, and a brush model `*N`, are precached by the engine itself.
            let name = text.trim_matches('"');
            if name.is_empty() || name.starts_with('*') {
                continue;
            }
            if !precached.contains(&(kind, name.to_owned())) {
                out.push(FileDiagnostic {
                    file: FileId::new(index),
                    diagnostic: Diagnostic {
                        code: Code::W0322,
                        message: format!("{text} is never precached"),
                        span,
                    },
                });
            }
        }
    }
    out
}

/// How many single-character edits turn `a` into `b`, stopping past `limit`.
fn distance(a: &str, b: &str, limit: usize) -> Option<usize> {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut row = vec![i.saturating_add(1)];
        for (j, cb) in b.iter().enumerate() {
            let replace = previous
                .get(j)
                .copied()
                .unwrap_or(usize::MAX)
                .saturating_add(usize::from(ca != cb));
            let insert = row.get(j).copied().unwrap_or(usize::MAX).saturating_add(1);
            let delete = previous
                .get(j.saturating_add(1))
                .copied()
                .unwrap_or(usize::MAX)
                .saturating_add(1);
            row.push(replace.min(insert).min(delete));
        }
        previous = row;
    }
    previous.last().copied().filter(|d| *d <= limit)
}

/// The quotes around `name` in a message, as the diagnostics write `Unknown value "NAME"`.
fn quoted(message: &str) -> Option<&str> {
    let start = message.find('"')?.saturating_add(1);
    let rest = message.get(start..)?;
    rest.get(..rest.find('"')?)
}

impl<L: Loader> AnalysisHost<L> {
    /// The quick fixes for the diagnostics of `path` that meet `range`, in the order of the
    /// diagnostics.
    pub fn code_actions(&mut self, path: &Path, range: Span) -> Vec<CodeAction> {
        let diagnostics = self.diagnostics(path);
        let Some(text) = self.text(path) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for diagnostic in diagnostics {
            let span = diagnostic.span;
            if span.end < range.start || span.start > range.end {
                continue;
            }
            let action = match diagnostic.code {
                Code::E0301 | Code::E0318 | Code::E0319 => self
                    .declare_builtin(path, &diagnostic)
                    .or_else(|| self.nearest_field(path, &text, &diagnostic)),
                Code::W0321 => remove_local(path, &text, &diagnostic),
                Code::W0322 => self.add_precache(path, &diagnostic),
                _ => None,
            };
            out.extend(action);
        }
        out
    }

    /// `E0301` on a name the module's engine has as a builtin: its declaration at the top of
    /// the file.
    fn declare_builtin(&mut self, path: &Path, diagnostic: &Diagnostic) -> Option<CodeAction> {
        if diagnostic.code != Code::E0301 {
            return None;
        }
        let name = quoted(&diagnostic.message)?.to_owned();
        let &(module, _) = self.modules_of(path).first()?;
        let state = self.modules.get(module)?;
        let builtin = state
            .engine
            .builtins(state.kind)
            .into_iter()
            .find(|b| b.name == name && !b.signature.is_empty())?;
        let key = match builtin.key {
            BuiltinKey::Number(number) => format!("#{number}"),
            BuiltinKey::Name(engine) => format!("#0:{engine}"),
        };
        let line = format!("{} {name} = {key};\n", builtin.signature);
        Some(CodeAction {
            title: format!("Declare the builtin {name} = {key}"),
            code: diagnostic.code,
            edit: FileEdit {
                path: path.to_path_buf(),
                edits: vec![(Span::new(0, 0), line)],
            },
        })
    }

    /// An unknown name after a `.`: the field of the module nearest it in spelling.
    fn nearest_field(
        &mut self,
        path: &Path,
        text: &[u8],
        diagnostic: &Diagnostic,
    ) -> Option<CodeAction> {
        let span = diagnostic.span;
        let written = String::from_utf8_lossy(text.get(span.start..span.end)?).into_owned();
        // Only a name after `.`, a field's place.
        let before = text.get(..span.start)?;
        if before.iter().rev().find(|b| !b.is_ascii_whitespace()) != Some(&b'.') {
            return None;
        }
        let &(module, _) = self.modules_of(path).first()?;
        let (_, data) = self.module(module)?;
        let best = data
            .analysis
            .index
            .defs()
            .iter()
            .filter(|def| def.kind == DefKind::Field && def.name != written)
            .filter_map(|def| Some((distance(&written, &def.name, 2)?, def.name.clone())))
            .min()?;
        Some(CodeAction {
            title: format!("Change {written} to {}", best.1),
            code: diagnostic.code,
            edit: FileEdit {
                path: path.to_path_buf(),
                edits: vec![(span, best.1)],
            },
        })
    }

    /// `W0322`: the precache call at the start of `worldspawn`'s body.
    fn add_precache(&mut self, path: &Path, diagnostic: &Diagnostic) -> Option<CodeAction> {
        let &(module, file) = self.modules_of(path).first()?;
        let (state, data) = self.module(module)?;
        let parse = data.parses.get(file.index())?;
        let kind = calls(parse).into_iter().find_map(|(callee, args)| {
            let (kind, at) = Precached::of_call(&callee)?;
            let (_, span) = args.get(at).and_then(string_literal)?;
            (span == diagnostic.span).then_some(kind)
        })?;
        let literal = String::from_utf8_lossy(
            state
                .db
                .file_text(file)
                .get(diagnostic.span.start..diagnostic.span.end)?,
        )
        .into_owned();
        let worldspawn = data.analysis.index.defs().iter().find(|def| {
            def.kind == DefKind::Function && def.name == "worldspawn" && def.member_of.is_none()
        })?;
        let at = worldspawn.location;
        let target = state.path(at.file)?.to_path_buf();
        let body = state.db.file_text(at.file);
        let open = body
            .get(at.span.end..)?
            .iter()
            .position(|b| *b == b'{')?
            .saturating_add(at.span.end)
            .saturating_add(1);
        let call = kind.precache();
        Some(CodeAction {
            title: format!("Add {call} ({literal}) to worldspawn"),
            code: diagnostic.code,
            edit: FileEdit {
                path: target,
                edits: vec![(Span::new(open, open), format!("\n\t{call} ({literal});"))],
            },
        })
    }
}

/// `W0321`: the unused local's declaration removed: its line when it declares that local alone,
/// else the name and the comma beside it.
fn remove_local(path: &Path, text: &[u8], diagnostic: &Diagnostic) -> Option<CodeAction> {
    let span = diagnostic.span;
    let name = String::from_utf8_lossy(text.get(span.start..span.end)?).into_owned();
    let line_start = text
        .get(..span.start)?
        .iter()
        .rposition(|b| *b == b'\n')
        .map_or(0, |i| i.saturating_add(1));
    let line_end = text
        .get(span.end..)?
        .iter()
        .position(|b| *b == b'\n')
        .map_or(text.len(), |i| span.end.saturating_add(i).saturating_add(1));
    let line = String::from_utf8_lossy(text.get(line_start..line_end)?).into_owned();
    let words: Vec<&str> = line
        .split(|c: char| c.is_whitespace() || c == ';')
        .filter(|w| !w.is_empty())
        .collect();
    let alone =
        words.first() == Some(&"local") && !line.contains(',') && words.len() == LOCAL_WORDS;
    let cut = if alone {
        Span::new(line_start, line_end)
    } else {
        let after = text.get(span.end..line_end)?;
        let skip = after
            .iter()
            .take_while(|b| **b == b' ' || **b == b'\t')
            .count();
        if after.get(skip) == Some(&b',') {
            let rest = after.get(skip.saturating_add(1)..)?;
            let spaces = rest
                .iter()
                .take_while(|b| **b == b' ' || **b == b'\t')
                .count();
            Span::new(
                span.start,
                span.end
                    .saturating_add(skip)
                    .saturating_add(1)
                    .saturating_add(spaces),
            )
        } else {
            let before = text.get(line_start..span.start)?;
            let comma = before.iter().rposition(|b| *b == b',')?;
            if before
                .get(comma.saturating_add(1)..)?
                .iter()
                .any(|b| !b.is_ascii_whitespace())
            {
                return None;
            }
            Span::new(line_start.saturating_add(comma), span.end)
        }
    };
    Some(CodeAction {
        title: format!("Remove the unused local {name}"),
        code: diagnostic.code,
        edit: FileEdit {
            path: path.to_path_buf(),
            edits: vec![(cut, String::new())],
        },
    })
}

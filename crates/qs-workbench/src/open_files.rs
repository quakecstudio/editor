// SPDX-License-Identifier: GPL-3.0-or-later

//! The files open in the editor: the one shown, the tabs, and which have unsaved text.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Instant;

use qc_ide::{AnalysisHost, Highlight, Span, Symbol, SyntaxClass};
use qc_project::{Loader, normalize};
use qs_commands::params::ValueSource;
use qs_commands::{Command, Outcome};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::commands::HasWorkbench;
use crate::language::Spot;
use crate::{Location, Workbench, WorkbenchError};

/// The files open in the editor.
#[derive(Debug, Default)]
pub(crate) struct OpenFiles {
    /// The file the editor shows.
    pub(crate) open: Option<OpenFile>,
    /// The files opened since the project was, in the order they were first opened: the
    /// editor's tabs.
    pub(crate) tabs: Vec<PathBuf>,
    /// The tabs' files, the one opened most recently first.
    pub(crate) history: Vec<PathBuf>,
    /// The files whose text an editor or a command changed since they were last saved.
    pub(crate) unsaved: BTreeSet<PathBuf>,
    /// Counts each file opened and each text taken, so the editor and the background check can
    /// tell a newer one from an older one.
    generation: u64,
    /// When a file was last saved, until a reload measures from it (L-147).
    pub(crate) saved_at: Option<Instant>,
}

impl OpenFiles {
    /// The next generation, for a file opened or a text taken now.
    pub(crate) const fn next_generation(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.generation
    }

    /// Whether `path` is the file the editor shows.
    pub(crate) fn shows(&self, path: &Path) -> bool {
        self.open.as_ref().is_some_and(|open| open.path == path)
    }

    /// Gives the file the editor shows `text`, the caret kept inside it, when it is `path`.
    pub(crate) fn set_text(&mut self, path: &Path, text: Vec<u8>) {
        if let Some(open) = self.open.as_mut().filter(|open| open.path == path) {
            open.offset = open.offset.min(text.len());
            open.text = text;
            open.revision = self.generation;
        }
    }

    /// Gives the file the editor shows `facts`, worked out for its text, when it is `path`.
    pub(crate) fn set_facts(&mut self, path: &Path, facts: FileFacts) {
        if !self.shows(path) {
            return;
        }
        let generation = self.next_generation();
        if let Some(open) = &mut self.open {
            open.facts = facts;
            open.revision = generation;
        }
    }

    /// Says that the text of the file shown did not come from the editor, so the editor takes it.
    pub(crate) const fn replace_editor_text(&mut self) {
        if let Some(open) = &mut self.open {
            open.version = self.generation;
        }
    }

    /// Closes every file and forgets what was unsaved, as another project opens.
    pub(crate) fn close_all(&mut self) {
        self.open = None;
        self.tabs.clear();
        self.history.clear();
        self.unsaved.clear();
    }
}

/// What the analysis says of a file the editor shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FileFacts {
    outline: Vec<Symbol>,
    highlights: Vec<Highlight>,
    classes: Vec<(Span, SyntaxClass)>,
    folds: Vec<Span>,
}

impl FileFacts {
    /// What `host` says of `path` as its text is now.
    pub(crate) fn of<L: Loader>(host: &mut AnalysisHost<L>, path: &Path) -> Self {
        Self {
            outline: host.document_symbols(path),
            highlights: host.highlights(path),
            classes: host.syntax_classes(path),
            folds: host.folding_ranges(path),
        }
    }
}

/// The file open in the editor: its current text, where its caret goes, its outline and its
/// semantic highlighting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenFile {
    path: PathBuf,
    text: Vec<u8>,
    offset: usize,
    generation: u64,
    version: u64,
    revision: u64,
    facts: FileFacts,
}

impl OpenFile {
    /// The file, as the project graph names it.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Its current text: as it was opened, then as each edit left it.
    #[must_use]
    pub fn text(&self) -> &[u8] {
        &self.text
    }

    /// The byte offset the caret goes to.
    #[must_use]
    pub const fn offset(&self) -> usize {
        self.offset
    }

    /// Where the caret goes.
    #[must_use]
    pub fn location(&self) -> Location {
        Location::of(&self.text, self.offset)
    }

    /// Changes on every `file.open`, including one of the file already open, so the editor
    /// moves its caret again when the same problem is chosen twice.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Changes when the text changes other than through the editor's own `file.update`: a
    /// rename, or its undo, so the editor takes the new text.
    #[must_use]
    pub const fn version(&self) -> u64 {
        self.version
    }

    /// The symbols the file defines, in source order.
    #[must_use]
    pub fn outline(&self) -> &[Symbol] {
        &self.facts.outline
    }

    /// The definition byte `offset` is in, as the breadcrumb names it: the first whose name is
    /// written on the offset's line when the offset is before it there, as at the first column
    /// of `void() W_FireShotgun =` (L-166), else the last whose name is written at or before
    /// it. A QuakeC file is a run of top-level definitions, so the text after one name and
    /// before the next belongs to the first.
    #[must_use]
    pub fn symbol_at(&self, offset: usize) -> Option<&Symbol> {
        let text = self.text.as_slice();
        let line_start = text
            .get(..offset)
            .unwrap_or(text)
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |newline| newline.saturating_add(1));
        let line_end = text
            .get(offset..)
            .and_then(|rest| rest.iter().position(|&b| b == b'\n'))
            .map_or(usize::MAX, |at| offset.saturating_add(at));
        let before = self
            .facts
            .outline
            .iter()
            .take_while(|symbol| symbol.range.span.start <= offset)
            .last();
        let on_line = |symbol: &&Symbol| (line_start..line_end).contains(&symbol.range.span.start);
        match before.filter(on_line) {
            Some(symbol) => Some(symbol),
            None => self
                .facts
                .outline
                .iter()
                .find(|symbol| symbol.range.span.start > offset && on_line(symbol))
                .or(before),
        }
    }

    /// The semantic highlighting of its names, in source order.
    #[must_use]
    pub fn highlights(&self) -> &[Highlight] {
        &self.facts.highlights
    }

    /// Its keywords, literals and comments, in source order.
    #[must_use]
    pub fn classes(&self) -> &[(Span, SyntaxClass)] {
        &self.facts.classes
    }

    /// The spans an editor folds: the blocks and block comments over several lines, outer
    /// before inner (P4-32).
    #[must_use]
    pub fn folds(&self) -> &[Span] {
        &self.facts.folds
    }

    /// Changes whenever its text or what was worked out from it does, from any source.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }
}

impl<L: Loader> Workbench<L> {
    /// Opens `path` with its caret at byte `offset`, and returns where that is.
    ///
    /// # Errors
    ///
    /// [`WorkbenchError::NoFile`] when the file cannot be read, and
    /// [`WorkbenchError::Offset`] when `offset` is past its end.
    pub fn open_file(&mut self, path: &Path, offset: usize) -> Result<Location, WorkbenchError> {
        let path = normalize(path);
        let text = self
            .host
            .text(&path)
            .ok_or_else(|| WorkbenchError::NoFile { path: path.clone() })?;
        if offset > text.len() {
            return Err(WorkbenchError::Offset {
                path,
                offset,
                len: text.len(),
            });
        }
        let generation = self.open_files.next_generation();
        let facts = FileFacts::of(&mut self.host, &path);
        let open = OpenFile {
            path,
            text,
            offset,
            generation,
            version: generation,
            revision: generation,
            facts,
        };
        let location = open.location();
        if !self.open_files.tabs.contains(&open.path) {
            self.open_files.tabs.push(open.path.clone());
        }
        self.open_files.history.retain(|path| *path != open.path);
        self.open_files.history.insert(0, open.path.clone());
        self.open_files.open = Some(open);
        Ok(location)
    }

    /// Closes the tab of `path`. When it is the open file, the tab open before it opens again,
    /// as Zed's default `activate_on_close: "history"` does, or no file when it was the only
    /// one. Its unsaved text is kept: opening it again shows it.
    ///
    /// # Errors
    ///
    /// [`WorkbenchError::NoFile`] when `path` has no tab, or the tab to open next cannot be
    /// read.
    pub(crate) fn close_file(&mut self, path: &Path) -> Result<(), WorkbenchError> {
        let path = normalize(path);
        let at = self
            .open_files
            .tabs
            .iter()
            .position(|tab| *tab == path)
            .ok_or_else(|| WorkbenchError::NoFile { path: path.clone() })?;
        self.open_files.tabs.remove(at);
        self.open_files.history.retain(|tab| *tab != path);
        if self
            .open_files
            .open
            .as_ref()
            .is_some_and(|open| open.path == path)
        {
            self.open_files.open = None;
            if let Some(next) = self.open_files.history.first().cloned() {
                self.open_file(&next, 0)?;
            }
        }
        Ok(())
    }

    /// The editor's tabs: the files opened since the project was, first opened first.
    #[must_use]
    pub fn tabs(&self) -> &[PathBuf] {
        &self.open_files.tabs
    }

    /// The tabs' files, the one opened most recently first: the order the file finder lists
    /// them in before anything is typed.
    #[must_use]
    pub fn history(&self) -> &[PathBuf] {
        &self.open_files.history
    }

    /// Whether the text of `path` changed since it was last saved.
    #[must_use]
    pub fn is_unsaved(&self, path: &Path) -> bool {
        self.open_files.unsaved.contains(path)
    }

    /// The open file, if any.
    #[must_use]
    pub const fn open(&self) -> Option<&OpenFile> {
        self.open_files.open.as_ref()
    }
}

/// The id of the command that opens a file.
pub const OPEN_FILE: &str = "file.open";

/// The id of `file.close`.
pub const CLOSE_FILE: &str = "file.close";

/// The parameters of `file.open`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OpenFileParams {
    /// The file.
    pub path: PathBuf,
    /// The byte offset to put the caret at; `line` and `column` name the place when absent,
    /// and with none of the three the caret goes at the start of the file.
    #[serde(default)]
    pub offset: Option<usize>,
    /// The caret's line, from 1, with `column`; the offset, or the start of the file, places
    /// the caret when absent.
    #[serde(default)]
    pub line: Option<u32>,
    /// The caret's column, from 1, in characters, with `line`; the offset, or the start of the
    /// file, places the caret when absent.
    #[serde(default)]
    pub column: Option<u32>,
}

impl OpenFileParams {
    /// The caret at byte `offset` of `path`.
    #[must_use]
    pub const fn at(path: PathBuf, offset: usize) -> Self {
        Self {
            path,
            offset: Some(offset),
            line: None,
            column: None,
        }
    }
}

/// What `file.open` returns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct FileOpened {
    /// The file, as the project graph names it.
    pub path: PathBuf,
    /// Where the caret is.
    pub location: Location,
}

/// `file.open`: opens a file in the editor.
pub(crate) struct OpenFileCommand;

impl<C: HasWorkbench + 'static> Command<C> for OpenFileCommand {
    const ID: &'static str = OPEN_FILE;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("path", ValueSource::ProjectFiles)];
    const SUMMARY: &'static str = "Opens a file in the editor, with the caret at a byte \
        offset, a line and column, or the start.";
    type Params = OpenFileParams;
    type Output = FileOpened;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        params: OpenFileParams,
    ) -> Result<Outcome<FileOpened, C>, WorkbenchError> {
        let workbench = context.workbench();
        let spot = Spot {
            offset: params.offset,
            line: params.line,
            column: params.column,
        };
        let offset = match spot {
            Spot {
                offset: None,
                line: None,
                column: None,
            } => 0,
            Spot { .. } => spot.offset_in(workbench, &params.path)?,
        };
        let location = workbench.open_file(&params.path, offset)?;
        let path = normalize(&params.path);
        Ok(Outcome::outside_history(FileOpened { path, location }))
    }
}

/// The parameters of `file.close`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CloseFileParams {
    /// The file.
    pub path: PathBuf,
}

/// `file.close`: closes a file's tab.
pub(crate) struct CloseFile;

impl<C: HasWorkbench + 'static> Command<C> for CloseFile {
    const ID: &'static str = CLOSE_FILE;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("path", ValueSource::ProjectFiles)];
    const SUMMARY: &'static str = "Closes a file's tab, opening the tab beside it when it was \
        the open file; its unsaved text is kept.";
    type Params = CloseFileParams;
    type Output = ();
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        params: CloseFileParams,
    ) -> Result<Outcome<(), C>, WorkbenchError> {
        context.workbench().close_file(&params.path)?;
        Ok(Outcome::outside_history(()))
    }
}

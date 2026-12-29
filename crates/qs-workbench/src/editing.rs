// SPDX-License-Identifier: GPL-3.0-or-later

//! Editing the open project: an editor's text, saving it, renaming a name across files, and
//! the language features asked at a place: definition, references, hover and completion.

use std::path::{Path, PathBuf};

use qc_project::{Loader, normalize};
use qs_commands::params::ValueSource;
use qs_commands::{BoxError, UndoStep};
use qs_commands::{Command, Outcome};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::open_files::CloseFileParams;
use crate::open_files::FileFacts;
use crate::staged::StagedFile;
use crate::{HasWorkbench, Workbench, WorkbenchError};

/// Where a new text of a file comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    /// The editor showing the file, which has the text already.
    Editor,
    /// Anything else, such as a rename or its undo: the editor takes the new text.
    Elsewhere,
}

/// One file a rename changed: its text before and after.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// The file.
    pub path: PathBuf,
    /// Its text before.
    pub before: Vec<u8>,
    /// Its text after.
    pub after: Vec<u8>,
}

/// Which side of a change a file is given: its text before, or after.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    /// The text before: undo.
    Before,
    /// The text after: redo.
    After,
}

impl Change {
    /// The file's text on `side` of the change.
    const fn text(&self, side: Side) -> &Vec<u8> {
        match side {
            Side::Before => &self.before,
            Side::After => &self.after,
        }
    }
}

/// Whether a step's change was saved, so its undo and redo save too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Saved {
    /// Kept in the editor's text only.
    Unsaved,
    /// Written to the file.
    Written,
}

/// The undo step of a change to files' texts: a rename, a key rename in maps, a replace.
pub(crate) struct TextStep {
    changes: Vec<Change>,
    saved: Saved,
}

impl TextStep {
    /// The step that puts `changes` back and makes them again, saving each file when
    /// `saved` says so.
    pub(crate) const fn new(changes: Vec<Change>, saved: Saved) -> Self {
        Self { changes, saved }
    }

    /// Gives each changed file its text on `side`, saving it when the change was saved.
    fn apply<C: HasWorkbench>(&self, context: &mut C, side: Side) -> Result<(), BoxError> {
        let workbench = context.workbench();
        for change in &self.changes {
            workbench.set_text(&change.path, change.text(side).clone(), Source::Elsewhere)?;
            if self.saved == Saved::Written {
                workbench.save(&change.path)?;
            }
        }
        Ok(())
    }
}

impl<C: HasWorkbench + 'static> UndoStep<C> for TextStep {
    fn undo(&mut self, context: &mut C) -> Result<(), BoxError> {
        self.apply(context, Side::Before)
    }

    fn redo(&mut self, context: &mut C) -> Result<(), BoxError> {
        self.apply(context, Side::After)
    }
}

/// What `file.revert` threw away (L-170): a file's unsaved text and the hunks staged in it.
#[derive(Clone, Debug)]
pub struct Reverted {
    /// The text the file had, unsaved.
    pub text: Vec<u8>,
    /// The hunks that were staged in it, if any.
    staged: Option<StagedFile>,
}

impl<L: Loader> Workbench<L> {
    /// Takes `text` as the text of `path`, as an editor has it, and works out the tree,
    /// problems and symbols again, and the open file's outline and highlighting.
    ///
    /// # Errors
    ///
    /// [`WorkbenchError::Project`] when `path` is a project file whose new text does not open.
    pub fn update(&mut self, path: &Path, text: Vec<u8>) -> Result<(), WorkbenchError> {
        let path = normalize(path);
        if let Some(before) = self.host.text(&path) {
            self.note_typed(&path, &before, &text);
        }
        self.set_text(&path, text, Source::Editor)?;
        // With a background check the name's places are asked for when the edit's check is
        // back (`Workbench::apply`), so no key waits for them.
        if self.background.checker.is_none() {
            self.settle_next_edit();
        }
        Ok(())
    }

    /// Takes `text` as the text of `path`, from `source`.
    pub(crate) fn set_text(
        &mut self,
        path: &Path,
        text: Vec<u8>,
        source: Source,
    ) -> Result<(), WorkbenchError> {
        let path = normalize(path);
        match source {
            // The editor's text takes the place of any staged hunks of the file (P4-04).
            Source::Editor => self.staged.forget(&path),
            // A text from elsewhere, a rename's, an undo's, a formatter's or a restored
            // checkpoint's, is not the one the suggestions were made from.
            Source::Elsewhere => self.next_edits.forget(),
        }
        self.host
            .set_overlay(&path, &text)
            .map_err(WorkbenchError::Project)?;
        self.open_files.unsaved.insert(path.clone());
        self.refresh_tree();
        self.check_in_background(&path, &text);
        // P3-35: the editor's edit is checked on the background thread; the frame keeps the
        // last results until `take_checked` finds the new ones.
        if source == Source::Editor && self.background.checker.is_some() {
            self.open_files.set_text(&path, text);
            return Ok(());
        }
        self.list_problems_and_symbols();
        if self.open_files.shows(&path) {
            let facts = FileFacts::of(&mut self.host, &path);
            self.open_files.set_facts(&path, facts);
            self.open_files.set_text(&path, text);
            if source == Source::Elsewhere {
                self.open_files.replace_editor_text();
            }
        }
        Ok(())
    }

    /// Drops the editor's text of `path`: the project reads the file on disk again, and nothing
    /// of it is unsaved.
    pub(crate) fn drop_text(&mut self, path: &Path) -> Result<(), WorkbenchError> {
        self.host
            .remove_overlay(path)
            .map_err(WorkbenchError::Project)?;
        self.open_files.unsaved.remove(path);
        Ok(())
    }

    /// Works out the problems and the symbols again, from the texts as they are now.
    fn list_problems_and_symbols(&mut self) {
        self.problems = self.all_problems();
        self.symbols = self.host.workspace_symbols();
    }

    /// Lists the project again, its files, its problems and its symbols, after files came, went
    /// or changed on disk: a project opened, a branch switched, a checkpoint restored.
    pub(crate) fn list_project_again(&mut self) {
        // The files are not the ones the suggestions were made from.
        self.next_edits.forget();
        self.find_project_files();
        self.refresh_tree();
        self.list_problems_and_symbols();
    }

    /// The current text of `path`: an editor's, else what is on disk.
    pub fn text(&mut self, path: &Path) -> Option<Vec<u8>> {
        self.host.text(path)
    }

    /// `path`'s current text formatted in its module's dialect (P4-34).
    pub fn formatted(&mut self, path: &Path) -> Option<Vec<u8>> {
        self.host.formatted(path)
    }

    /// Writes the current text of `path` to disk, without the staged hunks still waiting for a
    /// decision (L-154).
    ///
    /// # Errors
    ///
    /// [`WorkbenchError::NoFile`] when there is no text for it, and
    /// [`WorkbenchError::Save`] when it cannot be written.
    pub fn save(&mut self, path: &Path) -> Result<(), WorkbenchError> {
        let path = normalize(path);
        // L-154: a hunk waiting for a decision is not written; the file stays unsaved with it.
        let reviewed = self.reviewed_text(&path);
        let waiting = reviewed.is_some();
        let text = match reviewed {
            Some(text) => text,
            None => self
                .host
                .text(&path)
                .ok_or_else(|| WorkbenchError::NoFile { path: path.clone() })?,
        };
        let unwritten = |error| WorkbenchError::Save {
            path: path.clone(),
            error,
        };
        // A new file may be in a folder that is not there yet.
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(unwritten)?;
        }
        std::fs::write(&path, text).map_err(unwritten)?;
        self.open_files.saved_at = Some(std::time::Instant::now());
        if !waiting {
            self.open_files.unsaved.remove(&path);
        }
        Ok(())
    }

    /// Throws away the unsaved text of `path`, and any hunks staged in it: the file has its
    /// saved text again (L-170). Returns what was thrown away, which [`Self::unrevert`] gives
    /// back; none when there was nothing.
    ///
    /// # Errors
    ///
    /// [`WorkbenchError::NoFile`] when `path` has no saved text to go back to, and
    /// [`WorkbenchError::Project`] when it is a project file whose saved text does not open.
    pub fn revert(&mut self, path: &Path) -> Result<Option<Reverted>, WorkbenchError> {
        let path = normalize(path);
        let saved =
            std::fs::read(&path).map_err(|_| WorkbenchError::NoFile { path: path.clone() })?;
        if !self.open_files.unsaved.contains(&path) && self.reviewed_text(&path).is_none() {
            return Ok(None);
        }
        let thrown = self.host.text(&path).map(|text| Reverted {
            text,
            staged: self.staged.take(&path),
        });
        // The editor's text becomes the disk's, so the editor shows it, then is dropped.
        self.set_text(&path, saved, Source::Elsewhere)?;
        self.drop_text(&path)?;
        Ok(thrown)
    }

    /// Gives `path` back what [`Self::revert`] threw away: its text, unsaved, and the hunks
    /// that were staged in it, waiting for review again.
    ///
    /// # Errors
    ///
    /// [`WorkbenchError::Project`] when it is a project file whose text does not open.
    pub fn unrevert(&mut self, path: &Path, reverted: Reverted) -> Result<(), WorkbenchError> {
        let path = normalize(path);
        self.set_text(&path, reverted.text, Source::Elsewhere)?;
        if let Some(staged) = reverted.staged {
            self.staged.put_back(path, staged);
        }
        Ok(())
    }

    /// When a file was last saved, once: the save a reload that follows measures from (L-147).
    pub(crate) const fn take_saved_at(&mut self) -> Option<std::time::Instant> {
        self.open_files.saved_at.take()
    }
}

/// The id of the command that takes an editor's text of a file.
pub const UPDATE_FILE: &str = "file.update";

/// The id of the command that writes a file to disk.
pub const SAVE_FILE: &str = "file.save";

/// The id of the command that formats a file (P4-34).
pub const FORMAT_FILE: &str = "file.format";

/// The id of the command that reads a file's current text.
pub const READ_FILE: &str = "file.read";

/// The id of `file.revert` (L-170).
pub const REVERT_FILE: &str = "file.revert";

/// The parameters of `file.update`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateFileParams {
    /// The file.
    pub path: PathBuf,
    /// Its whole new text.
    pub text: String,
}

/// `file.update`: takes an editor's text of a file, unsaved.
pub(crate) struct UpdateFile;

impl<C: HasWorkbench + 'static> Command<C> for UpdateFile {
    const ID: &'static str = UPDATE_FILE;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("path", ValueSource::ProjectFiles)];
    const SUMMARY: &'static str = "Takes the whole text of a file as an editor has it, unsaved, \
        and checks the project again.";
    type Params = UpdateFileParams;
    type Output = ();
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        params: UpdateFileParams,
    ) -> Result<Outcome<(), C>, WorkbenchError> {
        context
            .workbench()
            .update(&params.path, params.text.into_bytes())?;
        Ok(Outcome::outside_history(()))
    }
}

/// `file.revert`: throws away a file's unsaved text (L-170).
pub(crate) struct RevertFile;

impl<C: HasWorkbench + 'static> Command<C> for RevertFile {
    const ID: &'static str = REVERT_FILE;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("path", ValueSource::ProjectFiles)];
    const SUMMARY: &'static str = "Throws away a file's unsaved changes and any changes staged \
        in it: the file has its saved text again. Undo brings the changes back.";
    type Params = CloseFileParams;
    type Output = ();
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        params: CloseFileParams,
    ) -> Result<Outcome<(), C>, WorkbenchError> {
        let path = normalize(&params.path);
        Ok(match context.workbench().revert(&path)? {
            Some(thrown) => Outcome::undoable(
                (),
                RevertStep {
                    path,
                    thrown: Some(thrown),
                },
            ),
            None => Outcome::outside_history(()),
        })
    }
}

/// The undo step of `file.revert`: the text thrown away, given back unsaved, with the hunks
/// that were staged in it.
struct RevertStep {
    path: PathBuf,
    thrown: Option<Reverted>,
}

impl<C: HasWorkbench + 'static> UndoStep<C> for RevertStep {
    fn undo(&mut self, context: &mut C) -> Result<(), BoxError> {
        if let Some(thrown) = self.thrown.take() {
            context.workbench().unrevert(&self.path, thrown)?;
        }
        Ok(())
    }

    fn redo(&mut self, context: &mut C) -> Result<(), BoxError> {
        self.thrown = context.workbench().revert(&self.path)?;
        Ok(())
    }
}

/// What `file.read` answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FileText {
    /// The file.
    pub path: PathBuf,
    /// Its current text: the editor's when it has one, else what is on disk; bytes that are
    /// not UTF-8 are replaced.
    pub text: String,
    /// Whether the text is the editor's, not yet saved.
    pub unsaved: bool,
}

/// `file.read`: a file's current text, for the agent and other tools that do not show it.
pub(crate) struct ReadFile;

impl<C: HasWorkbench + 'static> Command<C> for ReadFile {
    const ID: &'static str = READ_FILE;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("path", ValueSource::ProjectFiles)];
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    const SUMMARY: &'static str = "Reads a file's current text: the editor's when it has \
        unsaved changes, else what is on disk.";
    type Params = SaveFileParams;
    type Output = FileText;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        params: SaveFileParams,
    ) -> Result<Outcome<FileText, C>, WorkbenchError> {
        let workbench = context.workbench();
        let path = normalize(&params.path);
        let text = workbench
            .text(&path)
            .ok_or_else(|| WorkbenchError::NoFile { path: path.clone() })?;
        let unsaved = workbench.is_unsaved(&path);
        Ok(Outcome::unchanged(FileText {
            path,
            text: String::from_utf8_lossy(&text).into_owned(),
            unsaved,
        }))
    }
}

/// The parameters of `file.save` and `file.read`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SaveFileParams {
    /// The file.
    pub path: PathBuf,
}

/// `file.save`: writes a file's current text to disk.
pub(crate) struct SaveFile;

impl<C: HasWorkbench + 'static> Command<C> for SaveFile {
    const ID: &'static str = SAVE_FILE;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("path", ValueSource::ProjectFiles)];
    const SUMMARY: &'static str = "Writes a file's current text, as the editor has it, to disk.";
    type Params = SaveFileParams;
    type Output = ();
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        params: SaveFileParams,
    ) -> Result<Outcome<(), C>, WorkbenchError> {
        context.workbench().save(&params.path)?;
        Ok(Outcome::outside_history(()))
    }
}

/// What `file.format` answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Formatted {
    /// Whether formatting changed the text.
    pub changed: bool,
}

/// `file.format`: formats a file's current text, which the editor takes; it is not saved.
pub(crate) struct FormatFile;

impl<C: HasWorkbench + 'static> Command<C> for FormatFile {
    const ID: &'static str = FORMAT_FILE;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("path", ValueSource::ProjectFiles)];
    const SUMMARY: &'static str = "Formats a QuakeC file: each line indented with tabs to its \
        depth, trailing white space removed. Only white space at the ends of lines changes, so \
        it compiles to the same progs.dat; the file is not saved.";
    type Params = SaveFileParams;
    type Output = Formatted;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        params: SaveFileParams,
    ) -> Result<Outcome<Formatted, C>, WorkbenchError> {
        let workbench = context.workbench();
        let before = workbench.text(&params.path);
        let after = workbench
            .formatted(&params.path)
            .ok_or_else(|| WorkbenchError::NoFile {
                path: params.path.clone(),
            })?;
        let changed = before.as_deref() != Some(after.as_slice());
        if changed {
            workbench.set_text(&params.path, after, Source::Elsewhere)?;
        }
        Ok(Outcome::outside_history(Formatted { changed }))
    }
}

#[cfg(test)]
mod tests;

// SPDX-License-Identifier: GPL-3.0-or-later

//! Editing the open project: an editor's text, saving it, renaming a name across files, and
//! the language features asked at a place: definition, references, hover and completion.

use std::path::{Path, PathBuf};

use qc_ide::{Caution, CodeAction, Completion, FileRange, Hover, Span};
use qc_project::{Loader, normalize};

use qs_commands::{BoxError, UndoStep};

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

/// What a rename did: each file it changed, and what it could not check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Renamed {
    /// The files changed, in path order.
    pub changes: Vec<Change>,
    /// What a map may still name by the old name, if anything.
    pub caution: Option<Caution>,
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
        if self.checker.is_none() {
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
        self.unsaved.insert(path.clone());
        self.refresh_tree();
        // P3-35: the editor's edit is checked on the background thread; the frame keeps the
        // last results until `take_checked` finds the new ones.
        if source == Source::Editor
            && let Some(checker) = &self.checker
        {
            self.generation = self.generation.wrapping_add(1);
            self.sent = self.generation;
            let open = self.open.as_ref().map(|open| open.path.clone());
            checker.text(&path, text.clone(), self.sent, open.as_deref());
            if let Some(open) = self.open.as_mut()
                && open.path == path
            {
                open.offset = open.offset.min(text.len());
                open.text = text;
                open.revision = self.generation;
            }
            return Ok(());
        }
        if let Some(checker) = &self.checker {
            self.generation = self.generation.wrapping_add(1);
            self.sent = self.generation;
            let open = self.open.as_ref().map(|open| open.path.clone());
            checker.text(&path, text.clone(), self.sent, open.as_deref());
        }
        self.problems = self.all_problems();
        self.symbols = self.host.workspace_symbols();
        if let Some(open) = self.open.as_mut()
            && open.path == path
        {
            open.offset = open.offset.min(text.len());
            open.text = text;
            open.outline = self.host.document_symbols(&path);
            open.highlights = self.host.highlights(&path);
            open.classes = self.host.syntax_classes(&path);
            open.folds = self.host.folding_ranges(&path);
            self.generation = self.generation.wrapping_add(1);
            open.revision = self.generation;
            if source == Source::Elsewhere {
                open.version = self.generation;
            }
        }
        Ok(())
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
        self.saved_at = Some(std::time::Instant::now());
        if !waiting {
            self.unsaved.remove(&path);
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
        if !self.unsaved.contains(&path) && self.reviewed_text(&path).is_none() {
            return Ok(None);
        }
        let thrown = self.host.text(&path).map(|text| Reverted {
            text,
            staged: self.staged.take(&path),
        });
        // The editor's text becomes the disk's, so the editor shows it, then is dropped.
        self.set_text(&path, saved, Source::Elsewhere)?;
        self.host
            .remove_overlay(&path)
            .map_err(WorkbenchError::Project)?;
        self.unsaved.remove(&path);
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
        self.saved_at.take()
    }

    /// Where the name at byte `offset` of `path` is defined.
    pub fn definition(&mut self, path: &Path, offset: usize) -> Option<FileRange> {
        self.host.definition(path, offset)
    }

    /// Every declaration and use of the definition of the name at byte `offset` of `path`, by
    /// path and position.
    pub fn references(&mut self, path: &Path, offset: usize) -> Vec<FileRange> {
        self.host.references(path, offset, true)
    }

    /// What the name at byte `offset` of `path` is.
    pub fn hover(&mut self, path: &Path, offset: usize) -> Option<Hover> {
        self.host.hover(path, offset)
    }

    /// The names that may be written at byte `offset` of `path`.
    pub fn completions(&mut self, path: &Path, offset: usize) -> Vec<Completion> {
        self.host.completions(path, offset)
    }

    /// Renames the definition of the name at byte `offset` of `path` to `name`, in every file
    /// that writes it, as editors' texts; nothing is written to disk.
    ///
    /// # Errors
    ///
    /// [`WorkbenchError::Rename`] when the rename is refused. A rename edits only QuakeC
    /// files, never a project file, so giving them their new text cannot fail.
    pub fn rename(
        &mut self,
        path: &Path,
        offset: usize,
        name: &str,
    ) -> Result<Renamed, WorkbenchError> {
        let rename = self
            .host
            .rename(path, offset, name)
            .map_err(WorkbenchError::Rename)?;
        let mut changes = Vec::new();
        for file in rename.edits {
            let before = self
                .host
                .text(&file.path)
                .ok_or_else(|| WorkbenchError::NoFile {
                    path: file.path.clone(),
                })?;
            let after = apply(&before, &file.edits);
            self.set_text(&file.path, after.clone(), Source::Elsewhere)?;
            changes.push(Change {
                path: file.path,
                before,
                after,
            });
        }
        Ok(Renamed {
            changes,
            caution: rename.caution,
        })
    }

    /// Whether a map can name what `caution`, from a rename to `new_name`, is about: a function
    /// that is a spawn function now named `new_name` or that the open map or a project map
    /// names as a classname or a key's value; a field a spawn function reads as a key, or that
    /// the open map or a project map sets as one.
    pub(crate) fn map_may_name(&mut self, caution: &Caution, new_name: &str) -> bool {
        let classes = self.entity_classes().unwrap_or_default();
        let old = caution.name().as_bytes();
        let maps = self.project_maps();
        // The open map as it is now, edits not yet saved included; the others from their files.
        let open = self.maps_mut().map();
        let names = |map: &qs_map::MapFile, named: &dyn Fn(&qs_map::Pair) -> bool| {
            map.entities.iter().any(|entity| entity.pairs().any(named))
        };
        let in_maps = |named: &dyn Fn(&qs_map::Pair) -> bool| {
            open.is_some_and(|document| names(document.file(), named))
                || maps
                    .iter()
                    .filter(|path| open.is_none_or(|document| document.path() != path.as_path()))
                    .any(|path| {
                        std::fs::read(path)
                            .ok()
                            .and_then(|text| qs_map::MapFile::parse(&text).ok())
                            .is_some_and(|map| names(&map, named))
                    })
        };
        match caution {
            Caution::MapFunction(_) => {
                classes.iter().any(|class| class.name == new_name)
                    || in_maps(&|pair| pair.value() == old)
            }
            Caution::MapField(_) => {
                classes
                    .iter()
                    .any(|class| class.keys.iter().any(|key| key.name == new_name))
                    || in_maps(&|pair| pair.key() == old)
            }
        }
    }

    /// The quick fixes for the diagnostics of `path` between bytes `start` and `end` (P4-34).
    pub fn code_actions(&mut self, path: &Path, start: usize, end: usize) -> Vec<CodeAction> {
        self.host
            .code_actions(path, Span::new(start, end.max(start)))
    }

    /// Applies `action`'s edit to its file, as the editor's text; nothing is saved.
    ///
    /// # Errors
    ///
    /// [`WorkbenchError::NoFile`] when the file has no text.
    pub(crate) fn apply_action(&mut self, action: &CodeAction) -> Result<Change, WorkbenchError> {
        let path = action.edit.path.clone();
        let before = self
            .host
            .text(&path)
            .ok_or_else(|| WorkbenchError::NoFile { path: path.clone() })?;
        let after = apply(&before, &action.edit.edits);
        self.set_text(&path, after.clone(), Source::Elsewhere)?;
        Ok(Change {
            path,
            before,
            after,
        })
    }

    /// The parameter names shown before the arguments of the calls of `path` (inlay hints).
    pub fn inlay_hints(&mut self, path: &Path) -> Vec<qc_ide::ParameterHint> {
        self.host.parameter_hints(path, Span::new(0, usize::MAX))
    }
}

/// `text` with each `(span, replacement)` of `edits` made; the spans do not overlap.
fn apply(text: &[u8], edits: &[(Span, String)]) -> Vec<u8> {
    let mut sorted: Vec<&(Span, String)> = edits.iter().collect();
    sorted.sort_by_key(|(span, _)| span.start);
    let mut out = Vec::with_capacity(text.len());
    let mut at = 0;
    for (span, replacement) in sorted {
        let start = span.start.clamp(at, text.len());
        out.extend_from_slice(text.get(at..start).unwrap_or_default());
        out.extend_from_slice(replacement.as_bytes());
        at = span.end.clamp(start, text.len());
    }
    out.extend_from_slice(text.get(at..).unwrap_or_default());
    out
}

#[cfg(test)]
mod tests;

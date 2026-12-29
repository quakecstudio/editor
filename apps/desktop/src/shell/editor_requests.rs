// SPDX-License-Identifier: GPL-3.0-or-later

//! What the code editor and the Search tab ask for, each run through its command.

use std::path::{Path, PathBuf};

use qs_settings::SettingsFile;
use qs_workbench::ids::ActionIndex;
use qs_workbench::next_edit::{ACCEPT_NEXT_EDIT, DISMISS_NEXT_EDIT, NextEditDone};
use qs_workbench::search::{
    REPLACE_IN_FILE, REPLACE_RANGE, ReplaceInFileParams, ReplaceRangeParams, ReplacedInFile,
};
use qs_workbench::{
    ActionInfo, AtParams, CODE_ACTIONS, CODE_FIX, COMPLETE, Candidate, CandidateKind,
    CodeActionParams, DEFINITION, FORMAT_FILE, FileText, HOVER, HoverInfo, Place, READ_FILE,
    REFERENCES, RENAME, RenameParams, SAVE_FILE, SaveFileParams, UPDATE_FILE, UpdateFileParams,
};

use super::Shell;
use crate::editor::{Popup, Request};
use crate::multibuffer::{MultiAction, Source as MultiSource};
use crate::project::Jump;
use crate::strings::{Text, Truncation};

impl Shell {
    /// Runs what the editor asked for, each through its command, after sending the editor's
    /// unsent text so every answer is about the text on screen.
    pub(super) fn handle(&mut self, requests: Vec<Request>) {
        for request in requests {
            let Some(editor) = self.features.editors.editor.as_mut() else {
                return;
            };
            let path = editor.path.clone();
            // An update's text is marked sent already, so this sends only edits made since.
            if let Some(text) = editor.unsent() {
                let path = path.clone();
                let _: Option<()> = self.run(UPDATE_FILE, &UpdateFileParams { path, text });
            }
            if let Some(popup) = self.answer(path, request)
                && let Some(editor) = self.features.editors.editor.as_mut()
            {
                editor.popup = Some(popup);
            }
        }
    }

    /// Runs `request` about the editor's file at `path`; what the editor shows for it.
    fn answer(&mut self, path: PathBuf, request: Request) -> Option<Popup> {
        match request {
            Request::Update(text) => {
                let _: Option<()> = self.run(UPDATE_FILE, &UpdateFileParams { path, text });
                None
            }
            Request::Save => {
                let saved: Option<()> = self.run(SAVE_FILE, &SaveFileParams { path: path.clone() });
                if saved.is_some() {
                    // The editor's own write is no other program's (P5-17).
                    self.features.map.disk_watch.wrote(path);
                    self.reload_after_save();
                }
                None
            }
            Request::Definition(offset) => self.go_to_definition(&AtParams::at(path, offset)),
            Request::References(offset) => self.show_references(&AtParams::at(path, offset)),
            Request::Hover(offset, at) => self
                .run::<_, Option<HoverInfo>>(HOVER, &AtParams::at(path, offset))
                .flatten()
                .map(|info| Popup::Hover {
                    at,
                    text: match info.docs {
                        Some(docs) => {
                            let mut text = info.declaration;
                            text.push('\n');
                            text.push('\n');
                            text.push_str(&docs);
                            text
                        }
                        None => info.declaration,
                    },
                }),
            Request::Complete(offset) => {
                let candidates = self.completions(AtParams::at(path, offset));
                Some(if candidates.is_empty() {
                    Popup::Note(Text::NoCompletions)
                } else {
                    Popup::Complete {
                        candidates,
                        selected: 0,
                    }
                })
            }
            Request::Rename(offset, name) => {
                let params = RenameParams::at(path, offset, name);
                let done: Option<serde_json::Value> = self.run(RENAME, &params);
                done.is_none().then_some(Popup::Note(Text::RenameFailed))
            }
            Request::Fixes(offset) => {
                let params = CodeActionParams::at(path, offset, None);
                let fixes: Vec<ActionInfo> = self.run(CODE_ACTIONS, &params).unwrap_or_default();
                Some(if fixes.is_empty() {
                    Popup::Note(Text::NoQuickFix)
                } else {
                    Popup::Fixes(offset, fixes.into_iter().map(|f| f.title).collect())
                })
            }
            Request::Fix(offset, index) => {
                let params = CodeActionParams::at(path, offset, Some(ActionIndex::new(index)));
                let _: Option<ActionInfo> = self.run(CODE_FIX, &params);
                self.sync_editor();
                None
            }
            Request::Format => {
                let _: Option<serde_json::Value> = self.run(FORMAT_FILE, &SaveFileParams { path });
                self.sync_editor();
                None
            }
            Request::AcceptNext => {
                self.accept_next_edit();
                None
            }
            Request::DismissNext => {
                let _: Option<()> = self.run(DISMISS_NEXT_EDIT, &serde_json::json!({}));
                None
            }
            Request::Explain { selection, lines } => {
                self.explain(&path, &selection, lines);
                None
            }
            Request::InlineEdit {
                selection,
                instruction,
            } => self
                .start_inline(&path, &selection, &instruction)
                .err()
                .map(Popup::InlineFailed),
        }
    }

    /// Goes to the definition of the name at `at`, or says that there is none.
    fn go_to_definition(&mut self, at: &AtParams) -> Option<Popup> {
        let Some(place) = self.run::<_, Option<Place>>(DEFINITION, at).flatten() else {
            return Some(Popup::Note(Text::NoDefinition));
        };
        self.jump(Jump {
            path: place.path,
            offset: place.start,
        });
        None
    }

    /// Lists where the name at `at` is used in the Search tab, or says that it is nowhere.
    fn show_references(&mut self, at: &AtParams) -> Option<Popup> {
        let places: Vec<Place> = self.run(REFERENCES, at).unwrap_or_default();
        if places.is_empty() {
            return Some(Popup::Note(Text::NoReferences));
        }
        let places: Vec<_> = places
            .into_iter()
            .map(|p| (p.path, p.start, p.end))
            .collect();
        self.show_places(MultiSource::References, &places, Truncation::All);
        None
    }

    /// What may be written at `at`: in the settings file, from its text in the editor and the
    /// settings' schema (UI-24), as Zed completes `settings.json`; elsewhere the QuakeC's names.
    fn completions(&mut self, at: AtParams) -> Vec<Candidate> {
        if !self.is_settings_file(&at.path) {
            return self.run(COMPLETE, &at).unwrap_or_default();
        }
        let offset = at.offset.unwrap_or_default();
        let file: Option<FileText> = self.run(READ_FILE, &SaveFileParams { path: at.path });
        file.map_or_default(|file| {
            SettingsFile::completions(&file.text, offset)
                .into_iter()
                .map(|completion| Candidate {
                    label: completion.label,
                    kind: CandidateKind::Field,
                    detail: completion.detail,
                })
                .collect()
        })
    }

    /// Whether `path` is the user's settings file or the open project's.
    fn is_settings_file(&self, path: &Path) -> bool {
        let project = self
            .session
            .context()
            .workbench
            .root()
            .map(qs_settings::project_settings_path);
        self.settings.file.as_deref() == Some(path) || project.as_deref() == Some(path)
    }

    /// Makes the next suggested edit and puts the caret after it, in whichever file it is
    /// (P4-11).
    fn accept_next_edit(&mut self) {
        let next = self.session.context().workbench.next_edit();
        let done: Option<NextEditDone> =
            self.run(ACCEPT_NEXT_EDIT, &serde_json::json!({})).flatten();
        if let Some(done) = done {
            // A place in the open file is changed in the editor's own text, as its edit.
            if let (Some(next), Some(editor)) = (next, self.features.editors.editor.as_mut())
                && next.path == editor.path
                && next.path == done.path
            {
                editor.take_edit(next.start, next.end, &next.new);
            }
            self.jump(Jump {
                path: done.path,
                offset: done.offset,
            });
        }
    }

    /// Shows `places`, each a file's byte range, as the multibuffer's excerpts from `source`,
    /// in the Search tab (P4-33). `truncation` says whether the places were cut short.
    fn show_places(
        &mut self,
        source: MultiSource,
        places: &[(PathBuf, usize, usize)],
        truncation: Truncation,
    ) {
        self.with_editors(|editors, commands| {
            editors.show_places(commands, source, places, truncation);
        });
    }

    /// Does what the multibuffer asked for (P4-33).
    pub(super) fn multibuffer_action(&mut self, action: MultiAction) {
        match action {
            MultiAction::Search => self.search_project(),
            MultiAction::ReplaceAll => {
                let form = self.features.editors.multibuffer.form.clone();
                // The files the search reads, not every file listed: a map is never rewritten
                // by a replacement it was not searched for. One file at a time, each its own
                // undoable step, saved.
                let files = Shell::workbench(self).project_files();
                for path in files {
                    let params = ReplaceInFileParams {
                        path,
                        text: form.text.clone(),
                        replacement: form.replacement.clone(),
                        case_sensitive: form.case_sensitive,
                        whole_word: form.whole_word,
                        regex: form.regex,
                    };
                    if let Err(error) = self.attempt::<_, ReplacedInFile>(REPLACE_IN_FILE, &params)
                    {
                        self.features.editors.multibuffer.error = Some(error.to_string());
                        return;
                    }
                }
                self.search_project();
            }
            MultiAction::Edit(index, text) => {
                let Some(excerpt) = self.features.editors.multibuffer.excerpts.get(index.get())
                else {
                    return;
                };
                let params = ReplaceRangeParams {
                    path: excerpt.path.clone(),
                    start: excerpt.start,
                    end: excerpt.end,
                    text: text.clone(),
                };
                match self.attempt::<_, ()>(REPLACE_RANGE, &params) {
                    Ok(()) => self.features.editors.multibuffer.edited(index, text),
                    Err(error) => self.features.editors.multibuffer.error = Some(error.to_string()),
                }
            }
            MultiAction::Open(path, offset) => {
                self.jump(Jump { path, offset });
                // The editor takes the keyboard, at the caret it went to, once it is drawn.
                self.features.editors.multibuffer.refocus = true;
            }
        }
    }

    /// Searches the project with the multibuffer's form and shows what it found.
    fn search_project(&mut self) {
        self.with_editors(|editors, commands| editors.search_project(commands));
    }

    /// Shows every problem as the multibuffer's excerpts (P4-33).
    pub(super) fn problems_as_excerpts(&mut self) {
        self.with_editors(|editors, commands| editors.problems_as_excerpts(commands));
    }

    /// Reloads the running game after a save, its error shown on the toolbar.
    fn reload_after_save(&mut self) {
        self.with_editors(|editors, commands| editors.reload_after_save(commands));
    }
}

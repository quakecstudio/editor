// SPDX-License-Identifier: GPL-3.0-or-later

//! Going to a place: a file and a line of it, through the finder, the pickers, the palette or a
//! command.

use qs_editor_view::fold::Folds;
use qs_workbench::EntryKind;
use std::path::{Path, PathBuf};

use eframe::egui;
use eframe::egui::{Id, Ui};
use qs_editor_view::{Position, Selection};
use qs_layout::{EditorRequest, GO_TO_LINE};
use qs_map_edit::opens_in_map_editor;
use qs_workbench::open_paths::{OPEN_PATHS, OpenPathsParams, PathsOpened, TAKE_OPENED_PATHS};
use qs_workbench::terminal::TaskInfo;
use qs_workbench::{OPEN_FILE, OpenFileParams, PLAY_INSTALLED, TASK_LIST};

use super::Shell;
use super::area::{Area, CentreTab};
use super::editor_tab::line_index;
use super::error::ShellError;
use crate::about;
use crate::editor::Editor;
use crate::help::GUIDE;
use crate::multibuffer::Source as MultiSource;
use crate::picker::{PickerKind, PickerRow};
use crate::project::Jump;
use crate::update::Asked;

impl Shell {
    /// Opens what macOS or the command line hands the app, through `paths.open`: folders as
    /// projects and files in their projects (PRJ-1.6). The next frame shows them.
    pub fn open_paths(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        let params = OpenPathsParams {
            paths: paths.into_iter().collect(),
        };
        let _: Option<PathsOpened> = self.run(OPEN_PATHS, &params);
    }

    /// Shows what `paths.open` opened since the last frame, from this window or another launch
    /// of the app over its socket: the editor for a file (the map editor shows a map by
    /// itself), and the window comes to the front, as Zed's does, when anything opened; why a
    /// path did not open goes on the toolbar.
    pub(super) fn follow_opened_paths(&mut self, ctx: &egui::Context) {
        let taken: Option<Option<PathsOpened>> =
            self.run(TAKE_OPENED_PATHS, &serde_json::json!({}));
        let Some(Some(opened)) = taken else {
            return;
        };
        for not_opened in &opened.not_opened {
            tracing::warn!(path = %not_opened.path.display(), why = ?not_opened.why, "not opened");
        }
        // The toolbar says why a path did not open, unsaved changes in particular.
        if let Some(first) = opened.not_opened.first() {
            self.notice = Some(first.detail.clone());
        }
        if opened.file.is_some() && opened.map.is_none() {
            self.centre_tab = CentreTab::Editor;
        }
        if opened.opened > 0 {
            // A minimized window takes no focus on macOS.
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        // A file opened in the project already open does not ask again.
        if opened
            .project
            .as_deref()
            .is_some_and(|root| self.features.project.is_new(root))
        {
            self.ask_games();
        }
    }

    /// Opens the file a panel's row asks for, through its command, and shows the editor; a
    /// `.map` or `.bsp` opens in the map editor (P5-06).
    pub(super) fn jump(&mut self, jump: Jump) {
        self.open_in_editor(OpenFileParams::at(jump.path, jump.offset));
    }

    /// Opens the file `params` names at its place, through `file.open`, and shows the editor;
    /// a `.map` or `.bsp` opens in the map editor (P5-06).
    pub(super) fn open_in_editor(&mut self, params: OpenFileParams) {
        if opens_in_map_editor(&params.path) {
            self.with_map(|map, commands| map.open_map(commands, params.path));
            return;
        }
        let result = serde_json::to_value(params)
            .map_err(ShellError::from)
            .and_then(|params| Ok(self.session.execute(OPEN_FILE, params)?));
        match result {
            Ok(_) => self.centre_tab = CentreTab::Editor,
            Err(error) => tracing::warn!(%error, "file not opened"),
        }
    }

    /// Opens `file`, relative to the project's root, at `line`, from 1.
    pub(super) fn show_line(&mut self, file: &Path, line: u32) {
        self.with_editors(|editors, commands| editors.show_line(commands, file, line));
    }

    /// Opens the user's settings file in the editor (P7-17), made with nothing set when there
    /// is none, as Zed's Open Settings does.
    fn open_settings(&mut self) {
        let Some(path) = self.settings.file.clone() else {
            tracing::warn!("no settings file to open: the app has no config directory");
            return;
        };
        if !path.exists() {
            let made = path
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&path, ""));
            if let Err(error) = made {
                tracing::warn!(%error, path = %path.display(), "settings file not made");
                return;
            }
        }
        self.jump(Jump { path, offset: 0 });
    }

    /// Carries out the editor action the layout last asked for, once (P4-32).
    pub(super) fn editor_request(&mut self, ctx: &egui::Context) {
        let layout = *self.layout();
        if layout.editor_requests == self.features.editors.editor_seen {
            return;
        }
        self.features.editors.editor_seen = layout.editor_requests;
        let Some(request) = layout.editor_request else {
            return;
        };
        match request {
            EditorRequest::AskLine => {
                if let Some(info) = self.session.registry().get(GO_TO_LINE) {
                    self.palette.ask(info);
                }
            }
            EditorRequest::GoToSymbol => self.open_symbol_picker(),
            EditorRequest::TabSwitcher => self.open_tab_switcher(),
            EditorRequest::ProjectSearch => {
                self.features.editors.multibuffer.source = MultiSource::Search;
                self.features.editors.multibuffer.form.focus = true;
                self.centre_tab = CentreTab::Search;
            }
            EditorRequest::About => self.about.open(),
            EditorRequest::UserGuide => ctx.open_url(egui::OpenUrl::new_tab(GUIDE)),
            EditorRequest::ReportIssue => ctx.open_url(egui::OpenUrl::new_tab(about::NEW_ISSUE)),
            EditorRequest::Settings => self.open_settings(),
            EditorRequest::CheckForUpdates => self.update.check(Asked::Person, ctx),
            EditorRequest::Fold => self.with_folds(|folds, line| {
                folds.fold_at(line);
            }),
            EditorRequest::Unfold => self.with_folds(|folds, line| {
                folds.unfold_at(line);
            }),
            EditorRequest::FoldAll => self.with_folds(|folds, _| folds.fold_all()),
            EditorRequest::UnfoldAll => self.with_folds(|folds, _| folds.unfold_all()),
            EditorRequest::GoToLine(to) => {
                if let Some(editor) = self.features.editors.editor.as_mut() {
                    editor.go_to_line(line_index(to));
                }
            }
        }
    }

    /// Runs `call` on the editor's folds and its caret's line. A fold over the caret puts it on
    /// the fold's first line, as VS Code does, so the fold is not undone by the caret in it.
    fn with_folds(&mut self, call: impl FnOnce(&mut Folds, usize)) {
        let Some(editor) = self.features.editors.editor.as_mut() else {
            return;
        };
        let line = editor.view.state().primary().head.line;
        call(editor.view.folds_mut(), line);
        let folds = editor.view.folds();
        if folds.is_hidden(line) {
            let shown = folds.shown_at_or_before(line);
            editor
                .view
                .state_mut()
                .set_selections(&[Selection::caret(Position::new(shown, 0))]);
        }
    }

    /// Opens the picker of the open file's symbols, the one the caret is in chosen.
    fn open_symbol_picker(&mut self) {
        let Some(open) = self.session.context().workbench.open() else {
            return;
        };
        let caret = self
            .features
            .editors
            .editor
            .as_ref()
            .map_or(0, Editor::caret_offset);
        let buffer = self
            .features
            .editors
            .editor
            .as_ref()
            .map(|editor| editor.view.state().buffer());
        let mut rows = Vec::new();
        let mut places = Vec::new();
        let mut selected = 0;
        for (index, symbol) in open.outline().iter().enumerate() {
            let start = symbol.range.span.start;
            let line = buffer
                .map_or(0, |b| b.position(start).line)
                .saturating_add(1);
            rows.push(PickerRow {
                name: symbol.name.clone(),
                detail: line.to_string(),
            });
            places.push(Jump {
                path: symbol.range.path.clone(),
                offset: start,
            });
            if start <= caret {
                selected = index;
            }
        }
        self.palette.close();
        self.finder.close();
        self.features
            .editors
            .picker
            .0
            .open(PickerKind::Symbols, rows, selected);
        self.features.editors.picker.1 = places;
    }

    /// Opens the tab switcher: the open files, the one used most recently first and the one
    /// before it chosen, as Ctrl+Tab goes back to it.
    fn open_tab_switcher(&mut self) {
        let workbench = &self.session.context().workbench;
        let root = workbench.root();
        let mut rows = Vec::new();
        let mut places = Vec::new();
        for path in workbench.history() {
            let offset = self
                .features
                .editors
                .parked
                .get(path)
                .or_else(|| {
                    self.features
                        .editors
                        .editor
                        .as_ref()
                        .filter(|e| e.path == *path)
                })
                .map_or(0, Editor::caret_offset);
            rows.push(PickerRow {
                name: path
                    .file_name()
                    .map_or_default(|n| n.to_string_lossy().into_owned()),
                detail: root
                    .and_then(|root| path.strip_prefix(root).ok())
                    .unwrap_or(path)
                    .to_string_lossy()
                    .into_owned(),
            });
            places.push(Jump {
                path: path.clone(),
                offset,
            });
        }
        self.palette.close();
        self.finder.close();
        self.features
            .editors
            .picker
            .0
            .open(PickerKind::Tabs, rows, 1);
        self.features.editors.picker.1 = places;
    }

    /// Opens the command palette with the open project's tasks (P4-36).
    pub fn open_palette(&mut self) {
        let tasks = if self.unmet_precondition(TASK_LIST).is_none() {
            self.run::<_, Vec<TaskInfo>>(TASK_LIST, &serde_json::json!({}))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        self.features.editors.picker.0.close();
        self.palette.open(tasks);
    }

    /// The command palette while it is open: the command chosen in it runs, and
    /// `game.play_installed` opens its dialog instead (L-247).
    pub(super) fn palette_ui(&mut self, ui: &mut Ui) {
        let Some((id, params)) = self.palette.show(
            ui,
            Id::unique(Area::Palette),
            &self.theme,
            &mut self.session,
            &self.settings.keymap,
        ) else {
            return;
        };
        if id.as_str() == PLAY_INSTALLED {
            self.palette.close();
            self.ask_play_installed();
            return;
        }
        match self.session.execute(id.as_str(), params) {
            Ok(_) => self.palette.close(),
            Err(error) => self.palette.failed(error.to_string()),
        }
    }

    /// The file finder while it is open: a file chosen in it opens, at the line typed after its
    /// name or where its caret was.
    pub(super) fn finder_ui(&mut self, ui: &mut Ui) {
        let workbench = &self.session.context().workbench;
        // The files opened most recently first, then the rest in the tree's order.
        let mut files = workbench.history().to_vec();
        for entry in workbench.tree() {
            if let EntryKind::File(path) = &entry.kind
                && !files.contains(path)
            {
                files.push(path.clone());
            }
        }
        let open = workbench.open().map(|open| open.path().to_path_buf());
        let chosen = self.finder.show(
            ui,
            Id::unique(Area::Finder),
            &self.theme,
            (workbench.root(), open.as_deref()),
            &files,
        );
        match chosen {
            Some((path, Some(line))) => {
                self.features.editors.pending_line = Some((path.clone(), line));
                self.jump(Jump { path, offset: 0 });
            }
            Some((path, None)) => {
                let offset = self
                    .features
                    .editors
                    .parked
                    .get(&path)
                    .map_or(0, Editor::caret_offset);
                self.jump(Jump { path, offset });
            }
            None => {}
        }
    }

    /// The picker of symbols or tabs while it is open: the place chosen in it is gone to.
    pub(super) fn picker_ui(&mut self, ui: &mut Ui) {
        let (picker, places) = &mut self.features.editors.picker;
        if let Some(index) = picker.show(ui, Id::unique(Area::Picker), &self.theme)
            && let Some(place) = places.get(index).cloned()
        {
            self.jump(place);
        }
    }
}

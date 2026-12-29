// SPDX-License-Identifier: GPL-3.0-or-later

//! The code editor in the centre: what is drawn around it and beside it.

use super::workspace::Workspace;
use crate::debugger::DebugAction;
use crate::editor::Request;
use qs_editor_view::{Position, Wrap};
use qs_layout::SoftWrap;
use qs_workbench::debug::Debugger;
use std::path::Path;

use eframe::egui;
use eframe::egui::{Id, RichText, Ui, accesskit};
use qs_editor_view::{Fixable, LineNote, LineSuggestion, NoteSeverity, ViewStyle};
use qs_layout::{Outline, Split};
use qs_workbench::next_edit::NextEdit;
use qs_workbench::{Code, FsLoader, OpenFile, UPDATE_FILE, UpdateFileParams, Workbench};

use super::Shell;
use super::area::{Area, CentreTab, EDITOR_AREA, name_area};
use crate::editor::Editor;
use crate::features::Commands;
use crate::help::Topic;
use crate::project::Jump;
use crate::strings::Text;
use crate::theme::{Theme, Token};

/// The outline panel's width, in points, as the left panel's Symbols are wide.
const OUTLINE_WIDTH: f32 = 220.0;

/// The breadcrumb's indent, in points: the gutter's padding, so it lines up with the line
/// numbers below it.
const BREADCRUMB_INDENT: i8 = 12;

/// The breadcrumb bar's margin above and below.
const BREADCRUMB_MARGIN: i8 = 4;

/// The arrow between a suggested edit's old name and its new one, and the dot between its
/// parts.
const BECOMES: char = '\u{2192}';

const AND: char = '\u{b7}';

/// The codes a quick fix may fix (`qc_ide`'s code actions).
const FIXABLE: [Code; 5] = [
    Code::E0301,
    Code::E0318,
    Code::E0319,
    Code::W0321,
    Code::W0322,
];

/// An inlay hint's text: the parameter's name and a colon, as rust-analyzer shows them.
pub(crate) fn inlay_text(name: &str) -> String {
    let mut text = name.to_owned();
    text.push(':');
    text.push(' ');
    text
}

/// A line counted from 1, as the bridge and the debugger count them, counted from 0 as the
/// editor does.
pub(crate) fn line_index(line: u32) -> usize {
    usize::try_from(line.saturating_sub(1)).unwrap_or(usize::MAX)
}

impl Editor {
    /// Marks the breakpoints of `file`, this editor's file under the project's root, and the line
    /// the game stopped at.
    fn mark_debugger(&mut self, debugger: &Debugger, file: &Path) {
        self.view
            .set_breakpoints(debugger.lines_of(file).map(line_index));
        let paused = debugger
            .stopped()
            .and_then(|(_, at)| (at.file.as_deref() == Some(file)).then_some(at.line?));
        self.view.set_paused(paused.map(line_index));
    }

    /// The quick fixes to offer when a line's note was clicked: those of the first problem that
    /// starts on it.
    fn clicked_note(&mut self, workbench: &Workbench<FsLoader>) -> Option<Request> {
        let line = self.view.take_note_click()?;
        let buffer = self.view.state().buffer();
        let first = workbench
            .problems()
            .iter()
            .filter(|p| p.path == self.path)
            .map(|p| p.diagnostic.span.start)
            .find(|start| buffer.position(*start).line == line);
        let start = first.unwrap_or_else(|| buffer.offset(Position::new(line, 0)));
        Some(Request::Fixes(start))
    }

    /// The open file's path under the project, each folder a step, and the definition the caret
    /// is in, as mockup 01 draws it above the code: `src / weapons.qc / W_FireEmber`.
    pub(super) fn breadcrumb(
        &self,
        ui: &mut Ui,
        theme: &Theme,
        root: Option<&Path>,
        open: Option<&OpenFile>,
    ) {
        let path = root
            .and_then(|root| self.path.strip_prefix(root).ok())
            .unwrap_or(&self.path);
        let muted = theme.color(Token::TextMuted);
        let separator = Text::PathSeparator.get();
        let frame = egui::Frame::NONE.inner_margin(egui::Margin::symmetric(
            BREADCRUMB_INDENT,
            BREADCRUMB_MARGIN,
        ));
        frame.show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                for (n, step) in path.components().enumerate() {
                    if n > 0 {
                        ui.label(RichText::new(separator).small().color(muted));
                    }
                    ui.label(
                        RichText::new(step.as_os_str().to_string_lossy())
                            .small()
                            .color(muted),
                    );
                }
                let symbol = open
                    .filter(|open| open.path() == self.path)
                    .and_then(|open| open.symbol_at(self.caret_offset()));
                if let Some(symbol) = symbol {
                    ui.label(RichText::new(separator).small().color(muted));
                    ui.label(
                        RichText::new(&symbol.name)
                            .small()
                            .monospace()
                            .color(theme.color(Token::CodeFunction)),
                    );
                }
            })
        });
    }

    /// The diagnostics' notes at the ends of this editor's lines (P4-34): each problem of its file
    /// at the line its span starts on, a lightbulb on one of a code a quick fix may fix.
    pub(super) fn line_notes(&self, workbench: &Workbench<FsLoader>) -> Vec<LineNote> {
        let buffer = self.view.state().buffer();
        workbench
            .problems()
            .iter()
            .filter(|problem| problem.path == self.path)
            .map(|problem| {
                let code = problem.diagnostic.code;
                LineNote {
                    line: buffer.position(problem.diagnostic.span.start).line,
                    text: problem.diagnostic.message.clone(),
                    severity: if code.is_error() {
                        NoteSeverity::Error
                    } else {
                        NoteSeverity::Warning
                    },
                    fixable: if FIXABLE.contains(&code) {
                        Fixable::Yes
                    } else {
                        Fixable::No
                    },
                }
            })
            .collect()
    }

    /// The suggested edit `next` as this editor shows it (P4-11): at the end of the line of the
    /// next place when that is in the editor's file and in sight, else of the name typed over,
    /// else of the caret; the old name and the new, the file of a place in another one or the
    /// line of one out of sight, and how many are left when more than this one.
    pub(super) fn next_edit_line(&mut self, next: &NextEdit) -> LineSuggestion {
        let buffer = self.view.state().buffer();
        let here = next.path == self.path;
        let place = buffer.position(next.start).line;
        let elsewhere = if next.typed_path == self.path {
            buffer.position(next.typed_end).line
        } else {
            self.view.state().primary().head.line
        };
        let in_sight = here && self.view.shows_line(place);
        let line = if in_sight { place } else { elsewhere };
        let mut text = format!("{} {BECOMES} {}", next.old, next.new);
        let file = next.path.file_name().map(|name| name.to_string_lossy());
        if let Some(file) = file.filter(|_| !here) {
            text = format!("{text} {AND} {file}");
        } else if !in_sight {
            let number = place.saturating_add(1);
            text = format!("{text} {AND} {} {number}", Text::NextEditLine.get());
        }
        if next.left > 1 {
            text = format!("{text} {AND} {} {}", next.left, Text::NextEditLeft.get());
        }
        LineSuggestion {
            line,
            text,
            accept: Text::NextEditAccept.get().to_owned(),
        }
    }
}

impl Theme {
    /// The editor's colours and font, from the theme's tokens.
    pub(crate) fn view_style(&self) -> ViewStyle {
        ViewStyle {
            font: egui::FontId::monospace(self.type_scale.code.size),
            background: self.color(Token::SurfaceEditor),
            current_line: self.color(Token::SurfaceCurrentLine),
            selection: self.color(Token::SelectFocus),
            text: self.color(Token::TextCode),
            line_number: self.color(Token::TextFaint),
            caret: self.color(Token::Accent),
            added: self.color(Token::DiffAdded),
            removed: self.color(Token::StatusErrorBg),
            removed_text: self.color(Token::TextOnError),
            paused_line: self.color(Token::DebugPausedLine),
            paused_mark: self.color(Token::StatusWarn),
            breakpoint: self.color(Token::StatusError),
            indent_guide: self.color(Token::Border),
            added_mark: self.color(Token::StatusOk),
            modified_mark: self.color(Token::StatusWarn),
            removed_mark: self.color(Token::StatusError),
            inlay: self.color(Token::TextFaint),
            note_error: self.color(Token::StatusError),
            note_warning: self.color(Token::StatusWarn),
            lightbulb: self.color(Token::Accent),
            scroll_thumb: self.color(Token::Border),
            scroll_thumb_active: self.color(Token::TextFaint),
        }
    }
}

impl Shell {
    /// The editor's second pane (P4-32), while the layout splits the editor: made from the open
    /// file when the split starts, its text kept as the first pane's while both show one file;
    /// a click in it makes it the pane being edited. Draws it and gives what it asked for.
    pub(super) fn second_pane(&mut self, ui: &mut Ui) {
        let split = self.layout().split;
        if split == Split::None || self.centre_tab != CentreTab::Editor {
            self.features.editors.second = None;
            return;
        }
        let Some(editor) = &self.features.editors.editor else {
            return;
        };
        let theme = &self.theme;
        let second = match &mut self.features.editors.second {
            Some(second) => second,
            None => match self.session.context().workbench.open() {
                Some(open) => self.features.editors.second.insert(Editor::new(
                    Id::unique(Area::SecondPane),
                    open,
                    theme,
                )),
                None => return,
            },
        };
        let focused = ui.memory(|m| m.has_focus(second.view.id()));
        if second.path == editor.path && !focused {
            let text = editor.view.state().buffer().text();
            if second.view.state().buffer().text() != text {
                second.view.state_mut().replace_text(&text);
            }
        }
        let wrap = editor.view.wrap();
        second.view.set_wrap(wrap);
        let style = theme.view_style();
        let panel = match split {
            Split::Down => egui::Panel::bottom(Id::unique(Area::SecondPane))
                .exact_size((ui.available_height() / 2.0).floor()),
            Split::Right | Split::None => egui::Panel::right(Id::unique(Area::SecondPane))
                .exact_size((ui.available_width() / 2.0).floor()),
        };
        panel
            .frame(egui::Frame::NONE.fill(theme.color(Token::SurfaceEditor)))
            .show(ui, |ui| {
                name_area(ui, accesskit::Role::Pane, Text::SecondPane);
                // Its hovers and completions are the pane being edited's to ask for.
                let _ = second.show(ui, theme, &style);
            });
        if ui.memory(|m| m.has_focus(second.view.id())) {
            self.swap_panes(ui.ctx());
        }
    }

    /// Makes the second pane the one being edited and the first the second: its file is opened
    /// in the workbench, after the first pane's edits are sent.
    fn swap_panes(&mut self, ctx: &egui::Context) {
        let (Some(mut first), Some(mut second)) = (
            self.features.editors.editor.take(),
            self.features.editors.second.take(),
        ) else {
            return;
        };
        if let Some(text) = first.unsent() {
            let path = first.path.clone();
            let _: Option<()> = self.run(UPDATE_FILE, &UpdateFileParams { path, text });
        }
        first.view.set_id(Id::unique(Area::SecondPane));
        second.view.set_id(Id::unique(EDITOR_AREA));
        if first.path == second.path {
            self.features.editors.editor = Some(second);
            self.features.editors.second = Some(first);
        } else {
            let (from, to) = (first.path.clone(), second.path.clone());
            let offset = second.caret_offset();
            self.features.editors.editor = Some(first);
            self.features.editors.parked.insert(to.clone(), second);
            self.jump(Jump { path: to, offset });
            self.sync_editor();
            self.features.editors.second = self.features.editors.parked.remove(&from);
        }
        ctx.memory_mut(|m| m.request_focus(Id::unique(EDITOR_AREA)));
    }

    /// The outline panel beside the editor (P4-32): the open file's symbols, the one the caret
    /// is in marked; a click goes to one.
    pub(super) fn outline_panel(&mut self, ui: &mut Ui) {
        if self.layout().outline != Outline::Shown || self.centre_tab != CentreTab::Editor {
            return;
        }
        let Some(editor) = &self.features.editors.editor else {
            return;
        };
        let Some(open) = self.session.context().workbench.open() else {
            return;
        };
        let theme = &self.theme;
        let caret = editor.caret_offset();
        let current = open
            .outline()
            .iter()
            .rposition(|symbol| symbol.range.span.start <= caret);
        let mut chosen = None;
        egui::Panel::right(Id::unique(Area::Outline))
            .default_size(OUTLINE_WIDTH)
            .frame(
                egui::Frame::NONE
                    .fill(theme.color(Token::SurfacePanel))
                    .inner_margin(theme.space(1)),
            )
            .show(ui, |ui| {
                name_area(ui, accesskit::Role::Pane, Text::Outline);
                Topic::Outline.heading_with_help(ui, theme, Text::Outline);
                if open.outline().is_empty() {
                    theme.note(ui, Text::NoOutline);
                }
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for (index, symbol) in open.outline().iter().enumerate() {
                        let row = ui.selectable_label(current == Some(index), &symbol.name);
                        if row.clicked() {
                            chosen = Some(Jump {
                                path: symbol.range.path.clone(),
                                offset: symbol.range.span.start,
                            });
                        }
                    }
                });
            });
        if let Some(jump) = chosen {
            self.jump(jump);
        }
    }

    /// Reads the editor's inlay hints again when its file's analysis changed (P4-34): each
    /// parameter's name before the argument passed as it.
    pub(super) fn refresh_inlays(&mut self) {
        self.with_editors(|editors, commands| editors.refresh_inlays(commands));
    }

    /// Marks in the editor's gutter its file's changes against the text at `HEAD` (P4-35);
    /// none outside a repository or for a file `HEAD` does not have.
    pub(super) fn mark_changes(&mut self) {
        self.with_editors(|editors, commands| editors.mark_changes(commands));
    }

    /// Brings the editor up to date with the open file: a new view for another file, the caret
    /// moved for another `file.open` of the same one, none for no file.
    pub(super) fn sync_editor(&mut self) {
        let theme = &self.theme;
        let mut commands = Commands::new(&mut self.session, &mut self.notice);
        self.features.editors.sync_editor(&mut commands, theme);
        self.take_editor_requests();
    }

    /// Gives egui a system font for each character of the editor's text that the bundled fonts
    /// lack: the whole text of a file just opened, then the caret's line as it is edited.
    pub(super) fn cover_characters(&mut self, ctx: &egui::Context) {
        self.features
            .editors
            .cover_characters(&mut self.system_fonts, ctx);
    }

    /// Where the caret is in the open file `path`, the start for one never drawn.
    pub(super) fn caret_in(&self, path: &Path) -> usize {
        let editors = &self.features.editors;
        let shown = editors.editor.as_ref().filter(|e| e.path == path);
        editors
            .parked
            .get(path)
            .or(shown)
            .map_or(0, Editor::caret_offset)
    }

    /// Draws the code editor with its breadcrumb, the debugger's marks, the problems' notes and
    /// the next suggested edit, and runs what it asked for; false, with nothing drawn, while no
    /// file is open.
    pub(super) fn code_editor(&mut self, ui: &mut Ui) -> bool {
        let wrap = match self.layout().soft_wrap {
            SoftWrap::Off => Wrap::Off,
            SoftWrap::Width => Wrap::Width,
        };
        let theme = &self.theme;
        let Some(editor) = &mut self.features.editors.editor else {
            return false;
        };
        let Workspace {
            workbench, preview, ..
        } = self.session.context();
        editor.view.set_wrap(wrap);
        let file = workbench
            .root()
            .and_then(|root| editor.path.strip_prefix(root).ok())
            .map(Path::to_path_buf);
        if let Some(file) = &file {
            editor.mark_debugger(preview.debugger(), file);
        }
        editor.breadcrumb(ui, theme, workbench.root(), workbench.open());
        editor.view.set_key_mode(self.settings.key_mode);
        editor.view.set_notes(editor.line_notes(workbench));
        let suggestion = workbench
            .next_edit()
            .map(|next| editor.next_edit_line(&next));
        editor.view.set_suggestion(suggestion);
        let mut requests = editor.show(ui, theme, &theme.view_style());
        requests.extend(editor.clicked_note(workbench));
        let clicked = editor.view.take_gutter_click();
        if let (Some(file), Some(line)) = (file, clicked) {
            let line = u32::try_from(line.saturating_add(1)).unwrap_or(u32::MAX);
            let breakpoint = DebugAction::Breakpoint { file, line };
            if let Some(request) = breakpoint.run(&mut self.commands()) {
                self.request(request);
            }
        }
        // The panels drawn before the editor this frame show what the requests change on
        // the next.
        if !requests.is_empty() {
            ui.ctx().request_repaint();
        }
        self.handle(requests);
        true
    }
}

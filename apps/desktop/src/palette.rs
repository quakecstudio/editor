// SPDX-License-Identifier: GPL-3.0-or-later

//! The command palette (UI-10), as the approved mockup draws it
//! (`docs/design/mockups/04-command-palette.png`): a search over every command in the
//! registry, best match first, each row its summary with the matched characters in the
//! accent, its id and its shortcut; Enter runs the selected command, or first asks for its
//! parameters in a form made from its schema. A command whose precondition is not met is listed
//! greyed with the reason, and choosing it shows the reason instead of running it (UI-25).
//!
//! Every string comes from [`crate::strings`]; a test fails on a string literal here.

use std::ops::Range;

use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{
    self, Align, Align2, Color32, FontFamily, FontId, Id, Key, Layout, Modifiers, Order, RichText,
    Role, Sense, TextEdit, Ui, Vec2, WidgetInfo, accesskit,
};
use qs_commands::palette::{PaletteMatch, search};
use qs_commands::params::{self, Field, FieldKind, Input, Offer, Offers, SourceValues, plain};
use qs_commands::{CommandId, CommandInfo, Precondition, Preconditions, Session};
use qs_workbench::TASK_RUN;
use qs_workbench::terminal::{RunTaskParams, TaskInfo};
use serde_json::Value;

use crate::icons::Icon;
use crate::keymap;
use crate::shell::name_area;
use crate::strings::{self, Text, command_count};
use crate::theme::{Theme, Token};

/// The palette's width, in points, as in the mockup.
const WIDTH: f32 = 640.0;
/// How far below the window's top the palette opens, in points.
const TOP: f32 = 96.0;
/// The most rows shown before the list scrolls.
const ROWS: f32 = 8.0;
/// The most values a parameter's field lists below it (L-119).
const OFFERED: usize = 8;

/// A command chosen whose parameters are being entered.
#[derive(Clone, Debug)]
pub struct Prompt {
    /// The command.
    pub id: CommandId,
    summary: &'static str,
    /// Its parameters' fields.
    pub fields: Vec<Field>,
    /// What has been entered in each, in the same order.
    pub inputs: Vec<Input>,
    /// The values offered for each, in the same order (L-119): read from the workspace when
    /// the form shows and again when the field takes the keyboard; `None` until then.
    values: Vec<Option<Offers>>,
    /// The text field whose values are listed below it: the one that last took the keyboard.
    listing: Option<usize>,
}

/// The palette's state.
#[derive(Clone, Debug, Default)]
pub struct Palette {
    open: bool,
    query: String,
    selected: usize,
    prompt: Option<Prompt>,
    error: Option<String>,
    /// Whether the query field takes focus in the next frame.
    focus: bool,
    /// The open project's tasks, listed before the commands as Run task rows (P4-36).
    tasks: Vec<TaskInfo>,
}

impl Palette {
    /// Whether it is showing.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// Opens it, empty, on the first command, with the open project's `tasks` (P4-36).
    pub fn open(&mut self, tasks: Vec<TaskInfo>) {
        *self = Self {
            open: true,
            focus: true,
            tasks,
            ..Self::default()
        };
    }

    /// Opens it on `info`'s parameter prompt, as when a key runs a command that asks for its
    /// parameters (P4-32: `editor.go_to_line`).
    pub fn ask(&mut self, info: &CommandInfo) {
        self.open(Vec::new());
        self.choose(info);
    }

    /// Closes it.
    pub fn close(&mut self) {
        *self = Self::default();
    }

    /// The parameter prompt, while one is showing.
    pub fn prompt_mut(&mut self) -> Option<&mut Prompt> {
        self.prompt.as_mut()
    }

    /// The error of the last command run from it, if it failed.
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Shows the error a command run from the palette ended with, keeping it open.
    pub fn failed(&mut self, error: String) {
        self.error = Some(error);
    }

    /// Draws the palette over the window, if it is open, and returns the command to run with
    /// its parameters when one was chosen.
    pub fn show<C: Preconditions + SourceValues + 'static>(
        &mut self,
        ui: &Ui,
        id: Id,
        theme: &Theme,
        session: &mut Session<C>,
        keymap: &keymap::Keymap,
    ) -> Option<(CommandId, Value)> {
        if !self.open {
            return None;
        }
        if let Some(prompt) = &mut self.prompt {
            for (field, values) in prompt.fields.iter().zip(&mut prompt.values) {
                if values.is_none() {
                    *values = Some(session.offers(field));
                }
            }
        }
        let mut chosen = None;
        egui::Area::new(id)
            .role(accesskit::Role::Dialog)
            .accessible_name(Text::CommandPalette.get())
            .order(Order::Foreground)
            .anchor(Align2::CENTER_TOP, Vec2::new(0.0, TOP))
            .show(ui.ctx(), |ui| {
                egui::Frame::NONE
                    .fill(theme.color(Token::SurfaceRaised))
                    .stroke(egui::Stroke::new(1.0, theme.color(Token::BorderStrong)))
                    .corner_radius(theme.radius.card)
                    .inner_margin(theme.space(2))
                    .show(ui, |ui| {
                        ui.set_width(WIDTH);
                        ui.set_max_width(WIDTH);
                        chosen = match self.prompt.take() {
                            Some(prompt) => self.prompt_ui(ui, theme, prompt),
                            None => self.list_ui(ui, theme, session, keymap),
                        };
                        if let Some(error) = &self.error {
                            ui.label(RichText::new(error).color(theme.color(Token::StatusError)));
                        }
                    });
            });
        chosen
    }

    /// The search field and the matching commands.
    fn list_ui<C: Preconditions + 'static>(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        session: &Session<C>,
        keymap: &keymap::Keymap,
    ) -> Option<(CommandId, Value)> {
        let registry = session.registry();
        let total = registry.commands().count();
        let found = search(registry.commands(), &self.query);
        let tasks: Vec<&TaskInfo> = self
            .tasks
            .iter()
            .filter(|task| task_matches(task, &self.query))
            .collect();
        let rows = tasks.len().saturating_add(found.len());
        let (up, down, enter, escape) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::Escape),
            )
        });
        if escape {
            self.close();
            return None;
        }
        let last = rows.saturating_sub(1);
        if down {
            self.selected = self.selected.saturating_add(1).min(last);
        }
        if up {
            self.selected = self.selected.saturating_sub(1);
        }
        if up || down {
            self.error = None;
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(Icon::Search.char().to_string()));
            let field = TextEdit::singleline(&mut self.query)
                .hint_text(Text::SearchCommands.get())
                .frame(egui::Frame::NONE)
                .desired_width(WIDTH - 200.0);
            let response = ui.add(field);
            let response = response.accessible_name(Text::SearchCommands.get());
            if self.focus {
                response.request_focus();
                self.focus = false;
            }
            if response.changed() {
                self.selected = 0;
                self.error = None;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(command_count(found.len(), total))
                        .color(theme.color(Token::TextMuted)),
                );
            });
        });
        ui.separator();
        let mut clicked = None;
        egui::ScrollArea::vertical()
            .max_height(theme.size.row * ROWS)
            .show(ui, |ui| {
                for (index, task) in tasks.iter().enumerate() {
                    let selected = if index == self.selected {
                        Selection::Selected
                    } else {
                        Selection::Unselected
                    };
                    let response = theme.task_row(ui, task, selected);
                    if selected == Selection::Selected && (up || down) {
                        response.scroll_to_me(None);
                    }
                    if response.clicked() {
                        clicked = Some(index);
                    }
                }
                if rows == 0 {
                    ui.label(
                        RichText::new(Text::PaletteNoMatch.get())
                            .color(theme.color(Token::TextMuted)),
                    );
                }
                for (index, item) in found.iter().enumerate() {
                    let index = index.saturating_add(tasks.len());
                    let selected = if index == self.selected {
                        Selection::Selected
                    } else {
                        Selection::Unselected
                    };
                    let unmet = session.unmet_precondition(item.info);
                    let response = theme.row(ui, item, (selected, unmet), keymap);
                    if selected == Selection::Selected && (up || down) {
                        response.scroll_to_me(None);
                    }
                    if response.clicked() {
                        clicked = Some(index);
                    }
                }
            });
        ui.separator();
        theme.hints(ui);
        let pick = clicked.or_else(|| enter.then_some(self.selected))?;
        if let Some(task) = tasks.get(pick) {
            let params = RunTaskParams {
                name: task.name.clone(),
            };
            return Some((
                CommandId::new(TASK_RUN).ok()?,
                serde_json::to_value(params).ok()?,
            ));
        }
        let info = found.get(pick.checked_sub(tasks.len())?)?.info;
        if let Some(precondition) = session.unmet_precondition(info) {
            self.error = Some(Text::unmet(precondition).get().to_owned());
            return None;
        }
        self.choose(info)
    }

    /// Runs `info` when it takes no parameters, else opens its prompt; `game.play_installed`
    /// is asked with its dialog, which the shell opens (L-247).
    fn choose(&mut self, info: &CommandInfo) -> Option<(CommandId, Value)> {
        let fields = params::fields(info.params());
        if fields.is_empty() || info.id().as_str() == qs_workbench::PLAY_INSTALLED {
            return Some((info.id().clone(), Value::Object(serde_json::Map::new())));
        }
        let inputs: Vec<Input> = fields.iter().map(|f| Input::empty(&f.kind)).collect();
        let listing = inputs
            .iter()
            .position(|input| matches!(input, Input::Text(_)));
        self.prompt = Some(Prompt {
            id: info.id().clone(),
            summary: info.summary(),
            values: vec![None; fields.len()],
            fields,
            inputs,
            listing,
        });
        self.error = None;
        self.focus = true;
        None
    }

    /// The parameter form of `prompt`; Enter or Run makes the parameters, Escape or Cancel goes
    /// back to the list.
    fn prompt_ui(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        mut prompt: Prompt,
    ) -> Option<(CommandId, Value)> {
        let (enter, escape) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::Escape),
            )
        });
        ui.add(egui::Label::new(RichText::new(prompt.summary).strong()).wrap());
        ui.label(mono(prompt.id.as_str(), theme.color(Token::TextMuted)));
        ui.separator();
        let first_text = prompt
            .inputs
            .iter()
            .position(|input| matches!(input, Input::Text(_)));
        let focus = std::mem::take(&mut self.focus);
        for (index, (field, input)) in prompt.fields.iter().zip(&mut prompt.inputs).enumerate() {
            let offers = prompt
                .values
                .get(index)
                .and_then(Option::as_ref)
                .filter(|_| prompt.listing == Some(index));
            let focus = focus && first_text == Some(index);
            let taken = theme.field_ui(ui, focus, field, input, offers);
            // A field that takes the keyboard lists its values, read again from the workspace.
            if taken == Keyboard::Taken && prompt.listing != Some(index) {
                prompt.listing = Some(index);
                if let Some(values) = prompt.values.get_mut(index) {
                    *values = None;
                }
            }
        }
        ui.separator();
        let mut run = enter;
        let mut cancel = escape;
        ui.horizontal(|ui| {
            run |= ui.button(Text::PaletteRunButton.get()).clicked();
            cancel |= ui.button(Text::PaletteCancel.get()).clicked();
        });
        if cancel {
            self.error = None;
            self.focus = true;
            return None;
        }
        if run {
            // A value typed as its list shows it is the value it was offered as (L-119).
            let inputs: Vec<Input> = prompt
                .inputs
                .iter()
                .zip(&prompt.values)
                .map(|(input, values)| match (input, values) {
                    (Input::Text(text), Some(values)) => {
                        Input::Text(values.resolved(text).to_owned())
                    }
                    (other, _) => other.clone(),
                })
                .collect();
            match params::object(&prompt.fields, &inputs) {
                Ok(value) => {
                    let id = prompt.id.clone();
                    self.prompt = Some(prompt);
                    return Some((id, value));
                }
                Err(error) => self.error = Some(error.to_string()),
            }
        }
        self.prompt = Some(prompt);
        None
    }
}

impl Theme {
    /// One command's row: its summary with the matched characters in the accent, then its id and
    /// its shortcut on the right. A command whose precondition is not met is greyed, says why
    /// on hover, and is announced disabled with the reason (UI-25).
    fn row(
        &self,
        ui: &mut Ui,
        item: &PaletteMatch<'_>,
        (selection, unmet): (Selection, Option<Precondition>),
        keymap: &keymap::Keymap,
    ) -> egui::Response {
        let selected = selection == Selection::Selected;
        let reason = unmet.map(|precondition| Text::unmet(precondition).get());
        let height = self.size.row;
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click());
        // The row's name says the id, which tells commands with alike summaries apart.
        response.widget_info(|| {
            let name = match reason {
                Some(reason) => {
                    format!(
                        "{}: {} {reason}",
                        item.info.id().as_str(),
                        item.info.summary()
                    )
                }
                None => format!("{}: {}", item.info.id().as_str(), item.info.summary()),
            };
            WidgetInfo::selected(Role::Button, reason.is_none(), selected, name)
        });
        let response = match reason {
            Some(reason) => response.on_hover_text(reason),
            None => response,
        };
        if selected || response.hovered() {
            let fill = if selected {
                self.color(Token::SelectFocus)
            } else {
                self.color(Token::SurfacePanel)
            };
            ui.painter().rect_filled(rect, self.radius.control, fill);
        }
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(Vec2::new(self.space(1), 0.0)))
                .layout(Layout::left_to_right(Align::Center)),
        );
        let (text, accent) = if reason.is_some() {
            (self.color(Token::TextFaint), self.color(Token::TextMuted))
        } else {
            (self.color(Token::Text), self.color(Token::Accent))
        };
        // The id and the shortcut take their room on the right first; the summary is cut short
        // in what is left, so a long one never runs under them.
        child.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let shortcut = keymap
                .shortcut(item.info.id().as_str())
                .map(|s| ui.ctx().format_shortcut(&s));
            ui.add_sized(
                Vec2::new(48.0, height),
                egui::Label::new(
                    RichText::new(shortcut.unwrap_or_default()).color(self.color(Token::TextMuted)),
                ),
            );
            ui.label(highlighted(
                item.info.id().as_str(),
                &item.id_hits,
                self.color(Token::TextMuted),
                accent,
                &FontId::monospace(self.type_scale.body.size),
            ));
            if let Some(reason) = reason {
                ui.label(
                    RichText::new(reason)
                        .italics()
                        .color(self.color(Token::TextMuted)),
                );
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let summary = highlighted(
                    item.info.summary(),
                    &item.summary_hits,
                    text,
                    accent,
                    &FontId::proportional(self.type_scale.body.size),
                );
                ui.add(egui::Label::new(summary).truncate());
            });
        });
        response
    }

    /// One task's row: Run task and its name, then its command line on the right.
    fn task_row(&self, ui: &mut Ui, task: &TaskInfo, selection: Selection) -> egui::Response {
        let selected = selection == Selection::Selected;
        let height = self.size.row;
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click());
        let label = format!("{} {}", Text::RunTask.get(), task.name);
        response.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, &label));
        if selected || response.hovered() {
            let fill = if selected {
                self.color(Token::SelectFocus)
            } else {
                self.color(Token::SurfacePanel)
            };
            ui.painter().rect_filled(rect, self.radius.control, fill);
        }
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(Vec2::new(self.space(1), 0.0)))
                .layout(Layout::left_to_right(Align::Center)),
        );
        child.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(mono(&task.command, self.color(Token::TextMuted)));
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(
                    egui::Label::new(RichText::new(&label).color(self.color(Token::Text)))
                        .truncate(),
                );
            });
        });
        response
    }

    /// The keys the palette takes, as in the mockup's footer.
    fn hints(&self, ui: &mut Ui) {
        let muted = self.color(Token::TextMuted);
        ui.horizontal(|ui| {
            for (keys, text) in [
                (Text::KeyArrows, Text::PaletteMove),
                (Text::KeyEnter, Text::PaletteRun),
                (Text::KeyEscape, Text::PaletteClose),
            ] {
                ui.label(RichText::new(keys.get()).color(self.color(Token::Text)));
                ui.label(RichText::new(text.get()).color(muted));
            }
        });
    }

    /// The values `offers` holds for what `text` has typed, at most [`OFFERED`] of them, each
    /// with its note, in a list box of values; a click on one enters it.
    fn offers_ui(&self, ui: &mut Ui, text: &mut String, offers: &Offers) {
        let narrowed = offers.narrowed(text);
        let entered = |o: &&Offer| o.value == *text || o.label() == text.as_str();
        if narrowed.is_empty() || narrowed.first().is_some_and(entered) {
            return;
        }
        let mut taken = None;
        ui.vertical(|ui| {
            name_area(ui, accesskit::Role::ListBox, Text::CommandLineValues);
            for offer in narrowed.iter().take(OFFERED) {
                ui.horizontal(|ui| {
                    let value = RichText::new(offer.label()).monospace();
                    if ui.selectable_label(false, value).clicked() {
                        taken = Some(offer.value.clone());
                    }
                    if let Some(note) = &offer.note {
                        let note = RichText::new(note)
                            .small()
                            .color(self.color(Token::TextMuted));
                        ui.add(egui::Label::new(note).truncate().selectable(false));
                    }
                });
            }
        });
        if let Some(value) = taken {
            *text = value;
        }
    }

    /// One parameter's label, what it takes, and its input; with `focus` it takes the focus, as
    /// the first text field does when the form opens, so the parameter can be typed at once. A
    /// text field lists below it the `offers` that hold what is typed, the same values the
    /// command line offers (L-119); a click on one enters it.
    fn field_ui(
        &self,
        ui: &mut Ui,
        focus: bool,
        field: &Field,
        input: &mut Input,
        offers: Option<&Offers>,
    ) -> Keyboard {
        let mut keyboard = Keyboard::Kept;
        ui.horizontal(|ui| {
            ui.label(mono(&field.name, self.color(Token::Text)));
            if field.required {
                ui.label(
                    RichText::new(Text::PaletteRequired.get()).color(self.color(Token::TextMuted)),
                );
            }
        });
        let default = field.default.as_ref().map(plain);
        let help = strings::parameter_help(
            Text::kind(&field.kind).get(),
            field.description.as_deref(),
            default.as_deref(),
        );
        ui.add(
            egui::Label::new(
                RichText::new(help)
                    .small()
                    .color(self.color(Token::TextMuted)),
            )
            .wrap(),
        );
        match (&field.kind, input) {
            (FieldKind::Choice(choices), Input::Choice(picked)) => {
                ui.horizontal_wrapped(|ui| {
                    for (i, choice) in choices.iter().enumerate() {
                        let label = match &choice.value {
                            Value::String(s) => s.clone(),
                            other => other.to_string(),
                        };
                        let response = ui.selectable_label(*picked == Some(i), label);
                        let response = match &choice.description {
                            Some(description) => response.on_hover_text(description),
                            None => response,
                        };
                        if response.clicked() {
                            *picked = Some(i);
                        }
                    }
                    if picked.is_none() {
                        ui.label(
                            RichText::new(Text::PaletteChoose.get())
                                .color(self.color(Token::TextMuted)),
                        );
                    }
                });
            }
            (FieldKind::Boolean, Input::Bool(value)) => {
                let response = ui.checkbox(value, "");
                response.accessible_name(&field.name);
            }
            (_, Input::Text(text)) => {
                let response = ui.add(TextEdit::singleline(text).desired_width(WIDTH - 32.0));
                let response = response.accessible_name(&field.name);
                if focus {
                    response.request_focus();
                }
                if response.gained_focus() {
                    keyboard = Keyboard::Taken;
                }
                if let Some(offers) = offers {
                    self.offers_ui(ui, text, offers);
                }
            }
            (_, Input::Choice(_) | Input::Bool(_)) => {}
        }
        keyboard
    }
}

/// Whether a parameter's field took the keyboard this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Keyboard {
    /// It did: its values are read again and listed below it.
    Taken,
    /// It did not.
    Kept,
}

/// Whether every word of `query` is in the task's Run task row, ignoring case; an empty query
/// matches every task.
fn task_matches(task: &TaskInfo, query: &str) -> bool {
    let row = format!("{} {}", Text::RunTask.get(), task.name).to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|word| row.contains(word))
}

/// Whether a palette row is the one selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Selection {
    /// It is.
    Selected,
    /// Another is.
    Unselected,
}

/// `text` with the bytes of `hits` in `accent` and the rest in `color`.
pub(crate) fn highlighted(
    text: &str,
    hits: &[Range<usize>],
    color: Color32,
    accent: Color32,
    font: &FontId,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    let format = |color| TextFormat {
        font_id: font.clone(),
        color,
        ..TextFormat::default()
    };
    let mut at = 0;
    for hit in hits {
        let (start, end) = (hit.start.clamp(at, text.len()), hit.end.min(text.len()));
        job.append(text.get(at..start).unwrap_or_default(), 0.0, format(color));
        job.append(
            text.get(start..end).unwrap_or_default(),
            0.0,
            format(accent),
        );
        at = end.max(start);
    }
    job.append(text.get(at..).unwrap_or_default(), 0.0, format(color));
    job
}

/// `text` in the code font.
fn mono(text: &str, color: Color32) -> RichText {
    RichText::new(text)
        .family(FontFamily::Monospace)
        .color(color)
}

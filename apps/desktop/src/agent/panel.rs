// SPDX-License-Identifier: GPL-3.0-or-later

//! Drawing the agent panel: which agent runs, the threads, the task box and the proposed
//! changes.

use std::path::PathBuf;

use eframe::egui;
use eframe::egui::{RichText, Ui};
use qs_agent::{AgentProfile, Permit};
use qs_commands::{Precondition, Preconditions};
use qs_workbench::{HunkId, StagedHunk};

use super::setup::Setup;
use super::thread_view::RUNNING;
use super::{AgentPanel, Follow, Picked, Runs, ThreadIndex};
use crate::strings::{Text, icon_hint};
use crate::theme::{Theme, Token};

/// The characters of a thread's task its list row shows.
const TITLE_CHARS: usize = 24;

/// What the panel asks the window to do.
#[derive(Debug, PartialEq, Eq)]
pub enum AgentAction {
    /// Start a thread on this task.
    Start(String),
    /// Save the provider form.
    SaveSetup,
    /// Accept these hunks.
    Accept(Vec<HunkId>),
    /// Reject these hunks.
    Reject(Vec<HunkId>),
    /// Open this file at this line, from 1: a hunk's place.
    Open {
        /// The file.
        path: PathBuf,
        /// The line.
        line: usize,
    },
    /// Restore this checkpoint.
    Restore(qs_agent::CheckpointNumber),
    /// Answer the call this thread asks about.
    Permit(ThreadIndex, Permit),
    /// Use this profile from now on, kept in the project's settings.
    Profile(AgentProfile),
    /// List the threads kept in the project (P4-31).
    OpenHistory,
    /// Give the running game's frame as context.
    AttachScreenshot,
    /// Run a thread again from a message, edited: the thread, the message's index, its text.
    RunAgain(ThreadIndex, usize, String),
    /// Add Claude Code to the external agents and use it (P4-14).
    UseClaudeCode,
}

/// What the panel calls `profile`.
const fn profile_text(profile: AgentProfile) -> Text {
    match profile {
        AgentProfile::Ask => Text::AgentProfileAsk,
        AgentProfile::Write => Text::AgentProfileWrite,
        AgentProfile::Full => Text::AgentProfileFull,
    }
}

/// Whether a panel control can act now, and if not the first thing it waits for (UI-25).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gate {
    Open,
    Waits(Precondition),
}

impl Gate {
    /// The gate of a control that needs every one of `needs` met in `now`.
    pub(super) fn of(now: &impl Preconditions, needs: &[Precondition]) -> Self {
        needs
            .iter()
            .copied()
            .find(|&need| !now.is_met(need))
            .map_or(Self::Open, Self::Waits)
    }

    /// A small button labelled `text`, disabled with a tooltip saying why while the gate waits.
    pub(super) fn button(self, ui: &mut Ui, text: Text) -> egui::Response {
        match self {
            Self::Open => ui.small_button(text.get()),
            Self::Waits(need) => ui
                .add_enabled(false, egui::Button::new(text.get()).small())
                .on_disabled_hover_text(icon_hint(text.get(), Text::unmet(need).get())),
        }
    }
}

impl AgentPanel {
    /// Draws the panel: the provider form until one is set up, then the threads, the task box
    /// and the proposed changes; what was asked for. A control that cannot act in `now` is
    /// disabled, its tooltip saying why (UI-25): Run and History need a project, Attach
    /// screenshot the game running too.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        (staged, now): (&[StagedHunk], &impl Preconditions),
    ) -> Option<AgentAction> {
        if !self.has_agent() || self.setup.open {
            return self.setup_ui(ui, theme);
        }
        let needs_project = Gate::of(now, &[Precondition::Project]);
        let needs_game = Gate::of(now, &[Precondition::Project, Precondition::Game]);
        let mut action = self.options_row(ui, theme, needs_project, needs_game);
        if self.history.is_some() {
            return self.history_ui(ui, theme, staged).or(action);
        }
        self.thread_list(ui);
        action = self.shown_thread(ui, theme).or(action);
        if !self.images.is_empty() {
            theme.muted_wrapped(ui, Text::AgentImage.get());
        }
        action = self.task_box(ui, needs_project).or(action);
        if let Some(error) = &self.error {
            ui.label(RichText::new(error).color(theme.color(Token::StatusError)));
        }
        if !staged.is_empty() {
            action = theme.changes(ui, staged).or(action);
        }
        action
    }

    /// Whether there is an agent to run: a model provider set up, or an external agent.
    const fn has_agent(&self) -> bool {
        self.config.is_some() || !self.agents.is_empty()
    }

    /// The provider form, and until there is an agent to run, the offer to use Claude Code.
    fn setup_ui(&mut self, ui: &mut Ui, theme: &Theme) -> Option<AgentAction> {
        let mut action = None;
        if !self.has_agent() {
            theme.muted_wrapped(ui, Text::NoAgent.get());
            if ui.button(Text::AgentUseClaude.get()).clicked() {
                action = Some(AgentAction::UseClaudeCode);
            }
            theme.muted_wrapped(ui, Text::AgentClaudeNeeds.get());
            theme.muted_wrapped(ui, Text::AgentOrProvider.get());
        }
        if self.setup_form(ui, theme) {
            action = Some(AgentAction::SaveSetup);
        }
        // With an agent to run there is a panel to go back to without saving a provider.
        if self.has_agent() && ui.button(Text::PaletteCancel.get()).clicked() {
            self.setup = Setup::of(self.config.as_ref());
        }
        action
    }

    /// The row above the threads: the agent, its settings, Follow, History and the screenshot.
    fn options_row(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        needs_project: Gate,
        needs_game: Gate,
    ) -> Option<AgentAction> {
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            self.agent_picker(ui, theme);
            if ui.small_button(Text::AgentSettings.get()).clicked() {
                self.setup.open = true;
            }
            let mut follow = self.follow == Follow::On;
            if ui.checkbox(&mut follow, Text::AgentFollow.get()).changed() {
                self.follow = if follow { Follow::On } else { Follow::Off };
            }
            if needs_project.button(ui, Text::AgentHistory).clicked() {
                action = Some(AgentAction::OpenHistory);
            }
            if needs_game.button(ui, Text::AgentScreenshot).clicked() {
                action = Some(AgentAction::AttachScreenshot);
            }
        });
        action
    }

    /// A tab for each thread, the built-in agent's and then the external agents'; a click shows
    /// it.
    fn thread_list(&mut self, ui: &mut Ui) {
        let tab = |ui: &mut Ui, chosen: bool, task: &str, running: bool| {
            let title: String = task.chars().take(TITLE_CHARS).collect();
            let label = if running {
                format!("{RUNNING} {title}")
            } else {
                title
            };
            ui.selectable_label(chosen, label).clicked()
        };
        ui.horizontal_wrapped(|ui| {
            for (index, thread) in self.threads.iter().enumerate() {
                let chosen = self.selected == Some(index);
                if tab(ui, chosen, &thread.task, thread.running()) {
                    self.selected = Some(index);
                    self.external_selected = None;
                }
            }
            for (index, thread) in self.external.iter().enumerate() {
                let chosen = self.external_selected == Some(index);
                if tab(ui, chosen, thread.task(), thread.running()) {
                    self.external_selected = Some(index);
                    self.selected = None;
                }
            }
        });
    }

    /// The thread chosen, and while the built-in agent runs it, the box its next message is
    /// queued from; what a click in it asked for.
    fn shown_thread(&mut self, ui: &mut Ui, theme: &Theme) -> Option<AgentAction> {
        let restore = self
            .external_selected
            .and_then(|index| self.external.get_mut(index))
            .and_then(|thread| thread.ui(ui, theme))
            .map(AgentAction::Restore);
        let Some(index) = self.selected else {
            return restore;
        };
        let Some(thread) = self.threads.get_mut(index) else {
            return restore;
        };
        let asked = thread.thread_view(ui, theme, ThreadIndex::new(index), &mut self.editing);
        if thread.running() {
            thread.queue_box(ui, theme, &mut self.queue_text);
        }
        if matches!(asked, Some(AgentAction::RunAgain(..))) {
            self.history = None;
        }
        asked.or(restore)
    }

    /// The box a task is typed in, Run, and the profile its calls are decided by.
    fn task_box(&mut self, ui: &mut Ui, needs_project: Gate) -> Option<AgentAction> {
        let mut action = None;
        let task = ui.add(
            egui::TextEdit::multiline(&mut self.task)
                .hint_text(Text::AgentTaskHint.get())
                .desired_rows(2)
                .desired_width(f32::INFINITY),
        );
        task.accessible_name(Text::AgentTaskHint.get());
        ui.horizontal(|ui| {
            if needs_project.button(ui, Text::AgentRun).clicked() && !self.task.trim().is_empty() {
                action = Some(AgentAction::Start(std::mem::take(&mut self.task)));
            }
            let mut profile = self.permissions.profile;
            let picker = egui::ComboBox::from_id_salt(Text::AgentProfile.get())
                .selected_text(profile_text(profile).get())
                .show_ui(ui, |ui| {
                    for choice in [AgentProfile::Ask, AgentProfile::Write, AgentProfile::Full] {
                        ui.selectable_value(&mut profile, choice, profile_text(choice).get());
                    }
                });
            picker.response.accessible_name(Text::AgentProfile.get());
            if profile != self.permissions.profile {
                action = Some(AgentAction::Profile(profile));
            }
        });
        action
    }

    /// Which agent a new thread runs on: the model of the provider set up, or an external
    /// agent of `agent.external`, chosen from a list when there is more than one to choose.
    fn agent_picker(&mut self, ui: &mut Ui, theme: &Theme) {
        let builtin = self.config.as_ref().map(|config| config.model.clone());
        let name = |runs: Runs| match runs {
            Runs::Builtin => builtin.clone().unwrap_or_default(),
            Runs::External(index) => self
                .agents
                .get(index)
                .map_or_default(|agent| agent.name.clone()),
        };
        let mut choices: Vec<Runs> = builtin.iter().map(|_| Runs::Builtin).collect();
        choices.extend((0..self.agents.len()).map(Runs::External));
        if choices.len() < 2 {
            theme.muted_wrapped(ui, &name(self.runs));
            return;
        }
        let mut runs = self.runs;
        let picker = egui::ComboBox::from_id_salt(Text::Agent.get())
            .selected_text(name(runs))
            .show_ui(ui, |ui| {
                for choice in choices {
                    ui.selectable_value(&mut runs, choice, name(choice));
                }
            });
        picker.response.accessible_name(Text::Agent.get());
        if runs != self.runs {
            self.runs = runs;
            self.picked = Picked::ByModder;
        }
    }
}

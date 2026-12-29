// SPDX-License-Identifier: GPL-3.0-or-later

//! The built-in agent's part of the window: starting a thread, and an inline edit in the editor.

use std::path::{Path, PathBuf};

use eframe::egui;
use qs_layout::DockPanel;
use qs_workbench::OpenFileParams;

use super::Shell;
use crate::agent::{AgentAction, AgentPanel, ThreadIndex};
use crate::features::{Commands, ShellRequest};
use crate::strings::explain_task;

impl Shell {
    /// The agent panel.
    #[must_use]
    pub const fn agent(&self) -> &AgentPanel {
        &self.features.agent.panel
    }

    /// The report of agent thread `index`, once it has ended.
    #[must_use]
    pub fn agent_report(&self, index: ThreadIndex) -> Option<&qs_agent::RunReport> {
        self.features.agent.panel.report(index)
    }

    /// Asks the agent's model for an inline edit of `selection` in the editor's file at `path`
    /// (P4-10); its answer is shown when [`Shell::ui`] takes it.
    ///
    /// # Errors
    ///
    /// No provider set up, or no model.
    pub(super) fn start_inline(
        &mut self,
        path: &Path,
        selection: &str,
        instruction: &str,
    ) -> Result<(), String> {
        let file = self
            .features
            .editors
            .editor
            .as_ref()
            .map_or_default(|editor| editor.view.state().buffer().text());
        let ctx = self.ctx.clone();
        self.features
            .agent
            .start_inline((path, &file), selection, instruction, ctx)
    }

    /// Shows an inline edit's answer, or why there is none, in the editor.
    pub(super) fn show_inline(&mut self, answer: Result<String, String>) {
        if let Some(editor) = self.features.editors.editor.as_mut() {
            match answer {
                Ok(text) => editor.propose(&text),
                Err(why) => editor.inline_failed(why),
            }
        }
    }

    /// The agent panel, to drive its threads.
    pub const fn agent_mut(&mut self) -> &mut AgentPanel {
        &mut self.features.agent.panel
    }

    /// Keeps the agent's provider configuration in `file` (P4-07).
    pub fn set_agent_file(&mut self, file: PathBuf) {
        self.features.agent.panel.set_config_file(file);
    }

    /// Starts an agent thread on `task` over the open project (P4-09), each `@` mention it
    /// names attached (UI-8); why it could not.
    ///
    /// # Errors
    ///
    /// No project open, no provider set up, no model or no checkpoint.
    pub fn start_agent(&mut self, task: &str, ctx: &egui::Context) -> Result<(), String> {
        let settings = self.settings.file.clone();
        self.features
            .agent
            .start(&mut self.session, task, settings.as_deref(), ctx)
    }

    /// Starts an agent thread about `entity`, its state attached (Ask about this, UI-9); why
    /// it could not. Its field values are attached as they are, never read as mentions.
    ///
    /// # Errors
    ///
    /// As [`Self::start_agent`].
    pub fn ask_about(
        &mut self,
        entity: &qs_agent::EntityState,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        let settings = self.settings.file.clone();
        self.features
            .agent
            .ask_about(&mut self.session, entity, settings.as_deref(), ctx)
    }

    /// Asks the agent what `selection`, the lines `lines` of the editor's file at `path`, does
    /// (P4-14): a thread of its own, with the agent panel shown; why it did not start is said
    /// under the panel's task box.
    pub(super) fn explain(&mut self, path: &Path, selection: &str, lines: (usize, usize)) {
        let root = self.session.context().workbench.root();
        let file = root
            .and_then(|root| path.strip_prefix(root).ok())
            .unwrap_or(path)
            .display()
            .to_string();
        let task = explain_task(&file, lines, selection);
        let settings = self.settings.file.clone();
        let started = match self.ctx.clone() {
            Some(ctx) => {
                self.features
                    .agent
                    .ask(&mut self.session, &task, settings.as_deref(), &ctx)
            }
            None => Ok(()),
        };
        self.features.agent.panel.set_error(started.err());
        self.request(ShellRequest::ShowPanel(DockPanel::Agent));
    }

    /// Does what the agent panel asked for.
    pub(crate) fn agent_action(&mut self, action: AgentAction, ctx: &egui::Context) {
        if let AgentAction::Open { path, line } = action {
            self.open_in_editor(OpenFileParams {
                path,
                offset: None,
                line: Some(u32::try_from(line).unwrap_or(u32::MAX)),
                column: Some(1),
            });
            return;
        }
        let settings = self.settings.file.clone();
        let mut commands = Commands::new(&mut self.session, &mut self.notice);
        self.features
            .agent
            .apply(action, &mut commands, settings.as_deref(), ctx);
    }

    /// Runs what the agent's models asked for since the last frame (P4-09), and shows an inline
    /// edit's answer.
    pub(super) fn follow_agent(&mut self, ctx: &egui::Context) {
        if self.features.agent.panel.pump(&mut self.session) {
            ctx.request_repaint();
        }
        // A test drives the models by hand, outside a frame: what they named is taken here.
        if let Some(request) = self.features.agent.after(self.session.context(), ctx) {
            self.request(request);
        }
        self.ctx = Some(ctx.clone());
        if let Some(answer) = self.features.agent.take_inline() {
            self.show_inline(answer);
            ctx.request_repaint();
        }
    }
}

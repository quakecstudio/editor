// SPDX-License-Identifier: GPL-3.0-or-later

//! Running commands, and carrying out what a panel or a feature asked of the window.

use eframe::egui::{self, Ui};
use qs_layout::{DockPanel, Docks, ShowPanelParams, WhenShown};

use super::Shell;
use super::area::FocusNow;
use super::error::ShellError;
use crate::editors::EditorsFeature;
use crate::features::{BottomAction, Commands, FeatureAction, LeftAction, ShellRequest};
use crate::git_panel::TabShown;
use crate::map::feature::MapFeature;
use crate::pick::Answer;
use crate::project::{Jump, ProjectFeature};

impl Shell {
    /// Runs the command the command line made, and tells the line how it went.
    fn run_entered(&mut self, entered: Option<(String, serde_json::Value)>) {
        let Some((id, params)) = entered else {
            return;
        };
        match self.session.execute(id.as_str(), params) {
            Ok(_) => self.command_line.ran(id),
            Err(error) => self.command_line.failed(error.to_string()),
        }
    }

    /// Runs the command `id` with `params`, logging a failure; its output, `None` when it
    /// failed.
    pub(super) fn run<P: serde::Serialize, O: serde::de::DeserializeOwned>(
        &mut self,
        id: &str,
        params: &P,
    ) -> Option<O> {
        self.commands().run(id, params)
    }

    /// The commands the features run, and the toolbar's notice.
    pub(super) const fn commands(&mut self) -> Commands<'_> {
        Commands::new(&mut self.session, &mut self.notice)
    }

    /// Whether the Git tab is on screen.
    pub(super) fn git_shown(&self) -> TabShown {
        let layout = self.layout();
        let dock = layout.docks.place(DockPanel::Git);
        if layout.docks.shown(dock) == Some(DockPanel::Git) && layout.panel(dock).visible {
            TabShown::Shown
        } else {
            TabShown::Hidden
        }
    }

    /// Carries out what a dock region's panel asked for, after the frame drew it.
    pub(super) fn apply(&mut self, action: FeatureAction, ctx: &egui::Context) {
        match action {
            FeatureAction::Jump(jump) => self.jump(jump),
            FeatureAction::Map(map_actions) => {
                self.with_map(|map, commands| map.map_actions(commands, map_actions));
            }
            FeatureAction::Entity(action) => self.entity_action(action, ctx),
            FeatureAction::Bottom(BottomAction::Terminal(action)) => {
                action.run(&mut self.commands());
            }
            FeatureAction::Bottom(BottomAction::Git(action)) => {
                let shown = self.git_shown();
                let mut commands = Commands::new(&mut self.session, &mut self.notice);
                let request = self.features.git.apply(action, &mut commands, shown);
                self.request(request);
            }
            FeatureAction::Bottom(BottomAction::Debug(action)) => {
                if let Some(request) = action.run(&mut self.commands()) {
                    self.request(request);
                }
            }
            FeatureAction::Bottom(BottomAction::ProblemsAsExcerpts) => self.problems_as_excerpts(),
            FeatureAction::Bottom(BottomAction::Jump(_)) => {}
            FeatureAction::Agent(action) => self.agent_action(action, ctx),
            FeatureAction::Left(LeftAction::Open(folder)) => self.open_asked(&folder),
            FeatureAction::Left(LeftAction::Forget(folder)) => {
                self.features.project.forget_recent(&folder);
            }
            FeatureAction::Left(LeftAction::OpenFolder) => self.open_folder(),
            FeatureAction::Left(LeftAction::New) => self.ask_new_project(),
            FeatureAction::Left(LeftAction::Jump(_)) => {}
        }
    }

    /// Runs `call` on the editors' feature with the commands, then carries out what it asked
    /// of the window, in order.
    pub(super) fn with_editors<R>(
        &mut self,
        call: impl FnOnce(&mut EditorsFeature, &mut Commands<'_>) -> R,
    ) -> R {
        let mut commands = Commands::new(&mut self.session, &mut self.notice);
        let out = call(&mut self.features.editors, &mut commands);
        self.take_editor_requests();
        out
    }

    /// Carries out what the editors' feature asked of the window.
    pub(super) fn take_editor_requests(&mut self) {
        for request in self.features.editors.take_requests() {
            self.request(request);
        }
    }

    /// Runs `call` on the map's feature with the commands, then carries out what it asked of
    /// the window, in order.
    pub(super) fn with_map<R>(
        &mut self,
        call: impl FnOnce(&mut MapFeature, &mut Commands<'_>) -> R,
    ) -> R {
        let mut commands = Commands::new(&mut self.session, &mut self.notice);
        let out = call(&mut self.features.map, &mut commands);
        for request in self.features.map.take_requests() {
            self.request(request);
        }
        out
    }

    /// Carries out what a feature asked of the window or another feature, at once.
    pub(super) fn request(&mut self, request: ShellRequest) {
        match request {
            ShellRequest::Jump(jump) => self.jump(jump),
            ShellRequest::ShowLine { path, line } => {
                self.features.editors.pending_line = Some((path.clone(), line));
                self.jump(Jump { path, offset: 0 });
            }
            ShellRequest::ShowProjectLine { file, line } => self.show_line(&file, line),
            ShellRequest::RefreshEditor => {
                self.sync_editor();
                self.mark_changes();
            }
            ShellRequest::ShowCentre(tab) => self.centre_tab = tab,
            ShellRequest::OpenGameGuide => self.open_guide_to_missing_files(),
            ShellRequest::ShowPanel(panel) => {
                let params = ShowPanelParams {
                    panel,
                    when_shown: WhenShown::Keep,
                };
                let _: Option<Docks> = self.run(qs_layout::SHOW_PANEL, &params);
            }
        }
    }

    /// Runs the command `id` with `params`: its output, or why it failed.
    pub(super) fn attempt<P: serde::Serialize, O: serde::de::DeserializeOwned>(
        &mut self,
        id: &str,
        params: &P,
    ) -> Result<O, ShellError> {
        self.commands().attempt(id, params)
    }

    /// Runs the commands sent over the socket since the last frame (AGT-7), so the frame draws
    /// what they did.
    pub(super) fn answer_host(&mut self, ctx: &egui::Context) {
        if let Some(host) = &self.host
            && host.answer(&mut self.session) > 0
        {
            ctx.request_repaint();
        }
    }

    /// Reads what the terminal's tasks said since the last frame.
    pub(super) fn follow_terminal(&mut self, ctx: &egui::Context) {
        let mut commands = Commands::new(&mut self.session, &mut self.notice);
        if let Some(request) = self.features.terminal.poll(&mut commands, ctx) {
            self.request(request);
        }
    }

    /// Reads the repository's state again when the Git tab needs it.
    pub(super) fn refresh_git(&mut self) {
        let shown = self.git_shown();
        let mut commands = Commands::new(&mut self.session, &mut self.notice);
        self.features.git.refresh(&mut commands, shown);
    }

    /// Runs `call` on the project's feature with the commands.
    pub(super) fn with_project<R>(
        &mut self,
        call: impl FnOnce(&mut ProjectFeature, &mut Commands<'_>) -> R,
    ) -> R {
        let mut commands = Commands::new(&mut self.session, &mut self.notice);
        call(&mut self.features.project, &mut commands)
    }

    /// Draws the command line above the status bar and runs what was entered in it (UI-23). The
    /// map view is told what the line asks for that a click in it can give.
    pub(super) fn command_line_ui(&mut self, ui: &mut Ui, focus: FocusNow) {
        let entered = self
            .command_line
            .show(ui, &self.theme, &mut self.session, focus);
        self.run_entered(entered);
        let asking = self.command_line.asking(self.session.registry());
        self.features.map.map_editor.ask(asking);
    }

    /// Gives the command line what a click in the map view picked for it (UI-23).
    pub(super) fn answer_command_line(&mut self) {
        match self.features.map.map_editor.take_picked() {
            Some(Answer::Value(value)) => {
                let entered = self.command_line.picked(&mut self.session, value);
                self.run_entered(entered);
            }
            Some(Answer::GaveUp) => self.command_line.give_up(),
            None => {}
        }
    }
}

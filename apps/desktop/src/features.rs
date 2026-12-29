// SPDX-License-Identifier: GPL-3.0-or-later

//! The window's features (P6-41): each owns its state and the glue between its panel and its
//! commands, so the shell names none of them. A feature's panel draws from the state the frame
//! began with and returns what was asked; the feature acts after, through [`Commands`], and asks
//! the window or another feature for anything else with a [`ShellRequest`], which the shell
//! carries out at once and in order.

use std::path::PathBuf;

use eframe::egui::{self, RichText, Ui};
use qs_commands::{CommandError, Precondition, Session};
use qs_map_edit::MapDocument;
use qs_workbench::git::GIT_STATUS;
use qs_workbench::tools::PROJECT_SYMBOLS;
use qs_workbench::{CHECK_PROJECT, CONSOLE, SELECT, STEP_BY};
use qs_workbench::{FsLoader, OpenFile, PlayState, Preview, Workbench};

use crate::agent::AgentFeature;
use crate::agent::{AgentAction, AgentPanel};
use crate::debugger::DebuggerFeature;
use crate::debugger::{DebugAction, DebugInput};
use crate::editors::EditorsFeature;
use crate::entities::{self, EntityAction, Properties};
use crate::git_panel::GitFeature;
use crate::git_panel::{GitAction, GitView};
use crate::help::Topic;
use crate::icons::Icon;
use crate::map::editor::{MapAction, MapEditor};
use crate::map::feature::MapFeature;
use crate::project::ProjectFeature;
use crate::project::{self, Jump, ProblemFilter, SymbolScope};
use crate::shell::{Area, FocusNow};
use crate::shell::{CentreTab, ShellError, Workspace};
use crate::strings::Text;
use crate::terminal::TerminalFeature;
use crate::terminal::{TerminalAction, TerminalView};
use crate::theme::{Theme, Token};
use qs_layout::{DockPanel, Panel};

/// The features, each with its state.
pub(crate) struct Features {
    /// The agent panel and an inline edit's answer (P4-09, P4-10).
    pub(crate) agent: AgentFeature,
    /// The project: recent projects, a new project, export, settings and the game guide.
    pub(crate) project: ProjectFeature,
    /// The editors, the picker and the multibuffer.
    pub(crate) editors: EditorsFeature,
    /// The map view and editor, the outliner and the Properties panel.
    pub(crate) map: MapFeature,
    /// The Git tab (P4-35).
    pub(crate) git: GitFeature,
    /// The Terminal tab (P4-36).
    pub(crate) terminal: TerminalFeature,
    /// The Debugger tab and the console's box (P3-16).
    pub(crate) debugger: DebuggerFeature,
}

impl Features {
    /// The features, the agent's over `agent`.
    pub(crate) fn new(agent: AgentPanel) -> Self {
        Self {
            agent: AgentFeature::new(agent),
            project: ProjectFeature::default(),
            editors: EditorsFeature::default(),
            map: MapFeature::default(),
            git: GitFeature::default(),
            terminal: TerminalFeature::default(),
            debugger: DebuggerFeature::default(),
        }
    }

    /// Draws the panel the dock `panel` shows (P7-15), from the workspace as the frame began,
    /// and returns what it asked for, in the order the shell carries it out.
    pub(crate) fn region_ui(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        panel: Panel,
        dock: Dock<'_>,
        focus: FocusNow,
    ) -> Vec<FeatureAction> {
        match dock.workspace.layout.docks.shown(panel) {
            Some(shown) => self.panel_ui(ui, theme, shown, dock, focus),
            None => Vec::new(),
        }
    }

    /// Draws the panel `shown`; its heading takes the keyboard when `focus` says so.
    fn panel_ui(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        shown: DockPanel,
        dock: Dock<'_>,
        focus: FocusNow,
    ) -> Vec<FeatureAction> {
        let Dock {
            workspace,
            scope,
            map_shown,
            unmet,
        } = dock;
        let take = focus == FocusNow::Take;
        let workbench = &workspace.workbench;
        let preview = &workspace.preview;
        let map_editor = (map_shown == MapShown::Shown && workbench.map().is_some())
            .then_some(&mut self.map.map_editor);
        let left = |asked: LeftAction| match asked {
            LeftAction::Jump(to) => FeatureAction::Jump(to),
            asked => FeatureAction::Left(asked),
        };
        if unmet == Some(Precondition::Project) {
            let (title, topic) = panel_topic(shown);
            let heading = topic.heading_with_help(ui, theme, title);
            if take {
                heading.request_focus();
            }
            theme.note(ui, Text::unmet(Precondition::Project));
            return theme.project_buttons(ui).map(left).into_iter().collect();
        }
        match shown {
            DockPanel::Project => {
                let recent = (
                    self.project.recent_projects(),
                    self.project.error.as_deref(),
                );
                theme
                    .project_panel(ui, (workbench, recent), focus)
                    .map(left)
                    .into_iter()
                    .collect()
            }
            DockPanel::Symbols => {
                let heading = Topic::Symbols.heading_with_help(ui, theme, Text::Symbols);
                if take {
                    heading.request_focus();
                }
                let height = ui.available_height();
                scope
                    .symbols_ui(
                        ui,
                        theme,
                        workbench.open(),
                        workbench.project_symbols(),
                        height,
                    )
                    .map(FeatureAction::Jump)
                    .into_iter()
                    .collect()
            }
            DockPanel::Entities => {
                let heading = if unmet == Some(Precondition::Game) {
                    let heading = Topic::Entities.heading_with_help(ui, theme, Text::Entities);
                    theme.note(ui, Text::unmet(Precondition::Game));
                    heading
                } else {
                    let heading = Topic::Entities.heading_with_help(ui, theme, Text::Entities);
                    let asked = self.map.outliner.outliner(ui, theme, preview.entities());
                    if take {
                        heading.request_focus();
                    }
                    return asked.map(FeatureAction::Entity).into_iter().collect();
                };
                if take {
                    heading.request_focus();
                }
                Vec::new()
            }
            DockPanel::Map => match map_editor {
                Some(editor) => {
                    let heading = Topic::MapOutline.heading_with_help(ui, theme, Text::Map);
                    if take {
                        heading.request_focus();
                    }
                    let selected = workbench.map().and_then(MapDocument::selected);
                    vec![FeatureAction::Map(editor.outline_ui(ui, theme, selected))]
                }
                None => {
                    let heading = Topic::MapOutline.section(ui, theme, Text::MapOutlineIdle);
                    if take {
                        heading.request_focus();
                    }
                    Vec::new()
                }
            },
            DockPanel::Properties => {
                let (entity, map) = theme.properties_panel(
                    ui,
                    (workbench, preview),
                    (&mut self.map.properties, map_editor),
                    focus,
                );
                let mut actions = vec![FeatureAction::Map(map)];
                actions.extend(entity.map(FeatureAction::Entity));
                actions
            }
            DockPanel::Agent => {
                let heading = Topic::Agent.heading_with_help(ui, theme, Text::Agent);
                if take {
                    heading.request_focus();
                }
                self.agent
                    .panel
                    .ui(ui, theme, (&workbench.staged_hunks(), workspace))
                    .map(FeatureAction::Agent)
                    .into_iter()
                    .collect()
            }
            DockPanel::Problems
            | DockPanel::Console
            | DockPanel::Debugger
            | DockPanel::Terminal
            | DockPanel::Git => {
                let asked = theme.bottom_panel(
                    ui,
                    (shown, unmet),
                    (workbench, preview, &mut self.debugger.input),
                    (
                        &mut self.terminal.view,
                        &mut self.git.view,
                        &mut self.project.problem_filter,
                    ),
                    focus,
                );
                match asked {
                    Some(BottomAction::Jump(to)) => vec![FeatureAction::Jump(to)],
                    Some(asked) => vec![FeatureAction::Bottom(asked)],
                    None => Vec::new(),
                }
            }
        }
    }
}

/// Whether the map tab is shown in the centre, which puts the map's outline and keys in the
/// dock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MapShown {
    /// The centre shows the map.
    Shown,
    /// The centre shows another tab.
    Hidden,
}

/// What a dock region is drawn from: the workspace as the frame began, and the window's
/// choices its panels may change.
pub(crate) struct Dock<'a> {
    /// The workspace, read as the frame began.
    pub(crate) workspace: &'a Workspace,
    /// Which symbols the Symbols section lists.
    pub(crate) scope: &'a mut SymbolScope,
    /// Whether the centre shows the map.
    pub(crate) map_shown: MapShown,
    /// What the shown panel's command needs and the workspace lacks, if anything (L-116):
    /// a panel that needs a project says so in its body, one that needs the game says the
    /// game must be playing.
    pub(crate) unmet: Option<Precondition>,
}

/// What a dock region's panel asked for, carried out by the shell after the frame drew it.
pub(crate) enum FeatureAction {
    /// Open a file at a place.
    Jump(Jump),
    /// Edits of the open map.
    Map(Vec<MapAction>),
    /// What the Entities outliner or the Properties panel asked for.
    Entity(EntityAction),
    /// What a bottom tab asked for.
    Bottom(BottomAction),
    /// What the agent panel asked for.
    Agent(AgentAction),
    /// What the Project panel asked for.
    Left(LeftAction),
}

/// What a feature asks of the window or of another feature.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ShellRequest {
    /// Open a file at a place, as a panel's row does.
    Jump(Jump),
    /// Open `path` in the editor with its caret at `line`, from 1.
    ShowLine {
        /// The file.
        path: PathBuf,
        /// The line, from 1.
        line: u32,
    },
    /// Open `file`, relative to the project's directory, at `line`, from 1.
    ShowProjectLine {
        /// The file, relative to the project's directory.
        file: PathBuf,
        /// The line, from 1.
        line: u32,
    },
    /// Bring the editor up to date with the open file, its change marks included, after an
    /// action that may have changed it on disk.
    RefreshEditor,
    /// Show `panel` in its dock, opening the dock (P7-15).
    ShowPanel(DockPanel),
    /// Show the centre's `tab`.
    ShowCentre(CentreTab),
    /// Open the guide to the game's files when some are missing (P3-21).
    OpenGameGuide,
}

/// The commands a feature runs, and the toolbar's notice it may set.
pub(crate) struct Commands<'a> {
    session: &'a mut Session<Workspace>,
    notice: &'a mut Option<String>,
}

impl<'a> Commands<'a> {
    /// The commands of `session`, and the toolbar's `notice`.
    pub(crate) const fn new(
        session: &'a mut Session<Workspace>,
        notice: &'a mut Option<String>,
    ) -> Self {
        Self { session, notice }
    }

    /// The session, to read the workspace.
    pub(crate) const fn session(&self) -> &Session<Workspace> {
        self.session
    }

    /// The session, for a feature that runs commands through its own model, as the agent does.
    pub(crate) const fn session_mut(&mut self) -> &mut Session<Workspace> {
        self.session
    }

    /// Runs the command `id` with `params`, logging a failure; its output, `None` when it
    /// failed.
    pub(crate) fn run<P: serde::Serialize, O: serde::de::DeserializeOwned>(
        &mut self,
        id: &str,
        params: &P,
    ) -> Option<O> {
        match self.attempt(id, params) {
            Ok(output) => Some(output),
            Err(error) => {
                tracing::warn!(%error, command = id, "command failed");
                None
            }
        }
    }

    /// Runs the command `id` with `params`: its output, or why it failed.
    pub(crate) fn attempt<P: serde::Serialize, O: serde::de::DeserializeOwned>(
        &mut self,
        id: &str,
        params: &P,
    ) -> Result<O, ShellError> {
        serde_json::to_value(params)
            .map_err(ShellError::from)
            .and_then(|params| Ok(self.session.execute(id, params)?))
            .and_then(|output| Ok(serde_json::from_value(output)?))
    }

    /// Runs the command `id` with `params` as JSON.
    pub(crate) fn execute(
        &mut self,
        id: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, CommandError> {
        self.session.execute(id, params)
    }

    /// Puts `notice` on the toolbar, or clears it.
    pub(crate) fn set_notice(&mut self, notice: Option<String>) {
        *self.notice = notice;
    }

    /// Says on the toolbar that an edit failed.
    pub(crate) fn edit_failed(&mut self) {
        *self.notice = Some(Text::EditFailed.get().to_owned());
    }
}

/// A dock panel's status-bar icon (P7-15).
pub(crate) const fn panel_icon(panel: DockPanel) -> Icon {
    match panel {
        DockPanel::Project => Icon::Project,
        DockPanel::Symbols => Icon::Symbols,
        DockPanel::Entities => Icon::Entities,
        DockPanel::Map => Icon::MapOutline,
        DockPanel::Properties => Icon::Properties,
        DockPanel::Agent => Icon::Agent,
        DockPanel::Problems => Icon::Problems,
        DockPanel::Console => Icon::Console,
        DockPanel::Debugger => Icon::Debugger,
        DockPanel::Terminal => Icon::Terminal,
        DockPanel::Git => Icon::Git,
    }
}

/// The command a dock panel runs, whose preconditions are the panel's (L-114, L-116): its
/// status-bar button waits for a project when the command needs one, and its body says what
/// the command needs while it is missing. The Project, Map, Properties, Agent and Terminal
/// panels need nothing.
pub(crate) const fn panel_command(panel: DockPanel) -> Option<&'static str> {
    match panel {
        DockPanel::Symbols => Some(PROJECT_SYMBOLS),
        DockPanel::Problems => Some(CHECK_PROJECT),
        DockPanel::Git => Some(GIT_STATUS),
        DockPanel::Entities => Some(SELECT),
        DockPanel::Console => Some(CONSOLE),
        DockPanel::Debugger => Some(STEP_BY),
        DockPanel::Project
        | DockPanel::Map
        | DockPanel::Properties
        | DockPanel::Agent
        | DockPanel::Terminal => None,
    }
}

/// What a dock panel is: its title and its help.
pub(crate) const fn panel_topic(panel: DockPanel) -> (Text, Topic) {
    match panel {
        DockPanel::Project => (Text::Project, Topic::Project),
        DockPanel::Symbols => (Text::Symbols, Topic::Symbols),
        DockPanel::Entities => (Text::Entities, Topic::Entities),
        DockPanel::Map => (Text::Map, Topic::MapOutline),
        DockPanel::Properties => (Text::Properties, Topic::Properties),
        DockPanel::Agent => (Text::Agent, Topic::Agent),
        DockPanel::Problems => (Text::Problems, Topic::Problems),
        DockPanel::Console => (Text::Console, Topic::Console),
        DockPanel::Debugger => (Text::Debugger, Topic::Debugger),
        DockPanel::Terminal => (Text::Terminal, Topic::Terminal),
        DockPanel::Git => (Text::Git, Topic::Git),
    }
}

impl Theme {
    /// The Project panel: the open project's files, or how to open one; the row chosen, if any.
    /// Its heading takes the keyboard when `focus` says so.
    pub(crate) fn project_panel(
        &self,
        ui: &mut Ui,
        (workbench, (recent, error)): (&Workbench<FsLoader>, (&[PathBuf], Option<&str>)),
        focus: FocusNow,
    ) -> Option<LeftAction> {
        let project = Topic::Project.heading_with_help(ui, self, Text::Project);
        if focus == FocusNow::Take {
            project.request_focus();
        }
        let Some(root) = workbench.root() else {
            return self.no_project(ui, recent, error);
        };
        ui.label(RichText::new(project::root_name(root)).strong());
        let open = workbench.open().map(OpenFile::path);
        egui::ScrollArea::vertical()
            .id_salt(Area::Section(Text::Project))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let rows = project::Rows {
                    open,
                    unsaved: &|path| workbench.is_unsaved(path),
                    mark: self.color(Token::StatusWarn),
                    review: &|path| workbench.awaits_review(path),
                    review_mark: self.color(Token::Accent),
                };
                rows.tree_ui(ui, workbench.tree())
            })
            .inner
            .map(LeftAction::Jump)
    }

    /// The Properties panel: the selected entity's while the game runs, or the key editor of the
    /// open map's while the Map tab shows it (P5-06); what it asked for. Its heading takes the
    /// keyboard when `take`.
    pub(crate) fn properties_panel(
        &self,
        ui: &mut Ui,
        (workbench, preview): (&Workbench<FsLoader>, &Preview),
        (properties, map_editor): (&mut Properties, Option<&mut MapEditor>),
        focus: FocusNow,
    ) -> (Option<EntityAction>, Vec<MapAction>) {
        let mut entity_action = None;
        let mut map_actions = Vec::new();
        let first = if let Some(map_editor) = map_editor {
            let first = Topic::MapProperties.heading_with_help(ui, self, Text::Properties);
            let report = workbench.map().and_then(MapDocument::report);
            map_actions = map_editor.properties(ui, self, report);
            first
        } else if preview.state() == PlayState::Stopped {
            Topic::Properties.section(ui, self, Text::NotPlaying)
        } else {
            let first = Topic::Properties.heading_with_help(ui, self, Text::Properties);
            let pending = |edict, field: &str| preview.pending(edict, field).map(str::to_owned);
            let shown = entities::Shown::of(preview, &pending);
            entity_action = properties.properties(ui, self, &shown);
            first
        };
        if focus == FocusNow::Take {
            first.request_focus();
        }
        (entity_action, map_actions)
    }

    /// The Project section with no project open: an Open Folder button, why the last one did not
    /// open, and the recent projects, each a row that opens it, as Zed's welcome page offers them.
    pub(crate) fn no_project(
        &self,
        ui: &mut Ui,
        recent: &[PathBuf],
        error: Option<&str>,
    ) -> Option<LeftAction> {
        self.note(ui, Text::NoProject);
        let mut action = self.project_buttons(ui);
        if let Some(error) = error {
            ui.add(
                egui::Label::new(RichText::new(error).color(self.color(Token::StatusError))).wrap(),
            );
        }
        if recent.is_empty() {
            return action;
        }
        ui.add_space(self.space(2));
        ui.label(
            RichText::new(Text::RecentProjects.get())
                .small()
                .color(self.color(Token::TextMuted)),
        );
        for folder in recent {
            if let Some(chosen) = project::recent_row(ui, folder) {
                action = Some(chosen);
            }
        }
        action
    }

    /// Open Folder and New Project, side by side: the one clicked, if either.
    pub(crate) fn project_buttons(&self, ui: &mut Ui) -> Option<LeftAction> {
        ui.horizontal_wrapped(|ui| {
            let open = ui.button(Text::OpenFolderButton.get()).clicked();
            let new = ui.button(Text::NewProjectMenu.get()).clicked();
            match (open, new) {
                (true, _) => Some(LeftAction::OpenFolder),
                (false, true) => Some(LeftAction::New),
                (false, false) => None,
            }
        })
        .inner
    }

    /// A bottom panel, `shown`: the Problems list, the console, the Debugger, the terminals or Git,
    /// under its heading and help; what a click in it asked for, if anything.
    pub(crate) fn bottom_panel(
        &self,
        ui: &mut Ui,
        (shown, unmet): (DockPanel, Option<Precondition>),
        (workbench, preview, input): (&Workbench<FsLoader>, &Preview, &mut DebugInput),
        (terminal_view, git_view, problem_filter): (
            &mut TerminalView,
            &mut GitView,
            &mut ProblemFilter,
        ),
        focus: FocusNow,
    ) -> Option<BottomAction> {
        let problems = workbench.problems();
        let (title, topic) = panel_topic(shown);
        let heading = topic.heading_with_help(ui, self, title);
        if focus == FocusNow::Take {
            heading.request_focus();
        }
        match shown {
            DockPanel::Problems => {
                if !problems.is_empty() && ui.small_button(Text::OpenAsMultibuffer.get()).clicked()
                {
                    return Some(BottomAction::ProblemsAsExcerpts);
                }
                self.problems_ui(ui, problems, workbench.root(), problem_filter)
                    .map(BottomAction::Jump)
            }
            DockPanel::Console if unmet == Some(Precondition::Game) => {
                self.note(ui, Text::unmet(Precondition::Game));
                None
            }
            DockPanel::Console => input.console(ui, self, preview).map(BottomAction::Debug),
            DockPanel::Debugger => {
                // Breakpoints are set before the game runs, so the list stays under the note,
                // which says why stepping is off: no game, or an installed one (L-247).
                if let Some(precondition) = unmet {
                    self.note(ui, Text::unmet(precondition));
                }
                input
                    .debugger_ui(ui, self, preview)
                    .map(BottomAction::Debug)
            }
            DockPanel::Terminal => terminal_view
                .terminal_ui(ui, self, workbench.terminals())
                .map(BottomAction::Terminal),
            DockPanel::Git => {
                let open = workbench.open().map(|open| open.path().to_path_buf());
                git_view
                    .git_ui(ui, self, open.as_ref())
                    .map(BottomAction::Git)
            }
            DockPanel::Project
            | DockPanel::Symbols
            | DockPanel::Entities
            | DockPanel::Map
            | DockPanel::Properties
            | DockPanel::Agent => None,
        }
    }
}

/// What a click in the left panel asks for.
pub(crate) enum LeftAction {
    /// Open a file at a place.
    Jump(Jump),
    /// Open this project folder.
    Open(PathBuf),
    /// Take this folder off the recent projects (L-143).
    Forget(PathBuf),
    /// Ask for a project folder with the system's dialog.
    OpenFolder,
    /// Ask which game a new project is for, then make it.
    New,
}

/// What a click or a typed line in the bottom panel asks for.
pub(crate) enum BottomAction {
    /// Open the problem's place.
    Jump(Jump),
    /// What the Debugger tab or the console's box asked for.
    Debug(DebugAction),
    /// What the Terminal tab asked for.
    Terminal(TerminalAction),
    /// What the Git tab asked for.
    Git(GitAction),
    /// Show every problem as excerpts in the multibuffer (P4-33).
    ProblemsAsExcerpts,
}

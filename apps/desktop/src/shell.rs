// SPDX-License-Identifier: GPL-3.0-or-later

//! The window (UI-2): the toolbar, the left (Project, Entities), centre (editor, game), right
//! (Properties, agent) and bottom (Problems, Console, Debugger) panels, and the status bar,
//! laid out as the approved play-loop mockup (`docs/design/mockups/01-play-loop.png`).
//!
//! [`Shell::ui`] is one frame, as a list of steps, and each part of the window has a file under
//! `shell/`.
//!
//! The left panel lists the open project's files and symbols and the bottom panel its problems
//! (`qs-workbench`, [`crate::project`]); choosing one opens its file in the editor at that place.
//! Showing, hiding and resizing a panel and opening a project or a file run a
//! command (`qs-layout`, `qs-workbench`), so a menu, a keybinding, the CLI and the agent do it
//! the same way, and the layout is written back when it changes.
//!
//! Every string comes from [`crate::strings`]; a test fails on a string literal here.

mod agent;
mod area;
mod centre;
mod docks;
mod editor_requests;
mod editor_tab;
mod error;
#[cfg(test)]
mod for_tests;
mod game;
mod headings;
mod keys;
mod map_tab;
mod navigation;
mod play;
mod project;
mod requests;
mod status_bar;
mod toolbar;
mod workspace;

use area::MenuPlace;
pub(crate) use area::{Area, EDITOR_AREA, FocusNow, PointerHeld, name_area};
pub use area::{CentreTab, ZoomStep};
use docks::KeptLayout;
#[cfg(test)]
pub(crate) use docks::{commanded_size, dragged_size};
pub(crate) use editor_tab::{inlay_text, line_index};
pub use error::ShellError;
use game::GameWindow;
pub(crate) use game::PREVIEW_POLL;
pub(crate) use map_tab::MAP_BACKUP_INTERVAL;
use play::Played;
pub use workspace::Workspace;
use workspace::preview_config;

use std::path::{Path, PathBuf};

use eframe::egui::{self, Id, Ui, accesskit};
use eframe::egui_wgpu::RenderState;
use qs_commands::remote::Host;
use qs_commands::{CommandError, Precondition, RegisterError, Registry, Session};
use qs_editor_view::{KeyMode, Position};
use qs_install::Title;
use qs_layout::{Focus, Layout, Panel};
use qs_settings::SettingsFile;
use qs_templates::GitHub;
use qs_workbench::game_files::GameFiles;
use qs_workbench::{
    CHOOSE_GAME, CheckAfterTyping, ChooseGameParams, Config, FsLoader, PlayState, Preview,
    TAKE_CHECKED, Workbench,
};

use crate::about::AboutWindow;
use crate::agent::{AgentPanel, provider_model};
use crate::command_line::CommandLineView;
use crate::fallback::SystemFonts;
use crate::features::Features;
use crate::finder::FileFinder;
use crate::game_view::GameSlot;
use crate::keymap;
use crate::palette::Palette;
use crate::play_installed::PlayInstalled;
use crate::project::SymbolScope;
use crate::strings::Text;
use crate::theme::{Theme, Token};
use crate::update::UpdateNotice;

/// The window's state.
pub struct Shell {
    /// Runs the window's commands on what they work on: the layout, the open project and the
    /// play loop.
    session: Session<Workspace>,
    /// Each feature's state (P6-41): the panels' and the centre's.
    features: Features,
    theme: Theme,
    centre_tab: CentreTab,
    /// The layout as it was last drawn and written.
    kept: KeptLayout,
    /// Each panel's size as last drawn while shown, left, right and bottom.
    pub(crate) drawn: [Option<f32>; PANELS],
    /// The game that runs in this window, and where it was shown.
    game: GameWindow,
    /// The last play-loop command's error, or why New Random Map made no map (L-48), shown
    /// on the toolbar until the next one.
    notice: Option<String>,
    /// The command a key, the menu or a refused Play could not run, and the reason the toolbar
    /// says for it until it can (UI-25).
    refused: Option<(String, Text)>,
    /// What the last Play played: the open map, or the project (L-52).
    played: Played,
    /// The edits waiting for review as of the last frame (P7-18).
    review_seen: usize,
    /// What the user's settings and keymap files say.
    settings: UserFiles,
    /// Where the app's menu is: the system's menu bar, or the toolbar in the window (P3-44).
    menu: MenuPlace,
    /// The command palette.
    pub(crate) palette: Palette,
    /// The file finder.
    pub(crate) finder: FileFinder,
    /// The command line above the status bar (UI-23).
    pub(crate) command_line: CommandLineView,
    /// The Play Installed Game dialog (L-247).
    pub(crate) play_installed: PlayInstalled,
    /// The About window (P7-17).
    about: AboutWindow,
    /// The notice of a later release, and its window (P4-19).
    pub(crate) update: UpdateNotice,
    /// Whose symbols the Project panel lists: the open file's or the project's.
    symbol_scope: SymbolScope,
    /// The system's fonts, for characters the bundled ones lack.
    system_fonts: SystemFonts,
    /// The window's wgpu device and formats, which the map view draws with.
    render_state: Option<RenderState>,
    /// The socket other processes run the window's commands on (AGT-7), once it is served.
    host: Option<Host>,
    /// The window's egui context, to ask for a frame from another thread.
    ctx: Option<egui::Context>,
}

/// What the user's settings and keymap files say.
#[derive(Debug)]
struct UserFiles {
    /// The settings file, which keeps the game folder and the agent's permissions (P3-44,
    /// P4-30).
    file: Option<PathBuf>,
    /// The key bindings in force, the user's keymap file over the defaults (P4-37).
    keymap: keymap::Keymap,
    /// How the code editor reads keys (P4-37).
    key_mode: KeyMode,
}

/// How many panels the window has: the left, the right and the bottom one.
const PANELS: usize = 3;

impl Shell {
    /// The window with `layout`, kept in `layout_file`, drawn in `theme`, analysing projects as
    /// `config` says over their project files.
    ///
    /// # Errors
    ///
    /// [`RegisterError`] when the window's commands cannot be registered.
    pub fn new(
        layout: Layout,
        layout_file: Option<PathBuf>,
        theme: Theme,
        config: Config,
        check: CheckAfterTyping,
    ) -> Result<Self, RegisterError> {
        let mut registry = Registry::new();
        qs_layout::register(&mut registry)?;
        qs_workbench::register(&mut registry)?;
        qs_workbench::register_preview(&mut registry)?;
        qs_templates::register(&mut registry, std::sync::Arc::new(GitHub::new()))?;
        let game = GameSlot::default();
        game.set_place(layout.game_place_played());
        let workspace = Workspace {
            layout,
            // P3-35: the check after typing, off the frame in the app.
            workbench: Workbench::with_check(FsLoader, config, check),
            // ADR-0028: the game runs in this window when the layout puts it in the Game tab.
            preview: Preview::with_embedded(preview_config(), game.host()),
        };
        Ok(Self {
            session: Session::new(workspace, registry),
            features: Features::new(AgentPanel::new(Box::new(provider_model))),
            theme,
            centre_tab: CentreTab::default(),
            kept: KeptLayout::new(layout, layout_file),
            drawn: [None; PANELS],
            game: GameWindow::new(game),
            notice: None,
            refused: None,
            played: Played::Project,
            review_seen: 0,
            settings: UserFiles {
                file: None,
                keymap: keymap::Keymap::defaults(),
                key_mode: KeyMode::Standard,
            },
            menu: MenuPlace::default(),
            palette: Palette::default(),
            finder: FileFinder::default(),
            command_line: CommandLineView::default(),
            play_installed: PlayInstalled::default(),
            about: AboutWindow::default(),
            update: UpdateNotice::new(),
            symbol_scope: SymbolScope::default(),
            system_fonts: SystemFonts::new(&Theme::bundled_fonts()),
            render_state: None,
            host: None,
            ctx: None,
        })
    }

    /// Answers other processes' commands on `host` from now on, each frame, in the window's
    /// session (AGT-7): `quakec-ide mcp --connect` runs the agent's tools here.
    pub fn set_host(&mut self, host: Host) {
        self.host = Some(host);
    }

    /// The theme the window draws with.
    #[must_use]
    pub const fn theme(&self) -> &Theme {
        &self.theme
    }

    /// Draws with `theme` from the next frame, as the system's display settings changed.
    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
    }

    /// The layout as it is now.
    #[must_use]
    pub const fn layout(&self) -> &Layout {
        &self.session.context().layout
    }

    /// The window's command session.
    #[must_use]
    pub const fn session(&self) -> &Session<Workspace> {
        &self.session
    }

    /// The first precondition of the command `id` not met now (UI-25); `None` when it can run
    /// or no command has the id.
    #[must_use]
    pub fn unmet_precondition(&self, id: &str) -> Option<Precondition> {
        self.session
            .registry()
            .get(id)
            .and_then(|info| self.session.unmet_precondition(info))
    }

    /// Runs the command `id` with `params`, as the palette, a key or a script does.
    ///
    /// # Errors
    ///
    /// [`CommandError`] when the command is unknown, its parameters are wrong or it fails.
    pub fn execute(
        &mut self,
        id: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, CommandError> {
        self.session.execute(id, params)
    }

    /// The open project and file.
    #[must_use]
    pub const fn workbench(&self) -> &Workbench<FsLoader> {
        &self.session.context().workbench
    }

    /// The file in the editor and its primary caret, once the editor has drawn it.
    #[must_use]
    pub fn caret(&self) -> Option<(&Path, Position)> {
        self.features
            .editors
            .editor
            .as_ref()
            .map(|editor| (editor.path.as_path(), editor.view.state().primary().head))
    }

    /// The editor's text, edits included, once the editor has drawn a file.
    #[must_use]
    pub fn editor_text(&self) -> Option<String> {
        self.features
            .editors
            .editor
            .as_ref()
            .map(|editor| editor.view.state().buffer().text())
    }

    /// Gives the editor the keyboard, as a click in it does.
    pub fn focus_editor(&self, ctx: &egui::Context) {
        ctx.memory_mut(|m| m.request_focus(Id::unique(EDITOR_AREA)));
    }

    /// Reads the user's keymap file `file` over the default bindings, and reads it again
    /// whenever it changes (P4-37).
    pub fn set_keymap_file(&mut self, file: PathBuf) {
        let registry = self.session.registry();
        self.settings.keymap =
            keymap::Keymap::read(file, &|id: &str| keymap::bindable(registry, id));
        for problem in self.settings.keymap.problems() {
            tracing::warn!(%problem, "keymap");
        }
    }

    /// The key bindings in force.
    #[must_use]
    pub const fn keymap(&self) -> &keymap::Keymap {
        &self.settings.keymap
    }

    /// Reads and keeps the user's settings in `file` (P3-44): the game folder chosen before is
    /// Play's again when it still holds a game, and is left unused, as missing, when it does
    /// not.
    pub fn set_settings_file(&mut self, file: PathBuf) {
        let settings = SettingsFile::load(&file)
            .map_err(|error| tracing::warn!(%error, "settings not read"))
            .ok();
        self.settings.key_mode = settings
            .as_ref()
            .and_then(|s| s.editor.key_mode)
            .unwrap_or_default();
        self.update.read_settings(settings.as_ref(), &file);
        let saved = settings.map(|settings| {
            [
                (settings.game.folder, Title::Quake),
                (settings.game.hexen2_folder, Title::Hexen2),
            ]
        });
        self.features.agent.load_external(&file);
        self.settings.file = Some(file);
        // PRJ-3.14: each title's install, Quake's and Hexen II's.
        for (folder, title) in saved.into_iter().flatten() {
            let Some(path) = folder else { continue };
            let params = ChooseGameParams {
                path,
                title: Some(title),
            };
            let chosen: Option<GameFiles> = self.run(CHOOSE_GAME, &params);
            if chosen.is_some_and(|files| !files.state.plays()) {
                tracing::info!("the saved game folder no longer holds a game");
            }
        }
    }

    /// Starts the background update check, its state kept in `state_file` (P4-19): with
    /// `updates.check` unset or `off` in the settings read before, it does nothing.
    pub fn start_update_check(&mut self, state_file: PathBuf, ctx: &egui::Context) {
        self.update.start(state_file, ctx);
    }

    /// Puts the app's menu in the window, on the toolbar, for the systems with no menu bar of
    /// their own: Windows and Linux (P3-44).
    pub fn set_menu_in_window(&mut self) {
        self.menu = MenuPlace::InWindow;
    }

    /// The tab shown in the centre.
    #[must_use]
    pub const fn centre_tab(&self) -> CentreTab {
        self.centre_tab
    }

    /// Whether a command sent over the socket waits for a frame to run it (AGT-7).
    pub(crate) fn is_asked(&self) -> bool {
        self.host.as_ref().is_some_and(Host::is_asked)
    }

    /// Whether something runs whose events only a frame reads: an agent, or a game in a process of
    /// its own.
    pub(crate) fn has_events(&self) -> bool {
        let preview = &self.session.context().preview;
        self.features.agent.panel.running() > 0
            || (preview.state() != PlayState::Stopped && !preview.is_embedded())
    }

    /// Draws the window for one frame: what changed outside it first, then its parts from the
    /// top down, the centre in the space they leave, and the pickers over it all.
    pub fn ui(&mut self, ui: &mut Ui) {
        self.follow_zoom(ui.ctx());
        self.follow_agent(ui.ctx());
        self.answer_host(ui.ctx());
        self.follow_opened_paths(ui.ctx());
        self.follow_game(ui.ctx());
        // P3-35: the background check's results for the latest edit, once it has finished.
        if self.run::<_, bool>(TAKE_CHECKED, &serde_json::json!({})) == Some(true) {
            ui.ctx().request_repaint();
        }
        self.note_project();
        self.dock(ui);
        self.follow_terminal(ui.ctx());
        self.refresh_git();
        self.keys(ui);

        let focus = self.pending_focus();
        self.toolbar(ui);
        self.reset_notice(ui);
        self.dialogs(ui);
        let asked = self.status_bar(ui);
        self.answer_status(asked);
        self.follow_review();
        self.command_line_ui(ui, FocusNow::of(focus, Focus::CommandLine));
        for panel in [Panel::Left, Panel::Right, Panel::Bottom] {
            self.panel(ui, panel, FocusNow::of(focus, Focus::Panel(panel)));
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(self.theme.color(Token::SurfaceEditor)))
            .show(ui, |ui| {
                name_area(ui, accesskit::Role::Pane, Text::Centre);
                self.centre(ui, FocusNow::of(focus, Focus::Editor));
            });
        self.answer_command_line();

        self.palette_ui(ui);
        self.finder_ui(ui);
        self.picker_ui(ui);
        self.save_if_changed(PointerHeld::now(ui));
    }
}

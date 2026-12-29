// SPDX-License-Identifier: GPL-3.0-or-later

//! The play loop (P3-12): the preview host started on the open project's build, paused,
//! resumed, stepped, the map restarted and the progs reloaded after a save, as the toolbar,
//! the palette, the CLI and the agent ask through the `preview.*` commands.
//!
//! The model is Roblox Studio's and Unity's Play button: one control starts the game on the
//! project as it is, and a change saved while it plays reaches it without a restart.

use crate::precaches::MissingFileFound;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::Duration;

use qc_ide::Precached;
use qs_engine::{Client, EmbeddedHost, Flavour, WindowPlacement};
use serde::{Deserialize, Serialize};

use qs_commands::{Precondition, Preconditions};
use schemars::JsonSchema;

use crate::map::full_build::{FullBuild, Start};
use crate::{HasWorkbench, Workbench};
use qs_install::Title;

mod commands;
mod controls;
pub mod debug;
mod debugging;
pub mod dock;
pub mod engine;
pub mod entities;
mod error;
mod events;
mod full_swap;
pub mod game_files;
mod game_folders;
pub(crate) mod game_options;
pub mod installed;
mod map_changes;
mod program;
mod run_files;
pub mod scenario;
mod selection;
mod start;

pub use commands::{
    CONSOLE, ConsoleParams, DOCK, HeldEdit, PreviewStatus, Stopped, register_preview,
};
pub use controls::{OnLoss, PAUSE, RELOAD, RESTART, RESUME, ReloadParams, STEP, STOP};
use debug::Debugger;
pub use debugging::{
    BREAKPOINT, BreakpointParams, STEP_BY, StepBy, StepByParams, UNWATCH, UnwatchParams, WATCH,
    WATCH_NAMES, WatchName, WatchParams,
};
use dock::DockFrame;
pub use error::PreviewError;
pub use events::{ConsoleLine, POLL};
pub(crate) use game_folders::game_base;
pub use game_folders::{CHOOSE_GAME, ChooseGameParams, GAME, Installs};
pub use map_changes::SendLive;
pub(crate) use program::{LineProgram, refuse_another_game};
pub(crate) use run_files::{place_played, place_program, placed_program};
pub use selection::{
    FieldSet, PickParams, SELECT, SET_FIELD, SelectParams, SelectedEntity, SetFieldParams,
};
pub use start::{PLAY, PlayParams};

use entities::Entities;

/// The most console lines the preview keeps; older ones are dropped.
const CONSOLE_LINES: usize = 1000;
/// How long the host has to stop after `shutdown` before it is killed.
const SHUTDOWN_WAIT: Duration = Duration::from_secs(5);
/// How long `stop` waits between looks at whether the host has stopped.
const SHUTDOWN_POLL: Duration = Duration::from_millis(20);

/// Whether the game is running.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlayState {
    /// No host is running.
    #[default]
    Stopped,
    /// The host runs its frames.
    Playing,
    /// The host is paused between frames, or stopped in one at a breakpoint.
    Paused,
    /// The host runs but has not answered a command in time, so none is sent to it until it
    /// does; Stop ends it at once.
    #[serde(rename = "not answering")]
    NotAnswering,
}

/// How a game starts once its map has loaded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum GameStart {
    /// The game runs.
    #[default]
    Running,
    /// Start the game paused, with every entity where the map put it and no monster awake, until
    /// you resume or step it.
    Paused,
}

/// Where the preview finds the host and the game.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PreviewConfig {
    /// The preview host's executable; beside the app's own when `None` (`locate_host`).
    pub host: Option<PathBuf>,
    /// The app's executable, beside which the host is looked for.
    pub app: PathBuf,
    /// The game folder: Quake's, and Hexen II's too while it holds Hexen II and
    /// [`Self::hexen2_game`] is `None` (PRJ-3.14); the first install `qs-install` finds when
    /// `None`.
    pub game: Option<PathBuf>,
    /// Hexen II's game folder (PRJ-3.14).
    pub hexen2_game: Option<PathBuf>,
    /// Further words of the host's command line, such as `--nosound`.
    pub extra: Vec<String>,
}

impl PreviewConfig {
    /// This configuration with `installs` the folders each title plays from (PRJ-3.14).
    #[must_use]
    pub fn with_installs(self, installs: Installs) -> Self {
        Self {
            game: installs.quake,
            hexen2_game: installs.hexen2,
            ..self
        }
    }

    /// The configuration for the app at `app`: the host at `QS_PREVIEW_HOST` when it is set,
    /// else beside the app; the game at `QS_GAME_DIR` when it is set, else the first install
    /// found. The settings screen and the first-run guide (P3-21) set them later.
    #[must_use]
    pub fn from_env(app: PathBuf) -> Self {
        Self {
            host: std::env::var_os("QS_PREVIEW_HOST").map(PathBuf::from),
            app,
            game: std::env::var_os("QS_GAME_DIR").map(PathBuf::from),
            hexen2_game: None,
            extra: Vec::new(),
        }
    }
}

/// Where the game runs.
enum Host {
    /// The preview host's process, which the preview stops and waits for.
    Process(std::process::Child),
    /// The app's own process, in its window (ADR-0028); the embedded host stops it.
    Embedded,
}

/// What a running game plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Played {
    /// The open project's program, whose source the debugger reads and a save reloads.
    Project,
    /// An install's own game, its base game, an add-on or a mod (L-247): no source of the
    /// project's goes with it.
    Install,
}

/// A host that runs, and what it plays.
struct Live {
    /// The bridge to it.
    client: Client,
    host: Host,
    /// Whether it plays the open project or an install.
    played: Played,
    /// The map the game is on, from its last `map/loaded` (BRIDGE-3.1).
    map: Option<String>,
    /// The classnames of the map's entities the game loaded, in order (BRIDGE-4.13).
    classnames: Vec<String>,
    /// Whether the map editor's list of entities is the game's (P5-07).
    step: Step,
    /// How many of the map editor's changes have been sent, each of which may move the map's
    /// entities in the game (BRIDGE-4.13).
    edits: u64,
}

/// Whether the map editor's entities and the game's are in step (P5-07).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// Not yet compared since the map loaded.
    Unchecked,
    /// The same entities, in the same order.
    Same,
    /// Not the same: the editor's changes wait for the next compile.
    Apart,
}

/// The play loop's state: the host, when one runs, its state and its console.
pub struct Preview {
    config: PreviewConfig,
    live: Option<Live>,
    /// The game the project last played is for (ADR-0008), whose files are read first.
    flavour: Flavour,
    state: PlayState,
    console: VecDeque<ConsoleLine>,
    /// The last thing the loop did, for the toolbar: `Reloaded 0.9 s after save`.
    status: Option<String>,
    /// The game's edicts and the selected one.
    entities: Entities,
    /// What the reload held back would reset, from the host's dry run (BRIDGE-4.11, P3-10):
    /// each value lost, as `kind name: reason`. Empty when no reload waits.
    would_reset: Vec<String>,
    /// The precached files the last build found in neither the project nor the game
    /// (QCD-7.124): a failure that names one is said with the call that precaches it, and the
    /// sounds, which the game plays on without, are said in the console once Play starts.
    missing: Vec<(Precached, MissingFileFound)>,
    /// The classname of the edict a click in the game's window picked, for the shell to open
    /// its spawn function (P3-15).
    picked: Option<String>,
    /// The edits made while paused, which the host applies on resume (BRIDGE-4.4): each
    /// edict, field and the value as typed.
    pending: Vec<(u32, String, String)>,
    /// The breakpoints, where the game stopped, its stack and the watches.
    debugger: Debugger,
    /// The IDE's window as last told, and the placement last sent to the host.
    dock: (Option<DockFrame>, Option<WindowPlacement>),
    /// The full compile of the map Play from here started, swapped in when it is done (P7-02).
    full_build: Option<FullBuild>,
    /// A full compile asked for while one runs, which starts when it is done: only one runs.
    queued: Option<Start>,
    /// The app's own window as the game's host (ADR-0028), when the app can show the game.
    embedded: Option<Box<dyn EmbeddedHost>>,
}

impl core::fmt::Debug for Preview {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Preview")
            .field("state", &self.state)
            .field("running", &self.live.is_some())
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}

impl Preview {
    /// A preview with no host running. A game folder holding Hexen II, with none given for
    /// Hexen II, is Hexen II's too (PRJ-3.14), examined once here.
    #[must_use]
    pub fn new(mut config: PreviewConfig) -> Self {
        if config.hexen2_game.is_none()
            && let Some(folder) = &config.game
        {
            match Self::title_of_folder(folder) {
                Title::Hexen2 => config.hexen2_game = Some(folder.clone()),
                Title::Quake => {}
            }
        }
        Self {
            config,
            live: None,
            flavour: Flavour::Original,
            state: PlayState::Stopped,
            console: VecDeque::new(),
            status: None,
            entities: Entities::new(),
            picked: None,
            would_reset: Vec::new(),
            missing: Vec::new(),
            pending: Vec::new(),
            debugger: Debugger::new(),
            dock: (None, None),
            full_build: None,
            queued: None,
            embedded: None,
        }
    }

    /// A preview that can also show the game in the app's own window through `host`
    /// (ADR-0028): each Play asks it whether it shows the game now, and starts the game
    /// through it when it does, else in the preview host's process.
    #[must_use]
    pub fn with_embedded(config: PreviewConfig, host: Box<dyn EmbeddedHost>) -> Self {
        let mut preview = Self::new(config);
        preview.embedded = Some(host);
        preview
    }

    /// Whether the game that runs is shown in the app's own window.
    #[must_use]
    pub fn is_embedded(&self) -> bool {
        self.live
            .as_ref()
            .is_some_and(|live| matches!(live.host, Host::Embedded))
    }

    /// Docks the game's window beside the IDE's window `frame` (P3-11): the host is told
    /// with `window/place` when the placement changes, and the next game opens there. A host
    /// that cannot place its window (Wayland) is left where it opened.
    ///
    /// # Errors
    ///
    /// The bridge's error.
    pub fn dock(&mut self, frame: DockFrame) -> Result<(), PreviewError> {
        self.dock.0 = Some(frame);
        let placement = frame.placement();
        if self.dock.1 == Some(placement) {
            return Ok(());
        }
        let Some(client) = self.client() else {
            return Ok(());
        };
        if !client.offers("window/place") {
            return Ok(());
        }
        client.place_window(placement)?;
        self.dock.1 = Some(placement);
        Ok(())
    }

    /// Whether the game's window follows the IDE: no game runs, or its host places its window
    /// (BRIDGE-4.10).
    #[must_use]
    pub fn docks(&self) -> bool {
        self.live
            .as_ref()
            .is_none_or(|live| live.client.offers("window/place"))
    }

    /// Whether a game runs on the open project's program, not on an install's own (L-247).
    fn plays_project(&self) -> bool {
        self.live
            .as_ref()
            .is_some_and(|live| live.played == Played::Project)
    }

    /// Runs `command` in the game's console (`console`); its output comes as console lines.
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub(crate) fn console_command(&mut self, command: &str) -> Result<(), PreviewError> {
        self.push_line(&format!("] {command}"), "print");
        self.live_client()?.console(command)?;
        Ok(())
    }

    /// What the reload held back would reset (P3-10), each as `kind name: reason`; empty when
    /// no reload waits.
    #[must_use]
    pub fn would_reset(&self) -> &[String] {
        &self.would_reset
    }

    /// Whether the game runs, is paused or is stopped.
    #[must_use]
    pub fn state(&self) -> PlayState {
        match &self.live {
            Some(live) if !live.client.is_answering() => PlayState::NotAnswering,
            Some(_) | None => self.state,
        }
    }

    /// The last thing the loop did.
    #[must_use]
    pub fn status(&self) -> Option<&str> {
        self.status.as_deref()
    }

    /// Replaces the line [`Preview::status`] shows.
    pub(crate) fn set_status(&mut self, status: String) {
        self.status = Some(status);
    }

    /// The console's lines, oldest first.
    pub fn console(&self) -> impl Iterator<Item = &ConsoleLine> {
        self.console.iter()
    }

    /// The bridge client of the running host.
    pub fn client(&mut self) -> Option<&mut Client> {
        self.live.as_mut().map(|live| &mut live.client)
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Preconditions for Preview {
    /// The game is met while a host runs, the paused game while it is paused, whether or not
    /// the host is answering now, as [`Preview::set_field`] reads it, and the project's game
    /// while the host plays the open project, not an install; the preview has no project or
    /// map of its own.
    fn is_met(&self, precondition: Precondition) -> bool {
        match precondition {
            Precondition::Game => self.live.is_some(),
            Precondition::PausedGame => self.live.is_some() && self.state == PlayState::Paused,
            Precondition::ProjectGame => self.plays_project(),
            Precondition::Project | Precondition::Map => false,
        }
    }
}

/// A context the `preview.*` commands work on: one with a [`Workbench`] and a [`Preview`].
pub trait HasPreview: HasWorkbench {
    /// The workbench and the preview, together, for the commands that build and play.
    fn workbench_and_preview(&mut self) -> (&mut Workbench<Self::Loader>, &mut Preview);
}

#[cfg(test)]
impl Preview {
    /// A preview playing `running` on the map `map`, for tests of what is sent to its game.
    pub(crate) fn playing(running: qs_engine::Running, map: &str, classnames: &[&str]) -> Self {
        let mut preview = Self::new(PreviewConfig::default());
        preview.live = Some(Live {
            client: running.client,
            host: Host::Process(running.child),
            played: Played::Project,
            map: Some(map.to_owned()),
            classnames: classnames.iter().map(|&name| name.to_owned()).collect(),
            step: Step::Unchecked,
            edits: 0,
        });
        preview.state = PlayState::Playing;
        preview
    }
}

#[cfg(test)]
mod live_tests;
#[cfg(test)]
mod tests;

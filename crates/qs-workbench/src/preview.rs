// SPDX-License-Identifier: GPL-3.0-or-later

//! The play loop (P3-12): the preview host started on the open project's build, paused,
//! resumed, stepped, the map restarted and the progs reloaded after a save, as the toolbar,
//! the palette, the CLI and the agent ask through the `preview.*` commands.
//!
//! The model is Roblox Studio's and Unity's Play button: one control starts the game on the
//! project as it is, and a change saved while it plays reaches it without a restart.

use qs_commands::params::ValueSource;
use qs_units::DVec3;
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use qc_ide::{ModuleBuild, Precached};
use qc_progs::Game;
use qc_project::Loader;
use qs_engine::{
    Applied, Client, ClientError, EmbeddedHost, EntityTarget, ErrorCode, Flavour, Foes,
    InspectWhat, LaunchError, LaunchSpec, Look, Place, PlayerInput, RunRoot, RunRootError,
    StepKind, Until, Wading, WindowPlacement, locate_host, prepare_run_root,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use qs_commands::{
    Command, NoParams, Outcome, Precondition, Preconditions, RegisterError, Registry,
};
use schemars::JsonSchema;

use crate::export::ExportProject;
use crate::export::{MAP_FILES, MAPS_DIR, asset_files};
use crate::full_build::{FullBuild, Start};
use crate::games::GameName;
use crate::ids::{BreakpointId, Edict, WatchIndex};
use crate::map_compile::{MapCompile, MapLeaks, MapPlayFromHere, MapPortalsCommand};
use crate::map_playable::register_map_playable;
use crate::map_profile::{MapChooseProfile, MapProfiles, MapRunProfile};
use crate::testing::register_tests;
use crate::{
    DefKind, GameFolders, Gravity, HasWorkbench, LiveMap, ModuleBuilt, Reported, Workbench,
    WorkbenchError,
};
use qs_install::Title;
use qs_map::Entity;
use qs_map_edit::{LiveChange, MapGame as _, register_map_game};
use qs_map_light::Sidecars;

pub mod debug;
pub mod dock;
pub mod engine;
pub mod entities;
pub mod game_files;
pub(crate) mod game_options;
pub mod installed;
pub mod scenario;

use debug::{Debugger, Location, StopReason, Watch};
use dock::DockFrame;
use qs_sim::debug::resolve;

use entities::Entities;
use game_options::{GameOptions, GameOptionsError};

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
    /// The game is paused before a frame runs (BRIDGE-3.6): every entity is where the map
    /// put it, the monsters not yet awake, until it is resumed or stepped.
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

/// The folder each title plays from (PRJ-3.14): the one chosen or configured for it, `None`
/// for the first install of the title found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Installs {
    /// Quake's: the original game's, the rerelease's and QuakeWorld's.
    pub quake: Option<PathBuf>,
    /// Hexen II's.
    pub hexen2: Option<PathBuf>,
}

impl Installs {
    /// The folder `title` plays from.
    #[must_use]
    pub fn of(&self, title: Title) -> Option<&Path> {
        match title {
            Title::Quake => self.quake.as_deref(),
            Title::Hexen2 => self.hexen2.as_deref(),
        }
    }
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

/// One line the host's console printed (`console/line`, BRIDGE-3.1).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsoleLine {
    /// What it says.
    pub text: String,
    /// `print`, `dprint` or `error`, as the host sends it.
    pub level: String,
}

impl ConsoleLine {
    /// Whether the host printed it as an error.
    #[must_use]
    pub fn is_error(&self) -> bool {
        self.level == "error"
    }

    /// Whether the console's filter shows it: its text holds `filter`, without regard to case,
    /// or the filter is blank.
    #[must_use]
    pub fn matches(&self, filter: &str) -> bool {
        let filter = filter.trim();
        filter.is_empty() || self.text.to_lowercase().contains(&filter.to_lowercase())
    }
}

/// Why a preview command did not do what it was asked.
#[derive(Debug)]
pub enum PreviewError {
    /// No project is open, or it could not be built.
    Build(WorkbenchError),
    /// The project built no program, so there is nothing to play.
    NothingBuilt(Vec<ModuleBuilt>),
    /// Play failed on a file the program precaches that is in neither the project nor the game
    /// (QCD-7.124, L-151): the failure, the file and where it is precached, `defs.qc:12`.
    Precached {
        /// The failure, which names the file.
        failure: Box<PreviewError>,
        /// The file.
        file: String,
        /// Where the call that precaches it is.
        at: String,
    },
    /// The module's program could not be copied into the mod's folder, `build/<mod>/`, where
    /// the run root links it (L-173).
    PlaceProgram {
        /// The program, or its line map.
        from: PathBuf,
        /// Where it was to go.
        to: PathBuf,
        /// Why.
        error: std::io::Error,
    },
    /// The install has no game folder of that name (L-247).
    NoGameFolder {
        /// The name asked for.
        folder: String,
        /// The install's base directory looked in.
        base: PathBuf,
    },
    /// No game was found, or the folder given holds none.
    NoGame {
        /// The folder given, if any.
        folder: Option<PathBuf>,
        /// The game looked for.
        title: Title,
    },
    /// The program built declares no game's system definitions, so no engine loads it
    /// (PRJ-3.19).
    NoSystemDefinitions {
        /// The program.
        program: PathBuf,
        /// The game the project is for.
        plays: Game,
    },
    /// The program built is for another game than the one the project is for (PRJ-3.19).
    WrongGame {
        /// The program.
        program: PathBuf,
        /// The game its header names.
        built_for: Game,
        /// The game the project is for.
        plays: Game,
    },
    /// The run root could not be made.
    RunRoot(RunRootError),
    /// The host did not start or connect.
    Launch(LaunchError),
    /// The host answered a command with an error, or went away.
    Bridge(ClientError),
    /// The command needs a running host.
    NotRunning,
    /// Fields are edited only while the game is paused.
    NotPaused,
    /// The selected edict has no such field, or nothing is selected.
    NoField(String),
    /// The text is not a value of the field's type.
    BadValue {
        /// The field.
        field: String,
        /// Its type.
        kind: String,
    },
    /// A file the command writes could not be written.
    Write(PathBuf, std::io::Error),
    /// The player's box fits nowhere near the eye given: in or beside solid, or off the map.
    NoRoom(DVec3),
    /// The player's box fits nowhere near the map's own player start, whose origin this is.
    NoRoomAtStart(DVec3),
    /// The game, the players and the bots asked for do not make a game (L-86).
    GameOptions(GameOptionsError),
    /// The project's program has no statement on the line, so a breakpoint there would never
    /// stop the game (BRIDGE-4.9).
    NoStatement {
        /// The file.
        file: PathBuf,
        /// The line.
        line: u32,
    },
}

impl core::fmt::Display for PreviewError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Build(error) => write!(f, "{error}"),
            Self::NothingBuilt(modules) => {
                // L-168: the first error, where it is, then how many more there are.
                let failed = modules.iter().filter(|m| !m.built).count();
                let errors: Vec<&Reported> = modules
                    .iter()
                    .flat_map(|m| &m.problems)
                    .filter(|problem| problem.gravity == Gravity::Error)
                    .collect();
                let plural = |n: usize| if n == 1 { "" } else { "s" };
                write!(
                    f,
                    "the project built no program: {} error{} in {failed} module{}",
                    errors.len(),
                    plural(errors.len()),
                    plural(failed)
                )?;
                let Some(first) = errors.first() else {
                    return Ok(());
                };
                f.write_str(", the first ")?;
                if let Some(place) = &first.place {
                    let file = place.path.file_name().unwrap_or(place.path.as_os_str());
                    write!(
                        f,
                        "at {}:{}: ",
                        file.to_string_lossy(),
                        place.location.line()
                    )?;
                }
                write!(f, "{}: {}", first.code, first.message)
            }
            Self::Precached { failure, file, at } => write!(
                f,
                "{failure}: {at} precaches {file}, which is in neither the project nor the game"
            ),
            Self::PlaceProgram { from, to, error } => write!(
                f,
                "{} could not be copied to {}, the mod's folder the game plays: {error}",
                from.display(),
                to.display()
            ),
            Self::NoGameFolder { folder, base } => {
                write!(f, "{}: no game folder {folder} here", base.display())
            }
            Self::NoGame {
                folder: Some(path),
                title,
            } => write!(f, "{}: no {} game here", path.display(), title.name()),
            Self::NoGame {
                folder: None,
                title,
            } => {
                write!(f, "no {} install was found", title.name())
            }
            Self::NoSystemDefinitions { program, plays } => {
                let file = match plays {
                    Game::Quake | Game::QuakeWorld => "defs.qc",
                    Game::Hexen2 => "global.hc and entity.hc",
                };
                write!(
                    f,
                    "the program does not start with {}'s system definitions, the globals and \
                     fields its engine reads, so {} cannot load it: put {}'s {file} first in \
                     progs.src ({})",
                    plays.title(),
                    plays.title(),
                    plays.title(),
                    program.display()
                )
            }
            Self::WrongGame {
                program,
                built_for,
                plays,
            } => write!(
                f,
                "the program is built for {}, and the project is for {}: build it with {}'s \
                 system definitions, or name game = \"{}\" in quakec.toml ({})",
                built_for.title(),
                plays.title(),
                plays.title(),
                built_for.name(),
                program.display()
            ),
            Self::RunRoot(error) => write!(f, "{error}"),
            Self::Launch(error) => write!(f, "{error}"),
            Self::Bridge(error) => write!(f, "{error}"),
            Self::NotRunning => f.write_str("the game is not running"),
            Self::NotPaused => f.write_str("pause the game to edit its fields"),
            Self::NoField(field) => write!(f, "the selected entity has no field {field}"),
            Self::BadValue { field, kind } => write!(f, "{field} takes a {kind}"),
            Self::Write(path, error) => write!(f, "{}: {error}", path.display()),
            Self::NoRoom(eye) => {
                let [x, y, z] = eye.get();
                write!(
                    f,
                    "there is no room for the player at ({x} {y} {z}) or above or below it: \
                     move the camera out of the wall, the floor or the door or other entity it \
                     is in"
                )
            }
            Self::NoRoomAtStart(start) => {
                let [x, y, z] = start.get();
                write!(
                    f,
                    "there is no room for the player at the map's player start, ({x} {y} {z}), \
                     or above or below it: move the info_player_start out of the wall, the \
                     floor or the door or other entity it is in"
                )
            }
            Self::GameOptions(error) => write!(f, "{error}"),
            Self::NoStatement { file, line } => write!(
                f,
                "no statement is on line {line} of {}, so a breakpoint there would never stop \
                 the game",
                file.display()
            ),
        }
    }
}

impl std::error::Error for PreviewError {}

impl From<ClientError> for PreviewError {
    fn from(error: ClientError) -> Self {
        Self::Bridge(error)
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

    /// The breakpoints, where the game stopped, its stack and the watches.
    #[must_use]
    pub const fn debugger(&self) -> &Debugger {
        &self.debugger
    }

    /// Adds the breakpoint at `line` of `file`, relative to the project's root, or takes it
    /// away when there is one; set in or cleared from the running game too
    /// (`breakpoint/set`, `breakpoint/clear`).
    ///
    /// # Errors
    ///
    /// The bridge's error; the breakpoint is kept for the next game.
    pub(crate) fn toggle_breakpoint(&mut self, file: &Path, line: u32) -> Result<(), PreviewError> {
        match self.debugger.toggle(file, line) {
            Some(removed) => {
                if let (Some(id), Some(client)) = (removed.id, self.client()) {
                    client.clear_breakpoint(id)?;
                }
                Ok(())
            }
            // BRIDGE-4.9: the list follows the host's answer, so one it refuses is not kept.
            // One it did not answer in time stays, without an id: the host may still set it,
            // and the list must show where the game can stop.
            // L-247: a game played from its install has no source to stop in.
            None if self.plays_project() => {
                let set = self.set_breakpoint(file, line);
                if let Err(error) = &set
                    && !matches!(error, PreviewError::Bridge(ClientError::Timeout))
                {
                    self.debugger.toggle(file, line);
                }
                set
            }
            None => Ok(()),
        }
    }

    /// Whether a breakpoint is at `line` of `file`.
    #[must_use]
    pub(crate) fn has_breakpoint(&self, file: &Path, line: u32) -> bool {
        self.debugger
            .breakpoints()
            .iter()
            .any(|b| b.file == file && b.line == line)
    }

    /// Sets the breakpoint at `line` of `file` in the running game, keeping its id.
    fn set_breakpoint(&mut self, file: &Path, line: u32) -> Result<(), PreviewError> {
        let name = file.to_string_lossy().replace('\\', "/");
        let answer = self.live_client()?.set_breakpoint(&name, line)?;
        if let Some(breakpoint) = self.debugger.breakpoint_mut(file, line) {
            breakpoint.id = answer
                .get("id")
                .and_then(Value::as_u64)
                .map(BreakpointId::new);
            breakpoint.function = answer
                .get("location")
                .and_then(Location::from_value)
                .map(|l| l.function);
        }
        Ok(())
    }

    /// Sets every breakpoint in the game that started; one the host refuses is logged.
    fn set_breakpoints(&mut self) {
        let lines: Vec<_> = self
            .debugger
            .breakpoints()
            .iter()
            .map(|b| (b.file.clone(), b.line))
            .collect();
        for (file, line) in lines {
            if let Err(error) = self.set_breakpoint(&file, line) {
                tracing::debug!(%error, file = %file.display(), line, "breakpoint not set");
            }
        }
    }

    /// Adds the watch `expression`, read while the game is stopped in a frame.
    ///
    /// # Errors
    ///
    /// The bridge's error when it is read at once.
    pub fn watch(&mut self, expression: &str) -> Result<(), PreviewError> {
        self.debugger.watch(expression);
        self.read_watches()
    }

    /// Takes away watch `index`.
    pub fn unwatch(&mut self, index: WatchIndex) {
        self.debugger.unwatch(index);
    }

    /// Reads each watch's value while stopped in a frame (`evaluate`).
    fn read_watches(&mut self) -> Result<(), PreviewError> {
        if self.debugger.stopped().is_none() {
            return Ok(());
        }
        let expressions: Vec<String> = self
            .debugger
            .watches()
            .iter()
            .map(|w| w.expression.clone())
            .collect();
        let mut values = Vec::new();
        for expression in &expressions {
            let value = match self.live_client()?.evaluate(expression) {
                Ok(answer) => answer.get("value").map(|value| self.entities.show(value)),
                Err(error) => Some(error.to_string()),
            };
            values.push(value);
        }
        for (watch, value) in self.debugger.watches_mut().iter_mut().zip(values) {
            watch.value = value;
        }
        Ok(())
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

    /// Steps the game stopped in a frame by `kind`: a statement, into a call, over one or out
    /// to the caller (BRIDGE-4.3); a game paused between frames steps a frame.
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub fn step_by(&mut self, kind: StepKind) -> Result<(), PreviewError> {
        if self.debugger.stopped().is_none() {
            return self.step();
        }
        self.live_client()?.step(kind)?;
        Ok(())
    }

    /// The value typed for field `field` of edict `edict` while paused, which the game takes on
    /// resume.
    #[must_use]
    pub fn pending(&self, edict: Edict, field: &str) -> Option<&str> {
        self.pending
            .iter()
            .rev()
            .find(|(e, f, _)| *e == edict.get() && f == field)
            .map(|(_, _, value)| value.as_str())
    }

    /// The game's edicts and the selected one.
    #[must_use]
    pub const fn entities(&self) -> &Entities {
        &self.entities
    }

    /// Reads the game's edicts again (`inspect entities`).
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub fn refresh(&mut self) -> Result<(), PreviewError> {
        let answer = self.live_client()?.inspect(InspectWhat::Entities)?;
        self.entities.replace(&answer);
        Ok(())
    }

    /// Selects edict `edict`, reading its fields (`inspect edict`).
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub fn select(&mut self, edict: Edict) -> Result<(), PreviewError> {
        let answer = self
            .live_client()?
            .inspect(InspectWhat::Edict(edict.into()))?;
        self.entities.select(&answer);
        Ok(())
    }

    /// The folder Play reads `title` from (PRJ-3.14), when one was chosen
    /// (`preview.choose_game`) or configured: each title's own, Hexen II's the configured game
    /// folder too while it held Hexen II ([`Self::new`]). `None` for the first install of the
    /// title found.
    #[must_use]
    pub fn game_folder(&self, title: Title) -> Option<&Path> {
        match title {
            Title::Quake => self.config.game.as_deref(),
            Title::Hexen2 => self.config.hexen2_game.as_deref(),
        }
    }

    /// The folder chosen or configured for each title ([`Self::game_folder`]).
    #[must_use]
    pub fn installs(&self) -> Installs {
        Installs {
            quake: self.config.game.clone(),
            hexen2: self.config.hexen2_game.clone(),
        }
    }

    /// The game data read for a project that plays `game` (PRJ-3.14): the running game's while
    /// one runs on the project, else `game`'s; a game played from its install (L-247) is not the
    /// project's.
    const fn flavour_for(&self, game: GameName) -> Flavour {
        match &self.live {
            Some(live) if matches!(live.played, Played::Project) => self.flavour,
            Some(_) | None => game.flavour(),
        }
    }

    /// The title whose folder the map editor reads first for a project that plays `game`
    /// ([`Self::flavour_for`]).
    #[must_use]
    pub const fn title(&self, game: GameName) -> Title {
        self.flavour_for(game).title()
    }

    /// The title an install chosen at `folder` is of (PRJ-3.14): Hexen II's when it holds
    /// Hexen II, Quake's otherwise, so a folder of neither is refused as Quake's.
    #[must_use]
    pub fn title_of_folder(folder: &Path) -> Title {
        if Title::Hexen2.examine_folder(folder).is_some() {
            Title::Hexen2
        } else {
            Title::Quake
        }
    }

    /// Which games Quake's folder, or the first Quake install found, holds, whatever game the
    /// open project is for.
    #[must_use]
    pub fn games(&self) -> game_files::Games {
        game_files::Games::check(self.game_folder(Title::Quake))
    }

    /// What Quake's folder, or the installs found, offer a new project: the games and the
    /// rerelease's add-ons ([`game_files::Starters::check`]).
    #[must_use]
    pub fn starters(&self) -> game_files::Starters {
        game_files::Starters::check(self.game_folder(Title::Quake))
    }

    /// The base directory the game's files are read from for a project that plays `game`
    /// ([`Self::game_base`]); `None` when no install is found.
    #[must_use]
    pub fn game_base_path(&self, game: GameName) -> Option<std::path::PathBuf> {
        self.game_base(game).ok().map(|base| base.path)
    }

    /// What the reload held back would reset (P3-10), each as `kind name: reason`; empty when
    /// no reload waits.
    #[must_use]
    pub fn would_reset(&self) -> &[String] {
        &self.would_reset
    }

    /// Selects the edict under the point `x`, `y` of the game's window, fractions from its top
    /// left (`pick`); the edict, or `None` when the pick hit none.
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub fn pick(&mut self, x: f64, y: f64) -> Result<Option<u32>, PreviewError> {
        let answer = self.live_client()?.pick(x, y)?;
        let Some(edict) = answer
            .get("edict")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .filter(|&n| n != 0)
        else {
            return Ok(None);
        };
        self.select(Edict::new(edict))?;
        Ok(Some(edict))
    }

    /// Sets field `field` of the selected edict to the value `text` names, read as the
    /// field's type, while the game is paused (`field/set`), and when the host applies it; an
    /// edit the host holds until the game resumes is listed in [`PreviewStatus`]'s `held`, and
    /// one it applied at once has the edict read again.
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotPaused`] while the game runs, [`PreviewError::NoField`] for a field
    /// the selected edict lacks, [`PreviewError::BadValue`] for text that is not of its type,
    /// or the bridge's error.
    pub fn set_field(&mut self, field: &str, text: &str) -> Result<Applied, PreviewError> {
        if self.state != PlayState::Paused {
            return Err(PreviewError::NotPaused);
        }
        let selected = self
            .entities
            .selected()
            .ok_or_else(|| PreviewError::NoField(field.to_owned()))?;
        let edict = selected.edict;
        let kind = selected
            .fields
            .iter()
            .find(|f| f.name == field)
            .map(|f| f.kind().to_owned())
            .ok_or_else(|| PreviewError::NoField(field.to_owned()))?;
        let value = entities::parse_value(&kind, text).ok_or_else(|| PreviewError::BadValue {
            field: field.to_owned(),
            kind,
        })?;
        let applied = self.live_client()?.set_field(edict.into(), field, &value)?;
        match applied {
            // BRIDGE-4.4: while paused the host holds the edit until it resumes.
            Applied::OnResume => {
                self.pending
                    .push((edict.get(), field.to_owned(), text.trim().to_owned()))
            }
            Applied::Now => self.select(edict)?,
        }
        Ok(applied)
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

    /// Builds the open project and starts the host on its first program, on `map` or the
    /// host's own first map, playing the game `game` names; a host already running is stopped
    /// first.
    ///
    /// # Errors
    ///
    /// [`PreviewError`] when the project does not build, no game is found, the run root
    /// cannot be made or the host does not start.
    pub fn play<L: Loader>(
        &mut self,
        workbench: &mut Workbench<L>,
        map: Option<String>,
        game: GameOptions,
    ) -> Result<(), PreviewError> {
        let map = map.map(|given| level_name(&given, workbench.root()));
        let built = self.checked_build(workbench)?;
        // P6-44: a map the project compiled is read from where the game reads maps.
        if let Some(name) = &map {
            let beside = workbench.beside_open_map(name);
            let placed =
                place_project_map(&built.project, &built.mod_name, name, beside.as_deref());
            self.noted(placed)?;
        }
        self.play_built(built, map, GameStart::Running, game)
    }

    /// Builds the open project to play, its error said in the window (L-150), and keeps the
    /// files it precaches that are in neither the project nor the game (QCD-7.124). id's engine
    /// stops only when a missing model's precache runs, so Play still starts.
    pub(crate) fn checked_build<L: Loader>(
        &mut self,
        workbench: &mut Workbench<L>,
    ) -> Result<BuiltProgram, PreviewError> {
        workbench.set_game_base(self.game_base_path(workbench.played_game()));
        self.missing.clear();
        let built = workbench.built_program();
        let built = self.noted(built)?;
        for file in workbench.missing_files() {
            let at = file.at(&built.project);
            self.missing.push((
                file.kind,
                MissingFileFound {
                    file: file.file,
                    at,
                },
            ));
        }
        Ok(built)
    }

    /// `result`, its error said on the toolbar and in the console first (L-150): a Play that
    /// fails shows why in the window, whoever asked for it, and with the call that precaches
    /// the file when the failure names one the game lacks (L-151).
    fn noted<T>(&mut self, result: Result<T, PreviewError>) -> Result<T, PreviewError> {
        let result = result.map_err(|failure| {
            let named = failure.to_string();
            let Some((_, found)) = self
                .missing
                .iter()
                .find(|(_, found)| named.contains(&found.file))
            else {
                return failure;
            };
            PreviewError::Precached {
                failure: Box::new(failure),
                file: found.file.clone(),
                at: found.at.clone(),
            }
        });
        if let Err(error) = &result {
            let said = format!("Play failed: {error}");
            self.push_line(&said, "error");
            self.status = Some(said);
        }
        result
    }

    /// Starts the host on the program `built` gives, the project, its program and its mod
    /// folder, on `map` or the host's own first map, running or paused as `start` says and
    /// playing the game `game` names; a host already running is stopped first. Options that do
    /// not make a game are refused before anything is built or stopped.
    pub(crate) fn play_built(
        &mut self,
        built: BuiltProgram,
        map: Option<String>,
        start: GameStart,
        game: GameOptions,
    ) -> Result<(), PreviewError> {
        let started = self.start_built(built, map, start, game);
        self.noted(started)
    }

    /// [`Self::play_built`], before its error is said.
    fn start_built(
        &mut self,
        built: BuiltProgram,
        map: Option<String>,
        start: GameStart,
        game: GameOptions,
    ) -> Result<(), PreviewError> {
        let words = game.host_words().map_err(PreviewError::GameOptions)?;
        let BuiltProgram {
            project,
            progs,
            mod_name,
            base: built_on,
            flavour,
            game: plays,
        } = built;
        refuse_another_game(&progs, plays)?;
        self.stop();
        place_project_assets(&project, &mod_name, map.as_deref())?;
        // ADR-0008: the project's own game, the rerelease's files for a rerelease project.
        let folder = self.game_folder(flavour.title());
        let (base, flavour) = game_base(folder, flavour, built_on.as_deref())?;
        self.flavour = flavour;
        let run_root = prepare_run_root(&project, flavour, &base, &mod_name, built_on.as_deref())
            .map_err(PreviewError::RunRoot)?;
        self.launch(
            run_root,
            (map, start),
            words,
            (plays, Played::Project),
            &mod_name,
        )?;
        let sounds: Vec<String> = self
            .missing
            .iter()
            .filter(|(kind, _)| *kind == Precached::Sound)
            .map(|(_, found)| {
                format!(
                    "{} is in neither the project nor the game: {} precaches it",
                    found.file, found.at
                )
            })
            .collect();
        for said in sounds {
            self.push_line(&said, "warning");
        }
        self.set_breakpoints();
        self.refresh()
    }

    /// Starts the host in `run_root` on the map, or the host's own first map, running or
    /// paused as the start says, with `words` after the configured extra words, playing the
    /// game `plays`; the status then says it plays `name`. A host already running must have
    /// been stopped.
    fn launch(
        &mut self,
        run_root: RunRoot,
        (map, start): (Option<String>, GameStart),
        words: Vec<String>,
        (plays, played): (Game, Played),
        name: &str,
    ) -> Result<(), PreviewError> {
        // A game embedded in the app's window needs no host program.
        let embeds = self.embedded.as_ref().is_some_and(|host| host.shows());
        let host = if embeds {
            PathBuf::new()
        } else {
            locate_host(self.config.host.as_deref(), &self.config.app)
                .map_err(PreviewError::Launch)?
        };
        let mut extra = self.config.extra.clone();
        extra.extend(words);
        // QW-1.2, H2-1: the host plays the game `plays`, the project's or the install's.
        extra.extend([LaunchSpec::DEFINITION.to_owned(), plays.name().to_owned()]);
        if start == GameStart::Paused {
            extra.push(LaunchSpec::PAUSED.to_owned());
        }
        // The window opens where it docks; `window/place` then sets its frame exactly.
        if let Some(frame) = self.dock.0.filter(|_| !embeds) {
            let at = frame.placement();
            extra.extend(["--position", &at.x.to_string(), &at.y.to_string()].map(str::to_owned));
            extra.extend(
                ["--size", &at.width.to_string(), &at.height.to_string()].map(str::to_owned),
            );
        }
        self.dock.1 = None;
        // H2-27.15: Hexen II with no map and a window opens at its menu, no level running.
        let opens_at_menu = match plays {
            Game::Hexen2 => true,
            Game::Quake | Game::QuakeWorld => false,
        };
        let at_menu = opens_at_menu
            && map.is_none()
            && !extra.iter().any(|word| word == LaunchSpec::HEADLESS);
        let spec = LaunchSpec {
            host,
            run_root,
            map,
            socket: socket_path(),
            extra,
        };
        let (client, host) = match self.embedded.as_mut().filter(|_| embeds) {
            Some(embedded) => {
                let client = embedded
                    .start(&spec, "QuakeC Studio")
                    .map_err(PreviewError::Launch)?;
                (client, Host::Embedded)
            }
            None => {
                let running = spec.launch("QuakeC Studio").map_err(PreviewError::Launch)?;
                (running.client, Host::Process(running.child))
            }
        };
        self.live = Some(Live {
            client,
            host,
            played,
            map: None,
            classnames: Vec::new(),
            step: Step::Unchecked,
            edits: 0,
        });
        self.state = match start {
            GameStart::Running => PlayState::Playing,
            GameStart::Paused => PlayState::Paused,
        };
        self.status = Some(if at_menu {
            format!(
                "Playing {name}: Hexen II is at its menu with no level; \
                 start a new game from it, or give Play a map"
            )
        } else {
            format!("Playing {name}")
        });
        self.console.clear();
        Ok(())
    }

    /// The base directory the game's files are read from for a project that plays `game`
    /// (PRJ-3.14): the configured folder's, else an install's; of the running game while one
    /// runs, else of `game`, else the rerelease's where that is the only game there.
    pub(crate) fn game_base(&self, game: GameName) -> Result<qs_install::GameBase, PreviewError> {
        let flavour = self.flavour_for(game);
        let folder = self.game_folder(flavour.title());
        game_base(folder, flavour, None)
            .or_else(|_| game_base(folder, Flavour::Rerelease, None))
            .map(|(base, _)| base)
    }

    /// The running host's client, or [`PreviewError::NotRunning`].
    fn live_client(&mut self) -> Result<&mut Client, PreviewError> {
        self.client().ok_or(PreviewError::NotRunning)
    }

    /// Pauses the game between frames (BRIDGE-4.9).
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub fn pause(&mut self) -> Result<(), PreviewError> {
        self.live_client()?.pause()?;
        // L-147: what the toolbar said of the last action is not this one's.
        self.status = None;
        self.state = PlayState::Paused;
        Ok(())
    }

    /// Resumes a paused game (BRIDGE-4.9).
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub fn resume(&mut self) -> Result<(), PreviewError> {
        self.live_client()?.resume()?;
        // L-147: what the toolbar said of the last action is not this one's.
        self.status = None;
        self.state = PlayState::Playing;
        self.debugger.resumed();
        match self.entities.selected().map(|s| s.edict) {
            Some(edict) => self.select(edict),
            None => Ok(()),
        }
    }

    /// Runs one server frame of a paused game, or one statement when stopped at a breakpoint
    /// (BRIDGE-4.2), and stays paused.
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub fn step(&mut self) -> Result<(), PreviewError> {
        if self.state == PlayState::Playing {
            self.pause()?;
        }
        self.live_client()?.step(StepKind::Frame)?;
        // L-147: what the toolbar said of the last action is not this one's.
        self.status = None;
        self.state = PlayState::Paused;
        Ok(())
    }

    /// Plays the game as its player (AGPLAY-1.9): sends `input`, then `advance` of `frames`
    /// ending on the first of `until` that holds (AGPLAY-3.9), and answers `advance`'s answer,
    /// the state digest in it (AGPLAY-2.7). `advance` pauses a running game, which stays paused
    /// until [`Self::resume`]; the play state follows the host's `state/changed` events, read
    /// by [`Self::poll`], as a stop at a breakpoint under the frames is one of them.
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub fn act(
        &mut self,
        input: &PlayerInput,
        frames: u32,
        until: &[Until],
    ) -> Result<Value, PreviewError> {
        let client = self.live_client()?;
        client.input(input)?;
        let answer = client.advance(frames, until)?;
        // L-147: what the toolbar said of the last action is not this one's.
        self.status = None;
        Ok(answer)
    }

    /// The running game's state digest (AGPLAY-2.7), the entities within `radius` of the
    /// player, the host's own radius when `None`, and the places in sight listed as `look` says.
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub fn game_state(&mut self, radius: Option<f64>, look: Look) -> Result<Value, PreviewError> {
        Ok(self.live_client()?.state(radius, look)?)
    }

    /// Walks the player to `to` (AGPLAY-4.19) for at most `frames`, the host's own most when
    /// `None`: `goto`'s answer, the state digest in it. The game stays paused.
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub fn goto(
        &mut self,
        to: Place,
        frames: Option<u32>,
        wading: Wading,
        foes: Foes,
    ) -> Result<Value, PreviewError> {
        let answer = self.live_client()?.goto(to, frames, wading, foes)?;
        // L-147: what the toolbar said of the last action is not this one's.
        self.status = None;
        Ok(answer)
    }

    /// Has a bot's mind play the player, which looks for the level's exit, for at most `frames`, the
    /// host's own most when `None` (AGPLAY-6.1): `find_exit`'s answer, the state digest in it. The game
    /// stays paused.
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub fn find_exit(&mut self, frames: Option<u32>) -> Result<Value, PreviewError> {
        let answer = self.live_client()?.find_exit(frames)?;
        // L-147: what the toolbar said of the last action is not this one's.
        self.status = None;
        Ok(answer)
    }

    /// Keeps a copy of the running game as `name` (AGPLAY-3.9): its name, map and time.
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub fn checkpoint(&mut self, name: &str) -> Result<Value, PreviewError> {
        Ok(self.live_client()?.checkpoint(name)?)
    }

    /// Puts back the copy kept as `name` (AGPLAY-3.9), the game paused: the state digest.
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub fn restore(&mut self, name: &str) -> Result<Value, PreviewError> {
        let answer = self.live_client()?.restore(name)?;
        // L-147: what the toolbar said of the last action is not this one's.
        self.status = None;
        Ok(answer)
    }

    /// Starts the map again, as id's console command `restart` does.
    ///
    /// # Errors
    ///
    /// [`PreviewError::NotRunning`] with no host, or the bridge's error.
    pub fn restart(&mut self) -> Result<(), PreviewError> {
        self.live_client()?.console("restart")?;
        // L-147: what the toolbar said of the last action is not this one's.
        self.status = None;
        Ok(())
    }

    /// Builds the open project and reloads its program in the running game (BRIDGE-4.7), its
    /// map going on; does nothing with no host. Returns what the host migrated.
    ///
    /// # Errors
    ///
    /// [`PreviewError`] when the project does not build or the host refuses the reload.
    pub fn reload<L: Loader>(
        &mut self,
        workbench: &mut Workbench<L>,
        on_loss: OnLoss,
    ) -> Result<Option<Value>, PreviewError> {
        if self.live.is_none() {
            return Ok(None);
        }
        let saved = workbench.take_saved_at();
        let progs = workbench.built_program()?.progs;
        let path = progs.to_string_lossy().into_owned();
        if on_loss == OnLoss::Ask {
            // P3-10: the host's own migration, run over a copy of the world, says what the
            // reload would lose; a loss holds the reload for the modder to choose.
            let predicted = self.live_client()?.predict_reload(&path)?;
            let lost = would_reset(&predicted);
            if !lost.is_empty() {
                self.status = Some(format!("Reloading would reset {}", lost.len()));
                self.would_reset = lost;
                return Ok(None);
            }
        }
        self.would_reset.clear();
        let migrated = self.live_client()?.reload(Some(&path))?;
        // L-147: the time is from the save that asked for the reload, when one did.
        self.status = Some(saved.map_or_else(
            || "Reloaded".to_owned(),
            |saved| format!("Reloaded {:.1} s after save", saved.elapsed().as_secs_f32()),
        ));
        Ok(Some(migrated))
    }

    /// Stops the host: `shutdown`, then a kill when it has not stopped in time.
    pub fn stop(&mut self) {
        self.full_build = None;
        self.queued = None;
        // A reload held back was for the game that stops.
        self.would_reset.clear();
        let Some(mut live) = self.live.take() else {
            return;
        };
        // A host that does not answer is not asked to shut down, and one that did not take
        // `shutdown` is not waited for.
        let asked = live.client.is_answering()
            && match live.client.shutdown() {
                Ok(_) => true,
                Err(error) => {
                    tracing::debug!(%error, "the preview host did not answer shutdown");
                    false
                }
            };
        match &mut live.host {
            Host::Process(child) => {
                let wait = if asked { SHUTDOWN_WAIT } else { Duration::ZERO };
                let started = Instant::now();
                loop {
                    match child.try_wait() {
                        Ok(Some(_)) => break,
                        Ok(None) if started.elapsed() < wait => {
                            std::thread::sleep(SHUTDOWN_POLL);
                        }
                        Ok(None) | Err(_) => {
                            if let Err(error) = child.kill() {
                                tracing::warn!(%error, "the preview host could not be stopped");
                            }
                            if let Err(error) = child.wait() {
                                tracing::warn!(%error, "the preview host was not waited for");
                            }
                            break;
                        }
                    }
                }
            }
            Host::Embedded => {
                if let Some(embedded) = &mut self.embedded {
                    embedded.stop();
                }
            }
        }
        self.state = PlayState::Stopped;
        self.status = None;
        self.entities.clear();
        self.pending.clear();
        self.debugger.unset_all();
    }

    /// Reads the host's events: its state changes and console lines; the host closing the
    /// bridge stops the preview.
    pub fn poll(&mut self) {
        // A pick is reported by the poll that read it, and by no later one.
        self.picked = None;
        let Some(client) = self.client() else {
            return;
        };
        match client.poll_events() {
            Ok(events) => {
                for event in events {
                    self.take_event(&event.method, &event.params);
                }
            }
            Err(_) => {
                // A game in the app's own window is the embedded host's to end.
                if self.is_embedded()
                    && let Some(embedded) = &mut self.embedded
                {
                    embedded.stop();
                }
                self.live = None;
                self.full_build = None;
                self.queued = None;
                self.state = PlayState::Stopped;
                self.status = Some("The game closed".to_owned());
                self.entities.clear();
            }
        }
        self.finish_full_build();
    }

    /// A warning for the console, from a command.
    pub(crate) fn note(&mut self, text: &str) {
        self.push_line(text, "warning");
    }

    /// Starts the full compile of the map `map` the game plays from `target`, `bsp` the fast
    /// compile's BSP before its light, `portals` its portal file, `sidecars` what the compile
    /// tells light and `palette` the game's, to be swapped in when it is
    /// done (P7-02); one asked for while another runs waits for it, the other's result dropped.
    pub(crate) fn start_full_build(
        &mut self,
        map: String,
        target: PathBuf,
        (bsp, portals, sidecars, palette, maps): (
            Vec<u8>,
            Vec<u8>,
            Sidecars,
            Option<Vec<u8>>,
            qs_bsp::BspFormat,
        ),
    ) {
        let edits = self.live.as_ref().map_or(0, |live| live.edits);
        let start = Start {
            map,
            target,
            bsp,
            portals,
            sidecars,
            palette,
            maps,
            edits,
        };
        if self.full_build.is_some() {
            self.queued = Some(start);
        } else {
            self.full_build = Some(FullBuild::start(start));
        }
    }

    /// The full compile, once it is done: a queued one started in its place, or this one swapped
    /// in ([`Preview::swap_full_build`]).
    fn finish_full_build(&mut self) {
        let Some(build) = self.full_build.as_mut() else {
            return;
        };
        if build.ready.is_none() {
            let Some(built) = build.take() else {
                return;
            };
            if let Some(next) = self.queued.take() {
                if let Ok(ready) = &built {
                    drop(std::fs::remove_file(&ready.bsp));
                }
                self.full_build = Some(FullBuild::start(next));
                return;
            }
            match built {
                Ok(ready) => build.ready = Some(ready),
                Err(error) => {
                    self.full_build = None;
                    self.note(&format!("The full compile was not swapped in: {error}"));
                    return;
                }
            }
        }
        self.swap_full_build();
    }

    /// The full compile that is ready swapped into the game in place of the fast one
    /// (BRIDGE-4.14), the player where they stand, then put where the played BSP is; said in the
    /// console. It is dropped when the game has left its map, when the map's entities were edited
    /// in the game since it started, which moves their places, or when another compile was
    /// written over the played BSP. While the game is stopped at a statement, which the host
    /// refuses a swap in (BRIDGE-4.14), it waits, and is tried once the game goes on.
    fn swap_full_build(&mut self) {
        let Some(build) = self.full_build.as_ref() else {
            return;
        };
        if self.debugger.stopped().is_some() {
            return;
        }
        let live = self.live.as_ref();
        let on_map = live
            .and_then(|live| live.map.as_deref())
            .is_some_and(|map| map.eq_ignore_ascii_case(&build.map));
        let edited = live.is_some_and(|live| live.edits != build.edits);
        let stale = !build.current();
        let Some(ready) = build.ready.as_ref() else {
            return;
        };
        if !on_map || edited || stale {
            drop(std::fs::remove_file(&ready.bsp));
            self.full_build = None;
            if edited {
                self.note("The full compile was not swapped in: the map's entities changed in the game while it ran; it comes with the next Play from here");
            }
            return;
        }
        // The `.lit` beside the played BSP is the one the host draws the swapped one with; the
        // fast one's is put back if the swap is refused.
        let colour = build.target.with_extension("lit");
        let before = std::fs::read(&colour).ok();
        let put = |bytes: Option<&Vec<u8>>| match bytes {
            Some(bytes) => std::fs::write(&colour, bytes),
            None if colour.exists() => std::fs::remove_file(&colour),
            None => Ok(()),
        };
        let (side, models, target) = (
            ready.bsp.clone(),
            ready.models.clone(),
            build.target.clone(),
        );
        let swapped = put(ready.lit.as_ref())
            .map_err(|error| format!("{}: {error}", colour.display()))
            .and_then(|()| {
                let client = self.client().ok_or("the game stopped")?;
                client
                    .swap_map(&side.to_string_lossy(), &models)
                    .map_err(|error| match error {
                        ClientError::Rpc {
                            code: ErrorCode::StoppedInFrame,
                            ..
                        } => RETRY.to_owned(),
                        other => other.to_string(),
                    })
            });
        match swapped {
            Ok(_) => {
                self.full_build = None;
                match std::fs::rename(&side, &target) {
                    Ok(()) => self.push_line("The full compile is in: full vis and light", "print"),
                    Err(error) => self.note(&format!(
                        "The full compile is in, but {} was not written: {error}",
                        target.display()
                    )),
                }
            }
            Err(why) => {
                if let Err(error) = put(before.as_ref()) {
                    tracing::warn!(%error, "the fast compile's .lit was not put back");
                }
                if why != RETRY {
                    drop(std::fs::remove_file(&side));
                    self.full_build = None;
                    self.note(&format!("The full compile was not swapped in: {why}"));
                }
            }
        }
    }

    /// Waits for the full compile and swaps it in. For tests.
    #[cfg(test)]
    pub(crate) fn wait_for_full_build(&mut self) {
        // As the poll does: one queued behind it starts in its place, its result dropped.
        while let Some(next) = self.queued.take() {
            if let Some(Ok(ready)) = self.full_build.as_ref().map(FullBuild::wait) {
                drop(std::fs::remove_file(&ready.bsp));
            }
            self.full_build = Some(FullBuild::start(next));
        }
        let built = self.full_build.as_ref().map(FullBuild::wait);
        match built {
            Some(Ok(ready)) => {
                if let Some(build) = self.full_build.as_mut() {
                    build.ready = Some(ready);
                }
                self.swap_full_build();
            }
            Some(Err(error)) => {
                self.full_build = None;
                self.note(&format!("The full compile was not swapped in: {error}"));
            }
            None => {}
        }
    }

    /// One event (BRIDGE-3): `state/changed` sets the play state and `console/line` adds a
    /// line.
    fn take_event(&mut self, method: &str, params: &Value) {
        match method {
            "state/changed" => self.state_changed(params),
            "map/loaded" => {
                if let Some(live) = self.live.as_mut() {
                    live.map = params.get("map").and_then(Value::as_str).map(str::to_owned);
                    live.classnames = params
                        .get("classnames")
                        .and_then(Value::as_array)
                        .map_or_default(|names| {
                            names
                                .iter()
                                .map(|name| name.as_str().unwrap_or_default().to_owned())
                                .collect()
                        });
                    live.step = Step::Unchecked;
                }
                if self.entities.take_event(method, params)
                    && let Err(error) = self.refresh()
                {
                    tracing::debug!(%error, "the entities were not read again");
                }
            }
            "console/line" => {
                let text = params.get("text").and_then(Value::as_str).unwrap_or("");
                let level = params
                    .get("level")
                    .and_then(Value::as_str)
                    .unwrap_or("print");
                self.push_line(text, level);
            }
            // BRIDGE-3.1: the run error's message, where it stopped and its stack.
            "qc/error" => {
                let message = params.get("message").and_then(Value::as_str).unwrap_or("");
                self.debugger.failed(message);
                // One with no stack, a failure no QuakeC run made, leaves the stack shown.
                if params.get("stack").is_some_and(Value::is_array) {
                    self.debugger.set_stack(params);
                }
                self.push_line(message, "error");
            }
            // BRIDGE-3.5: a click in the paused game's window picked an edict; it is selected,
            // and its spawn function is the shell's to open.
            "edict/picked" => {
                let edict = params
                    .get("edict")
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok())
                    .map(Edict::new);
                if let Some(edict) = edict {
                    self.picked = self
                        .entities
                        .classname(edict)
                        .filter(|classname| !classname.is_empty())
                        .map(str::to_owned);
                    if let Err(error) = self.select(edict) {
                        tracing::debug!(%error, "the picked edict was not read");
                    }
                }
            }
            _ => {
                if self.entities.take_event(method, params)
                    && let Err(error) = self.refresh()
                {
                    tracing::debug!(%error, "the entities were not read again");
                }
            }
        }
    }

    /// Whether the map editor's changes to the map at `path` go to the game: it plays that
    /// map, the map named by the file's stem in any case, and has not been found out of step
    /// with the editor since the map loaded (P5-07).
    #[must_use]
    pub fn plays_in_step(&self, path: &Path) -> bool {
        // L-247: a game played from its install is not on the project's map.
        let Some(live) = self
            .live
            .as_ref()
            .filter(|live| live.played == Played::Project)
        else {
            return false;
        };
        let stem = path.file_stem().and_then(|stem| stem.to_str());
        let on_map = live
            .map
            .as_deref()
            .zip(stem)
            .is_some_and(|(map, stem)| map.eq_ignore_ascii_case(stem));
        on_map && live.step != Step::Apart
    }

    /// Puts the game playing the map at `path` out of step with the editor, which read the map
    /// again from disk: its edits reach the game at the next compile (P5-17), said once.
    pub(crate) fn map_read_again(&mut self, path: &Path) {
        if !self.plays_in_step(path) {
            return;
        }
        if let Some(live) = self.live.as_mut() {
            live.step = Step::Apart;
        }
        self.push_line(
            "The map was read again from disk: its edits reach the game at the next compile",
            "warning",
        );
    }

    /// Sends the map editor's `changes` to the game when [`Preview::plays_in_step`] the map at
    /// `path` (P5-07, MAP-12). The first time after the map loads, the editor's entities
    /// before the change, `before`, are checked against those the game loaded, by classname in
    /// order (BRIDGE-4.13): a map edited since it was compiled, or one whose compiler merged
    /// entities into the world, is out of step, and its changes reach the game at the next
    /// compile. A change the game refuses, or a brush entity placed, which needs a compile,
    /// puts the two out of step too; each case is said once in the console.
    pub(crate) fn send_map_changes(
        &mut self,
        path: &Path,
        before: &[Entity],
        changes: &[LiveChange],
    ) {
        if !self.plays_in_step(path) {
            return;
        }
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let mut note = None;
        if live.step == Step::Unchecked {
            let editor: Vec<String> = before
                .iter()
                .map(|entity| {
                    String::from_utf8_lossy(entity.classname().unwrap_or_default()).into_owned()
                })
                .collect();
            if live.classnames == editor {
                live.step = Step::Same;
            } else {
                live.step = Step::Apart;
                note = Some(
                    "The map in the editor is not the one the game loaded: its edits reach the \
                     game at the next compile"
                        .to_owned(),
                );
            }
        }
        for change in changes {
            if live.step == Step::Apart {
                break;
            }
            live.edits = live.edits.saturating_add(1);
            let sent = match change {
                LiveChange::NeedsCompile { .. } => Err(
                    "a brush entity reaches the game at the next compile; later edits wait for it"
                        .to_owned(),
                ),
                _ => change
                    .send(&mut live.client)
                    .map(drop)
                    .map_err(|error| error.to_string()),
            };
            if let Err(why) = sent {
                live.step = Step::Apart;
                note = Some(format!("The map edit did not reach the game: {why}"));
            }
        }
        if let Some(line) = note {
            self.push_line(&line, "warning");
        }
    }

    /// A line for the console, the oldest dropped past [`CONSOLE_LINES`].
    fn push_line(&mut self, text: &str, level: &str) {
        if self.console.len() == CONSOLE_LINES {
            self.console.pop_front();
        }
        self.console.push_back(ConsoleLine {
            text: text.to_owned(),
            level: level.to_owned(),
        });
    }

    /// `state/changed` (BRIDGE-3.3): the play state; stopped in a frame, where and why, and
    /// the stack and the watches read; running again, none of them.
    fn state_changed(&mut self, params: &Value) {
        let paused = params.get("state").and_then(Value::as_str) == Some("paused");
        self.state = if paused {
            PlayState::Paused
        } else {
            PlayState::Playing
        };
        if !paused {
            // BRIDGE-4.4: running again, the host has applied the edits it held; a resume that
            // stopped again in the frame it replayed holds them still.
            self.pending.clear();
            self.debugger.resumed();
            return;
        }
        let reason = params
            .get("reason")
            .and_then(Value::as_str)
            .and_then(StopReason::of);
        let location = params.get("location").and_then(Location::from_value);
        let (Some(reason), Some(location)) = (reason, location) else {
            return;
        };
        self.debugger.stop(reason, location);
        let read = self
            .live_client()
            .and_then(|client| Ok(client.inspect(InspectWhat::Stack)?));
        match read {
            Ok(answer) => self.debugger.set_stack(&answer),
            Err(error) => tracing::debug!(%error, "the stack was not read"),
        }
        if let Err(error) = self.read_watches() {
            tracing::debug!(%error, "the watches were not read");
        }
    }
}

/// The project's server program as [`Workbench::statement_on_line`] last compiled it, and the
/// hash of its files' names and text it was compiled from.
#[derive(Debug)]
pub(crate) struct LineProgram {
    key: u64,
    progs: Vec<u8>,
    lines: Vec<i32>,
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.stop();
    }
}

impl<L: Loader> Workbench<L> {
    /// Whether the project's server program has a statement on `line` of `file`, as the
    /// running game finds a breakpoint's (BRIDGE-4.9): compiled in memory, nothing written, and
    /// compiled again only once its files' text has changed; `None` when it does not compile, so
    /// cannot tell.
    pub(crate) fn statement_on_line(&mut self, file: &Path, line: u32) -> Option<bool> {
        self.root()?;
        let line = i32::try_from(line).ok()?;
        let name = file.to_string_lossy().replace('\\', "/");
        let mut cached = self.line_program.take();
        for module in self.host.project_modules() {
            if module.kind != qc_project::ModuleKind::Ssqc {
                continue;
            }
            let mut hasher = std::hash::DefaultHasher::new();
            for (index, file_name) in module.names.iter().enumerate() {
                std::hash::Hash::hash(file_name, &mut hasher);
                std::hash::Hash::hash(
                    module.db.file_text(qc_sema::FileId::new(index)),
                    &mut hasher,
                );
            }
            let key = std::hash::Hasher::finish(&hasher);
            if cached.as_ref().is_none_or(|program| program.key != key) {
                let names = module.names;
                let compiled = qc_codegen::compile_module(module.db, module.input, |id| {
                    names.get(id.index()).cloned().unwrap_or_default()
                })
                .ok()?;
                cached = Some(LineProgram {
                    key,
                    progs: qc_progs::write(&compiled.progs).ok()?,
                    lines: compiled.lno.lines,
                });
            }
            break;
        }
        let program = cached?;
        let progs =
            qc_progs::Progs::read_with(&program.progs, qc_progs::ReadOptions::UNCHECKED).ok()?;
        let found = resolve(&progs, &program.lines, &name, line).is_some();
        self.line_program = Some(program);
        Some(found)
    }

    /// Builds the project; its root, its first program and the mod folder it is in, or why there
    /// is none.
    pub(super) fn built_program(&mut self) -> Result<BuiltProgram, PreviewError> {
        let project = self
            .root()
            .map(Path::to_path_buf)
            .ok_or(PreviewError::Build(WorkbenchError::NoProject))?;
        // L-152, PRJ-3.13: the module played alone.
        let played = self.played_module();
        let modules = self
            .build_only(played.as_deref())
            .map_err(PreviewError::Build)?;
        let Some(built) = modules.iter().find(|m| m.built) else {
            return Err(PreviewError::NothingBuilt(modules));
        };
        // ADR-0008, PRJ-3.15: the game of the module played, which another module may not be for.
        let played = built.name.clone();
        let flavour = self.flavour_where(|module| module.name == played);
        let game = self.module_game(&played);
        // L-173: the game folder is the project's mod, whatever folder the module builds to.
        let mod_name = self
            .host
            .project_mod()
            .map(str::to_owned)
            .ok_or(PreviewError::Build(WorkbenchError::NoProject))?;
        let progs = place_program(&project, &mod_name, &built.output, game)?;
        Ok(BuiltProgram {
            project,
            progs,
            mod_name,
            base: self.host.project_base().map(str::to_owned),
            flavour,
            game,
        })
    }

    /// The game data the open project plays over (ADR-0008): [`Self::played_game`]'s.
    pub(crate) fn flavour(&self) -> Flavour {
        self.played_game().flavour()
    }

    /// The game the open project plays before it is built (PRJ-3.13, PRJ-3.15): the played
    /// module's, else the first module's, which Play plays when it builds; Quake with no
    /// project.
    #[must_use]
    pub fn played_game(&self) -> GameName {
        let played = self.played_module();
        let mut modules = self.host.module_games();
        let module = match played {
            Some(name) => modules.find(|(module, _, _)| *module == name),
            None => modules.next(),
        };
        module.map_or(GameName::Quake, |(_, engine, _)| GameName::of(engine))
    }

    /// The game data the modules `wanted` is true of play over: [`Self::game_where`]'s.
    pub(crate) fn flavour_where(&mut self, wanted: impl Fn(&ModuleBuild<'_>) -> bool) -> Flavour {
        self.game_where(wanted).flavour()
    }

    /// The game the modules `wanted` is true of play (PRJ-3.15, L-182): Hexen II when one is
    /// Hexen II's, else the rerelease when one is compiled for the rerelease's engine (ENGT-3.5),
    /// else QuakeWorld when one is QuakeWorld's, else Quake.
    pub(crate) fn game_where(&mut self, wanted: impl Fn(&ModuleBuild<'_>) -> bool) -> GameName {
        self.host
            .project_modules()
            .iter()
            .filter(|module| wanted(module))
            .map(|module| GameName::of(module.engine))
            .max()
            .unwrap_or(GameName::Quake)
    }

    /// The folder of the open map when its name is `name`: a BSP beside it is the one a
    /// game on that map plays (P6-44).
    pub(crate) fn beside_open_map(&self, name: &str) -> Option<PathBuf> {
        self.map()
            .filter(|open| open.path().file_stem().is_some_and(|stem| stem == name))
            .and_then(|open| open.path().parent().map(Path::to_path_buf))
    }
}

/// The name the game's `map` command takes for `given` (L-228): a name as it is; the path of a
/// `.map` or `.bsp` under the `maps` folder of the project at `project`, or from it, without
/// the folder and the extension.
fn level_name(given: &str, project: Option<&Path>) -> String {
    let path = Path::new(given);
    let path = project
        .and_then(|root| path.strip_prefix(root).ok())
        .unwrap_or(path);
    let path = path.strip_prefix(MAPS_DIR).unwrap_or(path);
    let is_level = path.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("map") || extension.eq_ignore_ascii_case("bsp")
    });
    let path = if is_level {
        path.with_extension("")
    } else {
        path.to_path_buf()
    };
    path.to_string_lossy().replace('\\', "/")
}

/// A project built to play: its root, its first program, the mod folder the program is in,
/// the add-on of the game it is built on (PRJ-2.13) and the game it is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BuiltProgram {
    pub(crate) project: PathBuf,
    pub(crate) progs: PathBuf,
    pub(crate) mod_name: String,
    pub(crate) base: Option<String>,
    pub(crate) flavour: Flavour,
    pub(crate) game: Game,
}

/// Puts what a game on the map `map` reads of the project at `project` where the game
/// reads it, the mod `mod_name`'s folder under `build`: the map, when the project compiled
/// it, from `beside` or the project's `maps` ([`place_project_map`]), then the project's
/// other files ([`place_project_assets`]). What Play does before it starts the host, and a
/// scenario and a scenario test before they play (SCN-2.7).
pub(crate) fn place_played(
    project: &Path,
    mod_name: &str,
    map: &str,
    beside: Option<&Path>,
) -> Result<(), PreviewError> {
    place_project_map(project, mod_name, map, beside)?;
    place_project_assets(project, mod_name, Some(map))
}

/// Puts the map `name` the project compiled where the game reads maps, the mod's `maps` under
/// `build`, when none is there or an older one. The BSP is the one beside the open map, in
/// `beside`, when that map is `name`, else the one in the project's `maps`; its `.lit` and
/// `.ent` go with it, and those of an older compile do not stay, which would colour it or
/// people it wrongly. A map the project did not compile is the game's own, a name that is no
/// file's name is the host's to refuse, and a map open where the game reads maps is already
/// there: nothing is done for any of them.
fn place_project_map(
    project: &Path,
    mod_name: &str,
    name: &str,
    beside: Option<&Path>,
) -> Result<(), PreviewError> {
    if Path::new(name).file_name().is_none_or(|file| file != name) {
        return Ok(());
    }
    let made = |path: PathBuf| {
        std::fs::metadata(path)
            .and_then(|file| file.modified())
            .ok()
    };
    let file = |extension: &str| format!("{name}.{extension}");
    let maps = project.join(MAPS_DIR);
    let folders = beside.into_iter().chain(std::iter::once(maps.as_path()));
    let Some(from) = folders
        .into_iter()
        .find(|folder| folder.join(file("bsp")).is_file())
    else {
        return Ok(());
    };
    let to = project.join("build").join(mod_name).join(MAPS_DIR);
    // A copy of a file onto itself empties it.
    if from
        .canonicalize()
        .ok()
        .zip(to.canonicalize().ok())
        .is_some_and(|(from, to)| from == to)
    {
        return Ok(());
    }
    // The newest of what the compile and a save of the entities wrote.
    let compiled = MAP_FILES
        .iter()
        .filter_map(|extension| made(from.join(file(extension))))
        .max();
    if made(to.join(file("bsp"))).is_some_and(|there| Some(there) >= compiled) {
        return Ok(());
    }
    let written = |path: PathBuf| move |error| PreviewError::Write(path, error);
    std::fs::create_dir_all(&to).map_err(written(to.clone()))?;
    for extension in MAP_FILES {
        let (source, placed) = (from.join(file(extension)), to.join(file(extension)));
        if source.is_file() {
            std::fs::copy(&source, &placed).map_err(written(placed))?;
        } else if placed.is_file() {
            std::fs::remove_file(&placed).map_err(written(placed))?;
        }
    }
    Ok(())
}

/// The list of what Play placed, in the mod's folder under `build`: a line for each file, its
/// name, and the size and the time of the project's file it was made from.
const PLACED_LIST: &str = ".placed";

/// What a placed file was made from: the size of the project's file and when it was last
/// changed, in nanoseconds since 1970. A file is placed again when either is no longer so,
/// whether the file is newer or older than it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: u128,
}

impl Stamp {
    /// The stamp of the file at `path`; `None` for one that cannot be read.
    fn of(path: &Path) -> Option<Self> {
        let file = std::fs::metadata(path).ok()?;
        let modified = file
            .modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_nanos();
        Some(Self {
            len: file.len(),
            modified,
        })
    }
}

/// What Play placed in the mod's folder, by name.
#[derive(Debug, Default, PartialEq, Eq)]
struct Placed(BTreeMap<String, Stamp>);

impl Placed {
    /// The list at `path`; empty when there is none. A line that is no name and two numbers,
    /// or whose name is no path under the folder, is not taken: the list is a file anyone
    /// can write, and what it names may be removed.
    fn read(path: &Path) -> Self {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let entry = |line: &str| {
            let mut parts = line.split('\t');
            let name = parts.next()?;
            let stamp = Stamp {
                len: parts.next()?.parse().ok()?,
                modified: parts.next()?.parse().ok()?,
            };
            let inside = Path::new(name)
                .components()
                .all(|part| matches!(part, std::path::Component::Normal(_)));
            (inside && !name.is_empty()).then(|| (name.to_owned(), stamp))
        };
        Self(text.lines().filter_map(entry).collect())
    }

    /// The list as its file's text.
    fn text(&self) -> String {
        self.0
            .iter()
            .map(|(name, stamp)| format!("{name}\t{}\t{}\n", stamp.len, stamp.modified))
            .collect::<Vec<_>>()
            .concat()
    }
}

/// Whether the asset `name` is a file of the map `played`: `maps/<played>.<ending>`.
fn of_played_map(name: &str, played: Option<&str>) -> bool {
    let name = Path::new(name);
    name.parent() == Some(Path::new(MAPS_DIR))
        && played.is_some_and(|played| name.file_stem().is_some_and(|stem| stem == played))
}

/// Puts the project's own assets where the game reads them, the mod's folder under `build`
/// (ADR-0008: the build output holds "the project's assets as the engine expects them"): each
/// file under the project's `progs`, `sound`, `gfx`, `music`, `textures` and `env`, and each
/// compiled map under its `maps`.
///
/// The folder is a copy of the project's assets, kept by one rule: Play lists what it placed
/// ([`PLACED_LIST`]) and what each was made from, places a file that is not there or whose
/// project file is no longer the one it was made from, and takes away only what it placed
/// and the project no longer has. A file put in the folder by other means is never touched,
/// and neither are the programs the build wrote at its top. The files of the map `played`
/// are [`place_project_map`]'s, which may take them from beside the open map.
pub(crate) fn place_project_assets(
    project: &Path,
    mod_name: &str,
    played: Option<&str>,
) -> Result<(), PreviewError> {
    let to = project.join("build").join(mod_name);
    let written = |path: &Path| {
        let path = path.to_path_buf();
        move |error| PreviewError::Write(path, error)
    };
    let assets = asset_files(project).map_err(|error| {
        PreviewError::Write(
            project.to_path_buf(),
            std::io::Error::other(error.to_string()),
        )
    })?;
    let list = to.join(PLACED_LIST);
    let before = Placed::read(&list);
    // What was placed for a file the project has since lost goes first: on a file system
    // that takes `Brute.mdl` for `brute.mdl`, a file named anew is then placed under its new
    // name, not removed under its old one.
    for name in before.0.keys().filter(|name| !assets.contains_key(*name)) {
        let path = to.join(name);
        if path.is_file() {
            std::fs::remove_file(&path).map_err(written(&path))?;
        }
    }
    let mut after = Placed::default();
    for (name, from) in &assets {
        let placed = to.join(name);
        let was = before.0.get(name).copied();
        let stamp = Stamp::of(from);
        let kept =
            of_played_map(name, played) || (stamp.is_some() && stamp == was && placed.is_file());
        if !kept {
            if let Some(folder) = placed.parent() {
                std::fs::create_dir_all(folder).map_err(written(folder))?;
            }
            std::fs::copy(from, &placed).map_err(written(&placed))?;
        }
        if let Some(stamp) = if kept { was } else { stamp } {
            after.0.insert(name.clone(), stamp);
        }
    }
    if after != before {
        std::fs::create_dir_all(&to).map_err(written(&to))?;
        std::fs::write(&list, after.text()).map_err(written(&list))?;
    }
    Ok(())
}

/// The base directory of the game of `flavour`, with the flavour it is: `folder`'s, else the
/// first install found with that game. Where no install has the rerelease a rerelease project
/// plays on the original game's files, as the original. For a project built on the add-on
/// `built_on` (PRJ-2.14) the first install that has the add-on is taken before one that
/// lacks it.
pub(crate) fn game_base(
    folder: Option<&Path>,
    flavour: Flavour,
    built_on: Option<&str>,
) -> Result<(qs_install::GameBase, Flavour), PreviewError> {
    let title = flavour.title();
    let installs = match folder {
        Some(folder) => title.examine_folder(folder).into_iter().collect(),
        None => title.find_installs(),
    };
    let rereleases: Vec<_> = installs
        .iter()
        .filter_map(|i| i.rerelease.as_ref())
        .collect();
    let originals: Vec<_> = installs
        .iter()
        .filter_map(|i| i.original.as_ref())
        .collect();
    let rerelease =
        || base_with(&rereleases, built_on).map(|base| (base.clone(), Flavour::Rerelease));
    let original = || base_with(&originals, built_on).map(|base| (base.clone(), Flavour::Original));
    let found = match flavour {
        Flavour::Rerelease => rerelease().or_else(original),
        Flavour::Original => original(),
        Flavour::Hexen2 => {
            base_with(&originals, built_on).map(|base| (base.clone(), Flavour::Hexen2))
        }
    };
    found.ok_or_else(|| PreviewError::NoGame {
        folder: folder.map(Path::to_path_buf),
        title: flavour.title(),
    })
}

/// The base directory to play over of `bases`, in the order the installs were found: the first
/// that holds the add-on `built_on`, as FS-6.8 finds it, else the first, which a
/// project built on no add-on takes and one whose add-on no install has is refused on
/// (PRJ-2.14).
fn base_with<'a>(
    bases: &[&'a qs_install::GameBase],
    built_on: Option<&str>,
) -> Option<&'a qs_install::GameBase> {
    let holds =
        |base: &&qs_install::GameBase| built_on.is_some_and(|name| base.add_on(name).is_some());
    bases
        .iter()
        .copied()
        .find(holds)
        .or_else(|| bases.first().copied())
}

/// Refuses the program at `progs` when its header names another game's system definitions than
/// `plays`, the game the project is for, rather than letting the host load the base game's
/// program in its place, and when it names no game's, which no engine loads (PRJ-3.19); a file
/// that does not read as a program is the host's to refuse.
pub(crate) fn refuse_another_game(progs: &Path, plays: Game) -> Result<(), PreviewError> {
    let Ok(bytes) = std::fs::read(progs) else {
        return Ok(());
    };
    if qc_progs::Progs::read_with(&bytes, qc_progs::ReadOptions::UNCHECKED).is_err() {
        return Ok(());
    }
    match Game::of_program(&bytes) {
        Some(built_for) if built_for != plays => Err(PreviewError::WrongGame {
            program: progs.to_path_buf(),
            built_for,
            plays,
        }),
        Some(_) => Ok(()),
        None => Err(PreviewError::NoSystemDefinitions {
            program: progs.to_path_buf(),
            plays,
        }),
    }
}

/// Where the game plays the program at `progs` of the project at `project` (PRJ-3.7, L-173):
/// in the mod's folder, `build/<mod_name>/`, which the run root links as the game's folder
/// (ADR-0008). A program a module builds elsewhere, as its own `output` puts it, is copied
/// there with its line map (LNO-1), under the name `game`'s server loads first (QW-1.1). The
/// folder is compared as the file system resolves it, so a program already there under another
/// spelling (letter case, a link) is never copied onto itself. A copy has the oldest time a file
/// can have: it may stand where another module writes its program, and that module's next
/// `-ffiletimes` build (FTEF-21.43) must not take it for its own, up to date.
pub(crate) fn place_program(
    project: &Path,
    mod_name: &str,
    progs: &Path,
    game: Game,
) -> Result<PathBuf, PreviewError> {
    let folder = project.join("build").join(mod_name);
    let placed = placed_program(project, mod_name, progs, game);
    if placed == progs {
        return Ok(placed);
    }
    let copy = |from: &Path, to: &Path| {
        let failed = |error| PreviewError::PlaceProgram {
            from: from.to_path_buf(),
            to: to.to_path_buf(),
            error,
        };
        std::fs::create_dir_all(&folder).map_err(failed)?;
        std::fs::copy(from, to).map_err(failed)?;
        std::fs::File::options()
            .write(true)
            .open(to)
            .and_then(|file| file.set_modified(std::time::SystemTime::UNIX_EPOCH))
            .map_err(failed)
    };
    copy(progs, &placed)?;
    let lines = progs.with_extension("lno");
    let placed_lines = placed.with_extension("lno");
    if lines.is_file() {
        copy(&lines, &placed_lines)?;
    } else if placed_lines.is_file() {
        // A line map another program left there is not this one's.
        std::fs::remove_file(&placed_lines).map_err(|error| PreviewError::PlaceProgram {
            from: lines,
            to: placed_lines.clone(),
            error,
        })?;
    }
    Ok(placed)
}

/// Where [`place_program`] puts the program at `progs`, with nothing copied: `progs` itself
/// when it is built in the mod's folder `build/<mod_name>/` under any spelling, else that
/// folder's file of the name `game`'s server loads first (PRJ-3.11, QW-1.1). Play plays it
/// there and `project.export` exports it under that name (PRJ-3.18).
pub(crate) fn placed_program(project: &Path, mod_name: &str, progs: &Path, game: Game) -> PathBuf {
    let folder = project.join("build").join(mod_name);
    let resolved = |path: &Path| std::fs::canonicalize(path).ok();
    let built_in = progs.parent().and_then(resolved);
    if progs.parent() == Some(folder.as_path())
        || built_in.is_some_and(|built_in| resolved(&folder) == Some(built_in))
    {
        return progs.to_path_buf();
    }
    folder.join(game.progs_files().first().copied().unwrap_or("progs.dat"))
}

/// A socket or pipe name of this process's own.
fn socket_path() -> PathBuf {
    let name = format!("quakec-studio-{}", std::process::id());
    if cfg!(windows) {
        PathBuf::from(format!(r"\\.\pipe\{name}"))
    } else {
        std::env::temp_dir().join(format!("{name}.sock"))
    }
}

/// What a full compile's swap refused while the game is stopped at a statement says, so it is
/// tried again (BRIDGE-4.14).
const RETRY: &str = "stopped in a frame";

/// Sends a change of the map's entities to a game.
pub trait SendLive {
    /// Sends the change over the bridge (BRIDGE-4.13): `entity/spawn` at its place,
    /// `entity/remove` or `entity/edit` of the entity there; nothing for
    /// [`LiveChange::NeedsCompile`], answered with `null`.
    ///
    /// # Errors
    ///
    /// The request's [`ClientError`]: the game refused it, as for a model the map has not
    /// precached (BRIDGE-4.12) or an entity in no edict.
    fn send(&self, client: &mut Client) -> Result<Value, ClientError>;
}

impl SendLive for LiveChange {
    fn send(&self, client: &mut Client) -> Result<Value, ClientError> {
        match self {
            LiveChange::Spawn {
                place,
                classname,
                pairs,
            } => client.spawn(classname, &as_strs(pairs), Some(place.get())),
            LiveChange::Remove { place } => client.remove(EntityTarget::MapEntity(place.get())),
            LiveChange::NeedsCompile { .. } => Ok(Value::Null),
            LiveChange::Edit { place, pairs } => {
                client.edit_entity(EntityTarget::MapEntity(place.get()), &as_strs(pairs))
            }
        }
    }
}

/// Key-values as the client takes them.
fn as_strs(pairs: &[(String, String)]) -> Vec<(&str, &str)> {
    pairs
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect()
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

/// What the map editor asks of the game (`HasMap`): the play loop's.
impl LiveMap for Preview {
    type Game = GameName;

    fn plays_in_step(&self, map: &Path) -> bool {
        Self::plays_in_step(self, map)
    }

    fn send_changes(&mut self, map: &Path, before: &[Entity], changes: &[LiveChange]) {
        self.send_map_changes(map, before, changes);
    }

    fn read_again(&mut self, map: &Path) {
        self.map_read_again(map);
    }

    fn game_folders(&self, game: GameName) -> GameFolders {
        GameFolders {
            base: self.game_base_path(game),
            chosen: self.game_folder(self.title(game)).map(Path::to_path_buf),
            maps: game.maps(),
            roster: game.roster(),
        }
    }
}

/// A context the `preview.*` commands work on: one with a [`Workbench`] and a [`Preview`].
pub trait HasPreview: HasWorkbench {
    /// The workbench and the preview, together, for the commands that build and play.
    fn workbench_and_preview(&mut self) -> (&mut Workbench<Self::Loader>, &mut Preview);
}

/// The id of the command that builds the project and starts the game.
pub const PLAY: &str = "preview.play";
/// The id of the command that pauses the game.
pub const PAUSE: &str = "preview.pause";
/// The id of the command that resumes the game.
pub const RESUME: &str = "preview.resume";
/// The id of the command that runs one frame of the paused game.
pub const STEP: &str = "preview.step";
/// The id of the command that starts the map again.
pub const RESTART: &str = "preview.restart";
/// The id of the command that stops the game.
pub const STOP: &str = "preview.stop";
/// The id of the command that builds the project and reloads it in the running game.
pub const RELOAD: &str = "preview.reload";
/// The id of the command that reads the running game's events.
pub const POLL: &str = "preview.poll";
/// The id of the command that selects an edict.
pub const SELECT: &str = "preview.select";
/// The id of the command that selects the edict under a point of the game's window.
pub(crate) const PICK: &str = "preview.pick";
/// The id of the command that sets a field of the selected edict.
pub const SET_FIELD: &str = "preview.set_field";
/// The id of the command that adds or takes away a breakpoint.
pub const BREAKPOINT: &str = "preview.breakpoint";
/// The id of the command that runs a console command in the game.
pub const CONSOLE: &str = "preview.console";
/// The id of the command that adds a watch.
pub const WATCH: &str = "preview.watch";
/// The id of the command that takes a watch away.
pub const UNWATCH: &str = "preview.unwatch";
/// The id of the command that lists what a watch may read where the game stopped.
pub const WATCH_NAMES: &str = "preview.watch_names";
/// The id of the command that docks the game's window beside the IDE's.
pub const DOCK: &str = "preview.dock";
/// The id of the command that plays a scenario file (SCN-2.6).
pub(crate) const SCENARIO_RUN: &str = "scenario.run";
/// The id of the command that steps the stopped game by a statement, into, over or out.
pub const STEP_BY: &str = "preview.step_by";

/// What `preview.reload` does when the reload would lose a value (P3-10, BRIDGE-4.11).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OnLoss {
    /// Reload all the same: what is lost resets.
    #[default]
    Reload,
    /// Ask first: the reload waits, and the status lists what it would reset.
    Ask,
}

/// The values a `reload` result says are lost, as `kind name: reason` (WORLD-10.5).
fn would_reset(result: &Value) -> Vec<String> {
    let text = |change: &Value, key: &str| {
        change
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    result
        .get("lost")
        .and_then(Value::as_array)
        .map_or_default(|lost| {
            lost.iter()
                .map(|c| {
                    format!(
                        "{} {}: {}",
                        text(c, "kind"),
                        text(c, "name"),
                        text(c, "reason")
                    )
                })
                .collect()
        })
}

/// What a `preview.*` command leaves: the play state and the last thing the loop did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PreviewStatus {
    /// `stopped`, `playing` or `paused`.
    pub state: String,
    /// The last thing the loop did, such as `Reloaded 0.4 s after save`.
    pub status: Option<String>,
    /// The classname of the edict a click in the paused game's window picked, read by this
    /// poll, whose spawn function the shell opens (BRIDGE-3.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picked: Option<String>,
    /// What the reload held back would reset, each as `kind name: reason` (P3-10).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub would_reset: Vec<String>,
    /// Where and why the game is stopped in a frame: at a breakpoint, after a step or at a
    /// run error (BRIDGE-3.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<Stopped>,
    /// Each watch, with its value when the game last stopped in a frame.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub watches: Vec<Watch>,
    /// The fields set while paused, which the host sets when the game resumes (BRIDGE-4.4);
    /// until then the game reads the old values.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<HeldEdit>,
}

/// Where and why the game is stopped in a frame.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Stopped {
    /// Why it stopped.
    pub reason: StopReason,
    /// The statement it stopped at.
    pub location: Location,
    /// The run error's message, when it stopped at one (`qc/error`, BRIDGE-3.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The call stack, the innermost frame first (BRIDGE-4.9).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stack: Vec<Location>,
}

/// A field set while paused, waiting for the game to resume (BRIDGE-4.4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HeldEdit {
    /// The edict.
    pub edict: Edict,
    /// Its field.
    pub field: String,
    /// The value, as it was typed.
    pub value: String,
}

impl PreviewStatus {
    fn of(preview: &Preview) -> Self {
        let state = match preview.state() {
            PlayState::Stopped => "stopped",
            PlayState::Playing => "playing",
            PlayState::Paused => "paused",
            PlayState::NotAnswering => "not answering",
        };
        Self {
            state: state.to_owned(),
            status: preview.status.clone(),
            picked: preview.picked.clone(),
            would_reset: preview.would_reset.clone(),
            stopped: preview
                .debugger
                .stopped()
                .map(|(reason, location)| Stopped {
                    reason: *reason,
                    location: location.clone(),
                    message: match reason {
                        StopReason::Error => preview.debugger.error().map(str::to_owned),
                        StopReason::Breakpoint | StopReason::Step => None,
                    },
                    stack: preview.debugger.stack().to_vec(),
                }),
            watches: preview.debugger.watches().to_vec(),
            held: preview
                .pending
                .iter()
                .map(|(edict, field, value)| HeldEdit {
                    edict: Edict::new(*edict),
                    field: field.clone(),
                    value: value.clone(),
                })
                .collect(),
        }
    }
}

/// The parameters of `preview.play`.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlayParams {
    /// The map to start on, by its name as the game's `map` command takes it (`e1m1`, or
    /// `sub/e1m1` for `maps/sub/e1m1.bsp`); or the path of a `.map` or `.bsp` under the project's
    /// `maps` folder, which is played by its name. The host's own first map when absent.
    #[serde(default)]
    pub map: Option<String>,
    /// The game: single player, coop or deathmatch, the players on this machine and the bots;
    /// the one `preview.set_game` chose when absent, single player with no bots until then.
    #[serde(default)]
    pub game: Option<GameOptions>,
    /// The module to build and run, chosen for the next Plays too (L-152); the one
    /// `project.choose_module` chose when absent, else the first that builds.
    #[serde(default)]
    pub module: Option<String>,
}

/// The parameters of `preview.select`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SelectParams {
    /// The edict's number.
    pub edict: Edict,
}

/// The parameters of `preview.pick`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PickParams {
    /// The point across the game's window, from 0 at its left to 1 at its right.
    pub x: f64,
    /// The point down the game's window, from 0 at its top to 1 at its bottom.
    pub y: f64,
}

/// The parameters of `preview.set_field`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetFieldParams {
    /// The selected edict's field.
    pub field: String,
    /// The value as the Properties panel writes it: `3`, `'1 2 3'`, `"text"`, `player #1`.
    pub value: String,
}

/// The selected edict, as `preview.select`, `preview.pick` and `preview.set_field` leave it.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct SelectedEntity {
    /// The edict's number, or none when nothing is selected.
    pub edict: Option<Edict>,
    /// Its classname.
    pub classname: Option<String>,
}

impl SelectedEntity {
    /// What a pick answers: the edict its ray `hit`, now selected, or no edict when it hit
    /// none, whatever was selected before.
    fn picked(preview: &Preview, hit: Option<u32>) -> Self {
        match hit {
            Some(_) => Self::of(preview),
            None => Self {
                edict: None,
                classname: None,
            },
        }
    }

    fn of(preview: &Preview) -> Self {
        let selected = preview.entities().selected();
        Self {
            edict: selected.map(|s| s.edict),
            classname: selected.map(|s| s.classname.clone()),
        }
    }
}

/// `preview.select`: selects an edict and reads its fields.
struct SelectCommand;

impl<C: HasPreview + 'static> Command<C> for SelectCommand {
    const ID: &'static str = SELECT;
    const SUMMARY: &'static str = "Selects an edict of the running game and reads its fields \
        for the Properties panel.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Game];
    type Params = SelectParams;
    type Output = SelectedEntity;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        SelectParams { edict }: SelectParams,
    ) -> Result<Outcome<SelectedEntity, C>, PreviewError> {
        let (_, preview) = context.workbench_and_preview();
        preview.select(edict)?;
        Ok(Outcome::outside_history(SelectedEntity::of(preview)))
    }
}

/// `preview.pick`: selects the edict under a point of the game's window.
struct PickCommand;

impl<C: HasPreview + 'static> Command<C> for PickCommand {
    const ID: &'static str = PICK;
    const SUMMARY: &'static str = "Selects the edict under a point of the game's window. A \
        point with no edict under it answers none and leaves the selection as it was.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Game];
    type Params = PickParams;
    type Output = SelectedEntity;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        PickParams { x, y }: PickParams,
    ) -> Result<Outcome<SelectedEntity, C>, PreviewError> {
        let (_, preview) = context.workbench_and_preview();
        let hit = preview.pick(x, y)?;
        Ok(Outcome::outside_history(SelectedEntity::picked(
            preview, hit,
        )))
    }
}

/// What `preview.set_field` answers: the selected edict, and when the value takes effect.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct FieldSet {
    /// The selected edict.
    #[serde(flatten)]
    pub entity: SelectedEntity,
    /// When the value takes effect.
    pub applied: Applied,
}

/// `preview.set_field`: sets a field of the selected edict while the game is paused.
struct SetFieldCommand;

impl<C: HasPreview + 'static> Command<C> for SetFieldCommand {
    const ID: &'static str = SET_FIELD;
    const SUMMARY: &'static str = "Sets a field of the selected edict while the game is \
        paused, the value read as the field's type. The game is given the value when it \
        resumes, and reads the old one until then (`applied`: `on_resume`); each poll lists the \
        fields waiting (`held`).";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::PausedGame];
    type Params = SetFieldParams;
    type Output = FieldSet;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        SetFieldParams { field, value }: SetFieldParams,
    ) -> Result<Outcome<FieldSet, C>, PreviewError> {
        let (_, preview) = context.workbench_and_preview();
        let applied = preview.set_field(&field, &value)?;
        Ok(Outcome::outside_history(FieldSet {
            entity: SelectedEntity::of(preview),
            applied,
        }))
    }
}

/// The parameters of `preview.breakpoint`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BreakpointParams {
    /// The file, relative to the project's root.
    pub file: PathBuf,
    /// The line, from 1.
    pub line: u32,
}

/// The parameters of `preview.console`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConsoleParams {
    /// The console command, such as `impulse 9`.
    pub command: String,
}

/// The parameters of `preview.watch`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WatchParams {
    /// The expression, such as `self.owner.health`.
    pub expression: String,
}

/// The parameters of `preview.unwatch`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UnwatchParams {
    /// The watch's place in the list, from 0.
    pub index: WatchIndex,
}

/// How `preview.step_by` steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum StepBy {
    /// One statement.
    Statement,
    /// Into the next call.
    In,
    /// To the next statement of this function.
    Over,
    /// Out to the caller.
    Out,
}

impl StepBy {
    const fn kind(self) -> StepKind {
        match self {
            Self::Statement => StepKind::Statement,
            Self::In => StepKind::In,
            Self::Over => StepKind::Over,
            Self::Out => StepKind::Out,
        }
    }
}

/// The parameters of `preview.step_by`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StepByParams {
    /// A statement, into, over or out.
    pub kind: StepBy,
}

/// A `preview.*` command whose parameters say what it does to the preview.
trait Act: Send + Sync {
    const ID: &'static str;
    const SUMMARY: &'static str;
    /// What it needs, as [`Command::PRECONDITIONS`].
    const PRECONDITIONS: &'static [Precondition] = &[];
    type Params: serde::de::DeserializeOwned + JsonSchema;
    fn act(preview: &mut Preview, params: Self::Params) -> Result<(), PreviewError>;
}

/// `preview.breakpoint`: a breakpoint added or taken away. One the running game refuses is not
/// added; with no game running, one on a line where the project's program has no statement is
/// refused, and one the project does not build to tell is added.
struct BreakpointCommand;

impl<C: HasPreview + 'static> Command<C> for BreakpointCommand {
    const ID: &'static str = BREAKPOINT;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("file", ValueSource::ProjectFiles)];
    const SUMMARY: &'static str = "Adds a breakpoint at a line of a file, or takes it away \
        when there is one; set in the running game too and in each game that starts. A line \
        with no statement is refused.";
    type Params = BreakpointParams;
    type Output = PreviewStatus;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        p: BreakpointParams,
    ) -> Result<Outcome<PreviewStatus, C>, PreviewError> {
        let (workbench, preview) = context.workbench_and_preview();
        let adding = !preview.has_breakpoint(&p.file, p.line);
        if adding
            && preview.state() == PlayState::Stopped
            && workbench.statement_on_line(&p.file, p.line) == Some(false)
        {
            return Err(PreviewError::NoStatement {
                file: p.file,
                line: p.line,
            });
        }
        preview.toggle_breakpoint(&p.file, p.line)?;
        Ok(Outcome::outside_history(PreviewStatus::of(preview)))
    }
}

struct ConsoleAct;
impl Act for ConsoleAct {
    const ID: &'static str = CONSOLE;
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Game];
    const SUMMARY: &'static str = "Runs a command in the running game's console.";
    type Params = ConsoleParams;
    fn act(preview: &mut Preview, p: ConsoleParams) -> Result<(), PreviewError> {
        preview.console_command(&p.command)
    }
}

struct DockAct;
impl Act for DockAct {
    const ID: &'static str = DOCK;
    const SUMMARY: &'static str = "Docks the game's window beside the IDE's window, given \
        where the IDE's window is and whether it has the focus.";
    type Params = DockFrame;
    fn act(preview: &mut Preview, frame: DockFrame) -> Result<(), PreviewError> {
        preview.dock(frame)
    }
}

struct WatchAct;
impl Act for WatchAct {
    const ID: &'static str = WATCH;
    const SUMMARY: &'static str = "Adds a watch, an expression read each time the game stops \
        in a frame.";
    type Params = WatchParams;
    fn act(preview: &mut Preview, p: WatchParams) -> Result<(), PreviewError> {
        preview.watch(&p.expression)
    }
}

/// A name a watch may read where the game stopped, with its type (UI-24).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WatchName {
    /// The watch's expression: a local, a parameter or a global by its name, or a field of
    /// `self` (WORLD-9.5).
    pub expression: String,
    /// Its type, as FTEQCC writes it.
    pub detail: String,
}

/// `preview.watch_names`: the names visible at the start of the line the game stopped on, as
/// the editor completes them there, each as a watch reads it; none while it is not stopped in
/// a frame of the project's code.
struct WatchNamesCommand;

impl<C: HasPreview + 'static> Command<C> for WatchNamesCommand {
    const ID: &'static str = WATCH_NAMES;
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    const SUMMARY: &'static str = "Lists what a watch may read where the game stopped: the \
        locals, parameters and globals visible on that line, and the fields of self, each with \
        its type.";
    type Params = NoParams;
    type Output = Vec<WatchName>;
    type Error = !;

    fn run(&self, context: &mut C, _: NoParams) -> Result<Outcome<Vec<WatchName>, C>, !> {
        let (workbench, preview) = context.workbench_and_preview();
        let at = preview
            .debugger()
            .stopped()
            .and_then(|(_, location)| location.file.clone().zip(location.line));
        let Some((file, line)) = at.filter(|_| workbench.root().is_some()) else {
            return Ok(Outcome::unchanged(Vec::new()));
        };
        let path = workbench.root().map_or_default(|root| root.join(file));
        let text = workbench.text(&path).or_else(|| std::fs::read(&path).ok());
        let Some(offset) = text.and_then(|text| line_start(&text, line)) else {
            return Ok(Outcome::unchanged(Vec::new()));
        };
        let names = workbench
            .completions(&path, offset)
            .into_iter()
            .filter_map(|completion| {
                let expression = match completion.kind {
                    DefKind::Global | DefKind::Param | DefKind::Local => completion.label,
                    DefKind::Field => format!("{SELF}.{}", completion.label),
                    DefKind::Function => return None,
                };
                Some(WatchName {
                    expression,
                    detail: completion.detail,
                })
            })
            .collect();
        Ok(Outcome::unchanged(names))
    }
}

/// The global a watch reads the entity whose function runs from.
const SELF: &str = "self";

/// The byte offset at which line `line`, from 1, of `text` starts; `None` past its end.
fn line_start(text: &[u8], line: u32) -> Option<usize> {
    let before = usize::try_from(line.checked_sub(1)?).ok()?;
    if before == 0 {
        return Some(0);
    }
    text.iter()
        .enumerate()
        .filter(|(_, byte)| **byte == b'\n')
        .nth(before.checked_sub(1)?)
        .map(|(at, _)| at.saturating_add(1))
}

struct UnwatchAct;
impl Act for UnwatchAct {
    const ID: &'static str = UNWATCH;
    const SUMMARY: &'static str = "Takes a watch away.";
    type Params = UnwatchParams;
    fn act(preview: &mut Preview, p: UnwatchParams) -> Result<(), PreviewError> {
        preview.unwatch(p.index);
        Ok(())
    }
}

struct StepByAct;
impl Act for StepByAct {
    const ID: &'static str = STEP_BY;
    // L-247: a statement is stepped in the project's source, which an installed game lacks.
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Game, Precondition::ProjectGame];
    const SUMMARY: &'static str = "Steps the game stopped in a frame by a statement, into a \
        call, over one or out to the caller.";
    type Params = StepByParams;
    fn act(preview: &mut Preview, p: StepByParams) -> Result<(), PreviewError> {
        preview.step_by(p.kind.kind())
    }
}

/// An [`Act`] as a command.
struct ActCommand<A>(core::marker::PhantomData<A>);

impl<A: Act + 'static, C: HasPreview + 'static> Command<C> for ActCommand<A> {
    const ID: &'static str = A::ID;
    const PRECONDITIONS: &'static [Precondition] = A::PRECONDITIONS;
    const SUMMARY: &'static str = A::SUMMARY;
    type Params = A::Params;
    type Output = PreviewStatus;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        params: A::Params,
    ) -> Result<Outcome<PreviewStatus, C>, PreviewError> {
        let (_, preview) = context.workbench_and_preview();
        A::act(preview, params)?;
        Ok(Outcome::outside_history(PreviewStatus::of(preview)))
    }
}

/// One of the controls that act on the running game alone.
trait Control: Send + Sync {
    const ID: &'static str;
    const SUMMARY: &'static str;
    /// Whether it only reads, as [`Command::ACCESS`].
    const ACCESS: qs_commands::Access = qs_commands::Access::Write;
    /// What it needs, as [`Command::PRECONDITIONS`].
    const PRECONDITIONS: &'static [Precondition] = &[];
    fn apply(preview: &mut Preview) -> Result<(), PreviewError>;
}

struct PauseControl;
impl Control for PauseControl {
    const ID: &'static str = PAUSE;
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Game];
    const SUMMARY: &'static str = "Pauses the running game between frames.";
    fn apply(preview: &mut Preview) -> Result<(), PreviewError> {
        preview.pause()
    }
}

struct ResumeControl;
impl Control for ResumeControl {
    const ID: &'static str = RESUME;
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Game];
    const SUMMARY: &'static str = "Resumes the paused game.";
    fn apply(preview: &mut Preview) -> Result<(), PreviewError> {
        preview.resume()
    }
}

struct StepControl;
impl Control for StepControl {
    const ID: &'static str = STEP;
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Game];
    const SUMMARY: &'static str =
        "Runs one server frame of the game, pausing it first, and leaves it paused.";
    fn apply(preview: &mut Preview) -> Result<(), PreviewError> {
        preview.step()
    }
}

struct RestartControl;
impl Control for RestartControl {
    const ID: &'static str = RESTART;
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Game];
    const SUMMARY: &'static str = "Starts the running game's map again.";
    fn apply(preview: &mut Preview) -> Result<(), PreviewError> {
        preview.restart()
    }
}

struct StopControl;
impl Control for StopControl {
    const ID: &'static str = STOP;
    const SUMMARY: &'static str = "Stops the game.";
    fn apply(preview: &mut Preview) -> Result<(), PreviewError> {
        preview.stop();
        Ok(())
    }
}

struct PollControl;
impl Control for PollControl {
    const ID: &'static str = POLL;
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    const SUMMARY: &'static str =
        "Reads the running game's events: its state changes and console lines.";
    fn apply(preview: &mut Preview) -> Result<(), PreviewError> {
        preview.poll();
        Ok(())
    }
}

/// A [`Control`] as a command.
struct ControlCommand<A>(core::marker::PhantomData<A>);

impl<A: Control + 'static, C: HasPreview + 'static> Command<C> for ControlCommand<A> {
    const ID: &'static str = A::ID;
    const ACCESS: qs_commands::Access = A::ACCESS;
    const PRECONDITIONS: &'static [Precondition] = A::PRECONDITIONS;
    const SUMMARY: &'static str = A::SUMMARY;
    type Params = NoParams;
    type Output = PreviewStatus;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        NoParams {}: NoParams,
    ) -> Result<Outcome<PreviewStatus, C>, PreviewError> {
        let (_, preview) = context.workbench_and_preview();
        A::apply(preview)?;
        Ok(Outcome::outside_history(PreviewStatus::of(preview)))
    }
}

/// `preview.play`: builds the project and starts the game on it.
struct PlayCommand;

impl<C: HasPreview + 'static> Command<C> for PlayCommand {
    const ID: &'static str = PLAY;
    const SUMMARY: &'static str = "Builds the open project and starts the preview host on its \
        program, stopping a game already running.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Project];
    type Params = PlayParams;
    type Output = PreviewStatus;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        PlayParams { map, game, module }: PlayParams,
    ) -> Result<Outcome<PreviewStatus, C>, PreviewError> {
        let (workbench, preview) = context.workbench_and_preview();
        if module.is_some() {
            workbench
                .choose_module(module)
                .map_err(PreviewError::Build)?;
        }
        let game = game.unwrap_or_else(|| workbench.game());
        preview.play(workbench, map, game)?;
        Ok(Outcome::outside_history(PreviewStatus::of(preview)))
    }
}

/// `preview.reload`: builds the project and reloads it in the running game.
/// The parameters of `preview.reload`.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReloadParams {
    /// What to do when the reload would lose a value: `reload` (the default) or `ask`.
    #[serde(default)]
    pub on_loss: OnLoss,
}

struct ReloadCommand;

impl<C: HasPreview + 'static> Command<C> for ReloadCommand {
    const ID: &'static str = RELOAD;
    const SUMMARY: &'static str = "Builds the open project and reloads its program in the \
        running game, the map going on.";
    // L-247: a game played from its install has no program of the project's to reload.
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::ProjectGame];
    type Params = ReloadParams;
    type Output = PreviewStatus;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        params: ReloadParams,
    ) -> Result<Outcome<PreviewStatus, C>, PreviewError> {
        let (workbench, preview) = context.workbench_and_preview();
        preview.reload(workbench, params.on_loss)?;
        Ok(Outcome::outside_history(PreviewStatus::of(preview)))
    }
}

/// The parameters of `scenario.run`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScenarioRunParams {
    /// The scenario file (`docs/spec/scenario.md`).
    pub path: PathBuf,
}

/// `scenario.run`: builds the open project and plays a scenario on its program (SCN-2.6).
struct ScenarioRunCommand;

impl<C: HasPreview + 'static> Command<C> for ScenarioRunCommand {
    const ID: &'static str = SCENARIO_RUN;
    const SUMMARY: &'static str = "Builds the open project and plays a scenario file on it in \
        the server simulation, answering whether each assertion held, with the values read, and \
        writing its screenshots beside it.";
    type Params = ScenarioRunParams;
    type Output = scenario::ScenarioRun;
    type Error = scenario::ScenarioRunError;

    fn run(
        &self,
        context: &mut C,
        ScenarioRunParams { path }: ScenarioRunParams,
    ) -> Result<Outcome<scenario::ScenarioRun, C>, scenario::ScenarioRunError> {
        let (workbench, preview) = context.workbench_and_preview();
        let ran = preview.run_scenario(workbench, &path)?;
        Ok(Outcome::outside_history(ran))
    }
}

/// The id of the command that says what game data the preview can play (P3-21).
pub const GAME: &str = "preview.game_files";
/// The id of the command that chooses the game folder the preview plays from (P3-21).
pub const CHOOSE_GAME: &str = "preview.choose_game";

/// `preview.game_files`: what the configured game folder, or the first install found, holds.
struct GameCommand;

impl<C: HasPreview + 'static> Command<C> for GameCommand {
    const ID: &'static str = GAME;
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    const SUMMARY: &'static str = "Says what game data the preview plays from: the chosen \
        folder, or the first install found, as found, shareware only, rerelease only or missing for \
        the game the project is for, with the files it lacks.";
    type Params = NoParams;
    type Output = game_files::GameFiles;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        NoParams {}: NoParams,
    ) -> Result<Outcome<game_files::GameFiles, C>, PreviewError> {
        let (workbench, preview) = context.workbench_and_preview();
        let flavour = workbench.flavour();
        let files = game_files::GameFiles::check(
            preview.game_folder(flavour.title()),
            flavour,
            workbench.host.project_base(),
        );
        Ok(Outcome::outside_history(files))
    }
}

/// The parameters of `preview.choose_game`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChooseGameParams {
    /// The folder: a store's install, a steamcmd download, an innoextract output, one
    /// holding `id1`, or a game directory of one of those, `id1` itself for one (FS-6.7).
    pub path: PathBuf,
    /// The game it is the install of; the one it holds when not given, Hexen II's when it
    /// holds both (PRJ-3.14).
    #[serde(default)]
    pub title: Option<Title>,
}

/// `preview.choose_game`: the folder Play reads the game from, read in place; kept only when
/// it can be played.
struct ChooseGameCommand;

impl<C: HasPreview + 'static> Command<C> for ChooseGameCommand {
    const ID: &'static str = CHOOSE_GAME;
    const SUMMARY: &'static str = "Chooses the folder the preview reads the game from, in \
        place, and says what it holds; a folder that cannot be played is not kept.";
    // The game is read where it is, never written (PLAT-6): the choice is kept in the user's
    // own settings.
    const READS: &'static [&'static str] = &["path"];
    type Params = ChooseGameParams;
    type Output = game_files::GameFiles;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        params: ChooseGameParams,
    ) -> Result<Outcome<game_files::GameFiles, C>, PreviewError> {
        let (workbench, preview) = context.workbench_and_preview();
        // PRJ-3.14: kept as the install of the title it holds, whatever the project is for.
        let title = params
            .title
            .unwrap_or_else(|| Preview::title_of_folder(&params.path));
        let flavour = match (title, workbench.flavour()) {
            (Title::Hexen2, _) => Flavour::Hexen2,
            (Title::Quake, Flavour::Hexen2) => Flavour::Original,
            (Title::Quake, flavour) => flavour,
        };
        let files = game_files::GameFiles::check(
            Some(&params.path),
            flavour,
            workbench.host.project_base(),
        );
        // A folder with the game is kept though it lacks the project's add-on (PRJ-2.14): the
        // folder is every project's, and the answer names what this one needs.
        if files.state.holds_game() {
            match flavour.title() {
                Title::Quake => preview.config.game = Some(params.path),
                Title::Hexen2 => preview.config.hexen2_game = Some(params.path),
            }
            workbench.set_game_base(preview.game_base_path(workbench.played_game()));
        }
        Ok(Outcome::outside_history(files))
    }
}

/// The id of the command that lists the files the project precaches that the game would not
/// find.
pub const CHECK_FILES: &str = "project.check_files";

/// A precached file the game would not find, as `project.check_files` lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MissingFileFound {
    /// The file: a model's path, or a sound's under `sound/`.
    pub file: String,
    /// Where the call that precaches it is, `defs.qc:12` from the project's folder.
    pub at: String,
}

/// `project.check_files`: the precached files in neither the project nor the game (L-151).
struct CheckFilesCommand;

impl<C: HasPreview + 'static> Command<C> for CheckFilesCommand {
    const ID: &'static str = CHECK_FILES;
    const SUMMARY: &'static str = "Looks up each model and sound the open project precaches \
        in the project and on the game's search path, and lists those in neither, which the \
        Problems panel then shows at their precache calls (QCD-7.124).";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Project];
    type Params = qs_commands::NoParams;
    type Output = Vec<MissingFileFound>;
    type Error = PreviewError;

    fn run(
        &self,
        context: &mut C,
        _params: qs_commands::NoParams,
    ) -> Result<Outcome<Vec<MissingFileFound>, C>, PreviewError> {
        let (workbench, preview) = context.workbench_and_preview();
        workbench.set_game_base(preview.game_base_path(workbench.played_game()));
        let root = workbench.root().map_or_default(Path::to_path_buf);
        let found = workbench
            .missing_files()
            .iter()
            .map(|missing| MissingFileFound {
                file: missing.file.clone(),
                at: missing.at(&root),
            })
            .collect();
        Ok(Outcome::outside_history(found))
    }
}

/// Registers the `preview.*` commands and `scenario.run`.
///
/// # Errors
///
/// [`RegisterError`] when one of their ids is taken.
pub fn register_preview<C: HasPreview + 'static>(
    registry: &mut Registry<C>,
) -> Result<(), RegisterError> {
    registry.register(PlayCommand)?;
    installed::register_installed(registry)?;
    registry.register(ControlCommand::<PauseControl>(core::marker::PhantomData))?;
    registry.register(ControlCommand::<ResumeControl>(core::marker::PhantomData))?;
    registry.register(ControlCommand::<StepControl>(core::marker::PhantomData))?;
    registry.register(ControlCommand::<RestartControl>(core::marker::PhantomData))?;
    registry.register(ControlCommand::<StopControl>(core::marker::PhantomData))?;
    registry.register(ControlCommand::<PollControl>(core::marker::PhantomData))?;
    registry.register(ReloadCommand)?;
    registry.register(ScenarioRunCommand)?;
    register_tests(registry)?;
    registry.register(GameCommand)?;
    registry.register(ChooseGameCommand)?;
    registry.register(ExportProject)?;
    registry.register(CheckFilesCommand)?;
    registry.register(game_options::SetGameCommand)?;
    registry.register(SelectCommand)?;
    registry.register(PickCommand)?;
    register_map_game(registry)?;
    registry.register(MapLeaks)?;
    registry.register(MapCompile)?;
    registry.register(MapPlayFromHere)?;
    registry.register(MapPortalsCommand)?;
    registry.register(MapChooseProfile)?;
    registry.register(MapProfiles)?;
    registry.register(MapRunProfile)?;
    register_map_playable(registry)?;
    registry.register(SetFieldCommand)?;
    registry.register(BreakpointCommand)?;
    registry.register(WatchNamesCommand)?;
    registry.register(ActCommand::<ConsoleAct>(core::marker::PhantomData))?;
    registry.register(ActCommand::<WatchAct>(core::marker::PhantomData))?;
    registry.register(ActCommand::<DockAct>(core::marker::PhantomData))?;
    registry.register(ActCommand::<UnwatchAct>(core::marker::PhantomData))?;
    registry.register(ActCommand::<StepByAct>(core::marker::PhantomData))?;
    engine::register_engine(registry)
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

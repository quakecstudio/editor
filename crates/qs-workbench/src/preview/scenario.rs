// SPDX-License-Identifier: GPL-3.0-or-later

//! `scenario.run` (SCN-2.6, P3-19): a scenario file played in `qs-sim` in the process, over the
//! open project's program and the game the preview plays, and its screenshots taken by the
//! preview host started headless.

use std::fmt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use qc_builtins::fte::system::Host;
use qc_progs::{Game, OpcodeSet, Progs, ReadOptions};
use qc_project::Loader;
use qs_bots::{Bots, Weapons};
use qs_bsp::{Bsp, BspFormat, BspLoader};
use qs_commands::{Command, Outcome};
use qs_engine::{
    Client, ClientError, LaunchError, LaunchSpec, RunRoot, RunRootError, StepKind, locate_host,
    prepare_run_root,
};
use qs_sim::hexen2_strings::HostStrings;
use qs_sim::scenario::{Driver, HostWords, Report, Scenario, ScenarioError, Shot};
use qs_sim::{EngineProfile, FteqwFolder, FteqwGameStart, LoadOptions, World};
use qs_vfs::{LoadedFile, StdFs, Vfs};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::HasPreview;
use super::start::opcode_words;
use super::start::socket_path;
use super::{Preview, PreviewError, game_base, place_played, refuse_another_game};
use crate::Workbench;

/// What `scenario.run` answers: the run's report, and the screenshots written.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ScenarioRun {
    /// The run's result (SCN-2.4).
    pub report: Report,
    /// Each screenshot's PNG, beside the scenario, in the order asked for; none when no host
    /// was there to take them (SCN-2.6).
    pub images: Vec<PathBuf>,
}

/// Why a scenario did not run.
#[derive(Debug)]
pub enum ScenarioRunError {
    /// The scenario file could not be read.
    Read(PathBuf, std::io::Error),
    /// Its text does not read as SCN-1 says.
    Parse(PathBuf, ScenarioError),
    /// The project did not build, or there is no game, as Play needs.
    Preview(PreviewError),
    /// The run root could not be made.
    RunRoot(RunRootError),
    /// The game's files or its map do not load.
    Game(String),
    /// The headless host for the screenshots did not start.
    Launch(LaunchError),
    /// The headless host failed a screenshot's command.
    Bridge(ClientError),
    /// A screenshot could not be written.
    Write(PathBuf, std::io::Error),
}

impl fmt::Display for ScenarioRunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(path, error) => write!(f, "{}: {error}", path.display()),
            Self::Parse(path, error) => write!(f, "{}: {error}", path.display()),
            Self::Preview(error) => error.fmt(f),
            Self::RunRoot(error) => error.fmt(f),
            Self::Game(why) => f.write_str(why),
            Self::Launch(error) => error.fmt(f),
            Self::Bridge(error) => write!(f, "the headless host: {error}"),
            Self::Write(path, error) => write!(f, "{}: {error}", path.display()),
        }
    }
}

impl std::error::Error for ScenarioRunError {}

impl From<PreviewError> for ScenarioRunError {
    fn from(error: PreviewError) -> Self {
        Self::Preview(error)
    }
}

impl From<ClientError> for ScenarioRunError {
    fn from(error: ClientError) -> Self {
        Self::Bridge(error)
    }
}

/// Where screenshot `name` of the scenario at `scenario` is written: beside it, as
/// `<scenario>-<name>.png` (SCN-2.6).
#[must_use]
pub(crate) fn image_path(scenario: &Path, name: &str) -> PathBuf {
    let stem = scenario
        .file_stem()
        .map_or_else(|| "scenario".into(), |stem| stem.to_string_lossy());
    scenario.with_file_name(format!("{stem}-{name}.png"))
}

impl Preview {
    /// Builds the open project and plays the scenario at `path` on its program, over the game
    /// the preview plays, in `qs-sim` (SCN-2.11); its screenshots are taken by the preview host
    /// started headless when there is one (SCN-2.6).
    ///
    /// # Errors
    ///
    /// [`ScenarioRunError`]: the file does not read, the project does not build, there is no
    /// game, the map does not load, or a screenshot fails.
    pub fn run_scenario<L: Loader>(
        &self,
        workbench: &mut Workbench<L>,
        path: &Path,
    ) -> Result<ScenarioRun, ScenarioRunError> {
        let text = std::fs::read_to_string(path)
            .map_err(|error| ScenarioRunError::Read(path.to_path_buf(), error))?;
        let scenario = Scenario::parse(&text)
            .map_err(|error| ScenarioRunError::Parse(path.to_path_buf(), error))?;
        let built = workbench.built_program()?;
        refuse_another_game(&built.progs, built.game)?;
        let beside = workbench.beside_open_map(&scenario.map);
        place_played(
            &built.project,
            &built.mod_name,
            &scenario.map,
            beside.as_deref(),
        )?;
        let (base, flavour) = game_base(
            self.config.game.as_deref(),
            built.flavour,
            built.base.as_deref(),
        )?;
        let run_root = prepare_run_root(
            &built.project,
            flavour,
            &base,
            &built.mod_name,
            built.base.as_deref(),
        )
        .map_err(ScenarioRunError::RunRoot)?;
        let words = engine_words(&run_root, &scenario);
        let report = play_on_game(&words, &scenario, built.game, built.opcodes)?;
        let mut images = Vec::new();
        if report.screenshots.is_empty() {
            return Ok(ScenarioRun { report, images });
        }
        let Ok(host) = locate_host(self.config.host.as_deref(), &self.config.app) else {
            return Ok(ScenarioRun { report, images });
        };
        let mut extra = vec![
            LaunchSpec::HEADLESS.to_owned(),
            LaunchSpec::DEFINITION.to_owned(),
            built.game.name().to_owned(),
        ];
        extra.extend(opcode_words(built.opcodes));
        let spec = LaunchSpec {
            host,
            run_root,
            map: Some(scenario.map),
            socket: socket_path(),
            extra,
        };
        let mut running = spec
            .launch("QuakeC Studio")
            .map_err(ScenarioRunError::Launch)?;
        let taken = shoot(&mut running.client, &report.screenshots, path, &mut images);
        if let Err(error) = running.client.shutdown() {
            tracing::debug!(%error, "the headless host did not answer shutdown");
        }
        if let Err(error) = running.child.wait() {
            tracing::debug!(%error, "the headless host was not waited for");
        }
        taken?;
        Ok(ScenarioRun { report, images })
    }
}

/// The engine command line a scenario plays on in `run_root`: its base directory, its game
/// when it has one, then the scenario's own `engine` words (SCN-1.2).
pub(crate) fn engine_words(run_root: &RunRoot, scenario: &Scenario) -> Vec<String> {
    let mut words = vec![
        "-basedir".to_owned(),
        run_root.path.to_string_lossy().into_owned(),
    ];
    words.extend(run_root.game_words());
    words.extend(scenario.engine.iter().cloned());
    words
}

/// The scenario played in `qs-sim` as `game`, its program run with `opcodes`, on the game the
/// engine command line `words` names,
/// its progs and map read from that game's search path as `game`'s server reads them (SCN-2.11,
/// SCN-2.9, SCN-2.10): what `scenario.run` plays once the project is built, and what
/// `cargo xtask scenario` plays on a test game.
///
/// # Errors
///
/// [`ScenarioRunError::Game`] when the search path, the progs, the map or Hexen II's
/// `strings.txt` do not load.
pub fn play_on_game(
    words: &[String],
    scenario: &Scenario,
    game: Game,
    opcodes: OpcodeSet,
) -> Result<Report, ScenarioRunError> {
    with_game(words, scenario, game, opcodes, |world, progs, bots| {
        scenario.run(world, progs, bots)
    })
}

/// What `play` makes of the game [`play_on_game`] plays `scenario` on: its world, loaded and
/// settled, its progs, and the bots to drive before each frame.
///
/// # Errors
///
/// As [`play_on_game`].
pub fn with_game<T>(
    words: &[String],
    scenario: &Scenario,
    game: Game,
    opcodes: OpcodeSet,
    play: impl FnOnce(&mut World, &Progs<'_>, &mut dyn Driver) -> T,
) -> Result<T, ScenarioRunError> {
    let game_error = |why: String| ScenarioRunError::Game(why);
    let host_words = GameWords::of(words, game);
    let gamedir = host_words.gamedir;
    // SCN-2.10, QW-15.1: QuakeWorld's search path, `id1`, `qw` and the gamedir; H2-8: Hexen
    // II's, `data1` and the mission pack; else Quake's, as the preview reads the game.
    let open = || {
        match opcodes {
            OpcodeSet::Fteqw => return Ok(Vfs::fteqw(StdFs, words, ".")),
            OpcodeSet::Game => {}
        }
        match game {
            Game::Quake => Vfs::new(StdFs, words, "."),
            Game::QuakeWorld => Vfs::quake_world(StdFs, words, ".", gamedir),
            Game::Hexen2 => Vfs::hexen2(StdFs, words, "."),
        }
        .map_err(|e| game_error(e.to_string()))
    };
    let vfs = Rc::new(open()?);
    let host = HostWords::of(words);
    let start = match opcodes {
        OpcodeSet::Fteqw => Some(FteqwGameStart::new(&vfs, words)),
        OpcodeSet::Game => None,
    };
    let read = |name: &str| -> Result<Vec<u8>, ScenarioRunError> {
        vfs.load(name.as_bytes())
            .map_err(|e| game_error(format!("{name}: {e}")))?
            .map(LoadedFile::into_bytes)
            .ok_or_else(|| game_error(format!("{name} is not on the game's search path")))
    };
    // SCN-2.9, QW-1.1: QuakeWorld's server reads `qwprogs.dat`, and `progs.dat` without one;
    // H2-2.4: Hexen II's the one `maplist.txt` names for the map.
    // FTEBI-53.6: FTE's server chooses in its own way.
    let progs_name = match (&start, game) {
        (Some(start), _) => {
            let mut settings = host.settings.iter().rev();
            let deathmatch = settings.find(|(name, _)| name == "deathmatch");
            let deathmatch = deathmatch.map(|(_, value)| value.as_str());
            start.program(&scenario.map, None, deathmatch)
        }
        (None, Game::QuakeWorld) if vfs.find(b"qwprogs.dat").is_some() => "qwprogs.dat".to_owned(),
        (None, Game::Quake | Game::QuakeWorld) => "progs.dat".to_owned(),
        (None, Game::Hexen2) => vfs.hexen2_progs(&scenario.map),
    };
    let progs_bytes = read(&progs_name)?;
    let map = format!("maps/{}.bsp", scenario.map);
    let bsp_bytes = read(&map)?;
    let progs = Progs::read_with(&progs_bytes, ReadOptions::of(game))
        .map_err(|e| game_error(format!("{progs_name}: {e}")))?;
    // H2-10.1: Hexen II's maps are BSP29 with eight hulls in each model.
    let bsp = Bsp::read_format(&bsp_bytes, BspLoader::default(), BspFormat::from(game), &[])
        .map_err(|e| game_error(e.message(&scenario.map)))?;
    // H2-6.1: only Hexen II's server loads strings.txt, and fails without a line of it.
    let host_strings = match game {
        Game::Quake | Game::QuakeWorld => HostStrings::default(),
        Game::Hexen2 => {
            HostStrings::parse(&read(HostStrings::FILE)?).map_err(|e| game_error(e.to_string()))?
        }
    };
    let files = open()?;
    let reader = Rc::new(move |name: &str| {
        files
            .load(name.as_bytes())
            .ok()
            .flatten()
            .map(LoadedFile::into_bytes)
    });
    // SCN-2.11: id's builtin table, as DIFF-16.1 plays a route; the scenario's seed (SCN-1.3);
    // the slots and settings its engine words choose (BOT-9.2).
    let mut options = LoadOptions {
        edition: vfs.edition(),
        seed: scenario.seed,
        maxplayers: host.maxplayers,
        settings: host.settings,
        host_strings,
        profile: EngineProfile::for_opcodes(opcodes),
        opcodes,
        ..host_words.options(game)
    };
    if let Some(start) = start {
        options.startup = start.bare_text().into_bytes();
        options.settings.splice(0..0, start.settings());
        options.fteqw = start.options(&progs_name);
        options.system = Host::new(Rc::new(FteqwFolder::new(Rc::clone(&vfs))));
    }
    let mut world = World::load(&progs, &scenario.map, &bsp, reader, options)
        .map_err(|e| game_error(e.to_string()))?;
    world
        .settle(&progs)
        .map_err(|e| game_error(e.to_string()))?;
    // BOT-9.1: a game with room for bots plays them in its map. A scenario is Quake's (SCN-2.11), and
    // its bots hold its weapons.
    let mut bots = Bots::default().with_weapons(Weapons::of(world.game()));
    if host.maxplayers.is_multiplayer() {
        bots.enter_level(&bsp)
            .map_err(|e| game_error(e.to_string()))?;
    }
    Ok(play(&mut world, &progs, &mut bots))
}

/// What a scenario's host reads from its engine command line besides the search path's own
/// words (SCN-2.10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GameWords<'w> {
    /// QuakeWorld's game directory: its server reads no `-game` (QW-15.1), so the preview's
    /// loader runs `gamedir` with the last one before the map, which adds its folder and sets
    /// the serverinfo's `*gamedir` (QW-15.3, QW-15.8); `None` for the other games.
    gamedir: Option<&'w str>,
    /// `com_basedir`, under which `gamedir` names its folder: the first `-basedir`'s, as the
    /// search path reads it (QW-15.3), else the current directory.
    basedir: &'w str,
}

impl<'w> GameWords<'w> {
    /// The words of `words` for a host of `game`.
    fn of(words: &'w [String], game: Game) -> Self {
        let values = |flag: &'w str| {
            words.windows(2).filter_map(move |pair| match pair {
                [word, value] if word == flag => Some(value.as_str()),
                _ => None,
            })
        };
        Self {
            gamedir: match game {
                Game::QuakeWorld => values("-game").next_back(),
                Game::Quake | Game::Hexen2 => None,
            },
            basedir: values("-basedir").next().unwrap_or("."),
        }
    }

    /// A new host's options for `game` from these words: QuakeWorld's startup text, as the
    /// preview's (QW-15.8, QW-15.11), and its base directory (QW-15.3).
    fn options(self, game: Game) -> LoadOptions {
        LoadOptions {
            startup: match game {
                Game::QuakeWorld => LoadOptions::quake_world_startup(self.gamedir, &[]),
                Game::Quake | Game::Hexen2 => Vec::new(),
            },
            basedir: self.basedir.to_owned(),
            ..LoadOptions::default()
        }
    }
}

/// Each of `shots` taken by the headless host: the game paused, the player moved to the
/// shot's place, one frame stepped and the frame written beside the scenario (SCN-2.6).
fn shoot(
    client: &mut Client,
    shots: &[Shot],
    scenario: &Path,
    images: &mut Vec<PathBuf>,
) -> Result<(), ScenarioRunError> {
    client.pause()?;
    for shot in shots {
        client.spawn_player_at(shot.origin.get(), shot.angles)?;
        client.step(StepKind::Frame)?;
        let png = client.screenshot_png(None)?;
        let file = image_path(scenario, &shot.name);
        std::fs::write(&file, png).map_err(|error| ScenarioRunError::Write(file.clone(), error))?;
        images.push(file);
    }
    Ok(())
}

/// The id of the command that plays a scenario file (SCN-2.6).
pub(crate) const SCENARIO_RUN: &str = "scenario.run";
/// The parameters of `scenario.run`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScenarioRunParams {
    /// The scenario file (`docs/spec/scenario.md`).
    pub path: PathBuf,
}

/// `scenario.run`: builds the open project and plays a scenario on its program (SCN-2.6).
pub(super) struct ScenarioRunCommand;

impl<C: HasPreview + 'static> Command<C> for ScenarioRunCommand {
    const ID: &'static str = SCENARIO_RUN;
    const SUMMARY: &'static str = "Builds the open project and plays a scenario file on it in \
        the server simulation, answering whether each assertion held, with the values read, and \
        writing its screenshots beside it.";
    type Params = ScenarioRunParams;
    type Output = ScenarioRun;
    type Error = ScenarioRunError;

    fn run(
        &self,
        context: &mut C,
        ScenarioRunParams { path }: ScenarioRunParams,
    ) -> Result<Outcome<ScenarioRun, C>, ScenarioRunError> {
        let (workbench, preview) = context.workbench_and_preview();
        let ran = preview.run_scenario(workbench, &path)?;
        Ok(Outcome::outside_history(ran))
    }
}

#[cfg(test)]
mod tests;

// SPDX-License-Identifier: GPL-3.0-or-later

//! `cargo xtask smoke`: the smoke test run before a release tag (L-254, QA-18). It plays the
//! user's journeys end to end, each the way a person or an agent does it, and checks what each
//! one ends with, not only that its calls answered:
//!
//! - `generated`: generated levels made, compiled, checked and played to their exits
//!   ([`journeys::generated`]).
//! - `real`: the levels the games ship, played ([`journeys::real`]).
//! - `id`: every level of id's Quake played to its exit ([`journeys::id_levels`]).
//! - `mod`: QuakeC edited, built and seen in the game ([`journeys::modding`]).
//! - `map`: a level built by hand and played from the editor ([`journeys::map_edit`]).
//! - `cli`: a project made, built, checked and tested on the command line
//!   ([`journeys::command_line`]).
//! - `agent`: an agent working in the project over the Agent Client Protocol
//!   ([`journeys::agent`]).
//! - `sweep`: every command of the registry called once on each surface ([`journeys::sweep`]).
//!
//! Each case is a row of `target/smoke/<run>/report.md` and `report.json`. The run is compared
//! with the last one, kept in the app's cache folder, and prints what got worse.

mod acp_agent;
mod cli;
mod journeys;
mod level_player;
mod mcp;
mod report;
mod socket;
mod surface;

use std::collections::BTreeSet;

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::corpus::asset_cache;
use crate::release_host;
use journeys::agent::{self, Speaker};
use journeys::generated::{self, Size};
use journeys::{command_line, id_levels, map_edit, modding, real, sweep};
use mcp::{Launch, Mcp};
use report::{Report, Row, Verdict};
use serde_json::json;
use socket::Socket;
use surface::Surface;

/// The seeds every run plays, so a run is comparable with the last.
const SEEDS: [u64; 3] = [1, 2, 3];
/// The folder the scratch project is copied to: a mod's own name, not a game's folder such as
/// `id1` or `data1`, which the preview host refuses.
const MOD: &str = "smokemod";
/// How long the desktop app may take to open its project.
const APP_WAIT: Duration = Duration::from_secs(120);
/// How often the desktop app is asked whether its project is open.
const APP_POLL: Duration = Duration::from_millis(500);

/// A journey of the smoke test.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Journey {
    /// Generated levels, made and played to their exits.
    Generated,
    /// The levels the games ship, played.
    Real,
    /// Every level of id's Quake, played to its exit.
    Id,
    /// QuakeC edited, checked, fixed, played, committed and restored.
    Mod,
    /// A level built by hand, edited, saved, compiled and played from the editor.
    Map,
    /// A project made, built, checked and tested on the command line.
    Cli,
    /// An agent working in the project over the Agent Client Protocol.
    Agent,
    /// Every command called once, after the journeys.
    Sweep,
}

impl Journey {
    const ALL: [Self; 8] = [
        Self::Generated,
        Self::Real,
        Self::Id,
        Self::Mod,
        Self::Map,
        Self::Cli,
        Self::Agent,
        Self::Sweep,
    ];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Generated => "generated",
            Self::Real => "real",
            Self::Id => "id",
            Self::Mod => "mod",
            Self::Map => "map",
            Self::Cli => "cli",
            Self::Agent => "agent",
            Self::Sweep => "sweep",
        }
    }
}

/// A game whose install the journeys play over.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Game {
    /// Quake.
    Quake,
    /// Hexen II.
    Hexen2,
}

impl Game {
    const ALL: [Self; 2] = [Self::Quake, Self::Hexen2];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Quake => "quake",
            Self::Hexen2 => "hexen2",
        }
    }

    /// The project generated levels are made in.
    const fn project(self) -> Project {
        match self {
            Self::Quake => Project::Id1,
            Self::Hexen2 => Project::Hexen2,
        }
    }

    fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|game| game.name() == name)
    }
}

/// A project a journey opens: a corpus codebase copied into the run, over a game's install.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Project {
    /// id's QuakeC 1.01.
    Id1,
    /// id's QuakeWorld QuakeC, read as QuakeWorld from its files.
    QuakeWorld,
    /// uHexen2's HexenC.
    Hexen2,
}

impl Project {
    const fn name(self) -> &'static str {
        match self {
            Self::Id1 => "id1",
            Self::QuakeWorld => "quakeworld",
            Self::Hexen2 => "hexen2",
        }
    }

    /// The corpus codebase the project is copied from (`corpus/manifest.toml`).
    const fn codebase(self) -> &'static str {
        match self {
            Self::Id1 => "id-1.01",
            Self::QuakeWorld => "quakeworld",
            Self::Hexen2 => "hexen2",
        }
    }

    /// The game whose install the project plays over.
    pub(crate) const fn game(self) -> Game {
        match self {
            Self::Id1 | Self::QuakeWorld => Game::Quake,
            Self::Hexen2 => Game::Hexen2,
        }
    }
}

/// The surface a journey runs on, as its rows name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Via {
    /// `quakec-ide mcp`, serving its own session.
    Mcp,
    /// `quakec-ide` on the command line.
    Cli,
    /// The desktop app's socket.
    Socket,
    /// `quakec-ide mcp --connect`, running its tools in the desktop app's session.
    AppMcp,
    /// An agent over the Agent Client Protocol, handed `quakec-ide mcp`.
    Acp,
    /// An agent over the Agent Client Protocol, handed `quakec-ide mcp --connect`.
    AppAcp,
}

impl Via {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Mcp => "mcp",
            Self::Cli => "cli",
            Self::Socket => "socket",
            Self::AppMcp => "mcp --connect",
            Self::Acp => "acp",
            Self::AppAcp => "acp --connect",
        }
    }
}

/// Whether an install was named with `--game` or is the run's own fallback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Named {
    /// `--game` named it.
    ByUser,
    /// LibreQuake from the test assets, which has none of the games' own levels.
    Fallback,
}

/// `cargo xtask smoke [--journey ...] [--game <game>=<dir>]... [--size ...] [--seed ...]`.
#[derive(clap::Parser, Debug)]
pub(crate) struct Args {
    /// The journeys to run; every one when none is named.
    #[arg(long = "journey", value_enum, value_delimiter = ',')]
    journeys: Vec<Journey>,
    /// A game's install, as `quake=<dir>` or `hexen2=<dir>`. Quake plays LibreQuake from the
    /// test assets when no install is named; Hexen II's journeys run only with one.
    #[arg(long = "game", value_parser = game_dir)]
    games: Vec<(Game, PathBuf)>,
    /// The generated levels' sizes; every size when none is named.
    #[arg(long = "size", value_enum, value_delimiter = ',')]
    sizes: Vec<Size>,
    /// The seeds of the generated levels, besides one drawn afresh each run; 1, 2 and 3 when
    /// none is named.
    #[arg(long = "seed", value_delimiter = ',')]
    seeds: Vec<u64>,
    /// The id levels the id journey plays, such as e1m3; every one, in the game's order, when
    /// none is named.
    #[arg(long = "level", value_delimiter = ',', value_parser = id_level)]
    levels: Vec<&'static str>,
    /// Also run the generated, mod and map journeys and the sweep in the desktop app, which
    /// opens its window on the screen: over its socket, and through `quakec-ide mcp --connect`.
    #[arg(long)]
    on_screen: bool,
    /// Also give the agent journey's task to Claude Code through its ACP adapter, which needs
    /// Node and a signed-in `claude`, and costs tokens.
    #[arg(long)]
    live_agent: bool,
}

fn id_level(text: &str) -> Result<&'static str, String> {
    journeys::id_levels::LEVELS
        .into_iter()
        .find(|level| *level == text)
        .ok_or_else(|| format!("{text}: not one of id's levels, start, e1m1 to e4m8 and end"))
}

fn game_dir(text: &str) -> Result<(Game, PathBuf), String> {
    let (name, dir) = text
        .split_once('=')
        .ok_or_else(|| format!("{text}: give <game>=<dir>, such as quake=~/Games/quake"))?;
    let game =
        Game::parse(name).ok_or_else(|| format!("{name}: the games are quake and hexen2"))?;
    Ok((game, PathBuf::from(dir)))
}

/// One run: where it writes, what it plays and what it found.
pub(crate) struct Run {
    /// `target/smoke/<run>`.
    pub(crate) dir: PathBuf,
    /// The release `quakec-ide`.
    pub(crate) exe: PathBuf,
    /// The release desktop app, built for `--on-screen`.
    studio: Option<PathBuf>,
    /// The surface the journey running now is on.
    pub(crate) via: Via,
    /// Each game's install, with whether `--game` named it.
    installs: Vec<(Game, PathBuf, Named)>,
    /// The generated levels' sizes.
    pub(crate) sizes: Vec<Size>,
    /// The generated levels' seeds, the fresh one last.
    pub(crate) seeds: Vec<u64>,
    /// The id levels to play; every one when empty.
    pub(crate) levels: Vec<&'static str>,
    /// Every command a journey called, for the sweep's list of what only it touched.
    used: BTreeSet<String>,
    report: Report,
}

impl Run {
    /// The install `game` plays over, with whether it was named.
    pub(crate) fn install(&self, game: Game) -> Option<(&Path, Named)> {
        self.installs
            .iter()
            .find(|(which, _, _)| *which == game)
            .map(|(_, dir, named)| (dir.as_path(), *named))
    }

    /// Adds a case's row, printing it as it comes.
    pub(crate) fn add(&mut self, row: Row) {
        println!(
            "{:<7} {} / {} / {} ({:.1} s): {}",
            match row.verdict {
                Verdict::Pass => "ok",
                Verdict::Fail => "FAIL",
                Verdict::NotRun => "not run",
            },
            row.journey,
            row.case,
            row.surface,
            row.secs,
            row.detail
        );
        self.report.rows.push(row);
    }

    /// Adds a row for a case that was not run, and why.
    pub(crate) fn not_run(&mut self, journey: Journey, case: &str, why: String) {
        self.add(Row {
            journey: journey.name().to_owned(),
            case: case.to_owned(),
            surface: self.via.name().to_owned(),
            verdict: Verdict::NotRun,
            detail: why,
            secs: 0.0,
            finished: None,
        });
    }
}

/// Runs the stub agent the agent journey starts ([`acp_agent`]).
pub(crate) fn agent_main() -> Result<bool, String> {
    acp_agent::main()
}

/// Makes the run's folder under `runs`, named by the first number from `stamp` on that no other run
/// has: two started in one second would share a project and its game's checkpoints.
fn claim(runs: &Path, stamp: u64) -> Result<(u64, PathBuf), String> {
    fs::create_dir_all(runs).map_err(|e| format!("{}: {e}", runs.display()))?;
    for stamp in stamp.. {
        let dir = runs.join(stamp.to_string());
        match fs::create_dir(&dir) {
            Ok(()) => return Ok((stamp, dir)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("{}: {e}", dir.display())),
        }
    }
    Err(format!("{}: no number is left for a run", runs.display()))
}

/// Runs the smoke test; true when no case failed.
pub(crate) fn main(root: &Path, args: &Args) -> Result<bool, String> {
    let exe = build(root)?;
    let studio = if args.on_screen {
        Some(build_studio(root, &exe)?)
    } else {
        None
    };
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs();
    let (stamp, dir) = claim(&root.join("target").join("smoke"), stamp)?;
    let mut seeds = if args.seeds.is_empty() {
        SEEDS.to_vec()
    } else {
        args.seeds.clone()
    };
    // One seed drawn afresh each run, so the generator meets levels no run has played.
    seeds.push(stamp);
    let assets = asset_cache().ok_or("no cache folder for the test assets")?;
    let installs = Game::ALL
        .into_iter()
        .filter_map(|game| {
            install(game, &args.games, &assets).map(|(dir, named)| (game, dir, named))
        })
        .collect();
    let mut run = Run {
        dir,
        exe,
        studio,
        via: Via::Mcp,
        installs,
        sizes: if args.sizes.is_empty() {
            vec![Size::Small, Size::Medium, Size::Large]
        } else {
            args.sizes.clone()
        },
        seeds,
        levels: args.levels.clone(),
        used: BTreeSet::new(),
        report: Report::default(),
    };
    // In the order of ALL, so the sweep comes last, in the state the journeys left.
    let journeys = Journey::ALL
        .into_iter()
        .filter(|journey| args.journeys.is_empty() || args.journeys.contains(journey));
    for journey in journeys {
        match journey {
            Journey::Generated => {
                for game in Game::ALL {
                    on_mcp(
                        &mut run,
                        journey,
                        game.project(),
                        &assets,
                        &mut |run, surface, _| {
                            generated::run(run, game, surface);
                        },
                    );
                }
            }
            Journey::Real => real::run(&mut run, &assets),
            Journey::Id => id_levels::run(&mut run, &assets),
            Journey::Mod => modding::run(&mut run, &assets),
            Journey::Map => map_edit::run(&mut run, &assets),
            Journey::Cli => command_line::run(&mut run, &assets),
            Journey::Agent => {
                let speakers: &[Speaker] = if args.live_agent {
                    &[Speaker::Stub, Speaker::ClaudeCode]
                } else {
                    &[Speaker::Stub]
                };
                agent::run(&mut run, &assets, speakers);
            }
            Journey::Sweep => sweep::run(&mut run, &assets)?,
        }
    }
    if args.on_screen {
        on_screen(&mut run, &assets, args)?;
    }
    finish(&run)
}

/// The install `game` plays: the one `--game` names, else LibreQuake for Quake.
fn install(game: Game, named: &[(Game, PathBuf)], assets: &Path) -> Option<(PathBuf, Named)> {
    named
        .iter()
        .find(|(which, _)| *which == game)
        .map(|(_, dir)| (dir.clone(), Named::ByUser))
        .or_else(|| {
            (game == Game::Quake).then(|| (assets.join("librequake-lite"), Named::Fallback))
        })
}

/// A project copied into the run, over its game's install, ready for a server to open.
pub(crate) struct Setup {
    /// What the journey and project are called in the report.
    pub(crate) label: String,
    /// `target/smoke/<run>/<journey>-<project>`.
    work: PathBuf,
    /// The scratch project.
    pub(crate) project: PathBuf,
    /// The game's install.
    pub(crate) install: PathBuf,
    /// The home folder the programs run with: `work/home`, reached on Unix through a short
    /// link in `/tmp` ([`short_home`]).
    home: PathBuf,
}

/// The environment that gives a program `home` as its home folder, each platform's app
/// folders under it (`qs-paths`): so its settings, cache and logs are the run's own, and a
/// command such as `settings.reset` never touches the user's. The XDG folders are set to their
/// defaults under `home`, as an unset one falls back to.
pub(crate) fn home_vars(home: &Path) -> [(&'static str, PathBuf); 7] {
    [
        ("HOME", home.to_path_buf()),
        ("APPDATA", home.join("roaming")),
        ("LOCALAPPDATA", home.join("local")),
        ("XDG_CACHE_HOME", home.join(".cache")),
        ("XDG_CONFIG_HOME", home.join(".config")),
        ("XDG_DATA_HOME", home.join(".local").join("share")),
        ("XDG_STATE_HOME", home.join(".local").join("state")),
    ]
}

/// Where the short links to the programs' home folders go. The desktop app's socket lies
/// under its home (`Library/Caches/QuakeC Studio/app.sock` on macOS, `qs-paths`), and a
/// Unix socket's path fits in `sockaddr_un`'s `sun_path`: 104 bytes on macOS, 108 on Linux.
/// A home deep in `target/smoke/<run>/` is past that, and the app then serves no socket.
#[cfg(unix)]
const SHORT_HOMES: &str = "/tmp";

/// A short path to `home` for the setup `name` of the run `stamp`: on Unix a link in
/// [`SHORT_HOMES`], elsewhere `home` itself, as a named pipe has no such limit.
fn short_home(home: &Path, stamp: &str, name: &str) -> Result<PathBuf, String> {
    fs::create_dir_all(home).map_err(|e| format!("{}: {e}", home.display()))?;
    #[cfg(unix)]
    {
        let link = Path::new(SHORT_HOMES).join(format!("qss-{stamp}-{name}"));
        // A link left by an earlier run of the same second and setup is replaced.
        let _stale = fs::remove_file(&link);
        std::os::unix::fs::symlink(home, &link).map_err(|e| format!("{}: {e}", link.display()))?;
        Ok(link)
    }
    #[cfg(not(unix))]
    {
        let _unused = (stamp, name);
        Ok(home.to_path_buf())
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        if self.home != self.work.join("home") {
            let _gone = fs::remove_file(&self.home);
        }
    }
}

impl Setup {
    /// Copies `project`'s codebase into the run. A journey whose game has no install is not
    /// run, and one whose project cannot be made fails its setup: both add their row.
    pub(crate) fn new(
        run: &mut Run,
        journey: Journey,
        project: Project,
        assets: &Path,
    ) -> Option<Self> {
        let label = format!("{} {} {}", journey.name(), project.name(), run.via.name());
        Self::labelled(run, journey, project, assets, label)
    }

    /// The same, called `label`, for a journey that has more than one project open at once.
    pub(crate) fn labelled(
        run: &mut Run,
        journey: Journey,
        project: Project,
        assets: &Path,
        label: String,
    ) -> Option<Self> {
        let game = project.game();
        let Some((install, _)) = run.install(game) else {
            run.not_run(
                journey,
                project.name(),
                format!("no {0} install: give --game {0}=<dir>", game.name()),
            );
            return None;
        };
        let install = install.to_path_buf();
        if !install.is_dir() {
            fail_start(
                run,
                &label,
                format!("{}: no such folder", install.display()),
            );
            return None;
        }
        let name = label.replace(' ', "-").replace("--", "");
        let work = run.dir.join(&name);
        let stamp = run
            .dir
            .file_name()
            .map_or_default(|stamp| stamp.to_string_lossy().into_owned());
        let made = scratch_project(project, assets, &work)
            .and_then(|dir| Ok((dir, short_home(&work.join("home"), &stamp, &name)?)));
        match made {
            Ok((dir, home)) => Some(Self {
                label,
                work,
                project: dir,
                install,
                home,
            }),
            Err(why) => {
                fail_start(run, &label, why);
                None
            }
        }
    }

    /// The home folder the programs run with, so their settings, cache and logs are the run's.
    pub(crate) fn home(&self) -> &Path {
        &self.home
    }

    /// Starts `quakec-ide mcp` on the project, in a home folder of the run's own.
    pub(crate) fn start(&self, run: &Run) -> Result<Mcp, surface::CallError> {
        Mcp::start(&Launch {
            exe: &run.exe,
            project: &self.project,
            game: &self.install,
            write: &self.work,
            stderr: &self.work.join("mcp.stderr"),
            home: &self.home,
            connect: None,
        })
    }

    /// Opens the desktop app on the project, with the game's install chosen, once its project
    /// is open.
    pub(crate) fn open_app(&self, run: &Run) -> Result<Socket, String> {
        let studio = run
            .studio
            .as_deref()
            .ok_or("the desktop app was not built")?;
        let mut app = Socket::start(studio, &self.project, &self.home)
            .map_err(|e| format!("the desktop app: {e}"))?;
        let started = Instant::now();
        while let Err(why) = app.call("project.info", json!({}), APP_WAIT) {
            if started.elapsed() > APP_WAIT {
                return Err(format!("the desktop app opened no project: {why}"));
            }
            thread::sleep(APP_POLL);
        }
        app.call(
            "preview.choose_game",
            json!({ "path": self.install }),
            APP_WAIT,
        )
        .map_err(|e| format!("preview.choose_game: {e}"))?;
        Ok(app)
    }

    /// Starts `quakec-ide mcp --connect` on the app serving `socket`, in the same home folder.
    fn start_connected(&self, run: &Run, socket: &Path) -> Result<Mcp, surface::CallError> {
        Mcp::start(&Launch {
            exe: &run.exe,
            project: &self.project,
            game: &self.install,
            write: &self.work,
            stderr: &self.work.join("mcp.stderr"),
            home: &self.home,
            connect: Some(socket),
        })
    }

    /// Stops `server`, keeping the commands it was called with as used by a journey; a server
    /// that does not stop cleanly fails the setup.
    pub(crate) fn stop(&self, run: &mut Run, server: Mcp) {
        run.used.extend(server.used().iter().cloned());
        if let Err(why) = server.stop() {
            fail_start(
                run,
                &self.label,
                format!("the server did not stop cleanly: {why}"),
            );
        }
    }
}

/// The journeys run in the desktop app, each in an app of its own: on its socket, then through
/// `quakec-ide mcp --connect`. One generated level and the mod and map journeys run on both;
/// the sweep runs on the socket, which also serves the app window's own commands.
fn on_screen(run: &mut Run, assets: &Path, args: &Args) -> Result<(), String> {
    let chosen = |journey: Journey| args.journeys.is_empty() || args.journeys.contains(&journey);
    for via in [Via::Socket, Via::AppMcp] {
        if chosen(Journey::Generated) {
            let (sizes, seeds) = (run.sizes.clone(), run.seeds.clone());
            run.sizes = vec![Size::Small];
            run.seeds = seeds.first().copied().into_iter().collect();
            on_app(
                run,
                via,
                Journey::Generated,
                Project::Id1,
                assets,
                &mut |run, surface, _| generated::run(run, Game::Quake, surface),
            );
            run.sizes = sizes;
            run.seeds = seeds;
        }
        if chosen(Journey::Mod) {
            on_app(
                run,
                via,
                Journey::Mod,
                Project::Id1,
                assets,
                &mut modding::cases,
            );
        }
        if chosen(Journey::Map) {
            on_app(
                run,
                via,
                Journey::Map,
                Project::Id1,
                assets,
                &mut map_edit::cases,
            );
        }
    }
    if chosen(Journey::Agent) {
        agent::on_app(run, assets);
    }
    if chosen(Journey::Sweep) {
        run.via = Via::Socket;
        let swept = sweep::on_app(run, assets);
        run.via = Via::Mcp;
        swept?;
    }
    Ok(())
}

/// Copies `project`'s codebase into the run, opens the desktop app on it and runs `cases` on
/// `via`: the app's socket, or `quakec-ide mcp --connect` to it.
pub(crate) fn on_app(
    run: &mut Run,
    via: Via,
    journey: Journey,
    project: Project,
    assets: &Path,
    cases: &mut dyn FnMut(&mut Run, &mut dyn Surface, &Path),
) {
    run.via = via;
    if let Some(setup) = Setup::new(run, journey, project, assets) {
        match setup.open_app(run) {
            Ok(mut app) => match via {
                Via::AppMcp => match setup.start_connected(run, app.path()) {
                    Ok(mut server) => {
                        cases(run, &mut server, &setup.project);
                        setup.stop(run, server);
                    }
                    Err(why) => fail_start(run, &setup.label, why.to_string()),
                },
                Via::Mcp | Via::Cli | Via::Socket | Via::Acp | Via::AppAcp => {
                    cases(run, &mut app, &setup.project)
                }
            },
            Err(why) => fail_start(run, &setup.label, why),
        }
    }
    run.via = Via::Mcp;
}

/// Copies `project`'s codebase into the run, starts `quakec-ide mcp` on it over its game's
/// install and runs `cases` there, with the project's folder.
pub(crate) fn on_mcp(
    run: &mut Run,
    journey: Journey,
    project: Project,
    assets: &Path,
    cases: &mut dyn FnMut(&mut Run, &mut dyn Surface, &Path),
) {
    run.via = Via::Mcp;
    let Some(setup) = Setup::new(run, journey, project, assets) else {
        return;
    };
    let mut server = match setup.start(run) {
        Ok(server) => server,
        Err(why) => return fail_start(run, &setup.label, why.to_string()),
    };
    cases(run, &mut server, &setup.project);
    setup.stop(run, server);
}

pub(crate) fn fail_start(run: &mut Run, label: &str, why: String) {
    run.add(Row {
        journey: "setup".to_owned(),
        case: label.to_owned(),
        surface: run.via.name().to_owned(),
        verdict: Verdict::Fail,
        detail: why,
        secs: 0.0,
        finished: None,
    });
}

/// The project's corpus codebase copied to `work/smokemod`, its project file's mod renamed.
fn scratch_project(project: Project, assets: &Path, work: &Path) -> Result<PathBuf, String> {
    let source = assets.join("codebase").join(project.codebase());
    if !source.is_dir() {
        return Err(format!(
            "{}: missing; run cargo xtask corpus fetch {}",
            source.display(),
            project.codebase()
        ));
    }
    let dir = work.join(MOD);
    copy_tree(&source, &dir)?;
    let toml = dir.join("quakec.toml");
    if let Ok(text) = fs::read_to_string(&toml) {
        let mut file: toml::Table = text
            .parse()
            .map_err(|e| format!("{}: {e}", toml.display()))?;
        if let Some(table) = file.get_mut("project").and_then(toml::Value::as_table_mut) {
            table.insert("mod".to_owned(), toml::Value::String(MOD.to_owned()));
        }
        fs::write(&toml, file.to_string()).map_err(|e| format!("{}: {e}", toml.display()))?;
    }
    Ok(dir)
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    for entry in fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))? {
        let entry = entry.map_err(|e| format!("{}: {e}", from.display()))?;
        let target = to.join(entry.file_name());
        if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target)
                .map_err(|e| format!("{}: {e}", entry.path().display()))?;
        }
    }
    Ok(())
}

/// Builds the release desktop app beside `quakec-ide`; returns its path.
fn build_studio(root: &Path, exe: &Path) -> Result<PathBuf, String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = std::process::Command::new(cargo)
        .args([
            "build",
            "--locked",
            "--release",
            "--package",
            "quakec-studio",
        ])
        .current_dir(root)
        .status()
        .map_err(|e| format!("cannot build quakec-studio: {e}"))?;
    if !status.success() {
        return Err(format!("cargo build of quakec-studio failed: {status}"));
    }
    Ok(exe.with_file_name(format!("quakec-studio{}", std::env::consts::EXE_SUFFIX)))
}

/// Builds the release `quakec-ide` and the preview host it starts; returns `quakec-ide`'s path.
fn build(root: &Path) -> Result<PathBuf, String> {
    let host = release_host::build(root)?;
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = std::process::Command::new(cargo)
        .args(["build", "--locked", "--release", "--package", "quakec-ide"])
        .current_dir(root)
        .status()
        .map_err(|e| format!("cannot build quakec-ide: {e}"))?;
    if !status.success() {
        return Err(format!("cargo build of quakec-ide failed: {status}"));
    }
    Ok(host.with_file_name(format!("quakec-ide{}", std::env::consts::EXE_SUFFIX)))
}

/// Writes the report, compares it with the last run's and keeps it as the last; true when no
/// case failed.
fn finish(run: &Run) -> Result<bool, String> {
    let kept = qs_paths::current()
        .map_err(|e| e.to_string())?
        .cache()
        .join("smoke");
    let last_path = kept.join("last.json");
    let regressions = run.report.regressions(&Report::read(&last_path));
    run.report.write(&run.dir, &regressions)?;
    fs::create_dir_all(&kept).map_err(|e| format!("{}: {e}", kept.display()))?;
    fs::copy(run.dir.join("report.json"), &last_path)
        .map_err(|e| format!("{}: {e}", last_path.display()))?;
    for regression in &regressions {
        println!("REGRESSION {regression}");
    }
    println!("smoke: report in {}", run.dir.join("report.md").display());
    Ok(run.report.passed() && regressions.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    // No spec statement: L-254, --level names one of id's levels and refuses any other name
    #[test]
    fn an_id_level_is_named_as_the_game_names_it() {
        assert_eq!(id_level("e1m3"), Ok("e1m3"));
        assert_eq!(id_level("end"), Ok("end"));
        assert!(id_level("e5m1").is_err());
        assert!(id_level("E1M3").is_err());
    }

    // No spec statement: L-254, two runs started in one second each have a folder of their own
    #[test]
    fn each_run_has_a_folder_of_its_own() {
        let runs = std::env::temp_dir().join(format!("qs-smoke-claim-{}", std::process::id()));
        assert_eq!(claim(&runs, 7), Ok((7, runs.join("7"))));
        assert_eq!(claim(&runs, 7), Ok((8, runs.join("8"))));
        assert!(runs.join("7").is_dir() && runs.join("8").is_dir());
        assert!(fs::remove_dir_all(&runs).is_ok());
    }

    #[test]
    fn a_game_install_is_named_as_game_equals_dir() {
        assert_eq!(
            game_dir("hexen2=/g/h2"),
            Ok((Game::Hexen2, PathBuf::from("/g/h2")))
        );
        assert!(game_dir("doom=/g").is_err());
        assert!(game_dir("/g/quake").is_err());
    }

    #[test]
    fn quake_falls_back_to_librequake_and_hexen2_to_nothing() {
        let assets = Path::new("/a");
        assert_eq!(
            install(Game::Quake, &[], assets),
            Some((PathBuf::from("/a/librequake-lite"), Named::Fallback))
        );
        assert_eq!(install(Game::Hexen2, &[], assets), None);
        let named = [(Game::Hexen2, PathBuf::from("/g/h2"))];
        assert_eq!(
            install(Game::Hexen2, &named, assets),
            Some((PathBuf::from("/g/h2"), Named::ByUser))
        );
    }

    #[test]
    fn each_project_plays_over_its_games_install() {
        assert_eq!(Project::Id1.game(), Game::Quake);
        assert_eq!(Project::QuakeWorld.game(), Game::Quake);
        assert_eq!(Project::Hexen2.game(), Game::Hexen2);
        assert_eq!(Game::Hexen2.project(), Project::Hexen2);
    }
}

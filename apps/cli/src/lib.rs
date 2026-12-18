// SPDX-License-Identifier: GPL-3.0-or-later

//! `quakec-ide`, QuakeC Studio's command line (GOAL-2, GOAL-4, ADR-0006): it builds and checks
//! a QuakeC project and runs any command of the IDE by its id, through the same command
//! registry the window, the palette and the agent use (PRIN-3), so the command line does
//! nothing the IDE does not.
//!
//! ```text
//! quakec-ide build [<project>] [--dialect <vanilla|fteqcc>] [-- <compiler options>...]
//! quakec-ide check [<project>] [--dialect <vanilla|fteqcc>] [-- <compiler options>...]
//! quakec-ide test [<project>] [--dialect <vanilla|fteqcc>] [--filter <text>] [--game <folder>]
//!                 [-- <compiler options>...]
//! quakec-ide run <command> [<json>] [--project <project> [--dialect <vanilla|fteqcc>]]
//!                [--game <folder>]
//! quakec-ide mcp [<project>] [--dialect <vanilla|fteqcc>] [--read <dir>]... [--write <dir>]...
//!                [--read-only] [--game <folder> | --connect [<socket>]]
//! quakec-ide new <id1|rerelease> <dir> [--from <folder>]
//! quakec-ide commands
//! quakec-ide doctor [--check <games|host|keychain>]... [--game <folder>] [--require-game]
//! ```
//!
//! `build` opens the project (`project.open`), compiles each module and writes its progs.dat
//! and .lno (`project.build`), and prints each module's errors and warnings; `check` prints
//! the project's problems (`project.check`). `test` runs the project's tests (`project.test`,
//! QCT-4.3) and prints each one's verdict. `run` runs the command `<command>` with the JSON
//! object `<json>` as its parameters (`{}` when absent), after opening `--project` when given,
//! and prints what it returned as JSON. `commands` lists the commands `run` and `mcp` offer
//! (`commands.list`): every command but the window's own, the settings' and the layout's, which
//! run in the app or over `mcp --connect`. Where a game is played, `--game` names its folder;
//! without it, `QS_GAME_DIR`, then the folder chosen in the app (the user's settings'
//! `game.folder`), then the first install found in the stores' usual places. The
//! project is the current directory when none is named; `--dialect` reads a project with no
//! `quakec.toml` in that dialect (PRJ-2.17), vanilla otherwise. The options after `--` are the
//! compiler's, id's `qcc` or FTEQCC's by the dialect, added to each module's own (PRJ-2.18):
//! `build` prints what the compiler printed for them, its help, `-asm`'s listing or what
//! `-copy`, `-pak` and `-bspmodels` did. The arguments are read with
//! clap, which prints `--help` and `--version` and says what is wrong with a command line.

mod doctor;

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clap::error::ErrorKind;
use clap::{Parser, Subcommand, ValueEnum};

use qs_commands::{CommandError, Registry, Session};
use qs_mcp::{Connected, ProjectUse, Server, ServerSettings};
use qs_paths::arguments::absolute_paths;
use qs_templates::{Created, Fetch, Folder, GitHub, NEW_PROJECT, Template};
use qs_workbench::{
    BUILD_PROJECT, CHECK_PROJECT, Config, Dialect, Gravity, HasPreview, HasWorkbench, Installs,
    Loader, ModuleBuilt, OPEN_PROJECT, PlaceForm, Preview, PreviewConfig, RUN_TESTS, Reported,
    TestRun, Verdict, Workbench, register_preview,
};
use serde_json::{Value, json};

/// How a run of the command line ended, its process exit status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// It did what was asked: the build wrote every module, the check found no error, the
    /// command ran.
    Success,
    /// The build or the check found errors.
    Problems,
    /// The command line was wrong, the project did not open, or a command failed.
    Failure,
}

impl Exit {
    /// The process exit status: 0, 1 and 2.
    #[must_use]
    pub const fn number(self) -> u8 {
        match self {
            Self::Success => 0,
            Self::Problems => 1,
            Self::Failure => 2,
        }
    }
}

/// The command line as clap reads it.
#[derive(Debug, Parser)]
#[command(
    name = "quakec-ide",
    version,
    about = "QuakeC Studio's command line: build and check a QuakeC project, and run any \
             command of the IDE by its id"
)]
struct Args {
    #[command(subcommand)]
    verb: Verb,
}

/// The subcommands.
#[derive(Debug, Subcommand)]
enum Verb {
    /// Compile each module of a project and write its progs.dat and .lno.
    Build(ProjectArgs),
    /// List every error and warning of a project.
    Check(ProjectArgs),
    /// Build a project and run its tests: its test_ functions and its tests/*.scenario files.
    Test {
        /// The project.
        #[command(flatten)]
        project: ProjectArgs,
        /// Only the tests whose name contains this text.
        #[arg(long)]
        filter: Option<String>,
        /// The game folder scenario tests play over; the first install found otherwise.
        #[arg(long)]
        game: Option<PathBuf>,
        /// The module whose program is tested; the one Play plays otherwise: the one chosen in
        /// the app, else the project's default_module.
        #[arg(long)]
        module: Option<String>,
    },
    /// Run any command by its id with JSON parameters, and print what it returns as JSON.
    Run {
        /// The command's id, as `quakec-ide commands` lists it.
        command: String,
        /// The parameters, a JSON object; `{}` when absent.
        params: Option<String>,
        /// A project to open first.
        #[arg(long)]
        project: Option<PathBuf>,
        /// The dialect a project with no quakec.toml is read in.
        #[arg(long, value_enum, requires = "project")]
        dialect: Option<DialectArg>,
        /// The game folder a command that plays plays over; the one chosen in the app, or the
        /// first install found, otherwise.
        #[arg(long)]
        game: Option<PathBuf>,
    },
    /// Make a new project from a starter template, fetched from GitHub by its pinned commit.
    New {
        /// The starter: id's QuakeC 1.01, the rerelease's, one of the rerelease's add-ons to
        /// build on, or an empty QuakeWorld or Hexen II project.
        #[arg(value_enum)]
        template: TemplateArg,
        /// The new project's directory, new or empty; its name is the mod's.
        path: PathBuf,
        /// Read the template's files from this local copy of its upstream directory instead.
        #[arg(long)]
        from: Option<PathBuf>,
    },
    /// List the commands `run` and `mcp` offer, each with its id, summary and parameter
    /// schema, as JSON: every command but the app window's own.
    Commands,
    /// Check what this install can reach: the games found, the preview host started on one,
    /// and the system keychain.
    Doctor {
        /// The checks to run; every one when none is named.
        #[arg(long = "check", value_enum)]
        checks: Vec<doctor::Check>,
        /// The game folder the preview host plays; the first install found otherwise.
        #[arg(long)]
        game: Option<PathBuf>,
        /// Fail the games check when no install is found.
        #[arg(long)]
        require_game: bool,
    },
    /// Serve the agent's tools over MCP on stdin and stdout, for Claude Code and other agents.
    Mcp {
        /// The project.
        #[command(flatten)]
        project: ProjectArgs,
        /// A directory the tools may read under, besides the project; repeatable.
        #[arg(long)]
        read: Vec<PathBuf>,
        /// A directory the tools may write under, besides the project; repeatable.
        #[arg(long)]
        write: Vec<PathBuf>,
        /// The project is read only: no tool that builds, edits or plays may run.
        #[arg(long)]
        read_only: bool,
        /// The game folder the preview and scenarios play over; the first install otherwise.
        #[arg(long)]
        game: Option<PathBuf>,
        /// Run the tools in the running app's session, at its socket unless one is named.
        #[arg(long, num_args = 0..=1, value_name = "SOCKET", conflicts_with = "game")]
        connect: Option<Option<PathBuf>>,
    },
}

/// The project a subcommand opens.
#[derive(Debug, clap::Args)]
struct ProjectArgs {
    /// The project directory: the one holding quakec.toml, or progs.src and csprogs.src.
    #[arg(default_value = ".")]
    project: PathBuf,
    /// The dialect a project with no quakec.toml is read in; vanilla otherwise.
    #[arg(long, value_enum)]
    dialect: Option<DialectArg>,
    /// The compiler's options after `--`, as id's qcc or FTEQCC take them, added to the
    /// project file's (PRJ-2.18).
    #[arg(last = true, value_name = "OPTIONS")]
    options: Vec<String>,
}

/// The templates `new` names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum TemplateArg {
    /// id's QuakeC 1.01, for the original game.
    Id1,
    /// The rerelease's QuakeC, for Quake's 2021 rerelease.
    Rerelease,
    /// A mod built on Scourge of Armagon, from the rerelease's QuakeC of it.
    Hipnotic,
    /// A mod built on Dissolution of Eternity, from the rerelease's QuakeC of it.
    Rogue,
    /// A mod built on Dimension of the Machine, from the rerelease's QuakeC of it.
    Mg1,
    /// A mod built on Dawn of the Machine, from the rerelease's QuakeC of it.
    Mg3,
    /// A mod built on Capture the Flag, from the rerelease's QuakeC of it.
    Ctf,
    /// An empty QuakeWorld project.
    Quakeworld,
    /// An empty Hexen II project.
    Hexen2,
}

/// The dialects `--dialect` names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum DialectArg {
    /// id's QuakeC.
    Vanilla,
    /// FTEQCC's QuakeC.
    Fteqcc,
}

impl DialectArg {
    /// The project dialect it names.
    const fn dialect(self) -> Dialect {
        match self {
            Self::Vanilla => Dialect::Vanilla,
            Self::Fteqcc => Dialect::Fteqcc,
        }
    }
}

/// What the command line asks for.
#[derive(Clone, Debug, PartialEq)]
enum Request {
    /// Build the project.
    Build(Open),
    /// Check the project.
    Check(Open),
    /// Run the project's tests with these `project.test` parameters.
    Test { project: Open, params: Value },
    /// Run one command, after opening a project when one is named.
    Run {
        command: String,
        params: Value,
        project: Option<Open>,
        game: Option<PathBuf>,
    },
    /// List every command.
    Commands,
    /// Make a project from a template, its files from `from` when given.
    New {
        template: Template,
        path: PathBuf,
        from: Option<PathBuf>,
    },
    /// Serve the agent's tools over MCP.
    Mcp(McpRequest),
    /// Check what this install can reach.
    Doctor(doctor::Doctor),
}

/// What `mcp` serves.
#[derive(Clone, Debug, PartialEq, Eq)]
struct McpRequest {
    project: Open,
    read: Vec<PathBuf>,
    write: Vec<PathBuf>,
    project_use: ProjectUse,
    session: McpSession,
}

/// Where `mcp`'s tools run.
#[derive(Clone, Debug, PartialEq, Eq)]
enum McpSession {
    /// A session of the server's own, its game played over `game` or the first install.
    Own {
        /// The game folder.
        game: Option<PathBuf>,
    },
    /// The running app's session (AGT-7), on `socket` or the app's own.
    App {
        /// The socket, when not the app's own.
        socket: Option<PathBuf>,
    },
}

/// A project to open, and the dialect to read it in when its project file does not say.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Open {
    path: PathBuf,
    dialect: Option<Dialect>,
    options: Vec<String>,
}

/// What the command line reads from where it runs, beyond its arguments.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Launch {
    /// The game folder `QS_GAME_DIR` names.
    pub game_dir_var: Option<PathBuf>,
    /// The game folder the user chose in the app, their settings' `game.folder` (P3-44).
    pub saved_game: Option<PathBuf>,
    /// The Hexen II folder the user chose in the app, their settings' `game.hexen2_folder`
    /// (PRJ-3.14).
    pub saved_hexen2_game: Option<PathBuf>,
}

impl Launch {
    /// The user's: the game folder their settings file names, none when there is no file or
    /// it cannot be read.
    #[must_use]
    pub fn of_user() -> Self {
        let saved = qs_paths::current()
            .ok()
            .map(|dirs| qs_settings::user_settings_path(dirs.config()))
            .and_then(|file| qs_settings::SettingsFile::load(&file).ok())
            .map_or_default(|settings| settings.game);
        Self {
            game_dir_var: std::env::var_os(GAME_DIR_VAR).map(PathBuf::from),
            saved_game: saved.folder,
            saved_hexen2_game: saved.hexen2_folder,
        }
    }

    /// The game folders to play, Quake's and Hexen II's (PRJ-3.14): the one `named` by
    /// `--game`, else `QS_GAME_DIR`, either standing for both titles; else those chosen in the
    /// app. `None` leaves the first install of the title found in the stores' usual places.
    fn game(&self, named: Option<PathBuf>) -> Installs {
        match named.or_else(|| self.game_dir_var.clone()) {
            Some(given) => Installs {
                quake: Some(given),
                hexen2: None,
            },
            None => Installs {
                quake: self.saved_game.clone(),
                hexen2: self.saved_hexen2_game.clone(),
            },
        }
    }

    /// The preview of a command line's own session, over `installs`: the host runs with no
    /// window and no sound, as the server does, so an agent that plays a map to look at a frame
    /// of it opens nothing on the person's screen. A game to watch is the app's, with
    /// `--connect`.
    fn own_preview(installs: Installs) -> PreviewConfig {
        let mut config = PreviewConfig::from_env(std::env::current_exe().unwrap_or_default())
            .with_installs(installs);
        config
            .extra
            .push(qs_engine::LaunchSpec::HEADLESS.to_owned());
        config
    }

    /// Runs the command line `args`, reading files through `loader`, writing what it prints to
    /// `out` and its errors to `err`.
    pub fn run<L: Loader + Send + 'static>(
        &self,
        args: &[OsString],
        loader: L,
        out: &mut impl Write,
        err: &mut impl Write,
    ) -> Exit {
        self.run_on(args, loader, McpInput::Stdio, out, err)
    }

    /// [`Launch::run`], `mcp` reading the client's messages from `input` in place of stdin and writing its
    /// answers to `out` once `input` ends.
    pub fn run_with_input<L: Loader + Send + 'static>(
        &self,
        args: &[OsString],
        loader: L,
        mut input: impl Read,
        out: &mut impl Write,
        err: &mut impl Write,
    ) -> Exit {
        let mut bytes = Vec::new();
        if let Err(error) = input.read_to_end(&mut bytes) {
            writeln!(err, "quakec-ide: {error}").unwrap_or(());
            return Exit::Failure;
        }
        self.run_on(args, loader, McpInput::Bytes(bytes), out, err)
    }

    /// [`Launch::run`], with `mcp` reading from `input`.
    fn run_on<L: Loader + Send + 'static>(
        &self,
        args: &[OsString],
        loader: L,
        input: McpInput,
        out: &mut impl Write,
        err: &mut impl Write,
    ) -> Exit {
        let request = match parse(args) {
            Ok(request) => request,
            Err(Refused::Shown(text)) => {
                // Nothing more can be told when the output itself fails.
                write!(out, "{text}").unwrap_or(());
                return Exit::Success;
            }
            Err(Refused::Wrong(text)) => {
                write!(err, "{text}").unwrap_or(());
                return Exit::Failure;
            }
        };
        let opened = match &request {
            Request::Build(open) | Request::Check(open) | Request::Test { project: open, .. } => {
                Some(open)
            }
            Request::Run { project, .. } => project.as_ref(),
            Request::Commands | Request::New { .. } | Request::Doctor(_) => None,
            Request::Mcp(mcp) => Some(&mcp.project),
        };
        let config = Config {
            dialect: opened.and_then(|open| open.dialect),
            options: opened.map_or_default(|open| open.options.clone()),
            ..Config::default()
        };
        if let Request::Doctor(doctor) = &request {
            let doctor = doctor::Doctor {
                chosen: self.game(doctor.chosen.quake.clone()),
                ..doctor.clone()
            };
            return match doctor.run(out) {
                Ok(true) => Exit::Success,
                Ok(false) => Exit::Problems,
                Err(error) => {
                    writeln!(err, "quakec-ide: {error}").unwrap_or(());
                    Exit::Failure
                }
            };
        }
        if let Request::Mcp(mcp) = &request {
            return match mcp.serve(self, loader, config, input, out, err) {
                Ok(()) => Exit::Success,
                Err(error) => {
                    writeln!(err, "quakec-ide: {error}").unwrap_or(());
                    Exit::Failure
                }
            };
        }
        let fetch: Arc<dyn Fetch> = match &request {
            Request::New {
                template,
                from: Some(folder),
                ..
            } => Arc::new(Folder::of(*template, folder.clone())),
            _ => Arc::new(GitHub::new()),
        };
        let registry = match registry(fetch) {
            Ok(registry) => registry,
            Err(error) => {
                // Nothing more can be told when the error output itself fails.
                writeln!(err, "quakec-ide: {error}").unwrap_or(());
                return Exit::Failure;
            }
        };
        let game = match &request {
            Request::Run { game, .. } => game.clone(),
            Request::Build(_)
            | Request::Check(_)
            | Request::Test { .. }
            | Request::New { .. }
            | Request::Commands
            | Request::Mcp(_)
            | Request::Doctor(_) => None,
        };
        let mut session = Session::new(
            Headless {
                workbench: Workbench::new(loader, config),
                preview: Preview::new(Self::own_preview(self.game(game))),
            },
            registry,
        );
        match request.execute(&mut session, out) {
            Ok(exit) => exit,
            Err(error) => {
                // Nothing more can be told when the error output itself fails.
                writeln!(err, "quakec-ide: {error}").unwrap_or(());
                Exit::Failure
            }
        }
    }
}

/// The variable that names the game folder in place of `--game`, as the preview reads it.
const GAME_DIR_VAR: &str = "QS_GAME_DIR";

/// Why a request did not finish.
#[derive(Debug)]
enum Stopped {
    /// A command failed.
    Command(CommandError),
    /// What a command returned is not what it promises.
    Output(serde_json::Error),
    /// Writing the output failed.
    Write(std::io::Error),
    /// The directory holds no QuakeC project.
    NoProject(PathBuf),
    /// A path that is not Unicode, which no command's JSON parameters can name.
    NotUnicode(PathBuf),
    /// The commands could not be registered.
    Register(String),
    /// The MCP server stopped.
    Mcp(qs_mcp::McpError),
    /// The app's directories, where its socket is, are not known.
    NoAppDirs(qs_paths::PathsError),
    /// A command of the app's window, which the command line does not offer.
    WindowCommand(String),
}

impl core::fmt::Display for Stopped {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Command(error) => error.fmt(f),
            Self::Output(error) => {
                write!(f, "a command returned what it does not promise: {error}")
            }
            Self::Write(error) => write!(f, "cannot write the output: {error}"),
            Self::Register(error) => write!(f, "the commands could not be registered: {error}"),
            Self::Mcp(error) => error.fmt(f),
            Self::NoAppDirs(error) => write!(f, "the app's socket is not known: {error}"),
            Self::WindowCommand(id) => write!(
                f,
                "{id} is a command of the app's window, which the command line does not run: run \
                 it in QuakeC Studio, or have an agent call it over `quakec-ide mcp --connect`"
            ),
            Self::NotUnicode(path) => write!(
                f,
                "{}: the path is not Unicode, and the IDE's commands take paths as text",
                path.display()
            ),
            Self::NoProject(path) => write!(
                f,
                "{}: no QuakeC project here: no quakec.toml, progs.src or csprogs.src",
                path.display()
            ),
        }
    }
}

/// The project directory `path` names, made absolute against the working directory, so `.` is
/// the directory the command runs in, with its name (PRJ-1.7); the project's own reading
/// takes `..` away.
fn project_dir(path: &Path) -> std::io::Result<PathBuf> {
    std::path::absolute(path)
}

impl Request {
    /// Runs this request in `session`, printing to `out`.
    fn execute<L: Loader + 'static>(
        &self,
        session: &mut Session<Headless<L>>,
        out: &mut impl Write,
    ) -> Result<Exit, Stopped> {
        let mut call =
            |id: &str, params: Value| session.execute(id, params).map_err(Stopped::Command);
        // A directory with no project opens, as the window opens one, but there is nothing to
        // build or check in it.
        let mut open = |open: &Open| {
            // A command's parameters are JSON, whose strings are Unicode: a path that is not is
            // refused here, before the registry is asked.
            // PRJ-1.7: a relative path, `.` above all, is the directory it names, whose name the
            // project takes.
            let absolute = project_dir(&open.path).map_err(Stopped::Write)?;
            let path = absolute
                .to_str()
                .ok_or_else(|| Stopped::NotUnicode(open.path.clone()))?;
            let opened = call(OPEN_PROJECT, json!({ "path": path }))?;
            if opened.get("files").and_then(Value::as_u64) != Some(0) {
                return Ok(());
            }
            // A project whose every module's source is missing reads no file, but its problems
            // say why (PRJ-2.12); only a directory with none has no project.
            let problems = call(CHECK_PROJECT, json!({}))?;
            let has_error = problems
                .as_array()
                .is_some_and(|found| found.iter().any(|p| p["gravity"] == "error"));
            if has_error {
                Ok(())
            } else {
                Err(Stopped::NoProject(open.path.clone()))
            }
        };
        match self {
            Request::Build(project) => {
                open(project)?;
                let built: Vec<ModuleBuilt> = serde_json::from_value(
                    session
                        .execute(BUILD_PROJECT, json!({}))
                        .map_err(Stopped::Command)?,
                )
                .map_err(Stopped::Output)?;
                let mut exit = Exit::Success;
                for module in &built {
                    write!(out, "{}", module.printed).map_err(Stopped::Write)?;
                    print_problems(out, &module.problems)?;
                    let errors = module.problems.iter().any(|p| p.gravity == Gravity::Error);
                    if errors {
                        exit = Exit::Problems;
                    }
                    // PRJ-2.18: a module that wrote nothing and has no error printed the help
                    // it was asked for, a success as FTEQCC's `-help` is; one whose program was
                    // written fails when `-copy` or `-pak` did.
                    match (module.built, errors) {
                        (true, _) => {
                            writeln!(out, "built {} to {}", module.name, module.output.display())
                        }
                        (false, true) => {
                            writeln!(out, "{} has errors; nothing was written", module.name)
                        }
                        (false, false) => writeln!(out, "nothing was written for {}", module.name),
                    }
                    .map_err(Stopped::Write)?;
                }
                Ok(exit)
            }
            Request::Check(project) => {
                open(project)?;
                let problems: Vec<Reported> = serde_json::from_value(
                    session
                        .execute(CHECK_PROJECT, json!({}))
                        .map_err(Stopped::Command)?,
                )
                .map_err(Stopped::Output)?;
                print_problems(out, &problems)?;
                let errors = problems
                    .iter()
                    .filter(|p| p.gravity == Gravity::Error)
                    .count();
                let warnings = problems.len().saturating_sub(errors);
                writeln!(out, "{errors} errors, {warnings} warnings").map_err(Stopped::Write)?;
                Ok(if errors == 0 {
                    Exit::Success
                } else {
                    Exit::Problems
                })
            }
            Request::Test { project, params } => {
                open(project)?;
                let run: TestRun = serde_json::from_value(
                    session
                        .execute(RUN_TESTS, params.clone())
                        .map_err(Stopped::Command)?,
                )
                .map_err(Stopped::Output)?;
                print_tests(out, &run)?;
                Ok(if run.passed {
                    Exit::Success
                } else {
                    Exit::Problems
                })
            }
            Request::Run {
                command,
                params,
                project,
                ..
            } => {
                let mut params = params.clone();
                if let Some(project) = project {
                    open(project)?;
                    // A relative path is the project's, as `mcp` takes one, wherever the
                    // command is run from.
                    let root = project_dir(&project.path).map_err(Stopped::Write)?;
                    absolute_paths(&mut params, &root);
                }
                let output = session
                    .execute(command, params)
                    .map_err(|error| match error {
                        CommandError::Unknown { id } if is_window_command(id.as_str()) => {
                            Stopped::WindowCommand(id.as_str().to_owned())
                        }
                        other => Stopped::Command(other),
                    })?;
                print_json(out, &output)?;
                Ok(Exit::Success)
            }
            Request::New { template, path, .. } => {
                let path = std::path::absolute(path).map_err(Stopped::Write)?;
                let created: Created = serde_json::from_value(
                    session
                        .execute(NEW_PROJECT, json!({ "template": template, "path": path }))
                        .map_err(Stopped::Command)?,
                )
                .map_err(Stopped::Output)?;
                writeln!(
                    out,
                    "made {} with {} files in {}",
                    created.name,
                    created.files.len(),
                    created.path.display()
                )
                .map_err(Stopped::Write)?;
                Ok(Exit::Success)
            }
            // `mcp` and `doctor` are served before a session of the command line's own is made.
            Request::Mcp(_) | Request::Doctor(_) => Ok(Exit::Success),
            Request::Commands => {
                let output = session
                    .execute("commands.list", json!({}))
                    .map_err(Stopped::Command)?;
                print_json(out, &output)?;
                Ok(Exit::Success)
            }
        }
    }
}

/// Writes each test of `run` to `out` as `<verdict> <name>`, the message of one that failed or
/// was skipped indented below it, then the counts (QCT-4.3).
fn print_tests(out: &mut impl Write, run: &TestRun) -> Result<(), Stopped> {
    for test in &run.tests {
        let verdict = match test.verdict {
            Verdict::Passed => "passed ",
            Verdict::Failed => "FAILED ",
            Verdict::Skipped => "skipped",
        };
        writeln!(out, "{verdict} {}", test.name).map_err(Stopped::Write)?;
        for line in test.message.iter().flat_map(|message| message.lines()) {
            writeln!(out, "        {line}").map_err(Stopped::Write)?;
        }
    }
    writeln!(
        out,
        "{} passed, {} failed, {} skipped",
        run.passed_count, run.failed_count, run.skipped_count
    )
    .map_err(Stopped::Write)
}

/// What the command line's commands and `mcp`'s own session work on: the workbench and a
/// preview with no window, as the app has them.
struct Headless<L> {
    workbench: Workbench<L>,
    preview: Preview,
}

impl<L: Loader> qs_commands::Preconditions for Headless<L> {
    fn is_met(&self, precondition: qs_commands::Precondition) -> bool {
        self.workbench.is_met(precondition) || self.preview.is_met(precondition)
    }
}

impl<L: Loader> qs_map_edit::HasMap for Headless<L> {
    type Project = Workbench<L>;
    type Live = Preview;

    fn map_store(&mut self) -> &mut qs_map_edit::MapStore {
        self.workbench.maps_mut()
    }

    fn map_project(&mut self) -> &mut Workbench<L> {
        &mut self.workbench
    }

    fn live_map(&mut self) -> Option<&mut Preview> {
        Some(&mut self.preview)
    }
}

impl<L: Loader> HasWorkbench for Headless<L> {
    type Loader = L;

    fn workbench(&mut self) -> &mut Workbench<L> {
        &mut self.workbench
    }
}

impl<L: Loader> HasPreview for Headless<L> {
    fn workbench_and_preview(&mut self) -> (&mut Workbench<L>, &mut Preview) {
        (&mut self.workbench, &mut self.preview)
    }
}

/// Where `mcp` reads the client's messages from.
enum McpInput {
    /// stdin, answering on stdout, until stdin ends.
    Stdio,
    /// These bytes, answering into `run`'s output once every call is answered: for tests.
    Bytes(Vec<u8>),
}

impl McpRequest {
    /// Serves the agent's tools on `input` until it ends: in a session of the server's own with
    /// `mcp`'s project open, or with `--connect` in the running app's.
    fn serve<L: Loader + Send + 'static>(
        &self,
        launch: &Launch,
        loader: L,
        config: Config,
        input: McpInput,
        out: &mut impl Write,
        err: &mut impl Write,
    ) -> Result<(), Stopped> {
        let mcp = self;
        let project = std::path::absolute(&mcp.project.path)
            .map_err(|_| Stopped::NoProject(mcp.project.path.clone()))?;
        let path = project
            .to_str()
            .ok_or_else(|| Stopped::NotUnicode(project.clone()))?
            .to_owned();
        let mut read = vec![project.clone()];
        read.extend(mcp.read.iter().cloned());
        let mut write = mcp.write.clone();
        if mcp.project_use == ProjectUse::Written {
            write.push(project.clone());
        }
        let settings = ServerSettings {
            project: project.clone(),
            read,
            write,
            project_use: mcp.project_use,
            name: "quakec-ide".to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
        };
        let server = match &mcp.session {
            McpSession::Own { game } => {
                let make = own_session(loader, config, launch.game(game.clone()), project, path);
                Server::start(make, settings)
            }
            McpSession::App { socket } => {
                let socket = match socket {
                    Some(socket) => socket.clone(),
                    None => qs_paths::current()
                        .map_err(Stopped::NoAppDirs)?
                        .app_socket()
                        .to_path_buf(),
                };
                let make = move || {
                    Connected::connect(&socket).map_err(|error| {
                        format!(
                            "no QuakeC Studio answers on {}; open the app first: {error}",
                            socket.display()
                        )
                    })
                };
                Server::start(make, settings)
            }
        }
        .map_err(Stopped::Mcp)?;
        let kept = match input {
            McpInput::Stdio => server.serve_stdio().map_err(Stopped::Mcp)?,
            McpInput::Bytes(bytes) => {
                let served = server.serve_bytes(bytes).map_err(Stopped::Mcp)?;
                out.write_all(&served.output).map_err(Stopped::Write)?;
                served.kept
            }
        };
        // L-238: the map's edits the client left unsaved are kept, and the modder told where.
        if let Some(backup) = kept {
            writeln!(
                err,
                "quakec-ide: the map's unsaved edits are kept in {}; map.restore_backup puts \
                 them back",
                backup.display()
            )
            .map_err(Stopped::Write)?;
        }
        Ok(())
    }
}

/// What makes `mcp`'s own session: the workbench and the preview over `games`, the project at
/// `path` open.
fn own_session<L: Loader + Send + 'static>(
    loader: L,
    config: Config,
    games: Installs,
    project: PathBuf,
    path: String,
) -> impl FnOnce() -> Result<Session<Headless<L>>, String> + Send + 'static {
    let preview_config = Launch::own_preview(games);
    let no_project = Stopped::NoProject(project).to_string();
    move || {
        let registry = registry(Arc::new(GitHub::new()))
            .map_err(|error| Stopped::Register(error.to_string()).to_string())?;
        let mut session = Session::new(
            Headless {
                workbench: Workbench::new(loader, config),
                preview: Preview::new(preview_config),
            },
            registry,
        );
        let opened = session
            .execute(OPEN_PROJECT, json!({ "path": path }))
            .map_err(|error| Stopped::Command(error).to_string())?;
        if opened.get("files").and_then(Value::as_u64) == Some(0) {
            return Err(no_project);
        }
        Ok(session)
    }
}

/// The commands the command line and `mcp`'s own session offer: the workbench's, the
/// preview's and the templates', every command but the window's own (`docs/commands.md`).
fn registry<L: Loader + 'static>(
    fetch: Arc<dyn Fetch>,
) -> Result<Registry<Headless<L>>, qs_commands::RegisterError> {
    let mut registry = Registry::new();
    qs_workbench::register(&mut registry)?;
    register_preview(&mut registry)?;
    qs_templates::register(&mut registry, fetch)?;
    Ok(registry)
}

/// Whether `id` is a command of the app's window: one the layout's key tables name, which every
/// command of the app is, that the command line's registry does not hold.
fn is_window_command(id: &str) -> bool {
    qs_layout::UNKEYED.iter().any(|(command, _)| *command == id)
        || qs_layout::DEFAULT_KEYS.iter().any(|key| key.command == id)
}

/// Writes `value` to `out` as indented JSON and a line break.
fn print_json(out: &mut impl Write, value: &Value) -> Result<(), Stopped> {
    let text = serde_json::to_string_pretty(value).map_err(Stopped::Output)?;
    writeln!(out, "{text}").map_err(Stopped::Write)
}

/// Writes each of `problems` to `out` as `<path>:<line>:<column>: <gravity> <code>: <message>`,
/// as compilers print them.
fn print_problems(out: &mut impl Write, problems: &[Reported]) -> Result<(), Stopped> {
    for problem in problems {
        let gravity = match problem.gravity {
            Gravity::Error => "error",
            Gravity::Warning => "warning",
        };
        // FTEF-21.44: `msvcstyle` writes the place as MSVC's IDE reads it.
        let place = problem
            .place
            .as_ref()
            .map_or_else(String::new, |place| match problem.form {
                PlaceForm::Gnu => format!(
                    "{}:{}:{}: ",
                    place.path.display(),
                    place.location.line(),
                    place.location.column()
                ),
                PlaceForm::Msvc => {
                    format!("{}({}) : ", place.path.display(), place.location.line())
                }
            });
        writeln!(
            out,
            "{place}{gravity} {}: {}",
            problem.code, problem.message
        )
        .map_err(Stopped::Write)?;
    }
    Ok(())
}

/// Why the command line ran no request.
#[derive(Debug, PartialEq, Eq)]
enum Refused {
    /// It asked for the help or the version, this text.
    Shown(String),
    /// It is wrong, as this text says, with the usage.
    Wrong(String),
}

/// The request `args`, the arguments after the program's name, make.
fn parse(args: &[OsString]) -> Result<Request, Refused> {
    let program = std::iter::once(OsString::from("quakec-ide"));
    let parsed = Args::try_parse_from(program.chain(args.iter().cloned())).map_err(|error| {
        let text = error.render().to_string();
        match error.kind() {
            ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => Refused::Shown(text),
            _ => Refused::Wrong(text),
        }
    })?;
    let open = |args: ProjectArgs| Open {
        path: args.project,
        dialect: args.dialect.map(DialectArg::dialect),
        options: args.options,
    };
    Ok(match parsed.verb {
        Verb::Build(args) => Request::Build(open(args)),
        Verb::Check(args) => Request::Check(open(args)),
        Verb::Test {
            project,
            filter,
            game,
            module,
        } => Request::Test {
            project: open(project),
            params: json!({ "filter": filter, "game": game, "module": module }),
        },
        Verb::Run {
            command,
            params,
            project,
            dialect,
            game,
        } => {
            let params = match params {
                Some(text) => serde_json::from_str(&text).map_err(|e| {
                    Refused::Wrong(format!(
                        "error: the parameters are not JSON: {e}\n\nFor more information, try \
                         'quakec-ide run --help'.\n"
                    ))
                })?,
                None => json!({}),
            };
            Request::Run {
                command,
                params,
                project: project.map(|path| Open {
                    path,
                    dialect: dialect.map(DialectArg::dialect),
                    options: Vec::new(),
                }),
                game,
            }
        }
        Verb::Commands => Request::Commands,
        Verb::Doctor {
            checks,
            game,
            require_game,
        } => Request::Doctor(doctor::Doctor {
            checks: if checks.is_empty() {
                doctor::Check::ALL.to_vec()
            } else {
                checks
            },
            chosen: Installs {
                quake: game,
                hexen2: None,
            },
            require_game,
        }),
        Verb::New {
            template,
            path,
            from,
        } => Request::New {
            template: match template {
                TemplateArg::Id1 => Template::Id1,
                TemplateArg::Rerelease => Template::Rerelease,
                TemplateArg::Hipnotic => Template::Hipnotic,
                TemplateArg::Rogue => Template::Rogue,
                TemplateArg::Mg1 => Template::Mg1,
                TemplateArg::Mg3 => Template::Mg3,
                TemplateArg::Ctf => Template::Ctf,
                TemplateArg::Quakeworld => Template::QuakeWorld,
                TemplateArg::Hexen2 => Template::Hexen2,
            },
            path,
            from,
        },
        Verb::Mcp {
            project,
            read,
            write,
            read_only,
            game,
            connect,
        } => Request::Mcp(McpRequest {
            project: open(project),
            read,
            write,
            project_use: if read_only {
                ProjectUse::Read
            } else {
                ProjectUse::Written
            },
            session: match connect {
                Some(socket) => McpSession::App { socket },
                None => McpSession::Own { game },
            },
        }),
    })
}

#[cfg(test)]
mod tests;

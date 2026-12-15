// SPDX-License-Identifier: GPL-3.0-or-later

//! The play test's script plays a real level by discovery, as an agent does over MCP (L-203):
//!
//! ```text
//! cargo run --release -p qs-play-test --example agent_play -- <game root> <codebase>
//!     [--map <name>] [--game quake|quakeworld|hexen2] [--dialect <dialect>] [--src <progs.src>]
//!     [--base <add-on>] [--deathmatch <bots>] [--project <folder>]
//! ```
//!
//! `cargo xtask agent-play` builds and runs it. The codebase is copied into the project folder
//! (the codebase is only read), given a `quakec.toml` of its own, opened in the workbench
//! and played on the game root's data, headless in this process. The script explores what the
//! player sees until a level loads after it with the player alive; it prints how the level ended
//! and fails when the player died, nothing was left to explore or the moves ran out.

#![expect(
    clippy::print_stdout,
    reason = "a command-line example: its output is the report"
)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser;
use qs_play_test::{Explorer, Finished, Play, Rules};
use qs_workbench::{CONSOLE, PLAY, PreviewConfig};
use serde_json::json;

/// The project file a copied codebase is given when it has none.
const PROJECT_FILE: &str = "quakec.toml";
/// The most commands the script sends before it gives up: far more than a first level takes.
const MOST_MOVES: usize = 4000;
/// The frag limit a deathmatch is played to.
const FRAG_LIMIT: u32 = 10;

/// The game a level is played in.
#[derive(clap::ValueEnum, Clone, Copy, Debug)]
enum Game {
    Quake,
    #[value(name = "quakeworld")]
    QuakeWorld,
    #[value(name = "hexen2")]
    Hexen2,
}

impl Game {
    /// The game as a project file names it.
    const fn name(self) -> &'static str {
        match self {
            Self::Quake => "quake",
            Self::QuakeWorld => "quakeworld",
            Self::Hexen2 => "hexen2",
        }
    }

    /// The console commands that start a deathmatch on `map` with `bots` bots, to
    /// [`FRAG_LIMIT`]: QuakeWorld's server has the slots for them (`maxclients`); Quake's and
    /// Hexen II's need `-listen` given to the engine, which the example does not give.
    fn deathmatch(self, map: &str, bots: u8) -> Result<Vec<String>, String> {
        match self {
            Self::QuakeWorld => Ok([
                "deathmatch 1".to_owned(),
                format!("fraglimit {FRAG_LIMIT}"),
                format!("map {map}"),
            ]
            .into_iter()
            .chain((0..bots).map(|_| "addbot".to_owned()))
            .collect()),
            Self::Quake | Self::Hexen2 => {
                Err("a deathmatch is played here in QuakeWorld alone".to_owned())
            }
        }
    }

    /// The console commands that make the level one player's: QuakeWorld's server plays
    /// deathmatch unless told otherwise (`deathmatch` is 1 in `sv_main.c`), where a monster is
    /// no foe (AGPLAY-5.5), so it is set to 0 and the level loaded again.
    fn single_player(self, map: &str) -> Vec<String> {
        match self {
            Self::QuakeWorld => vec!["deathmatch 0".to_owned(), format!("map {map}")],
            Self::Quake | Self::Hexen2 => Vec::new(),
        }
    }

    /// The module's options: Hexen II's progs are built for its formats (FTE-24.4).
    const fn options(self) -> &'static str {
        match self {
            Self::Hexen2 => "options = [\"-Thexen2\"]\n",
            Self::Quake | Self::QuakeWorld => "",
        }
    }
}

/// The dialect a codebase is written in, as `quakec.toml` names it (PRJ-2.17).
#[derive(clap::ValueEnum, Clone, Copy, Debug)]
enum Dialect {
    Vanilla,
    Fteqcc,
    Gmqcc,
    Preqcc,
}

impl From<Dialect> for qc_project::Dialect {
    fn from(dialect: Dialect) -> Self {
        match dialect {
            Dialect::Vanilla => Self::Vanilla,
            Dialect::Fteqcc => Self::Fteqcc,
            Dialect::Gmqcc => Self::Gmqcc,
            Dialect::Preqcc => Self::Preqcc,
        }
    }
}

/// The command line.
#[derive(Parser, Debug)]
struct Args {
    /// The game's folder, holding `id1` (or `data1` for Hexen II) and the level.
    game_root: PathBuf,
    /// The QuakeC the level is played on, the folder holding its `progs.src`.
    codebase: PathBuf,
    /// The level played.
    #[arg(long, default_value = "lq_e0m1")]
    map: String,
    /// The game it is played in.
    #[arg(long, value_enum, default_value = "quake")]
    game: Game,
    /// The codebase's dialect (PRJ-2.17): LibreQuake's QuakeC is FTEQCC's, as is Hexen II's.
    #[arg(long, value_enum, default_value = "fteqcc")]
    dialect: Dialect,
    /// The codebase's `progs.src`, relative to it.
    #[arg(long, default_value = "progs.src")]
    src: String,
    /// The add-on of the install the mod is played over, its folder's name (PRJ-2.14):
    /// `hipnotic`, `rogue` or a mod's own folder.
    #[arg(long)]
    base: Option<String>,
    /// Plays a deathmatch with this many bots to the frag limit, rather than the level to its
    /// exit.
    #[arg(long)]
    deathmatch: Option<u8>,
    /// The folder the codebase is copied into and played from; emptied first.
    #[arg(long, default_value = "target/agent-play")]
    project: PathBuf,
}

/// Copies the folder `from` to `to`, every file and subfolder.
fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    for entry in fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let Some(name) = path.file_name() else {
            continue;
        };
        if path.is_dir() {
            copy_tree(&path, &to.join(name))?;
        } else {
            fs::copy(&path, to.join(name)).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    Ok(())
}

/// Copies the codebase into the project folder, with a project file of the options' game,
/// dialect, source and add-on in place of any it has, and plays the level.
fn played(args: &Args) -> Result<Finished, String> {
    let project = &args.project;
    if project.exists() {
        fs::remove_dir_all(project).map_err(|e| format!("{}: {e}", project.display()))?;
    }
    copy_tree(&args.codebase, project)?;
    // The codebase's own project file, when it has one, may name other modules and games.
    let file = project.join(PROJECT_FILE);
    let base = args
        .base
        .as_ref()
        .map_or_else(String::new, |base| format!("base = \"{base}\"\n"));
    let text = format!(
        "[project]\nname = \"agent-play\"\ngame = \"{}\"\ndialect = \"{}\"\n{base}\n\
         [[module]]\nkind = \"ssqc\"\nsrc = \"{}\"\n{}",
        args.game.name(),
        qc_project::Dialect::from(args.dialect).as_str(),
        args.src,
        args.game.options()
    );
    fs::write(&file, text).map_err(|e| format!("{}: {e}", file.display()))?;
    let (game, hexen2_game) = match args.game {
        Game::Hexen2 => (None, Some(args.game_root.clone())),
        Game::Quake | Game::QuakeWorld => (Some(args.game_root.clone()), None),
    };
    let config = PreviewConfig {
        host: None,
        app: std::env::current_exe().map_err(|e| e.to_string())?,
        game,
        hexen2_game,
        extra: vec!["--nosound".to_owned()],
    };
    let mut play = Play::open(project, config).map_err(|e| e.to_string())?;
    play.call(PLAY, json!({ "map": args.map }))
        .map_err(|e| e.to_string())?;
    let (commands, rules) = match args.deathmatch {
        Some(bots) => (args.game.deathmatch(&args.map, bots)?, Rules::Deathmatch),
        None => (args.game.single_player(&args.map), Rules::Single),
    };
    for command in commands {
        play.call(CONSOLE, json!({ "command": command }))
            .map_err(|e| e.to_string())?;
    }
    Explorer::new(MOST_MOVES, rules)
        .play(&mut play)
        .map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    let args = Args::parse();
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .with_writer(std::io::stderr)
        .init();
    match played(&args) {
        Ok(Finished { moves, restores }) => {
            println!(
                "ok    {}: finished with the player alive in {moves} moves, the game put back to \
                 its save {restores} times, after a death or where no route led on",
                args.map
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("FAIL  {}: {error}", args.map);
            ExitCode::FAILURE
        }
    }
}

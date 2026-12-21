// SPDX-License-Identifier: GPL-3.0-or-later

//! `cargo xtask smoke`: the smoke test run before a release tag (L-254, QA-18). It plays the
//! user's journeys end to end, each the way a person or an agent does it, and checks what each
//! one ends with, not only that its calls answered:
//!
//! - `generated`: generated levels made, compiled, checked and played to their exits
//!   ([`journeys::generated`]).
//!
//! Each case is a row of `target/smoke/<run>/report.md` and `report.json`. The run is compared
//! with the last one, kept in the app's cache folder, and prints what got worse.

mod journeys;
mod mcp;
mod player;
mod report;
mod surface;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::corpus::asset_cache;
use crate::release_host;
use journeys::generated::{self, Size};
use mcp::{Launch, Mcp};
use report::{Report, Row, Verdict};

/// The seeds every run plays, so a run is comparable with the last.
const SEEDS: [u64; 3] = [1, 2, 3];
/// The folder the scratch project is copied to: a mod's own name, not a game's folder such as
/// `id1` or `data1`, which the preview host refuses.
const MOD: &str = "smokemod";

/// A journey of the smoke test.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Journey {
    /// Generated levels, made and played to their exits.
    Generated,
}

/// A game the journeys play.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Game {
    /// Quake, with id 1.01's QuakeC.
    Quake,
    /// Hexen II, with uHexen2's HexenC.
    Hexen2,
}

impl Game {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Quake => "quake",
            Self::Hexen2 => "hexen2",
        }
    }

    /// The corpus codebase the game's project is copied from (`corpus/manifest.toml`).
    const fn codebase(self) -> &'static str {
        match self {
            Self::Quake => "id-1.01",
            Self::Hexen2 => "hexen2",
        }
    }

    fn parse(name: &str) -> Option<Self> {
        [Self::Quake, Self::Hexen2]
            .into_iter()
            .find(|game| game.name() == name)
    }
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
    exe: PathBuf,
    /// The generated levels' sizes.
    pub(crate) sizes: Vec<Size>,
    /// The generated levels' seeds, the fresh one last.
    pub(crate) seeds: Vec<u64>,
    report: Report,
}

impl Run {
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
}

/// Runs the smoke test; true when no case failed.
pub(crate) fn main(root: &Path, args: &Args) -> Result<bool, String> {
    let exe = build(root)?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs();
    let dir = root.join("target").join("smoke").join(stamp.to_string());
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut seeds = if args.seeds.is_empty() {
        SEEDS.to_vec()
    } else {
        args.seeds.clone()
    };
    // One seed drawn afresh each run, so the generator meets levels no run has played.
    seeds.push(stamp);
    let mut run = Run {
        dir,
        exe,
        sizes: if args.sizes.is_empty() {
            vec![Size::Small, Size::Medium, Size::Large]
        } else {
            args.sizes.clone()
        },
        seeds,
        report: Report::default(),
    };
    let journeys = if args.journeys.is_empty() {
        vec![Journey::Generated]
    } else {
        args.journeys.clone()
    };
    let assets = asset_cache().ok_or("no cache folder for the test assets")?;
    for game in [Game::Quake, Game::Hexen2] {
        let Some(install) = install(game, &args.games, &assets) else {
            run.add(Row {
                journey: "generated".to_owned(),
                case: game.name().to_owned(),
                surface: "mcp".to_owned(),
                verdict: Verdict::NotRun,
                detail: format!(
                    "no {} install: give --game {}=<dir>",
                    game.name(),
                    game.name()
                ),
                secs: 0.0,
                finished: None,
            });
            continue;
        };
        if journeys.contains(&Journey::Generated) {
            on_mcp(&mut run, game, &install, &assets, generated::run);
        }
    }
    finish(&run)
}

/// The install `game` plays: the one `--game` names, else LibreQuake for Quake.
fn install(game: Game, named: &[(Game, PathBuf)], assets: &Path) -> Option<PathBuf> {
    named
        .iter()
        .find(|(which, _)| *which == game)
        .map(|(_, dir)| dir.clone())
        .or_else(|| (game == Game::Quake).then(|| assets.join("librequake-lite")))
}

/// Copies the game's codebase into a scratch project, starts `quakec-ide mcp` on it and runs
/// `journey` there. A server that cannot start fails the journey's row.
fn on_mcp(
    run: &mut Run,
    game: Game,
    install: &Path,
    assets: &Path,
    journey: fn(&mut Run, Game, &mut dyn surface::Surface),
) {
    let work = run.dir.join(game.name());
    let project = match scratch_project(game, assets, &work) {
        Ok(project) => project,
        Err(why) => return fail_start(run, game, why),
    };
    let launch = Launch {
        exe: &run.exe,
        project: &project,
        game: install,
        write: &work,
        stderr: &work.join("mcp.stderr"),
    };
    let mut server = match Mcp::start(&launch) {
        Ok(server) => server,
        Err(why) => return fail_start(run, game, why.to_string()),
    };
    journey(run, game, &mut server);
    if let Err(why) = server.stop() {
        fail_start(run, game, format!("the server did not stop cleanly: {why}"));
    }
}

fn fail_start(run: &mut Run, game: Game, why: String) {
    run.add(Row {
        journey: "setup".to_owned(),
        case: game.name().to_owned(),
        surface: "mcp".to_owned(),
        verdict: Verdict::Fail,
        detail: why,
        secs: 0.0,
        finished: None,
    });
}

/// The game's corpus codebase copied to `work/smokemod`, its project file's mod renamed.
fn scratch_project(game: Game, assets: &Path, work: &Path) -> Result<PathBuf, String> {
    let source = assets.join("codebase").join(game.codebase());
    if !source.is_dir() {
        return Err(format!(
            "{}: missing; run cargo xtask corpus fetch {}",
            source.display(),
            game.codebase()
        ));
    }
    let project = work.join(MOD);
    copy_tree(&source, &project)?;
    let toml = project.join("quakec.toml");
    if let Ok(text) = fs::read_to_string(&toml) {
        let mut file: toml::Table = text
            .parse()
            .map_err(|e| format!("{}: {e}", toml.display()))?;
        if let Some(table) = file.get_mut("project").and_then(toml::Value::as_table_mut) {
            table.insert("mod".to_owned(), toml::Value::String(MOD.to_owned()));
        }
        fs::write(&toml, file.to_string()).map_err(|e| format!("{}: {e}", toml.display()))?;
    }
    Ok(project)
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
            Some(PathBuf::from("/a/librequake-lite"))
        );
        assert_eq!(install(Game::Hexen2, &[], assets), None);
        let named = [(Game::Hexen2, PathBuf::from("/g/h2"))];
        assert_eq!(
            install(Game::Hexen2, &named, assets),
            Some(PathBuf::from("/g/h2"))
        );
    }
}

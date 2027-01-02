// SPDX-License-Identifier: GPL-3.0-or-later

//! `cargo xtask scenario <file> [--game <game>] [--on <engine>] [--map <file>] [--repeat <n>] [--
//! <engine word>...]`: a scenario played in `qs-sim` on a game, as `scenario.run` plays it (SCN-2.11,
//! SCN-2.9), `n` times, failing unless every run passed and gave the same result (SCN-2.5, P3-19).

use std::fs;
use std::path::{Path, PathBuf};

use qc_progs::{Engine, Game, GameProfile};
use qs_sim::scenario::Scenario;
use qs_workbench::scenario::play_on_game;

/// `cargo xtask scenario <file> [--game <game>] [--on <engine>] [--map <file>] [--repeat <n>] [--
/// <word>...]`.
#[derive(clap::Parser, Debug)]
pub(crate) struct Args {
    /// The scenario (`docs/spec/scenario.md`).
    scenario: PathBuf,
    /// The game whose server plays it: quake, quakeworld or hexen2.
    #[arg(long, default_value = "quake", value_parser = game)]
    game: Game,
    /// The engine that plays it, such as fteqw, in place of the game's own.
    #[arg(long, value_parser = engine)]
    on: Option<Engine>,
    /// A `.map` that the scenario plays. Our compiler writes its BSP into the `maps` of the
    /// `-basedir`'s `id1` first.
    #[arg(long)]
    map: Option<PathBuf>,
    /// How many times to play it; every result must be the same.
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..))]
    repeat: u32,
    /// The engine's command line, after `--`: `-basedir <dir>` and the like.
    #[arg(last = true)]
    engine: Vec<String>,
}

/// Plays the scenario `args.repeat` times; true when every run passed and all were the same.
pub(crate) fn main(_root: &Path, args: &Args) -> Result<bool, String> {
    let text = fs::read_to_string(&args.scenario)
        .map_err(|e| format!("{}: {e}", args.scenario.display()))?;
    let scenario =
        Scenario::parse(&text).map_err(|e| format!("{}: {e}", args.scenario.display()))?;
    let mut words = args.engine.clone();
    words.extend(scenario.engine.iter().cloned());
    if let Some(map) = &args.map {
        compile(map, &words)?;
    }
    let profile = match args.on {
        Some(engine) => GameProfile::new(args.game, engine).map_err(|e| e.to_string())?,
        None => GameProfile::own(args.game),
    };
    let first = play_on_game(&words, &scenario, profile).map_err(|e| e.to_string())?;
    for check in &first.checks {
        println!(
            "{}  line {}: expect {} (found {})",
            if check.passed { "ok  " } else { "FAIL" },
            check.line,
            check.text,
            check.found
        );
    }
    if let Some(error) = &first.error {
        println!("FAIL  {error}");
    }
    let mut same = true;
    for run in 2..=args.repeat {
        if play_on_game(&words, &scenario, profile).map_err(|e| e.to_string())? != first {
            println!("FAIL  run {run} gave another result than run 1 (SCN-2.5)");
            same = false;
        }
    }
    println!(
        "{}  scenario {}: {} frames, {} assertions, {} runs {}",
        if first.passed && same { "ok  " } else { "FAIL" },
        args.scenario.display(),
        first.frames,
        first.checks.len(),
        args.repeat,
        if same { "the same" } else { "not the same" }
    );
    Ok(first.passed && same)
}

/// Compiles `map` into the `maps` of the `id1` in the `-basedir` of the engine's `words`.
fn compile(map: &Path, words: &[String]) -> Result<(), String> {
    let mut words = words.iter().skip_while(|word| *word != "-basedir");
    let base = words.nth(1).ok_or("--map needs a -basedir")?;
    let name = map.file_stem().ok_or("--map needs a file")?;
    let text = fs::read(map).map_err(|e| format!("{}: {e}", map.display()))?;
    let compiled = qs_map_bsp::Compiler::default()
        .compile(&text, None)
        .map_err(|e| format!("{}: {e:?}", map.display()))?;
    let maps = Path::new(base).join("id1/maps");
    fs::create_dir_all(&maps).map_err(|e| format!("{}: {e}", maps.display()))?;
    let bsp = maps.join(name).with_extension("bsp");
    fs::write(&bsp, compiled.bsp).map_err(|e| format!("{}: {e}", bsp.display()))
}

/// The game `--game` names.
fn game(name: &str) -> Result<Game, String> {
    Game::named(name)
        .ok_or_else(|| format!("not a game: {name}; one of {}", Game::NAMES.join(", ")))
}

/// The engine `--on` names.
fn engine(name: &str) -> Result<Engine, String> {
    Engine::from_id(name).ok_or_else(|| format!("not an engine: {name}"))
}

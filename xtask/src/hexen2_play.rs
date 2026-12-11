// SPDX-License-Identifier: GPL-3.0-or-later

//! `cargo xtask hexen2-play <Hexen II install> [--progs <progs.dat>]`: Hexen II played in the
//! real preview host, headless (L-91). It builds the host, copies the install's `data1` into
//! `target/hexen2-play` (the install is only read), with `--progs` loose beside the paks in place
//! of the shipped `PROGS.DAT`, and launches the host there with `--definition hexen2` on `demo1`.
//! Then a new game is begun with each of the four classes of `data1`, each class's player checked
//! and its view written as `class-<n>.png`, and the player is put in `demo1`'s exit to `demo2`,
//! which must load (`exit.png`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use qs_engine::{Client, InspectWhat, LaunchSpec, RunRoot, StepKind};
use qs_workbench::ids::Edict;
use serde_json::Value;

use crate::bridge_client::{WITHIN, expect, field, player_origin, socket_path};

/// The folder under `target` the run plays in, and where its pictures are written.
const RUN_DIR: &str = "target/hexen2-play";
/// Hexen II's base game directory (H2-8.1).
const DATA1: &str = "data1";
/// The map each new game begins on.
const START_MAP: &str = "demo1";
/// The map `demo1`'s exit leads to: its `trigger_changelevel`'s `"map" "demo2"`.
const NEXT_MAP: &str = "demo2";
/// The classes of `data1`, `CLASS_PALADIN` (1) to `CLASS_ASSASSIN` (4) in uHexen2's
/// `gamecode/hc/h2/constant.hc`, with their names.
const CLASSES: [(u8, &str); 4] = [
    (1, "Paladin"),
    (2, "Crusader"),
    (3, "Necromancer"),
    (4, "Assassin"),
];
/// The player's edict.
const PLAYER: u32 = 1;
/// The frames each new game runs before its player is checked.
const SETTLE_FRAMES: u32 = 10;
/// Inside `demo1`'s exit to `demo2`, brush model `*74`, whose box is -2143 2321 -535 to -2081
/// 2575 -321: the player stands there, facing away from the map, as it walks out.
const EXIT: [f32; 3] = [-2112.0, 2448.0, -500.0];
/// The yaw the player walks out of the exit at.
const EXIT_YAW: f32 = 180.0;
/// The size of each picture written.
const SHOT: (u32, u32) = (640, 400);

/// `cargo xtask hexen2-play <install> [--progs <progs.dat>]`.
#[derive(clap::Parser, Debug)]
pub(crate) struct Args {
    /// A Hexen II install, the folder holding `data1`.
    install: PathBuf,
    /// A `progs.dat` to play in place of the shipped `PROGS.DAT`, such as uHexen2's HexenC
    /// built by `quakec-ide build --dialect fteqcc <gamecode/hc/h2> -- -Thexen2`.
    #[arg(long)]
    progs: Option<PathBuf>,
}

/// Builds the host, plays every step and reports each.
pub(crate) fn main(root: &Path, args: &Args) -> Result<bool, String> {
    let status = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .args(["build", "--locked", "-p", "quakec-engine"])
        .current_dir(root)
        .status()
        .map_err(|e| format!("cargo build: {e}"))?;
    if !status.success() {
        return Err(format!("cargo build -p quakec-engine: {status}"));
    }
    let host = root
        .join("target/debug")
        .join(format!("quakec-engine{}", std::env::consts::EXE_SUFFIX));
    let run = root.join(RUN_DIR);
    copy_data(
        &args.install.join(DATA1),
        &run.join(DATA1),
        args.progs.as_deref(),
    )?;
    let spec = LaunchSpec {
        host,
        run_root: RunRoot {
            path: run.clone(),
            game: None,
            base: None,
            kpf: None,
        },
        map: Some(START_MAP.to_owned()),
        socket: socket_path(),
        extra: vec![
            LaunchSpec::HEADLESS.to_owned(),
            "--definition".to_owned(),
            "hexen2".to_owned(),
        ],
    };
    let mut running = spec
        .launch("cargo xtask hexen2-play")
        .map_err(|e| e.to_string())?;
    let outcome = play(&mut running.client, &run);
    match &outcome {
        Ok(_) => {
            running.client.shutdown().ok();
        }
        // The host is of no use once a step failed.
        Err(_) => {
            running.child.kill().ok();
        }
    }
    running.child.wait().map_err(|e| e.to_string())?;
    match outcome {
        Ok(steps) => {
            for step in &steps {
                println!("ok    {step}");
            }
            println!("hexen2-play: {} steps passed", steps.len());
            Ok(true)
        }
        Err(error) => {
            println!("FAIL  {error}");
            Ok(false)
        }
    }
}

/// Copies each file of the install's `data1` into `to`, a file already there at the same size
/// kept, but the progs: an earlier run's is removed, and `progs`, when given, is copied as
/// `progs.dat` in place of the shipped one.
fn copy_data(from: &Path, to: &Path, progs: Option<&Path>) -> Result<(), String> {
    let at = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
    fs::create_dir_all(to).map_err(|e| at(to, e))?;
    for entry in fs::read_dir(to).map_err(|e| at(to, e))? {
        let path = entry.map_err(|e| at(to, e))?.path();
        if is_progs(&path) {
            fs::remove_file(&path).map_err(|e| at(&path, e))?;
        }
    }
    for entry in fs::read_dir(from).map_err(|e| at(from, e))? {
        let path = entry.map_err(|e| at(from, e))?.path();
        let Some(name) = path.file_name() else {
            continue;
        };
        if !path.is_file() || (is_progs(&path) && progs.is_some()) {
            continue;
        }
        let target = to.join(name);
        let size = |path: &Path| fs::metadata(path).map(|m| m.len()).ok();
        if size(&target) != size(&path) {
            fs::copy(&path, &target).map_err(|e| at(&path, e))?;
        }
    }
    if let Some(progs) = progs {
        fs::copy(progs, to.join("progs.dat")).map_err(|e| at(progs, e))?;
    }
    Ok(())
}

/// Whether `path` names the game's progs, `progs.dat` in any case.
fn is_progs(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("progs.dat"))
}

/// Every step, each named when it passed; the first that fails stops the run.
fn play(client: &mut Client, run: &Path) -> Result<Vec<String>, String> {
    let mut steps = Vec::new();
    loaded(client, START_MAP)?;
    steps.push(format!("the game starts on {START_MAP}"));
    for (class, name) in CLASSES {
        client.take_events();
        console(client, &format!("playerclass {class}"))?;
        console(client, &format!("map {START_MAP}"))?;
        loaded(client, START_MAP)?;
        client.pause().map_err(|e| format!("pause: {e}"))?;
        for _ in 0..SETTLE_FRAMES {
            client
                .step(StepKind::Frame)
                .map_err(|e| format!("step: {e}"))?;
        }
        let player = client
            .inspect(InspectWhat::Edict(Edict::new(PLAYER).into()))
            .map_err(|e| e.to_string())?;
        let played = field(&player, "playerclass").and_then(|v| v.get("value")?.as_f64());
        expect(
            played == Some(f64::from(class)),
            &format!("a new game as the {name} plays class {class}, not {played:?}"),
        )?;
        shoot(client, &run.join(format!("class-{class}.png")))?;
        client.resume().map_err(|e| format!("resume: {e}"))?;
        steps.push(format!("a new game on {START_MAP} as the {name}"));
    }
    client.pause().map_err(|e| format!("pause: {e}"))?;
    client
        .spawn_player_at(EXIT, [0.0, EXIT_YAW, 0.0])
        .map_err(|e| format!("player/spawn_at: {e}"))?;
    let at = player_origin(client)?;
    steps.push(format!(
        "the player at {START_MAP}'s exit, {:.0} {:.0} {:.0}",
        at[0], at[1], at[2]
    ));
    client.take_events();
    client.resume().map_err(|e| format!("resume: {e}"))?;
    loaded(client, NEXT_MAP)?;
    shoot(client, &run.join("exit.png"))?;
    steps.push(format!("{START_MAP}'s exit loads {NEXT_MAP}"));
    Ok(steps)
}

/// Waits for `map/loaded` and checks it names `map`.
fn loaded(client: &mut Client, map: &str) -> Result<(), String> {
    let event = client
        .wait_event("map/loaded", WITHIN)
        .map_err(|e| format!("map/loaded {map}: {e}"))?;
    let named = event.params.get("map").and_then(Value::as_str);
    expect(
        named == Some(map),
        &format!("map/loaded names {map}, not {named:?}"),
    )
}

/// Types `line` at the game's console.
fn console(client: &mut Client, line: &str) -> Result<(), String> {
    client
        .console(line)
        .map(drop)
        .map_err(|e| format!("console {line}: {e}"))
}

/// Writes the player's view to `path`.
fn shoot(client: &mut Client, path: &Path) -> Result<(), String> {
    let png = client
        .screenshot_png(Some(SHOT))
        .map_err(|e| format!("screenshot: {e}"))?;
    fs::write(path, png).map_err(|e| format!("{}: {e}", path.display()))
}

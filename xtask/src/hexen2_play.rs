// SPDX-License-Identifier: GPL-3.0-or-later

//! `cargo xtask hexen2-play <Hexen II install> [--progs <progs.dat>]`: Hexen II played in the
//! real preview host, headless (L-91). It builds the host, copies the install's `data1` into
//! `target/hexen2-play` (the install is only read), with `--progs` loose beside the paks in place
//! of the shipped `PROGS.DAT`, and launches the host there with `--definition hexen2` on `demo1`.
//! Then a new game is begun with each of the four classes of `data1`, each class's player checked
//! and its view written as `class-<n>.png`, and the player is put in `demo1`'s exit to `demo2`,
//! which must load (`exit.png`). Then the host is launched twice more for several players (L-126):
//! `ravdm1` in deathmatch with two local players and two bots, and `demo1` in coop with a bot;
//! each plays for a while, every player's class is checked against the first player's and the
//! classes after it in turn (H2-29.2), and each bot must have moved and fought (`deathmatch.png`,
//! `coop.png`).

use std::fs;
use std::path::{Path, PathBuf};

use qs_engine::{Client, InspectWhat, LaunchSpec, RunRoot, StepKind};
use qs_sim::spawn::PlayerClass;
use qs_workbench::ids::Edict;
use serde_json::Value;

use crate::bridge_client::{WITHIN, expect, field, player_origin, socket_path};
use crate::release_host;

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
pub(crate) const CLASSES: [(u8, &str); 4] = [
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
/// The deathmatch map the several-player run plays.
const DEATHMATCH_MAP: &str = "ravdm1";
/// The frames of a second, `Host_FilterTime`'s 72.
const FRAMES_A_SECOND: u32 = 72;
/// The most a several-player run plays before its bots must have moved and fought: the bots'
/// graph is made beside the game, which takes minutes for `demo1` in an unoptimised build.
const MOST_SECONDS: u32 = 300;
/// The fields a failed fight check shows of each slot.
const SHOWN: [&str; 8] = [
    "frags",
    "experience",
    "health",
    "weapon",
    "items",
    "bluemana",
    "greenmana",
    "flags",
];
/// How far from where it came in a bot must be to have moved.
const MOVED: f64 = 64.0;

/// A run of several players: its map, its rules, its local players and bots, and its picture.
struct Party {
    map: &'static str,
    rules: &'static str,
    players: u8,
    bots: u8,
    shot: &'static str,
}

/// `ravdm1` with two local players and two bots, and `demo1` in coop with a bot.
const PARTIES: [Party; 2] = [
    Party {
        map: DEATHMATCH_MAP,
        rules: "deathmatch",
        players: 2,
        bots: 2,
        shot: "deathmatch.png",
    },
    Party {
        map: START_MAP,
        rules: "coop",
        players: 1,
        bots: 1,
        shot: "coop.png",
    },
];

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
    let host = release_host::build(root)?;
    let run = root.join(RUN_DIR);
    copy_data(
        &args.install.join(DATA1),
        &run.join(DATA1),
        args.progs.as_deref(),
    )?;
    let mut outcome = launched(&host, &run, START_MAP, &[], |client| play(client, &run));
    for party in &PARTIES {
        let Ok(steps) = &mut outcome else {
            break;
        };
        let slots = party.players.saturating_add(party.bots);
        let extra = [
            "--listen".to_owned(),
            slots.to_string(),
            "--rules".to_owned(),
            party.rules.to_owned(),
            "--players".to_owned(),
            party.players.to_string(),
            "--bots".to_owned(),
            party.bots.to_string(),
        ];
        match launched(&host, &run, party.map, &extra, |client| {
            play_party(client, &run, party)
        }) {
            Ok(more) => steps.extend(more),
            Err(error) => outcome = Err(error),
        }
    }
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

/// The host launched headless on `map` with Hexen II's definition and `extra`, `play` run on it,
/// and the host shut down, or killed once a step failed.
fn launched(
    host: &Path,
    run: &Path,
    map: &str,
    extra: &[String],
    play: impl FnOnce(&mut Client) -> Result<Vec<String>, String>,
) -> Result<Vec<String>, String> {
    let mut args = vec![
        LaunchSpec::HEADLESS.to_owned(),
        LaunchSpec::DEFINITION.to_owned(),
        qc_progs::Game::Hexen2.name().to_owned(),
    ];
    args.extend_from_slice(extra);
    let spec = LaunchSpec {
        host: host.to_owned(),
        run_root: RunRoot {
            path: run.to_owned(),
            game: None,
            base: None,
            kpf: None,
        },
        map: Some(map.to_owned()),
        socket: socket_path(),
        extra: args,
    };
    let mut running = spec
        .launch("cargo xtask hexen2-play")
        .map_err(|e| e.to_string())?;
    let outcome = play(&mut running.client);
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
    outcome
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

/// A run of several players (L-126): after a second of `party`'s map each slot must play its
/// class, the first player's `_cl_playerclass`, as the host keeps it, and the classes after it
/// in turn (H2-29.2); then it plays a second at a time, up to [`MOST_SECONDS`], until each bot
/// has moved from where it came in and the bots have fought: in deathmatch a bot's frag or a
/// local player hurt, in coop a bot's experience gained, which `AwardExperience` gives a
/// client for a monster it kills.
fn play_party(client: &mut Client, run: &Path, party: &Party) -> Result<Vec<String>, String> {
    let mut steps = Vec::new();
    loaded(client, party.map)?;
    client.pause().map_err(|e| format!("pause: {e}"))?;
    // Each slot, from 0, with its edict, the slot's number and 1.
    let count = usize::from(party.players).saturating_add(usize::from(party.bots));
    let slots: Vec<(usize, u32)> = (0..count)
        .filter_map(|slot| Some((slot, u32::try_from(slot.checked_add(1)?).ok()?)))
        .collect();
    let players = usize::from(party.players);
    let locals = slots.get(..players).unwrap_or_default();
    let bots = slots.get(players..).unwrap_or_default();
    second(client)?;
    let mut start = Vec::new();
    for &(_, edict) in bots {
        start.push(vector_field(client, edict, "origin")?);
    }
    let mut experience = Vec::new();
    for &(_, edict) in bots {
        experience.push(float_field(client, edict, "experience")?);
    }
    let mut health = Vec::new();
    for &(_, edict) in locals {
        health.push(float_field(client, edict, "health")?);
    }
    let first = PlayerClass::new(class_number(float_field(client, 1, "playerclass")?));
    let mut classes = Vec::new();
    for &(slot, edict) in &slots {
        let played = class_number(float_field(client, edict, "playerclass")?);
        let class = first.in_turn(slot).number();
        expect(
            played == class,
            &format!("slot {slot} plays class {class}, not {played}"),
        )?;
        classes.push(played);
    }
    steps.push(format!(
        "{} {}: {} local players and {} bots join as classes {classes:?}",
        party.rules, party.map, party.players, party.bots
    ));
    let mut seconds: u32 = 0;
    let (moved, fought) = loop {
        second(client)?;
        seconds = seconds.saturating_add(1);
        let mut moved = Vec::new();
        for (&(_, edict), from) in bots.iter().zip(&start) {
            let to = vector_field(client, edict, "origin")?;
            let apart = from.iter().zip(&to).map(|(a, b)| (a - b).powi(2));
            moved.push(apart.sum::<f64>().sqrt());
        }
        let mut fought = false;
        if party.rules == "coop" {
            for (&(_, edict), &before) in bots.iter().zip(&experience) {
                fought |= float_field(client, edict, "experience")? > before;
            }
        } else {
            for &(_, edict) in bots {
                fought |= float_field(client, edict, "frags")? > 0.0;
            }
            for (&(_, edict), &before) in locals.iter().zip(&health) {
                fought |= float_field(client, edict, "health")? < before;
            }
        }
        let all_moved = moved.iter().all(|&apart| apart > MOVED);
        if (all_moved && fought) || seconds >= MOST_SECONDS {
            break (moved, fought);
        }
    };
    for (&(slot, _), apart) in bots.iter().zip(&moved) {
        expect(
            *apart > MOVED,
            &format!("the bot in slot {slot} moved in {seconds} s, {apart:.0} units"),
        )?;
    }
    if !fought {
        let mut state = Vec::new();
        for &(slot, edict) in &slots {
            let mut values = Vec::new();
            for name in SHOWN {
                values.push(format!("{name} {}", float_field(client, edict, name)?));
            }
            state.push(format!("slot {slot}: {}", values.join(", ")));
        }
        expect(
            false,
            &format!(
                "{} {}: the bots fought within {seconds} s: a frag, a player hurt or experience \
                 gained; {}",
                party.rules,
                party.map,
                state.join("; ")
            ),
        )?;
    }
    steps.push(format!(
        "{} {}: each bot moved and the bots fought within {seconds} s",
        party.rules, party.map
    ));
    shoot(client, &run.join(party.shot))?;
    client.resume().map_err(|e| format!("resume: {e}"))?;
    Ok(steps)
}

/// A class field's value as the class's number; a value that is no whole number is none.
fn class_number(value: f64) -> i32 {
    format!("{value}").parse().unwrap_or_default()
}

/// A second of frames, stepped one at a time while paused.
fn second(client: &mut Client) -> Result<(), String> {
    for _ in 0..FRAMES_A_SECOND {
        client
            .step(StepKind::Frame)
            .map_err(|e| format!("step: {e}"))?;
    }
    Ok(())
}

/// Edict `edict`'s float field `name`.
fn float_field(client: &mut Client, edict: u32, name: &str) -> Result<f64, String> {
    let answer = client
        .inspect(InspectWhat::Edict(Edict::new(edict).into()))
        .map_err(|e| e.to_string())?;
    field(&answer, name)
        .and_then(|v| v.get("value")?.as_f64())
        .ok_or_else(|| format!("edict {edict} has a float {name}"))
}

/// Edict `edict`'s vector field `name`.
fn vector_field(client: &mut Client, edict: u32, name: &str) -> Result<[f64; 3], String> {
    let answer = client
        .inspect(InspectWhat::Edict(Edict::new(edict).into()))
        .map_err(|e| e.to_string())?;
    let value = field(&answer, name).ok_or_else(|| format!("edict {edict} has {name}"))?;
    let parts = value
        .get("value")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("edict {edict}'s {name} is a vector: {value}"))?;
    let at = |n: usize| parts.get(n).and_then(Value::as_f64).unwrap_or(f64::NAN);
    Ok([at(0), at(1), at(2)])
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

// SPDX-License-Identifier: GPL-3.0-or-later

//! Journey 2: the levels the games ship, played. Each case runs only over an install `--game`
//! names, since LibreQuake has none of these levels:
//!
//! - Quake, id 1.01 built by our compiler: a player finishes e1m1 with `god`, and
//!   the next level, e1m2, follows. Then e1m1 is played with no cheat, which is only reported.
//! - Quake, coop on e1m1 with a bot: the bot moves.
//! - The rerelease's mission pack and add-on, through `game.play_installed`: hip1m1 and mg1's
//!   start load, draw, and take play with no error. An install without them does not run them.
//! - QuakeWorld, deathmatch on dm3 with three bots: a frag is scored within five minutes.
//! - Hexen II, uHexen2's progs built by our compiler: demo1 with each class, which loads as
//!   that class and takes play that reaches a door.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use qs_install::Title;
use serde_json::{Value, json};

use super::generated::one_colour_check;
use super::id_levels::LEVEL_FRAMES;
use crate::hexen2_play::CLASSES;
use crate::smoke::level_player::{LevelPlayer, Mode, Outcome, Tally, options};
use crate::smoke::report::{Row, Verdict};
use crate::smoke::surface::Surface;
use crate::smoke::{Game, Journey, Named, Project, Run, on_mcp};

/// How long a command that builds or loads may take.
pub(crate) const LOAD_WAIT: Duration = Duration::from_secs(900);
/// The frames of play on a level that is only checked to play.
const SHORT_FRAMES: u64 = 2_000;
/// The frames of play on Hexen II's demo1, with each class: nearly three minutes, as the player knows nothing
/// of the level when it begins, and the Crusader comes to no door in the first 42 seconds.
const HEXEN2_FRAMES: u64 = 12_000;
/// The frames one wait for a level to load runs, or one press of the button after the
/// intermission.
pub(crate) const STEP_FRAMES: u64 = 36;
/// How many such steps a level gets to load in, or to follow the intermission: ten seconds.
pub(crate) const STEPS: u32 = 20;
/// The most frames one `game.act` runs: ten seconds.
const ACT_FRAMES: u64 = 720;
/// The acts of deathmatch played before the frags are read: five minutes. A bot knows nothing of the level
/// as it begins (BOT-4.25), and on dm3 three of them first kill after more than one.
const DEATHMATCH_ACTS: u64 = 30;
/// The frames of deathmatch played before the frags are read.
const DEATHMATCH_FRAMES: u64 = ACT_FRAMES * DEATHMATCH_ACTS;
/// The frames the coop bot is given to move: five seconds.
const COOP_FRAMES: u64 = 360;
/// The bots of the deathmatch.
const DEATHMATCH_BOTS: u8 = 3;
/// The edict of the first player after the local one: the coop bot.
const BOT_EDICT: u64 = 2;
/// The radius of a digest read only for the player and the level: the least one taken.
pub(crate) const GLANCE: f64 = 1.0;
/// How far the coop bot must have gone from where it started.
const BOT_MOVES: f64 = 32.0;

/// Plays each shipped level on its project's server and adds a row for each case.
pub(crate) fn run(run: &mut Run, assets: &Path) {
    let quake_named = run
        .install(Game::Quake)
        .is_some_and(|(_, named)| named == Named::ByUser);
    if quake_named {
        on_mcp(run, Journey::Real, Project::Id1, assets, &mut quake);
        on_mcp(
            run,
            Journey::Real,
            Project::QuakeWorld,
            assets,
            &mut |run, surface, _| {
                case(
                    run,
                    Journey::Real,
                    "quakeworld dm3 deathmatch",
                    surface,
                    deathmatch,
                );
            },
        );
    } else {
        for name in ["quake e1m1", "quakeworld dm3 deathmatch"] {
            run.not_run(
                Journey::Real,
                name,
                "LibreQuake has none of id's levels: give --game quake=<dir>".to_owned(),
            );
        }
    }
    on_mcp(
        run,
        Journey::Real,
        Project::Hexen2,
        assets,
        &mut |run, surface, _| {
            for (class, name) in CLASSES {
                case(
                    run,
                    Journey::Real,
                    &format!("hexen2 demo1 {name}"),
                    surface,
                    |surface| hexen2_class(surface, class),
                );
            }
        },
    );
}

/// Quake's cases on the id 1.01 project.
fn quake(run: &mut Run, surface: &mut dyn Surface, _project: &Path) {
    let kept = run.dir.join("failures").join("quake-e1m1");
    case(
        run,
        Journey::Real,
        "quake e1m1 to e1m2",
        surface,
        |surface| e1m1_to_e1m2(surface, &kept),
    );
    case(
        run,
        Journey::Real,
        "quake e1m1 coop with a bot",
        surface,
        coop,
    );
    let Some(install) = run.install(Game::Quake).map(|(dir, _)| dir.to_path_buf()) else {
        return;
    };
    let rerelease = Title::Quake
        .examine_folder(&install)
        .and_then(|found| found.rerelease);
    let has_folder = |name: &str| {
        let mut folders = rerelease.iter().flat_map(|base| &base.game_dirs);
        folders.any(|dir| dir.name.eq_ignore_ascii_case(name))
    };
    for (folder, map) in [("hipnotic", "hip1m1"), ("mg1", "start")] {
        let name = format!("quake {folder} {map}");
        if !has_folder(folder) {
            run.not_run(
                Journey::Real,
                &name,
                format!("the install has no rerelease with {folder}: give one, --game quake=<dir>"),
            );
            continue;
        }
        let install = install.display().to_string();
        case(run, Journey::Real, &name, surface, |surface| {
            installed(surface, &install, folder, map)
        });
    }
}

/// Runs one case and adds its row.
pub(crate) fn case(
    run: &mut Run,
    journey: Journey,
    name: &str,
    surface: &mut dyn Surface,
    play: impl FnOnce(&mut dyn Surface) -> Result<(String, Option<bool>), String>,
) {
    run.add(row(journey, name, surface, play));
}

/// Runs one case and gives its row: what it measured and whether its reported run finished,
/// or why it failed.
pub(super) fn row(
    journey: Journey,
    name: &str,
    surface: &mut dyn Surface,
    play: impl FnOnce(&mut dyn Surface) -> Result<(String, Option<bool>), String>,
) -> Row {
    let started = Instant::now();
    let (verdict, detail, finished) = match play(surface) {
        Ok((detail, finished)) => (Verdict::Pass, detail, finished),
        Err(why) => (Verdict::Fail, why, None),
    };
    Row {
        journey: journey.name().to_owned(),
        case: name.to_owned(),
        surface: "mcp".to_owned(),
        verdict,
        detail,
        secs: started.elapsed().as_secs_f64(),
        finished,
    }
}

pub(crate) fn call(
    surface: &mut dyn Surface,
    command: &str,
    params: Value,
) -> Result<Value, String> {
    surface
        .call(command, params, LOAD_WAIT)
        .map_err(|e| format!("{command}: {e}"))
}

/// Starts a level of the project with `game`'s options, pauses it and waits for it to load.
pub(crate) fn start(surface: &mut dyn Surface, map: &str, game: &Value) -> Result<Value, String> {
    call(surface, "preview.play", json!({ "map": map, "game": game }))?;
    call(surface, "preview.pause", json!({}))?;
    loaded(surface)
}

/// The digest once the player is in the level, after at most `STEPS` waits.
fn loaded(surface: &mut dyn Surface) -> Result<Value, String> {
    let mut last = Value::Null;
    for _ in 0..STEPS {
        last = call(surface, "game.state", json!({ "radius": GLANCE }))?;
        if last.get("player").and_then(Value::as_str) == Some("alive") {
            return Ok(last);
        }
        call(
            surface,
            "game.act",
            json!({ "buttons": [], "frames": STEP_FRAMES }),
        )?;
    }
    Err(format!(
        "the level did not load: the player is {}",
        last.get("player").unwrap_or(&Value::Null)
    ))
}

pub(crate) fn map_of(digest: &Value) -> Option<&str> {
    digest.pointer("/level/map").and_then(Value::as_str)
}

/// e1m1 finished with `god`; the button pressed after its intermission brings e1m2; then e1m1
/// played with no cheat.
fn e1m1_to_e1m2(surface: &mut dyn Surface, kept: &Path) -> Result<(String, Option<bool>), String> {
    start(surface, "e1m1", &options(Mode::Gating))?;
    one_colour_check(surface)?;
    let (outcome, tally, last) = LevelPlayer::new(surface, Mode::Gating, LEVEL_FRAMES)
        .play()
        .map_err(|e| format!("gating run: {e}"))?;
    if outcome != Outcome::LevelEnd {
        return Err(format!(
            "gating run: {} (kept in {})",
            summary(outcome, &tally),
            keep(kept, &last, &tally)
        ));
    }
    let mut map = None;
    for _ in 0..STEPS {
        call(
            surface,
            "game.act",
            json!({ "buttons": ["attack"], "frames": STEP_FRAMES }),
        )?;
        call(surface, "game.act", json!({ "buttons": [], "frames": 1 }))?;
        let digest = call(surface, "game.state", json!({ "radius": GLANCE }))?;
        map = map_of(&digest).map(str::to_owned);
        if map.as_deref() == Some("e1m2") {
            break;
        }
    }
    if map.as_deref() != Some("e1m2") {
        return Err(format!(
            "after e1m1's intermission the level is {map:?}, not e1m2"
        ));
    }
    start(surface, "e1m1", &options(Mode::Reported))?;
    let (reported, played, _) = LevelPlayer::new(surface, Mode::Reported, LEVEL_FRAMES)
        .play()
        .map_err(|e| format!("reported run: {e}"))?;
    Ok((
        format!(
            "gating run finished in {} frames and e1m2 followed; reported run {}",
            tally.frames,
            summary(reported, &played)
        ),
        Some(reported == Outcome::LevelEnd),
    ))
}

/// Coop on e1m1 with one bot, which must move from where it started.
fn coop(surface: &mut dyn Surface) -> Result<(String, Option<bool>), String> {
    start(surface, "e1m1", &json!({ "mode": "coop", "bots": 1 }))?;
    let before = bot_origin(surface)?;
    call(
        surface,
        "game.act",
        json!({ "buttons": [], "frames": COOP_FRAMES }),
    )?;
    let after = bot_origin(surface)?;
    let moved = before
        .iter()
        .zip(&after)
        .map(|(a, b)| (a - b).powi(2))
        .sum::<f64>()
        .sqrt();
    if moved < BOT_MOVES {
        return Err(format!(
            "the bot went {moved:.0} units in {COOP_FRAMES} frames, from {before:?} to {after:?}"
        ));
    }
    Ok((
        format!("the bot went {moved:.0} units in {COOP_FRAMES} frames"),
        None,
    ))
}

/// The coop bot's origin, as `engine.inspect` reads its edict.
fn bot_origin(surface: &mut dyn Surface) -> Result<Vec<f64>, String> {
    let answer = call(
        surface,
        "engine.inspect",
        json!({ "what": "edict", "edict": BOT_EDICT }),
    )?;
    if answer.get("classname").and_then(Value::as_str) != Some("player") {
        return Err(format!(
            "edict {BOT_EDICT} is {}, not the bot",
            answer.get("classname").unwrap_or(&Value::Null)
        ));
    }
    field(&answer, "origin")
        .and_then(Value::as_array)
        .map(|axes| axes.iter().filter_map(Value::as_f64).collect())
        .ok_or_else(|| format!("edict {BOT_EDICT} has no origin"))
}

/// A field's value in an answer of `engine.inspect` for one edict.
fn field<'a>(answer: &'a Value, name: &str) -> Option<&'a Value> {
    answer
        .get("fields")?
        .as_array()?
        .iter()
        .find(|field| field.get("name").and_then(Value::as_str) == Some(name))?
        .pointer("/value/value")
}

/// A map of a rerelease game folder, played from the install with no project: it loads, draws,
/// and takes play with no error.
fn installed(
    surface: &mut dyn Surface,
    install: &str,
    folder: &str,
    map: &str,
) -> Result<(String, Option<bool>), String> {
    call(
        surface,
        "game.play_installed",
        json!({ "install": install, "release": "rerelease", "folder": folder, "map": map }),
    )?;
    call(surface, "preview.pause", json!({}))?;
    let digest = loaded(surface)?;
    if map_of(&digest) != Some(map) {
        return Err(format!("the level is {:?}, not {map}", map_of(&digest)));
    }
    one_colour_check(surface)?;
    let (outcome, tally, _) = LevelPlayer::new(surface, Mode::Gating, SHORT_FRAMES)
        .play()
        .map_err(|e| format!("playing: {e}"))?;
    Ok((summary(outcome, &tally), None))
}

/// Deathmatch on dm3 with three bots: a frag within five minutes of game time.
fn deathmatch(surface: &mut dyn Surface) -> Result<(String, Option<bool>), String> {
    start(
        surface,
        "dm3",
        &json!({ "mode": "deathmatch", "bots": DEATHMATCH_BOTS }),
    )?;
    let mut digest = Value::Null;
    for _ in 0..DEATHMATCH_ACTS {
        let answer = call(
            surface,
            "game.act",
            json!({ "buttons": [], "frames": ACT_FRAMES }),
        )?;
        digest = answer.get("state").cloned().unwrap_or(Value::Null);
    }
    let scores: Vec<&Value> = digest
        .get("scores")
        .and_then(Value::as_array)
        .map_or_default(|rows| rows.iter().collect());
    let players = scores.len();
    let frags: f64 = scores
        .iter()
        .filter_map(|row| row.get("frags").and_then(Value::as_f64))
        .filter(|frags| *frags > 0.0)
        .sum();
    let wanted = usize::from(DEATHMATCH_BOTS).saturating_add(1);
    if players < wanted {
        return Err(format!("{players} players on the scores, not {wanted}"));
    }
    if frags <= 0.0 {
        return Err(format!(
            "no frag in {DEATHMATCH_FRAMES} frames: {}",
            Value::Array(scores.into_iter().cloned().collect())
        ));
    }
    Ok((
        format!("{frags} frags among {players} players in {DEATHMATCH_FRAMES} frames"),
        None,
    ))
}

/// Hexen II's demo1 as `class`: the class is the player's, and play reaches a door.
fn hexen2_class(surface: &mut dyn Surface, class: u8) -> Result<(String, Option<bool>), String> {
    start(surface, "demo1", &json!({ "mode": "single" }))?;
    // hexen2-play begins each class's game the same way: the setting, then the map again.
    for command in [format!("playerclass {class}"), "map demo1".to_owned()] {
        call(surface, "engine.console", json!({ "command": command }))?;
    }
    call(surface, "preview.pause", json!({}))?;
    loaded(surface)?;
    let player = call(
        surface,
        "engine.inspect",
        json!({ "what": "edict", "edict": 1 }),
    )?;
    let playing = field(&player, "playerclass").and_then(Value::as_f64);
    if playing != Some(f64::from(class)) {
        return Err(format!("the player's class is {playing:?}, not {class}"));
    }
    one_colour_check(surface)?;
    let (outcome, tally, _) = LevelPlayer::new(surface, Mode::Gating, HEXEN2_FRAMES)
        .play()
        .map_err(|e| format!("playing: {e}"))?;
    if tally.doors.is_empty() {
        return Err(format!("no door reached: {}", summary(outcome, &tally)));
    }
    Ok((summary(outcome, &tally), None))
}

/// Writes the last digest as `last-state.json` under `dir`, and the walks as `walks.txt`;
/// returns where.
pub(crate) fn keep(dir: &Path, last: &Value, tally: &Tally) -> String {
    let _made = fs::create_dir_all(dir);
    let _written = fs::write(
        dir.join("last-state.json"),
        serde_json::to_string_pretty(last).unwrap_or_default(),
    );
    let _written = fs::write(dir.join("walks.txt"), tally.walks.join("\n"));
    dir.display().to_string()
}

/// Writes the walks of a finished level under the run's `walks`, so one that came near its budget
/// shows where the frames went.
pub(crate) fn keep_walks(run_dir: &Path, case: &str, tally: &Tally) {
    let dir = run_dir.join("walks");
    let _made = fs::create_dir_all(&dir);
    let name = format!("{}.txt", case.replace(' ', "-"));
    let _written = fs::write(dir.join(name), tally.walks.join("\n"));
}

/// One line on how a play went.
pub(crate) fn summary(outcome: Outcome, tally: &Tally) -> String {
    format!(
        "{} after {} frames, {} steps, {} deaths, {} doors, calls {:?}",
        outcome.name(),
        tally.frames,
        tally.steps,
        tally.deaths,
        tally.doors.len(),
        tally.ends
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_is_read_from_an_inspected_edict() {
        let answer = json!({ "edict": 1, "classname": "player", "fields": [
            { "name": "health", "value": { "type": "float", "value": 100.0 } },
            { "name": "origin", "value": { "type": "vector", "value": [1.0, 2.0, 3.0] } },
        ]});
        assert_eq!(field(&answer, "health"), Some(&json!(100.0)));
        assert_eq!(field(&answer, "origin"), Some(&json!([1.0, 2.0, 3.0])));
        assert_eq!(field(&answer, "frags"), None);
        assert_eq!(field(&json!({}), "health"), None);
    }

    #[test]
    fn the_level_is_read_from_a_digest() {
        assert_eq!(map_of(&json!({ "level": { "map": "e1m2" } })), Some("e1m2"));
        assert_eq!(map_of(&json!({ "player": "loading" })), None);
    }
}

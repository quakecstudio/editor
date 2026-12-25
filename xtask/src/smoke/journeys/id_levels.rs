// SPDX-License-Identifier: GPL-3.0-or-later

//! The id journey: every level of id's Quake, played to its exit. It runs only over a Quake
//! install `--game` names, on id 1.01 built by our compiler.
//!
//! Each level is started afresh, as `map <level>` starts it. A bot whose goal is the exit plays it
//! with `god` (ADR-0036) and must reach the level's end. In a level that is not the first of its
//! episode it has the weapons of the levels before: e4m7 has none of its own but for deathmatch,
//! and its last door opens once two vores are dead. Then the button is pressed through the
//! intermission, and another level must load. The end map is the one exception: the game ends
//! there, so reaching its end is enough. A few games play at once, each the next level that is
//! left.

use std::path::Path;
use std::sync::{Mutex, mpsc};
use std::thread;

use serde_json::json;

use super::real::{
    GLANCE, STEP_FRAMES, STEPS, call, keep, keep_walks, map_of, row, start, summary,
};
use crate::smoke::level_player::{LevelPlayer, Mode, Outcome, options};
use crate::smoke::mcp::Mcp;
use crate::smoke::surface::Surface;
use crate::smoke::{Game, Journey, Named, Project, Run, Setup, fail_start};

/// id's levels in the order the game reaches them: the start map, the four episodes with each
/// one's secret level, and the end map.
pub(crate) const LEVELS: [&str; 32] = [
    "start", "e1m1", "e1m2", "e1m3", "e1m4", "e1m5", "e1m6", "e1m7", "e1m8", "e2m1", "e2m2",
    "e2m3", "e2m4", "e2m5", "e2m6", "e2m7", "e3m1", "e3m2", "e3m3", "e3m4", "e3m5", "e3m6", "e3m7",
    "e4m1", "e4m2", "e4m3", "e4m4", "e4m5", "e4m6", "e4m7", "e4m8", "end",
];
/// How many levels are played at once, each in a game of its own.
const AT_ONCE: usize = 4;
/// The levels where a player begins with no more than a shotgun and an axe.
const BEGIN: [&str; 5] = ["start", "e1m1", "e2m1", "e3m1", "e4m1"];
/// What gives a player the weapons from the double-barrelled shotgun to the thunderbolt.
const WEAPONS: [&str; 6] = ["give 3", "give 4", "give 5", "give 6", "give 7", "give 8"];
/// The level where the game ends, after which no level loads.
const LAST: &str = "end";
/// The frames the player may run to finish one level: fifty minutes.
pub(super) const LEVEL_FRAMES: u64 = 216_000;
/// How many presses after the intermission another level gets to load in. An episode's last
/// level shows the episode's closing text first, which takes presses of its own.
const AFTER_INTERMISSION: u32 = STEPS * 3;

/// Plays every level of id's Quake on the id 1.01 project and adds a row for each.
pub(crate) fn run(run: &mut Run, assets: &Path) {
    let quake_named = run
        .install(Game::Quake)
        .is_some_and(|(_, named)| named == Named::ByUser);
    if !quake_named {
        run.not_run(
            Journey::Id,
            "quake id levels",
            "LibreQuake has none of id's levels: give --game quake=<dir>".to_owned(),
        );
        return;
    }
    let chosen: Vec<&str> = LEVELS
        .into_iter()
        .filter(|level| run.levels.is_empty() || run.levels.contains(level))
        .collect();
    let mut games: Vec<(Setup, Mcp)> = Vec::new();
    for n in 1..=AT_ONCE.min(chosen.len()) {
        let label = format!("id quake game {n}");
        let setup = Setup::labelled(run, Journey::Id, Project::Id1, assets, label);
        let Some(setup) = setup else {
            continue;
        };
        match setup.start(run) {
            Ok(server) => games.push((setup, server)),
            Err(why) => fail_start(run, &setup.label, why.to_string()),
        }
    }
    let dir = run.dir.clone();
    let left = Mutex::new(chosen.into_iter());
    let (rows, played) = mpsc::channel();
    thread::scope(|scope| {
        for (_, server) in &mut games {
            let (rows, left, dir) = (rows.clone(), &left, &dir);
            scope.spawn(move || {
                // Each game takes the next level that no other plays.
                while let Some(level) = left.lock().ok().and_then(|mut left| left.next()) {
                    let name = format!("quake {level}");
                    let row = row(Journey::Id, &name, server, |surface| {
                        finish(surface, level, dir)
                    });
                    if rows.send(row).is_err() {
                        return;
                    }
                }
            });
        }
        drop(rows);
        for row in played {
            run.add(row);
        }
    });
    for (setup, server) in games {
        setup.stop(run, server);
    }
}

/// `level` finished with `god`, and the level after it loaded.
fn finish(
    surface: &mut dyn Surface,
    level: &str,
    run_dir: &Path,
) -> Result<(String, Option<bool>), String> {
    start(surface, level, &options(Mode::Gating))?;
    let brings: &[&str] = if BEGIN.contains(&level) {
        &[]
    } else {
        &WEAPONS
    };
    let (outcome, tally, last) = LevelPlayer::new(surface, Mode::Gating, LEVEL_FRAMES)
        .with(brings)
        .play()
        .map_err(|e| format!("gating run: {e}"))?;
    if outcome != Outcome::LevelEnd {
        let kept = run_dir.join("failures").join(format!("id-{level}"));
        return Err(format!(
            "{} (kept in {})",
            summary(outcome, &tally),
            keep(&kept, &last, &tally)
        ));
    }
    keep_walks(run_dir, &format!("id-{level}"), &tally);
    if level == LAST {
        return Ok((format!("finished in {} frames", tally.frames), None));
    }
    for _ in 0..AFTER_INTERMISSION {
        call(
            surface,
            "game.act",
            json!({ "buttons": ["attack"], "frames": STEP_FRAMES }),
        )?;
        call(surface, "game.act", json!({ "buttons": [], "frames": 1 }))?;
        let digest = call(surface, "game.state", json!({ "radius": GLANCE }))?;
        match map_of(&digest) {
            Some(next) if next != level => {
                return Ok((
                    format!("finished in {} frames, then {next} loaded", tally.frames),
                    None,
                ));
            }
            _ => {}
        }
    }
    Err(format!(
        "finished in {} frames, but no level loaded after the intermission",
        tally.frames
    ))
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! The id journey: every level of id's Quake, played to its exit. It runs only over a Quake
//! install `--game` names, on id 1.01 built by our compiler.
//!
//! Each level is started afresh, as `map <level>` starts it. A bot whose goal is the exit plays it with
//! `god` and `notarget` (ADR-0036) and must reach the level's end. Then the button is pressed through the intermission,
//! and another level must load. The end map is the one exception: the game ends there, so
//! reaching its end is enough.

use std::path::Path;

use serde_json::json;

use super::super::leaver::{Leaver, options};
use super::super::player::{Mode, Outcome};
use super::super::surface::Surface;
use super::super::{Game, Journey, Named, Project, Run, on_mcp};
use super::real::{
    GLANCE, STEP_FRAMES, STEPS, call, case, keep, keep_walks, map_of, start, summary,
};

/// id's levels in the order the game reaches them: the start map, the four episodes with each
/// one's secret level, and the end map.
pub(crate) const LEVELS: [&str; 32] = [
    "start", "e1m1", "e1m2", "e1m3", "e1m4", "e1m5", "e1m6", "e1m7", "e1m8", "e2m1", "e2m2",
    "e2m3", "e2m4", "e2m5", "e2m6", "e2m7", "e3m1", "e3m2", "e3m3", "e3m4", "e3m5", "e3m6", "e3m7",
    "e4m1", "e4m2", "e4m3", "e4m4", "e4m5", "e4m6", "e4m7", "e4m8", "end",
];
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
    on_mcp(
        run,
        Journey::Id,
        Project::Id1,
        assets,
        &mut |run, surface, _| {
            let levels: Vec<&str> = LEVELS
                .into_iter()
                .filter(|level| run.levels.is_empty() || run.levels.contains(level))
                .collect();
            for level in levels {
                let dir = run.dir.clone();
                case(
                    run,
                    Journey::Id,
                    &format!("quake {level}"),
                    surface,
                    |surface| finish(surface, level, &dir),
                );
            }
        },
    );
}

/// `level` finished with `god`, and the level after it loaded.
fn finish(
    surface: &mut dyn Surface,
    level: &str,
    run_dir: &Path,
) -> Result<(String, Option<bool>), String> {
    start(surface, level, &options(Mode::Gating))?;
    let (outcome, tally, last) = Leaver::new(surface, Mode::Gating, LEVEL_FRAMES)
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

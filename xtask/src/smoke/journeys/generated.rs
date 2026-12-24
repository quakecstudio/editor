// SPDX-License-Identifier: GPL-3.0-or-later

//! Journey 1: a generated level made, compiled, checked and played to its exit. For each size
//! and seed, in order:
//!
//! 1. `map.generate` makes the level and opens it.
//! 2. `map.compile` seals it: no leak, no texture or WAD missing.
//! 3. `map.run_profile` compiles it fully, with vis and light data.
//! 4. `map.playability` finds its exit reached.
//! 5. `preview.play` starts it, and the start's frame is not all one colour.
//! 6. A bot whose goal is the exit finishes it with `god` and `notarget` (the gating run, ADR-0036).
//! 7. It is started again and played with no cheat (the reported run), which is only reported.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::super::leaver::{Leaver, options};
use super::super::player::{Mode, Outcome, Tally};
use super::super::report::{Row, Verdict};
use super::super::surface::{CallError, Surface};
use super::super::{Game, Run};
use super::real::keep_walks;

/// How long the commands that build may take.
const BUILD_WAIT: Duration = Duration::from_secs(900);
/// The frames a small level's player may run: six minutes at 72 frames a second.
const SMALL_FRAMES: u64 = 25_920;
/// A medium level's: ten minutes.
const MEDIUM_FRAMES: u64 = 43_200;
/// A large level's: fifteen minutes.
const LARGE_FRAMES: u64 = 64_800;
/// What the preview host says when it cannot draw a frame (docs/mcp.md).
const NO_SCREENSHOT: &str = "does not offer screenshot";

/// A generated level's size, as `map.generate` names it, with the game time the player has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Size {
    /// Five rooms.
    Small,
    /// Eight rooms.
    Medium,
    /// Twelve rooms.
    Large,
}

impl Size {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Medium => "medium",
            Self::Large => "large",
        }
    }

    /// The frames the player may run.
    const fn budget(self) -> u64 {
        match self {
            Self::Small => SMALL_FRAMES,
            Self::Medium => MEDIUM_FRAMES,
            Self::Large => LARGE_FRAMES,
        }
    }
}

/// Plays each size and seed on `surface`, the game's project already open, and adds a row for
/// each level to the run's report.
pub(crate) fn run(run: &mut Run, game: Game, surface: &mut dyn Surface) {
    for size in run.sizes.clone() {
        for seed in run.seeds.clone() {
            let case = format!("{} {} {seed}", game.name(), size.name());
            let started = Instant::now();
            let (verdict, detail, finished) = match level(run, surface, size, seed, &case) {
                Ok((detail, finished)) => (Verdict::Pass, detail, Some(finished)),
                Err(why) => (Verdict::Fail, why, None),
            };
            run.add(Row {
                journey: "generated".to_owned(),
                case,
                surface: run.via.name().to_owned(),
                verdict,
                detail,
                secs: started.elapsed().as_secs_f64(),
                finished,
            });
        }
    }
}

/// One level, end to end: what was measured and whether the reported run finished it, or why
/// it failed.
fn level(
    run: &Run,
    surface: &mut dyn Surface,
    size: Size,
    seed: u64,
    case: &str,
) -> Result<(String, bool), String> {
    let call = |surface: &mut dyn Surface, command: &str, params: Value| {
        surface
            .call(command, params, BUILD_WAIT)
            .map_err(|e| format!("{command}: {e}"))
    };
    let made = call(
        surface,
        "map.generate",
        json!({ "size": size.name(), "seed": seed }),
    )?;
    let path = made
        .get("path")
        .and_then(Value::as_str)
        .ok_or("map.generate: no path in its answer")?
        .to_owned();
    // A seed whose level fails gives way to the seeds after it (map.generate).
    let made_seed = made.get("seed").and_then(Value::as_u64).unwrap_or(seed);
    let keep = |why: String, last: &Value, tally: Option<&Tally>| -> String {
        let kept = keep_failure(run, case, &path, last, tally);
        format!("{why} (seed {made_seed}; kept in {kept})")
    };

    let sealed = call(surface, "map.compile", json!({}))?;
    if let Some(problem) = compile_problem(&sealed) {
        return Err(keep(format!("map.compile: {problem}"), &Value::Null, None));
    }
    let full = call(surface, "map.run_profile", json!({}))?;
    if let Some(problem) = full.get("report").and_then(compile_problem) {
        return Err(keep(
            format!("map.run_profile: {problem}"),
            &Value::Null,
            None,
        ));
    }
    for lump in ["visibility", "lighting"] {
        let bytes = full
            .pointer(&format!("/report/lumps/{lump}"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if bytes == 0 {
            return Err(keep(
                format!("map.run_profile: no {lump} data"),
                &Value::Null,
                None,
            ));
        }
    }
    let playable = call(surface, "map.playability", json!({}))?;
    if playable.get("exit").and_then(Value::as_str) != Some("reached") {
        return Err(keep(
            format!(
                "map.playability: exit {}",
                playable.get("exit").unwrap_or(&Value::Null)
            ),
            &Value::Null,
            None,
        ));
    }

    start(surface, &path, Mode::Gating)?;
    one_colour_check(surface)?;
    let (outcome, tally, last) = Leaver::new(surface, Mode::Gating, size.budget())
        .play()
        .map_err(|e| format!("gating run: {e}"))?;
    if outcome != Outcome::LevelEnd {
        return Err(keep(
            format!(
                "gating run: {} after {} frames, {} steps, places {}/{}, walks {:?}",
                outcome.name(),
                tally.frames,
                tally.steps,
                tally.places.0,
                tally.places.1,
                tally.ends
            ),
            &last,
            Some(&tally),
        ));
    }
    keep_walks(&run.dir, case, &tally);

    start(surface, &path, Mode::Reported)?;
    let (reported, played, _) = Leaver::new(surface, Mode::Reported, size.budget())
        .play()
        .map_err(|e| format!("reported run: {e}"))?;
    Ok((
        format!(
            "seed {made_seed}: gating run finished in {} frames; reported run {} in {} frames, {} deaths",
            tally.frames,
            reported.name(),
            played.frames,
            played.deaths
        ),
        reported == Outcome::LevelEnd,
    ))
}

/// Starts the level at `path` and pauses it, so the clock runs only for the player's calls.
fn start(surface: &mut dyn Surface, path: &str, mode: Mode) -> Result<(), String> {
    surface
        .call(
            "preview.play",
            json!({ "map": path, "game": options(mode) }),
            BUILD_WAIT,
        )
        .map_err(|e| format!("preview.play: {e}"))?;
    surface
        .call("preview.pause", json!({}), BUILD_WAIT)
        .map_err(|e| format!("preview.pause: {e}"))?;
    Ok(())
}

/// What is wrong with a compile's answer: a leak, a missing texture or WAD.
fn compile_problem(answer: &Value) -> Option<String> {
    let listed = |field: &str| {
        answer
            .get(field)
            .and_then(Value::as_array)
            .filter(|list| !list.is_empty())
            .map(|list| format!("{field} {}", Value::Array(list.clone())))
    };
    listed("leak")
        .or_else(|| listed("missing_textures"))
        .or_else(|| listed("missing_wads"))
}

/// Takes a screenshot and fails when every pixel is the same colour.
pub(crate) fn one_colour_check(surface: &mut dyn Surface) -> Result<(), String> {
    let shot = match surface.call("engine.screenshot", json!({}), BUILD_WAIT) {
        Ok(shot) => shot,
        // A machine with no GPU device refuses screenshots (docs/mcp.md): the frame cannot be
        // judged there.
        Err(CallError::Refused(why)) if why.contains(NO_SCREENSHOT) => return Ok(()),
        Err(error) => return Err(format!("engine.screenshot: {error}")),
    };
    let path = shot
        .get("path")
        .and_then(Value::as_str)
        .ok_or("engine.screenshot: no path in its answer")?;
    let image = image::open(path)
        .map_err(|e| format!("{path}: {e}"))?
        .to_rgb8();
    let mut pixels = image.pixels();
    let first = pixels.next().copied();
    if pixels.all(|pixel| Some(*pixel) == first) {
        return Err(format!("{path}: every pixel is one colour"));
    }
    Ok(())
}

/// Copies the level's `.map` and `.bsp`, the last digest and the walks under the run's
/// `failures`; returns where.
fn keep_failure(run: &Run, case: &str, map: &str, last: &Value, tally: Option<&Tally>) -> String {
    let dir = run.dir.join("failures").join(case.replace(' ', "-"));
    let _made = fs::create_dir_all(&dir);
    let map = Path::new(map);
    for path in [map.to_path_buf(), map.with_extension("bsp")] {
        if let Some(name) = path.file_name() {
            let _copied = fs::copy(&path, dir.join(name));
        }
    }
    if !last.is_null() {
        let _written = fs::write(
            dir.join("last-state.json"),
            serde_json::to_string_pretty(last).unwrap_or_default(),
        );
    }
    if let Some(tally) = tally {
        let _written = fs::write(dir.join("walks.txt"), tally.log());
    }
    dir.display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_leak_or_a_missing_texture_is_a_problem_and_empty_lists_are_not() {
        assert_eq!(
            compile_problem(&json!({ "leak": [], "missing_textures": [], "missing_wads": [] })),
            None
        );
        assert!(compile_problem(&json!({ "leak": [[0, 0, 0]] })).is_some());
        assert!(compile_problem(&json!({ "leak": [], "missing_textures": ["sky1"] })).is_some());
        assert!(compile_problem(&json!({ "missing_wads": ["gfx.wad"] })).is_some());
    }

    #[test]
    fn budgets_grow_with_size() {
        assert_eq!(Size::Small.budget(), 25_920);
        assert!(Size::Small.budget() < Size::Medium.budget());
        assert!(Size::Medium.budget() < Size::Large.budget());
    }
}

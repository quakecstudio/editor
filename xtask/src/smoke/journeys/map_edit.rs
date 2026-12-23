// SPDX-License-Identifier: GPL-3.0-or-later

//! Journey 4: a mapper builds a level by hand and plays it from the editor. On a new map of the
//! id 1.01 project, in order:
//!
//! 1. `map.new` makes it; `map.build_room` builds two halls, each with a doorway facing the
//!    other; `map.build_passage` joins them with a door; `map.place_entity` puts the player's
//!    start in the first.
//! 2. `map.brush_create` adds a pillar to the second hall, `map.brush_texture` retextures it
//!    and `map.brush_move` moves it; `edit.undo` takes the move back and `edit.redo` makes it
//!    again, each checked against `map.summary` and the brushes `map.brushes` lists there.
//! 3. `map.save`, then `map.open`: the map read back is the one saved.
//! 4. `map.compile`: sealed, with no leak and no texture missing.
//! 5. `map.play_from_here` puts the player in the first hall, where `game.state` finds it.
//! 6. `game.goto` walks the player through the door to the second hall.

use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::super::report::{Row, Verdict};
use super::super::surface::Surface;
use super::super::{Journey, Project, Run, on_mcp};

/// How long a command that builds may take.
const BUILD_WAIT: Duration = Duration::from_secs(900);
/// The map the journey makes.
const MAP: &str = "maps/smoke.map";
/// The halls' middles, 1024 apart along x, and their size.
const FIRST: [f64; 2] = [0.0, 0.0];
const SECOND: [f64; 2] = [1024.0, 0.0];
const HALF: [f64; 2] = [256.0, 256.0];
const HEIGHT: f64 = 256.0;
/// The pillar, in a corner of the second hall away from its middle and its doorway, and how far
/// it is moved.
const PILLAR: [[f64; 3]; 2] = [[1088.0, -160.0, 0.0], [1152.0, -96.0, 128.0]];
const PILLAR_MOVE: [f64; 3] = [0.0, -32.0, 0.0];
const PILLAR_TEXTURE: &str = "city6_3";
/// A box around the pillar before and after its move, clear of the hall's walls.
const AROUND_PILLAR: [[f64; 3]; 2] = [[1056.0, -224.0, -16.0], [1184.0, -64.0, 144.0]];
/// How far above the floor a standing player's eye is: `view_ofs`, 22 over an origin 24 up.
const EYE: f64 = 22.0;
/// The frames the game runs before the walk, while the bots' routes are made.
const SETTLE_FRAMES: u64 = 72;
/// The most frames the walk takes.
const WALK_FRAMES: u64 = 720;
/// How near the place it was put the player must be, and how near the second hall's middle
/// the walk must end.
const NEAR: f64 = 32.0;

/// Runs the journey on the id 1.01 project and adds its row.
pub(crate) fn run(run: &mut Run, assets: &Path) {
    on_mcp(run, Journey::Map, Project::Id1, assets, &mut cases);
}

/// The journey on `surface`, over the project at `project`, with its row.
pub(crate) fn cases(run: &mut Run, surface: &mut dyn Surface, project: &Path) {
    let started = Instant::now();
    let (verdict, detail) = match journey(surface, project) {
        Ok(detail) => (Verdict::Pass, detail),
        Err(why) => (Verdict::Fail, why),
    };
    run.add(Row {
        journey: Journey::Map.name().to_owned(),
        case: "build, edit, save, compile, play from here, walk".to_owned(),
        surface: run.via.name().to_owned(),
        verdict,
        detail,
        secs: started.elapsed().as_secs_f64(),
        finished: None,
    });
}

fn call(surface: &mut dyn Surface, command: &str, params: Value) -> Result<Value, String> {
    surface
        .call(command, params, BUILD_WAIT)
        .map_err(|e| format!("{command}: {e}"))
}

fn journey(surface: &mut dyn Surface, project: &Path) -> Result<String, String> {
    // The project's own path: the app's socket takes a path as given, where MCP and the
    // command line take a relative one from the project.
    let map = project.join(MAP);
    call(surface, "map.new", json!({ "path": map }))?;
    let first = room(surface, FIRST, "east")?;
    let second = room(surface, SECOND, "west")?;
    call(
        surface,
        "map.build_passage",
        json!({ "from": first.doorway, "to": second.doorway, "door": "door" }),
    )?;
    call(
        surface,
        "map.place_entity",
        json!({ "classname": "info_player_start", "origin": first.stand }),
    )?;

    let made = call(
        surface,
        "map.brush_create",
        json!({ "min": PILLAR[0], "max": PILLAR[1] }),
    )?;
    let pillar = made
        .pointer("/brushes/0")
        .and_then(Value::as_u64)
        .ok_or("map.brush_create: no brush in its answer")?;
    let brushes = json!({ "entity": 0, "brushes": [pillar] });
    let mut texture = brushes.clone();
    if let Some(object) = texture.as_object_mut() {
        object.insert("texture".to_owned(), json!(PILLAR_TEXTURE));
    }
    call(surface, "map.brush_texture", texture)?;
    let before = summary(surface)?;
    let mut moved = brushes;
    if let Some(object) = moved.as_object_mut() {
        object.insert("by".to_owned(), json!(PILLAR_MOVE));
    }
    call(surface, "map.brush_move", moved)?;
    let after = summary(surface)?;
    if after == before {
        return Err("map.brush_move changed nothing map.summary shows".to_owned());
    }
    call(surface, "edit.undo", json!({}))?;
    if summary(surface)? != before {
        return Err("edit.undo did not take the move back".to_owned());
    }
    call(surface, "edit.redo", json!({}))?;
    if summary(surface)? != after {
        return Err("edit.redo did not move the pillar again".to_owned());
    }

    call(surface, "map.save", json!({}))?;
    call(surface, "map.open", json!({ "path": map }))?;
    if summary(surface)? != after {
        return Err("the map read back is not the map saved".to_owned());
    }
    let compiled = call(surface, "map.compile", json!({}))?;
    let sealed = compiled.get("seal").and_then(Value::as_str) == Some("sealed");
    let clean = ["leak", "missing_textures", "missing_wads"]
        .into_iter()
        .all(|field| {
            compiled
                .get(field)
                .and_then(Value::as_array)
                .is_none_or(Vec::is_empty)
        });
    if !sealed || !clean {
        return Err(format!("map.compile: {compiled}"));
    }

    let eye = [first.stand[0], first.stand[1], first.stand[2] + EYE];
    call(surface, "map.play_from_here", json!({ "eye": eye }))?;
    call(surface, "preview.pause", json!({}))?;
    let settled = call(
        surface,
        "game.act",
        json!({ "buttons": [], "frames": SETTLE_FRAMES }),
    )?;
    let put = origin(settled.get("state"))?;
    if distance(put, first.stand) > NEAR {
        return Err(format!(
            "the player is at {put:?}, not where it was put, {:?}",
            first.stand
        ));
    }
    let walked = call(
        surface,
        "game.goto",
        json!({ "point": second.stand, "frames": WALK_FRAMES }),
    )?;
    let end = walked
        .get("end")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let reached = origin(walked.get("state"))?;
    if end != "arrived" || distance(reached, second.stand) > NEAR {
        return Err(format!(
            "the walk to the second hall ended {end} at {reached:?}, not at {:?}",
            second.stand
        ));
    }
    Ok(format!(
        "built, edited, saved and compiled; walked through the door in {} frames",
        walked.get("frames").unwrap_or(&Value::Null)
    ))
}

/// What `map.build_room` answered that the journey uses.
struct Room {
    /// Its one doorway's `at`.
    doorway: [f64; 3],
    /// Where a player stands in its middle.
    stand: [f64; 3],
}

fn room(surface: &mut dyn Surface, middle: [f64; 2], door: &str) -> Result<Room, String> {
    let built = call(
        surface,
        "map.build_room",
        json!({
            "shape": "hall",
            "middle": middle,
            "floor": 0.0,
            "half": HALF,
            "height": HEIGHT,
            "doors": [door],
        }),
    )?;
    let point = |pointer: &str| {
        triple(built.pointer(pointer))
            .ok_or_else(|| format!("map.build_room: no {pointer} in its answer: {built}"))
    };
    Ok(Room {
        doorway: point("/doorways/0/at")?,
        stand: point("/stand")?,
    })
}

/// What `map.summary` says of the map, but its path, with the brushes `map.brushes` lists
/// around the pillar, where it stands before and after its move.
fn summary(surface: &mut dyn Surface) -> Result<Value, String> {
    let mut answer = call(surface, "map.summary", json!({}))?;
    if let Some(object) = answer.as_object_mut() {
        object.remove("path");
    }
    let brushes = call(surface, "map.brushes", json!({ "within": AROUND_PILLAR }))?;
    Ok(json!([answer, brushes]))
}

fn origin(state: Option<&Value>) -> Result<[f64; 3], String> {
    triple(state.and_then(|state| state.get("origin")))
        .ok_or_else(|| "no origin in the game's digest".to_owned())
}

fn triple(value: Option<&Value>) -> Option<[f64; 3]> {
    let axes = value?.as_array()?;
    let [x, y, z] = axes.as_slice() else {
        return None;
    };
    Some([x.as_f64()?, y.as_f64()?, z.as_f64()?])
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(a, b)| (a - b).powi(2))
        .sum::<f64>()
        .sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_is_three_numbers() {
        assert_eq!(triple(Some(&json!([1.0, 2.0, 3.0]))), Some([1.0, 2.0, 3.0]));
        assert_eq!(triple(Some(&json!([1.0, 2.0]))), None);
        assert_eq!(triple(Some(&json!([1.0, "a", 3.0]))), None);
        assert_eq!(triple(None), None);
    }

    #[test]
    fn the_pillar_stands_clear_of_the_second_halls_middle() {
        let [[west, south, _], [east, north, _]] = PILLAR;
        let [x, y] = SECOND;
        assert!(x + NEAR < west || x - NEAR > east || y + NEAR < south || y - NEAR > north);
    }
}

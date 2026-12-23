// SPDX-License-Identifier: GPL-3.0-or-later

//! The levels `qs-map-gen` makes, compiled by `qs-map-bsp` and walked in the player's hull
//! (L-48): none leaks, and a player who only walks, climbs steps and drops reaches every room
//! and the exit from the start.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "test code: a failed unwrap, panic or index is a failed test, and map units fit"
)]

use std::collections::{BTreeSet, HashSet, VecDeque};

use qs_bots::Bots;
use qs_bsp::{Bsp, BspFormat, BspLoader};
use qs_map::{Diagnostic, DiagnosticKind};
use qs_map_gen::{Classes, Level, PassageForm, Request, RoomMade, Roster, Size};
use qs_sim::collision::{Hull, HullSet};
use qs_sim::spawn::{Deathmatch, Inhibit};
use qs_units::{DVec3, Vec3};

use qs_map_gen::playable::{Ground, Moves, Skill};

/// `CONTENTS_SOLID` (BSP-10.2).
const SOLID: i32 = -2;
/// How far a walk's steps are apart, the height it climbs (`STEPSIZE`, PHYS-8.3), and how
/// finely heights are tried.
const PACE: f32 = 16.0;
const CLIMB: f32 = 18.0;
const FINE: f32 = 2.0;
/// How far a walker may be from a place and have reached it.
pub(crate) const NEAR: f32 = 48.0;
/// How far behind a button's middle its wall is tried: past its 8 of depth.
const BEHIND: f64 = 16.0;
/// Below every level.
const BOTTOM: f32 = -1024.0;

/// The textures of id's levels a theme may name, and a liquid and a sky.
const ID_TEXTURES: &[&str] = &[
    "tech04_1",
    "tech06_1",
    "sfloor4_1",
    "tech01_1",
    "tech03_1",
    "adoor01_2",
    "wbrick1_5",
    "city4_7",
    "wizwood1_8",
    "wizmet1_2",
    "door02_2",
    "metal4_4",
    "metal5_2",
    "metal2_2",
    "rune1_1",
    "door01_2",
    "*lava1",
    "*slime0",
    "*water1",
    "sky1",
    "sky4",
    "trigger",
];
/// The same of LibreQuake's levels.
const LIBREQUAKE_TEXTURES: &[&str] = &[
    "med_csl_brk10b",
    "med_csl_flr4_1",
    "med_csl_flr1_1",
    "med_csl_trm1",
    "med_door3b",
    "grk_wall1",
    "grk_flr4_2",
    "grk_brk15_f",
    "grk_trim1",
    "grk_door3",
    "may_blok1_1",
    "may_flr1_1",
    "may_blok2_1",
    "may_trm1_1",
    "may_door2_1",
    "t_wall1ba",
    "t_flor1a",
    "t_indent01",
    "t_metalsheeta",
    "t_trim1aa",
    "edoor01_1",
    "*lava1",
    "*slime1",
    "*water1",
    "sky5_blu",
    "trigger",
];

fn level(seed: u64, size: Size, textures: &[&str]) -> Level {
    let textures: Vec<String> = textures.iter().map(|name| (*name).to_owned()).collect();
    Request {
        seed,
        size,
        textures: &textures,
        classes: &Classes::Any,
        name: "random",
        roster: Roster::Quake,
    }
    .generate()
    .unwrap()
}

/// Whether the player's box is in solid at `at`.
pub(crate) fn blocked(hull: &Hull<'_>, head: i32, at: [f32; 3]) -> bool {
    hull.point_contents(head, Vec3::from(at)).unwrap() == SOLID
}

/// Where a player at `from` stands after a pace along `step`: up a step of at most
/// [`CLIMB`], then down to the floor; `None` when a wall is in the way.
fn paced(hull: &Hull<'_>, head: i32, from: [f32; 3], step: [f32; 2]) -> Option<[f32; 3]> {
    let (x, y) = (from[0] + step[0], from[1] + step[1]);
    let mut z = from[2] + CLIMB;
    while blocked(hull, head, [x, y, z]) {
        z -= FINE;
        if z < from[2] {
            return None;
        }
    }
    // The head must clear what the feet climb: the box is tested whole at each height.
    while z > BOTTOM && !blocked(hull, head, [x, y, z - FINE]) {
        z -= FINE;
    }
    Some([x, y, z])
}

/// Every place a walking player reaches from `start`.
pub(crate) fn walked(hull: &Hull<'_>, head: i32, start: [f32; 3]) -> Vec<[f32; 3]> {
    let key = |at: [f32; 3]| (at[0] as i32, at[1] as i32, (at[2] / 8.0) as i32);
    let mut seen = HashSet::from([key(start)]);
    let mut queue = VecDeque::from([start]);
    let mut reached = Vec::new();
    while let Some(at) = queue.pop_front() {
        reached.push(at);
        for step in [[PACE, 0.0], [-PACE, 0.0], [0.0, PACE], [0.0, -PACE]] {
            if let Some(next) = paced(hull, head, at, step)
                && seen.insert(key(next))
            {
                queue.push_back(next);
            }
        }
    }
    reached
}

/// Checks `level` and compiles it: the map's own checks find nothing, it is sealed, and
/// every room's standing place, the exit's among them, is open to the player's box and walked
/// to from the start.
fn check(level: &Level, what: &str) {
    // The map's own checks find one thing: it names no WAD, since its textures are those of
    // the game's levels, which a compile in the IDE is given (P6-43).
    let found: Vec<Diagnostic> = level
        .map
        .check()
        .into_iter()
        .filter(|found| !matches!(found.kind, DiagnosticKind::NoWad))
        .collect();
    assert!(found.is_empty(), "{what}: {found:?}");
    let compiled = qs_map_bsp::Compiler::default()
        .compile(&level.map.to_bytes(), None)
        .unwrap_or_else(|error| panic!("{what}: {error}"));
    assert!(compiled.leak_trail.is_empty(), "{what}: leaks");
    assert!(
        compiled.portal_file.is_some(),
        "{what}: the outside was not filled"
    );
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let hulls = HullSet::new(&bsp);
    let heads = bsp.models[0].headnode;
    let [h0, h1, ..] = heads;
    let hull = hulls.hull(1, &heads);
    let stand = |place: usize| level.rooms[place].stand.to_f32();
    for (place, _) in level.rooms.iter().enumerate() {
        assert!(
            !blocked(&hull, h1, stand(place).get()),
            "{what}: room {place} stands in rock"
        );
    }
    // Every button is set in a wall: the rock behind it, the way it moves, is solid.
    let (drawn, head) = (hulls.hull(0, &heads), h0);
    for entity in &level.map.entities {
        if entity.classname() != Some(b"func_button".as_slice()) {
            continue;
        }
        let points: Vec<[f64; 3]> = entity
            .brushes()
            .flat_map(qs_map::Brush::vertices)
            .map(DVec3::get)
            .collect();
        let middle =
            [0, 1, 2].map(|axis| points.iter().map(|p| p[axis]).sum::<f64>() / points.len() as f64);
        let angle: f64 = std::str::from_utf8(entity.value(b"angle").unwrap())
            .unwrap()
            .parse()
            .unwrap();
        let (dy, dx) = angle.to_radians().sin_cos();
        let behind =
            DVec3::new(middle[0] + dx * BEHIND, middle[1] + dy * BEHIND, middle[2]).to_f32();
        assert_eq!(
            drawn.point_contents(head, behind).unwrap(),
            SOLID,
            "{what}: a button at {middle:?} is not set in a wall"
        );
    }
    let exit = stand(level.exit);
    // Its monsters differ by skill (EDICT-8.4): none of the three leaves a trap.
    for skill in [Skill::Easy, Skill::Hard] {
        let ground = Ground::new(&bsp, Moves::Generator, skill).unwrap();
        assert_eq!(
            ground.check(stand(0), exit),
            Ok(()),
            "{what}: a trap on {skill:?}"
        );
    }
    let ground = Ground::new(&bsp, Moves::Generator, Skill::Normal).unwrap();
    assert_eq!(ground.check(stand(0), exit), Ok(()), "{what}: a trap");
    // A player who walks, swims, rides lifts, picks up keys and presses buttons.
    let reached = ground.reached(stand(0)).unwrap();
    let near = |[x, y, z]: [f32; 3]| {
        reached.iter().any(|at| {
            (at.x() - x).abs() <= NEAR && (at.y() - y).abs() <= NEAR && (at.z() - z).abs() <= NEAR
        })
    };
    for (place, room) in level.rooms.iter().enumerate() {
        assert!(
            near(stand(place).get()),
            "{what}: room {place}, a {}, is not reached",
            room.shape.name()
        );
    }
    // Every bend of a passage that bends or runs on the diagonal.
    for passage in &level.passages {
        if passage.form != PassageForm::Straight {
            assert!(
                near(passage.bend.to_f32().get()),
                "{what}: the bend of a {} at {:?} is not reached",
                passage.form.name(),
                passage.bend
            );
        }
    }
}

/// Checks the levels of `seeds` in each size, painted from `textures`, that their passages
/// take every form, and that the rooms a way runs through and the halls at half a right angle
/// are among them.
fn check_all(seeds: std::ops::Range<u64>, textures: &[&str]) {
    let mut forms = BTreeSet::new();
    let mut shapes = BTreeSet::new();
    for seed in seeds {
        for size in [Size::Small, Size::Medium, Size::Large] {
            let level = level(seed, size, textures);
            check(&level, &format!("seed {seed} {size:?}"));
            forms.extend(level.passages.iter().map(|passage| passage.form.name()));
            shapes.extend(level.rooms.iter().map(|room| room.shape.name()));
        }
    }
    assert_eq!(
        forms,
        BTreeSet::from(["diagonal", "elbow", "jog", "straight"]),
        "the forms the levels' passages take"
    );
    for shape in ["turn", "tower", "arcade", "diamond", "gallery"] {
        assert!(shapes.contains(shape), "no {shape} among {shapes:?}");
    }
}

/// The bots' graph of `level`.
fn graph(level: &Level) -> qs_bots::Graph {
    let compiled = qs_map_bsp::Compiler::default()
        .compile(&level.map.to_bytes(), None)
        .unwrap();
    Bots::graph_of(
        &compiled.bsp,
        BspFormat::Quake,
        Inhibit::Quake {
            deathmatch: Deathmatch::Off,
            skill: 1,
        },
    )
    .unwrap()
}

// No spec statement: L-243, the bots' graph of a level (BOT-2) routes up a stair tower of one
// storey and one of two, from inside its lower doorway to its landing inside its upper one
#[test]
fn the_bots_climb_a_stair_tower() {
    let mut climbed = BTreeSet::new();
    for seed in 0..32 {
        let level = level(seed, Size::Large, ID_TEXTURES);
        let towers: Vec<&RoomMade> = level
            .rooms
            .iter()
            .filter(|room| {
                room.landing.is_some_and(|landing| {
                    let z = landing.z();
                    let rise = (z - room.stand.z()).round() as i64;
                    !climbed.contains(&rise)
                })
            })
            .collect();
        if towers.is_empty() {
            continue;
        }
        let graph = graph(&level);
        for tower in towers {
            let foot = tower.stand.to_f32();
            let landing = tower.landing.unwrap().to_f32();
            let from = graph.nearest(foot).unwrap();
            let to = graph.nearest(landing).unwrap();
            let route = graph
                .route(from, to)
                .unwrap_or_else(|| panic!("seed {seed}: no route up the tower"));
            let [x, y, z] = (*route.points().last().unwrap()).get();
            assert!(
                (x - landing.x()).abs() <= NEAR
                    && (y - landing.y()).abs() <= NEAR
                    && (z - landing.z()).abs() <= NEAR,
                "seed {seed}: the route up the tower ends at {:?}, not {landing:?}",
                [x, y, z]
            );
            climbed.insert((landing.z() - foot.z()).round() as i64);
        }
        if climbed.len() == 2 {
            break;
        }
    }
    assert_eq!(climbed, BTreeSet::from([128, 256]));
}

/// The first seed from 0 whose level of `size` has a passage of each form but straight.
fn bent_level(size: Size) -> (u64, Level) {
    (0..64)
        .map(|seed| (seed, level(seed, size, ID_TEXTURES)))
        .find(|(_, level)| {
            [PassageForm::Jog, PassageForm::Elbow, PassageForm::Diagonal]
                .iter()
                .all(|form| level.passages.iter().any(|passage| passage.form == *form))
        })
        .unwrap()
}

// No spec statement: L-242, the bots' graph of a level (BOT-2) routes from the start through a
// jog's bend, an elbow's and the middle of a passage on the diagonal
#[test]
fn the_bots_route_through_every_bend() {
    let (seed, level) = bent_level(Size::Large);
    let graph = graph(&level);
    let start = graph.nearest(level.rooms[0].stand.to_f32()).unwrap();
    for passage in &level.passages {
        if passage.form == PassageForm::Straight {
            continue;
        }
        let bend = passage.bend.to_f32();
        let end = graph.nearest(bend).unwrap();
        let route = graph
            .route(start, end)
            .unwrap_or_else(|| panic!("seed {seed}: no route to a {}", passage.form.name()));
        let [x, y, z] = (*route.points().last().unwrap()).get();
        assert!(
            (x - bend.x()).abs() <= NEAR
                && (y - bend.y()).abs() <= NEAR
                && (z - bend.z()).abs() <= NEAR,
            "seed {seed}: the route to a {} ends at {:?}, not its bend {bend:?}",
            passage.form.name(),
            [x, y, z]
        );
    }
}

/// How many seeds' levels are drawn, not compiled, to find each theme a game's textures allow.
const THEME_SEEDS: u64 = 64;

// No spec statement: L-74, each game's texture list above lets every theme of that game be
// drawn, so the levels checked can be of any of them: a theme whose wall, floor or ceiling the
// list lacks would never be
#[test]
fn every_theme_is_drawn_from_its_games_textures() {
    for (textures, themes) in [
        (ID_TEXTURES, &["base", "city", "runic"][..]),
        (
            LIBREQUAKE_TEXTURES,
            &["castle", "temple", "ruin", "station"][..],
        ),
    ] {
        let drawn: BTreeSet<&str> = (0..THEME_SEEDS)
            .map(|seed| level(seed, Size::Small, textures).theme)
            .collect();
        let wanted: BTreeSet<&str> = themes.iter().copied().collect();
        assert_eq!(drawn, wanted);
    }
}

/// The seeds checked with each game's textures on every run, which a level's compile makes
/// the cost of. L-48's bar is 50 seeds in each size: `QS_RANDOM_LEVEL_SEEDS=25` checks 25
/// with each game's textures, 150 levels, and its run is recorded in the PR.
const SEEDS: u64 = 4;

/// How many seeds to check: [`SEEDS`], or what `QS_RANDOM_LEVEL_SEEDS` says.
fn seeds() -> u64 {
    std::env::var("QS_RANDOM_LEVEL_SEEDS")
        .ok()
        .and_then(|count| count.parse().ok())
        .unwrap_or(SEEDS)
}

// No spec statement: L-244, no item, weapon, artifact or monster of a generated level of either
// roster stands in the dark, under the 24 the player's weapon is raised to (REND-4.11)
#[test]
fn nothing_a_level_places_stands_in_the_dark() {
    use qs_map_light::{Light, Sampling};
    use qs_workbench::map_compile::PlaceLight;

    let placed = |name: &str| {
        ["item_", "weapon_", "monster_", "wp_", "art_"]
            .iter()
            .any(|prefix| name.starts_with(prefix))
    };
    let textures: Vec<String> = ID_TEXTURES.iter().map(|name| (*name).to_owned()).collect();
    for roster in [Roster::Quake, Roster::Hexen2] {
        for seed in 0..seeds() {
            for size in [Size::Small, Size::Medium, Size::Large] {
                let level = Request {
                    seed,
                    size,
                    textures: &textures,
                    classes: &Classes::Any,
                    name: "random",
                    roster,
                }
                .generate()
                .unwrap();
                let compiled = qs_map_bsp::Compiler::default()
                    .compile(&level.map.to_bytes(), None)
                    .unwrap();
                let lit = Light::new(Sampling::Fast).run(&compiled.bsp).unwrap();
                let bsp = Bsp::read(&lit.bsp, BspLoader::default()).unwrap();
                let start = level.rooms[0].stand.to_f32();
                let (_, dark) = PlaceLight::around(&bsp, start, &placed).unwrap();
                assert!(dark.is_empty(), "{roster:?} seed {seed} {size:?}: {dark:?}");
            }
        }
    }
}

// No spec statement: L-258, a generated Hexen II level's exit is a way on, as in Raven's levels:
// a trigger a doorway's size, thin, across a passage that leaves the exit's room, which the
// player reaches from the start; the level is sealed and every room walked to
#[test]
fn a_hexen2_levels_exit_is_a_doorway_across_a_passage() {
    use qs_map_gen::playable::ExitReach;

    let textures: Vec<String> = ID_TEXTURES.iter().map(|name| (*name).to_owned()).collect();
    for seed in 0..seeds() {
        for size in [Size::Small, Size::Medium, Size::Large] {
            let what = format!("hexen2 seed {seed} {size:?}");
            let level = Request {
                seed,
                size,
                textures: &textures,
                classes: &Classes::Any,
                name: "random",
                roster: Roster::Hexen2,
            }
            .generate()
            .unwrap();
            check(&level, &what);
            let [exit] = level
                .map
                .entities
                .iter()
                .filter(|entity| entity.classname() == Some(b"trigger_changelevel".as_slice()))
                .collect::<Vec<_>>()[..]
            else {
                panic!("{what}: not one exit");
            };
            let points: Vec<DVec3> = exit.brushes().flat_map(qs_map::Brush::vertices).collect();
            let (min, max) = points.iter().fold(
                (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN)),
                |(min, max), &p| (min.min(p), max.max(p)),
            );
            let size_of = max - min;
            let [dx, dy, high] = size_of.get();
            let (thin, wide) = (dx.min(dy), dx.max(dy));
            // Raven's: 6 to 14 deep, about 126 wide, 102 to 134 high.
            assert!((6.0..=14.0).contains(&thin), "{what}: {thin} deep");
            assert!((96.0..=128.0).contains(&wide), "{what}: {wide} wide");
            assert!((102.0..=134.0).contains(&high), "{what}: {high} high");
            let compiled = qs_map_bsp::Compiler::default()
                .compile(&level.map.to_bytes(), None)
                .unwrap();
            let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
            let hulls = HullSet::new(&bsp);
            let heads = bsp.models[0].headnode;
            let drawn = hulls.hull(0, &heads);
            let contents = |at: DVec3| drawn.point_contents(heads[0], at.to_f32()).unwrap();
            let middle = (min + max) * 0.5;
            // Across the passage: open where it stands, rock just past each of its ends.
            let across = if dx < dy {
                DVec3::new(0.0, wide / 2.0 + 8.0, 0.0)
            } else {
                DVec3::new(wide / 2.0 + 8.0, 0.0, 0.0)
            };
            assert_ne!(contents(middle), SOLID, "{what}: the exit is in rock");
            // The passage goes on past it, more than a player's width, so it is seen as a way on.
            let along = if dx < dy {
                DVec3::new(40.0, 0.0, 0.0)
            } else {
                DVec3::new(0.0, 40.0, 0.0)
            };
            for past in [middle + along, middle - along] {
                assert_ne!(contents(past), SOLID, "{what}: the way out is a stub");
            }
            assert_eq!(
                contents(middle + across),
                SOLID,
                "{what}: open beside the exit"
            );
            assert_eq!(
                contents(middle - across),
                SOLID,
                "{what}: open beside the exit"
            );
            let found = Ground::new(&bsp, Moves::Generator, Skill::Normal)
                .unwrap()
                .playability(Some)
                .unwrap();
            assert_eq!(
                found.exit,
                ExitReach::Reached,
                "{what}: the exit is not reached"
            );
        }
    }
}

// No spec statement: L-48, a generated level painted from id's textures compiles sealed, and a
// player who walks reaches every room and the exit from the start
#[test]
fn levels_of_ids_textures_are_sealed_and_walked() {
    check_all(0..seeds(), ID_TEXTURES);
}

// No spec statement: L-48, the same of a level painted from LibreQuake's textures
#[test]
fn levels_of_librequakes_textures_are_sealed_and_walked() {
    let seeds = seeds();
    check_all(seeds..seeds * 2, LIBREQUAKE_TEXTURES);
}

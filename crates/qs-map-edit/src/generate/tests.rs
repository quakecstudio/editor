// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "test code: a failed unwrap, index or panic is the test's failure"
)]

use std::path::PathBuf;

use qs_bsp::BspFormat;
use qs_commands::Session;
use qs_vfs::testing::hexen2_demo_pak;
use serde_json::json;

use std::time::Duration;

use qs_map_gen::playable::Trap;
use qs_map_gen::{Classes, Level, LockKind, Request, Roster, Size};

use super::{FaceBudget, MAP_GENERATE, SEEDS_TRIED, checked_level, seed_at};

/// Quake's budget of faces seen, and one no level is over, for the tests of traps alone.
const QUAKE: FaceBudget = FaceBudget::of(BspFormat::Quake);
const UNBOUNDED: FaceBudget = FaceBudget(usize::MAX);
use crate::MapEditError;
use crate::testing::{MapContext, TestGame, TestPlayed, TestProject, hexen2_level_bsp, level_bsp};
use crate::{ClassInfo, GameFolders, MAP_ENTITY, MAP_ISSUES};

/// A project in a folder of its own, whose code defines `classes`, and a Quake game one of
/// whose levels holds `textures`.
fn project(name: &str, classes: &[&str], textures: &[&str]) -> (PathBuf, Session<MapContext>) {
    project_of((Roster::Quake, BspFormat::Quake), name, classes, textures)
}

/// [`project`] for the game of `roster`, whose levels are read in the format `maps`: Quake's
/// levels in `id1`, Hexen II's in the demo's pak in `data1` and in its BSP format.
fn project_of(
    (roster, maps): (Roster, BspFormat),
    name: &str,
    classes: &[&str],
    textures: &[&str],
) -> (PathBuf, Session<MapContext>) {
    let dir = std::env::temp_dir().join(format!("qs-wb-generate-{name}-{}", std::process::id()));
    let _gone = std::fs::remove_dir_all(&dir);
    let game = dir.join("game");
    match roster {
        Roster::Quake => {
            std::fs::create_dir_all(game.join("id1/maps")).unwrap();
            if !textures.is_empty() {
                std::fs::write(game.join("id1/maps/e1.bsp"), level_bsp(textures)).unwrap();
            }
        }
        // Hexen II's search path opens only over one of Raven's paks (H2-8.5): the demo's,
        // its level inside.
        Roster::Hexen2 => {
            std::fs::create_dir_all(game.join("data1")).unwrap();
            let level = [("maps/e1.bsp", hexen2_level_bsp(textures))];
            let held = if textures.is_empty() {
                &[][..]
            } else {
                &level[..]
            };
            std::fs::write(game.join("data1/pak0.pak"), hexen2_demo_pak(held)).unwrap();
        }
    }
    let root = dir.join("mod");
    std::fs::create_dir_all(&root).unwrap();
    let class = |name: &&str| ClassInfo {
        name: (*name).to_owned(),
        found: "documented".to_owned(),
        shape: "point".to_owned(),
        color: None,
        size: None,
        model: None,
        shift: None,
        placement: crate::Placement::Live,
        doc: Vec::new(),
        keys: Vec::new(),
        spawnflags: Vec::new(),
    };
    let context = MapContext {
        project: TestProject {
            game: TestPlayed { maps, roster },
            root: Some(root.clone()),
            classes: classes.iter().map(class).collect(),
            ..TestProject::default()
        },
        game: Some(TestGame {
            folders: GameFolders {
                base: Some(game),
                chosen: None,
                ..GameFolders::default()
            },
            ..TestGame::default()
        }),
        ..MapContext::default()
    };
    (root, context.into_session())
}

/// The classnames of the open map's entities.
fn classnames(session: &Session<MapContext>) -> Vec<String> {
    let map = session.context().map().unwrap();
    map.file()
        .entities
        .iter()
        .map(|entity| String::from_utf8_lossy(entity.classname().unwrap()).into_owned())
        .collect()
}

// No spec statement: L-48, `map.generate` writes the level into the project and opens it, its exit leading back to it; one seed is one level, and a file there already is kept
#[test]
fn a_level_is_made_in_the_project_and_opened() {
    let (root, mut session) = project("made", &[], &["brick", "stone", "wood", "*lava1", "sky1"]);
    let made = session
        .execute(MAP_GENERATE, json!({ "seed": 5, "size": "small" }))
        .unwrap();
    // Joined part by part, as the command joins it: a path is compared as it is written.
    let path = root.join("maps").join("random_small_5.map");
    assert_eq!(made["path"], json!(path));
    assert_eq!(made["seed"], 5);
    assert_eq!(made["theme"], "plain");
    // The five rooms of a small level's path, and those off it.
    assert!(made["rooms"].as_array().unwrap().len() > 5);
    assert_eq!(made["locks"].as_array().unwrap().len(), 1);
    assert!(made["monsters"].as_u64().unwrap() > 0);
    // It is the open map, and the file is what is open.
    let open = session.context().map().unwrap();
    assert_eq!(open.path(), path);
    assert_eq!(std::fs::read(&path).unwrap(), open.file().to_bytes());
    assert_eq!(made["entities"], json!(open.file().entities.len()));
    let names = classnames(&session);
    assert_eq!(names[0], "worldspawn");
    for needed in ["info_player_start", "trigger_changelevel", "light"] {
        assert!(names.iter().any(|name| name == needed), "{needed}");
    }
    // Its exit leads back to it.
    let exit = names
        .iter()
        .position(|n| n == "trigger_changelevel")
        .unwrap();
    let read = session
        .execute(MAP_ENTITY, json!({ "entity": exit }))
        .unwrap();
    assert!(read.to_string().contains("random_small_5"), "{read}");
    // Quake's title is the world's `message` (MAP-6.5).
    let world = &session.context().map().unwrap().file().entities[0];
    assert_eq!(world.value(b"message"), Some(&b"Random level 5"[..]));

    // The same seed again is the same file, which is there already.
    let again = session.execute(MAP_GENERATE, json!({ "seed": 5, "size": "small" }));
    assert!(again.unwrap_err().to_string().ends_with("is there already"));
    // At a path of its own it is the same level.
    session
        .execute(
            MAP_GENERATE,
            json!({ "seed": 5, "size": "small", "path": "maps/again.map" }),
        )
        .unwrap();
    let first = std::fs::read_to_string(&path).unwrap();
    let second = std::fs::read_to_string(root.join("maps/again.map")).unwrap();
    assert_eq!(first.replace("random_small_5", "again"), second);
}

// No spec statement: L-233, the default name holds the size and the seed, so one seed of two
// sizes makes two levels
#[test]
fn one_seed_of_two_sizes_makes_two_levels() {
    let (root, mut session) = project("sizes", &[], &["brick"]);
    for size in ["small", "medium"] {
        let made = session
            .execute(MAP_GENERATE, json!({ "seed": 1000, "size": size }))
            .unwrap();
        let path = root.join("maps").join(format!("random_{size}_1000.map"));
        assert_eq!(made["path"], json!(path));
        assert!(path.exists(), "{size}");
    }
}

// No spec statement: L-48, with no seed one is drawn, and the level is named for it and of medium size
#[test]
fn a_seed_is_drawn_when_none_is_given() {
    let (root, mut session) = project("drawn", &[], &["brick"]);
    let made = session.execute(MAP_GENERATE, json!({})).unwrap();
    // The map is named for the seed drawn; its level may be a later seed's, when the drawn
    // seed's level gives way (L-77, L-244).
    let seed = made["seed"].as_u64().unwrap();
    let path = made["path"].as_str().unwrap();
    let named: u64 = path
        .strip_prefix(root.join("maps").join("random_medium_").to_str().unwrap())
        .and_then(|rest| rest.strip_suffix(".map"))
        .unwrap()
        .parse()
        .unwrap();
    assert!(
        (named..named + SEEDS_TRIED).contains(&seed),
        "{path}: {seed}"
    );
    assert!(made["rooms"].as_array().unwrap().len() > 8);
    assert!(made["floors"].as_u64().unwrap() >= 2);
}

// No spec statement: L-48, a project whose code defines the world gets only the classes it
// defines, which may be none of a level's; one whose classes cannot be read gets id's; L-240,
// the answer lists each class placed that the code does not define
#[test]
fn only_the_projects_classes_are_placed() {
    let always = [
        "worldspawn",
        "info_player_start",
        "trigger_changelevel",
        "light",
    ];
    let (_, mut session) = project(
        "classes",
        &["worldspawn", "monster_dog", "item_shells"],
        &["brick", "stone"],
    );
    let made = session
        .execute(MAP_GENERATE, json!({ "seed": 2, "size": "large" }))
        .unwrap();
    let names = classnames(&session);
    assert!(names.iter().any(|name| name == "monster_dog"));
    // L-240: what the level holds and the code does not define is listed.
    assert_eq!(
        made["undefined"],
        json!(["info_player_start", "light", "trigger_changelevel"])
    );
    for name in names {
        let named = ["monster_dog", "item_shells"];
        assert!(
            always.contains(&name.as_str()) || named.contains(&name.as_str()),
            "{name}"
        );
    }

    // A game of its own, with none of id's classes: no monster, door or key is put in it.
    let (_, mut session) = project("own", &["worldspawn", "monster_mine"], &["brick"]);
    let made = session
        .execute(MAP_GENERATE, json!({ "seed": 2, "size": "large" }))
        .unwrap();
    assert_eq!(
        (made["monsters"].as_u64(), made["locked"].as_bool()),
        (Some(0), Some(false))
    );
    for name in classnames(&session) {
        assert!(always.contains(&name.as_str()), "{name}");
    }

    // No world defined: the classes cannot be read, and id's are placed, each listed as
    // undefined (L-240).
    let (_, mut session) = project("unread", &["monster_mine"], &["brick"]);
    let made = session
        .execute(MAP_GENERATE, json!({ "seed": 2, "size": "large" }))
        .unwrap();
    let names = classnames(&session);
    assert!(names.iter().any(|name| name.starts_with("monster_")));
    assert!(names.iter().all(|name| name != "monster_mine"));
    let undefined: Vec<&str> = made["undefined"]
        .as_array()
        .unwrap()
        .iter()
        .map(|name| name.as_str().unwrap())
        .collect();
    for name in &names {
        assert!(undefined.contains(&name.as_str()), "{name}");
    }
}

// spec H2-30.1: a Hexen II game's levels are read on its own search path, `data1`, and in its
// BSP format, so a level is made of the textures they hold
// spec H2-30.6: a project whose classes cannot be read is filled with Hexen II's for Hexen II
#[test]
fn a_hexen2_level_is_made_of_hexen2_textures_and_classes() {
    let hexen2 = (Roster::Hexen2, BspFormat::Hexen2);
    let (_, mut session) = project_of(hexen2, "hexen2", &[], &["rtex001", "rtex002"]);
    let made = session
        .execute(MAP_GENERATE, json!({ "seed": 3, "size": "large" }))
        .unwrap();
    assert!(made["monsters"].as_u64().unwrap() > 0);
    // L-240: a project with no code, as a new empty one, defines none of them: each is listed.
    let undefined = made["undefined"].as_array().unwrap();
    assert!(
        undefined
            .iter()
            .any(|name| name.as_str().unwrap().starts_with("monster_")),
        "{undefined:?}"
    );
    let wanted: Vec<&str> = Classes::wanted(Roster::Hexen2).collect();
    let always = [
        "worldspawn",
        "info_player_start",
        "trigger_changelevel",
        "light",
    ];
    for name in classnames(&session) {
        assert!(
            always.contains(&name.as_str()) || wanted.contains(&name.as_str()),
            "{name}"
        );
    }
    let map = session.context().map().unwrap();
    let text = String::from_utf8(map.file().to_bytes()).unwrap();
    assert!(text.contains("rtex001"), "the level's textures");
    // spec H2-13.5: Hexen II shows the world's `netname` as the title, its `message` being a
    // line of strings.txt by number
    let world = &map.file().entities[0];
    assert_eq!(world.value(b"netname"), Some(&b"Random level 3"[..]));
    assert_eq!(world.value(b"message"), None);

    // The same folder read as Quake's has no `id1` and finds no texture.
    let as_quake = (Roster::Hexen2, BspFormat::Quake);
    let (_, mut session) = project_of(as_quake, "hexen2-quake", &[], &["brick"]);
    assert!(session.execute(MAP_GENERATE, json!({ "seed": 3 })).is_err());
}

// No spec statement: L-48, a level of each size has no issue `map.issues` finds
#[test]
fn a_generated_level_has_no_issue() {
    let (_, mut session) = project("issues", &[], &["brick", "stone", "*lava1", "sky1"]);
    for (seed, size) in [(1, "small"), (2, "medium"), (3, "large")] {
        session
            .execute(MAP_GENERATE, json!({ "seed": seed, "size": size }))
            .unwrap();
        let found = session.execute(MAP_ISSUES, json!({})).unwrap();
        assert_eq!(found["issues"], json!([]), "seed {seed} {size}");
    }
}

// No spec statement: L-48, the seed drawn for a time is its seconds mixed with the fraction
// of its second: two times a moment apart draw two seeds, and one time always the same
#[test]
fn a_seed_is_drawn_from_the_time() {
    let at = |secs: u64, nanos: u32| seed_at(Duration::new(secs, nanos));
    assert_eq!(at(0, 0), 0);
    assert_eq!(at(1_800_000_000, 0), 1_800_000_000);
    assert_eq!(at(1_800_000_000, 5), at(1_800_000_000, 5));
    assert_ne!(at(1_800_000_000, 5), at(1_800_000_000, 6));
    assert_ne!(at(1_800_000_000, 5), at(1_800_000_001, 5));
}

// No spec statement: L-48, no level is made with no game, with no texture in the game's
// levels, with no project open, or outside the project
#[test]
fn no_level_is_made_without_a_project_or_a_texture() {
    // A game whose levels hold no texture.
    let (root, mut session) = project("bare", &[], &[]);
    let error = session
        .execute(MAP_GENERATE, json!({ "seed": 1 }))
        .unwrap_err()
        .to_string();
    assert!(error.contains("no texture to paint a wall with"), "{error}");
    assert!(!root.join("maps").exists());

    // No game at all, as on the command line: it says that, not that textures are missing.
    let mut session = MapContext::in_project(&root);
    let error = session
        .execute(MAP_GENERATE, json!({ "seed": 1 }))
        .unwrap_err()
        .to_string();
    assert!(error.contains("no game was found"), "{error}");
    assert!(!root.join("maps").exists());

    let error = MapContext::session()
        .execute(MAP_GENERATE, json!({ "seed": 1 }))
        .unwrap_err()
        .to_string();
    assert!(
        error.ends_with("needs an open project: open a folder or create a new project (project.open, project.new)"),
        "{error}"
    );

    // A path outside the project is refused, as `map.new` refuses it.
    let outside = std::env::temp_dir().join("qs-wb-generate-outside.map");
    let (_, mut session) = project("outside", &[], &["brick"]);
    let error = session
        .execute(MAP_GENERATE, json!({ "seed": 1, "path": outside }))
        .unwrap_err()
        .to_string();
    assert!(
        error.ends_with("a new map is a .map file in the project"),
        "{error}"
    );
}

/// The level of `seed`, of the small size, which compiles fastest, from any class and a
/// handful of textures.
fn level_of(seed: u64) -> Level {
    let textures: Vec<String> = ["wall", "floor", "ceiling", "trim", "door", "trigger"]
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    Request {
        seed,
        size: Size::Small,
        textures: &textures,
        classes: &Classes::Any,
        roster: Roster::Quake,
        name: "random",
    }
    .generate()
    .unwrap()
}

/// The first seed, from 0, whose level has a lock of `kind`.
fn seed_with(kind: LockKind) -> u64 {
    (0..64)
        .find(|&seed| level_of(seed).report.locks.contains(&kind))
        .unwrap()
}

/// `level` without its silver key: its exit is behind the key's door.
fn without_key(mut level: Level) -> Level {
    level
        .map
        .entities
        .retain(|entity| entity.classname() != Some(b"item_key1".as_slice()));
    level
}

// No spec statement: L-77, a generated level the playability check finds no trap in keeps the
// seed asked for
#[test]
fn a_level_with_no_trap_keeps_its_seed() {
    let seed = seed_with(LockKind::SilverKey);
    let (made, _) =
        checked_level((seed, BspFormat::Quake, UNBOUNDED), |at| Ok(level_of(at))).unwrap();
    assert_eq!(made, seed);
}

// No spec statement: L-77, a generated level the check finds a trap in gives way to the level
// of the next seed
#[test]
fn a_level_with_a_trap_gives_way_to_the_next_seed() {
    let seed = seed_with(LockKind::SilverKey);
    let (made, _) = checked_level((seed, BspFormat::Quake, UNBOUNDED), |at| {
        Ok(if at == seed {
            without_key(level_of(at))
        } else {
            level_of(at)
        })
    })
    .unwrap();
    assert_eq!(made, seed + 1);
}

// No spec statement: L-77, when the level of every seed tried holds a trap no level is made,
// and the error names the seed asked for and the trap
#[test]
fn no_level_is_made_when_every_seed_holds_a_trap() {
    let seed = seed_with(LockKind::SilverKey);
    let mut tried = 0;
    let made = checked_level((seed, BspFormat::Quake, UNBOUNDED), |_| {
        tried += 1;
        Ok(without_key(level_of(seed)))
    });
    assert_eq!(tried, SEEDS_TRIED);
    let Err(MapEditError::Trapped { seed: asked, trap }) = made else {
        panic!("{:?}", made.map(|(seed, _)| seed));
    };
    assert_eq!((asked, trap), (seed, Trap::NoExit));
}

// No spec statement: L-244, a generated level within id1's faces seen keeps to Quake's budget,
// and one over a budget gives way to the next seed's; when every seed is over, the first
// with no trap is taken
#[test]
fn a_level_over_its_face_budget_gives_way() {
    let seed = seed_with(LockKind::SilverKey);
    let mut tried = 0;
    let (made, _) = checked_level((seed, BspFormat::Quake, FaceBudget(0)), |at| {
        tried += 1;
        Ok(level_of(at))
    })
    .unwrap();
    assert_eq!((made, tried), (seed, SEEDS_TRIED));
    let level = level_of(seed);
    let compiled = qs_map_bsp::Compiler::default()
        .compile(&level.map.to_bytes(), None)
        .unwrap();
    assert!(QUAKE.kept(&level, &compiled, BspFormat::Quake));
    assert!(!FaceBudget(0).kept(&level, &compiled, BspFormat::Quake));
}

// No spec statement: L-244, a level with no trap found over the face budget is still made when
// a later seed's level cannot be made, and with none found the error is returned
#[test]
fn a_later_seeds_error_keeps_a_level_over_its_budget() {
    let seed = seed_with(LockKind::SilverKey);
    let (made, _) = checked_level((seed, BspFormat::Quake, FaceBudget(0)), |at| {
        if at == seed {
            Ok(level_of(at))
        } else {
            Err(MapEditError::NoMap)
        }
    })
    .unwrap();
    assert_eq!(made, seed);
    let failed = checked_level((seed, BspFormat::Quake, FaceBudget(0)), |_| {
        Err(MapEditError::NoMap)
    });
    assert!(matches!(failed, Err(MapEditError::NoMap)));
}

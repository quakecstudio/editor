// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use super::{EntitySchema, FieldValue, MapDiagnosticKind, distance};
use qc_progs::Game;
use qc_sema::{Db, FileId, ModuleInput};
use qs_map::MapFile;

/// A module as id's `defs.qc` declares its fields, with spawn functions that read them.
const SOURCE: &str = "entity self; entity world; float time;\n\
    .string classname, model, target, targetname, killtarget, message, wad, netname;\n\
    .float spawnflags, wait, speed, health, style, light_lev; .vector angles, origin;\n\
    .void() think, use; .entity enemy; .float() th_pain; ..float aimed;\n\
    void() worldspawn = {};\n\
    /*QUAKED func_door (0 .5 .8) ?\n*/\n\
    void() func_door = { if (!self.speed) self.speed = 100; if (!self.wait) self.wait = 1; };\n\
    /*QUAKED light (0 1 0) (-8 -8 -8) (8 8 8)\n*/\n\
    void() light = { self.style = self.light_lev; };\n\
    /*QUAKED trigger_once (.5 .5 .5) ?\n*/\n\
    void() trigger_once = { self.think = self.use; };\n\
    /*QUAKED puzzle_piece (1 .5 0) (-8 -8 -44) (8 8 20)\n*/\n\
    void() puzzle_piece = { self.message = self.netname; };\n\
    entity(entity start, .string fld, string match) find = #18;\n\
    /*QUAKED func_train (0 .5 .8) ?\n*/\n\
    void() func_train = { local entity t;\n\
        t = find (world, targetname, self.netname); self.message = self.netname; };\n\
    void() lift_done = { local entity t; t = find (world, targetname, self.netname); };\n\
    void(void() after) lift_move = { self.think = after; };\n\
    /*QUAKED func_lift (0 .5 .8) ?\n*/\n\
    void() func_lift = { self.message = self.netname; lift_move (lift_done); };\n\
    /*QUAKED func_sign (0 .5 .8) ?\n*/\n\
    void() func_sign = { self.message = self.target; self.message = self.killtarget; };\n\
    void() SUB_UseTargets = { local entity t;\n\
        t = find (world, targetname, self.target); t = find (t, targetname, self.killtarget); };\n";

fn schema() -> EntitySchema {
    schema_in(qc_syntax::Dialect::Vanilla)
}

/// The schema of [`SOURCE`] compiled in `dialect`.
fn schema_in(dialect: qc_syntax::Dialect) -> EntitySchema {
    let mut db = Db::new();
    db.set_dialect(dialect);
    db.set_file(FileId::new(0), "defs.qc".into(), SOURCE.as_bytes().to_vec());
    let mut input = ModuleInput::default();
    input.compiled.push(FileId::new(0));
    EntitySchema::of_module(&mut db, &input)
}

/// The diagnostics of `map`, each as its entity, line and kind.
fn check(map: &str) -> Vec<(usize, u32, MapDiagnosticKind)> {
    let file = qs_map::MapFile::parse(map.as_bytes()).unwrap();
    schema()
        .check(&file)
        .into_iter()
        .map(|d| (d.entity.get(), d.line, d.kind))
        .collect()
}

const WORLD: &str = "{\n\"classname\" \"worldspawn\"\n\"wad\" \"gfx/base.wad\"\n}\n";

// spec MAP-8.1: an entity with no classname, or one naming no function, is reported, with the
// closest function within two edits
#[test]
fn an_unknown_class_is_reported_with_the_closest_function() {
    let map = format!(
        "{WORLD}{{\n\"classname\" \"func_dor\"\n}}\n{{\n\"origin\" \"0 0 0\"\n}}\n\
         {{\n\"classname\" \"monster_nothing_like_it\"\n}}\n{{\n\"classname\" \"light\"\n}}\n"
    );
    assert_eq!(
        check(&map),
        [
            (
                1,
                6,
                MapDiagnosticKind::UnknownClass {
                    classname: "func_dor".to_owned(),
                    suggestion: Some("func_door".to_owned()),
                }
            ),
            (2, 8, MapDiagnosticKind::NoClassname),
            (
                3,
                12,
                MapDiagnosticKind::UnknownClass {
                    classname: "monster_nothing_like_it".to_owned(),
                    suggestion: None,
                }
            ),
        ]
    );
}

// spec MAP-8.12: a class whose brushes the compiler puts in the world is not reported, in any case,
// though no function has its name; another unknown brush class still is
#[test]
fn a_class_the_compiler_puts_in_the_world_is_not_reported() {
    for classname in ["func_group", "func_detail", "FUNC_Detail_Wall"] {
        let map = format!("{WORLD}{{\n\"classname\" \"{classname}\"\n}}\n");
        assert_eq!(check(&map), [], "{classname}");
    }
    let map = format!("{WORLD}{{\n\"classname\" \"func_groups\"\n}}\n");
    assert_eq!(check(&map).len(), 1);
}

// spec MAP-8.13: Hexen II's engine reads a level's song and CD track itself, in any case, so neither is
// reported for a map that it plays; Quake's ignores both
#[test]
fn the_keys_an_engine_reads_itself_are_not_reported() {
    let map = "{\n\"classname\" \"worldspawn\"\n\"MIDI\" \"casa1\"\n\"cd\" \"2\"\n}\n";
    let file = MapFile::parse(map.as_bytes()).unwrap();
    let found = |game| schema().played_by(game).check(&file).len();
    assert_eq!(found(Game::Hexen2), 0);
    assert_eq!(found(Game::Quake), 2);
}

// spec MAP-8.15: the world's `netname` is a Hexen II level's title, not the name of an entity to fire,
// though the code finds entities by the `netname` of others; another entity's still is one
#[test]
fn a_hexen2_levels_title_names_no_target() {
    let missing = |game, map: &str| {
        let file = MapFile::parse(map.as_bytes()).unwrap();
        let found = schema().played_by(game).check(&file).into_iter();
        found
            .filter(|found| matches!(found.kind, MapDiagnosticKind::NoTarget { .. }))
            .count()
    };
    let world = "{\n\"classname\" \"worldspawn\"\n\"netname\" \"The Crypt\"\n}\n";
    assert_eq!(missing(Game::Hexen2, world), 0);
    assert_eq!(missing(Game::Quake, world), 1);
    let train = "{\n\"classname\" \"func_train\"\n\"netname\" \"stop\"\n}\n";
    assert_eq!(missing(Game::Hexen2, &[world, train].concat()), 1);
}

// spec MAP-8.2: a misspelled key is reported with the closest field, one the class reads
// first; _ keys, wad and mapversion, angle and light (read as angles and light_lev) and
// vector components are not reported
#[test]
fn a_misspelled_key_is_reported_with_a_fix() {
    let map = format!(
        "{WORLD}{{\n\"classname\" \"func_door\"\n\"sped\" \"50\"\n\"wiat\" \"2\"\n\
         \"_minlight\" \"5\"\n\"angle\" \"90\"\n\"origin_x\" \"4\"\n\"mapversion\" \"220\"\n}}\n\
         {{\n\"classname\" \"light\"\n\"light\" \"200\"\n\"zzzz\" \"1\"\n}}\n"
    );
    let found = check(&map);
    let keys: Vec<_> = found
        .iter()
        .filter_map(|(_, line, kind)| match kind {
            MapDiagnosticKind::UnknownKey { key, suggestion } => {
                Some((*line, key.as_str(), suggestion.as_deref()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        keys,
        [
            (7, "sped", Some("speed")),
            (8, "wiat", Some("wait")),
            (17, "zzzz", None)
        ],
        "{found:?}"
    );
}

// spec MAP-8.2: at one distance, the field the entity's class reads is the suggestion: `wiat`
// is two edits from both `wad` and `wait`, and func_door reads `wait`
#[test]
fn a_key_the_class_reads_is_suggested_first() {
    let map = format!("{WORLD}{{\n\"classname\" \"func_door\"\n\"wiat\" \"1\"\n}}\n");
    let found = check(&map);
    assert!(
        found.iter().any(|(_, _, kind)| *kind
            == MapDiagnosticKind::UnknownKey {
                key: "wiat".to_owned(),
                suggestion: Some("wait".to_owned())
            }),
        "{found:?}"
    );
}

// spec MAP-8.3: a value its field's type cannot read is reported: a float that is no number, a
// vector that is not three numbers, an entity that is no whole number
// spec MAP-8.4: a function or field value naming nothing is reported
#[test]
fn a_value_of_the_wrong_type_is_reported() {
    let map = format!(
        "{WORLD}{{\n\"classname\" \"func_door\"\n\"speed\" \"fast\"\n\"wait\" \"-1.5\"\n\
         \"origin\" \"1 2\"\n\"angles\" \"0 90 0\"\n\"enemy\" \"x\"\n\"think\" \"nothing\"\n\
         \"use\" \"func_door\"\n\"aimed\" \"speed\"\n\"angle\" \"inf\"\n}}\n"
    );
    let bad: Vec<_> = check(&map)
        .into_iter()
        .filter_map(|(_, _, kind)| match kind {
            MapDiagnosticKind::BadValue { key, expected, .. } => Some((key, expected)),
            _ => None,
        })
        .collect();
    assert_eq!(
        bad,
        [
            ("speed".to_owned(), FieldValue::Float),
            ("origin".to_owned(), FieldValue::Vector),
            ("enemy".to_owned(), FieldValue::Entity),
            ("think".to_owned(), FieldValue::Function),
            ("angle".to_owned(), FieldValue::Float),
        ]
    );
    let map = format!("{WORLD}{{\n\"classname\" \"func_door\"\n\"aimed\" \"nofield\"\n}}\n");
    assert!(check(&map).iter().any(|(_, _, kind)| matches!(
        kind,
        MapDiagnosticKind::BadValue {
            expected: FieldValue::Field,
            ..
        }
    )));
}

// spec MAP-8.9: a key that names entities to fire on one class is not reported on a class whose
// code reads it for something else, as a Hexen II puzzle_piece reads the name it is shown by
#[test]
fn a_key_a_class_reads_for_something_else_names_no_target() {
    let of_class = |class: &str| {
        check(&format!(
            "{WORLD}{{\n\"classname\" \"{class}\"\n\"netname\" \"Sphere of Order\"\n}}\n"
        ))
    };
    assert_eq!(of_class("puzzle_piece"), []);
    let reported = MapDiagnosticKind::NoTarget {
        key: "netname".to_owned(),
        name: "Sphere of Order".to_owned(),
    };
    for class in ["func_train", "func_door", "func_lift"] {
        assert_eq!(of_class(class), [(1, 7, reported.clone())], "{class}");
    }
}

// spec MAP-8.9: a target that names nothing is reported on a class whose code reads it for something
// else too
#[test]
fn a_target_that_names_nothing_is_reported_on_every_class() {
    for key in ["target", "killtarget"] {
        let map = format!("{WORLD}{{\n\"classname\" \"func_sign\"\n\"{key}\" \"gone\"\n}}\n");
        let (key, name) = (key.to_owned(), "gone".to_owned());
        assert_eq!(
            check(&map),
            [(1, 7, MapDiagnosticKind::NoTarget { key, name })]
        );
    }
}

// spec MAP-8.9: a key the code fires entities by that names no targetname is reported, and a
// targetname no such key names; a button's target that is a door's targetname leaves nothing
// on the door, in the FTEQCC dialect as in the vanilla one (L-41: LibreQuake's doors were all
// reported, since its dialect passes find's arguments another way)
#[test]
fn dangling_targets_and_targetnames_are_reported() {
    let map = format!(
        "{WORLD}{{\n\"classname\" \"trigger_once\"\n\"target\" \"door1\"\n\"killtarget\" \"gone\"\n}}\n\
         {{\n\"classname\" \"func_door\"\n\"targetname\" \"door1\"\n}}\n\
         {{\n\"classname\" \"func_door\"\n\"targetname\" \"lonely\"\n}}\n"
    );
    let file = qs_map::MapFile::parse(map.as_bytes()).unwrap();
    let in_fteqcc: Vec<_> = schema_in(qc_syntax::Dialect::Fteqcc)
        .check(&file)
        .into_iter()
        .map(|d| (d.entity.get(), d.line, d.kind))
        .collect();
    assert_eq!(in_fteqcc, check(&map));
    assert_eq!(
        check(&map),
        [
            (
                1,
                8,
                MapDiagnosticKind::NoTarget {
                    key: "killtarget".to_owned(),
                    name: "gone".to_owned()
                }
            ),
            (
                3,
                16,
                MapDiagnosticKind::Untargeted {
                    name: "lonely".to_owned()
                }
            ),
        ]
    );
}

// spec MAP-8.2: a clean map has no diagnostics
#[test]
fn a_clean_map_has_none() {
    let map = format!(
        "{WORLD}{{\n\"classname\" \"trigger_once\"\n\"target\" \"d\"\n}}\n\
         {{\n\"classname\" \"func_door\"\n\"targetname\" \"d\"\n\"speed\" \"50\"\n\
         \"origin\" \"1 2 3\"\n\"enemy\" \"1\"\n\"think\" \"func_door\"\n\"message\" \"hi\"\n}}\n"
    );
    assert_eq!(check(&map), []);
}

#[test]
fn distance_counts_edits() {
    assert_eq!(distance("", ""), 0);
    assert_eq!(distance("abc", ""), 3);
    assert_eq!(distance("", "ab"), 2);
    assert_eq!(distance("speed", "sped"), 1);
    assert_eq!(distance("wait", "wiat"), 2);
    assert_eq!(distance("kitten", "sitting"), 3);
}

// spec MAP-8.10: an empty classname is reported as stopping the map loading, not as a class
// with no spawn function
#[test]
fn an_empty_classname_is_reported_as_stopping_the_load() {
    let map = format!("{WORLD}{{\n\"classname\" \"\"\n\"origin\" \"0 0 0\"\n}}\n");
    assert_eq!(check(&map), [(1, 6, MapDiagnosticKind::EmptyClassname)]);
    assert!(
        MapDiagnosticKind::EmptyClassname
            .to_string()
            .contains("stops the game as the level loads")
    );
}

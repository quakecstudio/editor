// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use std::path::PathBuf;

use qc_project::FsLoader;
use qs_commands::{Registry, Session};
use serde_json::json;

use super::PROJECT_ENTITIES;
use crate::{Config, OPEN_PROJECT, Workbench, register};

/// A session with no project open.
fn session() -> Session<Workbench<FsLoader>> {
    let mut registry = Registry::new();
    register(&mut registry).unwrap();
    Session::new(Workbench::new(FsLoader, Config::default()), registry)
}

/// A project in a fresh directory named `name`, with one file, `a.qc`, holding `text`.
fn project(name: &str, text: &str) -> (PathBuf, Session<Workbench<FsLoader>>) {
    let dir = std::env::temp_dir().join(format!("qs-wb-entities-{name}-{}", std::process::id()));
    let _gone = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.qc"), text).unwrap();
    std::fs::write(dir.join("progs.src"), "progs.dat\na.qc\n").unwrap();
    let mut session = session();
    session
        .execute(OPEN_PROJECT, json!({ "path": dir }))
        .unwrap();
    (dir, session)
}

// spec EDICT-8.4: project.entities answers each class of the project's server QuakeC with its
// keys, defaults, comments and spawnflags, the engine's skill and deathmatch flags, by the
// values the rule tests, after the class's own except on the world, and with fgd writes the
// FGD file too (P5-03, UI-24)
#[test]
fn project_entities_lists_the_classes_and_writes_an_fgd() {
    let (dir, mut session) = project(
        "fgd",
        "entity self; .float spawnflags, wait; .string target;\n\
         /*QUAKED trigger_thing (.5 .5 .5) ? ONCE\nFires its targets.\n\"wait\" between fires\n*/\n\
         void() trigger_thing = { if (!self.wait) self.wait = 0.2; \
         if (self.spawnflags & 1) self.wait = -1; if (self.target) self.wait = 1; };\n\
         /*QUAKED worldspawn (0 0 0) ?\nThe level.\n*/\nvoid() worldspawn = {};\n",
    );
    let fgd = dir.join("thing.fgd");
    let found = session
        .execute(PROJECT_ENTITIES, json!({ "fgd": fgd }))
        .unwrap();
    let classes = found["classes"].as_array().unwrap();
    assert_eq!(classes.len(), 2, "{found}");
    assert_eq!(classes[1]["name"], "worldspawn");
    assert_eq!(
        classes[1]["spawnflags"],
        json!([]),
        "the world is never left out"
    );
    let class = &classes[0];
    assert_eq!(class["name"], "trigger_thing");
    assert_eq!(class["found"], "documented");
    assert_eq!(class["shape"], "brush");
    assert_eq!(
        class["doc"],
        json!(["Fires its targets.", "\"wait\" between fires"])
    );
    assert_eq!(
        class["keys"],
        json!([
            { "name": "target", "ty": "string", "default": null, "comment": null,
              "choices": [], "file": null },
            { "name": "wait", "ty": "float", "default": "0.2", "comment": "between fires",
              "choices": [], "file": null },
        ])
    );
    assert_eq!(
        class["spawnflags"],
        json!([
            { "value": 1, "name": "ONCE" },
            { "value": 256, "name": "Not in easy" },
            { "value": 512, "name": "Not in normal" },
            { "value": 1024, "name": "Not in hard or nightmare" },
            { "value": 2048, "name": "Not in deathmatch" },
        ])
    );
    let written = std::fs::read_to_string(&fgd).unwrap();
    assert!(
        written.starts_with("@SolidClass color(128 128 128) = trigger_thing : \"Fires"),
        "{written}"
    );
    assert!(
        written.contains("\twait(float) : \"wait\" : \"0.2\"\n"),
        "{written}"
    );
}

// No spec statement: P5-03: without fgd nothing is written; with no project open the command
// is refused, and an FGD path that cannot be written is an error
#[test]
fn project_entities_errors() {
    assert!(session().execute(PROJECT_ENTITIES, json!({})).is_err());
    let (dir, mut session) = project("errors", "void() main = { };\n");
    let found = session.execute(PROJECT_ENTITIES, json!({})).unwrap();
    assert_eq!(found["classes"], json!([]));
    assert_eq!(found["fgd"], json!(null));
    let missing = dir.join("no-such-dir").join("x.fgd");
    assert!(
        session
            .execute(PROJECT_ENTITIES, json!({ "fgd": missing }))
            .is_err()
    );
}

// spec MAP-8.14: a Hexen II project's classes list the ten flags that Hexen II's engine tests, not
// Quake's, whose 256 leaves an entity out for the Paladin there
#[test]
fn a_hexen2_class_has_hexen2s_engine_flags() {
    let (dir, mut session) = project(
        "hexen2-flags",
        "entity self;\nvoid() worldspawn = {};\n\
         /*QUAKED item_thing (1 0 0) (-8 -8 -8) (8 8 8)\n*/\nvoid() item_thing = {};\n",
    );
    std::fs::write(
        dir.join("quakec.toml"),
        "[project]\ngame = \"hexen2\"\n\n[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n",
    )
    .unwrap();
    session
        .execute(OPEN_PROJECT, json!({ "path": dir }))
        .unwrap();
    let found = session.execute(PROJECT_ENTITIES, json!({})).unwrap();
    let class = &found["classes"][0];
    assert_eq!(class["name"], "item_thing", "{found}");
    assert_eq!(
        class["spawnflags"],
        json!([
            { "value": 256, "name": "Not for the Paladin" },
            { "value": 512, "name": "Not for the Crusader" },
            { "value": 1024, "name": "Not for the Necromancer or the Demoness" },
            { "value": 2048, "name": "Not for the Assassin" },
            { "value": 4096, "name": "Not in easy" },
            { "value": 8192, "name": "Not in medium" },
            { "value": 16384, "name": "Not in hard or nightmare" },
            { "value": 32768, "name": "Not in deathmatch" },
            { "value": 65536, "name": "Not in coop" },
            { "value": 131_072, "name": "Not in single player" },
        ])
    );
}

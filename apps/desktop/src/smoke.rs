// SPDX-License-Identifier: GPL-3.0-or-later

//! The smoke test's headless IDE (L-254): the app drawn on the `egui_kittest` harness, as the
//! other tests draw it, with the user's journeys run through its own session and every menu
//! item carried out. `cargo xtask smoke` runs the same journeys on the other surfaces with a
//! game installed; these need no game, so CI runs them too (`cargo nextest run -p quakec-studio
//! smoke`).

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::arithmetic_side_effects,
    reason = "test code: a failed unwrap, index or panic is a failed test, and offsets stay small"
)]

use std::fs;
use std::path::Path;
use std::process::Command;

use egui_kittest::Harness;
use serde_json::{Value, json};

use crate::App;
use crate::menu::{self, Chosen, Item, MenuChoice};
use crate::tests::{accessible, keep_copy};

/// The file the mod journey edits, and the statement it changes there.
const FILE: &str = "world.qc";
const SPEED: &str = "self.speed = 100;";
const NEW_SPEED: &str = "self.speed = 150;";
/// The field the journey misspells, and the misspelling.
const FIELD: &str = "self.wait = 3;";
const TYPO: &str = "self.waiit = 3;";

/// Runs `id` with `params` in the app's session and draws the frames that follow.
fn run(harness: &mut Harness<'static, Option<App>>, id: &str, params: Value) -> Value {
    let app = harness.state_mut().as_mut().unwrap();
    let answer = app
        .shell
        .execute(id, params)
        .unwrap_or_else(|e| panic!("{id}: {e}"));
    harness.run();
    answer
}

/// The errors `project.check` lists.
fn errors(harness: &mut Harness<'static, Option<App>>) -> Vec<Value> {
    let listed = run(harness, "project.check", json!({}));
    listed
        .as_array()
        .into_iter()
        .flatten()
        .filter(|d| d.get("gravity").and_then(Value::as_str) == Some("error"))
        .cloned()
        .collect()
}

fn text_of(harness: &mut Harness<'static, Option<App>>, path: &Path) -> String {
    let read = run(harness, "file.read", json!({ "path": path }));
    read["text"].as_str().unwrap().to_owned()
}

/// Replaces the one `old` in `path` with `new`, through `file.replace_range`.
fn replace(harness: &mut Harness<'static, Option<App>>, path: &Path, old: &str, new: &str) {
    let text = text_of(harness, path);
    let at = text
        .find(old)
        .unwrap_or_else(|| panic!("no `{old}` in {}", path.display()));
    run(
        harness,
        "file.replace_range",
        json!({ "path": path, "start": at, "end": at + old.len(), "text": new }),
    );
}

/// A git repository of the project's own, so the journey commits there.
fn git_init(project: &Path) {
    let made = Command::new("git")
        .args(["init", "--quiet"])
        .current_dir(project)
        .status()
        .unwrap();
    assert!(made.success());
}

// No spec statement: L-254, journey 3 in the IDE: a field's value edited and saved, a
// misspelling found by the check and fixed by the offered fix, the fix undone and redone,
// the change committed with git and the project put back by its checkpoint
#[test]
fn smoke_mod_journey() {
    let project = keep_copy("smoke-mod");
    git_init(&project);
    let path = project.join(FILE);
    let mut harness = accessible();
    harness
        .state_mut()
        .as_mut()
        .unwrap()
        .shell
        .open_project(&project)
        .unwrap();
    harness.run();
    let checkpoint = run(
        &mut harness,
        "checkpoint.create",
        json!({ "label": "smoke" }),
    );
    let number = checkpoint["number"].as_u64().unwrap();

    replace(&mut harness, &path, SPEED, NEW_SPEED);
    run(&mut harness, "file.save", json!({ "path": path }));
    assert_eq!(errors(&mut harness), Vec::<Value>::new(), "after the edit");

    replace(&mut harness, &path, FIELD, TYPO);
    assert!(
        !errors(&mut harness).is_empty(),
        "the misspelling is an error"
    );
    let text = text_of(&mut harness, &path);
    let offset = text.find(TYPO).unwrap() + "self.".len();
    let place = json!({ "path": path, "offset": offset });
    let actions = run(&mut harness, "code.actions", place.clone());
    assert!(
        actions
            .as_array()
            .is_some_and(|actions| !actions.is_empty()),
        "{actions}"
    );
    run(&mut harness, "code.fix", place);
    assert_eq!(errors(&mut harness), Vec::<Value>::new(), "after the fix");
    run(&mut harness, "edit.undo", json!({}));
    assert!(
        text_of(&mut harness, &path).contains(TYPO),
        "undo brings it back"
    );
    run(&mut harness, "edit.redo", json!({}));
    assert!(
        text_of(&mut harness, &path).contains(FIELD),
        "redo fixes it again"
    );
    run(&mut harness, "file.save", json!({ "path": path }));

    run(&mut harness, "git.stage", json!({ "path": FILE }));
    run(
        &mut harness,
        "git.commit",
        json!({ "message": "Faster doors" }),
    );
    let log = run(&mut harness, "git.log", json!({ "limit": 1 }));
    assert_eq!(
        log.pointer("/0/summary").and_then(Value::as_str),
        Some("Faster doors")
    );

    run(
        &mut harness,
        "checkpoint.restore",
        json!({ "number": number }),
    );
    assert!(
        fs::read_to_string(&path).unwrap().contains(SPEED),
        "restored"
    );
}

/// What the map shows of its brushes and entities, without its path.
fn summary(harness: &mut Harness<'static, Option<App>>) -> Value {
    let mut summary = run(harness, "map.summary", json!({}));
    summary.as_object_mut().unwrap().remove("path");
    let brushes = run(harness, "map.brushes", json!({}));
    json!([summary, brushes])
}

// No spec statement: L-254, journey 4 in the IDE: a brush made, textured and moved, the move
// undone and redone, the map saved and read back the same, and compiled with no leak
#[test]
fn smoke_map_journey() {
    let project = keep_copy("smoke-map");
    let wad = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/keep/gfx/keep.wad");
    fs::create_dir_all(project.join("gfx")).unwrap();
    fs::copy(wad, project.join("gfx/keep.wad")).unwrap();
    let map = project.join("maps/keep.map");
    let mut harness = accessible();
    run(&mut harness, "project.open", json!({ "path": project }));
    run(&mut harness, "map.open", json!({ "path": map }));

    let made = run(
        &mut harness,
        "map.brush_create",
        json!({ "min": [-64, -64, 0], "max": [0, 0, 128] }),
    );
    let brush = made.pointer("/brushes/0").cloned().unwrap();
    let brushes = json!({ "entity": 0, "brushes": [brush] });
    let mut texture = brushes.clone();
    texture["texture"] = json!("wall");
    run(&mut harness, "map.brush_texture", texture);
    let before = summary(&mut harness);
    let mut moved = brushes;
    moved["by"] = json!([32, 0, 0]);
    run(&mut harness, "map.brush_move", moved);
    let after = summary(&mut harness);
    assert_ne!(before, after, "the move shows");
    run(&mut harness, "edit.undo", json!({}));
    assert_eq!(summary(&mut harness), before, "undo takes it back");
    run(&mut harness, "edit.redo", json!({}));
    assert_eq!(summary(&mut harness), after, "redo moves it again");

    run(&mut harness, "map.save", json!({}));
    run(&mut harness, "map.open", json!({ "path": map }));
    assert_eq!(summary(&mut harness), after, "read back as saved");
    let compiled = run(&mut harness, "map.compile", json!({}));
    assert_eq!(compiled["seal"], "sealed", "{compiled}");
    for problem in ["leak", "missing_textures", "missing_wads"] {
        assert!(
            compiled
                .get(problem)
                .is_none_or(|found| found.as_array().is_some_and(Vec::is_empty)),
            "{problem}: {compiled}"
        );
    }
}

/// What carrying out `item` asks of the window, as the menu bar turns it into a choice, or
/// `None` for an item that opens the system's own dialog, which a test cannot answer.
fn choice_of(item: Item) -> Option<Chosen> {
    match item {
        Item::Command(id) => Some(Chosen::Run(id)),
        Item::Choice(MenuChoice::OpenFolder) => None,
        Item::Choice(choice) => Some(Chosen::Choice(choice)),
        Item::System(system) => Some(Chosen::Edit(system)),
        Item::Separator | Item::MapViewKeys(_) => None,
    }
}

// No spec statement: L-254, every menu item is carried out once, with a project and a map
// open and the map tab showing, and none panics: each command, each of the window's own
// items (bar Open Folder, whose system dialog no test can answer) and each system item
#[test]
fn smoke_every_menu_item_is_carried_out() {
    let project = keep_copy("smoke-menus");
    let mut harness = Harness::builder()
        .with_size([1440.0, 900.0])
        .build_ui_state(
            |ui, (app, chosen): &mut (Option<App>, Vec<Chosen>)| {
                if let Some(app) = app {
                    app.frame_after(ui, std::mem::take(chosen));
                }
            },
            (None, Vec::new()),
        );
    let mut app = App::checked_on_the_frame(&harness.ctx, None).unwrap();
    app.shell.open_project(&project).unwrap();
    app.shell
        .execute("map.open", json!({ "path": project.join("maps/keep.map") }))
        .unwrap();
    harness.state_mut().0 = Some(app);
    harness.run();
    let mut carried = 0_usize;
    for spec in menu::MENUS {
        for item in spec.items {
            let Some(chosen) = choice_of(*item) else {
                continue;
            };
            harness.state_mut().1.push(chosen);
            harness.run();
            harness.run();
            carried += 1;
        }
    }
    assert!(carried > 50, "{carried} items");
}

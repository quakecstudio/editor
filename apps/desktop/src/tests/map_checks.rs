// SPDX-License-Identifier: GPL-3.0-or-later

//! Compiling the open map, checking it and reviewing its edits.

use std::fs;
use std::path::{Path, PathBuf};

use eframe::egui;
use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use qs_workbench::map::budget::{Engine, MapLimit, Used};
use serde_json::json;

use super::{accessible, keep_copy, lowest, map_text, settle_playability};
use crate::App;
use crate::strings::{Text, missing_textures, not_played};

// No spec statement: P6-20, MAP-28: Compile runs the chosen profile and says how it ended and
// how long it took, Cmd+B as the button; Show portals draws the last compile's portals;
// Restore the newest backup puts the backup in the editor
#[test]
fn a_profile_compiles_from_the_map_view() {
    let dir = keep_copy("profile");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/keep/gfx/keep.wad");
    fs::create_dir_all(dir.join("gfx")).unwrap();
    fs::copy(fixture, dir.join("gfx/keep.wad")).unwrap();
    fs::write(
        dir.join("compile-profiles.toml"),
        "[[profile]]\nname = \"Room\"\ntasks = [{ task = \"bsp\" }, \
         { task = \"vis\", speed = \"fast\" }, { task = \"light\", speed = \"fast\" }]\n",
    )
    .unwrap();
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    shell
        .execute("map.choose_profile", json!({ "profile": "Room" }))
        .unwrap();
    harness.run();
    let chosen = harness
        .state()
        .as_ref()
        .unwrap()
        .shell()
        .map_editor()
        .profiles()
        .chosen()
        .to_owned();
    assert_eq!(chosen, "Room", "chosen by a command, shown in the picker");
    harness.get_by_label(Text::MapCompileProfile.get()).click();
    settle_playability(&mut harness);
    let notice = |harness: &Harness<'static, Option<App>>| {
        harness
            .state()
            .as_ref()
            .unwrap()
            .shell()
            .map_editor()
            .profiles()
            .notice()
    };
    let said = notice(&harness).unwrap();
    assert!(said.starts_with("Room: done in "), "{said}");
    assert!(dir.join("maps/keep.prt").exists());
    harness.get_by_label(Text::MapShowPortals.get()).click();
    harness.run();
    let shown = |harness: &Harness<'static, Option<App>>| {
        harness
            .state()
            .as_ref()
            .unwrap()
            .shell()
            .map_editor()
            .profiles()
            .shows_portals()
    };
    // The keep is one room: one leaf, and no portal between leaves to draw.
    assert!(shown(&harness), "the portals are shown");
    harness.get_by_label(Text::MapShowPortals.get()).click();
    harness.run();
    assert!(!shown(&harness));
    // A backup of an edit, then the edit taken back: restoring brings it back.
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute(
            "map.set_key",
            json!({ "entity": 0, "key": "message", "value": "backed up" }),
        )
        .unwrap();
    shell.execute("map.backup", json!({})).unwrap();
    shell.execute("edit.undo", json!({})).unwrap();
    harness.run();
    assert!(!map_text(&harness).contains("backed up"));
    harness.get_by_label(Text::MapRestoreBackup.get()).click();
    harness.run();
    assert!(map_text(&harness).contains("backed up"));
    // A profile that stops says where and why.
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("map.choose_profile", json!({ "profile": "Full" }))
        .unwrap();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::B);
    harness.run();
    let said = notice(&harness).unwrap();
    assert!(said.starts_with("Full: stopped at launch after "), "{said}");
}

// No spec statement: P6-21, MAP-29: map edits made while review is open are listed in the
// Properties panel; Accept keeps one and Reject all puts back what is left
#[test]
fn map_edits_are_reviewed_in_the_map_view() {
    let dir = keep_copy("review");
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    shell.execute("map.stage", json!({})).unwrap();
    shell
        .execute(
            "map.brush_create",
            json!({ "min": [0.0, 0.0, 0.0], "max": [64.0, 64.0, 64.0] }),
        )
        .unwrap();
    harness.run();
    let waiting = |harness: &Harness<'static, Option<App>>| {
        harness
            .state()
            .as_ref()
            .unwrap()
            .shell()
            .map_editor()
            .review()
            .waiting()
    };
    assert_eq!(waiting(&harness), 1);
    let before = map_text(&harness);
    harness.get_by_label(Text::AgentAccept.get()).click();
    harness.run();
    assert_eq!(waiting(&harness), 0);
    assert_eq!(map_text(&harness), before, "accepting keeps the brush");
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("map.stage", json!({})).unwrap();
    shell
        .execute(
            "map.brush_create",
            json!({ "min": [0.0, 0.0, 64.0], "max": [64.0, 64.0, 128.0] }),
        )
        .unwrap();
    harness.run();
    assert_eq!(waiting(&harness), 1);
    harness.get_by_label(Text::AgentRejectAll.get()).click();
    harness.run();
    assert_eq!(waiting(&harness), 0);
    assert_eq!(map_text(&harness), before, "rejecting puts the map back");
}

// spec BUDGET-1.2: once the map is compiled, from anywhere, the Properties panel shows the target
// engine's limits, the worst first; an edit drops them until the next compile
#[test]
fn a_compile_shows_the_engine_limits() {
    let dir = keep_copy("budget");
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    harness.run();
    assert!(
        harness
            .query_by_label(Text::MapBudgetHeading.get())
            .is_none()
    );
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("map.find_leaks", json!({})).unwrap();
    settle_playability(&mut harness);
    let found = |harness: &Harness<'static, Option<App>>| {
        let shell = harness.state().as_ref().unwrap().shell();
        shell.map_editor().budget().found().cloned()
    };
    let budget = found(&harness).unwrap();
    let target = budget.engines.first().unwrap();
    assert_eq!(target.engine, Engine::Vanilla);
    assert!(
        harness
            .query_by_label(Text::MapBudgetHeading.get())
            .is_some()
    );
    let faces = target
        .lines
        .iter()
        .find(|line| line.limit == MapLimit::Faces)
        .unwrap();
    assert!(
        matches!(faces.used, Used::Count { count, .. } if count > 6),
        "{faces:?}"
    );
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("map.brush_delete", json!({ "entity": 0, "brush": 2 }))
        .unwrap();
    harness.run();
    assert!(found(&harness).is_none(), "an edit forgets the limits");
}

// No spec statement: P6-11, QBSP-9.8, MAP-6.8, L-77: with a wall gone, Check for leaks reports the
// leak and draws its trail; Fly along the leak takes the camera from the entity the void reaches
// along the trail to its end; an edit leaves the report out of date. Check for leaks also checks
// that the map can be finished, and says why it could not
#[test]
fn a_leak_is_found_and_flown_along() {
    let dir = keep_copy("leak");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/keep/gfx/keep.wad");
    fs::create_dir_all(dir.join("gfx")).unwrap();
    fs::copy(fixture, dir.join("gfx/keep.wad")).unwrap();
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    harness.run();
    harness.get_by_label(Text::MapCheckLeaks.get()).click();
    settle_playability(&mut harness);
    let editor = |harness: &Harness<'static, Option<App>>| {
        let shell = harness.state().as_ref().unwrap().shell();
        shell.workbench().map().unwrap().report().cloned()
    };
    let sealed = editor(&harness).unwrap();
    assert!(sealed.leak.is_empty(), "{:?}", sealed.leak);
    assert!(harness.query_by_label(Text::MapSealed.get()).is_some());
    // The keep's QuakeC puts no player in the game, so the map cannot be played (ADR-0036).
    let says_why = |harness: &Harness<'static, Option<App>>| {
        harness.query_by_label_contains(&not_played("")).is_some()
    };
    assert!(says_why(&harness));
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("map.brush_delete", json!({ "entity": 0, "brush": 2 }))
        .unwrap();
    harness.run();
    assert!(!says_why(&harness), "an edit forgets it");
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("map.find_leaks", json!({})).unwrap();
    settle_playability(&mut harness);
    let trail = editor(&harness).unwrap().leak;
    assert!(trail.len() >= 2, "{trail:?}");
    harness.get_by_label(Text::MapFlyLeak.get()).click();
    // A frame at a time: run() would go on while the flight asks for the next frame. The
    // trail may be short (QBSP-15.36: ericw-tools' fill starts beside the hole), so one frame.
    harness.step();
    let shell = harness.state().as_ref().unwrap().shell();
    assert!(shell.map_editor().leaks().flying(), "{trail:?}");
    let first = shell.map_editor().camera().unwrap().origin;
    assert!(
        (first - trail.first().copied().unwrap_or_default())
            .get()
            .iter()
            .any(|c| c.abs() > 1e-3),
        "it moved"
    );
    for _ in 0..600 {
        harness.step();
        if !harness
            .state()
            .as_ref()
            .unwrap()
            .shell()
            .map_editor()
            .leaks()
            .flying()
        {
            break;
        }
    }
    let shell = harness.state().as_ref().unwrap().shell();
    assert!(!shell.map_editor().leaks().flying(), "the flight ends");
    let end = *trail.last().unwrap();
    let at = shell.map_editor().camera().unwrap().origin;
    assert!(
        (at - end).get().iter().all(|c| c.abs() < 1e-3),
        "{at:?} at the trail's end {end:?}"
    );
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("edit.undo", json!({})).unwrap();
    harness.run();
    assert!(
        harness.query_by_label(Text::MapFlyLeak.get()).is_none(),
        "an edit leaves the report out of date"
    );
    // A texture the WADs lack is listed.
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute(
            "map.brush_texture",
            json!({ "entity": 4, "brushes": [0], "texture": "nowhere" }),
        )
        .unwrap();
    shell.execute("map.find_leaks", json!({})).unwrap();
    harness.run();
    assert_eq!(editor(&harness).unwrap().missing_textures, ["nowhere"]);
    assert!(
        harness
            .query_by_label(&missing_textures(&["nowhere".to_owned()]))
            .is_some()
    );
}

/// A project whose program the simulation runs: id's system globals and fields with an empty
/// body for each function the engine calls, a button that fires its targets as id's
/// `SUB_UseTargets` does, and a door; and a map where the button, entity 1, targets the door,
/// entity 2.
fn logic_project(name: &str) -> PathBuf {
    use std::fmt::Write as _;

    use qc_edict::system::{SYSTEM_FIELDS, SYSTEM_GLOBALS};
    use qc_types::Etype;

    let type_name = |etype: Etype| match etype {
        Etype::String => "string",
        Etype::Float => "float",
        Etype::Vector => "vector",
        Etype::Entity => "entity",
        _ => "void()",
    };
    let mut defs = String::new();
    for var in SYSTEM_GLOBALS {
        writeln!(defs, "{} {};", type_name(var.etype), var.name).unwrap();
    }
    defs.push_str("void end_sys_globals;\n");
    for var in SYSTEM_FIELDS {
        writeln!(defs, ".{} {};", type_name(var.etype), var.name).unwrap();
    }
    defs.push_str("void end_sys_fields;\n");
    for var in SYSTEM_GLOBALS
        .iter()
        .filter(|var| var.etype == Etype::Function)
    {
        writeln!(defs, "void() {} = {{}};", var.name).unwrap();
    }
    let code = "entity(entity start, .string fld, string match) find = #18;\n\
        string(string s) precache_model = #20;\n\
        void() worldspawn = { precache_model(\"progs/player.mdl\"); };\n\
        void() button_use = {\n\
        \tlocal entity t, stemp;\n\
        \tt = find(world, targetname, self.target);\n\
        \twhile (t) {\n\
        \t\tstemp = self;\n\
        \t\tself = t;\n\
        \t\tif (self.use) self.use();\n\
        \t\tself = stemp;\n\
        \t\tt = find(t, targetname, self.target);\n\
        \t}\n\
        };\n\
        void() func_button = { self.use = button_use; };\n\
        void() door_use = { self.frame = 1; };\n\
        void() func_door = { self.use = door_use; };\n";
    let map = "{\n\"classname\" \"worldspawn\"\n}\n\
        {\n\"classname\" \"func_button\"\n\"origin\" \"0 0 32\"\n\"target\" \"gate\"\n}\n\
        {\n\"classname\" \"func_door\"\n\"origin\" \"64 0 32\"\n\"targetname\" \"gate\"\n}\n";
    let dir = std::env::temp_dir().join(format!("qs-desktop-logic-{name}-{}", std::process::id()));
    let _gone = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("maps")).unwrap();
    fs::write(dir.join("defs.qc"), defs).unwrap();
    fs::write(dir.join("world.qc"), code).unwrap();
    fs::write(dir.join("progs.src"), "progs.dat\ndefs.qc\nworld.qc\n").unwrap();
    fs::write(dir.join("maps/logic.map"), map).unwrap();
    dir
}

// No spec statement: L-76, MAP-35: Fire in Properties fires the selected entity in the
// simulation with the project's QuakeC and shows the Logic tab with what the code did, each
// step naming its entity, under a scrubber that says it counts the events shown (UI-24);
// Check logic there lists the issues, here none; and the map is as it
// was
#[test]
fn fire_shows_what_the_quakec_did() {
    use crate::strings::logic_issue_count;

    let dir = logic_project("fire");
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell
        .execute("map.open", json!({ "path": dir.join("maps/logic.map") }))
        .unwrap();
    shell.execute("map.select", json!({ "entity": 1 })).unwrap();
    harness.run();
    harness.run();
    let before = map_text(&harness);
    harness
        .get_by_role_and_label(Role::Button, Text::MapFire.get())
        .click();
    harness.run();
    harness.run();
    let step = |text: &str| harness.query_all_by_label_contains(text).next().is_some();
    assert!(step("use  entity 1 (func_button)  button_use"));
    assert!(step("entity 1 looks for \"gate\": entity 2"));
    assert!(step("use  entity 2 (func_door)  door_use"));
    assert!(step("entity 1 fired by its use: settled"));
    harness.get_by_role_and_label(Role::Slider, Text::MapFireStep.get());
    lowest(&harness, Text::MapCheckLogic.get()).click();
    harness.run();
    harness.run();
    assert!(
        harness
            .query_all_by_label(&logic_issue_count(0))
            .next()
            .is_some()
    );
    assert_eq!(map_text(&harness), before, "firing changes nothing");
}

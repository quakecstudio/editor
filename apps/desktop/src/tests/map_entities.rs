// SPDX-License-Identifier: GPL-3.0-or-later

//! Entities in the map editor: placing, linking, their keys, groups, layers and the outline.

use std::fs;

use eframe::egui;
use eframe::egui::Pos2;
use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use qs_layout::DockPanel;
use qs_map_edit::EntityIndex;
use qs_units::Axis;
use serde_json::json;

use super::{
    LINKED_MAP, TempDir, accessible, brush_count, click_at, drag, drawn_at, game_folder, keep_copy,
    keep_open_with_selected, keep_with_selected, lowest, map_text, map_value, outside_the_keep,
    press, show_panel, type_text,
};
use crate::App;
use crate::icons::ICON_BUTTON;
use crate::strings::{Text, select_all_of};

// No spec statement: P7-08: in the map view, Cmd+C puts the selection's map text on the
// clipboard, Cmd+Alt+V pastes it where it was (TrenchBroom's Paste at Original Position) and
// Cmd+V where the pointer is, each one undoable edit
#[test]
fn the_map_view_copies_and_pastes_map_text() {
    let dir = keep_copy("clipboard");
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    harness.run();
    harness.get_by_label(Text::MapEditorView.get()).click();
    harness.run();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("map.select", json!({ "entity": 2 })).unwrap();
    harness.run();
    harness.event(egui::Event::Copy);
    harness.step();
    let copied = harness
        .output()
        .platform_output
        .commands
        .iter()
        .find_map(|command| match command {
            egui::OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        })
        .expect("the selection was copied");
    harness.run();
    assert!(
        copied.contains("\"classname\" \"monster_ogre\""),
        "{copied}"
    );
    let count = |harness: &Harness<'static, Option<App>>| {
        let shell = harness.state().as_ref().unwrap().shell();
        shell
            .session()
            .context()
            .workbench
            .map()
            .unwrap()
            .file()
            .entities
            .len()
    };
    let before = count(&harness);
    harness.event_modifiers(egui::Event::Paste(copied.clone()), egui::Modifiers::ALT);
    harness.run();
    assert_eq!(count(&harness), before + 1);
    let text = map_text(&harness);
    assert_eq!(text.matches("\"origin\" \"96 64 24\"").count(), 2, "{text}");
    let view = harness.get_by_label(Text::MapEditorView.get()).rect();
    harness.hover_at(view.center());
    harness.event(egui::Event::Paste(copied));
    harness.run();
    assert_eq!(count(&harness), before + 2);
    assert_eq!(
        map_text(&harness)
            .matches("\"origin\" \"96 64 24\"")
            .count(),
        2,
        "the second paste is elsewhere"
    );
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("edit.undo", json!({})).unwrap();
    shell.execute("edit.undo", json!({})).unwrap();
    harness.run();
    assert_eq!(count(&harness), before);
}

/// The middle of the entity browser's cell for `class`: of the buttons named so, the lowest,
/// below the view, since the map outline names its rows by classname too.
fn browser_cell(harness: &Harness<'static, Option<App>>, class: &str) -> Pos2 {
    harness
        .query_all_by_role_and_label(Role::Button, class)
        .map(|node| node.rect())
        .max_by(|a, b| a.center().y.total_cmp(&b.center().y))
        .unwrap()
        .center()
}

// No spec statement: P5-13, MAP-27: the entity browser lists every class the QuakeC defines and
// a point class dragged from it into the view is placed; the eyedropper beside a key the code
// fires by points it at the entity clicked, naming it; an Alt-drag from the selection links the
// entity dropped on; Shift adds an entity to the selection, and a spawnflag ticked, named by the
// code, sets every selected entity; each through a command, so each undoes
#[test]
fn entities_are_placed_and_linked_without_typing() {
    let dir = keep_copy("browser");
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    harness.run();
    outside_the_keep(&mut harness);
    harness.run();
    lowest(&harness, Text::Entities.get()).click();
    harness.run();
    let before = map_text(&harness);
    for class in ["info_player_start", "monster_ogre", "light", "func_door"] {
        browser_cell(&harness, class);
    }
    assert!(
        harness
            .query_all_by_value("4 of 4 entities")
            .next()
            .is_some()
    );
    let view = harness.get_by_label(Text::MapEditorView.get()).rect();
    let light = browser_cell(&harness, "light");
    drag(&mut harness, light, view.center(), egui::Modifiers::NONE);
    assert_eq!(
        map_value(&harness, 5, "classname").as_deref(),
        Some("light")
    );
    let origin = map_value(&harness, 5, "origin").unwrap();
    assert!(
        origin
            .split(' ')
            .all(|c| c.parse::<i64>().unwrap().rem_euclid(16) == 0),
        "on the grid: {origin}"
    );
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("edit.undo", json!({})).unwrap();
    // The eyedropper: the ogre's target pointed at the player start, which takes a name.
    shell.execute("map.select", json!({ "entity": 2 })).unwrap();
    harness.run();
    harness.run();
    harness.get_by_label(Text::MapPick.get()).click();
    harness.run();
    let start = drawn_at(&harness, 1);
    harness.hover_at(start);
    harness.run();
    harness.event(egui::Event::PointerButton {
        pos: start,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    harness.event(egui::Event::PointerButton {
        pos: start,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    harness.run();
    harness.run();
    assert_eq!(
        map_value(&harness, 2, "target").as_deref(),
        Some("info_player_start1")
    );
    assert_eq!(
        map_value(&harness, 1, "targetname").as_deref(),
        Some("info_player_start1")
    );
    // An Alt-drag from the ogre onto the door sets the same key again.
    let (ogre, door) = (drawn_at(&harness, 2), drawn_at(&harness, 4));
    drag(&mut harness, ogre, door, egui::Modifiers::ALT);
    assert_eq!(map_value(&harness, 2, "target").as_deref(), Some("gate"));
    // Shift adds the ogre to the door's selection; the door's spawnflag is set on both, the
    // ogre keeping its own flags.
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute(
            "map.set_key",
            json!({ "entity": 2, "key": "spawnflags", "value": "256" }),
        )
        .unwrap();
    shell.execute("map.select", json!({ "entity": 4 })).unwrap();
    harness.run();
    harness.run();
    let ogre = drawn_at(&harness, 2);
    harness.hover_at(ogre);
    harness.run();
    for pressed in [true, false] {
        harness.event_modifiers(
            egui::Event::PointerButton {
                pos: ogre,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::SHIFT,
            },
            egui::Modifiers::SHIFT,
        );
    }
    harness.run();
    harness.run();
    assert!(
        harness
            .query_all_by_value("1 more selected: key edits set it too")
            .next()
            .is_some()
    );
    harness.get_by_label("DOOR_START_OPEN").click();
    harness.run();
    harness.run();
    assert_eq!(map_value(&harness, 4, "spawnflags").as_deref(), Some("1"));
    assert_eq!(map_value(&harness, 2, "spawnflags").as_deref(), Some("257"));
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    for _ in 0..4 {
        shell.execute("edit.undo", json!({})).unwrap();
    }
    harness.run();
    assert_eq!(map_text(&harness), before);
}

// No spec statement: P5-13, MAP-27: the filter by skill and game is found again once the map is
// edited, and one that could not be found shows every entity
#[test]
fn the_map_filter_is_found_again_after_an_edit() {
    use qs_map_edit::MapRevision;
    use qs_sim::Skill;
    use qs_workbench::GameMode;

    use crate::map::editor::{MapEditor, ShowFilter};

    let mut editor = MapEditor::default();
    let read = MapRevision::default();
    let edited = read.next();
    assert_eq!(
        editor.filter_stale(read),
        None,
        "every entity needs no filter"
    );
    editor.set_hidden(ShowFilter::Hard, Some(vec![EntityIndex::new(2)]), read);
    assert_eq!(editor.filter_stale(read), None);
    assert_eq!(editor.filter_stale(edited), Some(ShowFilter::Hard));
    editor.set_hidden(ShowFilter::Deathmatch, None, edited);
    assert_eq!(
        editor.filter_stale(edited.next()),
        None,
        "a failed filter shows every entity"
    );
    assert_eq!(ShowFilter::Every.game(), None);
    assert_eq!(
        ShowFilter::Coop.game(),
        Some((Skill::Normal, GameMode::Coop))
    );
    assert_eq!(
        ShowFilter::Nightmare.game(),
        Some((Skill::Nightmare, GameMode::Single))
    );
}

// No spec statement: P5-14, MAP-26: TrenchBroom's Isolate (Ctrl+I, Cmd on macOS) hides all but
// the selection and Show All (Ctrl+Shift+I) shows it again; the Hide button hides the
// selection; a layer's Locked icon writes the layer's setting, through commands with undo
#[test]
fn the_overview_keys_and_layer_settings_work() {
    let dir = std::env::temp_dir().join(format!("qs-desktop-linked-{}", std::process::id()));
    let _gone = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("linked.map");
    fs::write(&path, LINKED_MAP).unwrap();
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("map.open", json!({ "path": path })).unwrap();
    harness.run();
    let hidden = |harness: &Harness<'static, Option<App>>| {
        let shell = harness.state().as_ref().unwrap().shell();
        let map = shell.session().context().workbench.map().unwrap();
        (1..7)
            .filter(|&e| map.is_hidden(EntityIndex::new(e)))
            .collect::<Vec<_>>()
    };
    harness.get_by_label(Text::MapEditorView.get()).click();
    harness.run();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("map.select", json!({ "entity": 4 })).unwrap();
    harness.run();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::I);
    harness.run();
    assert_eq!(hidden(&harness), [1, 2, 3, 5, 6]);
    harness.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::I,
    );
    harness.run();
    assert!(hidden(&harness).is_empty());
    harness.get_by_label(Text::MapHide.get()).click();
    harness.run();
    assert_eq!(hidden(&harness), [4]);
    // The layer's Locked icon, named for its layer.
    let locked = format!("Lights: {}", Text::MapLayerLocked.get());
    harness.get_by_label(&locked).click();
    harness.run();
    harness.run();
    assert!(!map_text(&harness).contains("_tb_layer_locked"));
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("edit.undo", json!({})).unwrap();
    harness.run();
    assert_eq!(map_text(&harness), LINKED_MAP);
}

// No spec statement: P5-16, MAP-31: the map outline lists the map; choosing a row selects the
// entity and frames it in the view with no camera movement by hand; dragging a row onto a
// layer moves the entity into it
#[test]
fn the_outline_selects_frames_and_moves() {
    let dir = std::env::temp_dir().join(format!("qs-desktop-outline-{}", std::process::id()));
    let _gone = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("outline.map");
    let map =
        format!("{LINKED_MAP}{{\n\"classname\" \"monster_ogre\"\n\"origin\" \"2000 2000 0\"\n}}\n");
    fs::write(&path, &map).unwrap();
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("map.open", json!({ "path": path })).unwrap();
    harness.run();
    show_panel(&mut harness, DockPanel::Map);
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "monster_ogre")
        .click();
    harness.run();
    harness.run();
    harness.run();
    let shell = harness.state().as_ref().unwrap().shell();
    let selected = shell
        .session()
        .context()
        .workbench
        .map()
        .unwrap()
        .selected();
    assert_eq!(selected, Some(EntityIndex::new(7)));
    let view = harness.get_by_label(Text::MapEditorView.get()).rect();
    let at = drawn_at(&harness, 7);
    assert!(
        (at - view.center()).length() < 4.0,
        "framed in the middle of the view: {at:?} in {view:?}"
    );
    let ogre = harness
        .get_by_role_and_label(Role::Button, "monster_ogre")
        .rect()
        .center();
    let lights = harness
        .get_by_role_and_label(Role::DisclosureTriangle, "Lights")
        .rect()
        .center();
    drag(&mut harness, ogre, lights, egui::Modifiers::NONE);
    harness.run();
    assert!(
        map_text(&harness).ends_with("\"origin\" \"2000 2000 0\"\n\"_tb_layer\" \"3\"\n}\n"),
        "{}",
        map_text(&harness)
    );
}

// No spec statement: P7-08: Cmd+G groups the selection, and with the group's own entity
// selected Cmd+Shift+D makes a linked duplicate, Separate unlinks it and Cmd+Shift+G ungroups
// it, as TrenchBroom's keys; Add layer adds a layer; each one undoable edit
#[test]
fn groups_and_layers_are_made_from_the_view() {
    let dir = keep_copy("groups");
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    harness.run();
    harness.get_by_label(Text::MapEditorView.get()).click();
    harness.run();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("map.select", json!({ "entity": 2 })).unwrap();
    harness.run();
    let before = map_text(&harness);
    let count = |harness: &Harness<'static, Option<App>>| {
        let shell = harness.state().as_ref().unwrap().shell();
        shell
            .session()
            .context()
            .workbench
            .map()
            .unwrap()
            .file()
            .entities
            .len()
    };
    let entities = count(&harness);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::G);
    harness.run();
    assert_eq!(count(&harness), entities + 1);
    assert!(map_text(&harness).contains("\"_tb_name\" \"Group 1\""));
    let group = entities;
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("map.select", json!({ "entity": group }))
        .unwrap();
    harness.run();
    harness.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::D,
    );
    harness.run();
    assert_eq!(
        count(&harness),
        entities + 3,
        "the group and the ogre copied"
    );
    assert_eq!(map_text(&harness).matches("_tb_linked_group_id").count(), 2);
    harness.get_by_label(Text::MapSeparate.get()).click();
    harness.run();
    assert_eq!(map_text(&harness).matches("_tb_linked_group_id").count(), 1);
    // The keyboard back to the view, the group still selected.
    harness.get_by_label(Text::MapEditorView.get()).focus();
    harness.run();
    harness.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::G,
    );
    harness.run();
    assert_eq!(count(&harness), entities + 2, "the first group gone");
    harness.get_by_label(Text::MapAddLayer.get()).click();
    harness.run();
    assert!(map_text(&harness).contains("\"_tb_name\" \"Layer 1\""));
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    for _ in 0..5 {
        shell.execute("edit.undo", json!({})).unwrap();
    }
    harness.run();
    assert_eq!(map_text(&harness), before);
}

// No spec statement: P7-08: with an entity of a linked group selected, the view's menu extracts
// it into a new group in each linked copy, the new groups linked to each other, as
// TrenchBroom's Extract Linked Groups; one undo takes it back
#[test]
fn the_view_s_menu_extracts_from_linked_groups() {
    let dir = keep_copy("extract");
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    shell
        .execute("map.group", json!({ "name": "pair", "entities": [1, 2] }))
        .unwrap();
    let group = shell
        .session()
        .context()
        .workbench
        .map()
        .unwrap()
        .file()
        .entities
        .len()
        - 1;
    shell
        .execute("map.link_duplicate", json!({ "group": group }))
        .unwrap();
    shell.execute("map.select", json!({ "entity": 2 })).unwrap();
    harness.run();
    let before = map_text(&harness);
    assert_eq!(before.matches("_tb_linked_group_id").count(), 2);
    harness
        .get_by_label(Text::MapEditorView.get())
        .click_secondary();
    harness.run();
    harness.get_by_label(Text::MapExtractLinked.get()).click();
    harness.run();
    assert_eq!(map_text(&harness).matches("_tb_linked_group_id").count(), 4);
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("edit.undo", json!({})).unwrap();
    harness.run();
    assert_eq!(map_text(&harness), before);
}

// No spec statement: P7-08: the map view's context menu, as TrenchBroom's: with an entity
// selected it offers grouping, hiding and selecting every entity of its class; Create point
// entity places one of a class where the menu opened
#[test]
fn the_view_s_context_menu_places_and_selects() {
    let dir = keep_copy("menu");
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    harness.run();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("map.select", json!({ "entity": 2 })).unwrap();
    harness.run();
    let count = |harness: &Harness<'static, Option<App>>| {
        let shell = harness.state().as_ref().unwrap().shell();
        shell
            .session()
            .context()
            .workbench
            .map()
            .unwrap()
            .file()
            .entities
            .len()
    };
    let before = count(&harness);
    harness
        .get_by_label(Text::MapEditorView.get())
        .click_secondary();
    harness.run();
    // Each also in Properties: the menu's makes a second.
    for entry in [Text::MapGroup, Text::MapHide, Text::MapIsolate] {
        let found = harness.query_all_by_label(entry.get()).count();
        assert_eq!(found, 2, "{}", entry.get());
    }
    harness.get_by_label(&select_all_of("monster_ogre")).click();
    harness.run();
    let selected = harness
        .state()
        .as_ref()
        .unwrap()
        .shell()
        .session()
        .context()
        .workbench
        .map()
        .unwrap()
        .selected();
    assert_eq!(selected, Some(EntityIndex::new(2)));
    harness
        .get_by_label(Text::MapEditorView.get())
        .click_secondary();
    harness.run();
    assert_eq!(
        harness.query_all_by_label(Text::MapGroup.get()).count(),
        2,
        "the menu is open"
    );
    harness
        .get_by_label_contains(Text::MapCreatePointEntity.get())
        .hover();
    harness.run();
    // The submenu's, after the Entities browser's of the same name.
    harness
        .query_all_by_role_and_label(Role::Button, "light")
        .last()
        .unwrap()
        .click();
    harness.run();
    assert_eq!(count(&harness), before + 1, "a light placed");
    assert!(
        map_text(&harness)
            .matches("\"classname\" \"light\"")
            .count()
            >= 2
    );
}

// No spec statement: P7-08: TrenchBroom's current layer: with a layer chosen, a brush drawn goes
// into the layer's own entity and a point entity placed names the layer
#[test]
fn new_objects_go_into_the_current_layer() {
    let dir = keep_copy("current-layer");
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    harness.run();
    outside_the_keep(&mut harness);
    harness.get_by_label(Text::MapAddLayer.get()).click();
    harness.run();
    harness.run();
    let layer = {
        let shell = harness.state().as_ref().unwrap().shell();
        shell
            .session()
            .context()
            .workbench
            .map()
            .unwrap()
            .file()
            .entities
            .len()
            - 1
    };
    harness
        .get_by_role_and_label(Role::RadioButton, "Layer 1")
        .click();
    harness.run();
    harness.get_by_label(Text::MapToolBrush.get()).click();
    harness.run();
    let view = harness.get_by_label(Text::MapEditorView.get()).rect();
    let below = view.center() + egui::vec2(0.0, view.height() / 3.0);
    drag(
        &mut harness,
        below - egui::vec2(60.0, 0.0),
        below + egui::vec2(60.0, 20.0),
        egui::Modifiers::NONE,
    );
    assert_eq!(brush_count(&harness, layer), 1, "the brush is the layer's");
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("map.select", json!({ "entity": 2 })).unwrap();
    harness.run();
    harness
        .get_by_label(Text::MapEditorView.get())
        .click_secondary();
    harness.run();
    harness
        .get_by_label_contains(Text::MapCreatePointEntity.get())
        .hover();
    harness.run();
    harness
        .query_all_by_role_and_label(Role::Button, "light")
        .last()
        .unwrap()
        .click();
    harness.run();
    let text = map_text(&harness);
    assert!(
        text.contains("\"classname\" \"light\"\n\"origin\""),
        "{text}"
    );
    assert!(text.matches("\"_tb_layer\" \"1\"").count() >= 1, "{text}");
}

/// A pillar map, a box from the origin to `top` high.
fn pillar(top: u32) -> String {
    format!(
        "{{\n\"classname\" \"worldspawn\"\n{{\n\
         ( 0 0 0 ) ( 0 1 0 ) ( 0 0 1 ) rock 0 0 0 1 1\n\
         ( 16 0 0 ) ( 16 0 1 ) ( 16 1 0 ) rock 0 0 0 1 1\n\
         ( 0 0 0 ) ( 0 0 1 ) ( 1 0 0 ) rock 0 0 0 1 1\n\
         ( 0 16 0 ) ( 1 16 0 ) ( 0 16 1 ) rock 0 0 0 1 1\n\
         ( 0 0 0 ) ( 1 0 0 ) ( 0 1 0 ) rock 0 0 0 1 1\n\
         ( 0 0 {top} ) ( 0 1 {top} ) ( 1 0 {top} ) rock 0 0 0 1 1\n}}\n}}\n"
    )
}

// spec MAP-14.6: an external map instance is drawn from the file it names, which is watched, and
// drawn again when another program writes it
#[test]
fn an_instance_follows_its_file() {
    let dir = std::env::temp_dir().join(format!("qs-desktop-follow-{}", std::process::id()));
    let _gone = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let prefab = dir.join("pillar.map");
    fs::write(&prefab, pillar(64)).unwrap();
    let map = dir.join("follow.map");
    fs::write(
        &map,
        "{\n\"classname\" \"worldspawn\"\n}\n{\n\"classname\" \"misc_external_map\"\n\
         \"_external_map\" \"pillar.map\"\n\"_external_map_classname\" \"func_wall\"\n}\n",
    )
    .unwrap();
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("map.open", json!({ "path": map })).unwrap();
    harness.run();
    harness.run();
    let top = |harness: &Harness<'static, Option<App>>| {
        let editor = harness.state().as_ref().unwrap().shell().map_editor();
        let instance = editor
            .scene()
            .entities
            .iter()
            .find(|shape| shape.index == EntityIndex::new(1))
            .unwrap();
        instance.bounds.maxs()[Axis::Z]
    };
    assert!((top(&harness) - 64.0).abs() < 1e-3);
    let watched = harness
        .state()
        .as_ref()
        .unwrap()
        .shell()
        .map_editor()
        .external_watched();
    assert_eq!(watched, std::slice::from_ref(&prefab));
    fs::write(&prefab, pillar(128)).unwrap();
    harness
        .state_mut()
        .as_mut()
        .unwrap()
        .shell
        .files_written(vec![prefab]);
    harness.run();
    harness.run();
    assert!((top(&harness) - 128.0).abs() < 1e-3, "{}", top(&harness));
    // A file named but not there is watched, beside the map and in the project, and drawn
    // once it is made.
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute(
            "map.set_key",
            json!({ "entity": 1, "key": "_external_map", "value": "later.map" }),
        )
        .unwrap();
    harness.run();
    harness.run();
    let later = dir.join("later.map");
    let watched = harness
        .state()
        .as_ref()
        .unwrap()
        .shell()
        .map_editor()
        .external_watched();
    assert!(watched.contains(&later), "{watched:?}");
    fs::write(&later, pillar(32)).unwrap();
    harness
        .state_mut()
        .as_mut()
        .unwrap()
        .shell
        .files_written(vec![later]);
    harness.run();
    harness.run();
    assert!((top(&harness) - 32.0).abs() < 1e-3, "{}", top(&harness));
}

// No spec statement: P6-23, MAP-33: a brush selected is saved as a prefab under the name typed,
// which the Prefabs tab lists; dragged into the view it is copied in, in one step that undoes
#[test]
fn a_prefab_is_saved_and_dragged_in() {
    let dir = keep_copy("prefabs");
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    harness.run();
    outside_the_keep(&mut harness);
    harness.run();
    let before = brush_count(&harness, 0);
    harness.get_by_label(Text::MapToolVertex.get()).click();
    harness.run();
    // The first brush in the way of a click on the door is the west wall.
    let at = drawn_at(&harness, 4);
    click_at(&mut harness, at);
    harness
        .get_by_role_and_label(egui::accesskit::Role::TextInput, Text::MapPrefabName.get())
        .click();
    harness.run();
    harness
        .get_by_role_and_label(egui::accesskit::Role::TextInput, Text::MapPrefabName.get())
        .type_text("wall");
    harness.run();
    harness.get_by_label(Text::MapSavePrefab.get()).click();
    harness.run();
    harness.run();
    assert!(dir.join("prefabs/wall.map").is_file());
    harness.get_by_label(Text::MapPrefabs.get()).click();
    harness.get_by_label(Text::MapToolSelect.get()).click();
    harness.run();
    harness.run();
    let source = harness.get_by_label("wall").rect().center();
    let view = harness
        .get_by_label(Text::MapEditorView.get())
        .rect()
        .center();
    drag(&mut harness, source, view, egui::Modifiers::NONE);
    assert_eq!(
        brush_count(&harness, 0),
        before + 1,
        "{}",
        map_text(&harness)
    );
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("edit.undo", json!({})).unwrap();
    harness.run();
    assert_eq!(brush_count(&harness, 0), before);
}

// No spec statement: P7-16 (#981): an outline row's actions are in its menu, and a group's act
// on the group with its members: Hide from a group row's menu hides the group and the monster
// in it, and from an entity's row that entity alone
#[test]
fn an_outline_rows_menu_acts_on_the_row_and_what_it_holds() {
    let dir = std::env::temp_dir().join(format!("qs-desktop-rowmenu-{}", std::process::id()));
    let _gone = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("linked.map");
    fs::write(&path, LINKED_MAP).unwrap();
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("map.open", json!({ "path": path })).unwrap();
    harness.run();
    show_panel(&mut harness, DockPanel::Map);
    harness.run();
    let hidden = |harness: &Harness<'static, Option<App>>| {
        let shell = harness.state().as_ref().unwrap().shell();
        let map = shell.session().context().workbench.map().unwrap();
        (1..7)
            .filter(|&e| map.is_hidden(EntityIndex::new(e)))
            .collect::<Vec<_>>()
    };
    // The menu's item is the Hide that is no icon: the Properties panel has one of the name.
    let choose_hide = |harness: &mut Harness<'static, Option<App>>| {
        harness.run();
        let item = harness
            .query_all_by_label(Text::MapHide.get())
            .find(|node| node.accesskit_node().class_name() != Some(ICON_BUTTON))
            .unwrap();
        item.click();
        harness.run();
        harness.run();
    };
    harness.get_by_label("light").click_secondary();
    choose_hide(&mut harness);
    assert_eq!(hidden(&harness), [6]);
    harness.get_by_label(Text::MapShowAll.get()).click();
    harness.run();
    assert!(hidden(&harness).is_empty());
    let group = harness.query_all_by_label("group").next().unwrap();
    group.click_secondary();
    choose_hide(&mut harness);
    assert_eq!(hidden(&harness), [1, 2]);
}

// No spec statement: UI-24, MAP-27: a target already set is changed by picking a name from a
// list of the map's targetnames, each shown with the classname of what has it; a name no
// entity has is marked, and a name typed is still taken; a new targeting key's value offers the
// same names
#[test]
fn a_target_is_picked_from_the_names_in_the_map() {
    let mut harness = keep_with_selected("targets", 1);
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute(
            "map.set_key",
            json!({ "entity": 1, "key": "targetname", "value": "start" }),
        )
        .unwrap();
    shell.execute("map.select", json!({ "entity": 2 })).unwrap();
    harness.run();
    harness.run();
    assert!(
        harness
            .query_by_label(Text::MapNoSuchTarget.get())
            .is_none(),
        "gate names the door"
    );
    harness
        .get_by_role_and_label(Role::TextInput, "target")
        .click();
    harness.run();
    harness.get_by_label("gate, func_door");
    harness.get_by_label("start, info_player_start").click();
    harness.run();
    harness.run();
    assert_eq!(map_value(&harness, 2, "target").as_deref(), Some("start"));
    // A name no entity has yet is taken, and marked.
    harness
        .get_by_role_and_label(Role::TextInput, "target")
        .click();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    type_text(&mut harness, "nowhere");
    press(&mut harness, egui::Key::Enter);
    harness.run();
    assert_eq!(map_value(&harness, 2, "target").as_deref(), Some("nowhere"));
    harness.get_by_label(Text::MapNoSuchTarget.get());
    harness
        .get_by_role_and_label(Role::TextInput, Text::MapKey.get())
        .click();
    harness.run();
    type_text(&mut harness, "killtarget");
    harness
        .get_by_role_and_label(Role::TextInput, Text::MapValue.get())
        .click();
    harness.run();
    harness.get_by_label("gate, func_door").click();
    harness.run();
    harness.get_by_label(Text::MapAddKey.get()).click();
    harness.run();
    harness.run();
    assert_eq!(
        map_value(&harness, 2, "killtarget").as_deref(),
        Some("gate")
    );
}

// spec MAP-8.11: a value the class's comment numbers is picked from those values, each with
// what the comment calls it, the name of the one set shown beside it; a key the code passes to
// precache_sound offers the project's and the game's sounds, and once the game's files were
// searched a name no file has is marked
#[test]
fn a_numbered_choice_and_a_sound_are_picked() {
    let dir = keep_copy("numbered");
    let mut world = fs::read_to_string(dir.join("world.qc")).unwrap();
    world.push_str(
        ".float sounds; .string noise;\nstring(string s) precache_sound = #19;\n\
         /*QUAKED trap_buzzer (1 0 0) (-8 -8 -8) (8 8 8)\n\"sounds\"\n1) buzz\n2) click\n*/\n\
         void() trap_buzzer = { if (self.sounds) self.wait = 1; precache_sound (self.noise); };\n",
    );
    fs::write(dir.join("world.qc"), world).unwrap();
    fs::create_dir_all(dir.join("sound/trap")).unwrap();
    fs::write(dir.join("sound/trap/buzz.wav"), b"").unwrap();
    let mut harness = keep_open_with_selected(&dir, 1);
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    for (key, value) in [
        ("classname", "trap_buzzer"),
        ("sounds", "1"),
        ("noise", "trap/none.wav"),
    ] {
        shell
            .execute(
                "map.set_key",
                json!({ "entity": 3, "key": key, "value": value }),
            )
            .unwrap();
    }
    shell.execute("map.select", json!({ "entity": 3 })).unwrap();
    harness.run();
    harness.run();
    harness.get_by_label("buzz");
    harness
        .get_by_role_and_label(Role::TextInput, "sounds")
        .click();
    harness.run();
    harness.get_by_label("1, buzz");
    harness.get_by_label("2, click").click();
    harness.run();
    harness.run();
    assert_eq!(map_value(&harness, 3, "sounds").as_deref(), Some("2"));
    harness.get_by_label("click");
    // With no game found a sound may be the game's, so none is marked missing.
    assert!(harness.query_by_label(Text::MapNoSuchFile.get()).is_none());
    let tmp = TempDir::new("numbered-game");
    let game = game_folder(&tmp);
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.set_settings_file(tmp.0.join("config/settings.toml"));
    assert!(shell.choose_game_folder(&game).unwrap().state.plays());
    shell.execute("map.select", json!({ "entity": 3 })).unwrap();
    harness.run();
    harness.run();
    harness.get_by_label(Text::MapNoSuchFile.get());
    harness
        .get_by_role_and_label(Role::TextInput, "noise")
        .click();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    type_text(&mut harness, "buzz");
    harness
        .get_by_label("trap/buzz.wav, in the project")
        .click();
    harness.run();
    harness.run();
    assert_eq!(
        map_value(&harness, 3, "noise").as_deref(),
        Some("trap/buzz.wav")
    );
    assert!(
        harness.query_by_label(Text::MapNoSuchFile.get()).is_none(),
        "the sound is in the project"
    );
}

// No spec statement: UI-24, MAP-27: typing the start of a key the class reads offers it with
// its type, default and comment, and taking it fills in the default; a key the code does not
// read, such as a compiler's, is still added
#[test]
fn a_new_key_is_offered_as_it_is_typed() {
    let mut harness = keep_with_selected("new-key", 2);
    harness
        .get_by_role_and_label(Role::TextInput, Text::MapKey.get())
        .click();
    harness.run();
    type_text(&mut harness, "sp");
    harness.get_by_label("speed, float, 120 by default: how fast it walks");
    press(&mut harness, egui::Key::ArrowDown);
    press(&mut harness, egui::Key::Enter);
    harness.run();
    harness.get_by_label(Text::MapAddKey.get()).click();
    harness.run();
    harness.run();
    assert_eq!(map_value(&harness, 2, "speed").as_deref(), Some("120"));
    harness
        .get_by_role_and_label(Role::TextInput, Text::MapKey.get())
        .click();
    harness.run();
    type_text(&mut harness, "_minlight");
    harness
        .get_by_role_and_label(Role::TextInput, Text::MapValue.get())
        .click();
    harness.run();
    type_text(&mut harness, "8");
    harness.get_by_label(Text::MapAddKey.get()).click();
    harness.run();
    harness.run();
    assert_eq!(map_value(&harness, 2, "_minlight").as_deref(), Some("8"));
}

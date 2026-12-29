// SPDX-License-Identifier: GPL-3.0-or-later

//! Brushes in the map editor: selecting them and the tools that edit them.

use eframe::egui;
use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use qs_units::DVec3;
use serde_json::json;

use super::{
    accessible, brush_count, click_at, click_with, drag, drawn_at, keep_copy, map_text,
    outside_the_keep, shown,
};
use crate::App;
use crate::map::tools::Readout;
use crate::strings::Text;

// No spec statement: P6-22, MAP-13: with the Select tool an Alt-click picks the face in the way,
// the UV editor flips its texture through a command that undoes, the alignment keys shift and
// turn it (P7-08), and a plain click lets the face go
#[test]
fn alt_click_picks_a_face_for_the_uv_editor() {
    let dir = keep_copy("uv-faces");
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    harness.run();
    harness.run();
    let before = map_text(&harness);
    assert!(harness.query_by_label(Text::MapFaces.get()).is_none());
    let at = drawn_at(&harness, 4);
    click_with(&mut harness, at, egui::Modifiers::ALT);
    assert!(
        harness.query_by_label(Text::MapFaces.get()).is_some(),
        "an Alt-click with the Select tool picks a face"
    );
    harness.get_by_label(Text::MapUvFlipS.get()).click();
    harness.run();
    harness.run();
    let flipped = map_text(&harness);
    assert_ne!(flipped, before, "Flip S changed the face");
    // P7-08: with the face picked and the view holding the keyboard, Right shifts its texture
    // by the grid and Page Up turns it 15 degrees, TrenchBroom's alignment keys; the ogre,
    // selected or not, stays where it is.
    harness.get_by_label(Text::MapEditorView.get()).focus();
    harness.run();
    harness.key_press(egui::Key::ArrowRight);
    harness.run();
    let shifted = map_text(&harness);
    assert_ne!(shifted, flipped, "Right shifted the texture");
    harness.key_press(egui::Key::PageUp);
    harness.run();
    assert_ne!(map_text(&harness), shifted, "Page Up turned it");
    click_at(&mut harness, at);
    assert!(harness.query_by_label(Text::MapFaces.get()).is_none());
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    for _ in 0..3 {
        shell.execute("edit.undo", json!({})).unwrap();
    }
    harness.run();
    assert_eq!(map_text(&harness), before);
}

// No spec statement: P7-08: with brushes selected, Properties turns them by the angle typed,
// 15 degrees at first, and flips them along x, y or z, each one undoable edit
#[test]
fn selected_brushes_turn_and_flip_from_properties() {
    let dir = keep_copy("arrange");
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
    let before = map_text(&harness);
    harness.get_by_label(Text::MapToolVertex.get()).click();
    harness.run();
    let at = drawn_at(&harness, 4);
    click_at(&mut harness, at);
    let turn_by = harness.get_by_label(Text::MapTurnBy.get());
    assert_eq!(turn_by.accesskit_node().numeric_value(), Some(15.0));
    harness.get_by_label(Text::MapTurn.get()).click();
    harness.run();
    let turned = map_text(&harness);
    assert_ne!(turned, before, "the wall turned");
    harness.get_by_label(Text::MapFlipZ.get()).click();
    harness.run();
    assert_ne!(map_text(&harness), turned, "and flipped");
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("edit.undo", json!({})).unwrap();
    shell.execute("edit.undo", json!({})).unwrap();
    harness.run();
    assert_eq!(map_text(&harness), before);
}

// No spec statement: P7-08: TrenchBroom's selection keys in the map view: Cmd+A selects every
// entity and world brush, Cmd+Alt+A inverts that to nothing, Cmd+Shift+A clears; Select
// siblings takes every brush of the selected brushes' entities; Cmd+T selects what the selected
// brush touches and deletes it, one undo bringing it back
#[test]
fn the_selection_keys_select_all_invert_siblings_and_touching() {
    let dir = keep_copy("select");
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
    harness.get_by_label(Text::MapEditorView.get()).click();
    harness.run();
    let picked = |harness: &Harness<'static, Option<App>>| {
        let shell = harness.state().as_ref().unwrap().shell();
        let editor = shell.map_editor();
        let selected = shell
            .session()
            .context()
            .workbench
            .map()
            .unwrap()
            .selected();
        (
            selected.into_iter().count() + editor.also_count(),
            editor.chosen_count(),
        )
    };
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    let world = brush_count(&harness, 0);
    assert_eq!(
        picked(&harness),
        (4, world),
        "every entity but the world, every world brush"
    );
    harness.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::ALT,
        egui::Key::A,
    );
    harness.run();
    assert_eq!(picked(&harness), (0, 0), "the inverse of everything");
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::A,
    );
    harness.run();
    assert_eq!(picked(&harness), (0, 0));
    // The west wall, with the Vertex tool; Select siblings takes all six walls.
    harness.get_by_label(Text::MapToolVertex.get()).click();
    harness.run();
    let at = drawn_at(&harness, 4);
    click_at(&mut harness, at);
    assert_eq!(picked(&harness).1, 1);
    harness.get_by_label(Text::MapSelectSiblings.get()).click();
    harness.run();
    assert_eq!(picked(&harness).1, world);
    // Back to the west wall alone: Cmd+T takes the floor, ceiling and two side walls it meets,
    // and deletes it.
    harness.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::A,
    );
    harness.run();
    click_at(&mut harness, at);
    let before = map_text(&harness);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::T);
    harness.run();
    harness.run();
    assert_eq!(
        brush_count(&harness, 0),
        world - 1,
        "the selecting brush went"
    );
    assert_eq!(picked(&harness).1, 4, "the four walls it touched");
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("edit.undo", json!({})).unwrap();
    harness.run();
    assert_eq!(map_text(&harness), before);
}

// No spec statement: P7-08: the Hull tool places a point where each click meets a brush, and
// Return makes the convex brush around them, as TrenchBroom's complex shape tool: three points
// make nothing, four off one plane make a brush, one undoable edit
#[test]
fn the_hull_tool_makes_a_brush_of_the_points_clicked() {
    let dir = keep_copy("hull");
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    harness.run();
    let before = map_text(&harness);
    let world = brush_count(&harness, 0);
    harness.get_by_label(Text::MapToolHull.get()).click();
    harness.run();
    let view = harness.get_by_label(Text::MapEditorView.get()).rect();
    let at = |x: f32, y: f32| {
        egui::pos2(
            view.left() + view.width() * x,
            view.top() + view.height() * y,
        )
    };
    // Three on the floor, below the middle of the view.
    for point in [at(0.3, 0.85), at(0.7, 0.85), at(0.5, 0.95)] {
        click_at(&mut harness, point);
    }
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert_eq!(
        brush_count(&harness, 0),
        world,
        "three points make no brush"
    );
    // A fourth on the ceiling, above it.
    click_at(&mut harness, at(0.5, 0.05));
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert_eq!(
        brush_count(&harness, 0),
        world + 1,
        "{}",
        map_text(&harness)
    );
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("edit.undo", json!({})).unwrap();
    harness.run();
    assert_eq!(map_text(&harness), before);
}

// No spec statement: P7-08: TrenchBroom's extrude tool in the view: with a brush selected,
// Shift and a drag on its face move the face along its normal, and with Cmd as well split off
// a new brush; each one undoable edit
#[test]
fn shift_dragging_a_face_extrudes_or_splits_it() {
    let dir = keep_copy("extrude-drag");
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
    let before = map_text(&harness);
    let world = brush_count(&harness, 0);
    harness.get_by_label(Text::MapToolVertex.get()).click();
    harness.run();
    let at = drawn_at(&harness, 4);
    click_at(&mut harness, at);
    // The west wall, seen from outside: pull its face toward the camera.
    drag(
        &mut harness,
        at,
        at + egui::vec2(0.0, 80.0),
        egui::Modifiers::SHIFT,
    );
    let extruded = map_text(&harness);
    assert_ne!(extruded, before, "the face moved");
    assert_eq!(
        brush_count(&harness, 0),
        world,
        "an extrusion adds no brush"
    );
    drag(
        &mut harness,
        at,
        at + egui::vec2(0.0, 80.0),
        egui::Modifiers::SHIFT | egui::Modifiers::COMMAND,
    );
    assert_eq!(brush_count(&harness, 0), world + 1, "a split adds one");
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("edit.undo", json!({})).unwrap();
    shell.execute("edit.undo", json!({})).unwrap();
    harness.run();
    assert_eq!(map_text(&harness), before);
}

// No spec statement: P7-08: TrenchBroom's clip points: with a brush selected and the Clip
// tool, clicks in a 2D view place points on the grid, and Return cuts the brush by the plane
// through them, here both parts kept; Escape takes the last point back first
#[test]
fn clip_points_cut_the_selected_brush() {
    let dir = keep_copy("clip-points");
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    shell
        .execute("view.map_panes", json!({ "panes": "double" }))
        .unwrap();
    harness.run();
    outside_the_keep(&mut harness);
    let before = map_text(&harness);
    let world = brush_count(&harness, 0);
    harness.get_by_label(Text::MapToolClip.get()).click();
    harness.run();
    harness.get_by_label(Text::KeepBoth.get()).click();
    harness.run();
    // The west wall, from the 3D view, then two points across it in the top view.
    let at = drawn_at(&harness, 4);
    click_at(&mut harness, at);
    let top = harness.get_by_label(Text::MapViewTop.get()).rect();
    // Along x through the view's middle, y 0, where the wall runs from -256 to 256.
    let across = |x: f32| egui::pos2(top.left() + top.width() * x, top.center().y);
    click_at(&mut harness, across(0.2));
    click_at(&mut harness, across(0.9));
    click_at(&mut harness, across(0.95));
    harness.key_press(egui::Key::Escape);
    harness.run();
    harness.get_by_label(Text::MapViewTop.get()).focus();
    harness.key_press(egui::Key::Enter);
    harness.run();
    harness.run();
    assert_eq!(
        brush_count(&harness, 0),
        world + 1,
        "{}",
        map_text(&harness)
    );
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("edit.undo", json!({})).unwrap();
    harness.run();
    assert_eq!(map_text(&harness), before);
}

// No spec statement: P6-08, MAP-2: a click with a brush tool selects the first brush the ray
// enters, by its faces, and Delete brush in Properties deletes it; the Brush tool draws a box on
// the floor with a drag; each through a command, so each undoes
#[test]
fn brushes_are_selected_deleted_and_drawn_in_the_view() {
    let dir = keep_copy("brushes");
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
    let before = map_text(&harness);
    let (world, door) = (brush_count(&harness, 0), brush_count(&harness, 4));
    harness.get_by_label(Text::MapToolVertex.get()).click();
    harness.run();
    // The camera starts behind the player start, outside the west wall: a click on the door
    // takes the wall, the first brush in the way, and once it is gone, the door.
    let at = drawn_at(&harness, 4);
    click_at(&mut harness, at);
    harness.get_by_label(Text::MapDeleteBrush.get()).click();
    harness.run();
    harness.run();
    let after = map_text(&harness);
    assert_eq!(
        (brush_count(&harness, 0), brush_count(&harness, 4)),
        (world - 1, door)
    );
    assert!(!after.contains("( -272 -256 1 )"), "the west wall went");
    click_at(&mut harness, at);
    harness.get_by_label(Text::MapDeleteBrush.get()).click();
    harness.run();
    harness.run();
    assert_eq!(
        (brush_count(&harness, 0), brush_count(&harness, 4)),
        (world - 1, door - 1)
    );
    harness.get_by_label(Text::MapToolBrush.get()).click();
    // P7-08: the texture chosen in the browser is the one a new brush takes.
    harness
        .get_by_role_and_label(Role::Button, "ceiling")
        .click();
    harness.run();
    let ceilings = map_text(&harness).matches(") ceiling ").count();
    let view = harness.get_by_label(Text::MapEditorView.get()).rect();
    let below = view.center() + egui::vec2(0.0, view.height() / 3.0);
    drag(
        &mut harness,
        below - egui::vec2(60.0, 0.0),
        below + egui::vec2(60.0, 20.0),
        egui::Modifiers::NONE,
    );
    assert_eq!(brush_count(&harness, 0), world, "{}", map_text(&harness));
    assert_eq!(
        map_text(&harness).matches(") ceiling ").count(),
        ceilings + 6,
        "the new brush's six faces take the chosen texture"
    );
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    for _ in 0..3 {
        shell.execute("edit.undo", json!({})).unwrap();
    }
    harness.run();
    assert_eq!(map_text(&harness), before);
}

// No spec statement: P6-09, MAP-11: in the top view the Move tool drags the selected brush by
// the move it shows, in Quake units, its textures locked, and the move undoes; the Measure tool
// shows the distance between the points dragged between
#[test]
#[expect(clippy::panic, reason = "test code: another readout is a failed test")]
fn the_move_and_measure_tools_show_the_edit_they_make() {
    let dir = keep_copy("move-measure");
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    shell
        .execute("view.map_panes", json!({ "panes": "quad" }))
        .unwrap();
    harness.run();
    outside_the_keep(&mut harness);
    harness.run();
    let before = map_text(&harness);
    harness.get_by_label(Text::MapToolMove.get()).click();
    harness.run();
    // The first brush in the way of a click on the door is the west wall.
    let at = drawn_at(&harness, 4);
    click_at(&mut harness, at);
    let top = harness.get_by_label(Text::MapViewTop.get()).rect();
    // Two map units a point: 64 points right and 32 up is 128 east and 64 north.
    drag(
        &mut harness,
        top.center(),
        top.center() + egui::vec2(64.0, -32.0),
        egui::Modifiers::NONE,
    );
    harness.run();
    let Some(Readout::Move { by, .. }) = shown(&harness) else {
        panic!("a move readout: {:?}", shown(&harness));
    };
    assert_eq!(by, DVec3::new(128.0, 64.0, 0.0));
    let after = map_text(&harness);
    assert!(!after.contains("( -272 -256 1 )"), "{after}");
    assert!(
        after.contains("( -144 -192 1 )"),
        "the wall moved by the move shown: {after}"
    );
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("edit.undo", json!({})).unwrap();
    harness.run();
    assert_eq!(map_text(&harness), before);
    harness.get_by_label(Text::MapToolMeasure.get()).click();
    harness.run();
    drag(
        &mut harness,
        top.center(),
        top.center() + egui::vec2(64.0, -48.0),
        egui::Modifiers::NONE,
    );
    harness.run();
    let Some(measured @ Readout::Measure { from, to }) = shown(&harness) else {
        panic!("a measure readout: {:?}", shown(&harness));
    };
    assert_eq!(
        [to.x() - from.x(), to.y() - from.y(), to.z() - from.z()],
        [128.0, 96.0, 0.0]
    );
    assert_eq!(measured.text(), "Distance 160.00 (128 96 0)");
    assert_eq!(map_text(&harness), before, "measuring changes nothing");
}

// No spec statement: P6-18: the Shape tool fills a box dragged on the ground with the shape
// chosen in its toolbar, hollow with sides as set, in one step that undoes
#[test]
fn the_shape_tool_fills_a_dragged_box() {
    let dir = keep_copy("shapes");
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    harness.run();
    harness.run();
    let before = map_text(&harness);
    let world = brush_count(&harness, 0);
    harness.get_by_label(Text::MapToolShape.get()).click();
    harness.run();
    harness.get_by_label(Text::MapShapeHollow.get()).click();
    harness.run();
    let view = harness.get_by_label(Text::MapEditorView.get()).rect();
    let below = view.center() + egui::vec2(0.0, view.height() / 3.0);
    drag(
        &mut harness,
        below - egui::vec2(160.0, 60.0),
        below + egui::vec2(160.0, 60.0),
        egui::Modifiers::NONE,
    );
    let refused = harness
        .state()
        .as_ref()
        .unwrap()
        .shell()
        .map_editor()
        .refused_text();
    assert_eq!(refused, None);
    // A hollow cylinder of the default 16 sides: a brush a side.
    assert_eq!(
        brush_count(&harness, 0),
        world + 16,
        "{}",
        map_text(&harness)
    );
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("edit.undo", json!({})).unwrap();
    harness.run();
    assert_eq!(map_text(&harness), before);
}

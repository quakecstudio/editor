// SPDX-License-Identifier: GPL-3.0-or-later

//! The map view's keys and cameras.

use std::fs;

use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use qs_layout::{FOCUS_COMMAND_LINE, ORBIT_STEP, PAN_STEP, StandardView, ViewSlot, ZOOM_STEP};
use qs_map_edit::EntityIndex;
use qs_units::Vec3;
use serde_json::json;

use super::{accessible, keep_copy, map_text, press, run_command, type_text};
use crate::keymap::Platform;
use crate::map::tools::MapTool;
use crate::strings::Text;
use crate::theme::Token;
use crate::{App, keymap};

// MAP-20, P5-06: the map view takes TrenchBroom's keys on the selection while it has the
// keyboard: the arrows and Page Up move by the 16-unit grid along the camera's nearest axis,
// Alt+Right turns a quarter, Cmd+D duplicates, Delete deletes and Cmd+S saves; each through a
// command, so each undoes
#[test]
fn the_map_view_takes_trenchbrooms_keys() {
    let dir = keep_copy("keys");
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
    assert!(before.contains("\"origin\" \"96 64 24\""), "{before}");
    // The camera starts facing the player start's angle 0, along +x.
    harness.key_press(egui::Key::ArrowUp);
    harness.run();
    assert!(map_text(&harness).contains("\"origin\" \"112 64 24\""));
    harness.key_press(egui::Key::PageUp);
    harness.run();
    assert!(map_text(&harness).contains("\"origin\" \"112 64 40\""));
    harness.key_press_modifiers(egui::Modifiers::ALT, egui::Key::ArrowRight);
    harness.run();
    assert!(map_text(&harness).contains("\"angle\" \"270\""));
    // P7-08: Cmd+F flips the selection across the view: facing +x, along y, so 270 becomes 90
    // and the ogre, alone, stays where it is.
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
    harness.run();
    assert!(map_text(&harness).contains("\"origin\" \"112 64 40\"\n\"angle\" \"90\""));
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
    harness.run();
    let entities = |harness: &Harness<'static, Option<App>>| {
        let shell = harness.state().as_ref().unwrap().shell();
        let map = shell.session().context().workbench.map().unwrap();
        (map.file().entities.len(), map.selected())
    };
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::D);
    harness.run();
    assert_eq!(entities(&harness), (6, Some(EntityIndex::new(5))));
    harness.key_press(egui::Key::Delete);
    harness.run();
    assert_eq!(entities(&harness), (5, None));
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    harness.run();
    let saved = fs::read_to_string(dir.join("maps/keep.map")).unwrap();
    assert!(
        saved.contains("\"origin\" \"112 64 40\"\n\"angle\" \"270\""),
        "{saved}"
    );
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    for _ in 0..7 {
        shell.execute("edit.undo", json!({})).unwrap();
    }
    harness.run();
    assert_eq!(map_text(&harness), before);
}

// No spec statement: P7-08: TrenchBroom's grid keys set the map editor's grid while the view
// has the keyboard, - halving it, + doubling it and 1 to 9 setting 1 to 256 units, the toolbar's
// picker shows it, and the arrows and Page Up then move the selection by it
#[test]
fn the_grid_keys_set_the_step_the_selection_moves_by() {
    let dir = keep_copy("grid");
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
    let grid = |harness: &Harness<'static, Option<App>>| {
        harness
            .state()
            .as_ref()
            .unwrap()
            .shell()
            .layout()
            .map_grid
            .units()
    };
    assert_eq!(grid(&harness), 16.0);
    harness.key_press(egui::Key::Minus);
    harness.run();
    assert_eq!(grid(&harness), 8.0);
    harness.key_press(egui::Key::Plus);
    harness.key_press(egui::Key::Plus);
    harness.run();
    assert_eq!(grid(&harness), 32.0);
    harness.key_press(egui::Key::Num9);
    harness.run();
    assert_eq!(grid(&harness), 256.0);
    harness.key_press(egui::Key::Plus);
    harness.run();
    assert_eq!(grid(&harness), 256.0, "held at the coarsest");
    harness.key_press(egui::Key::Num3);
    harness.run();
    assert_eq!(grid(&harness), 4.0);
    let picker = harness.get_by_label(Text::MapGridPicker.get());
    assert_eq!(picker.accesskit_node().value().as_deref(), Some("4"));
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("map.select", json!({ "entity": 2 })).unwrap();
    harness.run();
    assert!(map_text(&harness).contains("\"origin\" \"96 64 24\""));
    harness.key_press(egui::Key::ArrowUp);
    harness.key_press(egui::Key::PageUp);
    harness.run();
    assert!(
        map_text(&harness).contains("\"origin\" \"100 64 28\""),
        "{}",
        map_text(&harness)
    );
}

// No spec statement: P7-08: Cmd+U frames the selection, as TrenchBroom's Focus on Selection;
// Escape in the map view, with no drag, picked corner or tool to cancel, clears the selection,
// as TrenchBroom's "Selection Tool: Discard current selection"
#[test]
fn focus_frames_the_selection_and_escape_clears_it() {
    let dir = keep_copy("focus");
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
    let selected = |harness: &Harness<'static, Option<App>>| {
        let shell = harness.state().as_ref().unwrap().shell();
        shell
            .session()
            .context()
            .workbench
            .map()
            .unwrap()
            .selected()
    };
    assert_eq!(selected(&harness), Some(EntityIndex::new(2)));
    // P7-08: Cmd+U, TrenchBroom's Focus on Selection, frames the ogre: the camera keeps its
    // heading and stands back from the ogre's box along it.
    let camera = |harness: &Harness<'static, Option<App>>| {
        *harness
            .state()
            .as_ref()
            .unwrap()
            .shell()
            .map_editor()
            .camera()
            .unwrap()
    };
    let before = camera(&harness);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::U);
    harness.run();
    let framed = camera(&harness);
    assert_ne!(framed.origin, before.origin);
    assert!((framed.yaw.get() - before.yaw.get()).abs() < f32::EPSILON);
    let [forward, _, _] = framed.axes();
    // The middle of the ogre's box, -32 -32 -24 to 32 32 64 about its origin, 96 64 24.
    let to_ogre = Vec3::new(96.0, 64.0, 44.0) - framed.origin;
    let along = to_ogre.dot(forward);
    let off = to_ogre.dot(to_ogre) - along * along;
    assert!(along > 0.0 && off.abs() < 1.0, "the ogre is dead ahead");
    // The Properties panel shows where the camera now stands, a field per axis.
    let x = harness.get_by_label(Text::MapCameraX.get());
    let shown = x.accesskit_node().numeric_value().unwrap();
    assert!(
        (shown - f64::from(framed.origin.x())).abs() < 1e-3,
        "{shown}"
    );
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert_eq!(selected(&harness), None);
}

// No spec statement: P7-08: the 2D views draw TrenchBroom's soft map bounds for Quake,
// -4096 to 4096 on each axis, in the warning colour, as its manual's orange guide; the 3D view
// does not
#[test]
fn the_2d_views_draw_the_soft_map_bounds() {
    let dir = keep_copy("bounds");
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    harness.run();
    let guide = |harness: &Harness<'static, Option<App>>| {
        let warn = harness
            .state()
            .as_ref()
            .unwrap()
            .shell()
            .theme()
            .color(Token::StatusWarn);
        fn walk(shape: &egui::Shape, warn: egui::Color32, count: &mut usize) {
            match shape {
                egui::Shape::LineSegment { stroke, .. } if stroke.color == warn => *count += 1,
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| walk(s, warn, count)),
                _ => {}
            }
        }
        let mut count = 0;
        for clipped in &harness.output().shapes {
            walk(&clipped.shape, warn, &mut count);
        }
        count
    };
    assert_eq!(guide(&harness), 0, "the 3D view alone draws no bounds");
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("view.map_panes", json!({ "panes": "quad" }))
        .unwrap();
    harness.run();
    // Zoomed all the way out over the top view, the box around the map shows.
    let view = harness.get_by_label(Text::MapEditorView.get()).rect();
    let top = egui::pos2(
        view.center().x + view.width() / 4.0,
        view.top() + view.height() / 4.0,
    );
    harness.hover_at(top);
    for _ in 0..20 {
        harness.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            source: egui::MouseWheelSource::Unknown,
            delta: egui::vec2(0.0, -400.0),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers::NONE,
        });
        harness.step();
    }
    harness.run();
    assert!(guide(&harness) >= 4, "{}", guide(&harness));
}

// No spec statement: P7-08: a right-drag looks, turning the camera where it stands, while an
// Alt+right-drag orbits it about the point under the pointer, as TrenchBroom's camera tool
#[test]
fn alt_right_drag_orbits_and_right_drag_looks() {
    let dir = keep_copy("orbit");
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    harness.run();
    let camera = |harness: &Harness<'static, Option<App>>| {
        *harness
            .state()
            .as_ref()
            .unwrap()
            .shell()
            .map_editor()
            .camera()
            .unwrap()
    };
    let view = harness.get_by_label(Text::MapEditorView.get()).rect();
    let drag = |harness: &mut Harness<'static, Option<App>>, modifiers: egui::Modifiers| {
        let from = view.center();
        harness.event_modifiers(egui::Event::PointerMoved(from), modifiers);
        harness.event_modifiers(
            egui::Event::PointerButton {
                pos: from,
                button: egui::PointerButton::Secondary,
                pressed: true,
                modifiers,
            },
            modifiers,
        );
        harness.step();
        for step in [10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 80.0] {
            let to = egui::pos2(from.x + step, from.y);
            harness.event_modifiers(egui::Event::PointerMoved(to), modifiers);
            harness.step();
        }
        let to = egui::pos2(from.x + 80.0, from.y);
        harness.event_modifiers(
            egui::Event::PointerButton {
                pos: to,
                button: egui::PointerButton::Secondary,
                pressed: false,
                modifiers,
            },
            modifiers,
        );
        harness.run();
    };
    let before = camera(&harness);
    drag(&mut harness, egui::Modifiers::NONE);
    let looked = camera(&harness);
    assert_eq!(
        looked.origin, before.origin,
        "a look turns where the camera stands"
    );
    assert!((looked.yaw.get() - before.yaw.get()).abs() > 1.0);
    drag(&mut harness, egui::Modifiers::ALT);
    let orbited = camera(&harness);
    assert_ne!(
        orbited.origin, looked.origin,
        "an orbit swings the camera about a point"
    );
    assert!((orbited.yaw.get() - looked.yaw.get()).abs() > 1.0);
}

// No spec statement: P7-08: the camera settings reach the 3D view: its field of view is the
// one set, Shift and the wheel narrow it for now and Reset zoom widens it back, an inverted look
// tilts the other way, and the Properties panel's Camera settings hold the controls; Reset zoom
// shows while the view is zoomed
#[test]
fn the_camera_settings_reach_the_3d_view() {
    let dir = keep_copy("camera");
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    shell
        .execute("view.map_camera", json!({ "fov": 120 }))
        .unwrap();
    harness.run();
    let camera = |harness: &Harness<'static, Option<App>>| {
        *harness
            .state()
            .as_ref()
            .unwrap()
            .shell()
            .map_editor()
            .camera()
            .unwrap()
    };
    assert!((camera(&harness).fov_x.get() - 120.0).abs() < 1e-4);
    let view = harness.get_by_label(Text::MapEditorView.get()).rect();
    harness.get_by_label(Text::MapEditorView.get()).click();
    harness.hover_at(view.center());
    for _ in 0..10 {
        harness.event_modifiers(
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                source: egui::MouseWheelSource::Unknown,
                delta: egui::vec2(0.0, 100.0),
                phase: egui::TouchPhase::Move,
                modifiers: egui::Modifiers::SHIFT,
            },
            egui::Modifiers::SHIFT,
        );
        harness.step();
    }
    harness.run();
    let zoomed = camera(&harness);
    assert!(zoomed.fov_x.get() < 120.0, "{}", zoomed.fov_x.get());
    harness.get_by_label(Text::MapResetZoom.get()).click();
    harness.run();
    assert!((camera(&harness).fov_x.get() - 120.0).abs() < 1e-4);
    assert!(harness.query_by_label(Text::MapResetZoom.get()).is_none());
    let tilt = |harness: &mut Harness<'static, Option<App>>| {
        let before = camera(harness).pitch.get();
        let from = view.center();
        harness.event(egui::Event::PointerMoved(from));
        harness.event(egui::Event::PointerButton {
            pos: from,
            button: egui::PointerButton::Secondary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        harness.step();
        for step in [10.0, 20.0, 30.0, 40.0] {
            harness.event(egui::Event::PointerMoved(egui::pos2(from.x, from.y + step)));
            harness.step();
        }
        harness.event(egui::Event::PointerButton {
            pos: egui::pos2(from.x, from.y + 40.0),
            button: egui::PointerButton::Secondary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        camera(harness).pitch.get() - before
    };
    let normal = tilt(&mut harness);
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("view.map_camera", json!({ "look_vertical": "inverted" }))
        .unwrap();
    harness.run();
    let inverted = tilt(&mut harness);
    assert!(
        normal.abs() > 1.0 && (normal + inverted).abs() < 1e-3,
        "{normal} {inverted}"
    );
    harness.get_by_label(Text::MapCameraSettings.get()).click();
    harness.run();
    for control in [
        Text::MapCameraFov,
        Text::MapCameraLookSpeed,
        Text::MapCameraPanSpeed,
        Text::MapCameraFlySpeed,
        Text::MapCameraInvertLook,
        Text::MapCameraInvertWheel,
    ] {
        assert!(
            harness
                .query_all_by_label_contains(control.get())
                .next()
                .is_some(),
            "{}",
            control.get()
        );
    }
    harness
        .get_by_label(Text::MapCameraInvertWheel.get())
        .click();
    harness.run();
    let shell = harness.state().as_ref().unwrap().shell();
    assert_eq!(
        shell.layout().map_camera.wheel,
        qs_layout::Direction::Inverted
    );
}

// No spec statement: P7-08: the pane with the keyboard is outlined in the focus colour, as
// TrenchBroom marks the focused viewport; with the keyboard elsewhere no pane is
#[test]
fn the_focused_pane_is_outlined() {
    let dir = keep_copy("focus-pane");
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
    let outlined = |harness: &Harness<'static, Option<App>>| {
        let shell = harness.state().as_ref().unwrap().shell();
        let focus = shell.theme().color(Token::Focus);
        fn walk(shape: &egui::Shape, focus: egui::Color32, count: &mut usize) {
            match shape {
                egui::Shape::Rect(rect) if rect.stroke.color == focus => *count += 1,
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| walk(s, focus, count)),
                _ => {}
            }
        }
        let mut count = 0;
        for clipped in &harness.output().shapes {
            walk(&clipped.shape, focus, &mut count);
        }
        count
    };
    let before = outlined(&harness);
    harness.get_by_label(Text::MapViewTop.get()).click();
    harness.run();
    assert_eq!(outlined(&harness), before + 1, "the top view outlined");
    harness.get_by_label(Text::MapEditorView.get()).click();
    harness.run();
    assert_eq!(
        outlined(&harness),
        before + 1,
        "the 3D view, and the top view no more"
    );
}

// UI-23, #971: the 3D view is driven from the keyboard alone: Alt and a digit turns it to each
// standard view with the map in it; Shift and an arrow orbits it about the selection, with Alt
// pans it, and Shift with Page Up and Page Down zooms; Shift and a function key saves a view,
// kept in the layout, and the function key brings it back; and none of it is taken while a
// text field has the keyboard
#[test]
fn the_map_view_is_turned_orbited_panned_and_zoomed_from_the_keyboard() {
    let dir = keep_copy("look");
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
    let camera = |harness: &Harness<'static, Option<App>>| {
        *harness
            .state()
            .as_ref()
            .unwrap()
            .shell()
            .map_editor()
            .camera()
            .unwrap()
    };
    let key = |harness: &mut Harness<'static, Option<App>>, modifiers, key| {
        harness.key_press_modifiers(modifiers, key);
        // The key runs its command in one frame and the view carries it out in the next.
        harness.run();
        harness.run();
        camera(harness)
    };
    let (alt, shift) = (egui::Modifiers::ALT, egui::Modifiers::SHIFT);
    let orbit = shift | alt;
    let digits = [
        egui::Key::Num1,
        egui::Key::Num2,
        egui::Key::Num3,
        egui::Key::Num4,
        egui::Key::Num5,
        egui::Key::Num6,
        egui::Key::Num7,
    ];
    for (digit, view) in digits.into_iter().zip(StandardView::ALL) {
        let turned = key(&mut harness, alt, digit);
        let (yaw, pitch) = view.heading();
        assert_eq!((turned.yaw, turned.pitch), (yaw, pitch), "{view:?}");
        // The map's middle is straight ahead: nothing of it is off to a side.
        let [forward, right, _] = turned.axes();
        let shell = harness.state().as_ref().unwrap().shell();
        let entities = shell.session().context().workbench.map().unwrap();
        let entities = entities.file().entities.len();
        let world = shell.map_editor().bounds(entities).unwrap();
        let middle = world.centre() - turned.origin;
        assert!(middle.dot(forward) > 0.0, "{view:?}");
        assert!(
            middle.dot(right).abs() < 0.01,
            "{view:?}: {}",
            middle.dot(right)
        );
    }
    // An orbit about the selected ogre keeps it as far away and turns the heading a step.
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("map.select", json!({ "entity": 2 })).unwrap();
    harness.run();
    let ogre = Vec3::new(96.0, 64.0, 44.0);
    let away = |camera: &qs_render::Camera| (camera.origin - ogre).length();
    let before = camera(&harness);
    let orbited = key(&mut harness, orbit, egui::Key::ArrowLeft);
    assert!((orbited.yaw.get() - before.yaw.get() - ORBIT_STEP).abs() < 1e-3);
    assert!((away(&orbited) - away(&before)).abs() < 0.01);
    assert_ne!(orbited.origin, before.origin);
    let back = key(&mut harness, orbit, egui::Key::ArrowRight);
    assert!((back.yaw.get() - before.yaw.get()).abs() < 1e-3);
    let lower = key(&mut harness, orbit, egui::Key::ArrowDown);
    assert!((lower.pitch.get() - back.pitch.get() - ORBIT_STEP).abs() < 1e-3);
    let level = key(&mut harness, orbit, egui::Key::ArrowUp);
    assert!((level.pitch.get() - back.pitch.get()).abs() < 1e-3);
    // The selection was not moved by the arrows under the modifiers.
    let ogre_at = |harness: &Harness<'static, Option<App>>| {
        let shell = harness.state().as_ref().unwrap().shell();
        let map = shell.session().context().workbench.map().unwrap();
        let ogre = map.file().entities.get(2)?;
        ogre.value(b"origin").map(<[u8]>::to_vec)
    };
    assert_eq!(ogre_at(&harness).as_deref(), Some(b"96 64 24".as_slice()));
    // A pan moves it across and up by a step, keeping the heading; a zoom moves it along.
    let pan = egui::Modifiers::COMMAND | shift;
    let panned = key(&mut harness, pan, egui::Key::ArrowRight);
    let [forward, right, _] = level.axes();
    let moved = |from: &qs_render::Camera, to: &qs_render::Camera, way: Vec3| {
        (to.origin - from.origin).dot(way)
    };
    assert!((moved(&level, &panned, right) - PAN_STEP).abs() < 1e-3);
    assert_eq!((panned.yaw, panned.pitch), (level.yaw, level.pitch));
    let raised = key(&mut harness, pan, egui::Key::ArrowUp);
    assert!((raised.origin.z() - panned.origin.z() - PAN_STEP).abs() < 1e-3);
    let left = key(&mut harness, pan, egui::Key::ArrowLeft);
    let lowered = key(&mut harness, pan, egui::Key::ArrowDown);
    assert!((moved(&raised, &left, right) + PAN_STEP).abs() < 1e-3);
    assert!((lowered.origin.z() - level.origin.z()).abs() < 1e-3);
    let nearer = key(&mut harness, orbit, egui::Key::PageUp);
    assert!((moved(&lowered, &nearer, forward) - ZOOM_STEP).abs() < 1e-3);
    let farther = key(&mut harness, orbit, egui::Key::PageDown);
    assert!(moved(&nearer, &farther, forward) < 0.0);
    assert_eq!(ogre_at(&harness).as_deref(), Some(b"96 64 24".as_slice()));
    // A view is saved, left and brought back.
    let saved = key(&mut harness, shift, egui::Key::F2);
    let layout = *harness.state().as_ref().unwrap().shell().layout();
    let kept = layout.map_views.get(ViewSlot::Two).unwrap();
    assert_eq!(kept.origin, saved.origin);
    let elsewhere = key(&mut harness, alt, egui::Key::Num1);
    assert_ne!(elsewhere.origin, saved.origin);
    let restored = key(&mut harness, egui::Modifiers::NONE, egui::Key::F2);
    assert_eq!(restored.origin, saved.origin);
    assert!((restored.yaw.get() - saved.yaw.get()).abs() < 1e-3);
    assert!((restored.pitch.get() - saved.pitch.get()).abs() < 1e-3);
    // An empty slot's key changes nothing.
    let same = key(&mut harness, egui::Modifiers::NONE, egui::Key::F3);
    assert_eq!(same.origin, restored.origin);
    // With the keyboard in the command line, the view's keys are the field's.
    run_command(&mut harness, FOCUS_COMMAND_LINE);
    harness.run();
    let typing = key(&mut harness, alt, egui::Key::Num1);
    assert_eq!(typing.origin, restored.origin);
    // The same motions run from the command line by name.
    type_text(&mut harness, "map_top");
    press(&mut harness, egui::Key::Enter);
    harness.run();
    assert_eq!(camera(&harness).pitch.get(), 89.0);
}

// UI-23, MAP-20, #971: a tool is taken by its key while the map view has the keyboard,
// TrenchBroom's B, C and V and our own for the rest, and Escape gives the select tool back;
// a key the view takes itself is one a key taken anywhere gives way to there
#[test]
fn the_map_views_tools_are_taken_by_their_keys() {
    let dir = keep_copy("toolkeys");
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
    let tool = |harness: &Harness<'static, Option<App>>| {
        harness
            .state()
            .as_ref()
            .unwrap()
            .shell()
            .map_editor()
            .tools()
            .tool()
    };
    assert_eq!(tool(&harness), MapTool::Select);
    for (key, taken) in [
        (egui::Key::B, MapTool::Brush),
        (egui::Key::C, MapTool::Clip),
        (egui::Key::V, MapTool::Vertex),
        (egui::Key::M, MapTool::Move),
        (egui::Key::L, MapTool::Measure),
        (egui::Key::P, MapTool::Shape),
        (egui::Key::H, MapTool::Hull),
    ] {
        press(&mut harness, key);
        assert_eq!(tool(&harness), taken, "{key:?}");
    }
    press(&mut harness, egui::Key::Escape);
    assert_eq!(tool(&harness), MapTool::Select);
    // In the command line the letters are text, not tools.
    run_command(&mut harness, FOCUS_COMMAND_LINE);
    harness.run();
    type_text(&mut harness, "b");
    press(&mut harness, egui::Key::B);
    assert_eq!(tool(&harness), MapTool::Select);
    // Group's key is the view's; the command line's is not.
    let group = keymap::parse_keys("secondary-g").unwrap();
    let line = keymap::parse_keys("secondary-;").unwrap();
    for platform in [Platform::Mac, Platform::Other] {
        assert!(platform.is_view_key(group), "{platform:?}");
        assert!(!platform.is_view_key(line), "{platform:?}");
    }
    // Where Ctrl is the platform's modifier, go to line's Ctrl+G is Group's key in the view;
    // on a Mac, where Group is Cmd+G, it is not.
    let go_to_line = keymap::parse_keys("ctrl-g").unwrap();
    assert!(Platform::Other.is_view_key(go_to_line));
    assert!(!Platform::Mac.is_view_key(go_to_line));
    assert_eq!(
        keymap::parse_keys("-").map(|keys| keys.logical_key),
        Some(egui::Key::Minus)
    );
    assert_eq!(
        keymap::parse_keys("shift-alt-pageup").map(|keys| keys.logical_key),
        Some(egui::Key::PageUp)
    );
}

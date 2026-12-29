// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the window, driven a frame at a time with no screen: what they share is here, and each
//! topic has a file.

#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::arithmetic_side_effects,
    reason = "test code: a failed unwrap is a failed test; line numbers and depths are small, \
              and sizes are compared exactly as set"
)]

mod code;
mod command_line;
mod controls;
mod keys;
mod look;
mod map_brushes;
mod map_checks;
mod map_entities;
mod map_textures;
mod map_view;
mod palette;
mod panels;
mod playing;
mod projects;
mod window;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use eframe::egui;
use eframe::egui::accesskit::Role;
use eframe::egui::{Pos2, RawInput, Rect, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use qs_layout::{DockPanel, FOCUS_COMMAND_LINE};
use qs_map_edit::EntityIndex;
use qs_units::Vec3;
use serde_json::json;

use crate::App;
use crate::help::Topic;
use crate::icons::Icon;
use crate::map::tools::Readout;
use crate::strings::{Text, help_for};

/// The frames the whole window may take to settle in a test: egui styles a widget from its state
/// in the frame before, so a popup that appears asks for one frame more, the map's disk watch
/// asks for one after its interval, and a map budget made on its own thread asks for one when
/// it is shown (L-79).
pub(crate) const APP_STEPS: u64 = 8;

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// A fresh directory under the system's temporary folder, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("quakec-studio-{}-{name}-{n}", std::process::id()));
        let _ignored = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ignored = fs::remove_dir_all(&self.0);
    }
}

/// One headless frame of a 1440 by 900 window.
fn frame(ctx: &egui::Context, app: &mut App) {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(
            egui::Pos2::ZERO,
            Vec2::new(1440.0, 900.0),
        )),
        ..RawInput::default()
    };
    let mut output = ctx.run_ui(input, |ui| app.frame(ui));
    // No renderer takes the textures, so they are dropped here.
    output.textures_delta.clear();
}

/// The text of every string a frame painted.
fn painted(output: &egui::FullOutput) -> Vec<String> {
    fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(text) => out.push(text.galley.job.text.clone()),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| walk(shape, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for clipped in &output.shapes {
        walk(&clipped.shape, &mut out);
    }
    out
}

/// One frame with `events`, returning what it painted.
fn frame_with(ctx: &egui::Context, app: &mut App, events: Vec<egui::Event>) -> Vec<String> {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(
            egui::Pos2::ZERO,
            Vec2::new(1440.0, 900.0),
        )),
        events,
        ..RawInput::default()
    };
    let mut output = ctx.run_ui(input, |ui| app.frame(ui));
    output.textures_delta.clear();
    painted(&output)
}

fn labelled(icon: Icon, text: Text) -> String {
    format!("{} {}", icon.char(), text.get())
}

fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

/// Opens the palette and gives its search field the focus.
fn open_palette(ctx: &egui::Context, app: &mut App) {
    app.shell.open_palette();
    frame(ctx, app);
}

/// Runs frames until the check that the map can be finished and the map's budget, which a
/// compile or a leak check starts on their own threads (L-77, L-79), have answered, then until
/// the window settles. The threads take a different number of frames on each machine, and the
/// shell asks for a frame while they run, so `Harness::run` alone may give up before they
/// answer.
pub(crate) fn settle_playability(harness: &mut Harness<'static, Option<App>>) {
    harness.step();
    harness.step();
    while harness
        .state()
        .as_ref()
        .is_some_and(|app| app.shell().checking_playability() || app.shell().making_budget())
    {
        std::thread::yield_now();
        harness.step();
    }
    harness.run();
}

/// A kittest harness running the app with no file open, after its first frame.
pub(crate) fn accessible() -> Harness<'static, Option<App>> {
    let mut harness = Harness::builder()
        .with_size([1440.0, 900.0])
        .with_max_steps(APP_STEPS)
        .build_ui_state(
            |ui, app: &mut Option<App>| {
                if let Some(app) = app {
                    app.frame(ui);
                }
            },
            None,
        );
    let app = App::checked_on_the_frame(&harness.ctx, None).unwrap();
    *harness.state_mut() = Some(app);
    harness.run();
    harness
}

/// Shows `panel` in its dock through `view.show_panel`, keeping it shown when it already is
/// (P7-15), then runs a frame.
fn show_panel(harness: &mut Harness<'static, Option<App>>, panel: DockPanel) {
    run_command_with(
        harness,
        qs_layout::SHOW_PANEL,
        json!({ "panel": panel, "when_shown": "keep" }),
    );
}

/// Runs the command `id` with `params` in `harness`'s app, then a frame.
fn run_command_with(
    harness: &mut Harness<'static, Option<App>>,
    id: &str,
    params: serde_json::Value,
) {
    let app = harness.state_mut().as_mut().unwrap();
    app.shell.execute(id, params).unwrap();
    harness.run();
}

/// Runs the command `id` with no parameters in `harness`'s app, then a frame.
fn run_command(harness: &mut Harness<'static, Option<App>>, id: &str) {
    let app = harness.state_mut().as_mut().unwrap();
    app.shell.execute(id, json!({})).unwrap();
    harness.run();
}

/// A folder holding a game the preview can play: `id1/pak0.pak` and `id1/pak1.pak`.
fn game_folder(dir: &TempDir) -> PathBuf {
    let game = dir.0.join("quake");
    fs::create_dir_all(game.join("id1")).unwrap();
    fs::write(game.join("id1/pak0.pak"), b"PACK").unwrap();
    fs::write(game.join("id1/pak1.pak"), b"PACK").unwrap();
    game
}

/// The app with the ember fixture open at `src/weapons.qc`, the editor holding the keyboard.
fn ember_open() -> Harness<'static, Option<App>> {
    let mut harness = accessible();
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/ember");
    let app = harness.state_mut().as_mut().unwrap();
    app.shell_mut().open_project(&project).unwrap();
    app.shell_mut()
        .execute(
            "file.open",
            json!({ "path": project.join("src/weapons.qc") }),
        )
        .unwrap();
    harness.run();
    run_command(&mut harness, qs_layout::FOCUS_EDITOR);
    harness.run();
    harness
}

/// Runs git in `dir` as a person would; its stdout.
fn git_cli(dir: &Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("LC_ALL", "C")
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Makes `dir` a git repository with its own author, which signs nothing, so a commit needs
/// nothing of the machine's git settings.
pub(crate) fn git_init(dir: &Path) {
    git_cli(dir, &["init", "-q", "-b", "main"]);
    for (key, value) in [
        ("user.name", "Tester"),
        ("user.email", "tester@example.invalid"),
        ("commit.gpgsign", "false"),
        ("core.autocrlf", "false"),
    ] {
        git_cli(dir, &["config", key, value]);
    }
}

/// A copy of the map editor's fixture project in a fresh directory named `name`.
pub(crate) fn keep_copy(name: &str) -> PathBuf {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/keep");
    let dir = std::env::temp_dir().join(format!("qs-desktop-keep-{name}-{}", std::process::id()));
    let _gone = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("maps")).unwrap();
    for file in ["progs.src", "defs.qc", "world.qc", "maps/keep.map"] {
        fs::copy(fixture.join(file), dir.join(file)).unwrap();
    }
    dir
}

/// The open map's text in `harness`'s app.
fn map_text(harness: &Harness<'static, Option<App>>) -> String {
    let shell = harness.state().as_ref().unwrap().shell();
    let map = shell.session().context().workbench.map().unwrap();
    String::from_utf8(map.file().to_bytes()).unwrap()
}

/// Drags with the primary button from `from` to `to` in steps, holding `modifiers`.
fn drag(
    harness: &mut Harness<'static, Option<App>>,
    from: Pos2,
    to: Pos2,
    modifiers: egui::Modifiers,
) {
    harness.event(egui::Event::ModifiersChanged(modifiers));
    harness.hover_at(from);
    harness.run();
    harness.event(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers,
    });
    harness.run();
    for step in 1..=4_u8 {
        let t = f32::from(step) / 4.0;
        harness.hover_at(from + (to - from) * t);
        harness.run();
    }
    harness.event(egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers,
    });
    harness.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    harness.run();
    harness.run();
}

/// Where the map editor drew `entity`'s centre in `harness`'s last frame.
fn drawn_at(harness: &Harness<'static, Option<App>>, entity: usize) -> Pos2 {
    let shell = harness.state().as_ref().unwrap().shell();
    shell
        .map_editor()
        .drawn_at(EntityIndex::new(entity))
        .unwrap()
}

/// The keys and values of the open map's entity `entity` in `harness`'s app.
fn map_value(harness: &Harness<'static, Option<App>>, entity: usize, key: &str) -> Option<String> {
    let shell = harness.state().as_ref()?.shell();
    let map = shell.session().context().workbench.map()?;
    map.file()
        .entities
        .get(entity)?
        .value(key.as_bytes())
        .map(|value| String::from_utf8_lossy(value).into_owned())
}

/// A TrenchBroom map with two linked groups and a locked layer holding a light (P5-14).
const LINKED_MAP: &str = "{\n\"classname\" \"worldspawn\"\n}\n\
{\n\"classname\" \"func_group\"\n\"_tb_type\" \"_tb_group\"\n\"_tb_name\" \"group\"\n\"_tb_id\" \"1\"\n\
\"_tb_linked_group_id\" \"{38b3b39d-a165-4999-985d-d40563ce51c1}\"\n\
\"_tb_transformation\" \"1 0 0 128 0 1 0 0 0 0 1 0 0 0 0 1\"\n}\n\
{\n\"classname\" \"monster_army\"\n\"origin\" \"128 0 0\"\n\"_tb_group\" \"1\"\n}\n\
{\n\"classname\" \"func_group\"\n\"_tb_type\" \"_tb_group\"\n\"_tb_name\" \"group\"\n\"_tb_id\" \"2\"\n\
\"_tb_linked_group_id\" \"{38b3b39d-a165-4999-985d-d40563ce51c1}\"\n}\n\
{\n\"classname\" \"monster_army\"\n\"origin\" \"0 0 0\"\n\"_tb_group\" \"2\"\n}\n\
{\n\"classname\" \"func_group\"\n\"_tb_type\" \"_tb_layer\"\n\"_tb_name\" \"Lights\"\n\"_tb_id\" \"3\"\n\
\"_tb_layer_locked\" \"1\"\n}\n\
{\n\"classname\" \"light\"\n\"origin\" \"0 0 64\"\n\"_tb_layer\" \"3\"\n}\n";

/// The number of brushes of the open map's entity `entity` in `harness`'s app.
#[expect(
    clippy::indexing_slicing,
    reason = "test code: a missing entity is a failed test"
)]
fn brush_count(harness: &Harness<'static, Option<App>>, entity: usize) -> usize {
    let shell = harness.state().as_ref().unwrap().shell();
    let map = shell.session().context().workbench.map().unwrap();
    map.file().entities[entity].brushes().count()
}

/// Clicks with the primary button at `at` in `harness`'s app.
fn click_at(harness: &mut Harness<'static, Option<App>>, at: Pos2) {
    click_with(harness, at, egui::Modifiers::NONE);
}

/// Clicks with the primary button at `at` in `harness`'s app, `modifiers` held.
fn click_with(harness: &mut Harness<'static, Option<App>>, at: Pos2, modifiers: egui::Modifiers) {
    harness.hover_at(at);
    harness.event(egui::Event::ModifiersChanged(modifiers));
    harness.run();
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        });
    }
    harness.run();
    harness.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    harness.run();
}

/// What the Move or Measure tool of `harness`'s app last showed.
fn shown(harness: &Harness<'static, Option<App>>) -> Option<Readout> {
    harness
        .state()
        .as_ref()?
        .shell()
        .map_editor()
        .tools()
        .shown()
}

/// Of the nodes labelled `label`, the lowest on screen: below the view, where the browsers are.
fn lowest<'h>(
    harness: &'h Harness<'static, Option<App>>,
    label: &'h str,
) -> egui_kittest::Node<'h> {
    harness
        .query_all_by_label(label)
        .max_by(|a, b| a.rect().center().y.total_cmp(&b.rect().center().y))
        .unwrap()
}

/// Whether `harness` shows the help button for `topic`.
fn has_help(harness: &Harness<'static, Option<App>>, topic: Topic) -> bool {
    let name = help_for(topic.title().get());
    harness
        .query_all_by_label(&name)
        .any(|node| node.accesskit_node().role() == Role::Button)
}

/// Puts the map editor's camera where it started before P7-13 kept it inside the player's
/// room: 128 units behind the keep's player start, outside the west wall, as the tests that aim
/// their clicks from there were written for.
fn outside_the_keep(harness: &mut Harness<'static, Option<App>>) {
    let mut camera =
        qs_render::Camera::new(Vec3::new(-320.0, 0.0, 88.0), qs_render::Degrees::new(0.0));
    camera.pitch = qs_render::Degrees::new(15.0);
    harness
        .state_mut()
        .as_mut()
        .unwrap()
        .shell
        .set_map_camera(camera);
    harness.run();
}

/// Types `text` in the focused field, then a frame.
fn type_text(harness: &mut Harness<'static, Option<App>>, text: &str) {
    harness.event(egui::Event::Text(text.to_owned()));
    harness.run();
}

/// Presses `key` with no modifier, then a frame.
fn press(harness: &mut Harness<'static, Option<App>>, key: egui::Key) {
    harness.key_press(key);
    harness.run();
}

/// The keep project with its map open, the camera outside the keep and entity `selected`
/// selected (UI-24's tests).
fn keep_with_selected(name: &str, selected: usize) -> Harness<'static, Option<App>> {
    keep_open_with_selected(&keep_copy(name), selected)
}

/// The keep project at `dir` opened, its map open and entity `selected` selected.
fn keep_open_with_selected(dir: &Path, selected: usize) -> Harness<'static, Option<App>> {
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
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("map.select", json!({ "entity": selected }))
        .unwrap();
    harness.run();
    harness.run();
    harness
}

/// The app on a copy of the keep fixture, named `name`, with its project open, the command
/// line holding the keyboard.
fn keep_on_the_line(name: &str) -> (Harness<'static, Option<App>>, PathBuf) {
    let dir = keep_copy(name);
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    harness.run();
    run_command(&mut harness, FOCUS_COMMAND_LINE);
    harness.run();
    (harness, dir)
}

// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::arithmetic_side_effects,
    reason = "test code: a failed unwrap is a failed test; line numbers and depths are small, \
              and sizes are compared exactly as set"
)]

use qs_map_edit::testing::level_bsp;
use qs_units::{Axis, DVec3, Vec3};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use eframe::egui::accesskit::{Role, Toggled};
use eframe::egui::{self, FontId, Pos2, RawInput, Rect, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{By, NodeT as _, Queryable as _};
use qs_commands::Precondition;
use qs_commands::palette::search;
use qs_commands::params::{self, Input, Offer, SourceValues, ValueSource};
use qs_commands::remote::{Client, Host};
use qs_layout::{
    DockPanel, FOCUS_COMMAND_LINE, Focus, Layout, ORBIT_STEP, PAN_STEP, Panel, StandardView,
    ViewSlot, ZOOM_STEP,
};
use qs_map_edit::EntityIndex;
use qs_map_edit::texture_import::project_wad;
use qs_wad::write::WadBuilder;
use qs_workbench::debug::Location;
use qs_workbench::engine::BotSkillParam;
use qs_workbench::game_files::{GameFiles, GameState};
use qs_workbench::map_budget::{Engine, MapLimit, Used};
use qs_workbench::map_playable::ExitReach;
use qs_workbench::terminal::RunTaskParams;
use qs_workbench::{GameMode, PlayState};
use serde_json::json;

use crate::command_line::CommandLineView;
use crate::debugger::place;
use crate::display::Display;
use crate::editor::Request;
use crate::features::{panel_command, panel_topic};
use crate::help::Topic;
use crate::icons::{ICON_BUTTON, Icon, ROW};
use crate::keymap::{self, Platform};
use crate::launch::{Launch, forward_paths};
use crate::map_editor::MIN_VIEW_HEIGHT;
use crate::map_tools::{MapTool, Readout};
use crate::menu::{self, Item, MenuChoice};
use crate::palette::highlighted;
use crate::play_installed::PlayInstalled;
use crate::shell::{
    CentreTab, EDITOR_AREA, PointerHeld, Shell, ZoomStep, commanded_size, dragged_size,
};
use crate::strings::{
    Text, command_count, command_ran, command_unknown, exit_status, game_mode, help_for, icon_hint,
    match_count, menu_title, missing_textures, panel_button, replace_with, review_waiting,
    select_all_of, version_line,
};
use crate::theme::{Contrast, Mode, Motion, Theme, ThemeError, Token, semibold};
use crate::{App, AppError};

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

// UI-2: the window starts and draws its toolbar, panels and status bar without a display.
#[test]
fn the_window_draws_headless() {
    let ctx = egui::Context::default();
    let mut app = App::checked_on_the_frame(&ctx, None).unwrap();
    for _ in 0..3 {
        frame(&ctx, &mut app);
    }
    assert_eq!(*app.shell().layout(), Layout::default());
}

// UI-2: a panel toggle is a command, and the layout written back is the one read at the next
// start.
#[test]
fn the_layout_persists_across_restarts() {
    let dir = TempDir::new("restart");
    let file = qs_layout::layout_path(dir.path());
    let ctx = egui::Context::default();
    let mut app = App::checked_on_the_frame(&ctx, Some(file.clone())).unwrap();
    frame(&ctx, &mut app);
    app.shell.toggle(Panel::Right).unwrap();
    app.shell.toggle(Panel::Bottom).unwrap();
    app.shell.resize(Panel::Left, 300.0).unwrap();
    assert!(app.shell().session().undo_depth() == 0);
    frame(&ctx, &mut app);
    let written = Layout::read(&file).unwrap();
    assert!(!written.right.visible && !written.bottom.visible && written.left.visible);
    let ctx = egui::Context::default();
    let mut again = App::checked_on_the_frame(&ctx, Some(file.clone())).unwrap();
    assert_eq!(again.shell().layout(), &written);
    frame(&ctx, &mut again);
    // A file that is not a layout starts the default layout.
    fs::write(&file, "not a layout").unwrap();
    let ctx = egui::Context::default();
    let app = App::checked_on_the_frame(&ctx, Some(file)).unwrap();
    assert_eq!(*app.shell().layout(), Layout::default());
}

// UI-2: every panel can be hidden and shown again.
#[test]
fn every_panel_toggles() {
    let ctx = egui::Context::default();
    let mut app = App::checked_on_the_frame(&ctx, None).unwrap();
    for panel in Panel::ALL {
        app.shell.toggle(panel).unwrap();
        frame(&ctx, &mut app);
        assert!(!app.shell().layout().panel(panel).visible);
        app.shell.toggle(panel).unwrap();
        frame(&ctx, &mut app);
        assert!(app.shell().layout().panel(panel).visible);
    }
    assert!(app.shell.resize(Panel::Bottom, 10.0).is_err());
}

// No spec statement: AGT-7, a command another process sends over the app's socket runs in the
// window's session on the next frame, and its answer goes back
#[test]
fn a_command_sent_over_the_socket_runs_in_the_window() {
    let dir = TempDir::new("socket");
    let socket = if cfg!(windows) {
        PathBuf::from(format!(
            r"\\.\pipe\quakec-studio-test-{}",
            std::process::id()
        ))
    } else {
        dir.path().join("app.sock")
    };
    let ctx = egui::Context::default();
    let mut app = App::checked_on_the_frame(&ctx, None).unwrap();
    let (woken, wake) = std::sync::mpsc::channel();
    let host = Host::listen(&socket, move || {
        let _sent = woken.send(());
    })
    .unwrap();
    app.shell_mut().set_host(host);
    let client = std::thread::spawn(move || {
        let mut client = Client::connect(&socket).unwrap();
        client
            .execute("view.toggle_panel", json!({ "panel": "left" }))
            .unwrap()
    });
    // L-254: while others cover the window eframe draws nothing and runs the app's logic alone,
    // which asks for a frame once a command waits, and not before or after.
    let hidden_logic = |app: &mut App, occluded| {
        let mut input = egui::RawInput::default();
        let window = input.viewports.entry(egui::ViewportId::ROOT).or_default();
        window.minimized = Some(false);
        window.occluded = Some(occluded);
        let mut native = eframe::Frame::_new_kittest();
        let output = ctx.run_logic(&input, |ctx| eframe::App::logic(app, ctx, &mut native));
        let sent = output.viewport_commands.get(&egui::ViewportId::ROOT);
        sent.is_some_and(|sent| sent.contains(&egui::ViewportCommand::RequestPaintWhileHidden))
    };
    wake.recv().unwrap();
    assert!(
        !hidden_logic(&mut app, false),
        "a window in sight is drawn anyway"
    );
    assert!(
        hidden_logic(&mut app, true),
        "a covered one asks for a frame"
    );
    frame(&ctx, &mut app);
    let shown = client.join().unwrap().unwrap();
    assert_eq!(shown.get("visible"), Some(&json!(false)), "{shown}");
    assert!(!app.shell().layout().panel(Panel::Left).visible);
    assert!(
        !hidden_logic(&mut app, true),
        "nothing waits once it is answered"
    );
}

// UI-15: both themes have every colour the app draws with, from docs/design/tokens.toml.
#[test]
fn both_themes_load_from_the_tokens() {
    let dark = Theme::load(Mode::Dark).unwrap();
    let light = Theme::load(Mode::Light).unwrap();
    assert_eq!(
        dark.color(Token::Accent),
        egui::Color32::from_rgb(0xEE, 0x8B, 0x45)
    );
    assert_eq!(
        light.color(Token::Accent),
        egui::Color32::from_rgb(0xA8, 0x4D, 0x16)
    );
    assert_eq!(
        dark.color(Token::SurfacePanel),
        egui::Color32::from_rgb(0x21, 0x1F, 0x1E)
    );
    for token in Token::ALL {
        assert_ne!(dark.color(token), egui::Color32::MAGENTA, "{token:?}");
        assert_ne!(dark.color(token), light.color(token), "{token:?}");
    }
    assert_eq!(dark.type_scale.body.size, 13.0);
    assert_eq!(dark.size.toolbar, 44.0);
    assert_eq!(
        (dark.space(0), dark.space(4), dark.space(9)),
        (4.0, 24.0, 24.0)
    );
}

// ADR-0010: the bundled fonts draw the interface, code, headings and every icon.
#[test]
fn the_bundled_fonts_have_every_glyph() {
    let ctx = egui::Context::default();
    let theme = Theme::load(Mode::Dark).unwrap();
    theme.apply(&ctx);
    // New fonts take effect at the start of the next frame.
    for _ in 0..2 {
        let mut output = ctx.run_ui(RawInput::default(), |_| {});
        output.textures_delta.clear();
    }
    // egui's `has_glyph` is false for a character the family's first face draws, which is
    // also its replacement face, so it shows only that an icon comes from the Lucide face
    // after it rather than falling back.
    ctx.fonts_mut(|fonts| {
        for family in [
            FontId::proportional(13.0),
            FontId::monospace(13.0),
            FontId::new(12.0, semibold()),
        ] {
            for icon in Icon::ALL {
                assert!(
                    fonts.has_glyph(&family, icon.char()),
                    "{icon:?} in {family:?}"
                );
            }
        }
    });
    let definitions = Theme::fonts();
    assert_eq!(definitions.font_data.len(), 5);
    assert_eq!(definitions.families.len(), 3);
    let icons: BTreeSet<char> = Icon::ALL.iter().map(|icon| icon.char()).collect();
    assert_eq!(icons.len(), Icon::ALL.len());
}

// CONV-16: every string the window shows is in the catalog, once.
#[test]
fn the_catalog_holds_each_string_once() {
    let texts: BTreeSet<&str> = Text::ALL.iter().map(|text| text.get()).collect();
    assert_eq!(texts.len(), Text::ALL.len());
    assert!(texts.iter().all(|text| !text.trim().is_empty()));
}

/// Whether the string literals on `code` hold words: a format string of placeholders and
/// punctuation, such as `"{}: {error}"`, holds none.
fn has_words(code: &str) -> bool {
    code.split('"').skip(1).step_by(2).any(|literal| {
        let mut depth = 0_u32;
        literal.chars().any(|c| match c {
            '{' => {
                depth += 1;
                false
            }
            '}' => {
                depth = depth.saturating_sub(1);
                false
            }
            c => depth == 0 && c.is_alphabetic(),
        })
    })
}

/// The lines of `source` that hold a string literal with words in it, other than comments,
/// attributes and log lines, which are for developers and are never shown.
fn literal_lines(source: &str) -> Vec<(usize, &str)> {
    let mut in_attribute = false;
    source
        .lines()
        .enumerate()
        .filter(|(_, line)| {
            let code = line.split("//").next().unwrap_or_default().trim();
            if code.starts_with("#[") || in_attribute {
                in_attribute = !code.ends_with(")]") && !code.ends_with(']');
                return false;
            }
            !code.contains("tracing::") && has_words(code)
        })
        .map(|(index, line)| (index + 1, line))
        .collect()
}

// CONV-16: the UI modules hold no string literal; their text comes from the catalog.
#[test]
fn the_ui_code_has_no_string_literals() {
    for (name, source) in [
        ("shell.rs", include_str!("shell.rs")),
        ("entities.rs", include_str!("entities.rs")),
        ("debugger.rs", include_str!("debugger.rs")),
        ("finder.rs", include_str!("finder.rs")),
        ("game_guide.rs", include_str!("game_guide.rs")),
        ("palette.rs", include_str!("palette.rs")),
        ("command_line.rs", include_str!("command_line.rs")),
        ("terminal.rs", include_str!("terminal.rs")),
        ("picker.rs", include_str!("picker.rs")),
        ("git_panel.rs", include_str!("git_panel.rs")),
        ("features.rs", include_str!("features.rs")),
        ("agent/feature.rs", include_str!("agent/feature.rs")),
        ("project/feature.rs", include_str!("project/feature.rs")),
        ("multibuffer.rs", include_str!("multibuffer.rs")),
        ("project.rs", include_str!("project.rs")),
        ("editor.rs", include_str!("editor.rs")),
        ("editors.rs", include_str!("editors.rs")),
        ("code_style.rs", include_str!("code_style.rs")),
        ("menu.rs", include_str!("menu.rs")),
        ("map_editor.rs", include_str!("map_editor.rs")),
        ("map_feature.rs", include_str!("map_feature.rs")),
        ("map_browser.rs", include_str!("map_browser.rs")),
        ("map_fields.rs", include_str!("map_fields.rs")),
        ("map_groups.rs", include_str!("map_groups.rs")),
        ("map_outline.rs", include_str!("map_outline.rs")),
        ("lib.rs", include_str!("lib.rs")),
        ("main.rs", include_str!("main.rs")),
    ] {
        let found = literal_lines(source);
        assert!(found.is_empty(), "{name} has string literals: {found:?}");
    }
    // The check finds one.
    let found = literal_lines(
        "ui.label(\"Play\");\n// \"comment\"\ntracing::warn!(\"log\");\n#[expect(\n  reason = \"why\"\n)]\neprintln!(\"{}: {error}\", x);\n",
    );
    assert_eq!(found, [(1, "ui.label(\"Play\");")]);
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

// UI-2: the window paints the toolbar, every panel's heading and placeholder, the centre and
// the status bar, from the catalog.
#[test]
fn the_window_paints_every_region() {
    let ctx = egui::Context::default();
    let mut app = App::checked_on_the_frame(&ctx, None).unwrap();
    frame_with(&ctx, &mut app, Vec::new());
    let texts = frame_with(&ctx, &mut app, Vec::new());
    let mut expected: Vec<String> = [
        Text::PreviewHost,
        Text::PreviewDocked,
        Text::Project,
        Text::NoProject,
        Text::NotPlaying,
        Text::Properties,
        Text::Console,
        Text::UnmetGame,
        Text::Editor,
        Text::Game,
        Text::WelcomeTitle,
        Text::PreviewStopped,
    ]
    .iter()
    .map(|text| text.get().to_owned())
    .collect();
    expected.extend([
        labelled(Icon::Play, Text::Play),
        labelled(Icon::Pause, Text::Pause),
        labelled(Icon::Step, Text::Step),
        labelled(Icon::Restart, Text::RestartMap),
        labelled(Icon::Search, Text::SearchCommands),
        format!("{} 0", Icon::Error.char()),
        format!("{} 0", Icon::Warning.char()),
        Icon::PanelLeft.char().to_string(),
    ]);
    for text in &expected {
        assert!(texts.contains(text), "{text:?} not painted in {texts:?}");
    }
    // A hidden panel paints nothing.
    app.shell.toggle(Panel::Left).unwrap();
    for _ in 0..30 {
        frame_with(&ctx, &mut app, Vec::new());
    }
    let texts = frame_with(&ctx, &mut app, Vec::new());
    assert!(
        !texts.contains(&Text::NoProject.get().to_owned()),
        "{texts:?}"
    );
}

// UI-2: a size that moves while the pointer is held is a drag of the panel's edge; one that
// moves without it, by less than half a point, or on the first frame is not.
#[test]
fn only_a_drag_resizes_a_panel() {
    assert_eq!(dragged_size(Some(240.0), Some(260.0), true), Some(260.0));
    assert_eq!(dragged_size(Some(240.0), Some(220.0), true), Some(220.0));
    assert_eq!(dragged_size(Some(240.0), Some(240.5), true), Some(240.5));
    assert_eq!(dragged_size(Some(240.0), Some(240.4), true), None);
    assert_eq!(dragged_size(Some(240.0), Some(260.0), false), None);
    assert_eq!(dragged_size(None, Some(260.0), true), None);
    assert_eq!(dragged_size(Some(240.0), None, true), None);
}

// UI-2: the layout is written once a change is made and no drag is under way, and only once.
#[test]
fn the_layout_is_written_after_a_drag_not_during_it() {
    let dir = TempDir::new("drag");
    let file = qs_layout::layout_path(dir.path());
    let ctx = egui::Context::default();
    let mut app = App::checked_on_the_frame(&ctx, Some(file.clone())).unwrap();
    app.shell.resize(Panel::Left, 300.0).unwrap();
    app.shell.save_if_changed(PointerHeld::Down);
    assert!(!file.exists(), "written during the drag");
    app.shell.save_if_changed(PointerHeld::Up);
    assert_eq!(Layout::read(&file).unwrap().left.size, 300.0);
    fs::remove_file(&file).unwrap();
    app.shell.save_if_changed(PointerHeld::Up);
    assert!(!file.exists(), "written again with nothing changed");
}

// UI-2: a size within half a point of the panel's is not a resize.
#[test]
fn a_resize_under_half_a_point_changes_nothing() {
    let ctx = egui::Context::default();
    let mut app = App::checked_on_the_frame(&ctx, None).unwrap();
    app.shell.resize(Panel::Right, 320.4).unwrap();
    assert_eq!(app.shell().layout().right.size, 320.0);
    app.shell.resize(Panel::Right, 319.6).unwrap();
    assert_eq!(app.shell().layout().right.size, 320.0);
    app.shell.resize(Panel::Right, 320.5).unwrap();
    assert_eq!(app.shell().layout().right.size, 320.5);
}

#[test]
fn errors_say_what_went_wrong() {
    let missing = ThemeError::Missing {
        mode: Mode::Light,
        token: Token::Accent,
    };
    assert_eq!(missing.to_string(), "the Light theme has no accent colour");
    let bad = ThemeError::BadColor {
        token: Token::Text,
        value: "red".to_owned(),
    };
    assert_eq!(bad.to_string(), "colour text is \"red\", not #RRGGBB");
    assert_eq!(
        AppError::Theme(missing).to_string(),
        "the Light theme has no accent colour"
    );
    let ctx = egui::Context::default();
    let mut app = App::checked_on_the_frame(&ctx, None).unwrap();
    let error = app.shell.resize(Panel::Left, 1.0).unwrap_err();
    assert!(error.to_string().contains("at least 120 points"), "{error}");
    assert!(std::error::Error::source(&error).is_some());
}

// UI-2: a panel resized by its command, not by a drag, is drawn at the new size.
#[test]
fn a_panel_resized_by_command_is_drawn_at_its_size() {
    let ctx = egui::Context::default();
    let mut app = App::checked_on_the_frame(&ctx, None).unwrap();
    frame(&ctx, &mut app);
    app.shell.resize(Panel::Left, 300.0).unwrap();
    app.shell.resize(Panel::Bottom, 260.0).unwrap();
    frame(&ctx, &mut app);
    frame(&ctx, &mut app);
    assert_eq!(app.shell.drawn[0], Some(300.0));
    assert_eq!(app.shell.drawn[2], Some(260.0));
    assert!((app.shell().layout().left.size - 300.0).abs() < f32::EPSILON);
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

// UI-10: every registered command is the palette's first match for its own id, and Enter on
// it runs it or asks for its parameters.
#[test]
fn every_registered_command_is_reachable_from_the_palette() {
    let ctx = egui::Context::default();
    let mut app = App::checked_on_the_frame(&ctx, None).unwrap();
    let ids: Vec<String> = app
        .shell()
        .session()
        .registry()
        .commands()
        .map(|c| c.id().as_str().to_owned())
        .collect();
    assert!(ids.len() >= 5, "the built-in and the layout commands");
    let all = search(app.shell().session().registry().commands(), "");
    assert_eq!(all.len(), ids.len(), "an empty query lists them all");
    for id in &ids {
        let found = search(app.shell().session().registry().commands(), id);
        assert_eq!(
            found.first().map(|m| m.info.id().as_str()),
            Some(id.as_str())
        );
        open_palette(&ctx, &mut app);
        frame_with(&ctx, &mut app, vec![egui::Event::Text(id.clone())]);
        frame_with(
            &ctx,
            &mut app,
            vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
        );
        let palette = &mut app.shell.palette;
        let prompted = palette.prompt_mut().map(|p| p.id.as_str().to_owned());
        let ran = !palette.is_open() || palette.error().is_some();
        assert!(
            prompted.as_deref() == Some(id.as_str()) || (prompted.is_none() && ran),
            "{id}: prompted {prompted:?}, ran {ran}"
        );
        app.shell.palette.close();
    }
}

// No spec statement: L-114, UI-25: with no project open, every command that needs one is in the
// palette greyed, announced disabled with the reason; Enter on it shows the reason and runs
// nothing
#[test]
fn the_palette_greys_the_commands_that_need_a_project() {
    let mut harness = accessible();
    let shell = &harness.state().as_ref().unwrap().shell;
    assert!(shell.session().context().workbench.root().is_none());
    let needing: Vec<String> = shell
        .session()
        .registry()
        .commands()
        .filter(|info| info.preconditions().contains(&Precondition::Project))
        .map(|info| info.id().as_str().to_owned())
        .collect();
    assert!(needing.iter().any(|id| id == qs_workbench::PLAY));
    let reason = Text::UnmetProject.get();
    for id in &needing {
        harness.state_mut().as_mut().unwrap().shell.open_palette();
        harness.run();
        harness.event(egui::Event::Text(id.clone()));
        harness.run();
        let named = format!("{id}: ");
        let row = harness.get(By::new().role(Role::Button).label_contains(&named));
        let label = row.accesskit_node().label().unwrap_or_default();
        assert!(label.ends_with(reason), "{id}: {label}");
        assert!(row.accesskit_node().is_disabled(), "{id} is greyed");
        harness.key_press(egui::Key::Enter);
        harness.run();
        let palette = &harness.state().as_ref().unwrap().shell.palette;
        assert!(palette.is_open(), "{id} did not run");
        assert_eq!(palette.error(), Some(reason), "{id}");
        // Moving off the greyed command takes its reason away.
        harness.key_press(egui::Key::ArrowDown);
        harness.run();
        let palette = &harness.state().as_ref().unwrap().shell.palette;
        assert_eq!(palette.error(), None, "{id}");
        harness.state_mut().as_mut().unwrap().shell.palette.close();
        harness.run();
    }
    let undo = harness
        .state()
        .as_ref()
        .unwrap()
        .shell
        .session()
        .undo_depth();
    assert_eq!(undo, 0);
}

// No spec statement: L-247, UI-25: with no project open, game.play_installed is in the palette
// enabled, and Enter on it opens the Play Installed Game dialog, which the File menu names too
#[test]
fn the_palette_offers_play_installed_game_with_no_project() {
    let mut harness = accessible();
    let id = qs_workbench::PLAY_INSTALLED;
    {
        let shell = &harness.state().as_ref().unwrap().shell;
        assert!(shell.session().context().workbench.root().is_none());
    }
    harness.state_mut().as_mut().unwrap().shell.open_palette();
    harness.run();
    harness.event(egui::Event::Text(id.to_owned()));
    harness.run();
    let named = format!("{id}: ");
    let row = harness.get(By::new().role(Role::Button).label_contains(&named));
    assert!(!row.accesskit_node().is_disabled(), "{id} is offered");
    harness.key_press(egui::Key::Enter);
    harness.run();
    let shell = &harness.state().as_ref().unwrap().shell;
    assert!(!shell.palette.is_open());
    assert!(
        matches!(shell.play_installed, PlayInstalled::Shown { .. }),
        "the dialog is open"
    );
    harness.get_by_label(Text::PlayInstalledHeading.get());
    let in_file_menu = menu::MENUS.iter().any(|menu| {
        menu.title == Text::File
            && menu
                .items
                .iter()
                .any(|item| matches!(item, Item::Choice(choice) if choice.command() == id))
    });
    assert!(in_file_menu, "File, Play Installed Game");
}

// UI-10: a command with parameters asks for them, and runs with what was entered.
#[test]
fn the_palette_asks_for_parameters_and_runs_the_command() {
    let ctx = egui::Context::default();
    let mut app = App::checked_on_the_frame(&ctx, None).unwrap();
    open_palette(&ctx, &mut app);
    frame_with(
        &ctx,
        &mut app,
        vec![egui::Event::Text("toggle panel".to_owned())],
    );
    frame_with(
        &ctx,
        &mut app,
        vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
    );
    let painted = frame_with(&ctx, &mut app, Vec::new());
    assert!(
        painted.iter().any(|t| t == "panel"),
        "the field is drawn: {painted:?}"
    );
    assert!(painted.iter().any(|t| t == "bottom"), "with its choices");
    frame_with(
        &ctx,
        &mut app,
        vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
    );
    assert_eq!(app.shell.palette.error(), Some("`panel` is required"));
    assert!(app.shell.palette.is_open());
    let prompt = app.shell.palette.prompt_mut().unwrap();
    assert_eq!(prompt.id.as_str(), "view.toggle_panel");
    prompt.inputs = vec![Input::Choice(Some(2))];
    frame_with(
        &ctx,
        &mut app,
        vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
    );
    assert!(!app.shell.palette.is_open(), "it closes after running");
    assert!(
        !app.shell().layout().bottom.visible,
        "the bottom panel was toggled"
    );
}

// UI-10: Escape leaves the prompt for the list and closes the list; the arrow keys pick a row.
#[test]
fn the_palette_keys_move_go_back_and_close() {
    let ctx = egui::Context::default();
    let mut app = App::checked_on_the_frame(&ctx, None).unwrap();
    frame_with(
        &ctx,
        &mut app,
        vec![key(
            egui::Key::P,
            egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        )],
    );
    assert!(app.shell.palette.is_open(), "Cmd+Shift+P opens it");
    // The first command in id order that can run now and asks for parameters, and how far
    // down it is.
    let mut infos: Vec<_> = app.shell().session().registry().commands().collect();
    infos.sort_by(|a, b| a.id().as_str().cmp(b.id().as_str()));
    let (downs, asking) = infos
        .iter()
        .enumerate()
        .find(|(_, info)| {
            !params::fields(info.params()).is_empty()
                && app.shell().session().unmet_precondition(info).is_none()
        })
        .map(|(index, info)| (index, info.id().as_str().to_owned()))
        .unwrap();
    let none = egui::Modifiers::NONE;
    frame_with(&ctx, &mut app, vec![key(egui::Key::ArrowUp, none)]);
    for _ in 0..downs {
        frame_with(&ctx, &mut app, vec![key(egui::Key::ArrowDown, none)]);
    }
    frame_with(&ctx, &mut app, vec![key(egui::Key::Enter, none)]);
    let prompt = app
        .shell
        .palette
        .prompt_mut()
        .map(|p| p.id.as_str().to_owned());
    assert_eq!(
        prompt.as_deref(),
        Some(asking.as_str()),
        "the first command in id order that can run now and asks for parameters"
    );
    frame_with(&ctx, &mut app, vec![key(egui::Key::Escape, none)]);
    assert!(app.shell.palette.prompt_mut().is_none(), "back to the list");
    assert!(app.shell.palette.is_open());
    frame_with(&ctx, &mut app, vec![key(egui::Key::Escape, none)]);
    assert!(!app.shell.palette.is_open(), "closed");
    open_palette(&ctx, &mut app);
    frame_with(&ctx, &mut app, vec![egui::Event::Text("zzzz".to_owned())]);
    let painted = frame_with(&ctx, &mut app, Vec::new());
    assert!(painted.iter().any(|t| t == Text::PaletteNoMatch.get()));
    frame_with(&ctx, &mut app, vec![key(egui::Key::Enter, none)]);
    assert!(
        app.shell.palette.is_open(),
        "Enter with no match does nothing"
    );
}

// UI-10: each row shows its command's id and shortcut, and the count of matches.
#[test]
fn a_row_shows_the_id_and_the_shortcut() {
    let ctx = egui::Context::default();
    let mut app = App::checked_on_the_frame(&ctx, None).unwrap();
    open_palette(&ctx, &mut app);
    let painted = frame_with(&ctx, &mut app, vec![egui::Event::Text("undo".to_owned())]);
    let painted = [painted, frame_with(&ctx, &mut app, Vec::new())].concat();
    let undo = ctx.format_shortcut(&keymap::shortcut("edit.undo").unwrap());
    assert!(painted.contains(&undo), "{undo:?} in {painted:?}");
    assert!(painted.iter().any(|t| t == "edit.undo"));
    let registry = app.shell().session().registry();
    let total = registry.commands().count();
    let shown = search(registry.commands(), "undo").len();
    let count = command_count(shown, total);
    assert!(painted.contains(&count), "{count:?} in {painted:?}");
}

// PRIN-3: every key binding runs a registered command that needs no parameter (P4-32:
// `editor.go_to_line`'s line is optional, and without it the window asks for one).
#[test]
fn every_binding_names_a_registered_command_without_parameters() {
    let ctx = egui::Context::default();
    let app = App::checked_on_the_frame(&ctx, None).unwrap();
    let registry = app.shell().session().registry();
    for binding in keymap::bindings() {
        let info = registry
            .commands()
            .find(|c| c.id().as_str() == binding.command)
            .expect("every binding's command is registered");
        let required = info.params().get("required").and_then(|r| r.as_array());
        assert!(
            required.is_none_or(Vec::is_empty),
            "{} needs no parameter",
            binding.command
        );
        assert!(keymap::bindable(registry, binding.command));
        assert_eq!(keymap::shortcut(binding.command), Some(binding.shortcut));
    }
    assert_eq!(keymap::shortcut("view.toggle_panel"), None);
}

// No spec statement: P7-17, the acceptance criterion: every menu item that is not the system's
// own names a command of the registry, a command item one that takes no parameter and has a
// title, each once; and every command with a default key is an item of a menu
#[test]
fn every_menu_item_is_a_command_and_every_keyed_command_is_in_a_menu() {
    let ctx = egui::Context::default();
    let app = App::checked_on_the_frame(&ctx, None).unwrap();
    let registry = app.shell().session().registry();
    let mut in_menus = BTreeSet::new();
    let mut titles = BTreeSet::new();
    for spec in menu::MENUS {
        assert!(!spec.items.is_empty(), "{:?}", spec.title);
        for item in spec.flat() {
            let command = match item {
                Item::Command(id) => {
                    assert!(keymap::bindable(registry, id), "{id} takes no parameter");
                    let title = menu_title(id);
                    assert!(title.is_some(), "{id} has a title");
                    let title = title.unwrap_or_default();
                    assert!(titles.insert(title), "{title} is one item");
                    assert!(in_menus.insert(id), "{id} is one item");
                    id
                }
                Item::Choice(choice) => {
                    assert!(titles.insert(choice.title().get()), "{choice:?}");
                    in_menus.insert(choice.command());
                    choice.command()
                }
                Item::System(_) | Item::Separator | Item::MapViewKeys(_) => continue,
            };
            assert!(registry.get(command).is_some(), "{command} is registered");
        }
    }
    for key in qs_layout::DEFAULT_KEYS {
        assert!(
            in_menus.contains(key.command),
            "{} is in a menu",
            key.command
        );
    }
    // The app's own menu comes first, and the Window and Help menus last, as on every Mac.
    let roles: Vec<menu::Role> = menu::MENUS.iter().map(|spec| spec.role).collect();
    assert_eq!(roles.first(), Some(&menu::Role::App));
    assert_eq!(
        roles.get(roles.len() - 2..),
        Some(&[menu::Role::Window, menu::Role::Help][..])
    );
}

// No spec statement: P7-17: an item with a key gives the key to the window, which does what
// the key does where the keyboard is; an item with none runs its command or is carried out
// the window's way; and Help, About opens the window with the app's name, version, copyright,
// license and links
#[test]
fn a_chosen_menu_item_presses_its_key_or_runs_its_command() {
    type Chosen = Vec<menu::Chosen>;
    let mut harness = Harness::builder()
        .with_size([1440.0, 900.0])
        .build_ui_state(
            |ui, (app, chosen): &mut (Option<App>, Chosen)| {
                if let Some(app) = app {
                    app.frame_after(ui, std::mem::take(chosen));
                }
            },
            (None, Vec::new()),
        );
    harness.state_mut().0 = Some(App::checked_on_the_frame(&harness.ctx, None).unwrap());
    harness.run();
    let choose = |harness: &mut Harness<'static, (Option<App>, Chosen)>, chosen| {
        harness.state_mut().1.push(chosen);
        harness.run();
        harness.run();
    };
    assert!(harness.query_by_label(Text::AboutCopyright.get()).is_none());
    choose(&mut harness, menu::Chosen::Run(qs_layout::ABOUT));
    harness.get_by_label(Text::AboutCopyright.get());
    harness.get_by_label(Text::AboutLicense.get());
    harness.get_by_label(&version_line(env!("CARGO_PKG_VERSION")));
    harness.get_by_role_and_label(Role::Link, Text::AboutSite.get());
    harness.get_by_role_and_label(Role::Link, Text::AboutSource.get());
    harness.get_by_label(Text::AboutClose.get()).click();
    harness.run();
    assert!(harness.query_by_label(Text::AboutCopyright.get()).is_none());

    let layout = |harness: &Harness<'static, (Option<App>, Chosen)>| {
        *harness.state().0.as_ref().unwrap().shell().layout()
    };
    let before = layout(&harness);
    choose(
        &mut harness,
        menu::Chosen::Choice(MenuChoice::Toggle(Panel::Left)),
    );
    assert_ne!(
        layout(&harness).panel(Panel::Left).visible,
        before.panel(Panel::Left).visible
    );
    // The key of a keyed item is pressed for the window, which runs what it is bound to.
    let wrap = keymap::shortcut(qs_layout::TOGGLE_SOFT_WRAP).unwrap();
    choose(&mut harness, menu::Chosen::Key(wrap));
    assert_ne!(layout(&harness).soft_wrap, before.soft_wrap);
    // A key of the Map menu waits a frame for the map view, and is pressed then.
    let wrapped = layout(&harness).soft_wrap;
    harness.state_mut().1.push(menu::Chosen::MapKey(wrap));
    harness.run_steps(1);
    assert_eq!(
        layout(&harness).soft_wrap,
        wrapped,
        "not in the frame it is chosen"
    );
    harness.run();
    assert_ne!(layout(&harness).soft_wrap, wrapped);
    let palette = MenuChoice::Palette.window_key().unwrap();
    choose(&mut harness, menu::Chosen::Key(palette));
    harness.get_by_role_and_label(Role::Dialog, Text::CommandPalette.get());
}

// PRIN-3: a binding's shortcut runs its command, and is left alone while the palette is open.
#[test]
fn a_shortcut_runs_its_command() {
    let ctx = egui::Context::default();
    let mut app = App::checked_on_the_frame(&ctx, None).unwrap();
    let undo = keymap::shortcut("edit.undo").unwrap();
    let pressed = key(undo.logical_key, undo.modifiers);
    frame_with(&ctx, &mut app, vec![pressed.clone()]);
    assert!(!app.shell.palette.is_open());
    open_palette(&ctx, &mut app);
    frame_with(&ctx, &mut app, vec![pressed]);
    assert!(app.shell.palette.is_open());
}

// UI-10: the palette's count, and a row's matched characters in the accent in the row's font.
#[test]
fn the_count_and_the_highlight() {
    assert_eq!(command_count(1, 5), "1 of 5 commands");
    let font = FontId::monospace(13.0);
    let job = highlighted(
        "play.start",
        &[0..2, 5..6],
        egui::Color32::GRAY,
        egui::Color32::RED,
        &font,
    );
    let sections: Vec<(String, egui::Color32)> = job
        .sections
        .iter()
        .map(|s| {
            let text = job
                .text
                .get(s.byte_range.start.0..s.byte_range.end.0)
                .unwrap();
            (text.to_owned(), s.format.color)
        })
        .filter(|(text, _)| !text.is_empty())
        .collect();
    let gray = egui::Color32::GRAY;
    let red = egui::Color32::RED;
    assert_eq!(
        sections,
        [
            ("pl".to_owned(), red),
            ("ay.".to_owned(), gray),
            ("s".to_owned(), red),
            ("tart".to_owned(), gray),
        ]
    );
    assert!(job.sections.iter().all(|s| s.format.font_id == font));
}

// UI-10: the footer names the keys, and a prompt's first field takes what is typed.
#[test]
fn the_footer_and_the_first_field() {
    let ctx = egui::Context::default();
    let mut app = App::checked_on_the_frame(&ctx, None).unwrap();
    open_palette(&ctx, &mut app);
    let painted = frame_with(&ctx, &mut app, Vec::new());
    for hint in [
        Text::PaletteMove,
        Text::PaletteRun,
        Text::PaletteClose,
        Text::KeyEscape,
    ] {
        assert!(painted.iter().any(|t| t == hint.get()), "{hint:?}");
    }
    frame_with(&ctx, &mut app, vec![egui::Event::Text("resize".to_owned())]);
    frame_with(
        &ctx,
        &mut app,
        vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
    );
    let prompt = app.shell.palette.prompt_mut().unwrap();
    assert_eq!(prompt.id.as_str(), "view.resize_panel");
    let size = prompt.fields.iter().position(|f| f.name == "size").unwrap();
    let panel = prompt
        .fields
        .iter()
        .position(|f| f.name == "panel")
        .unwrap();
    assert!(
        panel < size,
        "required fields by name: the choice comes before the text"
    );
    prompt.inputs = prompt
        .fields
        .iter()
        .enumerate()
        .map(|(i, f)| {
            if i == panel {
                Input::Choice(Some(0))
            } else {
                Input::empty(&f.kind)
            }
        })
        .collect();
    frame_with(&ctx, &mut app, Vec::new());
    frame_with(&ctx, &mut app, vec![egui::Event::Text("300".to_owned())]);
    frame_with(
        &ctx,
        &mut app,
        vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
    );
    assert_eq!(app.shell.palette.error(), None);
    assert!(!app.shell.palette.is_open());
    assert!((app.shell().layout().left.size - 300.0).abs() < f32::EPSILON);
}

// UI-2: a layout size that differs from the drawn one by half a point or more is drawn, unless
// a pointer button is held, as one is while the user drags the panel's edge.
#[test]
fn a_size_set_by_command_is_told_from_a_drag() {
    assert!(commanded_size(Some(240.0), 300.0, false));
    assert!(commanded_size(Some(300.0), 240.0, false), "smaller too");
    assert!(commanded_size(Some(240.0), 240.5, false));
    assert!(
        !commanded_size(Some(240.0), 240.4, false),
        "under half a point"
    );
    assert!(!commanded_size(Some(240.0), 240.0, false));
    assert!(
        !commanded_size(Some(240.0), 300.0, true),
        "a drag is under way"
    );
    assert!(
        !commanded_size(None, 300.0, false),
        "never drawn: default_size applies"
    );
}

// UI-4: the find bar counts its matches in words.
#[test]
fn the_match_count_reads_as_words() {
    assert_eq!(match_count(0), "0 matches");
    assert_eq!(match_count(1), "1 match");
    assert_eq!(match_count(12), "12 matches");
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

// QA-9: every area of the window has a role and a name a screen reader can say, and every
// control has a name: the icon-only buttons are named for what they do.
#[test]
fn every_area_and_control_has_a_name() {
    let mut harness = accessible();
    harness.state_mut().as_mut().unwrap().shell.open_palette();
    harness.run();
    for (role, text) in [
        (Role::Toolbar, Text::Toolbar),
        (Role::Status, Text::StatusBar),
        (Role::Pane, Text::LeftPanel),
        (Role::Pane, Text::RightPanel),
        (Role::Pane, Text::BottomPanel),
        (Role::Pane, Text::Centre),
        (Role::Dialog, Text::CommandPalette),
        (Role::TextInput, Text::SearchCommands),
        // P7-15: each dock shows one panel; the others are a status-bar button away.
        (Role::Heading, Text::Project),
        (Role::Heading, Text::Properties),
        (Role::Heading, Text::Console),
        (Role::Button, Text::ToggleLeftPanel),
        (Role::Button, Text::ToggleRightPanel),
        (Role::Button, Text::ToggleBottomPanel),
        (Role::Button, Text::SearchCommands),
        (Role::Button, Text::Editor),
        (Role::Button, Text::Game),
        (Role::Button, Text::Map),
    ] {
        harness.get_by_role_and_label(role, text.get());
    }
    // P7-15: every panel's status-bar button, named for its panel.
    for panel in DockPanel::ALL {
        let (title, _) = panel_topic(panel);
        harness.get_by_role_and_label(Role::Button, &panel_button(title.get()));
    }
    // The palette lists the play loop's commands too, so the toolbar's are the buttons whose
    // names end with the control's text.
    for text in [Text::Play, Text::Pause, Text::Step, Text::RestartMap] {
        let found = harness.query_all_by_label_contains(text.get()).any(|node| {
            node.accesskit_node().role() == Role::Button
                && node
                    .accesskit_node()
                    .label()
                    .is_some_and(|label| label.ends_with(text.get()))
        });
        assert!(found, "{text:?}");
    }
    // The panel toggles say whether their panel is shown.
    let toggle = harness.get_by_role_and_label(Role::Button, Text::ToggleLeftPanel.get());
    assert_eq!(toggle.accesskit_node().toggled(), Some(Toggled::True));
    // The palette's rows are buttons named by their ids and summaries.
    harness.get_by_role_and_label(
        Role::Button,
        "view.toggle_panel: Shows or hides a panel: Project and Entities on the left, \
         Properties and the agent on the right, or Problems, Console and the debugger at the \
         bottom.",
    );
    // No control is nameless.
    let nameless: Vec<_> = harness
        .root()
        .children_recursive()
        .filter(|node| {
            matches!(
                node.accesskit_node().role(),
                Role::Button | Role::TextInput | Role::CheckBox
            )
        })
        .filter(|node| {
            node.accesskit_node()
                .label()
                .is_none_or(|label| label.trim().is_empty())
        })
        .collect();
    assert!(nameless.is_empty(), "{nameless:#?}");
}

// QA-9: a focus command gives its panel's first heading, or the bottom panel's shown tab, the
// keyboard, showing the panel first; the editor's command gives the editor the keyboard, or
// the Editor tab when no file is open; and the same panel can be focused again after the
// keyboard went elsewhere.
#[test]
fn focus_commands_reach_every_panel() {
    let mut harness = accessible();
    harness
        .state_mut()
        .as_mut()
        .unwrap()
        .shell
        .toggle(Panel::Right)
        .unwrap();
    harness.run();
    assert!(
        harness
            .query_by_role_and_label(Role::Heading, Text::Properties.get())
            .is_none()
    );
    for (id, role, text) in [
        (qs_layout::FOCUS_LEFT_PANEL, Role::Heading, Text::Project),
        (
            qs_layout::FOCUS_RIGHT_PANEL,
            Role::Heading,
            Text::Properties,
        ),
        (qs_layout::FOCUS_BOTTOM_PANEL, Role::Heading, Text::Console),
        (qs_layout::FOCUS_EDITOR, Role::Button, Text::Editor),
    ] {
        run_command(&mut harness, id);
        harness.run();
        let target = harness.get_by_role_and_label(role, text.get());
        assert!(target.is_focused(), "{id}: {target:?}");
    }
    assert!(
        harness
            .state()
            .as_ref()
            .unwrap()
            .shell()
            .layout()
            .right
            .visible
    );
    // The keyboard went to the Editor tab by the command above; Cmd+2 brings it to the left
    // panel.
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num2);
    harness.run();
    harness.run();
    let project = harness.get_by_role_and_label(Role::Heading, Text::Project.get());
    assert!(project.is_focused());
    // A Tab from the heading moves on into the panel.
    harness.key_press(egui::Key::Tab);
    harness.run();
    harness.run();
    let project = harness.get_by_role_and_label(Role::Heading, Text::Project.get());
    assert!(!project.is_focused());
    assert_eq!(
        harness.state().as_ref().unwrap().shell().layout().focus,
        Focus::Panel(Panel::Left)
    );
}

// QA-9: the focus shortcuts work while the editor has the keyboard, which the editor's own
// shortcuts do not, and a focus command on the panel the layout already names still moves
// the keyboard back from the editor.
#[test]
fn focus_shortcuts_reach_out_of_the_editor() {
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
    let editor_has_keyboard = |harness: &Harness<'static, Option<App>>| {
        harness
            .ctx
            .memory(|m| m.has_focus(egui::Id::unique(EDITOR_AREA)))
    };
    run_command(&mut harness, qs_layout::FOCUS_EDITOR);
    harness.run();
    assert!(editor_has_keyboard(&harness));
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num3);
    harness.run();
    harness.run();
    assert!(!editor_has_keyboard(&harness));
    let properties = harness.get_by_role_and_label(Role::Heading, Text::Properties.get());
    assert!(properties.is_focused());
    // Back to the editor by a click, then the same panel again by its key.
    harness
        .ctx
        .memory_mut(|m| m.request_focus(egui::Id::unique(EDITOR_AREA)));
    harness.run();
    assert!(editor_has_keyboard(&harness));
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num3);
    harness.run();
    harness.run();
    assert!(!editor_has_keyboard(&harness));
    let properties = harness.get_by_role_and_label(Role::Heading, Text::Properties.get());
    assert!(properties.is_focused());
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num1);
    harness.run();
    harness.run();
    assert!(editor_has_keyboard(&harness));
    // With the Map tab shown, the editor's command gives the keyboard to that tab, as there
    // is no editor to give it to.
    harness
        .get_by_role_and_label(Role::Button, Text::Map.get())
        .click();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num1);
    harness.run();
    harness.run();
    assert!(!editor_has_keyboard(&harness));
    let map = harness.get_by_role_and_label(Role::Button, Text::Map.get());
    assert!(map.is_focused());
}

// PRIN-3: each binding's keys run its own command and no other, so Shift+Cmd+Z redoes rather
// than undoing again, outside the editor as in it.
#[test]
fn each_shortcut_runs_only_its_own_command() {
    let ctx = egui::Context::default();
    let mut app = App::checked_on_the_frame(&ctx, None).unwrap();
    let ember = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/ember");
    app.shell_mut().open_project(&ember).unwrap();
    frame(&ctx, &mut app);
    let defs = ember.join("defs.qc");
    let offset = fs::read_to_string(&defs).unwrap().find("bounces").unwrap();
    app.shell_mut()
        .execute(
            "symbol.rename",
            json!({ "path": defs, "offset": offset, "name": "hops" }),
        )
        .unwrap();
    let depths = |app: &App| {
        let session = app.shell().session();
        (session.undo_depth(), session.redo_depth())
    };
    assert_eq!(depths(&app), (1, 0));
    for (command, after) in [("edit.undo", (0, 1)), ("edit.redo", (1, 0))] {
        let shortcut = keymap::shortcut(command).unwrap();
        frame_with(
            &ctx,
            &mut app,
            vec![key(shortcut.logical_key, shortcut.modifiers)],
        );
        assert_eq!(depths(&app), after, "{command}");
    }
}

// PRIN-3: the bindings are matched most specific first, every binding once, so no shortcut
// that holds another's keys and more is taken by the other.
#[test]
fn bindings_are_matched_most_specific_first() {
    let order = keymap::in_match_order();
    assert_eq!(order.len(), keymap::bindings().len());
    for binding in keymap::bindings() {
        assert!(order.contains(&binding));
    }
    let at = |command: &str| order.iter().position(|b| b.command == command).unwrap();
    assert!(at("edit.redo") < at("edit.undo"));
    for (i, earlier) in order.iter().enumerate() {
        for later in order.iter().skip(i + 1) {
            let (a, b) = (earlier.shortcut, later.shortcut);
            let same_key = a.logical_key == b.logical_key;
            assert!(
                !(same_key
                    && b.modifiers.contains(a.modifiers)
                    && !a.modifiers.contains(b.modifiers)),
                "{} is matched before {}, whose keys hold its own",
                earlier.command,
                later.command
            );
        }
    }
}

// PRIN-3 (P2-RA re-review): egui ignores an extra Alt as it does an extra Shift, so Alt+Cmd+Z
// still undoes and Alt+Shift+Cmd+Z still redoes; neither runs the other.
#[test]
fn an_extra_alt_runs_the_bindings_own_command() {
    let ctx = egui::Context::default();
    let mut app = App::checked_on_the_frame(&ctx, None).unwrap();
    let ember = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/ember");
    app.shell_mut().open_project(&ember).unwrap();
    frame(&ctx, &mut app);
    let defs = ember.join("defs.qc");
    let offset = fs::read_to_string(&defs).unwrap().find("bounces").unwrap();
    app.shell_mut()
        .execute(
            "symbol.rename",
            json!({ "path": defs, "offset": offset, "name": "hops" }),
        )
        .unwrap();
    let depths = |app: &App| {
        let session = app.shell().session();
        (session.undo_depth(), session.redo_depth())
    };
    let alt = egui::Modifiers::ALT;
    for (command, after) in [("edit.undo", (0, 1)), ("edit.redo", (1, 0))] {
        let shortcut = keymap::shortcut(command).unwrap();
        frame_with(
            &ctx,
            &mut app,
            vec![key(shortcut.logical_key, shortcut.modifiers.plus(alt))],
        );
        assert_eq!(depths(&app), after, "{command} with Alt");
    }
}

// No spec statement: the Debugger tab lists a breakpoint set with no game running, which waits
// for the next game; the step buttons wait for a stop, and unticking the breakpoint clears it
#[test]
fn the_debugger_tab_lists_breakpoints_and_steps_only_when_stopped() {
    let mut harness = accessible();
    harness
        .get_by_role_and_label(Role::Button, &panel_button(Text::Debugger.get()))
        .click();
    harness.run();
    assert!(
        harness
            .query_by_label_contains(Text::NoBreakpoints.get())
            .is_some()
    );
    let app = harness.state_mut().as_mut().unwrap();
    app.shell
        .execute(
            qs_workbench::BREAKPOINT,
            json!({ "file": "src/a.qc", "line": 3 }),
        )
        .unwrap();
    harness.run();
    let link = || By::new().role(Role::Link).label_contains("src/a.qc:3");
    assert!(harness.query(link()).is_some());
    assert!(
        harness
            .query_by_role_and_label(
                Role::CheckBox,
                &format!("{} src/a.qc:3", Text::BreakpointAt.get())
            )
            .is_some()
    );
    assert!(
        harness
            .query_by_label_contains(Text::NotStopped.get())
            .is_some()
    );
    let step = harness.get_by_role_and_label(Role::Button, Text::StepOver.get());
    assert!(step.accesskit_node().is_disabled(), "nothing is stopped");
    harness.get_by_role(Role::CheckBox).click();
    harness.run();
    harness.run();
    assert!(harness.query(link()).is_none());
}

// No spec statement: a call stack frame reads as its file's name and line, or `engine`
#[test]
fn a_frame_reads_as_its_place() {
    let frame = |file: Option<&str>, line, engine| Location {
        function: "f".to_owned(),
        file: file.map(PathBuf::from),
        line,
        engine,
    };
    assert_eq!(
        place(&frame(Some("src/weapons.qc"), Some(33), false)),
        "weapons.qc:33"
    );
    assert_eq!(
        place(&frame(Some("src/weapons.qc"), None, false)),
        "src/weapons.qc"
    );
    assert_eq!(place(&frame(None, Some(3), false)), "");
    assert_eq!(
        place(&frame(Some("a.qc"), Some(1), true)),
        Text::EngineFrame.get()
    );
}

// No spec statement: with no project open the Project section lists the recent projects; a
// click opens one, which then comes first in the list and its file. L-143: a folder no longer
// there is not listed, and a row's remove button takes its project off the list and its file
#[test]
fn recent_projects_open_from_the_project_section() {
    let dir = TempDir::new("recent");
    let file = qs_workbench::recent_path(&dir.0);
    let ember = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/ember");
    let keep = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/keep");
    let gone = dir.0.join("gone");
    let mut recent = qs_workbench::RecentProjects::default();
    recent.opened(&ember);
    recent.opened(&keep);
    recent.opened(&gone);
    recent.save(&file).unwrap();
    let mut harness = accessible();
    harness
        .state_mut()
        .as_mut()
        .unwrap()
        .shell
        .set_recent_file(file.clone());
    harness.run();
    // The Project section and the Welcome page both list them; the section's come first.
    assert_eq!(
        harness
            .query_all_by_label(Text::RecentProjects.get())
            .count(),
        2
    );
    assert_eq!(
        harness.query_all_by_label("gone").count(),
        0,
        "gone is not listed"
    );
    harness
        .get_all_by_label(Text::Remove.get())
        .next()
        .unwrap()
        .click();
    harness.run();
    let shell = &harness.state().as_ref().unwrap().shell;
    assert_eq!(
        shell.recent_projects(),
        std::slice::from_ref(&ember),
        "keep came off"
    );
    assert_eq!(
        qs_workbench::RecentProjects::load(&file).projects(),
        std::slice::from_ref(&ember)
    );
    harness.get_all_by_label("ember").next().unwrap().click();
    harness.run();
    harness.run();
    let shell = &harness.state().as_ref().unwrap().shell;
    assert!(
        shell
            .workbench()
            .root()
            .is_some_and(|root| root.ends_with("fixtures/ember"))
    );
    let saved = qs_workbench::RecentProjects::load(&file);
    assert_eq!(saved.projects().len(), 1);
    assert!(
        saved
            .projects()
            .first()
            .unwrap()
            .ends_with("fixtures/ember")
    );
}

/// A folder holding a game the preview can play: `id1/pak0.pak` and `id1/pak1.pak`.
fn game_folder(dir: &TempDir) -> PathBuf {
    let game = dir.0.join("quake");
    fs::create_dir_all(game.join("id1")).unwrap();
    fs::write(game.join("id1/pak0.pak"), b"PACK").unwrap();
    fs::write(game.join("id1/pak1.pak"), b"PACK").unwrap();
    game
}

// No spec statement: P3-44, a playable folder chosen is kept in the user's settings, so the
// next start plays from it with no guide; a saved folder that no longer holds a game is not
// used, and an unplayable folder chosen is not kept
#[test]
fn the_chosen_game_folder_is_kept_for_the_next_start() {
    let dir = TempDir::new("game-folder");
    let settings = dir.0.join("config/settings.toml");
    let game = game_folder(&dir);
    let ctx = egui::Context::default();

    let mut app = App::checked_on_the_frame(&ctx, None).unwrap();
    app.shell_mut().set_settings_file(settings.clone());
    let empty = dir.0.join("empty");
    fs::create_dir_all(&empty).unwrap();
    let refused = app.shell_mut().choose_game_folder(&empty).unwrap();
    assert!(!refused.state.plays());
    assert!(!settings.exists(), "an unplayable folder is not kept");
    let chosen = app.shell_mut().choose_game_folder(&game).unwrap();
    assert!(chosen.state.plays());

    let mut next = App::checked_on_the_frame(&ctx, None).unwrap();
    next.shell_mut().set_settings_file(settings.clone());
    assert_eq!(
        next.shell()
            .session()
            .context()
            .preview
            .game_folder(qs_install::Title::Quake),
        Some(game.as_path())
    );

    fs::remove_dir_all(&game).unwrap();
    let mut after = App::checked_on_the_frame(&ctx, None).unwrap();
    after.shell_mut().set_settings_file(settings);
    assert_eq!(
        after
            .shell()
            .session()
            .context()
            .preview
            .game_folder(qs_install::Title::Quake),
        None,
        "a vanished folder is not used"
    );
}

// No spec statement: P3-44, with the menu in the window (Windows and Linux) the toolbar's
// Quake Files button opens the guide; with the system's menu bar it is not on the toolbar
#[test]
fn the_toolbar_opens_the_quake_files_guide_where_there_is_no_menu_bar() {
    let mut harness = accessible();
    harness.run();
    assert!(
        harness.query_by_label(Text::GameFilesMenu.get()).is_none(),
        "the system's menu bar has it"
    );
    harness
        .state_mut()
        .as_mut()
        .unwrap()
        .shell
        .set_menu_in_window();
    harness.run();
    harness.get_by_label(Text::GameFilesMenu.get()).click();
    harness.run();
    harness.run();
    assert!(harness.query_by_label(Text::GameGuide.get()).is_some());
}

// No spec statement: P3-21, Play that finds no game opens the guide to its files however it
// was chosen: by its key and from the Run menu, as from the toolbar
#[test]
fn play_by_its_key_or_the_menu_opens_the_guide_when_there_is_no_game() {
    let dir = TempDir::new("play-guide");
    let project = dir.path().join("mod");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join("progs.src"), "progs.dat\nworld.qc\n").unwrap();
    fs::write(project.join("world.qc"), "void() worldspawn = {};\n").unwrap();
    let mut harness = Harness::builder()
        .with_size([1440.0, 900.0])
        .build_ui_state(
            |ui, (app, chosen): &mut (Option<App>, Vec<menu::Chosen>)| {
                if let Some(app) = app {
                    app.frame_after(ui, std::mem::take(chosen));
                }
            },
            (None, Vec::new()),
        );
    let mut app = App::checked_on_the_frame(&harness.ctx, None).unwrap();
    app.shell.open_project(&project).unwrap();
    harness.state_mut().0 = Some(app);
    harness.run();
    assert!(harness.query_by_label(Text::GameGuide.get()).is_none());

    harness.key_press(egui::Key::F5);
    harness.run();
    harness.run();
    assert!(
        harness.query_by_label(Text::GameGuide.get()).is_some(),
        "the key"
    );
    harness.get_by_label(Text::NotNow.get()).click();
    harness.run();
    assert!(harness.query_by_label(Text::GameGuide.get()).is_none());

    harness
        .state_mut()
        .1
        .push(menu::Chosen::Run(qs_workbench::PLAY));
    harness.run();
    harness.run();
    assert!(
        harness.query_by_label(Text::GameGuide.get()).is_some(),
        "the menu"
    );
}

// No spec statement: P4-28, File > Export Mod: with the menu in the window the toolbar's
// Export Mod button, enabled once a project is open, writes the zip, and the status bar says
// where it is
#[test]
fn export_mod_writes_the_zip_and_says_where() {
    let dir = TempDir::new("export");
    let project = dir.path().join("exported");
    fs::create_dir_all(project.join("maps")).unwrap();
    fs::write(project.join("progs.src"), "progs.dat\nworld.qc\n").unwrap();
    fs::write(project.join("world.qc"), "void() worldspawn = {};\n").unwrap();
    fs::write(project.join("maps/start.bsp"), b"BSP2").unwrap();
    let mut harness = accessible();
    {
        let shell = &mut harness.state_mut().as_mut().unwrap().shell;
        shell.set_menu_in_window();
        shell.open_project(&project).unwrap();
    }
    harness.run();
    harness.get_by_label(Text::ExportModMenu.get()).click();
    harness.run();
    harness.run();
    let zip = project.join("build").join("exported.zip");
    assert!(zip.is_file());
    let note = harness
        .state()
        .as_ref()
        .unwrap()
        .shell
        .export_note()
        .cloned();
    assert_eq!(note, Some(Ok(zip.clone())));
    let shown = format!("{} {}", Text::ExportedTo.get(), zip.display());
    assert!(
        harness.query_by_label(&shown).is_some(),
        "the status bar says {shown}"
    );
}

/// Whether `text` shows as a tooltip, a node of its own.
fn tip_shown(harness: &Harness<'_, Option<App>>, text: Text) -> bool {
    harness.query_by_value(text.get()).is_some() || harness.query_by_label(text.get()).is_some()
}

/// With no project open and the look for Quake having found `state`, the toolbar's Play and its
/// options are disabled with `reason` as their tooltip, and a click on either starts nothing and
/// writes no status, while Play by its key says `reason`; with a project open both are enabled
/// and the reason is gone.
fn play_waits_for_a_project(state: GameState, reason: Text) {
    let dir = TempDir::new("play-waits");
    let project = dir.path().join("mod");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join("progs.src"), "progs.dat\nworld.qc\n").unwrap();
    fs::write(project.join("world.qc"), "void() worldspawn = {};\n").unwrap();
    let mut harness = accessible();
    let files = GameFiles {
        state,
        folder: None,
        missing: Vec::new(),
    };
    harness
        .state_mut()
        .as_mut()
        .unwrap()
        .shell
        .assume_game_found(files);
    harness.run();
    let play = labelled(Icon::Play, Text::Play);
    for label in [play.as_str(), Text::PlayOptions.get()] {
        harness.hover_at(Pos2::new(720.0, 450.0));
        harness.run();
        harness.run();
        assert!(!tip_shown(&harness, reason), "{label}: no tooltip yet");
        let control = harness.get_by_role_and_label(Role::Button, label);
        assert!(control.accesskit_node().is_disabled(), "{label}");
        control.hover();
        harness.run();
        assert!(tip_shown(&harness, reason), "{label}: the tooltip says why");
        harness.get_by_role_and_label(Role::Button, label).click();
        harness.run();
        harness.run();
        let shell = &harness.state().as_ref().unwrap().shell;
        assert_eq!(shell.toolbar_error(), None, "{label}: no status");
        assert_eq!(
            shell.session().context().preview.state(),
            PlayState::Stopped,
            "{label}: nothing started"
        );
        assert!(
            harness.query_by_label("Deathmatch").is_none(),
            "{label}: the options stay closed"
        );
    }
    // Play by its key or the menu says the reason, not that preview.play failed, and opens
    // the guide to the game's files when they are what it lacks (P3-21).
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.run_chosen(qs_workbench::PLAY);
    assert_eq!(shell.toolbar_error(), Some(reason.get()));
    harness.run();
    assert_eq!(
        harness.query_by_label(Text::GameGuide.get()).is_some(),
        reason == Text::PlayNeedsGameFiles,
        "the guide"
    );
    harness
        .state_mut()
        .as_mut()
        .unwrap()
        .shell
        .open_project(&project)
        .unwrap();
    harness.run();
    let shell = &harness.state().as_ref().unwrap().shell;
    assert_eq!(
        shell.toolbar_error(),
        None,
        "the reason goes once Play can run"
    );
    for label in [play.as_str(), Text::PlayOptions.get()] {
        let control = harness.get_by_role_and_label(Role::Button, label);
        assert!(
            !control.accesskit_node().is_disabled(),
            "{label} with a project"
        );
    }
}

// No spec statement: L-115, UI-25: with no project open and Quake found, Play and its options
// are disabled with the reason a project is needed; with one open they are enabled
#[test]
fn play_and_its_options_wait_for_a_project() {
    play_waits_for_a_project(GameState::Found, Text::UnmetProject);
}

// No spec statement: L-115, UI-25: with no project open and no Quake found, Play's tooltip
// points at Quake's files first, as the Welcome page's first step does
#[test]
fn play_with_no_quake_points_at_its_files() {
    play_waits_for_a_project(GameState::Missing, Text::PlayNeedsGameFiles);
}

// No spec statement: P4-37, the acceptance criterion: a rebinding written to the keymap file
// takes effect on the next frame, with no restart, its keys taken from the default they had;
// the file's problems are reported
#[test]
fn a_rebinding_in_the_keymap_file_takes_effect_without_a_restart() {
    let dir = TempDir::new("keymap");
    let file = keymap::keymap_path(dir.path());
    let mut harness = accessible();
    harness
        .state_mut()
        .as_mut()
        .unwrap()
        .shell
        .set_keymap_file(file.clone());
    harness.run();
    let shell = |harness: &Harness<'static, Option<App>>| {
        harness.state().as_ref().unwrap().shell.keymap().clone()
    };
    let undo = keymap::parse_keys("secondary-z").unwrap();
    assert_eq!(shell(&harness).shortcut("edit.undo"), Some(undo));
    fs::write(
        &file,
        "[[binding]]\nkeys = \"secondary-z\"\ncommand = \"view.focus_left_panel\"\n\n\
         [[binding]]\nkeys = \"secondary-k\"\ncommand = \"no.such\"\n",
    )
    .unwrap();
    harness.run();
    let keymap = shell(&harness);
    assert_eq!(keymap.shortcut("view.focus_left_panel"), Some(undo));
    assert_eq!(keymap.shortcut("edit.undo"), None);
    assert_eq!(keymap.problems().len(), 1, "{:?}", keymap.problems());
    assert!(
        keymap
            .problems()
            .first()
            .is_some_and(|p| p.contains("no.such"))
    );
    fs::remove_file(&file).unwrap();
    harness.run();
    assert_eq!(
        shell(&harness).shortcut("edit.undo"),
        Some(undo),
        "back to the defaults"
    );
}

// No spec statement: P4-37: with `editor.key_mode = "vim"` in the user's settings, the code
// editor reads typed keys as Vim's
#[test]
fn the_vim_setting_makes_the_editor_read_vims_keys() {
    let dir = TempDir::new("vim-mode");
    let settings = dir.path().join("settings.toml");
    fs::write(&settings, "[editor]\nkey_mode = \"vim\"\n").unwrap();
    let mut harness = accessible();
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/ember");
    let app = harness.state_mut().as_mut().unwrap();
    app.shell_mut().set_settings_file(settings);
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
    let text = |harness: &Harness<'static, Option<App>>| {
        harness
            .state()
            .as_ref()
            .unwrap()
            .shell()
            .editor_text()
            .unwrap()
    };
    let before = text(&harness);
    harness.event(egui::Event::Text("dd".to_owned()));
    harness.run();
    let after = text(&harness);
    let rest = before.split_once('\n').map(|(_, rest)| rest.to_owned());
    assert_eq!(Some(after), rest, "dd deletes the first line, not types dd");
}

// No spec statement: L-170: File, Revert File throws away the open file's changes, the ones the
// editor has not sent yet too, and the editor shows the saved text again
#[test]
fn revert_file_throws_away_the_editors_changes() {
    let mut harness = accessible();
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/ember");
    let file = project.join("src/weapons.qc");
    let app = harness.state_mut().as_mut().unwrap();
    app.shell_mut().open_project(&project).unwrap();
    app.shell_mut()
        .execute("file.open", json!({ "path": file }))
        .unwrap();
    harness.run();
    run_command(&mut harness, qs_layout::FOCUS_EDITOR);
    harness.run();
    let text = |harness: &Harness<'static, Option<App>>| {
        harness
            .state()
            .as_ref()
            .unwrap()
            .shell()
            .editor_text()
            .unwrap()
    };
    let saved = text(&harness);
    harness.event(egui::Event::Text("typed".to_owned()));
    harness.run();
    assert_ne!(text(&harness), saved);
    assert!(
        menu::MENUS
            .iter()
            .any(|menu| menu.items.contains(&Item::Choice(MenuChoice::RevertFile))),
        "the File menu has it"
    );
    harness
        .state_mut()
        .as_mut()
        .unwrap()
        .shell_mut()
        .revert_file();
    harness.run();
    assert_eq!(text(&harness), saved);
    let shell = harness.state().as_ref().unwrap().shell();
    assert!(
        !shell
            .session()
            .context()
            .workbench
            .is_unsaved(&qc_project::normalize(&file))
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), saved, "nothing written");
}

// No spec statement: P4-36, the acceptance criterion: a task of quakec.toml is listed in the
// palette, runs from it in a new terminal tab, and its exit status is shown
#[test]
fn a_task_runs_from_the_palette_and_its_exit_status_is_shown() {
    let dir = TempDir::new("task");
    let project = dir.path().join("taskmod");
    fs::create_dir_all(&project).unwrap();
    fs::write(
        project.join("quakec.toml"),
        "[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\n\
         [[task]]\nname = \"check\"\ncommand = \"echo checking&& exit 3\"\n",
    )
    .unwrap();
    fs::write(project.join("progs.src"), "progs.dat\nworld.qc\n").unwrap();
    fs::write(project.join("world.qc"), "void() worldspawn = {};\n").unwrap();
    let mut harness = accessible();
    let app = harness.state_mut().as_mut().unwrap();
    app.shell_mut().open_project(&project).unwrap();
    app.shell.open_palette();
    harness.run();
    harness.event(egui::Event::Text("run task check".to_owned()));
    harness.run();
    let row = format!("{} check", Text::RunTask.get());
    harness.get_by_role_and_label(Role::Button, &row);
    harness.key_press(egui::Key::Enter);
    // The task now runs and asks for frames: one step, not a run to rest.
    harness.step();
    let exited = |harness: &Harness<'static, Option<App>>| {
        let shell = &harness.state().as_ref().unwrap().shell;
        shell
            .session()
            .context()
            .workbench
            .terminals()
            .tabs()
            .first()
            .unwrap()
            .exit()
    };
    // Each frame polls the tab without waiting; the loop ends when the process has. A running
    // tab asks for frames, so each is one step, not a run to rest.
    while exited(&harness).is_none() {
        harness.step();
        std::thread::yield_now();
    }
    harness.run();
    harness.get_by_label(&exit_status(3));
    harness.get_by_role_and_label(Role::Heading, Text::Terminal.get());
    let shell = &harness.state().as_ref().unwrap().shell;
    let tab = shell
        .session()
        .context()
        .workbench
        .terminals()
        .tabs()
        .first()
        .unwrap();
    assert!(tab.text().contains("checking"), "{:?}", tab.text());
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

/// The primary caret's line, from 0, in the editor.
fn caret_line(harness: &Harness<'static, Option<App>>) -> usize {
    let shell = &harness.state().as_ref().unwrap().shell;
    shell.caret().unwrap().1.line
}

// No spec statement: P7-18, the acceptance criterion: hunks staged in a file that is not open
// show their count on the status bar and mark the file's row and its tab, the file is opened
// at the first of them since no agent of the window's staged them, and deciding the last
// clears the count and the marks
#[test]
fn edits_waiting_for_review_are_shown_until_the_last_is_decided() {
    let mut harness = ember_open();
    let world = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/ember/src/world.qc");
    let text = fs::read_to_string(&world).unwrap();
    let count = review_waiting(2, 1);
    let row = format!(
        "world.qc {} {}",
        Text::ModifiedMark.get(),
        Text::ReviewMarkName.get()
    );
    let tab = format!(
        "world.qc {} {}",
        Text::UnsavedMark.get(),
        Text::ReviewMark.get()
    );
    assert!(harness.query_by_label(&count).is_none());
    let proposed = format!("// first\n{text}// last\n");
    run_command_with(
        &mut harness,
        "edit.stage_change",
        json!({ "files": [{ "path": world, "text": proposed }] }),
    );
    harness.run();
    harness.get_by_label(&count);
    harness.get_by_label(&row);
    harness.get_by_role_and_label(Role::Tab, &tab);
    let shell = &harness.state().as_ref().unwrap().shell;
    let (path, at) = shell.caret().unwrap();
    assert!(path.ends_with("world.qc"), "{path:?}");
    assert_eq!(at.line, 0, "at the first hunk");

    // The count opens the first edit again from another file.
    let weapons = world.with_file_name("weapons.qc");
    run_command_with(&mut harness, "file.open", json!({ "path": weapons }));
    harness.get_by_label(&count).click();
    harness.run();
    harness.run();
    let shell = &harness.state().as_ref().unwrap().shell;
    assert!(shell.caret().unwrap().0.ends_with("world.qc"));

    let staged = |harness: &mut Harness<'static, Option<App>>| {
        let app = harness.state_mut().as_mut().unwrap();
        let hunks = app.shell.execute("edit.staged", json!({})).unwrap();
        let ids: Vec<serde_json::Value> = hunks
            .as_array()
            .unwrap()
            .iter()
            .map(|hunk| hunk["id"].clone())
            .collect();
        ids
    };
    let ids = staged(&mut harness);
    assert_eq!(ids.len(), 2);
    let (first, last) = (ids.first().unwrap(), ids.last().unwrap());
    run_command_with(&mut harness, "edit.accept", json!({ "hunks": [first] }));
    harness.get_by_label(&review_waiting(1, 1));
    harness.get_by_label(&row);
    run_command_with(&mut harness, "edit.reject", json!({ "hunks": [last] }));
    harness.run();
    assert!(harness.query_by_label(&review_waiting(1, 1)).is_none());
    assert!(harness.query_by_label(&row).is_none());
    assert!(harness.query_by_role_and_label(Role::Tab, &tab).is_none());
}

// No spec statement: P4-32, the acceptance criterion: every new layout and navigation action
// is a registry command the palette finds, and the keys of those Zed binds run them
#[test]
fn every_layout_and_navigation_action_is_a_command_in_the_palette() {
    let harness = accessible();
    let shell = &harness.state().as_ref().unwrap().shell;
    let registry = shell.session().registry();
    for id in [
        qs_layout::FOLD,
        qs_layout::UNFOLD,
        qs_layout::FOLD_ALL,
        qs_layout::UNFOLD_ALL,
        qs_layout::TOGGLE_SOFT_WRAP,
        qs_layout::GO_TO_LINE,
        qs_layout::GO_TO_SYMBOL,
        qs_layout::TOGGLE_OUTLINE,
        qs_layout::TAB_SWITCHER,
        qs_layout::SPLIT_RIGHT,
        qs_layout::SPLIT_DOWN,
        qs_layout::CLOSE_SPLIT,
    ] {
        assert!(registry.get(id).is_some(), "{id} is registered");
        let found = search(registry.commands(), id);
        assert!(
            found.iter().any(|m| m.info.id().as_str() == id),
            "the palette finds {id} by its id"
        );
    }
    for id in [
        qs_layout::GO_TO_LINE,
        qs_layout::GO_TO_SYMBOL,
        qs_layout::TOGGLE_OUTLINE,
        qs_layout::TAB_SWITCHER,
        qs_layout::FOLD,
        qs_layout::SPLIT_RIGHT,
    ] {
        assert!(shell.keymap().shortcut(id).is_some(), "{id} has a key");
    }
}

// No spec statement: P4-32: go to line moves the caret, and without a line asks for one in the
// palette's prompt; folding all folds the file's blocks and the caret stays shown
#[test]
fn go_to_line_and_folding_act_on_the_editor() {
    let mut harness = ember_open();
    harness
        .state_mut()
        .as_mut()
        .unwrap()
        .shell
        .execute(qs_layout::GO_TO_LINE, json!({ "line": 6 }))
        .unwrap();
    harness.run();
    assert_eq!(caret_line(&harness), 5);
    harness.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::G);
    harness.run();
    harness.get_by_role_and_label(Role::Dialog, Text::CommandPalette.get());
    harness.key_press(egui::Key::Escape);
    harness.run();
    run_command(&mut harness, qs_layout::FOLD_ALL);
    harness.run();
    let shell = &harness.state().as_ref().unwrap().shell;
    let folds = shell.editor().unwrap().view.folds();
    assert!(folds.any_folded(), "{:?}", folds.regions());
    assert!(folds.is_hidden(4), "the first function's body");
    assert_eq!(
        caret_line(&harness),
        3,
        "the caret moved to its fold's first line"
    );
    run_command(&mut harness, qs_layout::UNFOLD_ALL);
    harness.run();
    let shell = &harness.state().as_ref().unwrap().shell;
    assert!(!shell.editor().unwrap().view.folds().any_folded());
}

// No spec statement: P4-32: go to symbol lists the file's symbols and Enter on one moves the
// caret there; the outline panel lists them too; soft wrap is the editor's
#[test]
fn go_to_symbol_the_outline_and_soft_wrap() {
    let mut harness = ember_open();
    run_command(&mut harness, qs_layout::GO_TO_SYMBOL);
    harness.run();
    harness.get_by_role_and_label(Role::Dialog, Text::GoToSymbol.get());
    harness.event(egui::Event::Text("W_Fire".to_owned()));
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    harness.run();
    assert_eq!(caret_line(&harness), 10, "W_FireEmber's line");
    run_command(&mut harness, qs_layout::TOGGLE_OUTLINE);
    harness.run();
    show_panel(&mut harness, DockPanel::Symbols);
    harness.get_by_role_and_label(Role::Pane, Text::Outline.get());
    // QA-16: the outline has its help.
    assert!(has_help(&harness, Topic::Outline));
    assert_eq!(
        harness.query_all_by_label("Ember_Touch").count(),
        2,
        "in the Symbols section and the outline panel"
    );
    run_command(&mut harness, qs_layout::TOGGLE_SOFT_WRAP);
    harness.run();
    let shell = &harness.state().as_ref().unwrap().shell;
    assert_eq!(
        shell.editor().unwrap().view.wrap(),
        qs_editor_view::Wrap::Width
    );
}

// No spec statement: P4-32: the tab switcher lists the open files, the one before the shown
// file chosen; a split shows a second pane, which closing the split removes
#[test]
fn the_tab_switcher_and_the_split() {
    let mut harness = ember_open();
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/ember");
    harness
        .state_mut()
        .as_mut()
        .unwrap()
        .shell_mut()
        .execute("file.open", json!({ "path": project.join("src/world.qc") }))
        .unwrap();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Tab);
    harness.run();
    harness.get_by_role_and_label(Role::Dialog, Text::TabSwitcher.get());
    harness.key_press(egui::Key::Enter);
    harness.run();
    harness.run();
    let path = |harness: &Harness<'static, Option<App>>| {
        let shell = &harness.state().as_ref().unwrap().shell;
        shell.caret().unwrap().0.to_path_buf()
    };
    assert!(
        path(&harness).ends_with("weapons.qc"),
        "{:?}",
        path(&harness)
    );
    run_command(&mut harness, qs_layout::SPLIT_RIGHT);
    harness.run();
    harness.get_by_role_and_label(Role::Pane, Text::SecondPane.get());
    let shell = &harness.state().as_ref().unwrap().shell;
    let second = shell.second_pane_editor().unwrap();
    assert!(second.path.ends_with("weapons.qc"));
    // The first pane goes to world.qc; a click in the second makes weapons.qc the one edited.
    harness
        .state_mut()
        .as_mut()
        .unwrap()
        .shell_mut()
        .execute("file.open", json!({ "path": project.join("src/world.qc") }))
        .unwrap();
    harness.run();
    let second_id = harness
        .state()
        .as_ref()
        .unwrap()
        .shell
        .second_pane_editor()
        .unwrap()
        .view
        .id();
    harness.ctx.memory_mut(|m| m.request_focus(second_id));
    harness.run();
    harness.run();
    assert!(
        path(&harness).ends_with("weapons.qc"),
        "{:?}",
        path(&harness)
    );
    let shell = &harness.state().as_ref().unwrap().shell;
    assert!(
        shell
            .second_pane_editor()
            .unwrap()
            .path
            .ends_with("world.qc")
    );
    assert!(
        harness
            .ctx
            .memory(|m| m.has_focus(egui::Id::unique(EDITOR_AREA)))
    );
    run_command(&mut harness, qs_layout::CLOSE_SPLIT);
    harness.run();
    let shell = &harness.state().as_ref().unwrap().shell;
    assert!(shell.second_pane_editor().is_none());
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

// No spec statement: P4-35, UI-19: the Git tab lists a changed file, stages it and commits
// with a message, and git status then says what the tab says; the editor marks the file's
// change against HEAD in its gutter
#[test]
fn the_git_tab_stages_and_commits_and_the_gutter_marks_changes() {
    let dir = TempDir::new("git-tab");
    let project = dir.path().join("gitmod");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join("progs.src"), "progs.dat\nworld.qc\n").unwrap();
    fs::write(project.join("world.qc"), "void() worldspawn = {};\n").unwrap();
    fs::write(project.join(".gitignore"), "build/\n").unwrap();
    git_init(&project);
    git_cli(&project, &["add", "-A"]);
    git_cli(&project, &["commit", "-q", "-m", "first"]);
    fs::write(
        project.join("world.qc"),
        "void() worldspawn = { local float a; };\n",
    )
    .unwrap();

    let mut harness = accessible();
    let app = harness.state_mut().as_mut().unwrap();
    app.shell_mut().open_project(&project).unwrap();
    app.shell_mut()
        .execute("file.open", json!({ "path": project.join("world.qc") }))
        .unwrap();
    harness.run();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    let marks = shell.editor_mut().unwrap().view.gutter_diff().cloned();
    assert!(
        marks.is_some_and(|diff| diff.is_added(0)),
        "line 1 changed since HEAD"
    );

    // Room for the whole tab, its commit box included, without scrolling.
    harness
        .state_mut()
        .as_mut()
        .unwrap()
        .shell
        .execute(
            qs_layout::RESIZE_PANEL,
            json!({ "panel": "bottom", "size": 560.0 }),
        )
        .unwrap();
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, &panel_button(Text::Git.get()))
        .click();
    harness.run();
    harness.run();
    assert!(
        harness.query_all_by_label("world.qc").count() >= 2,
        "the tab lists the file beside the editor's tab"
    );
    harness
        .get_by_role_and_label(Role::Button, Text::Stage.get())
        .click();
    harness.run();
    assert_eq!(
        git_cli(&project, &["status", "--porcelain"]).trim(),
        "M  world.qc"
    );
    harness
        .get_by_role_and_label(Role::MultilineTextInput, Text::CommitMessage.get())
        .click();
    harness.run();
    harness
        .get_by_role_and_label(Role::MultilineTextInput, Text::CommitMessage.get())
        .type_text("Add a local");
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, Text::Commit.get())
        .click();
    harness.run();
    harness.run();
    assert_eq!(git_cli(&project, &["status", "--porcelain"]), "");
    assert_eq!(
        git_cli(&project, &["log", "-1", "--format=%s"]).trim(),
        "Add a local"
    );
    harness.get_by_label(Text::NoChanges.get());
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    let marks = shell.editor_mut().unwrap().view.gutter_diff().cloned();
    assert!(
        marks.is_some_and(|diff| diff.is_empty()),
        "nothing changed since the new HEAD"
    );
}

// No spec statement: P4-34, UI-18: the editor shows a warning at its line's end with a lightbulb;
// a click on it lists the quick fixes and choosing one fixes it; inlay hints name each
// argument's parameter; Cmd+Shift+I formats the file
#[test]
fn notes_quick_fixes_inlay_hints_and_format_in_the_editor() {
    let dir = TempDir::new("fixes");
    let project = dir.path().join("fixmod");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join("progs.src"), "progs.dat\nworld.qc\n").unwrap();
    let text =
        "void(float speed) g = {};\nvoid() worldspawn =\n{\n  local float unused;\n\tg (1);\n};\n";
    fs::write(project.join("world.qc"), text).unwrap();
    let mut harness = accessible();
    let app = harness.state_mut().as_mut().unwrap();
    app.shell_mut().open_project(&project).unwrap();
    app.shell_mut()
        .execute("file.open", json!({ "path": project.join("world.qc") }))
        .unwrap();
    harness.run();
    harness.run();
    let shown = |harness: &Harness<'static, Option<App>>| {
        let shell = &harness.state().as_ref().unwrap().shell;
        shell.editor_text().unwrap_or_default()
    };
    // The inlay hint and the note are painted in the editor.
    let ctx = harness.ctx.clone();
    let app = harness.state_mut().as_mut().unwrap();
    let painted = frame_with(&ctx, app, Vec::new());
    assert!(
        painted.iter().any(|t| t.contains("speed: ")),
        "the inlay hint: {painted:?}"
    );
    assert!(painted.iter().any(|t| t == "Local unused is never used"));
    // The quick fix, through the editor's request as a click on the note asks it.
    let offset = text.find("unused").unwrap();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.handle_requests_for_test(vec![Request::Fixes(offset)]);
    harness.run();
    harness
        .get_by_label("Remove the unused local unused")
        .click();
    harness.run();
    harness.run();
    assert!(!shown(&harness).contains("unused"), "{}", shown(&harness));
    // Cmd+Shift+I formats: the body's lines are indented with tabs.
    run_command(&mut harness, qs_layout::FOCUS_EDITOR);
    harness.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::I,
    );
    harness.run();
    harness.run();
    assert!(
        shown(&harness).contains("{\n\tg (1);\n};"),
        "{}",
        shown(&harness)
    );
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
    use crate::map_editor::{MapEditor, ShowFilter};
    use qs_map_edit::MapRevision;
    use qs_workbench::map_filter::{GameMode, Skill};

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

// No spec statement: L-245: Play starts at the skill the map view's filter shows, keeping the
// game preview.set_game chose; with every entity shown it plays the chosen game as it is
#[test]
fn play_starts_at_the_skill_the_map_filter_shows() {
    use crate::map_editor::{MapEditor, ShowFilter};
    use qs_map_edit::MapRevision;
    use qs_workbench::map_filter::Skill;
    use qs_workbench::{GameMode, GameOptions};

    let chosen = GameOptions {
        mode: GameMode::Deathmatch,
        bots: 2,
        ..GameOptions::default()
    };
    let mut editor = MapEditor::default();
    assert_eq!(editor.played_game(chosen), None, "every entity shown");
    editor.set_hidden(ShowFilter::Easy, Some(Vec::new()), MapRevision::default());
    assert_eq!(
        editor.played_game(chosen),
        Some(GameOptions {
            skill: Some(Skill::Easy),
            ..chosen
        })
    );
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

// No spec statement: P7-08: a texture chosen in the browser is the current one, and another's
// menu replaces it with that one on every face of the map, as TrenchBroom's Replace Material;
// one undo takes it back
#[test]
fn a_texture_s_menu_replaces_the_current_texture() {
    let dir = keep_copy("replace");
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
    assert!(before.contains(") wall "), "{before}");
    harness.get_by_role_and_label(Role::Button, "wall").click();
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "floor")
        .click_secondary();
    harness.run();
    harness.get_by_label(&replace_with("wall", "floor")).click();
    harness.run();
    let after = map_text(&harness);
    assert!(!after.contains(") wall "), "{after}");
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

// spec MAP-6.9: a WAD file dropped on the window joins the map's `wad` key, by its path from
// the project's folder when in the project, as TrenchBroom appends a dropped WAD (P7-08); one it
// names already is not named twice; one undo takes it back
#[test]
fn a_dropped_wad_joins_the_maps() {
    let dir = keep_copy("drop-wad");
    let wad = dir.join("maps/extra.wad");
    fs::write(&wad, b"WAD2").unwrap();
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
    let drop = |harness: &mut Harness<'static, Option<App>>| {
        harness
            .input_mut()
            .dropped_files
            .push(std::sync::Arc::new(Dropped(wad.clone())));
        harness.run();
    };
    drop(&mut harness);
    let after = map_text(&harness);
    assert!(after.contains(";maps/extra.wad\""), "{after}");
    drop(&mut harness);
    assert_eq!(map_text(&harness), after, "named once");
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("edit.undo", json!({})).unwrap();
    harness.run();
    assert_eq!(map_text(&harness), before);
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

// No spec statement: P6-12, MAP-13: Play from here compiles the open map fast, lit with no
// vis, into the project's build as the game loads it, before it starts the game
#[test]
fn play_from_here_writes_the_map_into_the_build() {
    let dir = keep_copy("play-here");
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
    harness.get_by_label(Text::MapPlayFromHere.get()).click();
    harness.run();
    let built: Vec<PathBuf> = fs::read_dir(dir.join("build"))
        .unwrap()
        .filter_map(|entry| {
            let maps = entry.ok()?.path().join("maps/keep.bsp");
            maps.exists().then_some(maps)
        })
        .collect();
    assert_eq!(built.len(), 1, "the map is in the mod's maps folder");
    let bytes = fs::read(built.first().unwrap()).unwrap();
    let bsp = qs_bsp::Bsp::read(&bytes, qs_bsp::BspLoader::default()).unwrap();
    assert!(!bsp.lighting.is_empty(), "lit");
    assert!(bsp.visibility.is_empty(), "no vis");
}

// No spec statement: L-52: Play, from the toolbar, a key or the menu, plays the map open in the
// Map tab while that tab shows, compiling it into the build as Play from here does; with
// another tab showing it plays the project and compiles no map; from the Game tab it plays
// what it last played
#[test]
fn play_with_the_map_tab_showing_plays_the_open_map() {
    let built = |dir: &Path| -> usize {
        fs::read_dir(dir.join("build")).map_or(0, |entries| {
            entries
                .filter_map(Result::ok)
                .filter(|entry| entry.path().join("maps/keep.bsp").exists())
                .count()
        })
    };
    for (name, tab) in [
        ("play-map", CentreTab::Map),
        ("play-project", CentreTab::Editor),
    ] {
        let dir = keep_copy(name);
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
        if tab == CentreTab::Editor {
            let shell = &mut harness.state_mut().as_mut().unwrap().shell;
            shell.open_paths([dir.join("world.qc")]);
            harness.run();
        }
        let shell = &mut harness.state_mut().as_mut().unwrap().shell;
        assert_eq!(shell.centre_tab(), tab);
        shell.run_chosen(qs_workbench::PLAY);
        harness.run();
        // The open map is compiled into the build only when its tab shows.
        assert_eq!(built(&dir), usize::from(tab == CentreTab::Map), "{name}");
        // The Game tab shows what was last played, and Play there plays that again.
        for entry in fs::read_dir(dir.join("build"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let _gone = fs::remove_file(entry.path().join("maps/keep.bsp"));
        }
        harness.get_by_label(Text::Game.get()).click();
        harness.run();
        let shell = &mut harness.state_mut().as_mut().unwrap().shell;
        assert_eq!(shell.centre_tab(), CentreTab::Game);
        shell.run_chosen(qs_workbench::PLAY);
        harness.run();
        assert_eq!(
            built(&dir),
            usize::from(tab == CentreTab::Map),
            "{name} again"
        );
    }
}

// No spec statement: L-52: Play of a map whose player start is in a wall says so of the start,
// by its origin, and not of a camera
#[test]
fn play_of_a_map_whose_start_has_no_room_says_so() {
    let dir = keep_copy("play-walled");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/keep/gfx/keep.wad");
    fs::create_dir_all(dir.join("gfx")).unwrap();
    fs::copy(fixture, dir.join("gfx/keep.wad")).unwrap();
    // Inside the west wall, which stands from x -272 to -256 the room's whole height.
    let map = dir.join("maps/keep.map");
    let text = fs::read_to_string(&map).unwrap();
    let walled = text.replacen("\"origin\" \"-192 0 24\"", "\"origin\" \"-264 0 128\"", 1);
    assert_ne!(walled, text);
    fs::write(&map, walled).unwrap();
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell.execute("map.open", json!({ "path": map })).unwrap();
    harness.run();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.run_chosen(qs_workbench::PLAY);
    let said = shell.toolbar_error().unwrap_or_default().to_owned();
    assert!(
        said.contains("player start, (-264 0 128)") && !said.contains("camera"),
        "{said}"
    );
    // L-168: the reason comes first, not the command's id.
    assert!(!said.contains(" failed: "), "{said}");
}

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
// that the map can be finished, and says so, until an edit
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
    // The check that the map can be finished runs on its own thread; each frame looks for its
    // answer without waiting.
    let checked = |harness: &Harness<'static, Option<App>>| {
        let shell = harness.state().as_ref().unwrap().shell();
        shell.map_editor().playable().found().is_some()
    };
    while !checked(&harness) {
        harness.step();
        std::thread::yield_now();
    }
    harness.run();
    let shell = harness.state().as_ref().unwrap().shell();
    let found = shell.map_editor().playable().found().unwrap();
    assert_eq!(
        found.exit,
        ExitReach::NoExit,
        "the keep has no trigger_changelevel"
    );
    assert!(harness.query_by_label(Text::MapNoExit.get()).is_some());
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("map.brush_delete", json!({ "entity": 0, "brush": 2 }))
        .unwrap();
    shell.execute("map.find_leaks", json!({})).unwrap();
    harness.run();
    let shell = harness.state().as_ref().unwrap().shell();
    assert!(
        shell.map_editor().playable().found().is_none(),
        "an edit forgets it"
    );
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

/// A texture lump `name`, 16 by 16, every pixel `index`.
fn miptex(name: &str, index: u8) -> Vec<u8> {
    let mut lump = name.as_bytes().to_vec();
    lump.resize(16, 0);
    for value in [16_u32, 16, 40, 40 + 256, 40 + 256 + 64, 40 + 256 + 64 + 16] {
        lump.extend_from_slice(&value.to_le_bytes());
    }
    lump.resize(40 + 256 + 64 + 16 + 4, index);
    lump
}

/// Writes a WAD2 file of `count` textures, `tex00` onwards, at `path`.
fn write_wad(path: &Path, count: u8) {
    let mut builder = WadBuilder::new();
    for n in 0..count {
        let name = format!("tex{n:02}");
        builder
            .add(name.as_bytes(), qs_wad::WAD_TYP_MIPTEX, miptex(&name, n))
            .unwrap();
    }
    fs::write(path, builder.to_bytes().unwrap()).unwrap();
}

/// A copy of the map editor's fixture project whose map names `textures.wad`, of `count`
/// textures, with a palette of the project's own, never id's.
fn textured_copy(name: &str, count: u8) -> PathBuf {
    let dir = keep_copy(name);
    fs::create_dir_all(dir.join("gfx")).unwrap();
    let palette: Vec<u8> = (0..=255_u8).flat_map(|i| [i, 255 - i, 64]).collect();
    fs::write(dir.join("gfx/palette.lmp"), palette).unwrap();
    write_wad(&dir.join("textures.wad"), count);
    let map = dir.join("maps/keep.map");
    let text = fs::read_to_string(&map).unwrap();
    assert!(text.contains("\"wad\" \"gfx/keep.wad\""));
    let text = text.replacen("\"wad\" \"gfx/keep.wad\"", "\"wad\" \"textures.wad\"", 1);
    fs::write(&map, text).unwrap();
    dir
}

/// `harness` with `dir`'s project and its map open, drawn.
fn open_textured(harness: &mut Harness<'static, Option<App>>, dir: &Path) {
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    harness.run();
    harness.run();
}

// No spec statement: P6-10, MAP-5: the texture browser lists every texture of the WAD the
// world names and every name the map's faces use, each with its count of faces, in the tab
// below the view; it decodes exactly the textures whose cells are on screen
#[test]
fn the_texture_browser_shows_the_map_s_textures_decoding_only_those_drawn() {
    let dir = textured_copy("textures", 60);
    let mut harness = accessible();
    open_textured(&mut harness, &dir);
    let shell = harness.state().as_ref().unwrap().shell();
    let browser = shell.map_editor().texture_browser();
    let listing = browser.listing();
    let total = listing.textures.len();
    let names: BTreeSet<&str> = listing.textures.iter().map(|t| t.name.as_str()).collect();
    for n in 0..60 {
        assert!(names.contains(format!("tex{n:02}").as_str()), "tex{n:02}");
    }
    let map = shell.session().context().workbench.map().unwrap();
    for entity in &map.file().entities {
        for brush in entity.brushes() {
            for face in &brush.faces {
                let name = String::from_utf8_lossy(face.texture()).into_owned();
                assert!(names.contains(name.as_str()), "{name}");
            }
        }
    }
    let uses: usize = listing.textures.iter().map(|t| t.uses).sum();
    let faces: usize = map
        .file()
        .entities
        .iter()
        .flat_map(|e| e.brushes())
        .map(|b| b.faces.len())
        .sum();
    assert_eq!(uses, faces);
    // The cells drawn are those within the browser, as wide as the view above it; each
    // decoded once, the rest never.
    let view = harness.get_by_label(Text::MapEditorView.get()).rect();
    let on_screen = (0..60)
        .filter(|n| {
            harness
                .query_all_by_label(&format!("tex{n:02}"))
                .any(|node| node.rect().left() < view.right() && node.rect().right() > view.left())
        })
        .count();
    let decodes = harness
        .state()
        .as_ref()
        .unwrap()
        .shell()
        .map_editor()
        .texture_browser()
        .decodes();
    assert!(on_screen > 0 && on_screen < 60, "{on_screen} on screen");
    assert_eq!(decodes, on_screen);
    harness.run();
    let again = harness
        .state()
        .as_ref()
        .unwrap()
        .shell()
        .map_editor()
        .texture_browser()
        .decodes();
    assert_eq!(again, decodes, "a picture is decoded once");
    let summary = format!("textures.wad, {total} textures");
    assert!(
        harness.query_all_by_label(&summary).next().is_some(),
        "{summary}"
    );
}

// No spec statement: P6-10, MAP-32: a texture another program adds to a WAD the map uses shows
// in the browser with no restart
#[test]
fn a_texture_added_to_the_wad_shows_without_a_restart() {
    let dir = textured_copy("texture-added", 3);
    let mut harness = accessible();
    open_textured(&mut harness, &dir);
    let count = |harness: &Harness<'static, Option<App>>| {
        harness
            .state()
            .as_ref()
            .unwrap()
            .shell()
            .map_editor()
            .texture_browser()
            .listing()
            .textures
            .iter()
            .filter(|t| t.name.starts_with("tex"))
            .count()
    };
    assert_eq!(count(&harness), 3);
    let wad = dir.join("textures.wad");
    let watched = harness
        .state()
        .as_ref()
        .unwrap()
        .shell()
        .map_editor()
        .texture_watched();
    assert_eq!(watched, std::slice::from_ref(&wad));
    write_wad(&wad, 4);
    harness
        .state_mut()
        .as_mut()
        .unwrap()
        .shell
        .files_written(vec![wad]);
    harness.run();
    harness.run();
    assert_eq!(count(&harness), 4);
    assert!(harness.query_all_by_label("tex03").next().is_some());
}

// No spec statement: P6-10: naming another WAD in the world's wad key gives the browser that
// WAD's textures, with no reopening
#[test]
fn a_new_wad_key_gives_the_browser_its_textures() {
    let dir = textured_copy("texture-key", 3);
    let other = dir.join("other.wad");
    let mut builder = WadBuilder::new();
    builder
        .add(b"stone", qs_wad::WAD_TYP_MIPTEX, miptex("stone", 7))
        .unwrap();
    fs::write(&other, builder.to_bytes().unwrap()).unwrap();
    let mut harness = accessible();
    open_textured(&mut harness, &dir);
    harness
        .state_mut()
        .as_mut()
        .unwrap()
        .shell
        .execute(
            "map.set_key",
            json!({ "entity": 0, "key": "wad", "value": "other.wad" }),
        )
        .unwrap();
    harness.run();
    harness.run();
    let shell = harness.state().as_ref().unwrap().shell();
    let listing = shell.map_editor().texture_browser().listing();
    assert!(listing.textures.iter().any(|t| t.name == "stone"));
    assert!(!listing.textures.iter().any(|t| t.name == "tex00"));
    assert_eq!(shell.map_editor().texture_watched(), [other]);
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

/// A file dropped on the window, by its path.
#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        fs::read(&self.0).map_err(|error| error.to_string())
    }
}

// No spec statement: P6-16, MAP-23: a PNG dropped on the texture browser opens its import
// preview, named after the file, its choice of how colours are matched labelled (UI-24); Import
// writes it into the project's WAD, the map's world
// names the WAD, and the browser lists the texture
#[test]
fn a_dropped_png_is_imported_into_the_browser() {
    let dir = keep_copy("import");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/keep/gfx");
    fs::create_dir_all(dir.join("gfx")).unwrap();
    for file in ["keep.wad", "palette.lmp"] {
        fs::copy(fixture.join(file), dir.join("gfx").join(file)).unwrap();
    }
    let image = dir.join("Brick16.png");
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(16, 16, image::Rgba([200, 40, 30, 255]))
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    fs::write(&image, bytes.into_inner()).unwrap();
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
    let over = lowest(&harness, "wall").rect().center();
    harness.hover_at(over);
    harness
        .input_mut()
        .dropped_files
        .push(std::sync::Arc::new(Dropped(image.clone())));
    harness.run();
    let browser = |harness: &Harness<'static, Option<App>>| {
        let shell = harness.state().as_ref().unwrap().shell();
        shell
            .map_editor()
            .texture_browser()
            .importing()
            .map(|i| i.name().to_owned())
    };
    assert_eq!(browser(&harness).as_deref(), Some("brick16"));
    harness.get_by_label(Text::MapColours.get());
    harness.get_by_label(Text::MapImportSave.get()).click();
    harness.run();
    harness.run();
    assert_eq!(browser(&harness), None, "the preview closed");
    let shell = harness.state().as_ref().unwrap().shell();
    let names: Vec<&str> = shell
        .map_editor()
        .texture_browser()
        .listing()
        .textures
        .iter()
        .map(|t| t.name.as_str())
        .collect();
    assert!(names.contains(&"brick16"), "{names:?}");
    let wad = project_wad(&dir);
    assert!(wad.is_file());
    assert!(map_text(&harness).contains("\"wad\" \"gfx/keep.wad;textures/"));
    // A changed image imported again replaces the texture, and the open map shows the new one.
    let decoded = |harness: &Harness<'static, Option<App>>| {
        let shell = harness.state().as_ref().unwrap().shell();
        shell.map_editor().texture_browser().decoded("brick16")
    };
    let first = decoded(&harness).unwrap();
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(16, 16, image::Rgba([30, 40, 200, 255]))
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    fs::write(&image, bytes.into_inner()).unwrap();
    harness.hover_at(over);
    harness
        .input_mut()
        .dropped_files
        .push(std::sync::Arc::new(Dropped(image)));
    harness.run();
    harness.get_by_label(Text::MapImportSave.get()).click();
    harness.run();
    harness.run();
    let second = decoded(&harness).unwrap();
    assert_ne!(second.rgba, first.rgba, "the browser shows the new picture");
    let shell = harness.state().as_ref().unwrap().shell();
    let count = shell
        .map_editor()
        .texture_browser()
        .listing()
        .textures
        .iter()
        .filter(|t| t.name == "brick16")
        .count();
    assert_eq!(count, 1, "replaced, not added");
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

// spec PRJ-1.6: a file opened from Finder or the command line opens in the nearest project
// above it, which opens first unless it is open; a map outside every project opens in the
// one open; a file with no project above it opens its folder when no project is open; a
// folder is a project
#[test]
fn opened_files_open_in_their_project() {
    let dir = TempDir::new("open-paths");
    let root = dir.path();
    let project = root.join("mod/qc");
    fs::create_dir_all(project.join("client")).unwrap();
    fs::write(project.join("progs.src"), "progs.dat\nclient/player.qc\n").unwrap();
    fs::write(project.join("client/player.qc"), "void() player = {};\n").unwrap();
    fs::create_dir_all(root.join("maps")).unwrap();
    fs::write(
        root.join("maps/start.map"),
        "{\n\"classname\" \"worldspawn\"\n}\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("loose")).unwrap();
    fs::write(root.join("loose/a.qc"), "void() a = {};\n").unwrap();
    let mut harness = accessible();
    let shell = harness.state_mut().as_mut().unwrap().shell_mut();

    shell.open_paths([project.join("client/player.qc")]);
    assert_eq!(shell.workbench().root(), Some(project.as_path()));
    assert_eq!(
        shell
            .workbench()
            .open()
            .map(|open| open.path().to_path_buf()),
        Some(project.join("client/player.qc"))
    );

    shell.open_paths([root.join("maps/start.map")]);
    assert_eq!(shell.workbench().root(), Some(project.as_path()));
    assert_eq!(
        shell.workbench().map().map(|map| map.path().to_path_buf()),
        Some(root.join("maps/start.map"))
    );

    shell.open_paths([root.join("loose/a.qc")]);
    assert_eq!(shell.workbench().root(), Some(project.as_path()));

    let mut harness = accessible();
    let shell = harness.state_mut().as_mut().unwrap().shell_mut();
    shell.open_paths([root.join("loose/a.qc")]);
    assert_eq!(shell.workbench().root(), Some(root.join("loose").as_path()));
    shell.open_paths([root.join("mod/qc")]);
    assert_eq!(shell.workbench().root(), Some(project.as_path()));
}

// spec PRJ-1.6: a second launch with paths hands them to the window already running, over the
// app's socket, which opens them in their project and shows them; with no paths, or no window
// answering, the launch opens its own; of launches that start together, the one holding the
// app's lock file opens the window
#[test]
fn a_second_launch_hands_its_paths_to_the_running_window() {
    let dir = TempDir::new("forward");
    let project = dir.path().join("mod");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join("progs.src"), "progs.dat\nworld.qc\n").unwrap();
    fs::write(project.join("world.qc"), "void() worldspawn = {};\n").unwrap();
    let socket = if cfg!(windows) {
        PathBuf::from(format!(
            r"\\.\pipe\quakec-studio-forward-{}",
            std::process::id()
        ))
    } else {
        dir.path().join("app.sock")
    };
    let world = project.join("world.qc");
    let lock = dir.path().join("cache/app.lock");
    assert!(!forward_paths(&socket, std::slice::from_ref(&world)));
    // The first launch takes the lock and opens the window; another that starts while no
    // window answers yet opens its own once it has waited.
    let first = Launch::claim(
        Some(&lock),
        &socket,
        std::slice::from_ref(&world),
        Duration::ZERO,
    );
    assert!(matches!(first, Launch::Window(Some(_))), "{first:?}");
    let second = Launch::claim(
        Some(&lock),
        &socket,
        std::slice::from_ref(&world),
        Duration::ZERO,
    );
    assert!(matches!(second, Launch::Window(None)), "{second:?}");

    let ctx = egui::Context::default();
    let mut app = App::checked_on_the_frame(&ctx, None).unwrap();
    let (woken, wake) = std::sync::mpsc::channel();
    let host = Host::listen(&socket, move || {
        let _sent = woken.send(());
    })
    .unwrap();
    app.shell_mut().set_host(host);
    assert!(!forward_paths(&socket, &[]));
    let start = project.join("start.map");
    fs::write(&start, "{\n\"classname\" \"worldspawn\"\n}\n").unwrap();
    app.shell_mut().open_paths([start]);
    frame(&ctx, &mut app);
    assert_eq!(app.shell().centre_tab(), CentreTab::Map);
    // With the window answering, a launch that cannot take the lock hands it its paths.
    let forwarded = std::thread::spawn({
        let world = world.clone();
        move || Launch::claim(Some(&lock), &socket, &[world], Duration::ZERO)
    });
    wake.recv().unwrap();
    frame(&ctx, &mut app);
    assert!(matches!(forwarded.join().unwrap(), Launch::Forwarded));
    drop(first);
    let workbench = app.shell().workbench();
    assert_eq!(workbench.root(), Some(project.as_path()));
    assert_eq!(
        workbench.open().map(|open| open.path().to_path_buf()),
        Some(world)
    );
    assert_eq!(app.shell().centre_tab(), CentreTab::Editor);
}

/// Whether `harness` shows the help button for `topic`.
fn has_help(harness: &Harness<'static, Option<App>>, topic: Topic) -> bool {
    let name = help_for(topic.title().get());
    harness
        .query_all_by_label(&name)
        .any(|node| node.accesskit_node().role() == Role::Button)
}

/// The buttons `harness` shows whose name has no word in it, such as an icon's character alone.
fn wordless_buttons(harness: &Harness<'static, Option<App>>) -> Vec<String> {
    harness
        .root()
        .children_recursive()
        .filter(|node| node.accesskit_node().role() == Role::Button)
        .filter_map(|node| node.accesskit_node().label())
        .filter(|label| !label.chars().any(char::is_alphabetic))
        .collect()
}

// QA-16: every panel heading, the toolbar, the centre's and the bottom panel's tabs, and the
// map editor's tab row have a help button for what they show; no button is named by an icon
// alone; the icon-only and play controls have tooltips.
#[test]
fn every_panel_tab_and_tool_has_help() {
    let dir = keep_copy("help");
    let mut harness = accessible();
    for topic in [
        Topic::Toolbar,
        Topic::Project,
        Topic::Properties,
        Topic::Console,
        Topic::Editor,
    ] {
        assert!(has_help(&harness, topic), "{topic:?}");
    }
    // P7-15: each panel has its help when its dock shows it.
    for (panel, topic) in [
        (DockPanel::Symbols, Topic::Symbols),
        (DockPanel::Entities, Topic::Entities),
        (DockPanel::Agent, Topic::Agent),
    ] {
        show_panel(&mut harness, panel);
        assert!(has_help(&harness, topic), "{topic:?}");
    }
    show_panel(&mut harness, DockPanel::Project);
    show_panel(&mut harness, DockPanel::Properties);
    assert_eq!(wordless_buttons(&harness), Vec::<String>::new());
    for (panel, topic) in [
        (DockPanel::Problems, Topic::Problems),
        (DockPanel::Debugger, Topic::Debugger),
        (DockPanel::Terminal, Topic::Terminal),
        (DockPanel::Git, Topic::Git),
    ] {
        show_panel(&mut harness, panel);
        assert!(has_help(&harness, topic), "{topic:?}");
    }
    harness
        .get_by_role_and_label(Role::Button, Text::Game.get())
        .click();
    harness.run();
    assert!(has_help(&harness, Topic::Game), "Game");
    // A tooltip says what an icon-only control and each play control does: the tooltip is a
    // second node with the control's name.
    harness
        .get_by_role_and_label(Role::Button, Text::ToggleLeftPanel.get())
        .hover();
    harness.run();
    let tip = Text::ToggleLeftPanel.get();
    assert!(harness.query_all_by_value(tip).count() + harness.query_all_by_label(tip).count() > 1);
    let step = harness
        .query_all_by_label_contains(Text::Step.get())
        .find(|node| node.accesskit_node().role() == Role::Button)
        .unwrap();
    step.hover();
    harness.run();
    assert!(
        harness.query_by_value(Text::StepHint.get()).is_some()
            || harness.query_by_label(Text::StepHint.get()).is_some()
    );

    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    harness.run();
    // Search waits for a project (L-116).
    harness
        .get_by_role_and_label(Role::Button, Text::ProjectSearch.get())
        .click();
    harness.run();
    assert!(has_help(&harness, Topic::Search), "Search");
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    harness.run();
    show_panel(&mut harness, DockPanel::Map);
    for topic in [
        Topic::MapOutline,
        Topic::MapProperties,
        Topic::MapView,
        Topic::MapTextures,
    ] {
        assert!(has_help(&harness, topic), "{topic:?}");
    }
    for (tab, topic) in [
        (Text::MapPrefabs, Topic::MapPrefabs),
        (Text::MapIssues, Topic::MapIssues),
        (Text::MapLogic, Topic::MapLogic),
        (Text::Entities, Topic::MapEntities),
    ] {
        harness
            .get_by_role_and_label(Role::Button, tab.get())
            .click();
        harness.run();
        assert!(has_help(&harness, topic), "{topic:?}");
    }
    assert_eq!(wordless_buttons(&harness), Vec::<String>::new());
    // No two help buttons share a name, so a screen reader tells them apart.
    let helps: Vec<String> = harness
        .query_all_by_label_contains(&help_for(""))
        .filter(|node| node.accesskit_node().role() == Role::Button)
        .filter_map(|node| node.accesskit_node().label())
        .collect();
    let unique: BTreeSet<&String> = helps.iter().collect();
    assert_eq!(unique.len(), helps.len(), "{helps:?}");
    // Each map tool's tooltip says what it does.
    harness
        .get_by_role_and_label(Role::Button, Text::MapToolBrush.get())
        .hover();
    harness.run();
    let hint = icon_hint(Text::MapToolBrush.get(), Text::MapBrushHint.get());
    assert!(
        harness.query_by_value(&hint).is_some() || harness.query_all_by_label(&hint).count() > 0
    );
}

// QA-9: the interface zooms to 300 percent: view.zoom sets the size egui draws at, egui's own
// zoom keys are kept in the layout and held to the range, and the menu's steps are 10 percent
#[test]
fn the_interface_zooms_and_the_layout_keeps_it() {
    let mut harness = accessible();
    let zoom = |harness: &Harness<'static, Option<App>>| {
        harness.state().as_ref().unwrap().shell.layout().zoom.get()
    };
    run_command_with(&mut harness, qs_layout::ZOOM, json!({ "zoom": 2.0 }));
    assert!((harness.ctx.zoom_factor() - 2.0).abs() < f32::EPSILON);
    // As Cmd+Minus does.
    harness.ctx.set_zoom_factor(1.5);
    harness.run();
    assert!((zoom(&harness) - 1.5).abs() < f32::EPSILON);
    harness.ctx.set_zoom_factor(9.0);
    harness.run();
    assert!((zoom(&harness) - qs_layout::Zoom::MAX).abs() < f32::EPSILON);
    assert!((harness.ctx.zoom_factor() - qs_layout::Zoom::MAX).abs() < f32::EPSILON);
    harness
        .state_mut()
        .as_mut()
        .unwrap()
        .shell
        .zoom(ZoomStep::Actual);
    harness.run();
    assert!((harness.ctx.zoom_factor() - 1.0).abs() < f32::EPSILON);
    harness
        .state_mut()
        .as_mut()
        .unwrap()
        .shell
        .zoom(ZoomStep::In);
    harness.run();
    assert!((zoom(&harness) - 1.1).abs() < 1e-6);
    harness
        .state_mut()
        .as_mut()
        .unwrap()
        .shell
        .zoom(ZoomStep::Out);
    harness.run();
    assert!((zoom(&harness) - 1.0).abs() < 1e-6);
}

// QA-9: the look follows the display settings: light or dark, the increased-contrast palette,
// and no animation with reduced motion; a fixed app keeps its look through focus changes
#[test]
fn the_look_follows_the_display_settings() {
    let mut harness = accessible();
    let ctx = harness.ctx.clone();
    let palette = |harness: &Harness<'static, Option<App>>| {
        harness.state().as_ref().unwrap().shell.theme().palette()
    };
    assert_eq!(palette(&harness), (Mode::Dark, Contrast::Standard));
    let wanted = Display {
        mode: Mode::Light,
        contrast: Contrast::Increased,
        motion: Motion::Reduced,
    };
    harness
        .state_mut()
        .as_mut()
        .unwrap()
        .show_display(&ctx, wanted);
    harness.run();
    assert_eq!(palette(&harness), (Mode::Light, Contrast::Increased));
    // egui draws its light style, the one the theme wrote, whatever the system says.
    assert_eq!(ctx.theme(), egui::Theme::Light);
    assert!(ctx.global_style().animation_time.abs() < f32::EPSILON);
    assert!(!ctx.global_style().visuals.text_cursor.blink);
    let increased = Theme::load_with(Mode::Light, Contrast::Increased).unwrap();
    assert_eq!(
        ctx.global_style().visuals.panel_fill,
        increased.color(Token::SurfacePanel)
    );
    harness
        .state_mut()
        .as_mut()
        .unwrap()
        .show_display(&ctx, Display::default());
    harness.run();
    assert_eq!(palette(&harness), (Mode::Dark, Contrast::Standard));
    assert!(ctx.global_style().animation_time > 0.0);
    // A fixed app does not read the system's settings when its window gains focus.
    harness.input_mut().focused = false;
    harness.run();
    harness.input_mut().focused = true;
    harness.run();
    assert_eq!(palette(&harness), (Mode::Dark, Contrast::Standard));
}

// QA-9: each increased-contrast palette's muted text is further from its panel than the
// standard palette's
#[test]
fn the_increased_palettes_have_more_contrast() {
    for mode in [Mode::Dark, Mode::Light] {
        let standard = Theme::load_with(mode, Contrast::Standard).unwrap();
        let increased = Theme::load_with(mode, Contrast::Increased).unwrap();
        let gap = |theme: &Theme| {
            let [r, g, b, _] = theme.color(Token::TextMuted).to_array();
            let [pr, pg, pb, _] = theme.color(Token::SurfacePanel).to_array();
            r.abs_diff(pr) as u32 + g.abs_diff(pg) as u32 + b.abs_diff(pb) as u32
        };
        assert!(gap(&increased) > gap(&standard), "{mode:?}");
    }
}

/// The controls `harness` shows with no name a screen reader can say: their roles and values.
fn nameless_controls(harness: &Harness<'static, Option<App>>) -> Vec<String> {
    harness
        .root()
        .children_recursive()
        .filter(|node| {
            matches!(
                node.accesskit_node().role(),
                Role::Button
                    | Role::TextInput
                    | Role::MultilineTextInput
                    | Role::CheckBox
                    | Role::RadioButton
                    | Role::ComboBox
                    | Role::SpinButton
                    | Role::Slider
                    | Role::Link
                    | Role::Tab
            )
        })
        .filter(|node| {
            node.accesskit_node()
                .label()
                .is_none_or(|label| label.trim().is_empty())
        })
        .map(|node| {
            format!(
                "{:?} {:?}",
                node.accesskit_node().role(),
                node.accesskit_node().value()
            )
        })
        .collect()
}

// QA-9: every control of the map editor, its tools' settings and each bottom tab has a name a
// screen reader can say
#[test]
fn every_map_editor_control_has_a_name() {
    let dir = keep_copy("names");
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    shell.execute("map.select", json!({ "entity": 2 })).unwrap();
    harness.run();
    let mut found = Vec::new();
    found.extend(nameless_controls(&harness));
    for tool in [
        Text::MapToolBrush,
        Text::MapToolClip,
        Text::MapToolVertex,
        Text::MapToolMove,
        Text::MapToolMeasure,
        Text::MapToolShape,
    ] {
        harness
            .get_by_role_and_label(Role::Button, tool.get())
            .click();
        harness.run();
        found.extend(
            nameless_controls(&harness)
                .into_iter()
                .map(|c| format!("{tool:?}: {c}")),
        );
    }
    for tab in [
        Text::Entities,
        Text::MapPrefabs,
        Text::MapIssues,
        Text::MapLogic,
    ] {
        harness
            .get_by_role_and_label(Role::Button, tab.get())
            .click();
        harness.run();
        found.extend(
            nameless_controls(&harness)
                .into_iter()
                .map(|c| format!("{tab:?}: {c}")),
        );
    }
    for tab in [Text::Console, Text::Debugger, Text::Terminal, Text::Git] {
        harness
            .get_by_role_and_label(Role::Button, &panel_button(tab.get()))
            .click();
        harness.run();
        found.extend(
            nameless_controls(&harness)
                .into_iter()
                .map(|c| format!("{tab:?}: {c}")),
        );
    }
    found.sort();
    found.dedup();
    assert!(found.is_empty(), "{found:#?}");
}

// QA-9: an app that follows the system reads its accessibility settings at the first frame and
// each time its window gains focus, not on every frame, and follows the appearance each frame
#[test]
fn the_settings_are_read_at_the_start_and_on_focus() {
    let ctx = egui::Context::default();
    let mut app = App::checked_on_the_frame(&ctx, None).unwrap();
    app.follow = crate::Follow::System {
        focused: crate::Focused::NotYet,
    };
    let reads = std::cell::Cell::new(0_u32);
    let increased = |ctx: &egui::Context| {
        reads.set(reads.get() + 1);
        Display {
            mode: Display::mode(ctx),
            contrast: Contrast::Increased,
            motion: Motion::Reduced,
        }
    };
    let frame = |app: &mut App, focused: bool| {
        let input = RawInput {
            focused,
            ..RawInput::default()
        };
        let mut output = ctx.run_ui(input, |ui| app.follow_display_with(ui.ctx(), increased));
        output.textures_delta.clear();
    };
    frame(&mut app, true);
    assert_eq!(reads.get(), 1, "read at the first frame");
    assert_eq!(
        app.shell.theme().palette(),
        (Mode::Dark, Contrast::Increased)
    );
    frame(&mut app, true);
    frame(&mut app, false);
    frame(&mut app, false);
    assert_eq!(reads.get(), 1, "not read while focus stays or is lost");
    assert_eq!(
        app.shell.theme().palette(),
        (Mode::Dark, Contrast::Increased)
    );
    frame(&mut app, true);
    assert_eq!(reads.get(), 2, "read again when focus comes back");
}

// QA-9: at 200 percent zoom in a 1440 by 900 window the Map tab keeps its view at its least
// height and its browser's tabs below it, scrolling rather than drawing under the bottom panel
#[test]
fn the_map_tab_keeps_its_view_and_browser_at_200_percent() {
    let dir = keep_copy("zoomed");
    let mut harness = accessible();
    run_command_with(&mut harness, qs_layout::ZOOM, json!({ "zoom": 2.0 }));
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    harness.run();
    let view = harness.get_by_label(Text::MapEditorView.get()).rect();
    assert!(view.height() >= MIN_VIEW_HEIGHT - 1.0, "{view:?}");
    let textures = harness
        .get_by_role_and_label(Role::Button, Text::MapTextures.get())
        .rect();
    assert!(
        textures.top() >= view.bottom() - 1.0,
        "{textures:?} {view:?}"
    );
    // The Show picker stays beside its label, within the centre.
    let show = harness
        .get_by_role_and_label(Role::ComboBox, Text::MapShowPicker.get())
        .rect();
    let label = harness.get_by_label(Text::MapShow.get()).rect();
    assert!(
        (show.center().y - label.center().y).abs() < show.height(),
        "{show:?} {label:?}"
    );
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

// No spec statement: P7-15: as Zed's status-bar panel buttons, a click shows that panel in its
// dock, a second click hides the dock, and the button's menu moves the panel to another dock,
// where it then shows; the layout file keeps where each panel is
#[test]
fn the_status_bar_switches_hides_and_moves_panels() {
    let mut harness = accessible();
    let button = |panel: DockPanel| panel_button(panel_topic(panel).0.get());
    let layout = |harness: &Harness<'static, Option<App>>| {
        *harness.state().as_ref().unwrap().shell().layout()
    };
    harness
        .get_by_role_and_label(Role::Button, &button(DockPanel::Map))
        .click();
    harness.run();
    harness.get_by_role_and_label(Role::Heading, Text::Map.get());
    assert!(
        harness
            .query_by_role_and_label(Role::Heading, Text::Project.get())
            .is_none(),
        "one panel a dock"
    );
    harness
        .get_by_role_and_label(Role::Button, &button(DockPanel::Map))
        .click();
    harness.run();
    assert!(!layout(&harness).left.visible, "the dock hidden");
    harness
        .get_by_role_and_label(Role::Button, &button(DockPanel::Agent))
        .click_secondary();
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, Text::MoveToLeftDock.get())
        .click();
    harness.run();
    let moved = layout(&harness);
    assert_eq!(moved.docks.place(DockPanel::Agent), Panel::Left);
    assert!(moved.left.visible, "shown where it went");
    harness.get_by_role_and_label(Role::Heading, Text::Agent.get());
    let written = toml::to_string(&moved.as_written()).unwrap();
    let read: Layout = toml::from_str(&written).unwrap();
    assert_eq!(read.docks, moved.docks);
}

// No spec statement: P7-12: a panel's contents wider than it never widen it: it keeps the size
// the layout gives it, frame after frame, rather than growing to its contents on one frame and
// being set back the next, which made the whole centre jump from side to side
#[test]
fn a_panel_keeps_its_size_with_contents_wider_than_it() {
    let dir = keep_copy("panel-width");
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    // The outline's row of a group whose name no panel of this width holds.
    shell
        .execute(
            "map.group",
            json!({ "name": "a_group_whose_name_runs_far_past_the_edge_of_the_panel", "entities": [2] }),
        )
        .unwrap();
    let mut lefts = Vec::new();
    for _ in 0..6 {
        harness.run();
        let tab = harness.get_by_role_and_label(Role::Button, Text::Editor.get());
        lefts.push(tab.rect().min.x);
    }
    assert!(
        lefts
            .iter()
            .all(|left| (left - lefts.first().unwrap()).abs() < 0.5),
        "the centre stays put each frame: {lefts:?}"
    );
    assert!(
        lefts.first().unwrap() < &(240.0 + 24.0),
        "the centre starts after the panel's own size: {lefts:?}"
    );
}

// No spec statement: P7-16 (#981), UI-14: no side panel shows a text button. With a project and
// a map open and an entity selected, every button in the Project, Symbols, Entities, Map and
// Properties panels is an icon with its name, a row of a list, or the panel's `?` help
#[test]
fn no_side_panel_shows_a_text_button() {
    let dir = std::env::temp_dir().join(format!("qs-desktop-icons-{}", std::process::id()));
    let _gone = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("progs.src"), "progs.dat\nworld.qc\n").unwrap();
    fs::write(
        dir.join("world.qc"),
        "float health;\n.float ammo;\nvoid() worldspawn = {};\n",
    )
    .unwrap();
    // The linked map, with an angle and a target on its last entity, so the fields' own
    // controls are shown too.
    let path = dir.join("linked.map");
    let map = LINKED_MAP.replace(
        "\"origin\" \"0 0 64\"",
        "\"origin\" \"0 0 64\"\n\"angle\" \"90\"\n\"target\" \"gate\"",
    );
    assert_ne!(map, LINKED_MAP);
    fs::write(&path, map).unwrap();
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell.execute("map.open", json!({ "path": path })).unwrap();
    harness.run();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("map.select", json!({ "entity": 6 })).unwrap();
    harness.run();
    for (panel, pane) in [
        (DockPanel::Project, Text::LeftPanel),
        (DockPanel::Symbols, Text::LeftPanel),
        (DockPanel::Entities, Text::LeftPanel),
        (DockPanel::Map, Text::LeftPanel),
        (DockPanel::Properties, Text::RightPanel),
    ] {
        show_panel(&mut harness, panel);
        harness.run();
        let pane = harness.get_by_role_and_label(Role::Pane, pane.get());
        let buttons: Vec<_> = pane
            .children_recursive()
            .filter(|node| node.accesskit_node().role() == Role::Button)
            .collect();
        assert!(!buttons.is_empty(), "{panel:?} shows no control");
        let text: Vec<String> = buttons
            .iter()
            .filter(|node| !matches!(node.accesskit_node().class_name(), Some(ICON_BUTTON | ROW)))
            .map(|node| node.accesskit_node().label().unwrap_or_default())
            .collect();
        assert!(text.is_empty(), "{panel:?} has text buttons: {text:?}");
    }
    // The selected entity's angle shows its controls as icons; a target's Pick, which needs
    // the project's code to fire entities by the key, is in the map editor's snapshot.
    for name in [Text::MapAngleUp, Text::MapAngleDown] {
        harness.get_by_role_and_label(Role::Button, name.get());
    }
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

// UI-23, #971: every command runs from the command line: its id typed and entered asks for its
// first parameter, by name and place, or with none runs it, the line saying what happened; one
// whose precondition is not met says why and keeps what was typed (L-114, UI-25)
#[test]
fn every_command_is_entered_on_the_command_line() {
    let mut harness = accessible();
    run_command(&mut harness, FOCUS_COMMAND_LINE);
    harness.run();
    let commands: Vec<(String, usize, Option<Precondition>)> = {
        let session = harness.state().as_ref().unwrap().shell().session();
        session
            .registry()
            .commands()
            .map(|info| {
                let fields = params::fields(info.params()).len();
                let unmet = session.unmet_precondition(info);
                (info.id().as_str().to_owned(), fields, unmet)
            })
            .collect()
    };
    assert!(commands.len() > 200, "{}", commands.len());
    assert!(commands.iter().any(|(_, _, unmet)| unmet.is_some()));
    for (id, fields, unmet) in commands {
        // Entering a focus command moves the keyboard, so it is brought back each time.
        run_command(&mut harness, FOCUS_COMMAND_LINE);
        harness.run();
        type_text(&mut harness, &id);
        press(&mut harness, egui::Key::Enter);
        let line = &harness.state().as_ref().unwrap().shell().command_line;
        let (prompt, typed, noted) = line.state();
        if unmet.is_some() {
            assert_eq!((prompt, typed, noted), (None, id.as_str(), true), "{id}");
            press(&mut harness, egui::Key::Escape);
            continue;
        }
        assert_eq!(typed, "", "{id}");
        match (fields, prompt) {
            (0, None) => assert!(noted, "{id} neither ran nor failed"),
            (count, Some(prompt)) => {
                assert_eq!(
                    (prompt.command.as_str(), prompt.place),
                    (id.as_str(), (1, count))
                );
                press(&mut harness, egui::Key::Escape);
                let line = &harness.state().as_ref().unwrap().shell().command_line;
                assert_eq!(line.state().0, None, "{id}");
            }
            (count, None) => {
                assert_eq!(count, 0, "{id}: no parameter was asked for");
            }
        }
    }
}

// No spec statement: L-44, the acceptance criterion: a click on the status bar's counts shows
// the Problems panel, and keeps it shown on a second click
#[test]
fn the_status_bars_counts_show_the_problems() {
    let mut harness = accessible();
    let shown = |harness: &Harness<'static, Option<App>>| {
        let shell = harness.state().as_ref().unwrap().shell();
        let docks = shell.layout().docks;
        (
            docks.shown(qs_layout::Panel::Bottom),
            shell.layout().bottom.visible,
        )
    };
    run_command_with(
        &mut harness,
        "view.show_panel",
        json!({ "panel": "console", "when_shown": "keep" }),
    );
    harness.run();
    assert_eq!(shown(&harness).0, Some(qs_layout::DockPanel::Console));
    let errors = format!("{} 0", Text::ErrorCount.get());
    for _ in 0..2 {
        harness.get_by_role_and_label(Role::Button, &errors).click();
        harness.run();
        harness.run();
        assert_eq!(
            shown(&harness),
            (Some(qs_layout::DockPanel::Problems), true)
        );
    }
}

// No spec statement: L-114, UI-25: with no project open, a command that needs one is offered
// greyed with the reason in the command line, and entering it says the reason instead of
// asking for its parameters; a key bound to one says it in the toolbar instead of running it
#[test]
fn the_command_line_and_keys_say_why_a_command_cannot_run() {
    let mut harness = accessible();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Semicolon);
    harness.run();
    harness.run();
    let reason = Text::UnmetProject.get();
    type_text(&mut harness, "git.commit");
    assert!(harness.query_all_by_label(reason).next().is_some());
    press(&mut harness, egui::Key::Enter);
    let line = &harness.state().as_ref().unwrap().shell().command_line;
    let (asked, typed, noted) = line.state();
    assert_eq!((asked, typed, noted), (None, "git.commit", true));
    assert!(harness.query_all_by_label(reason).next().is_some());
    let app = harness.state_mut().as_mut().unwrap();
    app.shell.run_chosen(qs_workbench::BUILD_PROJECT);
    assert_eq!(app.shell.toolbar_error(), Some(reason));
}

// No spec statement: L-114, UI-25: the app says each unmet precondition in the words the
// session, the CLI, the agent and MCP use
#[test]
fn the_app_says_each_precondition_as_the_session_does() {
    for precondition in [
        Precondition::Project,
        Precondition::Map,
        Precondition::Game,
        Precondition::PausedGame,
        Precondition::ProjectGame,
    ] {
        assert_eq!(Text::unmet(precondition).get(), precondition.sentence());
    }
}

/// A context whose project comes and goes, for the command line's refusals.
struct ProjectComes(std::cell::Cell<bool>);

impl qs_commands::Preconditions for ProjectComes {
    fn is_met(&self, precondition: Precondition) -> bool {
        precondition == Precondition::Project && self.0.get()
    }
}

impl SourceValues for ProjectComes {
    fn values(&mut self, _: ValueSource) -> Vec<Offer> {
        Vec::new()
    }
}

/// The toy command's id.
const SAY: &str = "toy.say";

/// Says the name it is given, with `task.run`'s one parameter; needs a project.
struct Say;

impl qs_commands::Command<ProjectComes> for Say {
    const ID: &'static str = SAY;
    const SUMMARY: &'static str = "Says the name.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Project];
    type Params = RunTaskParams;
    type Output = String;
    type Error = std::io::Error;

    fn run(
        &self,
        _: &mut ProjectComes,
        params: RunTaskParams,
    ) -> Result<qs_commands::Outcome<String, ProjectComes>, std::io::Error> {
        Ok(qs_commands::Outcome::unchanged(params.name))
    }
}

// No spec statement: L-114, UI-25: a command named while its precondition is unmet is refused
// before it is asked for or goes into the history, keeping its name in the field; one whose
// precondition stops being met while its parameter is asked for is given up, keeping no value
#[test]
fn the_command_line_refuses_before_the_history_and_drops_a_given_value() {
    let mut registry = qs_commands::Registry::new();
    registry.register(Say).unwrap();
    let mut session =
        qs_commands::Session::new(ProjectComes(std::cell::Cell::new(false)), registry);
    let mut line = CommandLineView::default();
    assert_eq!(line.picked(&mut session, SAY.to_owned()), None);
    let (asked, typed, noted) = line.state();
    assert_eq!((asked.is_none(), typed, noted), (true, SAY, true));
    assert!(line.history().is_empty());
    session.context().0.set(true);
    assert_eq!(line.picked(&mut session, SAY.to_owned()), None);
    assert!(line.state().0.is_some());
    assert_eq!(line.history(), [SAY]);
    session.context().0.set(false);
    assert_eq!(line.picked(&mut session, "god".to_owned()), None);
    let (asked, typed, noted) = line.state();
    assert_eq!((asked.is_none(), typed, noted), (true, "", true));
}

// UI-23, #971: the command line's key brings the keyboard to it; Tab completes a name, Enter
// runs the command, Up brings the line back, and a parameter is asked for and taken
#[test]
fn the_command_line_completes_runs_recalls_and_asks() {
    let mut harness = accessible();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Semicolon);
    harness.run();
    harness.run();
    let field = harness.get_by_role_and_label(Role::TextInput, Text::CommandLine.get());
    assert!(field.is_focused());
    let place = |harness: &Harness<'static, Option<App>>| {
        harness
            .state()
            .as_ref()
            .unwrap()
            .shell()
            .layout()
            .game_place
    };
    let before = place(&harness);
    type_text(&mut harness, "toggle_embedded");
    press(&mut harness, egui::Key::Tab);
    let typed = |harness: &Harness<'static, Option<App>>| {
        let line = &harness.state().as_ref().unwrap().shell().command_line;
        line.state().1.to_owned()
    };
    assert_eq!(typed(&harness), "view.toggle_embedded_game");
    // Tab completed the name and left the keyboard in the field.
    let field = harness.get_by_role_and_label(Role::TextInput, Text::CommandLine.get());
    assert!(field.is_focused());
    press(&mut harness, egui::Key::Enter);
    assert_ne!(place(&harness), before);
    harness.get_by_label(&command_ran("view.toggle_embedded_game"));
    press(&mut harness, egui::Key::ArrowUp);
    assert_eq!(typed(&harness), "view.toggle_embedded_game");
    press(&mut harness, egui::Key::ArrowDown);
    assert_eq!(typed(&harness), "");
    // L-44: a name several commands start lists them above the line, each with what it does,
    // the first marked; Down moves the mark and Tab completes to the marked command.
    let offered = |harness: &Harness<'static, Option<App>>, typed: &str| -> Vec<String> {
        let shell = harness.state().as_ref().unwrap().shell();
        let registry = shell.session().registry();
        let ids = registry.listed(typed).into_iter();
        ids.map(|info| info.id().as_str().to_owned()).collect()
    };
    type_text(&mut harness, "view.toggle");
    let toggles = offered(&harness, "view.toggle");
    assert!(toggles.len() > 2, "{toggles:?}");
    harness.get_by_role_and_label(Role::ListBox, Text::CommandLineOffers.get());
    for id in toggles.iter().take(2) {
        harness.get_by_label(id);
    }
    let summary = {
        let shell = harness.state().as_ref().unwrap().shell();
        shell
            .session()
            .registry()
            .get(toggles.first().unwrap())
            .unwrap()
            .summary()
    };
    harness.get_by_label(summary);
    press(&mut harness, egui::Key::ArrowDown);
    press(&mut harness, egui::Key::Tab);
    assert_eq!(Some(&typed(&harness)), toggles.get(1));
    press(&mut harness, egui::Key::Escape);
    assert_eq!(typed(&harness), "");
    assert!(
        harness
            .query_by_role_and_label(Role::ListBox, Text::CommandLineOffers.get())
            .is_none(),
        "nothing typed lists nothing"
    );
    // A `/` alone lists every command, and one after it names a command as without it.
    type_text(&mut harness, "/");
    harness.get_by_role_and_label(Role::ListBox, Text::CommandLineOffers.get());
    let all = offered(&harness, "/");
    harness.get_by_label(all.first().unwrap());
    type_text(&mut harness, "view.toggle_embedded");
    press(&mut harness, egui::Key::Enter);
    harness.get_by_label(&command_ran("view.toggle_embedded_game"));
    assert_eq!(typed(&harness), "");
    // A click on a listed command runs it, as Enter on it would.
    type_text(&mut harness, "toggle_embedded");
    let twice = place(&harness);
    assert_eq!(twice, before, "toggled twice so far");
    harness.get_by_label("view.toggle_embedded_game").click();
    harness.run();
    harness.run();
    assert_eq!(typed(&harness), "");
    assert_ne!(place(&harness), twice, "the click toggled it again");
    // The click left the keyboard in the field.
    let field = harness.get_by_role_and_label(Role::TextInput, Text::CommandLine.get());
    assert!(field.is_focused());
    // A parameter is asked for by name, and what is typed for it is taken.
    type_text(&mut harness, "view.show_panel");
    press(&mut harness, egui::Key::Enter);
    let line = &harness.state().as_ref().unwrap().shell().command_line;
    let prompt = line.state().0.unwrap();
    assert_eq!((prompt.field.name.as_str(), prompt.place.0), ("panel", 1));
    // A choice is named by a start of it.
    type_text(&mut harness, "age");
    press(&mut harness, egui::Key::Enter);
    let line = &harness.state().as_ref().unwrap().shell().command_line;
    assert_eq!(line.state().0.unwrap().place, (2, 2));
    // The second parameter is optional: nothing typed leaves it out.
    press(&mut harness, egui::Key::Enter);
    let line = &harness.state().as_ref().unwrap().shell().command_line;
    assert_eq!(line.state().0, None);
    harness.get_by_label(&command_ran("view.show_panel"));
    // No command is named so.
    type_text(&mut harness, "no.such.command");
    press(&mut harness, egui::Key::Enter);
    harness.get_by_label(&command_unknown("no.such.command"));
    press(&mut harness, egui::Key::Escape);
    // L-44 (the review's findings): Tab puts the caret after the completed name, so what
    // is typed next goes on at its end.
    type_text(&mut harness, "toggle_emb");
    press(&mut harness, egui::Key::Tab);
    harness.run();
    type_text(&mut harness, "!");
    assert_eq!(typed(&harness), "view.toggle_embedded_game!");
    press(&mut harness, egui::Key::Escape);
    // A name the list only finds by its summary, or in another case, has no row marked,
    // and Enter does not run one.
    type_text(&mut harness, "Undo");
    harness.get_by_label("edit.undo");
    assert!(
        harness
            .query_all_by_role(Role::Button)
            .all(|row| !row.accesskit_node().is_selected().unwrap_or(false)),
        "no row is marked"
    );
    press(&mut harness, egui::Key::Enter);
    harness.get_by_label(&command_unknown("Undo"));
    press(&mut harness, egui::Key::Escape);
    // Down and Tab complete to the second command; the mark then goes back to the first
    // of what the completed name lists, so Enter enters that very command.
    type_text(&mut harness, "view.toggle");
    press(&mut harness, egui::Key::ArrowDown);
    press(&mut harness, egui::Key::Tab);
    let second = typed(&harness);
    assert_eq!(Some(&second), toggles.get(1));
    press(&mut harness, egui::Key::Enter);
    let line = &harness.state().as_ref().unwrap().shell().command_line;
    let (prompt, _, noted) = line.state();
    match prompt {
        Some(prompt) => assert_eq!(prompt.command, second),
        None => {
            assert!(noted);
            harness.get_by_label(&command_ran(&second));
        }
    }
}

// No spec statement: L-44, the acceptance criterion: the status bar's and the command line's
// labels are read, not typed in: the pointer over them is the arrow, not the text cursor
#[test]
fn the_status_bars_labels_show_the_arrow() {
    let mut harness = accessible();
    for label in [Text::PreviewStopped.get(), Text::CommandLinePrompt.get()] {
        harness.get_by_label(label).hover();
        harness.run();
        let icon = harness.output().platform_output.cursor_icon;
        assert_eq!(icon, egui::CursorIcon::Default, "{label}");
    }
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

// UI-23, #971: an entity or a point the command line asks for is picked in the map view: a
// click there answers the prompt as typing the value would, and selects or draws nothing else
#[test]
fn the_command_line_takes_an_entity_and_a_point_picked_in_the_map_view() {
    let dir = keep_copy("pick");
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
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
    let count = |harness: &Harness<'static, Option<App>>| {
        let shell = harness.state().as_ref().unwrap().shell();
        let map = shell.session().context().workbench.map().unwrap();
        map.file().entities.len()
    };
    let asked = |harness: &Harness<'static, Option<App>>| {
        let line = &harness.state().as_ref().unwrap().shell().command_line;
        line.state().0.map(|prompt| prompt.field.name)
    };
    run_command(&mut harness, FOCUS_COMMAND_LINE);
    harness.run();
    type_text(&mut harness, "map.select");
    press(&mut harness, egui::Key::Enter);
    assert_eq!(asked(&harness).as_deref(), Some("entity"));
    // The field says the value can be clicked.
    harness.run();
    assert_eq!(selected(&harness), None);
    let ogre = drawn_at(&harness, 2);
    click_at(&mut harness, ogre);
    assert_eq!(selected(&harness), Some(EntityIndex::new(2)));
    assert_eq!(asked(&harness), None);
    harness.get_by_label(&command_ran("map.select"));
    // A point: the classname is typed, the origin is clicked, and the keys are left out.
    let before = count(&harness);
    run_command(&mut harness, FOCUS_COMMAND_LINE);
    harness.run();
    type_text(&mut harness, "map.place_entity");
    press(&mut harness, egui::Key::Enter);
    assert_eq!(asked(&harness).as_deref(), Some("classname"));
    // A click while a typed value is asked for is the view's own: it is no answer.
    type_text(&mut harness, "light");
    press(&mut harness, egui::Key::Enter);
    assert_eq!(asked(&harness).as_deref(), Some("origin"));
    let view = harness.get_by_label(Text::MapEditorView.get()).rect();
    click_at(&mut harness, view.center());
    assert_eq!(asked(&harness).as_deref(), Some("keys"));
    // The click answered the prompt and selected nothing else.
    assert_eq!(selected(&harness), Some(EntityIndex::new(2)));
    run_command(&mut harness, FOCUS_COMMAND_LINE);
    harness.run();
    press(&mut harness, egui::Key::Enter);
    assert_eq!(count(&harness), before + 1);
    let origin = map_value(&harness, before, "origin").unwrap();
    let on_grid = origin
        .split(' ')
        .all(|c| c.parse::<f64>().is_ok_and(|c| c.rem_euclid(16.0) == 0.0));
    assert!(on_grid, "{origin}");
    assert_eq!(
        map_value(&harness, before, "classname").as_deref(),
        Some("light")
    );
}

// UI-23, #971 (the review's findings): the command line keeps what was typed across Up and
// Down, brings back only the lines that named a command, lets Tab and Shift+Tab leave it, and
// keeps the window's undo off its field; a click that picks nothing leaves the view the
// keyboard, where Escape gives the command up; and several view commands run between two
// frames are each carried out
#[test]
fn the_command_line_keeps_a_draft_leaves_by_tab_and_gives_up_from_the_view() {
    let dir = keep_copy("draft");
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    harness.run();
    let typed = |harness: &Harness<'static, Option<App>>| {
        let line = &harness.state().as_ref().unwrap().shell().command_line;
        line.state().1.to_owned()
    };
    let asked = |harness: &Harness<'static, Option<App>>| {
        let line = &harness.state().as_ref().unwrap().shell().command_line;
        line.state().0.map(|prompt| prompt.field.name)
    };
    let focused = |harness: &Harness<'static, Option<App>>| {
        harness
            .get_by_role_and_label(Role::TextInput, Text::CommandLine.get())
            .is_focused()
    };
    let count = |harness: &Harness<'static, Option<App>>| {
        let shell = harness.state().as_ref().unwrap().shell();
        let map = shell.session().context().workbench.map().unwrap();
        map.file().entities.len()
    };
    run_command(&mut harness, FOCUS_COMMAND_LINE);
    harness.run();
    // With no line entered yet, Up and Down leave what is typed.
    type_text(&mut harness, "view.map_orb");
    press(&mut harness, egui::Key::ArrowUp);
    assert_eq!(typed(&harness), "view.map_orb");
    press(&mut harness, egui::Key::ArrowDown);
    assert_eq!(typed(&harness), "view.map_orb");
    press(&mut harness, egui::Key::Escape);
    // A command and its parameter's value are entered: only the command is brought back.
    type_text(&mut harness, "view.show_panel");
    press(&mut harness, egui::Key::Enter);
    type_text(&mut harness, "agent");
    press(&mut harness, egui::Key::Enter);
    press(&mut harness, egui::Key::Enter);
    assert_eq!(asked(&harness), None);
    type_text(&mut harness, "view.map_orb");
    press(&mut harness, egui::Key::ArrowUp);
    assert_eq!(typed(&harness), "view.show_panel");
    press(&mut harness, egui::Key::ArrowUp);
    assert_eq!(typed(&harness), "view.show_panel");
    // Down past the newest line gives the draft back.
    press(&mut harness, egui::Key::ArrowDown);
    assert_eq!(typed(&harness), "view.map_orb");
    // The window's undo is not taken from the field: the entity placed stays.
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute(
            "map.place_entity",
            json!({ "classname": "light", "origin": [0, 0, 64] }),
        )
        .unwrap();
    harness.run();
    let placed = count(&harness);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    harness.run();
    assert_eq!(count(&harness), placed);
    // Shift+Tab leaves the line though something is typed; Tab leaves it when nothing is.
    assert!(focused(&harness));
    harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Tab);
    harness.run();
    harness.run();
    assert!(!focused(&harness));
    run_command(&mut harness, FOCUS_COMMAND_LINE);
    harness.run();
    press(&mut harness, egui::Key::Escape);
    run_command(&mut harness, FOCUS_COMMAND_LINE);
    harness.run();
    assert!(focused(&harness));
    press(&mut harness, egui::Key::Tab);
    harness.run();
    assert!(!focused(&harness));
    // A click on nothing answers nothing and gives the view the keyboard; Escape there gives
    // the command up.
    run_command(&mut harness, FOCUS_COMMAND_LINE);
    harness.run();
    type_text(&mut harness, "map.select");
    press(&mut harness, egui::Key::Enter);
    assert_eq!(asked(&harness).as_deref(), Some("entity"));
    let view = harness.get_by_label(Text::MapEditorView.get()).rect();
    click_at(&mut harness, view.left_top() + egui::vec2(4.0, 4.0));
    assert_eq!(asked(&harness).as_deref(), Some("entity"));
    press(&mut harness, egui::Key::Escape);
    harness.run();
    assert_eq!(asked(&harness), None);
    // Two view commands before the next frame: the view is saved, then turned.
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("view.map_save_view_1", json!({})).unwrap();
    shell.execute("view.map_top", json!({})).unwrap();
    harness.run();
    harness.run();
    let shell = harness.state().as_ref().unwrap().shell();
    assert!(shell.layout().map_views.get(ViewSlot::One).is_some());
    assert_eq!(shell.map_editor().camera().unwrap().pitch.get(), 89.0);
    // The map editor's own command keys are bindings, so the palette shows them.
    assert!(shell.keymap().shortcut("map.save").is_some());
    // A focus key is taken from a running game only where the modifier is Cmd.
    let leaves = Shell::leaves_the_game(FOCUS_COMMAND_LINE);
    assert_eq!(leaves, Platform::HERE == Platform::Mac);
    assert!(!Shell::leaves_the_game("edit.undo"));
}

// No spec statement: L-27, the Welcome page is the editor's tab only while no project is open;
// a project with no file open says to open one
#[test]
fn the_welcome_page_goes_when_a_project_opens() {
    let mut harness = accessible();
    harness.run();
    assert!(harness.query_by_label(Text::WelcomeTitle.get()).is_some());
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/ember");
    let app = harness.state_mut().as_mut().unwrap();
    app.shell_mut().open_project(&project).unwrap();
    harness.run();
    assert!(harness.query_by_label(Text::WelcomeTitle.get()).is_none());
    assert!(harness.query_by_label(Text::NoFileOpen.get()).is_some());
}

// No spec statement: L-27, the icon the window is given decodes, to the 256 pixels a side the
// packages' drawing has, so eframe does not put egui's own on the Dock and the task bar
#[test]
fn the_apps_icon_decodes() {
    let icon = eframe::icon_data::from_png_bytes(crate::ICON).unwrap();
    assert_eq!((icon.width, icon.height), (256, 256));
    assert!(!icon.rgba.is_empty());
}

// No spec statement: L-27, the Welcome page says what Play would read the game from: once
// looked for, the game is looked for again when the folder chosen changes, however it was
// chosen, and a folder that was refused changes nothing
#[test]
fn the_welcome_page_follows_the_game_folder_chosen() {
    let dir = TempDir::new("welcome-game");
    let first = game_folder(&dir);
    let second = dir.0.join("other");
    fs::create_dir_all(second.join("id1")).unwrap();
    fs::write(second.join("id1/pak0.pak"), b"PACK").unwrap();
    fs::write(second.join("id1/pak1.pak"), b"PACK").unwrap();
    let empty = dir.0.join("empty");
    fs::create_dir_all(&empty).unwrap();
    let ctx = egui::Context::default();
    let mut app = App::checked_on_the_frame(&ctx, None).unwrap();
    let shown = |app: &mut App, folder: &Path| {
        frame_with(&ctx, app, Vec::new())
            .iter()
            .any(|text| *text == folder.display().to_string())
    };

    assert!(
        app.shell_mut()
            .choose_game_folder(&first)
            .unwrap()
            .state
            .plays()
    );
    app.shell_mut().look_for_game();
    assert!(shown(&mut app, &first));

    assert!(
        !app.shell_mut()
            .choose_game_folder(&empty)
            .unwrap()
            .state
            .plays()
    );
    assert!(shown(&mut app, &first), "a refused folder is not Play's");
    assert!(!shown(&mut app, &empty));

    assert!(
        app.shell_mut()
            .choose_game_folder(&second)
            .unwrap()
            .state
            .plays()
    );
    assert!(shown(&mut app, &second));
    assert!(!shown(&mut app, &first));
}

// No spec statement: L-28, the Project panel and the Welcome page each have one New Project
// entry and none names a template; a click on either shows the dialog, which Cancel hides
#[test]
fn new_project_is_asked_for_in_one_dialog() {
    let mut harness = accessible();
    harness.run();
    assert_eq!(
        harness
            .query_all_by_label(Text::NewProjectMenu.get())
            .count(),
        2,
        "the panel's and the page's"
    );
    for nth in [0, 1] {
        assert!(
            harness
                .query_by_label(Text::NewProjectWhich.get())
                .is_none()
        );
        harness
            .get_all_by_label(Text::NewProjectMenu.get())
            .nth(nth)
            .unwrap()
            .click();
        harness.run();
        harness.run();
        harness.get_by_label(Text::NewProjectWhich.get());
        harness.get_by_label(Text::GameOriginal.get());
        harness.get_by_label(Text::GameRerelease.get());
        harness.get_by_label(Text::PaletteCancel.get()).click();
        harness.run();
        harness.run();
    }
    assert!(
        harness
            .query_by_label(Text::NewProjectWhich.get())
            .is_none()
    );
}

// spec PRJ-3.14: New Project names the install each game plays from: the folder chosen for its
// title
#[test]
fn new_project_names_the_install_chosen() {
    let dir = TempDir::new("new-project-install");
    let folder = game_folder(&dir);
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    assert!(shell.choose_game_folder(&folder).unwrap().state.plays());
    harness.run();
    harness
        .get_all_by_label(Text::NewProjectMenu.get())
        .next()
        .unwrap()
        .click();
    harness.run();
    harness.run();
    let plays_from = format!("{} {}", Text::PlaysFrom.get(), folder.display());
    assert_eq!(harness.get_all_by_label(&plays_from).count(), 3);
}

// No spec statement: L-28, the File menu has one New Project item, which names no template,
// and choosing it shows the dialog
#[test]
fn the_file_menu_has_one_new_project_item() {
    let file = menu::MENUS
        .iter()
        .find(|spec| spec.title == Text::File)
        .unwrap();
    let new: Vec<&Item> = file
        .items
        .iter()
        .filter(|item| matches!(item, Item::Choice(choice) if choice.command() == qs_templates::NEW_PROJECT))
        .collect();
    assert_eq!(new, [&Item::Choice(MenuChoice::NewProject)]);
    assert_eq!(MenuChoice::NewProject.title(), Text::NewProjectMenu);

    let ctx = egui::Context::default();
    let mut app = App::checked_on_the_frame(&ctx, None).unwrap();
    let which = Text::NewProjectWhich.get();
    assert!(
        !frame_with(&ctx, &mut app, Vec::new())
            .iter()
            .any(|text| text == which)
    );
    app.carry_out(&ctx, menu::Chosen::Choice(MenuChoice::NewProject));
    // Twice: the dialog is laid out on its first frame and painted from its second.
    frame_with(&ctx, &mut app, Vec::new());
    let shown = frame_with(&ctx, &mut app, Vec::new());
    assert!(shown.iter().any(|text| text == which), "{shown:?}");
}

// No spec statement: L-48, the File menu's New Random Map and the map tab's button, shown
// with a project open and no map, make a level from the game's textures and show it in the
// map tab; when none is made the toolbar says why, the guide to the game's files opens when
// the game is what it lacked, and an open map with unsaved edits is not replaced
#[test]
fn a_random_map_is_made_from_the_menu_and_the_map_tab() {
    let file = menu::MENUS
        .iter()
        .find(|spec| spec.title == Text::File)
        .unwrap();
    assert!(file.items.contains(&Item::Choice(MenuChoice::RandomMap)));
    assert_eq!(MenuChoice::RandomMap.command(), qs_map_edit::MAP_GENERATE);
    assert_eq!(MenuChoice::RandomMap.title(), Text::NewRandomMapMenu);

    let dir = TempDir::new("random-map");
    let project = dir.path().join("mod");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join("progs.src"), "progs.dat\nworld.qc\n").unwrap();
    fs::write(project.join("world.qc"), "void() worldspawn = {};\n").unwrap();
    let mut harness = accessible();
    let button = Text::NewRandomMapMenu.get();
    // With no project open there is nowhere to make it: the toolbar says so, and the centre
    // stays where it was.
    let ctx = harness.ctx.clone();
    let app = harness.state_mut().as_mut().unwrap();
    app.carry_out(&ctx, menu::Chosen::Choice(MenuChoice::RandomMap));
    harness.run();
    let shell = harness.state().as_ref().unwrap().shell();
    assert_eq!(shell.centre_tab(), CentreTab::Editor);
    let said = shell.toolbar_error().unwrap().to_owned();
    let reason =
        "needs an open project: open a folder or create a new project (project.open, project.new)";
    assert!(said.ends_with(reason), "{said}");
    harness.get_by_label_contains(reason);

    let app = harness.state_mut().as_mut().unwrap();
    app.shell.open_project(&project).unwrap();
    // A machine with the game installed where the app looks has one: only without it is
    // this the case of no game.
    let context = app.shell.session().context();
    if context
        .preview
        .game_base_path(context.workbench.played_game())
        .is_none()
    {
        app.shell.new_random_map();
        harness.run();
        harness.run();
        let shell = harness.state().as_ref().unwrap().shell();
        let said = shell.toolbar_error().unwrap().to_owned();
        assert!(said.contains("no game was found"), "{said}");
        assert!(!project.join("maps").exists());
        // The guide to the game's files is open, as after a Play with no game.
        harness.get_by_label(Text::GameGuide.get());
        harness.get_by_label(Text::NotNow.get()).click();
        harness.run();
    }

    let game = game_folder(&dir);
    // The game keeps its levels in a PAK, and is the full game, whose search path is read
    // (FS-4.2): id's pop table in gfx/pop.lmp.
    let level = level_bsp(&["brick", "stone"]);
    let pop: Vec<u8> = qs_vfs::FS_POP_TABLE
        .iter()
        .flat_map(|value| value.to_be_bytes())
        .collect();
    let pak0 = qs_pak::write_pak(&[
        (qs_vfs::FS_POP_PATH, pop.as_slice()),
        ("maps/e1.bsp", level.as_slice()),
    ])
    .unwrap();
    fs::write(game.join("id1/pak0.pak"), pak0).unwrap();
    let pak1 = qs_pak::write_pak(&[("readme.txt", b"the rest".as_slice())]).unwrap();
    fs::write(game.join("id1/pak1.pak"), pak1).unwrap();
    let app = harness.state_mut().as_mut().unwrap();
    app.shell
        .set_settings_file(dir.path().join("config/settings.toml"));
    assert!(app.shell.choose_game_folder(&game).unwrap().state.plays());
    // The map tab, with a project open and no map, offers one.
    harness.run();
    assert!(harness.query_by_label(button).is_none());
    harness
        .get_all_by_label(Text::Map.get())
        .next()
        .unwrap()
        .click();
    harness.run();
    harness.run();
    harness.get_by_label(Text::NewRandomMapHow.get());
    harness.get_by_label(button).click();
    harness.run();
    harness.run();
    let shell = harness.state().as_ref().unwrap().shell();
    assert_eq!(shell.toolbar_error(), None);
    assert_eq!(shell.centre_tab(), CentreTab::Map);
    let made = shell
        .session()
        .context()
        .workbench
        .map()
        .unwrap()
        .path()
        .to_path_buf();
    assert!(made.starts_with(project.join("maps")), "{}", made.display());
    assert!(made.exists());
    assert!(harness.query_by_label(button).is_none(), "the map is shown");

    // With an edit of that map not saved, the menu's entry makes none: the map stays.
    let app = harness.state_mut().as_mut().unwrap();
    app.shell
        .execute(
            "map.set_key",
            json!({ "entity": 0, "key": "message", "value": "mine" }),
        )
        .unwrap();
    app.shell.new_random_map();
    let shell = harness.state().as_ref().unwrap().shell();
    assert_eq!(shell.toolbar_error(), Some(Text::RandomMapUnsaved.get()));
    assert_eq!(
        shell.session().context().workbench.map().unwrap().path(),
        made
    );
    // Saved, it gives way to another.
    let app = harness.state_mut().as_mut().unwrap();
    app.shell.execute("map.save", json!({})).unwrap();
    app.shell.new_random_map();
    let shell = harness.state().as_ref().unwrap().shell();
    assert_eq!(shell.toolbar_error(), None);
    assert_ne!(
        shell.session().context().workbench.map().unwrap().path(),
        made
    );
}

/// A project whose program the simulation runs: id's system globals and fields with an empty
/// body for each function the engine calls, a button that fires its targets as id's
/// `SUB_UseTargets` does, and a door; and a map where the button, entity 1, targets the door,
/// entity 2.
fn logic_project(name: &str) -> PathBuf {
    use qc_edict::system::{SYSTEM_FIELDS, SYSTEM_GLOBALS};
    use qc_types::Etype;
    use std::fmt::Write as _;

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

// No spec statement: UI-24: the Properties panel says what each control is: the class is picked
// from the project's classes, each said to be a point or a brush entity; the engine's skill
// flags are ticked rather than typed as numbers; the compile profile and the camera's fields
// are labelled; Fire says what it will do on hover
#[test]
fn the_properties_panel_says_what_each_control_is() {
    let mut harness = keep_with_selected("labels", 3);
    harness.get_by_label(Text::MapCompileLabel.get());
    // Fire says what it does, and that it changes nothing, before it is pressed.
    harness
        .get_by_role_and_label(Role::Button, Text::MapFire.get())
        .hover();
    harness.run();
    harness.get_by_label(Text::MapFireHint.get());
    for (letter, value) in [(Text::CompassX, "-320"), (Text::CompassY, "0")] {
        let shown = format!("{}{value}", letter.prefix());
        assert!(
            harness.query_all_by_value(&shown).next().is_some(),
            "{shown}"
        );
    }
    harness.get_by_label("Not in easy").click();
    harness.run();
    harness.run();
    assert_eq!(map_value(&harness, 3, "spawnflags").as_deref(), Some("256"));
    harness
        .get_by_role_and_label(Role::TextInput, "classname")
        .click();
    harness.run();
    harness.get_by_label("func_door, brush entity");
    harness.get_by_label("monster_ogre, point entity").click();
    harness.run();
    harness.run();
    assert_eq!(
        map_value(&harness, 3, "classname").as_deref(),
        Some("monster_ogre")
    );
}

/// The panels whose command needs a project (L-116), from the registry, in the status bar's
/// order.
fn panels_needing_a_project(shell: &Shell) -> Vec<DockPanel> {
    DockPanel::ALL
        .into_iter()
        .filter(|&panel| {
            panel_command(panel).is_some_and(|id| {
                shell
                    .session()
                    .registry()
                    .get(id)
                    .is_some_and(|info| info.preconditions().contains(&Precondition::Project))
            })
        })
        .collect()
}

/// Whether the pane of the dock `panel` is in shows a node named `text`.
fn dock_says(harness: &Harness<'static, Option<App>>, panel: DockPanel, text: &str) -> bool {
    let dock = match harness
        .state()
        .as_ref()
        .unwrap()
        .shell()
        .layout()
        .docks
        .place(panel)
    {
        Panel::Left => Text::LeftPanel,
        Panel::Right => Text::RightPanel,
        Panel::Bottom => Text::BottomPanel,
    };
    harness
        .get_by_role_and_label(Role::Pane, dock.get())
        .children_recursive()
        .any(|node| {
            node.accesskit_node().label().as_deref() == Some(text)
                || node.accesskit_node().value().as_deref() == Some(text)
        })
}

// No spec statement: L-116, UI-25: at first launch every status-bar button of a panel whose
// command needs a project, and the Search tab, is drawn but disabled, its tooltip saying a
// project is needed; no dock shows such a panel; shown anyway, by its command, the panel
// says so in its body with Open Folder and New Project
#[test]
fn panels_that_need_a_project_wait_for_one() {
    let mut harness = accessible();
    let shell = harness.state().as_ref().unwrap().shell();
    let needing = panels_needing_a_project(shell);
    assert_eq!(
        needing,
        [DockPanel::Symbols, DockPanel::Problems, DockPanel::Git]
    );
    let layout = *shell.layout();
    for dock in [Panel::Left, Panel::Right, Panel::Bottom] {
        let shown = layout.docks.shown(dock).unwrap();
        assert!(!needing.contains(&shown), "{dock:?} shows {shown:?}");
    }
    let unmet = Text::UnmetProject.get();
    let mut controls: Vec<(String, String)> = needing
        .iter()
        .map(|&panel| {
            let name = panel_button(panel_topic(panel).0.get());
            let tip = icon_hint(&name, unmet);
            (name, tip)
        })
        .collect();
    controls.push((Text::ProjectSearch.get().to_owned(), unmet.to_owned()));
    for (name, tip) in &controls {
        harness.hover_at(Pos2::new(720.0, 450.0));
        harness.run();
        harness.run();
        let control = harness.get_by_role_and_label(Role::Button, name);
        assert!(control.accesskit_node().is_disabled(), "{name}");
        control.hover();
        harness.run();
        assert!(
            harness.query_by_value(tip).is_some() || harness.query_by_label(tip).is_some(),
            "{name}: the tooltip says why"
        );
    }
    // Its command, by a key or the palette, is refused with the reason, not run.
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.run_chosen(qs_layout::PROJECT_SEARCH_VIEW);
    assert_eq!(shell.toolbar_error(), Some(unmet));
    harness.run();
    assert_ne!(
        harness.state().as_ref().unwrap().shell().centre_tab(),
        CentreTab::Search
    );
    for panel in needing {
        show_panel(&mut harness, panel);
        // Shown, its button stays enabled, to hide the dock again.
        let name = panel_button(panel_topic(panel).0.get());
        let control = harness.get_by_role_and_label(Role::Button, &name);
        assert!(!control.accesskit_node().is_disabled(), "{name} shown");
        for text in [
            panel_topic(panel).0,
            Text::UnmetProject,
            Text::OpenFolderButton,
            Text::NewProjectMenu,
        ] {
            assert!(
                dock_says(&harness, panel, text.get()),
                "{panel:?}: {text:?}"
            );
        }
    }
}

// No spec statement: L-116: with a project open, every panel button and the Search tab are
// enabled, and a panel that needed the project shows its own contents
#[test]
fn panels_that_need_a_project_open_with_one() {
    let dir = keep_copy("panels-need-project");
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    harness.run();
    let shell = harness.state().as_ref().unwrap().shell();
    let needing = panels_needing_a_project(shell);
    let mut names: Vec<String> = DockPanel::ALL
        .into_iter()
        .map(|panel| panel_button(panel_topic(panel).0.get()))
        .collect();
    names.push(Text::ProjectSearch.get().to_owned());
    for name in &names {
        let control = harness.get_by_role_and_label(Role::Button, name);
        assert!(!control.accesskit_node().is_disabled(), "{name}");
    }
    for panel in needing {
        show_panel(&mut harness, panel);
        assert!(
            dock_says(&harness, panel, panel_topic(panel).0.get()),
            "{panel:?}"
        );
        assert!(
            !dock_says(&harness, panel, Text::UnmetProject.get()),
            "{panel:?}"
        );
    }
}

// No spec statement: L-116: with no game running, Entities, Console and Debugger say the game
// must be playing; their buttons stay enabled, and the Debugger keeps its breakpoints
#[test]
fn game_panels_say_the_game_must_be_playing() {
    let mut harness = accessible();
    for panel in [DockPanel::Entities, DockPanel::Console, DockPanel::Debugger] {
        let name = panel_button(panel_topic(panel).0.get());
        let control = harness.get_by_role_and_label(Role::Button, &name);
        assert!(!control.accesskit_node().is_disabled(), "{name}");
        show_panel(&mut harness, panel);
        for text in [panel_topic(panel).0, Text::UnmetGame] {
            assert!(
                dock_says(&harness, panel, text.get()),
                "{panel:?}: {text:?}"
            );
        }
    }
    assert!(dock_says(
        &harness,
        DockPanel::Debugger,
        Text::Breakpoints.get()
    ));
}

/// Opens the play-options list named `list` and clicks its entry `entry`.
fn pick_from_list(harness: &mut Harness<'static, Option<App>>, list: Text, entry: &str) {
    harness
        .query_all_by_label(list.get())
        .find(|node| node.accesskit_node().role() == Role::ComboBox)
        .expect("the option is a list")
        .click();
    harness.run();
    harness
        .query_all_by_label(entry)
        .rfind(|node| node.accesskit_node().role() == Role::Button)
        .expect("the list offers the entry")
        .click();
    harness.run();
    harness.run();
    assert!(
        harness
            .query_by_label(Text::LocalPlayersNote.get())
            .is_some(),
        "the options stay open after {list:?}"
    );
}

// No spec statement: L-86, UI-24: each play option's list opens from inside the options and
// its pick reaches the game Play plays; the options stay open while they are chosen; with a
// list open a click outside or Escape closes only the list; the button, a click outside or
// Escape closes the options; opened from the keyboard, the first choice takes it (L-120)
#[test]
fn each_play_option_is_picked_from_its_list() {
    let dir = keep_copy("play-option-lists");
    let mut harness = accessible();
    harness
        .state_mut()
        .as_mut()
        .unwrap()
        .shell
        .open_project(&dir)
        .unwrap();
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, Text::PlayOptions.get())
        .click();
    harness.run();
    harness
        .get_by_label(game_mode(GameMode::Coop).get())
        .click();
    harness.run();
    pick_from_list(&mut harness, Text::LocalPlayers, "3");
    pick_from_list(&mut harness, Text::Bots, "2");
    pick_from_list(&mut harness, Text::BotSkill, Text::MapSkillHard.get());
    let game = harness
        .state()
        .as_ref()
        .unwrap()
        .shell()
        .session()
        .context()
        .workbench
        .game();
    assert_eq!(game.mode, GameMode::Coop);
    assert_eq!(game.players, 3);
    assert_eq!(game.bots, 2);
    assert_eq!(game.bot_skill, Some(BotSkillParam::Hard));
    let note = Text::LocalPlayersNote.get();
    let list_open = |harness: &Harness<'static, Option<App>>| {
        harness
            .query_all_by_label(Text::BotsNone.get())
            .any(|node| node.accesskit_node().role() == Role::Button)
    };
    let open_bots = |harness: &mut Harness<'static, Option<App>>| {
        harness
            .query_all_by_label(Text::Bots.get())
            .find(|node| node.accesskit_node().role() == Role::ComboBox)
            .expect("the bots are a list")
            .click();
        harness.run();
        assert!(list_open(harness), "the bots list opens");
    };
    // With a list open, a click outside or Escape closes only the list, as a drop-down does.
    open_bots(&mut harness);
    harness
        .get_by_role_and_label(Role::Button, Text::Editor.get())
        .click();
    harness.run();
    assert!(!list_open(&harness), "a click outside closes the list");
    assert!(
        harness.query_by_label(note).is_some(),
        "and keeps the options"
    );
    open_bots(&mut harness);
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(!list_open(&harness), "Escape closes the list");
    assert!(
        harness.query_by_label(note).is_some(),
        "and keeps the options"
    );
    // Their button closes them, as it opened them.
    harness
        .get_by_role_and_label(Role::Button, Text::PlayOptions.get())
        .click();
    harness.run();
    assert!(
        harness.query_by_label(note).is_none(),
        "the button closes them"
    );
    harness
        .get_by_role_and_label(Role::Button, Text::PlayOptions.get())
        .click();
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, Text::Editor.get())
        .click();
    harness.run();
    assert!(
        harness.query_by_label(note).is_none(),
        "a click outside closes them"
    );
    harness
        .get_by_role_and_label(Role::Button, Text::PlayOptions.get())
        .click();
    harness.run();
    assert!(
        harness.query_by_label(note).is_some(),
        "the button opens them again"
    );
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.query_by_label(note).is_none(), "Escape closes them");
    // Opened from the keyboard, the first choice takes it.
    harness
        .get_by_role_and_label(Role::Button, Text::PlayOptions.get())
        .focus();
    harness.run();
    harness.key_press(egui::Key::Space);
    harness.run();
    assert!(harness.query_by_label(note).is_some(), "Space opens them");
    let first = harness.get_by_label(game_mode(GameMode::Single).get());
    assert!(first.is_focused(), "the first choice has the keyboard");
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

/// The parameter the command line asks for in `harness`.
fn asked_field(harness: &Harness<'static, Option<App>>) -> params::Field {
    let line = &harness.state().as_ref().unwrap().shell().command_line;
    line.state().0.unwrap().field
}

/// The values the command line lists above it, in order.
fn listed_values(harness: &Harness<'static, Option<App>>, among: &[String]) -> Vec<String> {
    let list = harness.get_by_role_and_label(Role::ListBox, Text::CommandLineValues.get());
    among
        .iter()
        .filter(|value| list.query_by_label(value).is_some())
        .cloned()
        .collect()
}

// No spec statement: L-119, UI-24: while a parameter is asked for, the line says the kind of
// value it takes, its description and, for an optional one, the default an empty line takes
#[test]
fn the_command_line_says_what_each_parameter_takes() {
    let (mut harness, _dir) = keep_on_the_line("takes");
    let cases: [(&str, &[&str], Text, Option<&str>); 6] = [
        ("file.open", &[], Text::KindString, None),
        ("file.open", &["world.qc"], Text::KindInteger, None),
        ("view.resize_panel", &["bottom"], Text::KindNumber, None),
        (
            "project.search",
            &["needle"],
            Text::KindBoolean,
            Some("false"),
        ),
        ("view.show_panel", &["age"], Text::KindChoice, Some("hide")),
        ("vm.run", &["main"], Text::KindJson, Some("{}")),
    ];
    for (id, answers, kind, default) in cases {
        type_text(&mut harness, id);
        press(&mut harness, egui::Key::Enter);
        for answer in answers {
            type_text(&mut harness, answer);
            press(&mut harness, egui::Key::Enter);
        }
        let field = asked_field(&harness);
        let help = {
            let line = &harness.state().as_ref().unwrap().shell().command_line;
            line.help().unwrap()
        };
        harness.get_by_label(&help);
        assert!(
            help.starts_with(&format!("Takes {}.", kind.get())),
            "{id}: {help}"
        );
        let description = field.description.unwrap();
        assert!(help.contains(description.trim()), "{id}: {help}");
        match default {
            Some(default) => {
                assert!(!field.required, "{id}");
                assert!(
                    help.ends_with(&format!("Empty for {default}.")),
                    "{id}: {help}"
                );
            }
            None => assert!(!help.contains("Empty for"), "{id}: {help}"),
        }
        press(&mut harness, egui::Key::Escape);
    }
}

// No spec statement: L-119, UI-24: a parameter of a fixed set lists every value above the
// line before Tab, narrowed as it is typed; Down marks the first, again the next, Tab
// completes to the marked one and Enter takes it
#[test]
fn the_command_line_lists_a_fixed_sets_values() {
    let (mut harness, _dir) = keep_on_the_line("choices");
    type_text(&mut harness, "view.toggle_panel");
    press(&mut harness, egui::Key::Enter);
    let choices: Vec<String> = asked_field(&harness)
        .kind
        .choices()
        .into_iter()
        .map(|offer| offer.value)
        .collect();
    assert!(choices.len() > 2, "{choices:?}");
    assert_eq!(listed_values(&harness, &choices), choices);
    type_text(&mut harness, "bo");
    assert_eq!(listed_values(&harness, &choices), ["bottom"]);
    for _ in 0..2 {
        press(&mut harness, egui::Key::Backspace);
    }
    assert_eq!(listed_values(&harness, &choices), choices);
    // Up from the first value marked leaves the list and brings back no old line.
    press(&mut harness, egui::Key::ArrowDown);
    press(&mut harness, egui::Key::ArrowUp);
    let line = &harness.state().as_ref().unwrap().shell().command_line;
    assert_eq!(line.state().1, "");
    assert_eq!(asked_field(&harness).name, "panel");
    press(&mut harness, egui::Key::ArrowDown);
    press(&mut harness, egui::Key::ArrowDown);
    press(&mut harness, egui::Key::Tab);
    let line = &harness.state().as_ref().unwrap().shell().command_line;
    assert_eq!(Some(line.state().1), choices.get(1).map(String::as_str));
    let before = *harness.state().as_ref().unwrap().shell().layout();
    press(&mut harness, egui::Key::Enter);
    harness.get_by_label(&command_ran("view.toggle_panel"));
    assert_ne!(
        *harness.state().as_ref().unwrap().shell().layout(),
        before,
        "the second panel was toggled"
    );
}

// No spec statement: L-119, UI-24: file.open's path is offered the project's files, and with
// a map open an entity parameter the map's entities, each with its classname; a click takes
// the value
#[test]
fn the_command_line_offers_the_workspaces_values() {
    let (mut harness, dir) = keep_on_the_line("sources");
    type_text(&mut harness, "file.open");
    press(&mut harness, egui::Key::Enter);
    assert_eq!(asked_field(&harness).name, "path");
    let files = ["defs.qc".to_owned(), "world.qc".to_owned()];
    assert_eq!(listed_values(&harness, &files), files);
    harness
        .get_by_role_and_label(Role::ListBox, Text::CommandLineValues.get())
        .get_by_label("world.qc")
        .click();
    harness.run();
    harness.run();
    // L-162: the place is an offset, or a line and a column, each asked for and each left out.
    for field in ["column", "line", "offset"] {
        assert_eq!(asked_field(&harness).name, field);
        press(&mut harness, egui::Key::Enter);
    }
    harness.get_by_label(&command_ran("file.open"));
    let open = harness
        .state()
        .as_ref()
        .unwrap()
        .shell()
        .session()
        .context();
    assert!(
        open.workbench
            .open()
            .is_some_and(|file| file.path().ends_with("world.qc")),
        "the offered file opened"
    );
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    harness.run();
    run_command(&mut harness, FOCUS_COMMAND_LINE);
    harness.run();
    type_text(&mut harness, "map.select");
    press(&mut harness, egui::Key::Enter);
    assert_eq!(asked_field(&harness).name, "entity");
    let list = harness.get_by_role_and_label(Role::ListBox, Text::CommandLineValues.get());
    list.get_by_label("0");
    list.get_by_label("worldspawn");
    list.get_by_label("1");
}

// No spec statement: L-119: a path that is not offered, typed while offers are listed and the
// mark not moved, is the one the command is given
#[test]
fn the_command_line_takes_a_typed_value_it_does_not_offer() {
    let (mut harness, _dir) = keep_on_the_line("typed");
    type_text(&mut harness, "file.open");
    press(&mut harness, egui::Key::Enter);
    type_text(&mut harness, "world");
    assert_eq!(
        listed_values(&harness, &["world.qc".to_owned()]),
        ["world.qc"]
    );
    // The path, then no column, line or offset.
    for _ in 0..4 {
        press(&mut harness, egui::Key::Enter);
    }
    harness.get_by_label_contains("world: cannot be read");
    // The path typed as the list shows it is the file it names.
    type_text(&mut harness, "file.open");
    press(&mut harness, egui::Key::Enter);
    type_text(&mut harness, "world.qc");
    for _ in 0..4 {
        press(&mut harness, egui::Key::Enter);
    }
    harness.get_by_label(&command_ran("file.open"));
}

// No spec statement: L-119, UI-24: the palette's parameter form offers the values the command
// line offers: every value of a fixed set, and file.open's path the project's files
#[test]
fn the_palette_offers_the_lines_values() {
    let (mut harness, dir) = keep_on_the_line("palette");
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    let info = shell
        .session()
        .registry()
        .get("view.toggle_panel")
        .unwrap()
        .clone();
    shell.palette.ask(&info);
    harness.run();
    harness.run();
    let field = params::fields(info.params()).remove(0);
    for choice in field.kind.choices() {
        harness.get_by_label(&choice.value);
    }
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    let info = shell.session().registry().get("file.open").unwrap().clone();
    shell.palette.ask(&info);
    harness.run();
    harness.run();
    let list = harness.get_by_role_and_label(Role::ListBox, Text::CommandLineValues.get());
    list.get_by_label("defs.qc");
    list.get_by_label("world.qc");
    list.get_by_label("world.qc").click();
    harness.run();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    let prompt = shell.palette.prompt_mut().unwrap();
    let path = prompt
        .fields
        .iter()
        .position(|field| field.name == "path")
        .unwrap();
    assert!(matches!(
        prompt.inputs.get(path),
        Some(Input::Text(text)) if text.ends_with("world.qc")
    ));
    // The path typed as the list shows it runs on the file it names.
    if let Some(Input::Text(text)) = prompt.inputs.get_mut(path) {
        "world.qc".clone_into(text);
    }
    harness.key_press(egui::Key::Enter);
    harness.run();
    let shell = harness.state().as_ref().unwrap().shell();
    assert!(!shell.palette.is_open(), "{:?}", shell.palette.error());
    assert!(
        shell
            .session()
            .context()
            .workbench
            .open()
            .is_some_and(|file| file.path().ends_with("world.qc"))
    );
    // Only the field that has the keyboard lists its values: map.brush_create's entity and
    // texture fields both have them.
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    let info = shell
        .session()
        .registry()
        .get("map.brush_create")
        .unwrap()
        .clone();
    shell.palette.ask(&info);
    harness.run();
    harness.run();
    let lists = |harness: &Harness<'static, Option<App>>| {
        harness
            .query_all_by_role_and_label(Role::ListBox, Text::CommandLineValues.get())
            .count()
    };
    assert_eq!(
        lists(&harness),
        0,
        "max, which has the keyboard, has no values"
    );
    for field in ["entity", "texture"] {
        harness
            .get_by_role_and_label(Role::TextInput, field)
            .click();
        harness.run();
        harness.run();
        assert_eq!(lists(&harness), 1, "only {field}'s");
    }
    harness
        .get_by_role_and_label(Role::ListBox, Text::CommandLineValues.get())
        .query_all_by_label("floor")
        .next()
        .unwrap();
}

// spec PRJ-2.23: a project the user opens whose quakec.toml does not say its game asks, the
// guess chosen, and Save writes the answer into a new quakec.toml; the question is not asked
// again, nor for a project the agent or MCP opens
#[test]
fn opening_a_bare_project_asks_its_game_and_saves_it() {
    let opened_by_command = keep_copy("game-asked-command");
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": opened_by_command }))
        .unwrap();
    harness.run();
    assert!(
        harness
            .query_by_label(Text::GameQuestionHeading.get())
            .is_none()
    );

    let dir = keep_copy("game-asked");
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.open_paths([dir.clone()]);
    harness.run();
    harness.get_by_label(Text::GameQuestionHeading.get());
    harness.get_by_label(Text::Save.get()).click();
    harness.run();
    let manifest = fs::read_to_string(dir.join("quakec.toml")).unwrap();
    assert!(manifest.contains("game = \"quake\""), "{manifest}");
    assert!(
        harness
            .query_by_label(Text::GameQuestionHeading.get())
            .is_none()
    );
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    let info = shell.execute("project.info", json!({})).unwrap();
    assert_eq!(
        info.pointer("/modules/0/game_from"),
        Some(&json!("written")),
        "{info}"
    );
    shell.open_paths([dir.join("world.qc")]);
    harness.run();
    assert!(
        harness
            .query_by_label(Text::GameQuestionHeading.get())
            .is_none()
    );
    let _gone = fs::remove_dir_all(dir);
    let _gone = fs::remove_dir_all(opened_by_command);
}

// No spec statement: L-182, an answer that cannot be written is said on the toolbar, not as
// a project that did not open, and the project stays open
#[test]
fn an_answer_not_written_is_said_on_the_toolbar() {
    let dir = keep_copy("game-not-written");
    let manifest = dir.join("quakec.toml");
    fs::write(
        &manifest,
        "[[module]]\nname = \"ssqc\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n",
    )
    .unwrap();
    let mut read_only = fs::metadata(&manifest).unwrap().permissions();
    read_only.set_readonly(true);
    fs::set_permissions(&manifest, read_only).unwrap();
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.open_paths([dir.clone()]);
    harness.run();
    harness.get_by_label(Text::Save.get()).click();
    harness.run();
    assert_eq!(
        harness
            .query_all_by_label_contains("cannot be written")
            .count(),
        1,
        "the toolbar says why"
    );
    let shell = harness.state().as_ref().unwrap().shell();
    assert_eq!(
        shell.session().context().workbench.root(),
        Some(dir.as_path())
    );
    let mut writable = fs::metadata(&manifest).unwrap().permissions();
    #[expect(
        clippy::permissions_set_readonly_false,
        reason = "test code: the file is made writable again only to delete it"
    )]
    writable.set_readonly(false);
    fs::set_permissions(&manifest, writable).unwrap();
    let _gone = fs::remove_dir_all(dir);
}

// No spec statement: L-182, the toolbar's module picker names each module with the game it
// plays and says when that game is a guess; picking one chooses it for Play
#[test]
fn the_module_picker_names_each_modules_game() {
    let dir = keep_copy("module-games");
    fs::write(
        dir.join("quakec.toml"),
        "[[module]]\nname = \"lan\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\n\
         [[module]]\nname = \"net\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\
         game = \"quakeworld\"\n",
    )
    .unwrap();
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    harness.run();
    harness.get_by_label(Text::PlayModule.get()).click();
    harness.run();
    harness.get_by_label("lan - Quake (guessed)");
    harness.get_by_label("net - QuakeWorld").click();
    harness.run();
    let shell = &harness.state().as_ref().unwrap().shell;
    assert_eq!(shell.session().context().workbench.module(), Some("net"));
    harness.get_by_label(Text::PlayModule.get()).click();
    harness.run();
    let selected = |label: &str| {
        harness
            .get_all_by_label(label)
            .filter(|node| node.accesskit_node().role() != Role::ComboBox)
            .map(|node| node.accesskit_node().toggled())
            .collect::<Vec<_>>()
    };
    assert_eq!(selected("net - QuakeWorld"), [Some(Toggled::True)]);
    assert_eq!(selected("lan - Quake (guessed)"), [Some(Toggled::False)]);
    let _gone = fs::remove_dir_all(dir);
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! The window as a whole: its frame, its panels' sizes, and the layout kept between runs.

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use eframe::egui;
use eframe::egui::RawInput;
use eframe::egui::accesskit::Role;
use egui_kittest::kittest::Queryable as _;
use qs_commands::remote::{Client, Host};
use qs_layout::{Layout, Panel};
use serde_json::json;

use super::{TempDir, accessible, frame, frame_with, keep_copy, labelled};
use crate::display::Display;
use crate::icons::Icon;
use crate::launch::{Launch, forward_paths};
use crate::shell::{CentreTab, PointerHeld, commanded_size, dragged_size};
use crate::strings::Text;
use crate::theme::{Contrast, Mode, Motion, ThemeError, Token};
use crate::{App, AppError};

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
    assert_eq!(
        dragged_size(Some(240.0), Some(260.0), PointerHeld::Down),
        Some(260.0)
    );
    assert_eq!(
        dragged_size(Some(240.0), Some(220.0), PointerHeld::Down),
        Some(220.0)
    );
    assert_eq!(
        dragged_size(Some(240.0), Some(240.5), PointerHeld::Down),
        Some(240.5)
    );
    assert_eq!(
        dragged_size(Some(240.0), Some(240.4), PointerHeld::Down),
        None
    );
    assert_eq!(
        dragged_size(Some(240.0), Some(260.0), PointerHeld::Up),
        None
    );
    assert_eq!(dragged_size(None, Some(260.0), PointerHeld::Down), None);
    assert_eq!(dragged_size(Some(240.0), None, PointerHeld::Down), None);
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

// UI-2: a layout size that differs from the drawn one by half a point or more is drawn, unless
// a pointer button is held, as one is while the user drags the panel's edge.
#[test]
fn a_size_set_by_command_is_told_from_a_drag() {
    assert!(commanded_size(Some(240.0), 300.0, PointerHeld::Up));
    assert!(
        commanded_size(Some(300.0), 240.0, PointerHeld::Up),
        "smaller too"
    );
    assert!(commanded_size(Some(240.0), 240.5, PointerHeld::Up));
    assert!(
        !commanded_size(Some(240.0), 240.4, PointerHeld::Up),
        "under half a point"
    );
    assert!(!commanded_size(Some(240.0), 240.0, PointerHeld::Up));
    assert!(
        !commanded_size(Some(240.0), 300.0, PointerHeld::Down),
        "a drag is under way"
    );
    assert!(
        !commanded_size(None, 300.0, PointerHeld::Up),
        "never drawn: default_size applies"
    );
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

// No spec statement: L-27, the icon the window is given decodes, to the 256 pixels a side the
// packages' drawing has, so eframe does not put egui's own on the Dock and the task bar
#[test]
fn the_apps_icon_decodes() {
    let icon = eframe::icon_data::from_png_bytes(crate::ICON).unwrap();
    assert_eq!((icon.width, icon.height), (256, 256));
    assert!(!icon.rgba.is_empty());
}

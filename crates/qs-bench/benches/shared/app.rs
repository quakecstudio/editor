// SPDX-License-Identifier: GPL-3.0-or-later

//! The app run headless on the benchmark project, for the time and the memory benchmarks.

use std::fs;
use std::hint::black_box;
use std::path::{Path, PathBuf};

use eframe::egui;
use quakec_studio::{App, bench};
use serde_json::json;

/// The window's size in the headless frames, the editor_bench example's.
pub(crate) const WINDOW: [f32; 2] = [1440.0, 900.0];

/// One frame of `app` with `events`, headless: the UI laid out and painted, with no renderer
/// to take its output, as the desktop app's tests run it.
pub(crate) fn frame(ctx: &egui::Context, app: &mut App, events: Vec<egui::Event>) {
    frame_at(ctx, app, events, None);
}

/// [`frame`] at the input time `time` in seconds, which the editor reads its pauses by.
pub(crate) fn frame_at(
    ctx: &egui::Context,
    app: &mut App,
    events: Vec<egui::Event>,
    time: Option<f64>,
) {
    let input = egui::RawInput {
        time,
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::from(WINDOW),
        )),
        events,
        ..egui::RawInput::default()
    };
    let mut output = ctx.run_ui(input, |ui| app.frame(ui));
    output.textures_delta.clear();
    black_box(output);
}

/// The app with the benchmark project open, the middle file in the editor with the caret at
/// its middle line, and the editor holding the keyboard: what the modder sees after opening.
pub(crate) fn opened(ctx: &egui::Context, dir: &Path, file: &Path) -> App {
    let mut app = App::new(ctx, None).expect("the app starts");
    let shell = app.shell_mut();
    shell.open_project(dir).expect("the project opens");
    let offset = bench::caret_offset(&fs::read_to_string(file).expect("the file reads"));
    shell
        .execute("file.open", json!({ "path": file, "offset": offset }))
        .expect("the file opens");
    frame(ctx, &mut app, Vec::new());
    app.shell().focus_editor(ctx);
    frame(ctx, &mut app, Vec::new());
    app
}

/// The benchmark project, written once into the target directory.
pub(crate) fn project() -> (PathBuf, PathBuf) {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("editor-bench-project");
    let file = bench::write_project(&dir).expect("the benchmark project writes");
    (dir, file)
}

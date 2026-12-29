// SPDX-License-Identifier: GPL-3.0-or-later

//! How the window looks: themes, fonts, contrast, zoom and the words it shows.

use std::collections::BTreeSet;

use eframe::egui;
use eframe::egui::accesskit::Role;
use eframe::egui::{FontId, RawInput};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

use super::{accessible, keep_copy, run_command_with};
use crate::App;
use crate::display::Display;
use crate::icons::Icon;
use crate::map::editor::MIN_VIEW_HEIGHT;
use crate::shell::ZoomStep;
use crate::strings::{Text, match_count};
use crate::theme::{Contrast, Mode, Motion, Theme, Token, semibold};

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
        ("shell.rs", include_str!("../shell.rs")),
        ("shell/agent.rs", include_str!("../shell/agent.rs")),
        ("shell/area.rs", include_str!("../shell/area.rs")),
        ("shell/centre.rs", include_str!("../shell/centre.rs")),
        ("shell/docks.rs", include_str!("../shell/docks.rs")),
        (
            "shell/editor_requests.rs",
            include_str!("../shell/editor_requests.rs"),
        ),
        (
            "shell/editor_tab.rs",
            include_str!("../shell/editor_tab.rs"),
        ),
        ("shell/error.rs", include_str!("../shell/error.rs")),
        ("shell/game.rs", include_str!("../shell/game.rs")),
        ("shell/headings.rs", include_str!("../shell/headings.rs")),
        ("shell/keys.rs", include_str!("../shell/keys.rs")),
        ("shell/map_tab.rs", include_str!("../shell/map_tab.rs")),
        (
            "shell/navigation.rs",
            include_str!("../shell/navigation.rs"),
        ),
        ("shell/play.rs", include_str!("../shell/play.rs")),
        ("shell/project.rs", include_str!("../shell/project.rs")),
        ("shell/requests.rs", include_str!("../shell/requests.rs")),
        (
            "shell/status_bar.rs",
            include_str!("../shell/status_bar.rs"),
        ),
        ("shell/toolbar.rs", include_str!("../shell/toolbar.rs")),
        ("shell/workspace.rs", include_str!("../shell/workspace.rs")),
        ("entities.rs", include_str!("../entities.rs")),
        ("debugger.rs", include_str!("../debugger.rs")),
        ("finder.rs", include_str!("../finder.rs")),
        ("game_guide.rs", include_str!("../game_guide.rs")),
        ("palette.rs", include_str!("../palette.rs")),
        ("command_line.rs", include_str!("../command_line.rs")),
        ("terminal.rs", include_str!("../terminal.rs")),
        ("picker.rs", include_str!("../picker.rs")),
        ("git_panel.rs", include_str!("../git_panel.rs")),
        ("features.rs", include_str!("../features.rs")),
        ("agent/feature.rs", include_str!("../agent/feature.rs")),
        ("project/feature.rs", include_str!("../project/feature.rs")),
        ("multibuffer.rs", include_str!("../multibuffer.rs")),
        ("project.rs", include_str!("../project.rs")),
        ("editor.rs", include_str!("../editor.rs")),
        ("editors.rs", include_str!("../editors.rs")),
        ("code_style.rs", include_str!("../code_style.rs")),
        ("menu.rs", include_str!("../menu.rs")),
        ("map/editor.rs", include_str!("../map/editor.rs")),
        (
            "map/editor/actions.rs",
            include_str!("../map/editor/actions.rs"),
        ),
        (
            "map/editor/browsers.rs",
            include_str!("../map/editor/browsers.rs"),
        ),
        (
            "map/editor/camera.rs",
            include_str!("../map/editor/camera.rs"),
        ),
        (
            "map/editor/classes.rs",
            include_str!("../map/editor/classes.rs"),
        ),
        (
            "map/editor/drawing.rs",
            include_str!("../map/editor/drawing.rs"),
        ),
        (
            "map/editor/drawn.rs",
            include_str!("../map/editor/drawn.rs"),
        ),
        (
            "map/editor/key_editor.rs",
            include_str!("../map/editor/key_editor.rs"),
        ),
        (
            "map/editor/linking.rs",
            include_str!("../map/editor/linking.rs"),
        ),
        ("map/editor/menu.rs", include_str!("../map/editor/menu.rs")),
        ("map/editor/pane.rs", include_str!("../map/editor/pane.rs")),
        (
            "map/editor/properties.rs",
            include_str!("../map/editor/properties.rs"),
        ),
        (
            "map/editor/shortcuts.rs",
            include_str!("../map/editor/shortcuts.rs"),
        ),
        (
            "map/editor/shown.rs",
            include_str!("../map/editor/shown.rs"),
        ),
        (
            "map/editor/toolbar.rs",
            include_str!("../map/editor/toolbar.rs"),
        ),
        ("map/feature.rs", include_str!("../map/feature.rs")),
        (
            "map/feature/assets.rs",
            include_str!("../map/feature/assets.rs"),
        ),
        (
            "map/feature/brushes.rs",
            include_str!("../map/feature/brushes.rs"),
        ),
        (
            "map/feature/checks.rs",
            include_str!("../map/feature/checks.rs"),
        ),
        (
            "map/feature/compiling.rs",
            include_str!("../map/feature/compiling.rs"),
        ),
        (
            "map/feature/disk.rs",
            include_str!("../map/feature/disk.rs"),
        ),
        (
            "map/feature/edits.rs",
            include_str!("../map/feature/edits.rs"),
        ),
        (
            "map/feature/panels.rs",
            include_str!("../map/feature/panels.rs"),
        ),
        ("map/browser.rs", include_str!("../map/browser.rs")),
        ("map/fields.rs", include_str!("../map/fields.rs")),
        ("map/groups.rs", include_str!("../map/groups.rs")),
        ("map/outline.rs", include_str!("../map/outline.rs")),
        ("lib.rs", include_str!("../lib.rs")),
        ("main.rs", include_str!("../main.rs")),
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

// UI-4: the find bar counts its matches in words.
#[test]
fn the_match_count_reads_as_words() {
    assert_eq!(match_count(0), "0 matches");
    assert_eq!(match_count(1), "1 match");
    assert_eq!(match_count(12), "12 matches");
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

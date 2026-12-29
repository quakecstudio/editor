// SPDX-License-Identifier: GPL-3.0-or-later

//! The status bar and the panels it shows, hides and moves.

use std::fs;
use std::path::Path;

use eframe::egui;
use eframe::egui::Pos2;
use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use qs_commands::Precondition;
use qs_layout::{DockPanel, Layout, Panel};
use serde_json::json;

use super::{accessible, ember_open, keep_copy, run_command_with, show_panel};
use crate::App;
use crate::features::{panel_command, panel_topic};
use crate::shell::{CentreTab, Shell};
use crate::strings::{Text, icon_hint, panel_button, review_waiting};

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

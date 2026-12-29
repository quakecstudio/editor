// SPDX-License-Identifier: GPL-3.0-or-later

//! The command palette.

use eframe::egui;
use eframe::egui::FontId;
use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{By, NodeT as _, Queryable as _};
use qs_commands::palette::search;
use qs_commands::params::Input;
use qs_commands::{Precondition, params};
use serde_json::json;

use super::{accessible, frame_with, keep_on_the_line, key, open_palette};
use crate::menu::Item;
use crate::palette::highlighted;
use crate::play_installed::PlayInstalled;
use crate::strings::{Text, command_count};
use crate::{App, keymap, menu};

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

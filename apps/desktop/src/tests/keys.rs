// SPDX-License-Identifier: GPL-3.0-or-later

//! Shortcuts, the menu and the user's keymap file.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use eframe::egui;
use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use qs_layout::{Focus, Panel};
use serde_json::json;

use super::{TempDir, accessible, frame, frame_with, key, open_palette, run_command};
use crate::menu::{Item, MenuChoice};
use crate::shell::EDITOR_AREA;
use crate::strings::{Text, menu_title, version_line};
use crate::{App, keymap, menu};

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

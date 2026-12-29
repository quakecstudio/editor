// SPDX-License-Identifier: GPL-3.0-or-later

//! The code editor, and the tasks and git beside it.

use std::fs;
use std::path::Path;

use eframe::egui;
use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use qs_layout::DockPanel;
use serde_json::json;

use super::{
    TempDir, accessible, ember_open, frame_with, git_cli, git_init, has_help, run_command,
    show_panel,
};
use crate::editor::Request;
use crate::help::Topic;
use crate::menu::{Item, MenuChoice};
use crate::shell::EDITOR_AREA;
use crate::strings::{Text, exit_status, panel_button};
use crate::{App, menu};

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

/// The primary caret's line, from 0, in the editor.
fn caret_line(harness: &Harness<'static, Option<App>>) -> usize {
    let shell = &harness.state().as_ref().unwrap().shell;
    shell.caret().unwrap().1.line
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

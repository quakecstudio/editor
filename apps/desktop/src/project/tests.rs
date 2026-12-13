// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code: a failed unwrap or index is a failed test; lines and columns start at 1"
)]

use std::path::{Path, PathBuf};

use eframe::egui::accesskit::Role;
use eframe::egui::{self, Key};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use qs_editor_view::Position;
use qs_layout::DockPanel;
use qs_workbench::Location;

use super::{counts, problem_text};
use crate::App;
use crate::icons::Icon;
use crate::shell::EDITOR_AREA;
use crate::strings::{Text, panel_button, problem_file, severity_toggle};
use crate::tests::APP_STEPS;
use qs_workbench::Severity;

/// The test project: two problems in `src/weapons.qc`, an error each, and a warning in
/// `src/world.qc`.
fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/ember")
}

/// Shows `panel` in its dock (P7-15), then a frame.
fn show(harness: &mut Harness<'static, Option<App>>, panel: DockPanel) {
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute(
            qs_layout::SHOW_PANEL,
            serde_json::json!({ "panel": panel, "when_shown": "keep" }),
        )
        .unwrap();
    harness.run();
}

/// A headless window with the test project open and its problems listed.
fn harness() -> Harness<'static, Option<App>> {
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
    let mut app = App::checked_on_the_frame(&harness.ctx, None).unwrap();
    app.shell_mut().open_project(&fixture()).unwrap();
    *harness.state_mut() = Some(app);
    harness.run();
    show(&mut harness, DockPanel::Problems);
    harness
}

fn app<'h>(harness: &'h Harness<'static, Option<App>>) -> &'h App {
    harness.state().as_ref().unwrap()
}

/// The caret `location` is at, in the editor's lines and byte columns, for ASCII text.
fn position(location: Location) -> Position {
    Position::new(
        usize::try_from(location.line() - 1).unwrap(),
        usize::try_from(location.column() - 1).unwrap(),
    )
}

// P2-19: every problem is listed, and choosing one opens its file with the caret at the start
// of its span.
#[test]
fn choosing_a_problem_opens_its_file_at_its_place() {
    let mut harness = harness();
    let problems = app(&harness).shell().workbench().problems().to_vec();
    assert_eq!(problems.len(), 3, "{problems:?}");
    let root = fixture();
    for problem in &problems {
        let label = problem_text(problem, Some(&root));
        harness.get_by_label(&label).click();
        harness.run();
        let shell = app(&harness).shell();
        let open = shell.workbench().open().unwrap();
        assert_eq!(open.path(), problem.path);
        assert_eq!(open.offset(), problem.diagnostic.span.start);
        let (path, caret) = shell.caret().unwrap();
        assert_eq!(path, problem.path);
        assert_eq!(caret, position(problem.location), "{label}");
    }
}

// P2-19: choosing the same problem again moves the caret back to it.
#[test]
fn choosing_a_problem_again_moves_the_caret_back() {
    let mut harness = harness();
    let problem = app(&harness).shell().workbench().problems()[0].clone();
    let label = problem_text(&problem, Some(&fixture()));
    harness.get_by_label(&label).click();
    harness.run();
    harness.key_press(Key::ArrowDown);
    harness.run();
    harness.get_by_label(&label).click();
    harness.run();
    let (_, caret) = app(&harness).shell().caret().unwrap();
    assert_eq!(caret, position(problem.location));
}

// P2-19: the tree lists the project's files under their directories, and choosing one opens it
// at its start.
#[test]
fn choosing_a_file_in_the_tree_opens_it() {
    let mut harness = harness();
    for name in ["ember", "src", "defs.qc", "world.qc", "weapons.qc"] {
        harness.get_by_label(name);
    }
    harness.get_by_label("world.qc").click();
    harness.run();
    let (path, caret) = app(&harness).shell().caret().unwrap();
    assert_eq!(path, fixture().join("src/world.qc"));
    assert_eq!(caret, Position::new(0, 0));
}

// P2-19: the Symbols section lists the open file's symbols, or the project's, and choosing one
// opens its definition.
#[test]
fn choosing_a_symbol_opens_its_definition() {
    let mut harness = harness();
    harness.get_by_label("defs.qc").click();
    harness.run();
    show(&mut harness, DockPanel::Symbols);
    for name in ["self", "time", "health", "BOUNCE_SPEED", "remove"] {
        harness.get_by_label(name);
    }
    assert!(harness.query_by_label("W_FireEmber").is_none());
    harness.get_by_label("health").click();
    harness.run();
    let (_, caret) = app(&harness).shell().caret().unwrap();
    assert_eq!(
        caret,
        Position::new(5, 7),
        "at `health` in `.float health;`"
    );

    harness.get_by_label(Text::SymbolsAll.get()).click();
    harness.run();
    harness.get_by_label("W_FireEmber").click();
    harness.run();
    let (path, caret) = app(&harness).shell().caret().unwrap();
    assert_eq!(path, fixture().join("src/weapons.qc"));
    assert_eq!(caret, Position::new(10, 7));
}

// P2-19: the status bar counts the problems, errors and warnings apart.
#[test]
fn the_problems_are_counted() {
    let harness = harness();
    // Each count is a button read as its name and number (L-44).
    harness.get_by_label(&format!("{} 2", Text::ErrorCount.get()));
    harness.get_by_label(&format!("{} 1", Text::WarningCount.get()));
    let problems = app(&harness).shell().workbench().problems();
    assert_eq!(counts(problems), (2, 1));
    assert_eq!(counts(&[]), (0, 0));
}

// No spec statement: L-175: the Problems tab groups its rows by file under a heading that folds,
// names it and counts them, hides a severity whose toggle is off, and keeps the rows whose code,
// message or path holds the filter's text
#[test]
fn problems_are_grouped_by_file_and_filtered() {
    let mut harness = harness();
    let problems = app(&harness).shell().workbench().problems().to_vec();
    let root = fixture();
    let row = |problem: &qs_workbench::Problem| problem_text(problem, Some(&root));
    let warning = problems
        .iter()
        .find(|p| p.diagnostic.code.as_str() == "W0201")
        .unwrap();
    let error = problems
        .iter()
        .find(|p| p.diagnostic.message.contains("speed"))
        .unwrap();
    harness.get_by_label(&problem_file("src/weapons.qc", 2));
    harness.get_by_label(&problem_file("src/world.qc", 1));
    harness
        .get_by_label(&problem_file("src/weapons.qc", 2))
        .click();
    harness.run();
    assert!(harness.query_by_label(&row(error)).is_none(), "folded away");
    harness
        .get_by_label(&problem_file("src/weapons.qc", 2))
        .click();
    harness.run();
    harness.get_by_label(&row(error));
    let shown = |harness: &egui_kittest::Harness<'_, _>, severity, n| {
        harness
            .get_by_label(&severity_toggle(severity, n))
            .accesskit_node()
            .toggled()
    };
    assert_eq!(
        shown(&harness, Severity::Warning, 1),
        Some(egui::accesskit::Toggled::True)
    );
    harness
        .get_by_label(&severity_toggle(Severity::Warning, 1))
        .click();
    harness.run();
    assert_eq!(
        shown(&harness, Severity::Warning, 1),
        Some(egui::accesskit::Toggled::False),
        "the toggle says it is off"
    );
    assert!(
        harness.query_by_label(&row(warning)).is_none(),
        "warnings hidden"
    );
    harness.get_by_label(&row(error));
    harness
        .get_by_label(&severity_toggle(Severity::Warning, 1))
        .click();
    harness.run();
    harness.get_by_label(&row(warning));
    harness.get_by_label(Text::FilterProblems.get()).click();
    harness.run();
    harness
        .get_by_label(Text::FilterProblems.get())
        .type_text("e0301");
    harness.run();
    harness.get_by_label(&row(error));
    assert!(
        harness.query_by_label(&row(warning)).is_none(),
        "filtered out"
    );
    assert!(
        harness
            .query_by_label(&problem_file("src/world.qc", 1))
            .is_none()
    );
    harness.get_by_label(Text::FilterProblems.get()).click();
    harness.run();
    harness
        .get_by_label(Text::FilterProblems.get())
        .type_text("nothing like it");
    harness.run();
    harness.get_by_label(Text::NoProblemsMatch.get());
}

// P2-19: a problem's row is its icon, code and message, then its place under the project.
#[test]
fn a_problems_row_says_what_and_where() {
    let harness = harness();
    let problems = app(&harness).shell().workbench().problems();
    let root = fixture();
    let error = problems
        .iter()
        .find(|p| p.diagnostic.message.contains("speed"))
        .unwrap();
    assert_eq!(
        problem_text(error, Some(&root)),
        format!(
            "{} E0301 Unknown value \"speed\"  src/weapons.qc:15:8",
            Icon::Error.char()
        ),
        "a path under the project is written with `/` on every OS"
    );
    let warning = problems
        .iter()
        .find(|p| p.diagnostic.code.as_str() == "W0201")
        .unwrap();
    assert!(
        problem_text(warning, None).starts_with(&format!("{} W0201", Icon::Warning.char())),
        "{}",
        problem_text(warning, None)
    );
    assert!(
        problem_text(warning, None).ends_with(&format!("{}:5:14", warning.path.display())),
        "a file outside the root keeps its whole path"
    );
}

// P2-19: the open file's row in the tree is drawn selected, and no other.
#[test]
fn the_open_file_is_selected_in_the_tree() {
    let mut harness = harness();
    harness.get_by_label("world.qc").click();
    harness.run();
    let selected = |harness: &Harness<'static, Option<App>>, name: &str| {
        harness
            .get_by_role_and_label(egui::accesskit::Role::Button, name)
            .accesskit_node()
            .toggled()
            == Some(egui::accesskit::Toggled::True)
    };
    assert!(selected(&harness, "world.qc"));
    assert!(!selected(&harness, "weapons.qc"));
    assert!(!selected(&harness, "defs.qc"));
}

// P2-19: opening the file the editor already shows moves its caret and keeps its text, edits
// included.
#[test]
fn opening_the_shown_file_again_keeps_its_edits() {
    let mut harness = harness();
    harness.get_by_label("weapons.qc").click();
    harness.run();
    let id = egui::Id::unique(EDITOR_AREA);
    harness.ctx.memory_mut(|m| m.request_focus(id));
    harness.run();
    harness.event(egui::Event::Text("zz".to_owned()));
    harness.run();
    let problem = app(&harness).shell().workbench().problems()[0].clone();
    harness
        .get_by_label(&problem_text(&problem, Some(&fixture())))
        .click();
    harness.run();
    let shell = app(&harness).shell();
    assert_eq!(shell.caret().unwrap().1, position(problem.location));
    assert!(shell.editor_text().unwrap().starts_with("zz"));
}

// P2-19, P7-15: a long symbol list scrolls in the Symbols panel, which keeps the whole dock,
// so the status bar below it stays in the window.
#[test]
fn a_long_list_scrolls_in_its_panel() {
    let dir = std::env::temp_dir().join(format!("quakec-studio-long-{}", std::process::id()));
    let _ignored = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut src = String::from("progs.dat\n");
    for n in 0..80 {
        let name = format!("f{n:02}.qc");
        std::fs::write(dir.join(&name), format!("float g{n}a;\nfloat g{n}b;\n")).unwrap();
        src.push_str(&name);
        src.push('\n');
    }
    std::fs::write(dir.join("progs.src"), src).unwrap();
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
    let mut app = App::checked_on_the_frame(&harness.ctx, None).unwrap();
    app.shell_mut().open_project(&dir).unwrap();
    *harness.state_mut() = Some(app);
    harness.run();
    show(&mut harness, DockPanel::Symbols);
    harness.get_by_label(Text::SymbolsAll.get()).click();
    harness.run();
    let first = harness
        .query_all_by_label_contains("g0a")
        .map(|node| node.rect())
        .min_by(|a, b| a.top().total_cmp(&b.top()))
        .unwrap();
    let status = harness
        .get_by_role_and_label(Role::Button, &panel_button(Text::Symbols.get()))
        .rect();
    let _ignored = std::fs::remove_dir_all(&dir);
    assert!(first.bottom() < status.top(), "{first:?} {status:?}");
    // The status bar stays at the window's foot, 900 less its 34 points.
    assert!(status.top() >= 866.0 - 1.0, "{status:?}");
}

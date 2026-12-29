// SPDX-License-Identifier: GPL-3.0-or-later

//! The command line above the status bar.

use eframe::egui;
use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use qs_commands::params::{Offer, SourceValues, ValueSource};
use qs_commands::{Precondition, params};
use qs_layout::{FOCUS_COMMAND_LINE, ViewSlot};
use qs_map_edit::EntityIndex;
use qs_workbench::terminal::RunTaskParams;
use serde_json::json;

use super::{
    accessible, click_at, drawn_at, keep_copy, keep_on_the_line, map_value, press, run_command,
    type_text,
};
use crate::App;
use crate::command_line::CommandLineView;
use crate::keymap::Platform;
use crate::shell::Shell;
use crate::strings::{Text, command_ran, command_unknown};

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

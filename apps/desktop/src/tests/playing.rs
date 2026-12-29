// SPDX-License-Identifier: GPL-3.0-or-later

//! Play, its options and the debugger.

use std::fs;
use std::path::{Path, PathBuf};

use eframe::egui;
use eframe::egui::Pos2;
use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{By, NodeT as _, Queryable as _};
use qs_sim::Skill;
use qs_workbench::debug::Location;
use qs_workbench::game_files::{GameFiles, GameState};
use qs_workbench::{GameMode, PlayState};
use serde_json::json;

use super::{TempDir, accessible, keep_copy, labelled};
use crate::debugger::place;
use crate::icons::Icon;
use crate::shell::CentreTab;
use crate::strings::{Text, game_mode, panel_button};
use crate::{App, menu};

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

// No spec statement: L-245: Play starts at the skill the map view's filter shows, keeping the
// game preview.set_game chose; with every entity shown it plays the chosen game as it is
#[test]
fn play_starts_at_the_skill_the_map_filter_shows() {
    use qs_map_edit::MapRevision;
    use qs_sim::Skill;
    use qs_workbench::{GameMode, GameOptions};

    use crate::map::editor::{MapEditor, ShowFilter};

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
    assert_eq!(game.bot_skill, Some(Skill::Hard));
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

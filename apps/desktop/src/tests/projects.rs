// SPDX-License-Identifier: GPL-3.0-or-later

//! Opening and making a project, and finding the game's files.

use std::fs;
use std::path::Path;

use eframe::egui;
use eframe::egui::accesskit::{Role, Toggled};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use qs_map_edit::testing::level_bsp;
use serde_json::json;

use super::{TempDir, accessible, frame_with, game_folder, keep_copy};
use crate::menu::{Item, MenuChoice};
use crate::shell::CentreTab;
use crate::strings::Text;
use crate::{App, menu};

// No spec statement: with no project open the Project section lists the recent projects; a
// click opens one, which then comes first in the list and its file. L-143: a folder no longer
// there is not listed, and a row's remove button takes its project off the list and its file
#[test]
fn recent_projects_open_from_the_project_section() {
    let dir = TempDir::new("recent");
    let file = qs_workbench::recent_path(&dir.0);
    let ember = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/ember");
    let keep = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/keep");
    let gone = dir.0.join("gone");
    let mut recent = qs_workbench::RecentProjects::default();
    recent.opened(&ember);
    recent.opened(&keep);
    recent.opened(&gone);
    recent.save(&file).unwrap();
    let mut harness = accessible();
    harness
        .state_mut()
        .as_mut()
        .unwrap()
        .shell
        .set_recent_file(file.clone());
    harness.run();
    // The Project section and the Welcome page both list them; the section's come first.
    assert_eq!(
        harness
            .query_all_by_label(Text::RecentProjects.get())
            .count(),
        2
    );
    assert_eq!(
        harness.query_all_by_label("gone").count(),
        0,
        "gone is not listed"
    );
    harness
        .get_all_by_label(Text::Remove.get())
        .next()
        .unwrap()
        .click();
    harness.run();
    let shell = &harness.state().as_ref().unwrap().shell;
    assert_eq!(
        shell.recent_projects(),
        std::slice::from_ref(&ember),
        "keep came off"
    );
    assert_eq!(
        qs_workbench::RecentProjects::load(&file).projects(),
        std::slice::from_ref(&ember)
    );
    harness.get_all_by_label("ember").next().unwrap().click();
    harness.run();
    harness.run();
    let shell = &harness.state().as_ref().unwrap().shell;
    assert!(
        shell
            .workbench()
            .root()
            .is_some_and(|root| root.ends_with("fixtures/ember"))
    );
    let saved = qs_workbench::RecentProjects::load(&file);
    assert_eq!(saved.projects().len(), 1);
    assert!(
        saved
            .projects()
            .first()
            .unwrap()
            .ends_with("fixtures/ember")
    );
}

// No spec statement: P3-44, a playable folder chosen is kept in the user's settings, so the
// next start plays from it with no guide; a saved folder that no longer holds a game is not
// used, and an unplayable folder chosen is not kept
#[test]
fn the_chosen_game_folder_is_kept_for_the_next_start() {
    let dir = TempDir::new("game-folder");
    let settings = dir.0.join("config/settings.toml");
    let game = game_folder(&dir);
    let ctx = egui::Context::default();

    let mut app = App::checked_on_the_frame(&ctx, None).unwrap();
    app.shell_mut().set_settings_file(settings.clone());
    let empty = dir.0.join("empty");
    fs::create_dir_all(&empty).unwrap();
    let refused = app.shell_mut().choose_game_folder(&empty).unwrap();
    assert!(!refused.state.plays());
    assert!(!settings.exists(), "an unplayable folder is not kept");
    let chosen = app.shell_mut().choose_game_folder(&game).unwrap();
    assert!(chosen.state.plays());

    let mut next = App::checked_on_the_frame(&ctx, None).unwrap();
    next.shell_mut().set_settings_file(settings.clone());
    assert_eq!(
        next.shell()
            .session()
            .context()
            .preview
            .game_folder(qs_install::Title::Quake),
        Some(game.as_path())
    );

    fs::remove_dir_all(&game).unwrap();
    let mut after = App::checked_on_the_frame(&ctx, None).unwrap();
    after.shell_mut().set_settings_file(settings);
    assert_eq!(
        after
            .shell()
            .session()
            .context()
            .preview
            .game_folder(qs_install::Title::Quake),
        None,
        "a vanished folder is not used"
    );
}

// No spec statement: P3-44, with the menu in the window (Windows and Linux) the toolbar's
// Quake Files button opens the guide; with the system's menu bar it is not on the toolbar
#[test]
fn the_toolbar_opens_the_quake_files_guide_where_there_is_no_menu_bar() {
    let mut harness = accessible();
    harness.run();
    assert!(
        harness.query_by_label(Text::GameFilesMenu.get()).is_none(),
        "the system's menu bar has it"
    );
    harness
        .state_mut()
        .as_mut()
        .unwrap()
        .shell
        .set_menu_in_window();
    harness.run();
    harness.get_by_label(Text::GameFilesMenu.get()).click();
    harness.run();
    harness.run();
    assert!(harness.query_by_label(Text::GameGuide.get()).is_some());
}

// No spec statement: P4-28, File > Export Mod: with the menu in the window the toolbar's
// Export Mod button, enabled once a project is open, writes the zip, and the status bar says
// where it is
#[test]
fn export_mod_writes_the_zip_and_says_where() {
    let dir = TempDir::new("export");
    let project = dir.path().join("exported");
    fs::create_dir_all(project.join("maps")).unwrap();
    fs::write(project.join("progs.src"), "progs.dat\nworld.qc\n").unwrap();
    fs::write(project.join("world.qc"), "void() worldspawn = {};\n").unwrap();
    fs::write(project.join("maps/start.bsp"), b"BSP2").unwrap();
    let mut harness = accessible();
    {
        let shell = &mut harness.state_mut().as_mut().unwrap().shell;
        shell.set_menu_in_window();
        shell.open_project(&project).unwrap();
    }
    harness.run();
    harness.get_by_label(Text::ExportModMenu.get()).click();
    harness.run();
    harness.run();
    let zip = project.join("build").join("exported.zip");
    assert!(zip.is_file());
    let note = harness
        .state()
        .as_ref()
        .unwrap()
        .shell
        .export_note()
        .cloned();
    assert_eq!(note, Some(Ok(zip.clone())));
    let shown = format!("{} {}", Text::ExportedTo.get(), zip.display());
    assert!(
        harness.query_by_label(&shown).is_some(),
        "the status bar says {shown}"
    );
}

// No spec statement: L-27, the Welcome page is the editor's tab only while no project is open;
// a project with no file open says to open one
#[test]
fn the_welcome_page_goes_when_a_project_opens() {
    let mut harness = accessible();
    harness.run();
    assert!(harness.query_by_label(Text::WelcomeTitle.get()).is_some());
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/ember");
    let app = harness.state_mut().as_mut().unwrap();
    app.shell_mut().open_project(&project).unwrap();
    harness.run();
    assert!(harness.query_by_label(Text::WelcomeTitle.get()).is_none());
    assert!(harness.query_by_label(Text::NoFileOpen.get()).is_some());
}

// No spec statement: L-27, the Welcome page says what Play would read the game from: once
// looked for, the game is looked for again when the folder chosen changes, however it was
// chosen, and a folder that was refused changes nothing
#[test]
fn the_welcome_page_follows_the_game_folder_chosen() {
    let dir = TempDir::new("welcome-game");
    let first = game_folder(&dir);
    let second = dir.0.join("other");
    fs::create_dir_all(second.join("id1")).unwrap();
    fs::write(second.join("id1/pak0.pak"), b"PACK").unwrap();
    fs::write(second.join("id1/pak1.pak"), b"PACK").unwrap();
    let empty = dir.0.join("empty");
    fs::create_dir_all(&empty).unwrap();
    let ctx = egui::Context::default();
    let mut app = App::checked_on_the_frame(&ctx, None).unwrap();
    let shown = |app: &mut App, folder: &Path| {
        frame_with(&ctx, app, Vec::new())
            .iter()
            .any(|text| *text == folder.display().to_string())
    };

    assert!(
        app.shell_mut()
            .choose_game_folder(&first)
            .unwrap()
            .state
            .plays()
    );
    app.shell_mut().look_for_game();
    assert!(shown(&mut app, &first));

    assert!(
        !app.shell_mut()
            .choose_game_folder(&empty)
            .unwrap()
            .state
            .plays()
    );
    assert!(shown(&mut app, &first), "a refused folder is not Play's");
    assert!(!shown(&mut app, &empty));

    assert!(
        app.shell_mut()
            .choose_game_folder(&second)
            .unwrap()
            .state
            .plays()
    );
    assert!(shown(&mut app, &second));
    assert!(!shown(&mut app, &first));
}

// No spec statement: L-28, the Project panel and the Welcome page each have one New Project
// entry and none names a template; a click on either shows the dialog, which Cancel hides
#[test]
fn new_project_is_asked_for_in_one_dialog() {
    let mut harness = accessible();
    harness.run();
    assert_eq!(
        harness
            .query_all_by_label(Text::NewProjectMenu.get())
            .count(),
        2,
        "the panel's and the page's"
    );
    for nth in [0, 1] {
        assert!(
            harness
                .query_by_label(Text::NewProjectWhich.get())
                .is_none()
        );
        harness
            .get_all_by_label(Text::NewProjectMenu.get())
            .nth(nth)
            .unwrap()
            .click();
        harness.run();
        harness.run();
        harness.get_by_label(Text::NewProjectWhich.get());
        harness.get_by_label(Text::GameOriginal.get());
        harness.get_by_label(Text::GameRerelease.get());
        harness.get_by_label(Text::PaletteCancel.get()).click();
        harness.run();
        harness.run();
    }
    assert!(
        harness
            .query_by_label(Text::NewProjectWhich.get())
            .is_none()
    );
}

// spec PRJ-3.14: New Project names the install each game plays from: the folder chosen for its
// title
#[test]
fn new_project_names_the_install_chosen() {
    let dir = TempDir::new("new-project-install");
    let folder = game_folder(&dir);
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    assert!(shell.choose_game_folder(&folder).unwrap().state.plays());
    harness.run();
    harness
        .get_all_by_label(Text::NewProjectMenu.get())
        .next()
        .unwrap()
        .click();
    harness.run();
    harness.run();
    let plays_from = format!("{} {}", Text::PlaysFrom.get(), folder.display());
    assert_eq!(harness.get_all_by_label(&plays_from).count(), 3);
}

// No spec statement: L-28, the File menu has one New Project item, which names no template,
// and choosing it shows the dialog
#[test]
fn the_file_menu_has_one_new_project_item() {
    let file = menu::MENUS
        .iter()
        .find(|spec| spec.title == Text::File)
        .unwrap();
    let new: Vec<&Item> = file
        .items
        .iter()
        .filter(|item| matches!(item, Item::Choice(choice) if choice.command() == qs_templates::NEW_PROJECT))
        .collect();
    assert_eq!(new, [&Item::Choice(MenuChoice::NewProject)]);
    assert_eq!(MenuChoice::NewProject.title(), Text::NewProjectMenu);

    let ctx = egui::Context::default();
    let mut app = App::checked_on_the_frame(&ctx, None).unwrap();
    let which = Text::NewProjectWhich.get();
    assert!(
        !frame_with(&ctx, &mut app, Vec::new())
            .iter()
            .any(|text| text == which)
    );
    app.carry_out(&ctx, menu::Chosen::Choice(MenuChoice::NewProject));
    // Twice: the dialog is laid out on its first frame and painted from its second.
    frame_with(&ctx, &mut app, Vec::new());
    let shown = frame_with(&ctx, &mut app, Vec::new());
    assert!(shown.iter().any(|text| text == which), "{shown:?}");
}

// No spec statement: L-48, the File menu's New Random Map and the map tab's button, shown
// with a project open and no map, make a level from the game's textures and show it in the
// map tab; when none is made the toolbar says why, the guide to the game's files opens when
// the game is what it lacked, and an open map with unsaved edits is not replaced
#[test]
fn a_random_map_is_made_from_the_menu_and_the_map_tab() {
    let file = menu::MENUS
        .iter()
        .find(|spec| spec.title == Text::File)
        .unwrap();
    assert!(file.items.contains(&Item::Choice(MenuChoice::RandomMap)));
    assert_eq!(MenuChoice::RandomMap.command(), qs_map_edit::MAP_GENERATE);
    assert_eq!(MenuChoice::RandomMap.title(), Text::NewRandomMapMenu);

    let dir = TempDir::new("random-map");
    let project = dir.path().join("mod");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join("progs.src"), "progs.dat\nworld.qc\n").unwrap();
    fs::write(project.join("world.qc"), "void() worldspawn = {};\n").unwrap();
    let mut harness = accessible();
    let button = Text::NewRandomMapMenu.get();
    // With no project open there is nowhere to make it: the toolbar says so, and the centre
    // stays where it was.
    let ctx = harness.ctx.clone();
    let app = harness.state_mut().as_mut().unwrap();
    app.carry_out(&ctx, menu::Chosen::Choice(MenuChoice::RandomMap));
    harness.run();
    let shell = harness.state().as_ref().unwrap().shell();
    assert_eq!(shell.centre_tab(), CentreTab::Editor);
    let said = shell.toolbar_error().unwrap().to_owned();
    let reason =
        "needs an open project: open a folder or create a new project (project.open, project.new)";
    assert!(said.ends_with(reason), "{said}");
    harness.get_by_label_contains(reason);

    let app = harness.state_mut().as_mut().unwrap();
    app.shell.open_project(&project).unwrap();
    // A machine with the game installed where the app looks has one: only without it is
    // this the case of no game.
    let context = app.shell.session().context();
    if context
        .preview
        .game_base_path(context.workbench.played_game())
        .is_none()
    {
        app.shell.new_random_map();
        harness.run();
        harness.run();
        let shell = harness.state().as_ref().unwrap().shell();
        let said = shell.toolbar_error().unwrap().to_owned();
        assert!(said.contains("no game was found"), "{said}");
        assert!(!project.join("maps").exists());
        // The guide to the game's files is open, as after a Play with no game.
        harness.get_by_label(Text::GameGuide.get());
        harness.get_by_label(Text::NotNow.get()).click();
        harness.run();
    }

    let game = game_folder(&dir);
    // The game keeps its levels in a PAK, and is the full game, whose search path is read
    // (FS-4.2): id's pop table in gfx/pop.lmp.
    let level = level_bsp(&["brick", "stone"]);
    let pop: Vec<u8> = qs_vfs::FS_POP_TABLE
        .iter()
        .flat_map(|value| value.to_be_bytes())
        .collect();
    let pak0 = qs_pak::write_pak(&[
        (qs_vfs::FS_POP_PATH, pop.as_slice()),
        ("maps/e1.bsp", level.as_slice()),
    ])
    .unwrap();
    fs::write(game.join("id1/pak0.pak"), pak0).unwrap();
    let pak1 = qs_pak::write_pak(&[("readme.txt", b"the rest".as_slice())]).unwrap();
    fs::write(game.join("id1/pak1.pak"), pak1).unwrap();
    let app = harness.state_mut().as_mut().unwrap();
    app.shell
        .set_settings_file(dir.path().join("config/settings.toml"));
    assert!(app.shell.choose_game_folder(&game).unwrap().state.plays());
    // The map tab, with a project open and no map, offers one.
    harness.run();
    assert!(harness.query_by_label(button).is_none());
    harness
        .get_all_by_label(Text::Map.get())
        .next()
        .unwrap()
        .click();
    harness.run();
    harness.run();
    harness.get_by_label(Text::NewRandomMapHow.get());
    harness.get_by_label(button).click();
    harness.run();
    harness.run();
    let shell = harness.state().as_ref().unwrap().shell();
    assert_eq!(shell.toolbar_error(), None);
    assert_eq!(shell.centre_tab(), CentreTab::Map);
    let made = shell
        .session()
        .context()
        .workbench
        .map()
        .unwrap()
        .path()
        .to_path_buf();
    assert!(made.starts_with(project.join("maps")), "{}", made.display());
    assert!(made.exists());
    assert!(harness.query_by_label(button).is_none(), "the map is shown");

    // With an edit of that map not saved, the menu's entry makes none: the map stays.
    let app = harness.state_mut().as_mut().unwrap();
    app.shell
        .execute(
            "map.set_key",
            json!({ "entity": 0, "key": "message", "value": "mine" }),
        )
        .unwrap();
    app.shell.new_random_map();
    let shell = harness.state().as_ref().unwrap().shell();
    assert_eq!(shell.toolbar_error(), Some(Text::RandomMapUnsaved.get()));
    assert_eq!(
        shell.session().context().workbench.map().unwrap().path(),
        made
    );
    // Saved, it gives way to another.
    let app = harness.state_mut().as_mut().unwrap();
    app.shell.execute("map.save", json!({})).unwrap();
    app.shell.new_random_map();
    let shell = harness.state().as_ref().unwrap().shell();
    assert_eq!(shell.toolbar_error(), None);
    assert_ne!(
        shell.session().context().workbench.map().unwrap().path(),
        made
    );
}

// spec PRJ-2.23: a project the user opens whose quakec.toml does not say its game asks, the
// guess chosen, and Save writes the answer into a new quakec.toml; the question is not asked
// again, nor for a project the agent or MCP opens
#[test]
fn opening_a_bare_project_asks_its_game_and_saves_it() {
    let opened_by_command = keep_copy("game-asked-command");
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": opened_by_command }))
        .unwrap();
    harness.run();
    assert!(
        harness
            .query_by_label(Text::GameQuestionHeading.get())
            .is_none()
    );

    let dir = keep_copy("game-asked");
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.open_paths([dir.clone()]);
    harness.run();
    harness.get_by_label(Text::GameQuestionHeading.get());
    harness.get_by_label(Text::Save.get()).click();
    harness.run();
    let manifest = fs::read_to_string(dir.join("quakec.toml")).unwrap();
    assert!(manifest.contains("game = \"quake\""), "{manifest}");
    assert!(
        harness
            .query_by_label(Text::GameQuestionHeading.get())
            .is_none()
    );
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    let info = shell.execute("project.info", json!({})).unwrap();
    assert_eq!(
        info.pointer("/modules/0/game_from"),
        Some(&json!("written")),
        "{info}"
    );
    shell.open_paths([dir.join("world.qc")]);
    harness.run();
    assert!(
        harness
            .query_by_label(Text::GameQuestionHeading.get())
            .is_none()
    );
    let _gone = fs::remove_dir_all(dir);
    let _gone = fs::remove_dir_all(opened_by_command);
}

// No spec statement: L-182, an answer that cannot be written is said on the toolbar, not as
// a project that did not open, and the project stays open
#[test]
fn an_answer_not_written_is_said_on_the_toolbar() {
    let dir = keep_copy("game-not-written");
    let manifest = dir.join("quakec.toml");
    fs::write(
        &manifest,
        "[[module]]\nname = \"ssqc\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n",
    )
    .unwrap();
    let mut read_only = fs::metadata(&manifest).unwrap().permissions();
    read_only.set_readonly(true);
    fs::set_permissions(&manifest, read_only).unwrap();
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.open_paths([dir.clone()]);
    harness.run();
    harness.get_by_label(Text::Save.get()).click();
    harness.run();
    assert_eq!(
        harness
            .query_all_by_label_contains("cannot be written")
            .count(),
        1,
        "the toolbar says why"
    );
    let shell = harness.state().as_ref().unwrap().shell();
    assert_eq!(
        shell.session().context().workbench.root(),
        Some(dir.as_path())
    );
    let mut writable = fs::metadata(&manifest).unwrap().permissions();
    #[expect(
        clippy::permissions_set_readonly_false,
        reason = "test code: the file is made writable again only to delete it"
    )]
    writable.set_readonly(false);
    fs::set_permissions(&manifest, writable).unwrap();
    let _gone = fs::remove_dir_all(dir);
}

// No spec statement: L-182, the toolbar's module picker names each module with the game it
// plays and says when that game is a guess; picking one chooses it for Play
#[test]
fn the_module_picker_names_each_modules_game() {
    let dir = keep_copy("module-games");
    fs::write(
        dir.join("quakec.toml"),
        "[[module]]\nname = \"lan\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\n\
         [[module]]\nname = \"net\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\
         game = \"quakeworld\"\n",
    )
    .unwrap();
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    harness.run();
    harness.get_by_label(Text::PlayModule.get()).click();
    harness.run();
    harness.get_by_label("lan - Quake (guessed)");
    harness.get_by_label("net - QuakeWorld").click();
    harness.run();
    let shell = &harness.state().as_ref().unwrap().shell;
    assert_eq!(shell.session().context().workbench.module(), Some("net"));
    harness.get_by_label(Text::PlayModule.get()).click();
    harness.run();
    let selected = |label: &str| {
        harness
            .get_all_by_label(label)
            .filter(|node| node.accesskit_node().role() != Role::ComboBox)
            .map(|node| node.accesskit_node().toggled())
            .collect::<Vec<_>>()
    };
    assert_eq!(selected("net - QuakeWorld"), [Some(Toggled::True)]);
    assert_eq!(selected("lan - Quake (guessed)"), [Some(Toggled::False)]);
    let _gone = fs::remove_dir_all(dir);
}

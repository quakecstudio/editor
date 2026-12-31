// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use std::path::{Path, PathBuf};

use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use qc_progs::Engine;
use qs_install::{Release, Title};
use qs_workbench::{InstalledGame, InstalledPlay};

use super::{Chosen, Start};
use crate::strings::Text;
use crate::theme::{Mode, Theme};

/// A scratch folder, gone when dropped.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _gone = std::fs::remove_dir_all(&self.0);
    }
}

/// A Quake install in a scratch folder: the base game, the mission pack `hipnotic` and
/// `mymod`, a mod of loose files (FS-6.1, FS-6.8).
fn install(name: &str) -> Scratch {
    let dir = std::env::temp_dir().join(format!(
        "qs-desktop-installed-{name}-{}",
        std::process::id()
    ));
    let _gone = std::fs::remove_dir_all(&dir);
    for (path, bytes) in [
        ("id1/pak0.pak", b"PACK".as_slice()),
        ("hipnotic/pak0.pak", b"PACK"),
        ("mymod/progs.dat", b"not a program"),
    ] {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    Scratch(std::fs::canonicalize(dir).unwrap())
}

/// The games the dialog lists for the install at `folder`.
fn games(folder: &Path) -> Vec<InstalledGame> {
    InstalledGame::of(&Title::Quake.examine_folder(folder).unwrap())
}

/// The dialog's body drawn over `games`, with `map` typed, the last click's choice kept.
fn drawn(games: Vec<InstalledGame>, map: &str) -> Harness<'static, (Start, Option<Chosen>)> {
    let theme = Theme::load(Mode::Dark).unwrap();
    let mut harness = theme.harness().build_ui_state(
        move |ui, (start, chosen): &mut (Start, Option<Chosen>)| {
            if let Some(clicked) = theme.installed_body(ui, &games, start) {
                *chosen = Some(clicked);
            }
        },
        (
            Start {
                map: map.to_owned(),
                engine: None,
            },
            None,
        ),
    );
    harness.run();
    harness
}

// No spec statement: L-247: the dialog lists an install's game by name and folder, then its
// base game, its add-on by its published name and its mod of loose files by its folder's name,
// under their headings
#[test]
fn the_dialog_lists_the_base_game_an_add_on_and_a_mod() {
    let dir = install("list");
    let harness = drawn(games(&dir.0), "");
    for text in [
        Text::GameOriginal,
        Text::PlayInstalledBase,
        Text::PlayInstalledAddOns,
        Text::AddOnHipnotic,
        Text::PlayInstalledMods,
    ] {
        harness.get_by_label(text.get());
    }
    harness.get_by_label("mymod");
    harness.get_by_label(&dir.0.display().to_string());
    assert!(
        harness
            .query_by_label(Text::PlayInstalledNone.get())
            .is_none()
    );
}

// No spec statement: L-247: a click on a game folder plays it from its install, on the map
// typed; on the base game, with no folder; Cancel plays nothing
#[test]
fn a_click_plays_the_folder_on_the_map_typed() {
    let dir = install("click");
    let mut harness = drawn(games(&dir.0), " e1m1 ");
    harness.get_by_label("mymod").click();
    harness.run();
    assert_eq!(
        harness.state().1,
        Some(Chosen::Play(InstalledPlay {
            install: dir.0.clone(),
            release: Release::Original,
            folder: Some("mymod".to_owned()),
            map: Some("e1m1".to_owned()),
            engine: None,
        }))
    );
    let mut harness = drawn(games(&dir.0), "");
    harness.get_by_label(Text::PlayInstalledBase.get()).click();
    harness.run();
    assert_eq!(
        harness.state().1,
        Some(Chosen::Play(InstalledPlay {
            install: dir.0.clone(),
            release: Release::Original,
            folder: None,
            map: None,
            engine: None,
        }))
    );
    harness.get_by_label(Text::PaletteCancel.get()).click();
    harness.run();
    assert_eq!(harness.state().1, Some(Chosen::Close));
}

// No spec statement: L-247: with no install found the dialog says so and where to set one up
#[test]
fn with_no_install_the_dialog_says_where_to_find_one() {
    let harness = drawn(Vec::new(), "");
    harness.get_by_label(Text::PlayInstalledNone.get());
    assert!(
        harness
            .query_by_label(Text::PlayInstalledBase.get())
            .is_none()
    );
}

// No spec statement: L-247, FS-6.8: a folder of a published add-on's name without its pak is a
// mod, listed by its folder's name, not the add-on's
#[test]
fn only_a_published_add_on_is_named_as_published() {
    let dir = install("names");
    std::fs::create_dir_all(dir.0.join("rogue")).unwrap();
    std::fs::write(dir.0.join("rogue/progs.dat"), b"loose files").unwrap();
    let harness = drawn(games(&dir.0), "");
    harness.get_by_label("rogue");
    assert!(harness.query_by_label(Text::AddOnRogue.get()).is_none());
}

// spec ENGT-6.5, ENGT-6.8: the dialog says each game plays as the engine it was made for, and
// offers the engines with rules of their own that play one; a mod then plays as the one chosen
#[test]
fn a_person_chooses_the_engine() {
    let dir = install("engine");
    let mut harness = drawn(games(&dir.0), "");
    let picker = Text::PlayInstalledEngine.get();
    harness
        .get_by_role_and_label(Role::ComboBox, picker)
        .click();
    harness.run();
    harness.get_by_label(Text::PlayInstalledEngineMadeFor.get());
    harness.get_by_label(Engine::QuakeWorld.name());
    for engine in [Engine::Hexen2, Engine::DarkPlaces] {
        assert!(harness.query_by_label(engine.name()).is_none());
    }
    harness.get_by_label(Engine::Fteqw.name()).click();
    harness.run();
    assert_eq!(harness.state().0.engine, Some(Engine::Fteqw));
    harness.get_by_label("mymod").click();
    harness.run();
    assert_eq!(
        harness.state().1,
        Some(Chosen::Play(InstalledPlay {
            install: dir.0.clone(),
            release: Release::Original,
            folder: Some("mymod".to_owned()),
            map: None,
            engine: Some(Engine::Fteqw),
        }))
    );
}

// spec ENGT-6.8: a game that does not offer the engine chosen cannot be clicked
#[test]
fn a_game_the_engine_does_not_play_is_disabled() {
    let dir = install("disabled");
    let mut harness = drawn(games(&dir.0), "");
    harness.state_mut().0.engine = Some(Engine::Hexen2);
    harness.run();
    harness.get_by_label("mymod").click();
    harness.run();
    assert_eq!(harness.state().1, None);
}

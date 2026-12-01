// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use std::path::{Path, PathBuf};

use qs_engine::Flavour;

use super::{GameFiles, GameState};

/// A folder of empty files at `files`, relative to a fresh directory named for `name`.
fn folder(name: &str, files: &[&str]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("qs-game-files-{name}-{}", std::process::id()));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).unwrap();
    }
    for file in files {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"PACK").unwrap();
    }
    dir
}

fn check(dir: &Path) -> GameFiles {
    GameFiles::check(Some(dir), Flavour::Original)
}

// spec FS-6.5: an original base with both paks lacks nothing, and plays
#[test]
fn both_paks_are_found() {
    let dir = folder("found", &["id1/pak0.pak", "id1/pak1.pak"]);
    let files = check(&dir);
    assert_eq!(files.state, GameState::Found);
    assert!(files.missing.is_empty());
    assert_eq!(files.folder.as_deref(), Some(dir.as_path()));
    assert!(files.state.plays());
}

// spec FS-6.5: an original base with no pak1.pak is the shareware game, which plays its maps
#[test]
fn pak0_alone_is_shareware() {
    let dir = folder("shareware", &["id1/pak0.pak"]);
    let files = check(&dir);
    assert_eq!(files.state, GameState::SharewareOnly);
    assert_eq!(files.missing, ["id1/pak1.pak"]);
    assert!(files.state.plays());
}

// spec FS-6.5: a rerelease with no original base lacks the original game's two paks, and does
// not play
#[test]
fn the_rerelease_alone_is_partial() {
    let dir = folder("rerelease", &["QuakeEX.kpf", "id1/pak0.pak"]);
    let files = check(&dir);
    assert_eq!(files.state, GameState::RereleaseOnly);
    assert_eq!(files.missing, ["id1/pak0.pak", "id1/pak1.pak"]);
    assert!(!files.state.plays());
    // No spec statement: ADR-0008, a project for the rerelease plays on it
    let files = GameFiles::check(Some(&dir), Flavour::Rerelease);
    assert_eq!(files.state, GameState::Found);
    assert!(files.missing.is_empty());
    assert!(files.state.plays());
}

// spec FS-6.6: a rerelease with the original game in its dos folder is found
#[test]
fn the_rerelease_with_its_dos_folder_is_found() {
    let dir = folder(
        "rerelease-dos",
        &[
            "QuakeEX.kpf",
            "id1/pak0.pak",
            "dos/id1/pak0.pak",
            "dos/id1/pak1.pak",
        ],
    );
    assert_eq!(check(&dir).state, GameState::Found);
}

// No spec statement: a folder with no game data is missing it, named as the folder chosen
#[test]
fn an_empty_folder_is_missing() {
    let dir = folder("empty", &["readme.txt"]);
    let files = check(&dir);
    assert_eq!(files.state, GameState::Missing);
    assert_eq!(files.folder.as_deref(), Some(dir.as_path()));
    assert_eq!(files.missing, ["id1/pak0.pak", "id1/pak1.pak"]);
    assert!(!files.state.plays());
}

// No spec statement: L-28, which games a folder holds does not depend on the project's game:
// the original, the rerelease, both (FS-6.6), or none
#[test]
fn the_games_a_folder_holds() {
    use super::Games;
    for (name, files, games) in [
        ("games-original", &["id1/pak0.pak"][..], Games::Original),
        (
            "games-rerelease",
            &["QuakeEX.kpf", "id1/pak0.pak"][..],
            Games::Rerelease,
        ),
        (
            "games-both",
            &["QuakeEX.kpf", "id1/pak0.pak", "dos/id1/pak0.pak"][..],
            Games::Both,
        ),
        ("games-none", &["readme.txt"][..], Games::None),
    ] {
        assert_eq!(Games::check(Some(&folder(name, files))), games, "{name}");
    }
}

// No spec statement: L-102, the add-ons a starter can be built on are the rerelease's game
// directories with a pak0.pak, each once whatever its case; none with no rerelease, and none
// from an original game's mission pack folders
#[test]
fn the_rereleases_add_ons_are_found() {
    use super::Games;
    let rerelease = folder(
        "add-ons-rerelease",
        &[
            "QuakeEX.kpf",
            "id1/pak0.pak",
            "hipnotic/pak0.pak",
            "MG3/pak0.pak",
            "notes/readme.txt",
        ],
    );
    let mut found = Games::add_ons(Some(&rerelease));
    found.sort();
    assert_eq!(found, ["MG3", "hipnotic"]);
    let original = folder("add-ons-original", &["id1/pak0.pak", "hipnotic/pak0.pak"]);
    assert!(Games::add_ons(Some(&original)).is_empty());
    let none = folder("add-ons-none", &["readme.txt"]);
    assert!(Games::add_ons(Some(&none)).is_empty());
}

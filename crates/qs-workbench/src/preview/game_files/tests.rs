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
    GameFiles::check(Some(dir), Flavour::Original, None)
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
    let files = GameFiles::check(Some(&dir), Flavour::Rerelease, None);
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

// No spec statement: L-102, the add-on starters offered are those whose add-on the rerelease holds
// as a game directory with a pak0.pak, whatever its case, in Template::ALL's order; a mod of the
// modder's own is none, nor loose files left in an add-on's folder; none with no rerelease, and
// none from an original game's mission pack folders; the games are those of the same folder
#[test]
fn the_rereleases_add_ons_are_offered() {
    use super::{Games, Starters};
    use qs_templates::Template;
    let rerelease = folder(
        "add-ons-rerelease",
        &[
            "QuakeEX.kpf",
            "id1/pak0.pak",
            "MG3/pak0.pak",
            "hipnotic/pak0.pak",
            "mymod/pak0.pak",
            "ctf/readme.txt",
            "rogue/progs.dat",
        ],
    );
    assert_eq!(
        Starters::check(Some(&rerelease)),
        Starters {
            games: Games::Rerelease,
            add_ons: vec![Template::Hipnotic, Template::Mg3],
        }
    );
    let original = folder("add-ons-original", &["id1/pak0.pak", "hipnotic/pak0.pak"]);
    assert_eq!(
        Starters::check(Some(&original)),
        Starters {
            games: Games::Original,
            add_ons: Vec::new(),
        }
    );
    let none = folder("add-ons-none", &["readme.txt"]);
    assert_eq!(
        Starters::check(Some(&none)),
        Starters {
            games: Games::None,
            add_ons: Vec::new(),
        }
    );
}

// spec PRJ-3.15, H2-9.1: a Hexen II project's game data is a folder with data1, found and played;
// one with only Quake's id1 is missing data1's two paks, and a Quake project's is the reverse
#[test]
fn a_hexen2_project_looks_for_data1() {
    let h2 = folder("hexen2", &["data1/pak0.pak", "data1/pak1.pak"]);
    let files = GameFiles::check(Some(&h2), Flavour::Hexen2, None);
    assert_eq!(files.state, GameState::Found);
    assert!(files.missing.is_empty());
    assert_eq!(files.folder.as_deref(), Some(h2.as_path()));
    let quake = folder("hexen2-on-quake", &["id1/pak0.pak", "id1/pak1.pak"]);
    let files = GameFiles::check(Some(&quake), Flavour::Hexen2, None);
    assert_eq!(files.state, GameState::Missing);
    assert_eq!(files.missing, ["data1/pak0.pak", "data1/pak1.pak"]);
    let files = check(&h2);
    assert_eq!(files.state, GameState::Missing);
    assert_eq!(files.missing, ["id1/pak0.pak", "id1/pak1.pak"]);
}

// spec PRJ-2.14: a project built on an add-on the install lacks is told its pak is missing,
// and does not play; with the add-on it is found
#[test]
fn a_project_s_add_on_is_checked() {
    let dir = folder("add-on", &["id1/pak0.pak", "id1/pak1.pak", "MG1/pak0.pak"]);
    let files = GameFiles::check(Some(&dir), Flavour::Original, Some("ctf"));
    assert_eq!(files.state, GameState::BaseMissing);
    assert_eq!(files.missing, ["ctf/pak0.pak"]);
    assert!(!files.state.plays());
    assert!(files.state.holds_game());
    let files = GameFiles::check(Some(&dir), Flavour::Original, Some("mymod"));
    assert_eq!(files.state, GameState::BaseMissing);
    assert_eq!(files.missing, ["mymod"], "which may hold loose files");
    let files = GameFiles::check(Some(&dir), Flavour::Original, Some("mg1"));
    assert_eq!(files.state, GameState::Found);
    assert!(files.missing.is_empty());
    let h2 = folder("h2-add-on", &["data1/pak0.pak", "data1/pak1.pak"]);
    let files = GameFiles::check(Some(&h2), Flavour::Hexen2, Some("portals"));
    assert_eq!(files.missing, ["portals/pak3.pak"]);
}

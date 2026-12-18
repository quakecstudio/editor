// SPDX-License-Identifier: GPL-3.0-or-later

//! The level study's sources and report: which files of a game are levels and map sources,
//! and where the report is written in its page.

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use super::*;

// No spec statement: L-241, a level is a BSP in a maps folder; a map source is any .map but
// the vault's originals and tests; a box model, and a BSP anywhere else, is neither
#[test]
fn a_file_is_found_by_its_name_and_folder() {
    assert_eq!(Found::of("maps/e1m1.bsp"), Found::Level);
    assert_eq!(Found::of("ID1\\MAPS\\E1M1.BSP"), Found::Level);
    assert_eq!(Found::of("tremor/maps/t_start.bsp"), Found::Level);
    assert_eq!(Found::of("maps/b_shell0.bsp"), Found::Other);
    assert_eq!(Found::of("maps/vault/e1m1.bsp"), Found::Other);
    assert_eq!(Found::of("e1m1.bsp"), Found::Other);
    assert_eq!(Found::of("maps/vault/e1m1.map"), Found::Map);
    assert_eq!(Found::of("maps/vault/orig/e1m1.map"), Found::Other);
    assert_eq!(Found::of("maps/test/room.map"), Found::Other);
    assert_eq!(Found::of("/games/id1/PAK0.PAK"), Found::Pak);
    assert_eq!(Found::of("progs.dat"), Found::Other);
}

// No spec statement: L-241, a pak's level is taken by its own name, not the pak's path joined
// to it, and a later one of the same name replaces it
#[test]
fn a_level_in_a_pak_is_taken_by_its_own_name() {
    let mut source = Source::new("id1", Game::Quake);
    source.take("/games/id1/pak0.pak:maps/e1m1.bsp", vec![1]);
    source.take("/games/id1/pak1.pak:maps/E1M1.bsp", vec![2]);
    source.take("/games/id1/pak0.pak:maps/vault/e1m1.map", vec![3]);
    source.take("/games/id1/pak0.pak:progs.dat", vec![4]);
    assert_eq!(source.levels, vec![("maps/e1m1.bsp".to_owned(), vec![2])]);
    assert_eq!(
        source.maps,
        vec![("maps/vault/e1m1.map".to_owned(), vec![3])]
    );
}

// No spec statement: L-241, a level is keyed from its maps folder on, so a loose copy or an
// archive member replaces a pak's level of the same name
#[test]
fn a_loose_level_replaces_the_paks() {
    let mut source = Source::new("id1", Game::Quake);
    source.take("/games/id1/pak0.pak:maps/e1m1.bsp", vec![1]);
    source.take("/games/id1/maps/e1m1.bsp", vec![2]);
    source.take("tremor/maps/e1m1.bsp", vec![3]);
    source.take("/games/somemaps/e1m2.bsp", vec![4]);
    assert_eq!(source.levels, vec![("maps/e1m1.bsp".to_owned(), vec![3])]);
}

// No spec statement: L-241, a file that is not a pak is passed over
#[test]
fn a_file_that_is_not_a_pak_is_skipped() {
    let mut source = Source::new("id1", Game::Quake);
    source.take("pak0.pak", b"not a pak".to_vec());
    assert!(source.levels.is_empty());
}

// No spec statement: L-241, --write replaces what lies between the page's markers and keeps
// the rest; a page without both markers is refused
#[test]
fn the_report_goes_between_the_markers() {
    let page = format!("# Study\n\n{START}\nold\n{END}\n\nThe motifs.\n");
    let written = splice(&page, "new").unwrap();
    assert_eq!(
        written,
        format!("# Study\n\n{START}\n\nnew\n{END}\n\nThe motifs.\n")
    );
    assert_eq!(splice(&written, "new").unwrap(), written);
    assert_eq!(splice("# Study\n", "new"), None);
    assert_eq!(splice(&format!("{START}\nold\n"), "new"), None);
}

// No spec statement: L-241, the study needs a source, and a Quake source's textures to paint
// the generator's levels
#[test]
fn the_study_needs_a_source() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let none = Args::default();
    assert!(run(root, &none, &CURL).unwrap_err().contains("no source"));
    let seeds = Args {
        seeds: 1,
        ..Args::default()
    };
    assert!(run(root, &seeds, &CURL).unwrap_err().contains("--seeds"));
}

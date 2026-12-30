// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use std::rc::Rc;

use qc_builtins::fte::system::{GameFile, Holder, System};
use qc_builtins::moment::Zone;
use qs_vfs::zip::Written;
use qs_vfs::{StdFs, Vfs};

use super::{GameFolder, seconds};
use crate::fixtures::Folder;

/// Quake with the mod `mod`, on the disk.
fn quake(name: &str) -> (Folder, GameFolder) {
    let files = [
        ("id1/pak0.pak", ""),
        ("id1/a.txt", "id1's"),
        ("id1/b.txt", "id1's b"),
        ("mod/a.txt", "the mod's"),
        ("other/c.txt", "not searched"),
    ];
    let folder = Folder::new(name, &files);
    let words = ["-game".to_owned(), "mod".to_owned()];
    let base = folder.path().to_string_lossy().into_owned();
    let game = GameFolder::new(Rc::new(Vfs::fteqw(StdFs, &words, &base)));
    (folder, game)
}

fn text(bytes: Option<Vec<u8>>) -> Option<String> {
    bytes.map(|bytes| String::from_utf8(bytes).unwrap())
}

// spec FTEBI-53.8: a file is the first of its name on the search path.
#[test]
fn a_file_is_the_nearest() {
    let (_folder, game) = quake("folder-read");
    assert_eq!(text(game.read(b"a.txt")).as_deref(), Some("the mod's"));
    assert_eq!(text(game.read(b"B.TXT")).as_deref(), Some("id1's b"));
    assert_eq!(game.read(b"c.txt"), None);
    let found = game.find(b"b.txt").unwrap();
    assert_eq!((found.holder, found.size), (Holder::Folder, 7));
    assert!(found.modified.unwrap() > 0);
    assert_eq!(game.find(b"c.txt"), None);
}

// spec FTEBI-53.8: a search finds a file that a nearer one hides, and each can be read.
#[test]
fn hidden_files_are_listed_and_read() {
    let (_folder, game) = quake("folder-list");
    let named = |file: &GameFile| file.name == b"a.txt";
    let both: Vec<GameFile> = game.files().into_iter().filter(named).collect();
    let texts: Vec<_> = both
        .iter()
        .map(|file| text(game.read_listed(file)))
        .collect();
    let wanted = ["the mod's", "id1's"].map(|text| Some(text.to_owned()));
    assert_eq!(texts, wanted);

    let other = game.other_package(b"other");
    let file = other.iter().find(|file| file.name == b"c.txt").unwrap();
    assert_eq!(file.package, b"other");
    let read = text(game.read_listed(file));
    assert_eq!(read.as_deref(), Some("not searched"));
    assert!(game.other_package(b"none").is_empty());
    assert!(game.other_package(b"\xff").is_empty());
}

// spec FTEBI-53.8: files are written in the mod's own folder, and found there at once.
#[test]
fn files_are_written_in_the_mods_folder() {
    let (folder, game) = quake("folder-write");
    game.write(b"data/new/one.txt", b"one").unwrap();
    let path = folder.path().join("mod/data/new/one.txt");
    assert_eq!(std::fs::read(&path).unwrap(), b"one");
    let read = text(game.read(b"data/new/one.txt"));
    assert_eq!(read.as_deref(), Some("one"));
    game.rename(b"data/new/one.txt", b"data/new/two.txt")
        .unwrap();
    assert!(!path.exists());
    game.remove(b"data/new/two.txt").unwrap();
    assert_eq!(game.read(b"data/new/two.txt"), None);
    game.remove(b"data/new/two.txt").unwrap_err();
    game.rename(b"data/new/two.txt", b"data/three.txt")
        .unwrap_err();
    // A folder is in the way.
    game.write(b"data/new", b"one").unwrap_err();
}

// spec FTEBI-53.8: no name leads out of the mod's folder.
#[test]
fn no_name_leads_out_of_the_folder() {
    let (folder, game) = quake("folder-out");
    let names: [&[u8]; 8] = [
        b"../id1/a.txt",
        b"data/../../x",
        b"/tmp/x",
        b"",
        b"c:x",
        b"a\\b",
        b".hidden",
        b"\xff",
    ];
    for name in names {
        game.write(name, b"out").unwrap_err();
        game.remove(name).unwrap_err();
        game.rename(b"a.txt", name).unwrap_err();
    }
    let kept = std::fs::read(folder.path().join("id1/a.txt")).unwrap();
    assert_eq!(kept, b"id1's");
}

// spec FTEBI-53.8: the clocks go forward, and the zone is the computer's.
#[test]
fn the_clocks_go_forward() {
    let (_folder, game) = quake("folder-clock");
    let (time, passed) = (game.now(), game.milliseconds());
    assert!(time > 0);
    assert!(game.now() >= time);
    assert!(game.milliseconds() >= passed);
    assert!(!game.zone(time).name.is_empty());
    assert_eq!(game.zone(i64::MAX), Zone::default());
}

// spec FTEBI-53.8: a time on the wall is one of this place.
#[test]
fn a_time_on_the_wall_is_of_this_place() {
    let (_folder, game) = quake("folder-wall");
    assert_eq!(seconds(Written::At(5)), Some(5));
    let wall = |month: u8, hour: u8| Written::OnTheWall {
        year: 2001,
        month,
        day: 9,
        hour,
        minute: 46,
        second: 40,
    };
    // 2001-09-09T01:46:40 in Greenwich is a thousand million seconds after 1970.
    let time = seconds(wall(9, 1)).unwrap();
    let ahead = i64::from(game.zone(time).ahead);
    assert_eq!(time.checked_add(ahead), Some(1_000_000_000));
    assert_eq!(seconds(wall(13, 1)), None);
    assert_eq!(seconds(wall(9, 24)), None);
}

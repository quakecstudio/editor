// SPDX-License-Identifier: GPL-3.0-or-later

//! Hexen II's search path (H2-8) on installs built in memory, each of Raven's paks made to
//! the file count and directory CRC that identify it.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use qs_pak::PakError;

use crate::fixtures::{MemFs, pak, pak_matching, pak_with_extra, pop_lmp};
use crate::{
    Element, GameEdition, H2_GAMENAME, Hexen2Edition, Hexen2Error, MissionPack, Registration, Vfs,
    VfsError,
};

/// One of Raven's paks, as `check_known_paks` identifies it (H2-8.5).
#[derive(Clone, Copy)]
enum Raven {
    Registered0,
    Registered1,
    Oem2,
    Portals,
    Demo,
    Oem0,
    OldDemo,
    OldCdrom0,
    OldCdrom1,
    OldOem0,
    OldOem2,
    HexenWorld,
}

impl Raven {
    /// The pak's file count and directory CRC.
    const fn identity(self) -> (usize, u16) {
        match self {
            Self::Registered0 => (696, 34289),
            Self::Registered1 => (523, 2995),
            Self::Oem2 => (183, 4807),
            Self::Portals => (245, 1478),
            Self::Demo => (797, 22780),
            Self::Oem0 => (697, 9787),
            Self::OldDemo => (701, 20870),
            Self::OldCdrom0 => (697, 53062),
            Self::OldCdrom1 => (525, 47762),
            Self::OldOem0 => (697, 43990),
            Self::OldOem2 => (183, 43596),
            Self::HexenWorld => (102, 41062),
        }
    }

    /// The pak, holding `entries` first.
    fn pak(self, entries: &[(&str, &str)]) -> Vec<u8> {
        let (count, crc) = self.identity();
        pak_matching(entries, count, crc)
    }
}

/// An install under `.`: each `(path, bytes)` file.
fn install(files: &[(&str, Vec<u8>)]) -> MemFs {
    files
        .iter()
        .fold(MemFs::default(), |fs, (path, bytes)| fs.file(path, bytes))
}

/// The registered game's two paks and `gfx/pop.lmp`, then `more`.
fn registered(more: &[(&str, Vec<u8>)]) -> MemFs {
    let mut files = vec![
        (
            "data1/pak0.pak",
            Raven::Registered0.pak(&[("progs.dat", "pak0-progs")]),
        ),
        ("data1/pak1.pak", Raven::Registered1.pak(&[])),
        ("data1/gfx/pop.lmp", pop_lmp(&[])),
    ];
    files.extend(more.iter().cloned());
    install(&files)
}

/// The demo's pak0, then `more`.
fn demo(more: &[(&str, Vec<u8>)]) -> MemFs {
    let mut files = vec![("data1/pak0.pak", Raven::Demo.pak(&[("a.txt", "demo-a")]))];
    files.extend(more.iter().cloned());
    install(&files)
}

fn open(fs: MemFs, args: &[&str]) -> Result<Vfs<MemFs>, VfsError> {
    Vfs::hexen2(fs, args, ".")
}

fn names(vfs: &Vfs<MemFs>) -> Vec<&str> {
    vfs.elements().iter().map(Element::name).collect()
}

fn lookup(vfs: &Vfs<MemFs>, name: &str) -> Option<String> {
    vfs.load(name.as_bytes())
        .unwrap()
        .map(|file| String::from_utf8(file.into_bytes()).unwrap())
}

fn error(fs: MemFs, args: &[&str]) -> VfsError {
    open(fs, args).unwrap_err()
}

fn hexen2_error(error: Hexen2Error) -> VfsError {
    VfsError::Hexen2(error)
}

// spec H2-8.1: the base game directory is data1, under -basedir's value when it has one
#[test]
fn the_base_directory_is_data1_under_basedir() {
    assert_eq!(H2_GAMENAME, "data1");
    let vfs = open(registered(&[]), &[]).unwrap();
    assert_eq!(
        names(&vfs),
        ["./data1", "./data1/pak1.pak", "./data1/pak0.pak"]
    );
    assert!(vfs.game_names().is_empty());
    let moved = MemFs::default()
        .file("h2/data1/pak0.pak", &Raven::Demo.pak(&[]))
        .file("elsewhere/data1/pak0.pak", &pak(&[]));
    let vfs = open(moved, &["-basedir", "h2/"]).unwrap();
    assert_eq!(names(&vfs), ["h2/data1", "h2/data1/pak0.pak"]);
    // A -basedir that ends the arguments leaves the host's.
    let vfs = open(demo(&[]), &["-basedir"]).unwrap();
    assert_eq!(names(&vfs)[0], "./data1");
}

// spec H2-8.1: an empty -basedir fails with Bad argument to -basedir
#[test]
fn an_empty_basedir_fails() {
    let err = error(demo(&[]), &["-basedir", ""]);
    assert_eq!(err, hexen2_error(Hexen2Error::BadBasedir));
    assert_eq!(err.to_string(), "Bad argument to -basedir");
}

// spec H2-8.2: pak0 to pak9 are tried past a missing one, each above the last, and the
// directory goes above its paks, so a loose file overrides a pak's
#[test]
fn every_pak_is_tried_and_the_directory_overrides_them() {
    let fs = registered(&[
        ("data1/pak3.pak", pak(&[("c.txt", "pak3")])),
        ("data1/pak9.pak", pak(&[("c.txt", "pak9")])),
        ("data1/pak10.pak", pak(&[("c.txt", "pak10")])),
        ("data1/progs.dat", b"loose-progs".to_vec()),
    ]);
    let vfs = open(fs, &[]).unwrap();
    assert_eq!(
        names(&vfs),
        [
            "./data1",
            "./data1/pak9.pak",
            "./data1/pak3.pak",
            "./data1/pak1.pak",
            "./data1/pak0.pak"
        ]
    );
    assert_eq!(lookup(&vfs, "progs.dat").as_deref(), Some("loose-progs"));
    assert_eq!(lookup(&vfs, "c.txt").as_deref(), Some("pak9"));
}

// spec H2-8.3: a file too short for the header, or without PACK, is skipped
#[test]
fn a_file_that_is_no_pak_is_skipped() {
    let fs = registered(&[
        ("data1/pak2.pak", b"PACK".to_vec()),
        ("data1/pak3.pak", b"JUNK and more bytes".to_vec()),
    ]);
    let vfs = open(fs, &[]).unwrap();
    assert_eq!(
        names(&vfs),
        ["./data1", "./data1/pak1.pak", "./data1/pak0.pak"]
    );
}

/// A pak header with `dirofs` and `dirlen`, then `rest`.
fn header(dirofs: i32, dirlen: i32, rest: &[u8]) -> Vec<u8> {
    let mut bytes = b"PACK".to_vec();
    bytes.extend_from_slice(&dirofs.to_le_bytes());
    bytes.extend_from_slice(&dirlen.to_le_bytes());
    bytes.extend_from_slice(rest);
    bytes
}

// spec H2-8.3: a negative dirlen or dirofs fails, before the count is checked
#[test]
fn a_negative_directory_fails_before_the_count() {
    let err = error(registered(&[("data1/pak2.pak", header(12, -64, &[]))]), &[]);
    assert_eq!(
        err,
        hexen2_error(Hexen2Error::InvalidPackfile {
            path: "./data1/pak2.pak".to_owned(),
            dirlen: -64,
            dirofs: 12,
        })
    );
    assert_eq!(
        err.to_string(),
        "Invalid packfile ./data1/pak2.pak (dirlen: -64, dirofs: 12)"
    );
    // 2049 entries would be skipped, but the negative offset is checked first.
    let err = error(
        registered(&[("data1/pak2.pak", header(-1, 2049 * 64, &[]))]),
        &[],
    );
    assert!(matches!(
        err,
        VfsError::Hexen2(Hexen2Error::InvalidPackfile { dirofs: -1, .. })
    ));
}

// spec H2-8.3: a pak with no whole entry, or more than 2048, is skipped
#[test]
fn an_empty_or_oversized_pak_is_skipped() {
    let fs = registered(&[
        ("data1/pak2.pak", header(12, 63, &[0; 63])),
        ("data1/pak3.pak", header(12, 2049 * 64, &[])),
        ("data1/pak4.pak", header(12, 2048 * 64, &[])),
    ]);
    // 2048 entries is not too many: its directory is read, and is not there.
    assert_eq!(
        error(fs, &[]),
        hexen2_error(Hexen2Error::ErrorReading {
            path: "./data1/pak4.pak".to_owned()
        })
    );
    let fs = registered(&[
        ("data1/pak2.pak", header(12, 63, &[0; 63])),
        ("data1/pak3.pak", header(12, 2049 * 64, &[])),
    ]);
    let vfs = open(fs, &[]).unwrap();
    assert_eq!(
        names(&vfs),
        ["./data1", "./data1/pak1.pak", "./data1/pak0.pak"]
    );
}

// spec H2-8.3: a dirofs of 0 is not negative: the directory read from the header's bytes
// loads, its one entry named PACK
#[test]
fn a_directory_at_offset_0_loads() {
    let vfs = open(
        registered(&[("data1/pak2.pak", header(0, 64, &[0; 52]))]),
        &[],
    )
    .unwrap();
    assert_eq!(names(&vfs)[1], "./data1/pak2.pak");
    assert_eq!(lookup(&vfs, "PACK").as_deref(), Some(""));
}

// spec H2-8.3: a directory that cannot be read whole fails with Error reading
#[test]
fn a_directory_past_the_end_fails() {
    let err = error(registered(&[("data1/pak2.pak", header(12, 64, &[]))]), &[]);
    assert_eq!(err.to_string(), "Error reading ./data1/pak2.pak");
}

// spec H2-8.3: a directory of 2048 entries and part of another, and a name with no zero,
// fail as PAK-2.6 and PAK-2.9 do
#[test]
fn the_undefined_cases_fail_as_quake_does() {
    let err = error(
        registered(&[("data1/pak2.pak", header(12, 2048 * 64 + 1, &[]))]),
        &[],
    );
    assert!(matches!(
        err,
        VfsError::Archive {
            error: PakError::DirectoryTooLarge { .. },
            ..
        }
    ));
    let unterminated = pak_with_extra(&[(&[b'a'; 56], b"")], &[]);
    let err = error(registered(&[("data1/pak2.pak", unterminated)]), &[]);
    assert!(matches!(
        err,
        VfsError::Archive {
            error: PakError::UnterminatedName { index: 0 },
            ..
        }
    ));
}

// spec H2-8.4: of two entries of one name in a pak, the later is found
#[test]
fn the_later_of_two_entries_is_found() {
    let twice = pak(&[("a.txt", "first"), ("a.txt", "second")]);
    let vfs = open(registered(&[("data1/pak2.pak", twice)]), &[]).unwrap();
    assert_eq!(lookup(&vfs, "a.txt").as_deref(), Some("second"));
}

// spec H2-8.4: the demo finds a loose file under a directory, with no shareware rule, but
// a name that leaves the install still matches no directory (FS-3.8)
#[test]
fn the_demo_finds_loose_files_under_directories() {
    let fs = demo(&[
        ("data1/maps/demo1.bsp", b"loose-map".to_vec()),
        ("outside.txt", b"outside".to_vec()),
    ]);
    let vfs = open(fs, &[]).unwrap();
    assert_eq!(vfs.registration(), Registration::Shareware);
    assert_eq!(lookup(&vfs, "maps/demo1.bsp").as_deref(), Some("loose-map"));
    assert_eq!(lookup(&vfs, "../outside.txt"), None);
}

// spec H2-8.5: the demo's pak0 makes the demo, the OEM pak0 and pak2 the OEM game
// spec H2-8.7: the demo sets neither registered nor oem, the OEM game oem
#[test]
fn the_demo_and_the_oem_game_are_recognised() {
    let vfs = open(demo(&[]), &[]).unwrap();
    assert_eq!(
        vfs.edition(),
        GameEdition::Hexen2 {
            edition: Hexen2Edition::Demo,
            mission_pack: MissionPack::Absent
        }
    );
    assert_eq!(
        GameEdition::Hexen2 {
            edition: Hexen2Edition::Demo,
            mission_pack: MissionPack::Absent
        }
        .settings(),
        [("registered", "0"), ("oem", "0")]
    );
    let oem = install(&[
        ("data1/pak0.pak", Raven::Oem0.pak(&[])),
        ("data1/pak2.pak", Raven::Oem2.pak(&[])),
    ]);
    let vfs = open(oem, &[]).unwrap();
    assert_eq!(
        vfs.edition(),
        GameEdition::Hexen2 {
            edition: Hexen2Edition::Oem,
            mission_pack: MissionPack::Absent
        }
    );
    assert_eq!(vfs.registration(), Registration::Shareware);
    assert_eq!(
        GameEdition::Hexen2 {
            edition: Hexen2Edition::Oem,
            mission_pack: MissionPack::Absent
        }
        .settings(),
        [("registered", "0"), ("oem", "1")]
    );
    // Either 1.11 pak alone is not the full game.
    for (path, raven) in [
        ("data1/pak0.pak", Raven::Registered0),
        ("data1/pak1.pak", Raven::Registered1),
    ] {
        let half = install(&[(path, raven.pak(&[]))]);
        assert_eq!(error(half, &[]), hexen2_error(Hexen2Error::NotFound));
    }
    // pak2 alone is not the OEM game.
    let half = install(&[("data1/pak2.pak", Raven::Oem2.pak(&[]))]);
    assert_eq!(error(half, &[]), hexen2_error(Hexen2Error::NotFound));
}

// spec H2-8.5: a known pak under another number, or in another directory, is modified
#[test]
fn a_known_pak_elsewhere_is_modified() {
    // The demo's pak0 as pak1 is no demo and no full game.
    let moved = install(&[("data1/pak1.pak", Raven::Demo.pak(&[]))]);
    assert_eq!(error(moved, &[]), hexen2_error(Hexen2Error::NotFound));
    let fs = demo(&[("data1/pak3.pak", Raven::Portals.pak(&[]))]);
    assert_eq!(
        error(fs, &[]),
        hexen2_error(Hexen2Error::ModifiedNotRegistered)
    );
    let fs = demo(&[("data1/pak5.pak", pak(&[("x", "y")]))]);
    assert_eq!(
        error(fs, &[]),
        hexen2_error(Hexen2Error::ModifiedNotRegistered)
    );
}

// spec H2-8.6: paks of releases that do not go together fail
#[test]
fn mixed_releases_fail() {
    let cases: [&[(&str, Raven)]; 5] = [
        &[
            ("data1/pak0.pak", Raven::Registered0),
            ("data1/pak1.pak", Raven::OldCdrom1),
        ],
        &[
            ("data1/pak0.pak", Raven::OldCdrom0),
            ("data1/pak1.pak", Raven::Registered1),
        ],
        &[
            ("data1/pak0.pak", Raven::Registered0),
            ("data1/pak1.pak", Raven::Registered1),
            ("data1/pak2.pak", Raven::Oem2),
        ],
        &[
            ("data1/pak0.pak", Raven::Demo),
            ("data1/pak2.pak", Raven::OldOem2),
        ],
        &[
            ("data1/pak0.pak", Raven::Oem0),
            ("data1/pak1.pak", Raven::Registered1),
        ],
    ];
    for files in cases {
        let files: Vec<(&str, Vec<u8>)> = files
            .iter()
            .map(|&(path, raven)| (path, raven.pak(&[])))
            .collect();
        let err = error(install(&files), &[]);
        assert_eq!(err, hexen2_error(Hexen2Error::MixedData));
        assert_eq!(
            err.to_string(),
            "Bad Hexen II installation: mixed data from incompatible versions"
        );
    }
}

// spec H2-8.6: the old demo, then any old CD or OEM pak, fails
#[test]
fn old_releases_fail() {
    let old_demo = install(&[("data1/pak0.pak", Raven::OldDemo.pak(&[]))]);
    assert_eq!(error(old_demo, &[]), hexen2_error(Hexen2Error::OldDemo));
    for (number, raven) in [
        (0, Raven::OldCdrom0),
        (1, Raven::OldCdrom1),
        (0, Raven::OldOem0),
        (2, Raven::OldOem2),
    ] {
        let path = format!("data1/pak{number}.pak");
        let fs = install(&[(path.as_str(), raven.pak(&[]))]);
        let err = error(fs, &[]);
        assert_eq!(err, hexen2_error(Hexen2Error::OldRetail));
        assert_eq!(
            err.to_string(),
            "You must patch your installation with Raven's 1.11 update"
        );
    }
    // The old CD's pak0 with the OEM pak2 mixes nothing: it is old.
    let old_with_oem = install(&[
        ("data1/pak0.pak", Raven::OldCdrom0.pak(&[])),
        ("data1/pak2.pak", Raven::Oem2.pak(&[])),
    ]);
    assert_eq!(
        error(old_with_oem, &[]),
        hexen2_error(Hexen2Error::OldRetail)
    );
    let both = install(&[
        ("data1/pak0.pak", Raven::OldCdrom0.pak(&[])),
        ("data1/pak1.pak", Raven::OldCdrom1.pak(&[])),
    ]);
    assert_eq!(error(both, &[]), hexen2_error(Hexen2Error::OldRetail));
}

// spec H2-8.7: the registered game sets registered, after gfx/pop.lmp is checked
#[test]
fn the_registered_game_is_verified() {
    let vfs = open(registered(&[]), &[]).unwrap();
    assert_eq!(
        vfs.edition(),
        GameEdition::Hexen2 {
            edition: Hexen2Edition::Registered,
            mission_pack: MissionPack::Absent
        }
    );
    assert_eq!(vfs.registration(), Registration::Registered);
    assert_eq!(
        GameEdition::Hexen2 {
            edition: Hexen2Edition::Registered,
            mission_pack: MissionPack::Absent
        }
        .settings(),
        [("registered", "1"), ("oem", "0")]
    );
    let bare = install(&[
        ("data1/pak0.pak", Raven::Registered0.pak(&[])),
        ("data1/pak1.pak", Raven::Registered1.pak(&[])),
    ]);
    let err = error(bare, &[]);
    assert_eq!(err, hexen2_error(Hexen2Error::Unverified));
    assert_eq!(err.to_string(), "Unable to verify retail version data.");
    let short = registered(&[("data1/gfx/pop.lmp", pop_lmp(&[])[..255].to_vec())]);
    assert_eq!(error(short, &[]), hexen2_error(Hexen2Error::Unverified));
    let mut wrong = pop_lmp(&[]);
    wrong[255] ^= 1;
    let wrong = registered(&[("data1/gfx/pop.lmp", wrong)]);
    assert_eq!(error(wrong, &[]), hexen2_error(Hexen2Error::Unverified));
}

// spec H2-8.7: no registered, OEM or demo game fails, and a modified game that is not
// registered fails
#[test]
fn an_unknown_or_modified_game_fails() {
    let err = error(install(&[("data1/pak0.pak", pak(&[]))]), &[]);
    assert_eq!(
        err.to_string(),
        "Unable to find a proper Hexen II installation"
    );
    let err = error(install(&[]), &[]);
    assert_eq!(err, hexen2_error(Hexen2Error::NotFound));
    let fs = demo(&[("data1/pak1.pak", pak(&[("x", "y")]))]);
    let err = error(fs, &[]);
    assert_eq!(
        err.to_string(),
        "You must have the full version of Hexen II to play modified games"
    );
    // The registered game may be modified.
    let vfs = open(registered(&[("data1/pak2.pak", pak(&[("x", "y")]))]), &[]).unwrap();
    assert!(vfs.is_modified());
}

// spec H2-8.8: -portals, -missionpack, -h2mp or -game portals adds the mission pack, which
// the edition then holds
#[test]
fn the_mission_pack_is_added_when_asked_for() {
    let fs = || registered(&[("portals/pak3.pak", Raven::Portals.pak(&[("p.txt", "mp")]))]);
    let vfs = open(fs(), &[]).unwrap();
    assert_eq!(lookup(&vfs, "p.txt"), None);
    assert_eq!(vfs.edition().mission_pack(), MissionPack::Absent);
    for args in [
        &["-portals"][..],
        &["-missionpack"],
        &["-h2mp"],
        &["-game", "Portals"],
    ] {
        let vfs = open(fs(), args).unwrap();
        assert_eq!(
            names(&vfs)[..2],
            ["./portals", "./portals/pak3.pak"],
            "{args:?}"
        );
        assert_eq!(lookup(&vfs, "p.txt").as_deref(), Some("mp"));
        assert!(!vfs.is_modified());
        assert_eq!(vfs.edition().mission_pack(), MissionPack::Present);
    }
}

// spec H2-8.8: the mission pack needs the registered game and its own pak
#[test]
fn the_mission_pack_needs_the_registered_game_and_its_pak() {
    let fs = demo(&[("portals/pak3.pak", Raven::Portals.pak(&[]))]);
    let err = error(fs, &["-portals"]);
    assert_eq!(
        err.to_string(),
        "Portal of Praevus requires registered version of Hexen II"
    );
    let err = error(registered(&[]), &["-h2mp"]);
    assert_eq!(err, hexen2_error(Hexen2Error::MissingMissionPack));
    let wrong = registered(&[("portals/pak3.pak", pak(&[]))]);
    assert_eq!(
        error(wrong, &["-portals"]),
        hexen2_error(Hexen2Error::MissingMissionPack)
    );
}

// spec H2-8.9: -game without the registered game fails, with or without a value
#[test]
fn game_needs_the_registered_game() {
    for args in [&["-game"][..], &["-game", "mod"]] {
        assert_eq!(
            error(demo(&[]), args),
            hexen2_error(Hexen2Error::ModifiedNotRegistered),
            "{args:?}"
        );
    }
    let vfs = open(registered(&[]), &["-game"]).unwrap();
    assert!(vfs.game_names().is_empty());
}

// spec H2-8.9: a -game value that is not a single directory name fails
#[test]
fn game_must_be_a_single_directory() {
    for dir in ["", ".", "../x", "a/b", "a\\b", "c:d"] {
        let err = error(registered(&[]), &["-game", dir]);
        assert_eq!(
            err.to_string(),
            "gamedir should be a single directory name, not a path",
            "{dir}"
        );
    }
}

// spec H2-8.9: data1, portals and hw add nothing; any other directory goes on top with its
// paks, which are modified
#[test]
fn game_adds_a_directory_above_the_base() {
    for dir in ["DATA1", "hw", "Hw"] {
        let vfs = open(registered(&[]), &["-game", dir]).unwrap();
        assert!(vfs.game_names().is_empty(), "{dir}");
    }
    let fs = registered(&[
        (
            "mod/pak0.pak",
            Raven::Registered0.pak(&[("progs.dat", "mod-pak")]),
        ),
        ("mod/progs.dat", b"mod-loose".to_vec()),
    ]);
    let vfs = open(fs, &["-game", "mod", "-game", "other"]).unwrap();
    assert_eq!(names(&vfs)[..2], ["./mod", "./mod/pak0.pak"]);
    assert_eq!(vfs.game_names(), ["mod"]);
    assert_eq!(vfs.game_dir(), "./mod");
    assert_eq!(lookup(&vfs, "progs.dat").as_deref(), Some("mod-loose"));
    assert!(
        vfs.is_modified(),
        "a -game pak is modified even when it is Raven's"
    );
}

// spec H2-8.10: HexenWorld's pak4 in data1 is modified
#[test]
fn hexenworld_s_pak_in_data1_is_modified() {
    let fs = demo(&[("data1/pak4.pak", Raven::HexenWorld.pak(&[]))]);
    assert_eq!(
        error(fs, &[]),
        hexen2_error(Hexen2Error::ModifiedNotRegistered)
    );
}

/// The registered game with `maplist.txt` holding `list` in `data1`, and `more`.
fn listed(list: &str, more: &[(&str, Vec<u8>)]) -> Vfs<MemFs> {
    let mut files = vec![("data1/maplist.txt", list.as_bytes().to_vec())];
    files.extend(more.iter().cloned());
    open(registered(&files), &[]).unwrap()
}

// spec H2-2.4: with no maplist.txt the server loads progs.dat; a list's entry for the map,
// compared without case, after its tabs become spaces and its CR, LF and trailing spaces go,
// names the program file after the spaces that follow the name
#[test]
fn maplist_names_each_maps_progs() {
    assert_eq!(
        open(registered(&[]), &[]).unwrap().hexen2_progs("rick3"),
        "progs.dat"
    );
    let vfs = listed(
        "3\nrick3 progs2.dat\nEIDOLON\t \tboss.dat  \r\nmeso9   far.dat\n",
        &[],
    );
    assert_eq!(vfs.hexen2_progs("rick3"), "progs2.dat");
    assert_eq!(vfs.hexen2_progs("eidolon"), "boss.dat");
    assert_eq!(vfs.hexen2_progs("meso9"), "far.dat");
    assert_eq!(vfs.hexen2_progs("demo1"), "progs.dat");
    assert_eq!(vfs.hexen2_progs("rick"), "progs.dat");
}

// spec H2-2.4: the count must read above 0 and bounds the entries read; an entry with no
// space is passed over; a list that ends before the count names nothing more
#[test]
fn maplist_reads_its_count() {
    for list in [
        "0\nrick3 p.dat\n",
        "-1\nrick3 p.dat\n",
        "x\nrick3 p.dat\n",
        "",
    ] {
        assert_eq!(
            listed(list, &[]).hexen2_progs("rick3"),
            "progs.dat",
            "{list:?}"
        );
    }
    assert_eq!(
        listed(" +2\nrick3\nrick3 p.dat\n", &[]).hexen2_progs("rick3"),
        "p.dat"
    );
    assert_eq!(
        listed("1\nrick3\nrick3 p.dat\n", &[]).hexen2_progs("rick3"),
        "progs.dat"
    );
    assert_eq!(
        listed("5\nmeso9 a.dat\n", &[]).hexen2_progs("meso9"),
        "a.dat"
    );
    assert_eq!(
        listed("5\nmeso9 a.dat\n", &[]).hexen2_progs("rick3"),
        "progs.dat"
    );
}

// spec H2-2.4: only spaces are passed over after the map name, so a form feed starts the file
#[test]
fn maplist_passes_over_spaces_only() {
    assert_eq!(
        listed("1\nrick3   \x0cp.dat\n", &[]).hexen2_progs("rick3"),
        "\x0cp.dat"
    );
}

// spec H2-2.4: fgets reads a line of at most 255 bytes, so a longer line is two entries, and
// the program's name is cut to 63 bytes; a line's first byte is never dropped as trailing, so
// a line of one space names the empty map
#[test]
fn maplist_reads_lines_as_fgets_does() {
    let long = format!("2\n{}rick3 p.dat\n", "x".repeat(255));
    assert_eq!(listed(&long, &[]).hexen2_progs("rick3"), "p.dat");
    let one = format!("1\n{}rick3 p.dat\n", "x".repeat(255));
    assert_eq!(listed(&one, &[]).hexen2_progs("rick3"), "progs.dat");
    let name = "n".repeat(70);
    let vfs = listed(&format!("1\nrick3 {name}\n"), &[]);
    assert_eq!(vfs.hexen2_progs("rick3"), "n".repeat(63));
    assert_eq!(listed("1\n \n", &[]).hexen2_progs(""), "");
}

// spec H2-2.4: a maplist.txt from a game directory below progs.dat's is ignored; one at or
// above it is read
#[test]
fn maplist_below_the_progs_is_ignored() {
    let game = |files: &[(&str, &str)]| {
        let files: Vec<(&str, Vec<u8>)> = files
            .iter()
            .map(|(path, text)| (*path, text.as_bytes().to_vec()))
            .collect();
        open(registered(&files), &["-game", "mod"]).unwrap()
    };
    let list = "1\nrick3 p.dat\n";
    let vfs = game(&[("data1/maplist.txt", list), ("mod/progs.dat", "mod-progs")]);
    assert_eq!(vfs.hexen2_progs("rick3"), "progs.dat");
    let vfs = game(&[("mod/maplist.txt", list), ("mod/progs.dat", "mod-progs")]);
    assert_eq!(vfs.hexen2_progs("rick3"), "p.dat");
    let vfs = game(&[("mod/maplist.txt", list)]);
    assert_eq!(vfs.hexen2_progs("rick3"), "p.dat");
}

// spec H2-8.8, H2-8.9: with -portals and a mod's -game, as Play launches a mod built on the
// mission pack, the mod's progs.dat is the one found, the mission pack's next
#[test]
fn a_mod_over_the_mission_pack_is_searched_first() {
    let vfs = open(
        registered(&[
            (
                "portals/pak3.pak",
                Raven::Portals.pak(&[("progs.dat", "mission pack")]),
            ),
            ("mine/progs.dat", b"mine".to_vec()),
        ]),
        &["-portals", "-game", "mine"],
    )
    .unwrap();
    assert_eq!(lookup(&vfs, "progs.dat").as_deref(), Some("mine"));
    assert_eq!(
        names(&vfs)[..3],
        ["./mine", "./portals", "./portals/pak3.pak"]
    );
}

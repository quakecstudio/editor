// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::panic,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use std::path::Path;

use qc_progs::{Engine, Game, GameProfile};
use qs_bsp::PathId;

use super::games::GAMES;
use super::{BaseFolders, clean_path, com_clean_up_path};
use crate::fixtures::{MemFs, pak, zip};
use crate::{Element, GameEdition, Location, MissionPack, Registration, Vfs};

fn names(vfs: &Vfs<MemFs>) -> Vec<&str> {
    vfs.elements().iter().map(Element::name).collect()
}

fn text(vfs: &Vfs<MemFs>, name: &str) -> Option<String> {
    let file = vfs.load(name.as_bytes()).unwrap();
    file.map(|file| String::from_utf8(file.into_bytes()).unwrap())
}

/// Quake, with the mod `mod`.
fn quake() -> MemFs {
    MemFs::default()
        .file(
            "q/id1/pak0.pak",
            &pak(&[("a.txt", "pak0"), ("b.txt", "pak0")]),
        )
        .file("q/id1/pak1.pak", &pak(&[("b.txt", "pak1")]))
        .file("q/mod/c.txt", b"mod")
}

fn play(host: MemFs, args: &[&str]) -> Vfs<MemFs> {
    Vfs::fteqw(host, args, "q")
}

// spec FS-7.3: the first game whose telling file is in the base directory is the one, and it
// brings its folders.
// spec FS-8.1: the game's folders come after the mod's in the search, the last one named first.
// spec FS-8.2: a folder comes before its own packs.
// spec FS-7.6: new files go in the last folder of all, and the folder told to others is the last
// that has no `*`.
#[test]
fn quake_is_told_by_its_pak() {
    let vfs = play(quake(), &[]);
    assert_eq!(
        names(&vfs),
        ["q/fte", "q/qw", "q/id1", "q/id1/pak1.pak", "q/id1/pak0.pak"]
    );
    let game = vfs.fteqw_game().unwrap();
    assert_eq!(game.title(), "Quake");
    assert_eq!(game.protocol(), "FTE-Quake DarkPlaces-Quake");
    assert!(game.commands().contains("set sv_bigcoords \"\"\n"));
    assert_eq!((game.public_folder(), vfs.game_dir()), ("qw", "q/fte"));

    let vfs = play(quake(), &["-game", "mod"]);
    assert_eq!(names(&vfs)[..2], ["q/mod", "q/fte"]);
    let game = vfs.fteqw_game().unwrap();
    assert_eq!((game.public_folder(), vfs.game_dir()), ("mod", "q/mod"));
}

// spec FS-7.6: the folder of new files is a path of the host's, also on Windows where `/` separates
// nothing after `\\?\`
#[test]
fn the_games_folder_is_a_path() {
    let path = |base| Vfs::fteqw(quake(), &["-game", "mod"], base).game_path();
    assert_eq!(path("q"), Path::new("q/mod"));
    assert_eq!(path(r"\\?\C:\q"), Path::new(r"\\?\C:\q\mod"));
}

// spec FS-7.2: an option names the game, whatever files are there.
// spec FS-7.5: `-basegame`, `-game` and `+gamedir` add folders, each any number of times.
#[test]
fn options_choose_the_game_and_add_folders() {
    let vfs = play(
        quake(),
        &[
            "-netquake",
            "-game",
            "one",
            "+gamedir",
            "three",
            "-game",
            "two",
        ],
    );
    assert_eq!(names(&vfs)[..4], ["q/three", "q/two", "q/one", "q/id1"]);
    assert_eq!(vfs.fteqw_game().unwrap().title(), "NetQuake");
    let vfs = play(quake(), &["-hipnotic", "-basegame", "more"]);
    let folders = ["q/more", "q/fte", "q/hipnotic", "q/qw", "q/id1"];
    assert_eq!(names(&vfs)[..5], folders);
    let vfs = play(MemFs::default().dir("q"), &["-game", "alone"]);
    assert_eq!(names(&vfs), ["q/alone"]);
}

// spec FS-7.3: every game is told by one of its files, and the rerelease before Quake.
#[test]
fn each_game_is_told_by_its_files() {
    for game in GAMES {
        let first = GAMES.iter().find(|other| {
            other
                .telling
                .iter()
                .any(|file| file.eq_ignore_ascii_case(game.telling[0]))
        });
        let host = MemFs::default().file(&format!("q/{}", game.telling[0]), b"");
        let vfs = play(host, &[]);
        assert_eq!(vfs.fteqw_game().unwrap().title(), first.unwrap().title);
        let vfs = play(MemFs::default().dir("q"), &[&format!("-{}", game.name)]);
        assert_eq!(vfs.fteqw_game().unwrap().title(), game.title);
        assert_eq!(names(&vfs).len(), game.folders.len());
    }
    let both = quake().file("q/QuakeEX.kpf", &zip(&[("loc.txt", b"kex")], true));
    let vfs = play(both, &[]);
    assert_eq!(vfs.fteqw_game().unwrap().title(), "Quake Re-Release");
    assert_eq!(names(&vfs).last(), Some(&"q/QuakeEX.kpf"));
    assert_eq!(text(&vfs, "loc.txt").as_deref(), Some("kex"));
    let file = vfs.find(b"loc.txt").unwrap();
    assert_eq!(vfs.package_of(&file), "");
}

// spec FS-7.1: a manifest given comes first, then `fteqw.fmf`, then `default.fmf`.
// spec FS-7.4: `default.fmf` says the game, its folders and its settings, and what it leaves out
// is the game's.
#[test]
fn a_manifest_describes_the_game() {
    let manifest = "// a comment\nftemanifest 1\ngame \"quake\"\nname \"My \"\"own\"\" Quake\"\n\
        basegame id1\nbasegame *hidden /* and more */\ngamedir extra\nmainconfig mine\n\
        -set sv_gravity 700\nset fov 100\n+showfps\n";
    let vfs = play(quake().file("q/default.fmf", manifest.as_bytes()), &[]);
    let game = vfs.fteqw_game().unwrap();
    assert_eq!(names(&vfs)[..3], ["q/extra", "q/hidden", "q/id1"]);
    assert_eq!(game.title(), "My \"own\" Quake");
    assert_eq!(game.commands(), "set sv_gravity 700\n");
    assert_eq!(game.after_defaults(), "set fov 100\n+showfps \n");
    assert_eq!(game.protocol(), "FTE-Quake DarkPlaces-Quake");
    assert_eq!(game.messages(), [""; 0]);

    let own = quake()
        .file("q/default.fmf", b"game hexen2")
        .file("q/fteqw.fmf", b"game rogue\nmainconfig whole.cfg");
    let vfs = play(own, &[]);
    let game = vfs.fteqw_game().unwrap();
    assert_eq!(game.title(), "fteqw");
    let given = quake().file("elsewhere/my.fmf", b"game portals");
    let vfs = play(given, &["-manifest", "elsewhere/my.fmf"]);
    assert_eq!(vfs.fteqw_game().unwrap().title(), "my");
    assert_eq!(names(&vfs), ["q/fteh2", "q/portals", "q/data1"]);
}

// spec FS-7.4: a manifest may give the name of its protocol and all its commands, and the text after
// a line's first word keeps the comment that follows that word.
#[test]
fn a_manifest_gives_its_protocol_and_commands() {
    let manifest = b"game quake\nprotocolname Mine\ndefaultexec \"set one 1\"\n\
        -set /* why */ two 2\n";
    let vfs = play(quake().file("q/default.fmf", manifest), &[]);
    let game = vfs.fteqw_game().unwrap();
    assert_eq!(game.protocol(), "Mine");
    assert_eq!(game.commands(), "set one 1set /* why */ two 2\n");
}

// spec FS-7.4: a manifest of version 1 with a line nobody knows is no manifest; one of version 2
// loses the line. The option for a game takes the manifest beside it only when it is that game's.
#[test]
fn a_manifest_that_does_not_fit_is_passed_over() {
    let with = |text: &str| play(quake().file("q/default.fmf", text.as_bytes()), &[]);
    let vfs = with("game rogue\nnonsense 1");
    assert_eq!(vfs.fteqw_game().unwrap().title(), "Quake");
    let vfs = with("ftemanifest 2\ngame rogue\nnonsense 1");
    let game = vfs.fteqw_game().unwrap();
    assert_eq!(game.title(), "Quake: Dissolution of Eternity");
    assert_eq!(game.messages(), ["Unknown token: nonsense"]);
    assert_eq!(with(" \n\t").fteqw_game().unwrap().title(), "Quake");
    let vfs = with("game something\nbasegame place");
    assert_eq!(vfs.fteqw_game().unwrap().title(), "something");
    assert_eq!(names(&vfs), ["q/place"]);
    let vfs = with("basegame id1");
    assert_eq!(
        (names(&vfs)[0], vfs.fteqw_game().unwrap().title()),
        ("q/id1", "Quake")
    );

    let rogue = || quake().file("q/default.fmf", b"game rogue\nname Mine");
    let title = |args: &[&str]| play(rogue(), args).fteqw_game().unwrap().title().to_owned();
    assert_eq!(title(&["-rogue"]), "Mine");
    assert_eq!(title(&["-quoth"]), "Quake: Quoth");
}

// spec FS-7.5: a folder is one name, and some names are refused.
#[test]
fn folders_with_bad_names_are_refused() {
    let bad = [
        "", "..", "a/b", "a\\b", "c:", "$x", ".git", "a..b", "a\"b", "Docs", "library", "binary",
    ];
    for name in bad {
        let vfs = play(quake(), &["-netquake", "-game", name]);
        assert_eq!(names(&vfs)[0], "q/id1", "{name}");
        assert_eq!(vfs.fteqw_game().unwrap().messages().len(), 1, "{name}");
    }
    for name in ["", ".", ".."] {
        let vfs = play(quake(), &["-netquake", "-game", name]);
        let said = vfs.fteqw_game().unwrap().messages();
        assert_eq!(said, [format!("Illegal path specified: {name}")]);
    }
    let vfs = play(quake(), &["-netquake", "-game", "ID1"]);
    assert_eq!(names(&vfs)[0], "q/id1", "the folder is there already");
    let many: Vec<String> = (0..9).map(|at| format!("m{at}")).collect();
    let args = many.iter().flat_map(|name| ["-game", name]);
    let vfs = play(quake(), &args.collect::<Vec<_>>());
    let said = vfs.fteqw_game().unwrap().messages();
    assert_eq!(said[0], "Too many game paths specified in manifest");
    assert_eq!(
        names(&vfs)[0],
        "q/m4",
        "three folders of Quake's and five more"
    );
}

// spec FS-7.4: a base folder with a mod's name takes its place among the game's own.
#[test]
fn a_mods_folder_can_become_the_games() {
    let text = b"gamedir one\ngamedir two\nbasegame one\nbasegame three";
    let vfs = play(quake().file("q/default.fmf", text), &[]);
    assert_eq!(names(&vfs), ["q/two", "q/three", "q/one"]);
}

// spec FS-8.3: `pak.lst` first, then the numbered packs of each kind until one is missing, then
// the rest by their letters. What is added later is searched first.
// spec FS-8.4: kinds in their order, and a pack is only added once.
#[test]
fn packs_are_added_in_ftes_order() {
    let one = pak(&[("a", "")]);
    let two = zip(&[("a", b"")], false);
    let host = quake()
        .file(
            "q/mod/pak.lst",
            b"zz.pk3 // the first\n\"with space.pak\" missing.pak notes.txt\n",
        )
        .file("q/mod/zz.pk3", &two)
        .file("q/mod/with space.pak", &one)
        .file("q/mod/pak0.pak", &one)
        .file("q/mod/PAK1.PAK", &one)
        .file("q/mod/pak3.pak", &one)
        .file("q/mod/pak0.pk3", &two)
        .file("q/mod/Beta.pak", &one)
        .file("q/mod/alpha.pak", &one)
        .file("q/mod/alpha.pk3", &two)
        .file("q/mod/not.zip", &two)
        .file("q/mod/.hidden.pak", &one)
        .file("q/mod/text.pk3dir/t.txt", b"in a folder");
    let vfs = play(host, &["-netquake", "-game", "mod"]);
    let mut order = names(&vfs);
    order.truncate(11);
    order.reverse();
    assert_eq!(
        order,
        [
            "q/mod/zz.pk3",
            "q/mod/with space.pak",
            "q/mod/pak0.pak",
            "q/mod/pak1.pak",
            "q/mod/pak0.pk3",
            "q/mod/alpha.pak",
            "q/mod/Beta.pak",
            "q/mod/pak3.pak",
            "q/mod/alpha.pk3",
            "q/mod/text.pk3dir",
            "q/mod"
        ]
    );
    assert_eq!(text(&vfs, "t.txt").as_deref(), Some("in a folder"));
    let file = vfs.find(b"t.txt").unwrap();
    assert_eq!(vfs.package_of(&file), "mod/text.pk3dir");
}

// spec FS-8.3: `pak.lst` names packs in the folder and in the folders under it, and none outside.
#[test]
fn a_pack_list_stays_in_its_folder() {
    let one = pak(&[("a", "")]);
    let list = b"sub/in.pak sub\\in.pk3dir ../out.pak sub/../../out.pak /q/out.pak \
        ../out.pk3dir ..\\out.pk3dir q:out.pak .hidden.pak";
    let host = quake()
        .file("q/mod/pak.lst", list)
        .file("q/mod/sub/in.pak", &one)
        .file("q/mod/sub/in.pk3dir/in.txt", b"in")
        .file("q/mod/.hidden.pak", &one)
        .file("q/out.pak", &one)
        .file("q/out.pk3dir/out.txt", b"out");
    let vfs = play(host, &["-netquake", "-game", "mod"]);
    assert_eq!(
        names(&vfs)[..3],
        ["q/mod", "q/mod/sub/in.pk3dir", "q/mod/sub/in.pak"]
    );
    assert!(names(&vfs).iter().all(|name| !name.contains("out")));
    assert_eq!(text(&vfs, "in.txt").as_deref(), Some("in"));
    assert_eq!(text(&vfs, "out.txt"), None);
}

// spec FS-8.3: a pack may hold packs, and a folder in place of a pack may too.
// spec FS-8.6: a pack that holds itself comes to an end.
#[test]
fn packs_hold_packs() {
    let inner = pak(&[("deep.txt", "deep"), ("both.txt", "inner")]);
    let outer = zip(
        &[
            ("inner.pak", &inner),
            ("both.txt", b"outer"),
            ("sub/x.pak", &inner),
        ],
        true,
    );
    let host = quake()
        .file("q/mod/outer.pk3", &outer)
        .file("q/mod/dir.pk3dir/pak0.pak", &inner);
    let vfs = play(host, &["-netquake", "-game", "mod"]);
    assert_eq!(
        names(&vfs)[..5],
        [
            "q/mod",
            "q/mod/dir.pk3dir",
            "q/mod/dir.pk3dir/pak0.pak",
            "q/mod/outer.pk3",
            "q/mod/outer.pk3/inner.pak"
        ]
    );
    assert_eq!(text(&vfs, "deep.txt").as_deref(), Some("deep"));
    let vfs = play(quake().file("q/mod/outer.pk3", &outer), &["-game", "mod"]);
    assert_eq!(text(&vfs, "both.txt").as_deref(), Some("outer"));
    let file = vfs.find(b"deep.txt").unwrap();
    assert_eq!(vfs.package_of(&file), "mod/outer.pk3/inner.pak");

    let mut nested = pak(&[("bottom.txt", "x")]);
    for _ in 0..12 {
        nested = zip(&[("pak0.pak", b""), ("n.pk3", &nested)], false);
    }
    let vfs = play(quake().file("q/mod/n.pk3", &nested), &["-game", "mod"]);
    assert_eq!(text(&vfs, "bottom.txt"), None);
}

// spec FS-8.5: a pack that cannot be read is left out and the engine says so.
#[test]
fn a_bad_pack_is_left_out() {
    let mut cut = pak(&[("a.txt", "mod"), ("b.txt", "mod")]);
    cut.truncate(cut.len() - 10);
    let host = quake()
        .file("q/mod/pak0.pak", b"not a pak at all")
        .file("q/mod/bad.pk3", b"nor a zip")
        .file("q/mod/cut.pak", &cut);
    let vfs = play(host, &["-game", "mod"]);
    assert_eq!(names(&vfs)[..3], ["q/mod", "q/mod/cut.pak", "q/fte"]);
    let said = vfs.fteqw_game().unwrap().messages().to_vec();
    assert_eq!(
        said,
        [
            "q/mod/pak0.pak is not a pak",
            "PAK file table truncated, only found 1 files out of 2",
            "q/mod/pak0.pak is not a pak",
            "Failed opening zipfile \"q/mod/bad.pk3\" corrupt?"
        ]
    );
    assert_eq!(text(&vfs, "a.txt").as_deref(), Some("mod"));
    assert_eq!(text(&vfs, "b.txt").as_deref(), Some("pak1"));
}

// spec FS-8.7: QuakeSpasm's pack comes after pak0 and before pak1.
#[test]
fn quakespasms_pack_comes_after_the_first() {
    let host = quake().file(
        "q/quakespasm.pak",
        &pak(&[("a.txt", "spasm"), ("b.txt", "spasm")]),
    );
    let vfs = play(host, &["-spasm"]);
    let order = [
        "q/id1",
        "q/id1/pak1.pak",
        "q/quakespasm.pak",
        "q/id1/pak0.pak",
    ];
    assert_eq!(names(&vfs), order);
    // Naming the folder again leaves it as it was.
    let again = quake()
        .file("q/quakespasm.pak", &pak(&[]))
        .file("q/default.fmf", b"game quake\nbasegame /id1\nbasegame id1");
    assert_eq!(names(&play(again, &[])), order);
    assert_eq!(text(&vfs, "a.txt").as_deref(), Some("spasm"));
    assert_eq!(text(&vfs, "b.txt").as_deref(), Some("pak1"));
}

// spec FS-9.3: the first element that has the file is the one it is taken from.
// spec FS-9.1: a loose file hides the packs of its folder, and case does not matter anywhere.
#[test]
fn names_match_in_any_case() {
    let host = quake().file("q/id1/Maps/Start.bsp", b"loose").file(
        "q/id1/pak2.pak",
        &pak(&[
            ("maps/START.bsp", "packed"),
            ("GFX/X.lmp", "one"),
            ("gfx/x.lmp", "two"),
        ]),
    );
    let vfs = play(host, &[]);
    assert_eq!(text(&vfs, "maps/start.bsp").as_deref(), Some("loose"));
    assert_eq!(
        text(&vfs, "gfx\\x.LMP").as_deref(),
        Some("one"),
        "the first of two"
    );
    assert_eq!(text(&vfs, "a.txt").as_deref(), Some("pak0"));
}

// spec FS-9.2: names FTE refuses.
#[test]
fn unusual_names_are_cleaned_or_refused() {
    let clean =
        |name: &str| clean_path(name.as_bytes()).map(|name| String::from_utf8(name).unwrap());
    for refused in [
        "", "/a", "\\a", "c:/a", "a:b", "../a", "a/../b", "./a", "a/.b", "a/ .b", "  ", "a/  /b",
    ] {
        assert_eq!(clean(refused), None, "{refused:?}");
    }
    for (name, cleaned) in [
        ("a/b", "a/b"),
        ("a\\b.txt", "a/b.txt"),
        ("a//b", "a/b"),
        ("a/ b", "a/ b"),
        ("a/", "a/"),
        ("a.b..c", "a.b..c"),
        ("a\0b", "a"),
    ] {
        assert_eq!(clean(name).as_deref(), Some(cleaned));
    }
}

// spec PAK-7.3: a pak's names are cleaned.
#[test]
fn a_paks_names_are_cleaned() {
    let clean = |name: &str| String::from_utf8(com_clean_up_path(name.as_bytes())).unwrap();
    assert_eq!(clean("models\\a\\..\\b.mdl"), "models/a/b.mdl");
    assert_eq!(clean("..\\x"), "x");
    assert_eq!(clean("//a/../../b"), "a/b");
    assert_eq!(clean("a/b"), "a/b");
    assert_eq!(clean("///"), "");
}

/// A zip with `name` a link to `target`, and the file `real/file.txt`.
fn linked(name: &str, target: &str) -> Vec<u8> {
    const FILE_ATTRIBUTES: usize = 38;
    let mut bytes = zip(
        &[(name, target.as_bytes()), ("real/file.txt", b"found")],
        false,
    );
    let central = bytes
        .windows(4)
        .position(|four| four == [b'P', b'K', 1, 2])
        .unwrap();
    bytes[central + 5] = 3;
    let mode = 0xA1FF_0000_u32.to_le_bytes();
    bytes[central + FILE_ATTRIBUTES..][..4].copy_from_slice(&mode);
    bytes
}

// spec FS-9.4: a link in a zip leads to another file, from its folder or from the top.
#[test]
fn links_are_followed() {
    let through = |name: &str, target: &str| {
        let host = quake().file("q/mod/l.pk3", &linked(name, target));
        text(&play(host, &["-game", "mod"]), name)
    };
    for (name, target) in [
        ("link.txt", "real/file.txt"),
        ("a/b/link.txt", "../../real\\file.txt"),
        ("a/link.txt", "/real/file.txt"),
        ("real/link.txt", "file.txt"),
    ] {
        assert_eq!(through(name, target).as_deref(), Some("found"), "{target}");
    }
    assert_eq!(
        through("link.txt", "../real/file.txt"),
        None,
        "above the top"
    );
    assert_eq!(through("link.txt", "nowhere.txt"), None);
    let itself = through("link.txt", "link.txt");
    assert_eq!(itself.as_deref(), Some("link.txt"), "the text of the link");
    let chain = ["a", "b", "c", "d", "e"]
        .windows(2)
        .fold(quake(), |host, pair| {
            let pack = format!("q/mod/{}.pk3", pair[0]);
            host.file(&pack, &linked(pair[0], pair[1]))
        });
    let last = |target: &str| {
        let host = chain.clone().file("q/mod/e.pk3", &linked("e", target));
        text(&play(host, &["-game", "mod"]), "a")
    };
    let fifth = last("real/file.txt");
    assert_eq!(fifth.as_deref(), Some("real/file.txt"), "the fifth link");
    let long = "x".repeat(128);
    assert_eq!(
        through("link.txt", &long),
        Some(long),
        "too long to be a link"
    );
}

// spec FS-9.5: depth counts the folders gone through, and packs are as deep as their folder.
#[test]
fn depth_counts_folders() {
    let host = quake().file("q/fte/f.txt", b"").file("q/qw/w.txt", b"");
    let vfs = play(host, &["-game", "mod"]);
    let both = |name: &str| {
        let depth = |base| vfs.depth(name.as_bytes(), base);
        (depth(BaseFolders::Counted), depth(BaseFolders::Level))
    };
    assert_eq!(both("c.txt"), (Some(1), Some(1)));
    assert_eq!(both("f.txt"), (Some(2), Some(2)));
    assert_eq!(both("w.txt"), (Some(3), Some(2)));
    assert_eq!(both("a.txt"), (Some(4), Some(2)));
    assert_eq!(both("nothing"), (None, None));
}

// spec FTEBI-12.4: a file in a zip has the time that it was written, and one in a pak has none
#[test]
fn a_zip_tells_when_a_file_was_written() {
    let host = quake().file("q/mod/z.pk3", &zip(&[("zipped.txt", b"")], false));
    let vfs = play(host, &["-game", "mod"]);
    let written = |name: &str| {
        let file = vfs.find(name.as_bytes()).unwrap();
        match (&vfs.elements()[file.element()], file.location()) {
            (Element::Archive(archive), Location::Entry(number)) => archive.written(*number),
            _ => panic!("{name} is in no pack"),
        }
    };
    assert!(written("zipped.txt").is_some());
    assert_eq!(written("a.txt"), None);
}

// spec BSP-18.4: a folder's packs have its path id.
#[test]
fn packs_share_their_folders_path_id() {
    let vfs = play(quake(), &["-game", "mod"]);
    let id1 = PathId::FIRST;
    let fte = id1.next().next();
    assert_eq!(vfs.path_ids(), [fte.next(), fte, id1.next(), id1, id1, id1]);
}

// spec FS-7.7: the full game is the one with `gfx/pop.lmp`, whatever it holds.
#[test]
fn the_edition_is_told_by_pop() {
    let vfs = play(quake(), &[]);
    assert_eq!(vfs.edition(), GameEdition::Quake(Registration::Shareware));
    let vfs = play(quake().file("q/id1/gfx/pop.lmp", b"x"), &[]);
    assert_eq!(vfs.edition(), GameEdition::Quake(Registration::Registered));
    let hexen2 = |more: &str| {
        MemFs::default()
            .file("q/data1/pak0.pak", &pak(&[]))
            .file(more, b"")
    };
    let vfs = play(hexen2("q/data1/x"), &[]);
    assert_eq!(vfs.edition().settings()[0], ("registered", "0"));
    assert_eq!(vfs.edition().mission_pack(), MissionPack::Absent);
    let vfs = play(
        hexen2("q/portals/hexen.rc").file("q/data1/gfx/pop.lmp", b""),
        &[],
    );
    assert_eq!(vfs.edition().settings()[0], ("registered", "1"));
    assert_eq!(vfs.edition().mission_pack(), MissionPack::Present);
}

// spec FS-8.8: a base folder of `*` is the packs of the base directory, without its files.
#[test]
fn a_star_is_the_base_directorys_packs() {
    let host = quake()
        .file("q/default.fmf", b"game x\nbasegame *\nbasegame id1")
        .file("q/whole.pk3", &zip(&[("w.txt", b"w")], false))
        .file("q/loose.txt", b"");
    let vfs = play(host, &[]);
    assert_eq!(names(&vfs).last(), Some(&"q/whole.pk3"));
    assert_eq!(text(&vfs, "w.txt").as_deref(), Some("w"));
    assert_eq!(text(&vfs, "loose.txt"), None);
}

// spec FS-7.8: a base directory of a game that has no QuakeC tells nothing.
#[test]
fn a_game_without_quakec_is_not_known() {
    let vfs = play(MemFs::default().file("q/baseq2/pak0.pak", &pak(&[])), &[]);
    assert_eq!(names(&vfs), [""; 0]);
    assert_eq!(
        play(quake(), &["-quake3"]).fteqw_game().unwrap().title(),
        "Quake"
    );
}

/// The program that FTE's server runs on `map`, playing `game` with the mod `mod` in a folder with
/// `files`, and with `sv_progs` naming `named`.
fn program(files: &[(&str, &str)], game: Game, map: &str, named: Option<&str>) -> String {
    let quake = MemFs::default().file("q/id1/pak0.pak", &pak(&[]));
    let host = files.iter().fold(quake, |host, (name, text)| {
        host.file(&format!("q/{name}"), text.as_bytes())
    });
    let profile = GameProfile::new(game, Engine::Fteqw).unwrap();
    let vfs = Vfs::for_profile(host, profile, &["-game", "mod"], "q", None).unwrap();
    vfs.server_progs(profile, map, named)
}

// spec FTEBI-53.6: the nearer of the two programs runs, and of two as near the game's own.
#[test]
fn the_nearer_program_runs() {
    let quakes = [("qw/qwprogs.dat", ""), ("mod/progs.dat", "")];
    let quake_worlds = [("id1/progs.dat", ""), ("mod/qwprogs.dat", "")];
    let both = [("mod/progs.dat", ""), ("mod/qwprogs.dat", "")];
    for game in [Game::Quake, Game::QuakeWorld] {
        assert_eq!(program(&quakes, game, "start", None), "progs.dat");
        assert_eq!(program(&quake_worlds, game, "start", None), "qwprogs.dat");
        assert_eq!(program(&[], game, "start", None), "progs.dat");
    }
    assert_eq!(program(&both, Game::Quake, "start", None), "progs.dat");
    let own = program(&both, Game::QuakeWorld, "start", None);
    assert_eq!(own, "qwprogs.dat");
}

// spec FTEBI-53.6: `maplist.txt` gives a map its program, when it is as near as the usual one.
#[test]
fn a_list_gives_maps_their_programs() {
    let list = "2\nDemo1 one.dat\nstart two.dat\n";
    let programs = [
        ("id1/maplist.txt", list),
        ("id1/progs.dat", ""),
        ("id1/one.dat", ""),
        ("id1/two.dat", ""),
    ];
    let run = |files: &[(&str, &str)], map| program(files, Game::Quake, map, None);
    assert_eq!(run(&programs, "demo1"), "one.dat");
    assert_eq!(run(&programs, "start"), "two.dat");
    assert_eq!(run(&programs, "other"), "progs.dat");
    let nearer = [&programs[..], &[("mod/progs.dat", "")]].concat();
    assert_eq!(run(&nearer, "start"), "progs.dat");
}

// spec FTEBI-53.6: the setting `sv_progs` comes first, and a file that is missing gives way.
#[test]
fn a_setting_names_the_program() {
    let files = [
        ("id1/progs.dat", ""),
        ("id1/mine.dat", ""),
        ("id1/sub.d/mine.dat", ""),
    ];
    let named = |name: &str| program(&files, Game::Quake, "start", Some(name));
    assert_eq!(named("mine"), "mine.dat");
    assert_eq!(named("mine.dat"), "mine.dat");
    assert_eq!(named("sub.d/mine"), "sub.d/mine.dat");
    assert_eq!(named("missing"), "progs.dat");
    assert_eq!(named(""), "progs.dat");
    let only = [("id1/qwprogs.dat", "")];
    let missing = program(&only, Game::Quake, "start", Some("missing"));
    assert_eq!(missing, "qwprogs.dat");
}

// spec FTEBI-53.6: a name that starts with `*`, or that has 64 bytes or more, is passed over.
#[test]
fn some_names_are_no_programs() {
    let (longest, too_long) = ("m".repeat(63), "m".repeat(64));
    let files = [
        ("id1/progs.dat".to_owned(), ""),
        ("id1/*mine.dat".to_owned(), ""),
        (format!("id1/{longest}.dat"), ""),
        (format!("id1/{too_long}.dat"), ""),
    ];
    let files = files.each_ref().map(|(name, text)| (name.as_str(), *text));
    let named = |name: &str| program(&files, Game::Quake, "start", Some(name));
    assert_eq!(named("*mine"), "progs.dat");
    assert_eq!(named(&longest), format!("{longest}.dat"));
    assert_eq!(named(&too_long), "progs.dat");
}

// spec FS-9.3: a folder or a pack that is not on the search path can be read on its own.
#[test]
fn another_package_is_read_alone() {
    let host = quake()
        .file("q/other/d.txt", b"d")
        .file("q/other/sub/e.txt", b"e")
        .file("q/other/more.pak", &pak(&[("f.txt", "f")]));
    let vfs = play(host, &[]);
    let listed = |package: &str| {
        let other = vfs.other_package(package)?;
        let files = other.files_and_folders().into_iter();
        let named = files.map(|file| String::from_utf8(file.name().to_vec()).unwrap());
        Some(named.collect::<Vec<_>>())
    };
    let folder = ["d.txt", "more.pak", "sub/", "sub/e.txt"].map(str::to_owned);
    assert_eq!(listed("other").unwrap(), folder);
    assert_eq!(listed("other/more.pak").unwrap(), ["f.txt"]);
    let other = vfs.other_package("other/more.pak").unwrap();
    assert_eq!(text(&other, "f.txt").as_deref(), Some("f"));
    for missing in ["none", "other/none.pak", "other/d.txt", "../q/other", ""] {
        assert_eq!(listed(missing), None, "{missing}");
    }
}

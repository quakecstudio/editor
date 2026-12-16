// SPDX-License-Identifier: GPL-3.0-or-later

//! Finding and checking Hexen II installs (H2-9) on stand-in trees.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use std::path::{Path, PathBuf};

use qs_paths::Platform;
use qs_vfs::Hexen2Edition;

use super::{EditionPaks, H2_EDITIONS};
use crate::fixtures::{MemFs, MemRegistry, env, known, pak};
use crate::{
    Edition, FS_KNOWN_FILES, Finder, GOG_HEXEN2_ID, Install, Release, STEAM_HEXEN2_APP_ID, Source,
    Title,
};

fn p(path: &str) -> PathBuf {
    PathBuf::from(path)
}

fn finder<'a>(
    fs: &'a MemFs,
    registry: &'a MemRegistry,
    platform: Platform,
) -> Finder<'a, MemFs, MemRegistry> {
    Finder::new(fs, registry, platform, env(platform)).with_title(Title::Hexen2)
}

fn examine(fs: &MemFs, folder: &str) -> Option<Install> {
    finder(fs, &MemRegistry::default(), Platform::MacOs).examine(Path::new(folder))
}

fn find(fs: &MemFs, registry: &MemRegistry, platform: Platform) -> Vec<Install> {
    finder(fs, registry, platform).find()
}

fn game_dirs(install: &Install) -> Vec<(String, PathBuf)> {
    install
        .original
        .as_ref()
        .unwrap()
        .game_dirs
        .iter()
        .map(|dir| (dir.name.clone(), dir.pak0.clone().unwrap()))
        .collect()
}

/// A Hexen II tree: the GOG layout, with the mission pack.
fn hexen2(base: &str) -> MemFs {
    MemFs::default().paks(
        base,
        &["Data1/PAK0.PAK", "Data1/pak1.pak", "portals/pak3.pak"],
    )
}

fn manifest(installdir: &str) -> Vec<u8> {
    format!("\"AppState\"\n{{\n\t\"appid\"\t\t\"9060\"\n\t\"installdir\"\t\t\"{installdir}\"\n}}\n")
        .into_bytes()
}

// spec H2-9.1: data1 holding pak0.pak makes a base, in any case; a game directory holds any
// of pak0.pak to pak9.pak, its first named; no rerelease is looked for
#[test]
fn a_hexen2_base_is_data1_and_its_game_directories() {
    let fs = hexen2("/g/h2")
        .paks("/g/h2/rerelease", &["data1/pak0.pak"])
        .file("/g/h2/rerelease/QuakeEX.kpf", b"PK")
        .paks("/g/h2/mod", &["pak7.pak", "pak2.pak"])
        .paks("/g/h2/empty", &["pak10.pak"]);
    let install = examine(&fs, "/g/h2").unwrap();
    assert_eq!(install.title, Title::Hexen2);
    assert_eq!(install.source, Source::Folder);
    assert!(install.rerelease.is_none());
    let base = install.original.as_ref().unwrap();
    assert_eq!(base.id1, p("/g/h2/Data1"));
    assert_eq!(base.pak0, p("/g/h2/Data1/PAK0.PAK"));
    assert_eq!(base.pak1, Some(p("/g/h2/Data1/pak1.pak")));
    // rerelease holds no pak itself, and pak10.pak is none of Hexen II's.
    assert_eq!(
        game_dirs(&install),
        [
            ("mod".to_owned(), p("/g/h2/mod/pak2.pak")),
            ("portals".to_owned(), p("/g/h2/portals/pak3.pak")),
        ]
    );
    // Quake's finder sees no game there, and Hexen II's none in a Quake install.
    let registry = MemRegistry::default();
    let quake = Finder::new(&fs, &registry, Platform::MacOs, env(Platform::MacOs));
    assert_eq!(quake.examine(Path::new("/g/h2")), None);
    let id1 = MemFs::default().paks("/g/q", &["id1/pak0.pak"]);
    assert_eq!(examine(&id1, "/g/q"), None);
}

// spec H2-9.1: innoextract's app folder, a steamcmd download of app 9060, and a game
// directory chosen in place of its base are accepted
#[test]
fn chosen_folders_are_accepted_as_for_quake() {
    let inno = hexen2("/d/gog/app").dir("/d/gog/tmp");
    let install = examine(&inno, "/d/gog").unwrap();
    assert_eq!(install.source, Source::Innoextract);
    assert_eq!(install.original.unwrap().path, p("/d/gog/app"));
    let steamcmd = hexen2("/d/h2").file(
        format!("/d/h2/steamapps/appmanifest_{STEAM_HEXEN2_APP_ID}.acf"),
        &manifest("Hexen 2"),
    );
    assert_eq!(
        examine(&steamcmd, "/d/h2").unwrap().source,
        Source::Steamcmd
    );
    let quake_manifest = hexen2("/d/h2").file("/d/h2/steamapps/appmanifest_2310.acf", b"");
    assert_eq!(
        examine(&quake_manifest, "/d/h2").unwrap().source,
        Source::Folder
    );
    // portals holds only pak3.pak, and still finds its install.
    let fs = hexen2("/g/h2");
    let install = examine(&fs, "/g/h2/portals").unwrap();
    assert_eq!(install.root, p("/g/h2"));
}

// spec H2-9.2: Steam's app 9060 in steamapps/common/<installdir> from its manifest, and no
// folder without one
#[test]
fn steam_s_hexen2_needs_its_manifest() {
    assert_eq!(STEAM_HEXEN2_APP_ID, 9060);
    let steam = p("/home/q/.local/share/Steam");
    let fs = hexen2("/home/q/.local/share/Steam/steamapps/common/Hexen 2").file(
        steam.join(format!("steamapps/appmanifest_{STEAM_HEXEN2_APP_ID}.acf")),
        &manifest("Hexen 2"),
    );
    let installs = find(&fs, &MemRegistry::default(), Platform::Linux);
    assert_eq!(installs.len(), 1, "{installs:#?}");
    assert_eq!(installs[0].source, Source::Steam);
    assert_eq!(installs[0].root, steam.join("steamapps/common/Hexen 2"));
    let unlisted = hexen2("/home/q/.local/share/Steam/steamapps/common/Hexen 2");
    assert_eq!(
        find(&unlisted, &MemRegistry::default(), Platform::Linux),
        []
    );
    // Quake's manifest names no Hexen II folder.
    let quake = hexen2("/home/q/.local/share/Steam/steamapps/common/Hexen 2").file(
        steam.join("steamapps/appmanifest_2310.acf"),
        &manifest("Hexen 2"),
    );
    assert_eq!(find(&quake, &MemRegistry::default(), Platform::Linux), []);
}

// spec H2-9.2: GOG's product 1798886022 from the registry, a library's info file and Heroic
#[test]
fn gog_s_hexen2_is_its_product() {
    assert_eq!(GOG_HEXEN2_ID, "1798886022");
    let key = r"HKEY_LOCAL_MACHINE\SOFTWARE\WOW6432Node\GOG.com\Games";
    let registry = MemRegistry::default()
        .with(
            &format!(r"{key}\{GOG_HEXEN2_ID}"),
            "path",
            "D:/GOG Games/Hexen II/",
        )
        .with(&format!(r"{key}\1435828198"), "path", "D:/GOG Games/Quake");
    let fs = hexen2("D:/GOG Games/Hexen II").paks("D:/GOG Games/Quake", &["data1/pak0.pak"]);
    let installs = find(&fs, &registry, Platform::Windows);
    let roots: Vec<_> = installs
        .iter()
        .map(|i| (i.source, i.root.clone()))
        .collect();
    assert_eq!(roots, [(Source::Gog, p("D:/GOG Games/Hexen II"))]);

    let stores = env(Platform::Windows);
    let galaxy = stores.gog_libraries()[0].clone();
    let fs = hexen2(galaxy.join("Hexen II").to_str().unwrap())
        .file(
            galaxy.join(format!("Hexen II/goggame-{GOG_HEXEN2_ID}.info")),
            b"{}",
        )
        .paks(galaxy.join("Other"), &["data1/pak0.pak"]);
    let installs = find(&fs, &MemRegistry::default(), Platform::Windows);
    assert_eq!(installs.len(), 1, "{installs:#?}");
    assert_eq!(installs[0].root, galaxy.join("Hexen II"));

    let json = format!(
        r#"{{"installed": [{{"appName": "{GOG_HEXEN2_ID}", "install_path": "/home/q/Games/Heroic/Hexen II"}}, {{"appName": "1435828198", "install_path": "/home/q/Games/Heroic/Other"}}]}}"#
    );
    let fs = hexen2("/home/q/Games/Heroic/Hexen II")
        .paks("/home/q/Games/Heroic/Other", &["data1/pak0.pak"])
        .file(
            "/home/q/.config/heroic/gog_store/installed.json",
            json.as_bytes(),
        );
    let installs = find(&fs, &MemRegistry::default(), Platform::Linux);
    let roots: Vec<_> = installs
        .iter()
        .map(|i| (i.source, i.root.clone()))
        .collect();
    assert_eq!(
        roots,
        [(Source::Heroic, p("/home/q/Games/Heroic/Hexen II"))]
    );
}

// spec H2-9.3: Raven's rows, the 1.11 paks those of the GOG install, and each edition's
// paks among them
#[test]
fn raven_s_rows_are_known_files() {
    let rows: Vec<_> = FS_KNOWN_FILES
        .iter()
        .filter(|row| row.release == Release::Hexen2)
        .collect();
    assert_eq!(rows.len(), 14);
    let find = |name: &str, size: u64| {
        rows.iter()
            .find(|row| row.game_dir == "data1" && row.name == name && row.size == size)
            .unwrap()
            .md5
    };
    assert_eq!(
        find("pak0.pak", 22_704_056),
        "c9675191e75dd25a3b9ed81ee7e05eff"
    );
    assert_eq!(
        find("pak1.pak", 75_601_170),
        "c2ac5b0640773eed9ebe1cda2eca2ad0"
    );
    for paks in H2_EDITIONS {
        let wanted = [Some(paks.pak0), paks.pak1, paks.pak2];
        for md5 in wanted.into_iter().flatten() {
            assert!(rows.iter().any(|row| row.md5 == md5), "{paks:?}");
        }
    }
}

// spec H2-9.4: the 1.11 pak0 and pak1 make the registered game, the OEM pak0 and pak2 the
// OEM game, the demo's pak0 the demo; each pak is identified, and nothing is missing
#[test]
fn checking_reports_the_edition_the_paks_make() {
    let fs = MemFs::default().paks(
        "/g/h2",
        &[
            "data1/pak0.pak",
            "data1/pak1.pak",
            "data1/PAK2.PAK",
            "portals/pak3.pak",
        ],
    );
    let install = examine(&fs, "/g/h2").unwrap();
    let row = |path: &str, name: &'static str| known("data1", name, Release::Hexen2, &pak(path));
    let pak0 = row("data1/pak0.pak", "pak0.pak");
    let pak1 = row("data1/pak1.pak", "pak1.pak");
    let pak2 = row("data1/PAK2.PAK", "pak2.pak");
    let table = [pak0, pak1, pak2];
    let editions = |pak0: &'static str, pak1, pak2| {
        [EditionPaks {
            edition: Hexen2Edition::Oem,
            pak0,
            pak1,
            pak2,
        }]
    };
    let check = |editions: &[EditionPaks]| install.validate_hexen2(&fs, &table, editions);
    let all = check(&editions(pak0.md5, Some(pak1.md5), Some(pak2.md5)));
    assert_eq!(all.editions, [Edition::Hexen2(Hexen2Edition::Oem)]);
    assert!(all.missing.is_empty());
    let checked: Vec<_> = all.files.iter().map(|file| file.path.clone()).collect();
    assert_eq!(
        checked,
        [
            p("/g/h2/data1/pak0.pak"),
            p("/g/h2/data1/pak1.pak"),
            p("/g/h2/data1/PAK2.PAK"),
            p("/g/h2/portals/pak3.pak"),
        ]
    );
    // A pak that is not the one an edition needs, or a pak0 it is not, makes no edition.
    assert!(
        check(&editions(pak0.md5, Some(pak2.md5), None))
            .editions
            .is_empty()
    );
    assert!(
        check(&editions(pak0.md5, None, Some(pak1.md5)))
            .editions
            .is_empty()
    );
    assert!(check(&editions(pak1.md5, None, None)).editions.is_empty());
    // The first edition the paks make is the one reported.
    let first = [
        editions(pak1.md5, None, None)[0],
        EditionPaks {
            edition: Hexen2Edition::Demo,
            ..editions(pak0.md5, None, None)[0]
        },
        editions(pak0.md5, None, None)[0],
    ];
    assert_eq!(
        check(&first).editions,
        [Edition::Hexen2(Hexen2Edition::Demo)]
    );
    // The real table makes nothing of stand-ins; the install's own check uses it.
    assert!(install.validate(&fs).editions.is_empty());
}

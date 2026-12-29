// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use std::io::Cursor;
use std::path::{Path, PathBuf};

use qc_project::FsLoader;
use qs_commands::{Registry, Session};
use qs_vfs::zip::Zip;
use serde_json::json;

use super::{ExportError, ExportParams, Exported, PROJECT_EXPORT};
use crate::games::GameName;
use crate::map::compile::tests::Context;
use crate::{Config, Preview, PreviewConfig, Workbench, register, register_preview};

/// A project on disk to export: what it holds beyond its program.
struct ProjectSpec {
    /// Its QuakeC, compiled into progs.dat.
    world: &'static str,
    /// Files under the project, by path, with their bytes.
    files: Vec<(&'static str, Vec<u8>)>,
}

impl Default for ProjectSpec {
    fn default() -> Self {
        Self {
            world: "void() worldspawn = {};\n",
            files: vec![
                ("maps/start.bsp", b"BSP2 start".to_vec()),
                ("maps/start.map", b"// a map source".to_vec()),
                ("sound/misc/hit.wav", b"RIFF hit".to_vec()),
                ("progs/ogre.mdl", b"IDPO ogre".to_vec()),
                ("COPYING", b"GPL text".to_vec()),
                (
                    "ATTRIBUTION.md",
                    b"- maps/start.bsp: mine\n- hit.wav: mine\n".to_vec(),
                ),
                ("notes.txt", b"not shipped".to_vec()),
            ],
        }
    }
}

/// A fresh project for test `name` as `spec` says; its directory, which names the mod.
fn project(name: &str, spec: &ProjectSpec) -> PathBuf {
    let root = std::env::temp_dir()
        .join(format!("qs-export-{name}-{}", std::process::id()))
        .join(format!("{name}mod"));
    let _gone = std::fs::remove_dir_all(root.parent().unwrap());
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("progs.src"), "progs.dat\nworld.qc\n").unwrap();
    std::fs::write(root.join("world.qc"), spec.world).unwrap();
    for (path, bytes) in &spec.files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    root
}

// No spec statement: P4-28, QA-15: the export says which game the mod needs: the rerelease
// for a project whose target is the rerelease, by its engine's id
#[test]
fn a_rerelease_project_needs_the_rerelease() {
    let root = project(
        "rerelease",
        &ProjectSpec {
            files: vec![(
                "quakec.toml",
                b"[project]\nname = \"m\"\ndialect = \"fteqcc\"\ntarget = \"rerelease\"\n\n\
                  [[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n"
                    .to_vec(),
            )],
            ..ProjectSpec::default()
        },
    );
    let exported = export(&root, &ExportParams::default()).unwrap();
    assert_eq!(exported.game, GameName::QuakeRerelease);
}

// spec PRJ-2.13: the export of a mod built on an add-on says it needs the add-on and how an
// engine is started with both: each -game in turn, and a mission pack's own option
#[test]
fn a_mod_built_on_an_add_on_says_how_to_start_it() {
    for (base, with_option) in [("mg3", false), ("Hipnotic", true), ("rogue", true)] {
        let manifest = format!(
            "[project]\nname = \"m\"\nbase = \"{base}\"\ndialect = \"fteqcc\"\n\
             target = \"rerelease\"\n\n[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n"
        );
        let root = project(
            "addon",
            &ProjectSpec {
                files: vec![("quakec.toml", manifest.into_bytes())],
                ..ProjectSpec::default()
            },
        );
        let exported = export(&root, &ExportParams::default()).unwrap();
        let zip = std::fs::read(&exported.path).unwrap();
        let readme = String::from_utf8(member(&zip, "addonmod/README.txt").unwrap()).unwrap();
        for part in [
            format!("Quake's 2021 rerelease (Quake Enhanced) and its add-on {base}."),
            format!("the folder of your Quake install that holds {base},"),
            format!("ironwail -game {base} -game addonmod\n"),
        ] {
            assert!(readme.contains(&part), "{part} in {readme}");
        }
        let option = format!("quakespasm -{} -game addonmod\n", base.to_ascii_lowercase());
        assert_eq!(readme.contains(&option), with_option, "{readme}");
        assert!(!readme.contains("vkquake"), "{readme}");
    }
    // A mod on the game alone is started as before.
    let plain = project("noaddon", &ProjectSpec::default());
    let exported = export(&plain, &ExportParams::default()).unwrap();
    let zip = std::fs::read(&exported.path).unwrap();
    let readme = String::from_utf8(member(&zip, "noaddonmod/README.txt").unwrap()).unwrap();
    assert!(readme.contains("quakespasm -game noaddonmod") && !readme.contains("add-on"));
}

fn export(root: &Path, params: &ExportParams) -> Result<Exported, ExportError> {
    let mut workbench = Workbench::new(FsLoader, Config::default());
    workbench
        .open_project(root)
        .map_err(ExportError::Workbench)?;
    workbench.export(params, &crate::Installs::default())
}

fn member(zip: &[u8], name: &str) -> Option<Vec<u8>> {
    Zip::open(Cursor::new(zip.to_vec()))
        .unwrap()
        .read(name)
        .unwrap()
}

// No spec statement: P4-28, QA-15: the zip holds the mod folder: its program, its own assets
// (no map source, nothing outside the asset folders), its notices and a README saying the game
// it needs and how to install it; an asset the attribution file does not name is listed
#[test]
fn an_export_holds_the_mod_folder() {
    let root = project("plain", &ProjectSpec::default());
    let exported = export(&root, &ExportParams::default()).unwrap();
    assert_eq!(exported.path, root.join("build/plainmod.zip"));
    assert_eq!(exported.mod_name, "plainmod");
    assert_eq!(exported.game, GameName::Quake);
    assert_eq!(
        exported.files,
        [
            "plainmod/ATTRIBUTION.md",
            "plainmod/COPYING",
            "plainmod/README.txt",
            "plainmod/maps/start.bsp",
            "plainmod/progs.dat",
            "plainmod/progs/ogre.mdl",
            "plainmod/sound/misc/hit.wav",
        ]
    );
    assert_eq!(exported.unknown_license, ["progs/ogre.mdl"]);
    let zip = std::fs::read(&exported.path).unwrap();
    assert_eq!(
        member(&zip, "plainmod/progs.dat").unwrap(),
        std::fs::read(root.join("build/plainmod/progs.dat")).unwrap()
    );
    let readme = String::from_utf8(member(&zip, "plainmod/README.txt").unwrap()).unwrap();
    for part in [
        "It needs the original Quake (1996)",
        "quakespasm -game plainmod",
        "does not include any of id Software's game data",
        "plainmod/maps/start.bsp",
        "ATTRIBUTION.md, COPYING",
    ] {
        assert!(readme.contains(part), "{part} in {readme}");
    }
}

// No spec statement: L-158: an export ships a compiled map with its light and entity files,
// never what a compile or an autosave leaves beside it: portal, leak and log files, backups
#[test]
fn an_export_leaves_out_compile_by_products() {
    let mut spec = ProjectSpec::default();
    for (path, bytes) in [
        ("maps/start.lit", b"QLIT".as_slice()),
        ("maps/start.ent", b"{}"),
        ("maps/start.prt", b"PRT1"),
        ("maps/start.pts", b"0 0 0"),
        ("maps/start.lin", b"0 0 0"),
        ("maps/start.log", b"qbsp"),
        ("maps/autosave/start.1.map", b"{}"),
    ] {
        spec.files.push((path, bytes.to_vec()));
    }
    let root = project("by-products", &spec);
    let exported = export(&root, &ExportParams::default()).unwrap();
    let maps: Vec<&str> = exported
        .files
        .iter()
        .map(String::as_str)
        .filter(|file| file.contains("/maps/"))
        .collect();
    assert_eq!(
        maps,
        [
            "by-productsmod/maps/start.bsp",
            "by-productsmod/maps/start.ent",
            "by-productsmod/maps/start.lit",
        ]
    );
}

// No spec statement: P4-28, the acceptance criterion: exporting twice from the same sources
// gives the same zip, packed or not
#[test]
fn exporting_twice_gives_the_same_zip() {
    let root = project("twice", &ProjectSpec::default());
    for pak in [false, true] {
        let params = ExportParams {
            pak,
            ..ExportParams::default()
        };
        let first = std::fs::read(export(&root, &params).unwrap().path).unwrap();
        let second = std::fs::read(export(&root, &params).unwrap().path).unwrap();
        assert_eq!(first, second, "pak: {pak}");
    }
}

// No spec statement: P4-28, PAK-6: with pak, the assets are one pak0.pak in the mod folder,
// each member as it is in the project
#[test]
fn the_assets_can_be_packed() {
    let root = project("packed", &ProjectSpec::default());
    let params = ExportParams {
        pak: true,
        ..ExportParams::default()
    };
    let exported = export(&root, &params).unwrap();
    assert!(exported.files.contains(&"packedmod/pak0.pak".to_owned()));
    assert!(!exported.files.iter().any(|f| f.ends_with("start.bsp")));
    let zip = std::fs::read(&exported.path).unwrap();
    let pak_bytes = member(&zip, "packedmod/pak0.pak").unwrap();
    let pak = qs_pak::Pak::read(&pak_bytes).unwrap();
    let entry = pak.find(b"maps/start.bsp").unwrap();
    assert_eq!(pak.entry_data(&pak_bytes, entry).unwrap(), b"BSP2 start");
}

// No spec statement: P4-28, LIC-4, id's files are refused wherever the game folder chosen keeps
// its id1: the folder itself chosen (FS-6.7), and innoextract's `app` below the folder chosen
// (FS-6.1)
#[test]
fn id_data_is_refused_wherever_the_install_keeps_id1() {
    for (name, id1, chosen) in [("inside", "id1", "id1"), ("innoextract", "app/id1", "")] {
        let game =
            std::env::temp_dir().join(format!("qs-export-game-{name}-{}", std::process::id()));
        let _gone = std::fs::remove_dir_all(&game);
        std::fs::create_dir_all(game.join(id1)).unwrap();
        let pak =
            qs_pak::write_pak(&[("progs/player.mdl", b"IDPO id's player".as_slice())]).unwrap();
        std::fs::write(game.join(id1).join("pak0.pak"), pak).unwrap();
        let mut spec = ProjectSpec::default();
        spec.files
            .push(("progs/player.mdl", b"IDPO id's player".to_vec()));
        let root = project(&format!("iddata{name}"), &spec);
        let params = ExportParams {
            game: Some(game.join(chosen)),
            ..ExportParams::default()
        };
        let error = export(&root, &params).unwrap_err();
        assert!(
            matches!(error, ExportError::IdData { .. }),
            "{name}: {error}"
        );
    }
}

// No spec statement: P4-28, LIC-4, the acceptance criterion: an export that would include a
// file of the game's id1 PAKs fails with a message naming it, and the zip is not written
#[test]
fn id_data_is_refused() {
    let game = std::env::temp_dir().join(format!("qs-export-game-{}", std::process::id()));
    let _gone = std::fs::remove_dir_all(&game);
    std::fs::create_dir_all(game.join("id1")).unwrap();
    let pak = qs_pak::write_pak(&[("progs/player.mdl", b"IDPO id's player".as_slice())]).unwrap();
    std::fs::write(game.join("id1/pak0.pak"), pak).unwrap();
    let mut spec = ProjectSpec::default();
    spec.files
        .push(("progs/player.mdl", b"IDPO id's player".to_vec()));
    let root = project("iddata", &spec);
    let params = ExportParams {
        game: Some(game),
        ..ExportParams::default()
    };
    let error = export(&root, &params).unwrap_err();
    let message = error.to_string();
    assert!(matches!(error, ExportError::IdData { .. }), "{message}");
    assert!(
        message.contains("player.mdl") && message.contains("progs/player.mdl in"),
        "{message}"
    );
    assert!(message.contains("must never include"), "{message}");
    assert!(!root.join("build/iddatamod.zip").exists());
}

// No spec statement: P4-28, ADR-0008, the acceptance criterion: a project whose build/run/
// links point at an install exports no file reached through them, and no link elsewhere is
// followed
#[cfg(unix)]
#[test]
fn links_are_never_followed() {
    let install = std::env::temp_dir().join(format!("qs-export-install-{}", std::process::id()));
    let _gone = std::fs::remove_dir_all(&install);
    std::fs::create_dir_all(install.join("id1/maps")).unwrap();
    std::fs::write(install.join("id1/maps/e1m1.bsp"), b"id's map").unwrap();
    let root = project("links", &ProjectSpec::default());
    std::fs::create_dir_all(root.join("build/run/original")).unwrap();
    std::os::unix::fs::symlink(install.join("id1"), root.join("build/run/original/id1")).unwrap();
    std::os::unix::fs::symlink(install.join("id1/maps"), root.join("maps/linked")).unwrap();
    let exported = export(&root, &ExportParams::default()).unwrap();
    assert!(
        !exported
            .files
            .iter()
            .any(|f| f.contains("e1m1") || f.contains("run/")),
        "{:?}",
        exported.files
    );
}

// No spec statement: P4-28: a project that does not build exports nothing, naming the module
#[test]
fn a_project_that_does_not_build_is_not_exported() {
    let root = project(
        "broken",
        &ProjectSpec {
            world: "void() worldspawn = { nosuch(); };\n",
            ..ProjectSpec::default()
        },
    );
    let error = export(&root, &ExportParams::default()).unwrap_err();
    assert!(
        matches!(&error, ExportError::NotBuilt(modules) if modules.len() == 1),
        "{error}"
    );
}

/// A session over the project at `root`, open, whose preview plays Quake from `game`.
fn session_over(root: &Path, game: Option<PathBuf>) -> Session<Context> {
    let preview = Preview::new(PreviewConfig {
        host: None,
        app: PathBuf::from("/nowhere/app"),
        game,
        hexen2_game: None,
        extra: Vec::new(),
    });
    let mut registry = Registry::new();
    register(&mut registry).unwrap();
    register_preview(&mut registry).unwrap();
    let mut session = Session::new(
        Context::new(Workbench::new(FsLoader, Config::default()), preview),
        registry,
    );
    session
        .execute("project.open", json!({ "path": root }))
        .unwrap();
    session
}

// No spec statement: P4-28: the command answers what the method does, so the palette, the CLI
// and the agent export the same way
#[test]
fn the_command_exports() {
    let root = project("command", &ProjectSpec::default());
    let mut session = session_over(&root, None);
    let answer = session.execute(PROJECT_EXPORT, json!({})).unwrap();
    assert_eq!(answer["mod_name"], "commandmod");
    assert_eq!(answer["game"], "quake");
    assert!(root.join("build/commandmod.zip").is_file());
}

// spec PRJ-3.14: with no folder named, the command checks the export against the folder Play
// uses for the exported modules' game, so id's files there are refused
#[test]
fn the_command_checks_against_the_folder_play_uses() {
    let game = std::env::temp_dir().join(format!("qs-export-played-{}", std::process::id()));
    let _gone = std::fs::remove_dir_all(&game);
    std::fs::create_dir_all(game.join("id1")).unwrap();
    let pak = qs_pak::write_pak(&[("progs/player.mdl", b"IDPO id's player".as_slice())]).unwrap();
    std::fs::write(game.join("id1/pak0.pak"), pak).unwrap();
    let mut spec = ProjectSpec::default();
    spec.files
        .push(("progs/player.mdl", b"IDPO id's player".to_vec()));
    let root = project("played-folder", &spec);
    let mut session = session_over(&root, Some(game));
    let error = session.execute(PROJECT_EXPORT, json!({})).unwrap_err();
    assert!(error.to_string().contains("progs/player.mdl in"), "{error}");
}

// spec MODF-3.2: the export packs the mod's descript.ion and bindlist.lst beside its programs
// when the project gives them, and neither when it does not
#[test]
fn the_mods_own_files_are_packed_when_given() {
    let manifest = "[project]\nname = \"m\"\ntitle = \"Packed\"\n\n[[module]]\nkind = \"ssqc\"\n\
                    src = \"progs.src\"\n\n[[action]]\nlabel = \"Hook\"\nimpulse = 22\n";
    let root = project(
        "modfiles",
        &ProjectSpec {
            files: vec![("quakec.toml", manifest.as_bytes().to_vec())],
            ..ProjectSpec::default()
        },
    );
    let exported = export(&root, &ExportParams::default()).unwrap();
    let zip = std::fs::read(&exported.path).unwrap();
    assert_eq!(
        member(&zip, "modfilesmod/descript.ion").unwrap(),
        b"Packed\n"
    );
    let bindlist = String::from_utf8(member(&zip, "modfilesmod/bindlist.lst").unwrap()).unwrap();
    assert!(
        bindlist.ends_with("\"impulse 22\" \"Hook\"\n"),
        "{bindlist}"
    );
    let plain = project("nomodfiles", &ProjectSpec::default());
    let exported = export(&plain, &ExportParams::default()).unwrap();
    assert!(
        !exported
            .files
            .iter()
            .any(|file| file.ends_with("descript.ion") || file.ends_with("bindlist.lst")),
        "{:?}",
        exported.files
    );
}

// spec PRJ-3.15: the export of a Hexen II project says it needs Hexen II, and its README says to
// unzip it beside data1
#[test]
fn a_hexen2_project_needs_hexen2() {
    let root = project(
        "hexen2",
        &ProjectSpec {
            files: vec![(
                "quakec.toml",
                b"[project]\ngame = \"hexen2\"\n\n[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n"
                    .to_vec(),
            )],
            ..ProjectSpec::default()
        },
    );
    let exported = export(&root, &ExportParams::default()).unwrap();
    assert_eq!(exported.game, GameName::Hexen2);
    let zip = std::fs::read(&exported.path).unwrap();
    let readme = String::from_utf8(member(&zip, "hexen2mod/README.txt").unwrap()).unwrap();
    assert!(
        readme.contains("A Hexen II mod, made with QuakeC Studio."),
        "{readme}"
    );
    assert!(
        readme.contains("It needs Hexen II: data1/pak0.pak and data1/pak1.pak."),
        "{readme}"
    );
    assert!(
        readme.contains("any of Raven Software's game data"),
        "{readme}"
    );
    assert!(readme.contains("hexen2mod sits beside data1"), "{readme}");
    assert!(!readme.contains("id1"), "{readme}");
}

// No spec statement: L-178: a map compiled from the project's own .map, with its light, is the
// author's work, so its license is known; a compiled map with no source in the project is not
#[test]
fn a_map_built_from_the_projects_source_has_a_known_license() {
    let root = project(
        "ownmap",
        &ProjectSpec {
            files: vec![
                ("maps/random7.map", b"// a map source".to_vec()),
                ("maps/random7.bsp", b"BSP2 random7".to_vec()),
                ("maps/random7.lit", b"QLIT".to_vec()),
                ("maps/found.bsp", b"BSP2 found".to_vec()),
            ],
            ..ProjectSpec::default()
        },
    );
    let exported = export(&root, &ExportParams::default()).unwrap();
    assert!(
        exported
            .files
            .contains(&"ownmapmod/maps/random7.bsp".to_owned()),
        "{:?}",
        exported.files
    );
    assert_eq!(exported.unknown_license, ["maps/found.bsp"]);
}

// spec PRJ-3.11: the zip's folder is the project's mod, the folder Play runs, even when the
// server module writes its program to a folder of its own under build
#[test]
fn the_zip_is_named_after_the_projects_mod() {
    let root = project(
        "ownfolder",
        &ProjectSpec {
            files: vec![(
                "quakec.toml",
                b"[project]\nname = \"m\"\nmod = \"named\"\ntitle = \"Named\"\n\n\
                  [[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\
                  output = \"build/custom/progs.dat\"\n"
                    .to_vec(),
            )],
            ..ProjectSpec::default()
        },
    );
    let exported = export(&root, &ExportParams::default()).unwrap();
    assert_eq!(exported.mod_name, "named");
    assert_eq!(exported.path, root.join("build/named.zip"));
    for member in ["named/progs.dat", "named/descript.ion"] {
        assert!(
            exported.files.contains(&member.to_owned()),
            "{member} in {:?}",
            exported.files
        );
    }
}

// spec PRJ-3.16: of modules building a file of the same name, the export takes the module its
// `module` names, else the one chosen for Play, else the first declared, and says which; a
// module the project does not have is refused
#[test]
fn alternative_builds_export_the_module_played() {
    let manifest = b"[project]\nname = \"m\"\nmod = \"alt\"\n\n\
                     [[module]]\nname = \"lan\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\
                     output = \"build/lan/progs.dat\"\n\n\
                     [[module]]\nname = \"internet\"\nkind = \"ssqc\"\nsrc = \"internet.src\"\n\
                     output = \"build/internet/progs.dat\"\n";
    let root = project(
        "alternatives",
        &ProjectSpec {
            files: vec![
                ("quakec.toml", manifest.to_vec()),
                ("internet.src", b"progs.dat\nworld.qc\nnet.qc\n".to_vec()),
                ("net.qc", b"float net_server;\n".to_vec()),
            ],
            ..ProjectSpec::default()
        },
    );
    let program_in = |exported: &Exported| {
        let zip = std::fs::read(&exported.path).unwrap();
        member(&zip, "alt/progs.dat").unwrap()
    };
    let built = |module: &str| std::fs::read(root.join("build").join(module).join("progs.dat"));
    let first = export(&root, &ExportParams::default()).unwrap();
    assert_eq!(first.modules, ["lan"]);
    assert_eq!(program_in(&first), built("lan").unwrap());
    // Only the module taken was built.
    assert!(built("internet").is_err());
    let named = ExportParams {
        module: Some("internet".to_owned()),
        ..ExportParams::default()
    };
    let named = export(&root, &named).unwrap();
    assert_eq!(named.modules, ["internet"]);
    assert_eq!(program_in(&named), built("internet").unwrap());
    assert_ne!(built("lan").unwrap(), built("internet").unwrap());
    let mut workbench = Workbench::new(FsLoader, Config::default());
    workbench.open_project(&root).unwrap();
    workbench
        .choose_module(Some("internet".to_owned()))
        .unwrap();
    let chosen = workbench
        .export(&ExportParams::default(), &crate::Installs::default())
        .unwrap();
    assert_eq!(chosen.modules, ["internet"]);
    // The parameter wins over the module chosen for Play.
    let over = ExportParams {
        module: Some("lan".to_owned()),
        ..ExportParams::default()
    };
    assert_eq!(
        workbench
            .export(&over, &crate::Installs::default())
            .unwrap()
            .modules,
        ["lan"]
    );
    let unknown = ExportParams {
        module: Some("nope".to_owned()),
        ..ExportParams::default()
    };
    let error = export(&root, &unknown).unwrap_err();
    assert!(
        error.to_string().contains("nope") && error.to_string().contains("internet"),
        "{error}"
    );
}

/// A project of two modules, `lan` from `progs.src` and `other` from `other.src` (which adds
/// `other_qc`), each declared by `lan` and `other`, the rest of their `[[module]]` lines.
fn alternatives(name: &str, lan: &str, other: &str, other_qc: &str) -> PathBuf {
    let manifest = format!(
        "[project]\nname = \"m\"\nmod = \"alt\"\n\n\
         [[module]]\nname = \"lan\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n{lan}\n\
         [[module]]\nname = \"other\"\nkind = \"ssqc\"\nsrc = \"other.src\"\n{other}\n"
    );
    project(
        name,
        &ProjectSpec {
            files: vec![
                ("quakec.toml", manifest.into_bytes()),
                ("other.src", b"progs.dat\nworld.qc\nother.qc\n".to_vec()),
                ("other.qc", other_qc.as_bytes().to_vec()),
            ],
            ..ProjectSpec::default()
        },
    )
}

/// The program `module` of the project at `root` builds alone.
fn built_alone(root: &Path, module: &str) -> Vec<u8> {
    let mut workbench = Workbench::new(FsLoader, Config::default());
    workbench.open_project(root).unwrap();
    let built = workbench.build_only(Some(module)).unwrap();
    std::fs::read(&built[0].output).unwrap()
}

// spec PRJ-3.16: modules writing the same output are built alone, so the program exported is
// the module taken's, not the one built last
#[test]
fn alternatives_writing_one_output_export_the_module_taken() {
    let root = alternatives("oneoutput", "", "", "float net_server;\n");
    let lan = built_alone(&root, "lan");
    let other = built_alone(&root, "other");
    assert_ne!(lan, other);
    let exported = export(&root, &ExportParams::default()).unwrap();
    assert_eq!(exported.modules, ["lan"]);
    let zip = std::fs::read(&exported.path).unwrap();
    assert_eq!(member(&zip, "alt/progs.dat").unwrap(), lan);
}

// spec PRJ-3.16: an alternative left out does not stop the export with its errors; the module
// taken does, and a module the project does not have is refused before anything builds
#[test]
fn an_alternative_left_out_does_not_stop_the_export() {
    let root = alternatives("broken", "", "", "this does not compile\n");
    assert_eq!(
        export(&root, &ExportParams::default()).unwrap().modules,
        ["lan"]
    );
    let other = ExportParams {
        module: Some("other".to_owned()),
        ..ExportParams::default()
    };
    let error = export(&root, &other).unwrap_err();
    assert!(
        matches!(&error, ExportError::NotBuilt(modules) if modules == &["other"]),
        "{error}"
    );
    let unknown = ExportParams {
        module: Some("nope".to_owned()),
        ..ExportParams::default()
    };
    let error = export(&root, &unknown).unwrap_err();
    assert!(
        matches!(
            &error,
            ExportError::Workbench(crate::WorkbenchError::UnknownModule { name, .. }) if name == "nope"
        ),
        "{error}"
    );
}

// spec PRJ-3.16: a module chosen for Play that the project no longer has is passed over, as
// Play passes it over, and the export goes on with the first
#[test]
fn a_play_choice_the_project_lost_is_passed_over() {
    let root = alternatives("lost", "", "", "float net_server;\n");
    let mut workbench = Workbench::new(FsLoader, Config::default());
    workbench.open_project(&root).unwrap();
    workbench.choose_module(Some("other".to_owned())).unwrap();
    let manifest = std::fs::read_to_string(root.join("quakec.toml")).unwrap();
    std::fs::write(
        root.join("quakec.toml"),
        manifest.replace("name = \"other\"", "name = \"renamed\""),
    )
    .unwrap();
    workbench.open_project(&root).unwrap();
    assert_eq!(workbench.module(), Some("other"));
    let exported = workbench
        .export(&ExportParams::default(), &crate::Installs::default())
        .unwrap();
    assert_eq!(exported.modules, ["lan"]);
}

// spec PRJ-3.16: the game the mod needs is the exported modules', not an alternative's left
// out; and the modules are answered in the order declared
#[test]
fn the_game_needed_is_the_exported_modules() {
    let root = alternatives(
        "game",
        "",
        "target = \"rerelease\"\n",
        "float net_server;\n",
    );
    let first = export(&root, &ExportParams::default()).unwrap();
    assert_eq!(first.game, GameName::Quake);
    let other = ExportParams {
        module: Some("other".to_owned()),
        ..ExportParams::default()
    };
    assert_eq!(
        export(&root, &other).unwrap().game,
        GameName::QuakeRerelease
    );
    // L-182: a QuakeWorld build is named QuakeWorld's, not the original game's.
    let root = alternatives("game-qw", "", "game = \"quakeworld\"\n", "");
    let qw = ExportParams {
        module: Some("other".to_owned()),
        ..ExportParams::default()
    };
    let exported = export(&root, &qw).unwrap();
    assert_eq!(exported.game, GameName::QuakeWorld);
    let zip = std::fs::read(&exported.path).unwrap();
    let readme = String::from_utf8(member(&zip, "alt/README.txt").unwrap()).unwrap();
    assert!(readme.contains("A QuakeWorld mod"), "{readme}");
    assert!(
        readme.contains("QuakeWorld, over the original Quake's"),
        "{readme}"
    );
    // A, B and C, of which A and C build progs.dat: C taken comes after B.
    let manifest = "[project]\nname = \"m\"\nmod = \"alt\"\n\n\
                    [[module]]\nname = \"a\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\n\
                    [[module]]\nname = \"b\"\nkind = \"csqc\"\nsrc = \"progs.src\"\n\
                    output = \"build/alt/csprogs.dat\"\n\n\
                    [[module]]\nname = \"c\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n";
    std::fs::write(root.join("quakec.toml"), manifest).unwrap();
    let c = ExportParams {
        module: Some("c".to_owned()),
        ..ExportParams::default()
    };
    assert_eq!(export(&root, &c).unwrap().modules, ["b", "c"]);
}

// spec PRJ-3.18: a program built outside the mod's folder, as `output = "build/progs.dat"` puts
// it, is exported under the name Play plays it by in the mod's folder
#[test]
fn a_program_built_outside_the_mod_folder_exports_as_play_plays_it() {
    let root = project(
        "outside",
        &ProjectSpec {
            files: vec![(
                "quakec.toml",
                b"[project]\nname = \"m\"\n\n[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\
                  output = \"build/progs.dat\"\n"
                    .to_vec(),
            )],
            ..ProjectSpec::default()
        },
    );
    let exported = export(&root, &ExportParams::default()).unwrap();
    assert!(
        exported.files.contains(&"outsidemod/progs.dat".to_owned()),
        "{:?}",
        exported.files
    );
    let zip = std::fs::read(&exported.path).unwrap();
    assert_eq!(
        member(&zip, "outsidemod/progs.dat").unwrap(),
        std::fs::read(root.join("build/progs.dat")).unwrap()
    );
}

// spec PRJ-3.18: only the program Play plays takes the name it is played by; another module's
// program built outside the mod's folder keeps its own name, so neither replaces the other
#[test]
fn only_the_played_program_is_renamed_on_export() {
    let root = project(
        "outside-two",
        &ProjectSpec {
            files: vec![(
                "quakec.toml",
                b"[project]\nname = \"m\"\n\n[[module]]\nname = \"server\"\nkind = \"ssqc\"\n\
                  src = \"progs.src\"\noutput = \"build/server.dat\"\n\n\
                  [[module]]\nname = \"client\"\nkind = \"csqc\"\nsrc = \"progs.src\"\n\
                  output = \"build/csprogs.dat\"\n"
                    .to_vec(),
            )],
            ..ProjectSpec::default()
        },
    );
    let exported = export(&root, &ExportParams::default()).unwrap();
    let programs: Vec<&str> = exported
        .files
        .iter()
        .map(String::as_str)
        .filter(|name| {
            std::path::Path::new(name)
                .extension()
                .is_some_and(|extension| extension == "dat")
        })
        .collect();
    assert_eq!(
        programs,
        ["outside-twomod/csprogs.dat", "outside-twomod/progs.dat"]
    );
    let zip = std::fs::read(&exported.path).unwrap();
    assert_eq!(
        member(&zip, "outside-twomod/progs.dat").unwrap(),
        std::fs::read(root.join("build/server.dat")).unwrap()
    );
    assert_eq!(
        member(&zip, "outside-twomod/csprogs.dat").unwrap(),
        std::fs::read(root.join("build/csprogs.dat")).unwrap()
    );
}

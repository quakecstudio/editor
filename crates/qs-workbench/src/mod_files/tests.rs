// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use qc_ide::ModFiles;
use qc_project::{Action, Binding, FsLoader, Impulse};

use super::{BINDLIST, DESCRIPT_ION, IRONWAIL_REQUIRED, ModFileTexts};
use crate::build::{Gravity, ModuleBuilt};
use crate::{Config, Workbench};

/// An action of `label` bound to `binding`.
fn action(label: &str, binding: Binding) -> Action {
    Action {
        label: label.to_owned(),
        binding,
        line: 1,
    }
}

fn impulse(value: i64) -> Binding {
    Binding::Impulse(Impulse::new(value).unwrap())
}

/// What a project file gives: the ordinary case has a title and two actions.
fn given() -> ModFiles {
    ModFiles {
        folder: None,
        manifest: None,
        title: Some("Copper".to_owned()),
        actions: vec![
            action("Grappling hook", impulse(22)),
            action("Dash", Binding::Command("+dash".to_owned())),
        ],
    }
}

/// The tokens of `line` as `Cmd_TokenizeString` splits a line of quoted words (MODF-2.1).
fn tokens(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = line.trim_start();
    while let Some(after) = rest.strip_prefix('"') {
        let (token, tail) = after.split_once('"').unwrap();
        out.push(token.to_owned());
        rest = tail.trim_start();
    }
    assert!(rest.is_empty(), "only quoted tokens: {line:?}");
    out
}

/// The mod's name as Ironwail's Mods menu reads `descript.ion` (MODF-1.1).
fn ironwail_name(text: &str) -> Option<String> {
    let name = text.trim_start().split('\n').next().unwrap_or_default();
    (!name.is_empty()).then(|| name.to_owned())
}

/// The entries `(command, label)` of a `bindlist.lst`, each line with a command (MODF-2.1).
fn entries(text: &str) -> Vec<(String, String)> {
    text.lines()
        .map(tokens)
        .filter(|tokens| tokens.first().is_some_and(|command| !command.is_empty()))
        .map(|tokens| {
            (
                tokens[0].clone(),
                tokens.get(1).cloned().unwrap_or_default(),
            )
        })
        .collect()
}

/// QSS's key list from a `bindlist.lst`: the file's entries, in order (MODF-2.2).
fn qss_list(text: &str) -> Vec<(String, String)> {
    entries(text)
}

/// The entries Ironwail adds from a `bindlist.lst`, none when the file lacks a required entry
/// (MODF-2.3); separators, deprecated entries and its own movement entries left out.
fn ironwail_added(text: &str) -> Option<Vec<(String, String)>> {
    let found = entries(text);
    let every_required = IRONWAIL_REQUIRED
        .iter()
        .all(|(command, _)| found.iter().any(|(c, _)| c == command));
    every_required.then(|| {
        found
            .into_iter()
            .filter(|(command, _)| {
                command != "-"
                    && !["+klook", "+mlook"].contains(&command.as_str())
                    && !IRONWAIL_REQUIRED.iter().any(|(c, _)| c == command)
            })
            .collect()
    })
}

// spec MODF-1.2: descript.ion is the title and a newline, and none without a title
#[test]
fn descript_ion_is_the_title() {
    let files = given();
    assert_eq!(ModFileTexts(&files).descript().unwrap(), "Copper\n");
    let untitled = ModFiles {
        title: None,
        ..given()
    };
    assert_eq!(ModFileTexts(&untitled).descript(), None);
}

// spec MODF-2.4: bindlist.lst is Ironwail's required entries, QSS's kept ones, a separator and
// the actions, a line each; none without an action
#[test]
fn bindlist_lst_lists_the_required_entries_then_the_actions() {
    let files = given();
    let text = ModFileTexts(&files).bindlist().unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 16 + 3 + 1 + 2);
    assert_eq!(lines[0], "\"+forward\" \"Move forward\"");
    assert_eq!(lines[15], "\"+voip\" \"Voice chat\"");
    assert_eq!(lines[16], "\"+attack\" \"Attack\"");
    assert_eq!(lines[18], "\"impulse 12\" \"Previous weapon\"");
    assert_eq!(lines[19], "\"-\" \"\"");
    assert_eq!(lines[20], "\"impulse 22\" \"Grappling hook\"");
    assert_eq!(lines[21], "\"+dash\" \"Dash\"");
    assert!(text.ends_with('\n'));
    let none = ModFiles {
        actions: Vec::new(),
        ..given()
    };
    assert_eq!(ModFileTexts(&none).bindlist(), None);
}

// spec MODF-1.1, MODF-2.1, MODF-2.2, MODF-2.3: the files written are read back, by readers that
// follow the statements, to the title and to every action with its label: Ironwail takes the
// file whole and adds the actions, and QSS lists them with the movement keys and attack
#[test]
fn the_files_read_back_to_the_title_and_the_actions() {
    let files = given();
    let texts = ModFileTexts(&files);
    assert_eq!(
        ironwail_name(&texts.descript().unwrap()).as_deref(),
        Some("Copper")
    );
    let bindlist = texts.bindlist().unwrap();
    let actions = vec![
        ("impulse 22".to_owned(), "Grappling hook".to_owned()),
        ("+dash".to_owned(), "Dash".to_owned()),
    ];
    let added = ironwail_added(&bindlist).unwrap();
    assert!(added.ends_with(&actions), "{added:?}");
    let qss = qss_list(&bindlist);
    assert!(qss.ends_with(&actions), "{qss:?}");
    for command in ["+forward", "+jump", "+attack", "impulse 10", "impulse 12"] {
        assert!(qss.iter().any(|(c, _)| c == command), "{command}");
    }
    // The reader itself: a file without a required entry is ignored whole.
    let partial = bindlist.replace("\"+voip\" \"Voice chat\"\n", "");
    assert_eq!(ironwail_added(&partial), None);
}

/// A project on disk for test `name`: `toml`'s `[project]` and `[[action]]` around one server
/// module of `world`; its directory.
fn project(name: &str, toml: &str, world: &str) -> PathBuf {
    let root = std::env::temp_dir()
        .join(format!("qs-modfiles-{name}-{}", std::process::id()))
        .join("modded");
    let _gone = std::fs::remove_dir_all(root.parent().unwrap());
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("quakec.toml"), toml).unwrap();
    std::fs::write(root.join("progs.src"), "progs.dat\nworld.qc\n").unwrap();
    std::fs::write(root.join("world.qc"), world).unwrap();
    root
}

/// Builds the project at `root`; what each module did.
fn build(root: &Path) -> Vec<ModuleBuilt> {
    let mut workbench = Workbench::new(FsLoader, Config::default());
    workbench.open_project(root).unwrap();
    workbench.build().unwrap()
}

const MODULE: &str = "\n[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n";
const WORLD: &str = "void() worldspawn = {};\n";

// spec MODF-3.1: the build writes descript.ion and bindlist.lst into build/<mod>/ when the
// project gives them, and removes one an earlier build left when it no longer does
#[test]
fn the_build_writes_the_files_and_removes_stale_ones() {
    let toml = format!(
        "[project]\ntitle = \"Copper\"\n{MODULE}\n[[action]]\nlabel = \"Dash\"\n\
         command = \"+dash\"\n"
    );
    let root = project("write", &toml, WORLD);
    assert!(build(&root).iter().all(|module| module.built));
    let folder = root.join("build").join("modded");
    assert_eq!(
        std::fs::read_to_string(folder.join(DESCRIPT_ION)).unwrap(),
        "Copper\n"
    );
    assert!(
        std::fs::read_to_string(folder.join(BINDLIST))
            .unwrap()
            .ends_with("\"+dash\" \"Dash\"\n")
    );
    std::fs::write(root.join("quakec.toml"), MODULE).unwrap();
    build(&root);
    assert!(!folder.join(DESCRIPT_ION).exists());
    assert!(!folder.join(BINDLIST).exists());
    assert!(folder.join("progs.dat").exists());
}

/// The impulse warnings of building `world` with actions of `impulses`, a command action too,
/// under the project table `project`.
fn untested(project_table: &str, world: &str, impulses: &[i64]) -> Vec<String> {
    let mut toml = format!("{project_table}{MODULE}");
    for value in impulses {
        let _infallible = write!(
            toml,
            "
[[action]]
label = \"I{value}\"
impulse = {value}
"
        );
    }
    toml.push_str("\n[[action]]\nlabel = \"Cmd\"\ncommand = \"+dash\"\n");
    let root = project("untested", &toml, world);
    let built = build(&root);
    assert!(built[0].built, "{:?}", built[0].problems);
    built[0]
        .problems
        .iter()
        .filter(|problem| problem.code == "impulse")
        .map(|problem| {
            assert_eq!(problem.gravity, Gravity::Warning);
            let place = problem.place.as_ref().unwrap();
            assert!(place.path.ends_with("quakec.toml"));
            problem.message.clone()
        })
        .collect()
}

// spec MODF-3.3: an action whose impulse the server program never compares a read impulse with,
// directly or inside a range one function bounds it to, is a warning on its table's line; a
// command action is never one
#[test]
fn an_untested_impulse_is_a_warning() {
    let world = "entity self;\n.float impulse;\n\
                 void() ImpulseCommands = {\n\
                 \tif (self.impulse >= 1 && self.impulse <= 8) self.impulse = 0;\n\
                 \tif (self.impulse == 22) self.impulse = 0;\n\
                 };\n\
                 void() Between = { if (40 > self.impulse && self.impulse > 30) self.impulse = 0; };\n\
                 void() worldspawn = {};\n";
    let found = untested("", world, &[1, 5, 8, 9, 22, 23, 30, 31, 39, 40]);
    let named: Vec<&str> = found
        .iter()
        .map(|message| message.split(" binds ").next().unwrap())
        .collect();
    assert_eq!(
        named,
        [
            "action \"I9\"",
            "action \"I23\"",
            "action \"I30\"",
            "action \"I40\""
        ],
        "{found:?}"
    );
    // A lower bound alone is no range.
    let lower_only = "entity self;\n.float impulse;\n\
                      void() f = { if (self.impulse > 100) self.impulse = 0; };\n\
                      void() worldspawn = {};\n";
    assert_eq!(untested("", lower_only, &[150]).len(), 1);
    // A program with no impulse field tests none.
    assert_eq!(untested("", WORLD, &[1]).len(), 1);
}

// spec MODF-3.3: a switch on a read impulse tests each case and each case range
#[test]
fn a_switch_on_the_impulse_tests_its_cases() {
    let world = "#pragma target fte\nentity self;\n.float impulse;\nfloat g;\n\
                 void() ImpulseCommands = {\n\
                 \tswitch (self.impulse) {\n\
                 \tcase 30: g = 1; break;\n\
                 \tcase 40 .. 45: g = 2; break;\n\
                 \t}\n};\nvoid() worldspawn = {};\n";
    let found = untested(
        "[project]\ndialect = \"fteqcc\"\ntarget = \"fte\"\n",
        world,
        &[30, 40, 45, 46],
    );
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("impulse 46"), "{found:?}");
}

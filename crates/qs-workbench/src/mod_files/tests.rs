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
use crate::build::ModuleBuilt;
use crate::reported::Gravity;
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
        manifest: None,
        manifest_text: Vec::new(),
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

/// A project on disk to build: the ordinary case is a vanilla project with a title and one
/// command action over a server program of nothing but `worldspawn`.
struct ProjectSpec {
    /// The test's own name, which names its folder.
    name: &'static str,
    /// The `[project]` table's keys.
    project: &'static str,
    /// A `[[module]]` table's `output` line, when it sets one.
    output: &'static str,
    /// The actions' impulses, each an `[[action]]` labelled `I<impulse>`, after a command
    /// action.
    impulses: Vec<i64>,
    /// The server program's QuakeC.
    world: &'static str,
}

impl Default for ProjectSpec {
    fn default() -> Self {
        Self {
            name: "plain",
            project: "title = \"Copper\"\n",
            output: "",
            impulses: Vec::new(),
            world: "void() worldspawn = {};\n",
        }
    }
}

impl ProjectSpec {
    /// Its `quakec.toml`.
    fn toml(&self) -> String {
        let mut toml = format!(
            "[project]\n{}\n[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n{}\n\
             [[action]]\nlabel = \"Dash\"\ncommand = \"+dash\"\n",
            self.project, self.output
        );
        for value in &self.impulses {
            let _infallible = write!(
                toml,
                "\n[[action]]\nlabel = \"I{value}\"\nimpulse = {value}\n"
            );
        }
        toml
    }

    /// Writes it under a folder of its own; the project's directory.
    fn write(&self) -> PathBuf {
        let root = std::env::temp_dir()
            .join(format!("qs-modfiles-{}-{}", self.name, std::process::id()))
            .join("modded");
        let _gone = std::fs::remove_dir_all(root.parent().unwrap());
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("quakec.toml"), self.toml()).unwrap();
        std::fs::write(root.join("progs.src"), "progs.dat\nworld.qc\n").unwrap();
        std::fs::write(root.join("world.qc"), self.world).unwrap();
        root
    }

    /// The labels of the actions the build warns of, its server module built.
    fn untested(&self) -> Vec<String> {
        let built = build(&self.write());
        assert!(built[0].built, "{:?}", built[0].problems);
        built[0]
            .problems
            .iter()
            .filter(|problem| problem.code == "impulse")
            .map(|problem| {
                assert_eq!(problem.gravity, Gravity::Warning);
                assert!(
                    problem
                        .place
                        .as_ref()
                        .unwrap()
                        .path
                        .ends_with("quakec.toml")
                );
                problem.message.split('"').nth(1).unwrap().to_owned()
            })
            .collect()
    }
}

/// Builds the project at `root`; what each module did.
fn build(root: &Path) -> Vec<ModuleBuilt> {
    let mut workbench = Workbench::new(FsLoader, Config::default());
    workbench.open_project(root).unwrap();
    workbench.build().unwrap()
}

/// The program's start: the entity `self` and the `impulse` field.
const DEFS: &str = "entity self;\n.float impulse;\n.float health;\n";

// spec MODF-3.4: the build writes descript.ion and bindlist.lst into the mod's folder when
// the project gives them, and removes one an earlier build left when it no longer does
#[test]
fn the_build_writes_the_files_and_removes_stale_ones() {
    let spec = ProjectSpec {
        name: "write",
        ..ProjectSpec::default()
    };
    let root = spec.write();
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
    std::fs::write(
        root.join("quakec.toml"),
        "[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n",
    )
    .unwrap();
    build(&root);
    assert!(!folder.join(DESCRIPT_ION).exists());
    assert!(!folder.join(BINDLIST).exists());
    assert!(folder.join("progs.dat").exists());
}

// spec MODF-3.4: with a server module that sets its own output, the files still go into the
// mod's folder, the folder Play runs, and not beside the program
#[test]
fn the_files_go_into_the_mods_folder_whatever_the_output() {
    let root = ProjectSpec {
        name: "output",
        output: "output = \"build/custom/progs.dat\"",
        ..ProjectSpec::default()
    }
    .write();
    build(&root);
    assert!(root.join("build/modded").join(DESCRIPT_ION).exists());
    assert!(!root.join("build/custom").join(DESCRIPT_ION).exists());
}

// spec MODF-3.3: an impulse compared equal or not equal to a read impulse, or inside a range one
// function bounds it to on either side, is tested; one only bounded on one side is not, and an
// action whose impulse nothing tests is a warning on its table's line
#[test]
fn an_untested_impulse_is_a_warning() {
    let world = "entity self;\n.float impulse;\n\
                 void() ImpulseCommands = {\n\
                 \tif (self.impulse >= 1 && self.impulse <= 8) self.impulse = 0;\n\
                 \tif (self.impulse == 22) self.impulse = 0;\n\
                 \tif (self.impulse != 50) return;\n\
                 };\n\
                 void() Between = { if (40 > self.impulse && self.impulse > 30) self.impulse = 0; };\n\
                 void() Above = { if (self.impulse > 100) self.impulse = 0; };\n\
                 void() worldspawn = {};\n";
    let found = ProjectSpec {
        name: "untested",
        impulses: vec![1, 5, 8, 9, 22, 23, 30, 31, 39, 40, 50, 150],
        world,
        ..ProjectSpec::default()
    }
    .untested();
    assert_eq!(found, ["I9", "I23", "I30", "I40", "I150"]);
}

// spec MODF-3.3: a temporary that held a read impulse and then another value tests nothing of
// the impulse; nor does the case table of a second switch on another value
#[test]
fn a_reused_temporary_or_another_switch_tests_nothing() {
    let reused = format!(
        "{DEFS}void() f = {{\n\tif (self.impulse == 1) self.impulse = 0;\n\
         \tif (self.health == 22) self.health = 0;\n}};\nvoid() worldspawn = {{}};\n"
    );
    let found = ProjectSpec {
        name: "reused",
        impulses: vec![1, 22],
        world: Box::leak(reused.into_boxed_str()),
        ..ProjectSpec::default()
    }
    .untested();
    assert_eq!(found, ["I22"]);
    let switches = format!(
        "#pragma target fte\n{DEFS}float g;\nvoid() f = {{\n\
         \tswitch (self.impulse) {{ case 30: g = 1; break; }}\n\
         \tswitch (self.health) {{ case 60: g = 2; break; }}\n}};\nvoid() worldspawn = {{}};\n"
    );
    let found = ProjectSpec {
        name: "switches",
        project: "dialect = \"fteqcc\"\ntarget = \"fte\"\n",
        impulses: vec![30, 60],
        world: Box::leak(switches.into_boxed_str()),
        ..ProjectSpec::default()
    }
    .untested();
    assert_eq!(found, ["I60"]);
}

// spec MODF-3.3: an impulse copied into a local, or passed to a function as an argument, is
// followed to the comparison that tests it
#[test]
fn a_copied_or_passed_impulse_is_followed() {
    let world = format!(
        "{DEFS}void(float imp) Admin = {{ if (imp == 22) self.health = 0; }};\n\
         void() f = {{\n\tlocal float i;\n\ti = self.impulse;\n\
         \tif (i == 33) self.health = 0;\n\tAdmin(self.impulse);\n}};\n\
         void() worldspawn = {{}};\n"
    );
    let found = ProjectSpec {
        name: "followed",
        impulses: vec![22, 33, 44],
        world: Box::leak(world.into_boxed_str()),
        ..ProjectSpec::default()
    }
    .untested();
    assert_eq!(found, ["I44"]);
}

// spec MODF-3.3: a read impulse compared with a value the program changes may test any impulse,
// so nothing is warned of; a program with no impulse field tests none
#[test]
fn a_comparison_it_cannot_read_warns_of_nothing() {
    let world = format!(
        "{DEFS}float first_imp;\nvoid() f = {{ if (self.impulse >= first_imp) self.health = 0; }};\n\
         void() worldspawn = {{ first_imp = 20; }};\n"
    );
    let found = ProjectSpec {
        name: "unknown",
        impulses: vec![22],
        world: Box::leak(world.into_boxed_str()),
        ..ProjectSpec::default()
    }
    .untested();
    assert!(found.is_empty(), "{found:?}");
    let none = ProjectSpec {
        name: "nofield",
        impulses: vec![1],
        ..ProjectSpec::default()
    }
    .untested();
    assert_eq!(none, ["I1"]);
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
    let found = ProjectSpec {
        name: "switch",
        project: "dialect = \"fteqcc\"\ntarget = \"fte\"\n",
        impulses: vec![30, 40, 45, 46],
        world,
        ..ProjectSpec::default()
    }
    .untested();
    assert_eq!(found, ["I46"]);
}

// spec MODF-3.3: the warning is placed on its table's line of the project file as the project
// read it
#[test]
fn the_warning_is_placed_on_the_actions_line() {
    let spec = ProjectSpec {
        name: "placed",
        impulses: vec![7],
        ..ProjectSpec::default()
    };
    let root = spec.write();
    let built = build(&root);
    let warning = built[0]
        .problems
        .iter()
        .find(|problem| problem.code == "impulse")
        .unwrap();
    let place = warning.place.as_ref().unwrap();
    let toml = spec.toml();
    assert_eq!(
        place.location,
        crate::Location::of(toml.as_bytes(), place.start)
    );
    assert_eq!(&toml.as_bytes()[place.start..place.end], b"[[action]]");
}

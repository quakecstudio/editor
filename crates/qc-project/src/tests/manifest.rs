// SPDX-License-Identifier: GPL-3.0-or-later

//! `quakec.toml` (PRJ-2, PRJ-3).

use std::path::{Path, PathBuf};

use qc_progs::{Engine, Game, GameProfile};

use super::loader;
use crate::module::{PRJ_CSQC_OUTPUT, PRJ_MENUQC_OUTPUT, PRJ_SSQC_OUTPUT};
use crate::{
    ActionFault, Binding, Define, Dialect, Impulse, ManifestError, ModuleKind, Opening, Project,
    ProjectError, Target, open_dir,
};

/// Opens directory `proj` holding `quakec.toml` with `manifest`, and `files` under it.
fn open_manifest(manifest: &str, files: &[(&str, &str)]) -> Result<Project, ProjectError> {
    let mut all = vec![("proj/quakec.toml", manifest)];
    all.extend_from_slice(files);
    open_dir(&mut loader(&all), Path::new("proj"))
}

fn manifest_error(manifest: &str) -> ManifestError {
    match open_manifest(manifest, &[]) {
        Err(ProjectError::Manifest { path, error }) => {
            assert_eq!(path, Path::new("proj/quakec.toml"));
            error
        }
        other => panic!("expected a manifest error for {manifest:?}, got {other:?}"),
    }
}

const ONE_MODULE: &str = "[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n";

// spec PRJ-2.1: an optional [project] table and one or more [[module]] tables
// spec PRJ-2.17, PRJ-2.9: a module without dialect or target takes the project's, and the defaults are vanilla and quake
#[test]
fn smallest_manifest() {
    let project = open_manifest(
        ONE_MODULE,
        &[("proj/progs.src", "x.dat a.qc"), ("proj/a.qc", "")],
    )
    .unwrap();
    assert_eq!(project.name, "proj");
    assert_eq!(project.mod_name, "proj");
    assert_eq!(project.dialect, Dialect::Vanilla);
    assert_eq!(project.target, Target::Quake);
    let [module] = project.modules.as_slice() else {
        panic!("one module");
    };
    assert_eq!(module.name, "ssqc");
    assert_eq!(module.dialect, Dialect::Vanilla);
    assert_eq!(module.target, Target::Quake);
    assert_eq!(module.src, Path::new("proj/progs.src"));
    assert_eq!(module.graph.files.len(), 1);
}

// spec PRJ-2.1: every key of [project] and [[module]] is read
// spec PRJ-2.17, PRJ-2.9: dialect and target take each listed value, and a module's own wins
// spec PRJ-2.5: src, output and include_dirs resolve against the project directory
// spec PRJ-2.6: defines are NAME or NAME=VALUE
// spec PRJ-3.7: an explicit output is used, and the declared output is kept separately
#[test]
fn every_key() {
    let manifest = r#"
[project]
name = "Copper"
mod = "copper"
dialect = "fteqcc"
target = "fte"

[[module]]
kind = "csqc"
src = "cs/progs.src"
name = "client"
dialect = "gmqcc"
target = "dp"
output = "out/cl.dat"
defines = ["CSQC", "VERSION=2"]
include_dirs = ["lib"]

[[module]]
kind = "menuqc"
src = "menu.src"
target = "rerelease"
"#;
    let files = [
        ("proj/cs/progs.src", "../csprogs.dat\nmain.qc\n"),
        ("proj/cs/main.qc", "#include \"inc.qh\"\n"),
        ("proj/lib/inc.qh", ""),
        ("proj/menu.src", "#pragma once\n"),
    ];
    let project = open_manifest(manifest, &files).unwrap();
    assert_eq!(project.name, "Copper");
    assert_eq!(project.mod_name, "copper");
    assert_eq!(project.dialect, Dialect::Fteqcc);
    assert_eq!(project.target, Target::Fte);
    assert_eq!(project.manifest, Some(PathBuf::from("proj/quakec.toml")));
    let client = &project.modules[0];
    assert_eq!(client.name, "client");
    assert_eq!(client.kind, ModuleKind::Csqc);
    assert_eq!(client.dialect, Dialect::Gmqcc);
    assert_eq!(client.target, Target::Dp);
    assert_eq!(client.output, Path::new("proj/out/cl.dat"));
    assert_eq!(
        client.graph.declared_output,
        Some(PathBuf::from("proj/csprogs.dat"))
    );
    assert_eq!(
        client.defines,
        [
            Define {
                name: "CSQC".to_owned(),
                value: String::new()
            },
            Define {
                name: "VERSION".to_owned(),
                value: "2".to_owned()
            }
        ]
    );
    assert_eq!(client.include_dirs, [PathBuf::from("proj/lib")]);
    let files: Vec<&Path> = client
        .graph
        .files
        .iter()
        .map(|f| f.path.as_path())
        .collect();
    assert_eq!(
        files,
        [Path::new("proj/cs/main.qc"), Path::new("proj/lib/inc.qh")]
    );
    let menu = &project.modules[1];
    assert_eq!(menu.name, "menuqc");
    assert_eq!(menu.dialect, Dialect::Fteqcc);
    assert_eq!(menu.target, Target::Rerelease);
    assert_eq!(menu.output, Path::new("proj/build/copper/menu.dat"));
}

// spec PRJ-2.17, PRJ-2.9: vanilla, fteqcc, gmqcc, preqcc and quake, quakespasm, ironwail, vkquake,
// rerelease, fte, dp are the values
#[test]
fn every_dialect_and_target() {
    let dialects = [
        ("vanilla", Dialect::Vanilla),
        ("fteqcc", Dialect::Fteqcc),
        ("gmqcc", Dialect::Gmqcc),
        ("preqcc", Dialect::Preqcc),
    ];
    let targets = [
        ("quake", Target::Quake),
        ("quakespasm", Target::QuakeSpasm),
        ("ironwail", Target::Ironwail),
        ("vkquake", Target::VkQuake),
        ("rerelease", Target::Rerelease),
        ("fte", Target::Fte),
        ("dp", Target::Dp),
    ];
    assert_eq!(targets.map(|(_, target)| target), Target::ALL);
    for (text, dialect) in dialects {
        for (ttext, target) in targets {
            let manifest =
                format!("[project]\ndialect = \"{text}\"\ntarget = \"{ttext}\"\n{ONE_MODULE}");
            let project = open_manifest(&manifest, &[]).unwrap();
            assert_eq!((project.dialect, project.target), (dialect, target));
        }
    }
}

// spec ENGT-3.5, ENGT-3.6: each target names an engine, and every engine of Quake is some
// target's
#[test]
fn every_target_names_its_engine() {
    let engines = [
        (Target::Quake, Engine::Vanilla),
        (Target::QuakeSpasm, Engine::QuakeSpasm),
        (Target::Ironwail, Engine::Ironwail),
        (Target::VkQuake, Engine::VkQuake),
        (Target::Rerelease, Engine::Kex),
        (Target::Fte, Engine::Fteqw),
        (Target::Dp, Engine::DarkPlaces),
    ];
    assert_eq!(engines.map(|(target, _)| target), Target::ALL);
    for (target, engine) in engines {
        assert_eq!(target.engine(), engine);
    }
    for profile in GameProfile::of_game(Game::Quake) {
        assert!(Target::ALL.iter().any(|t| t.engine() == profile.engine()));
    }
}

// spec ENGT-3.17: a module is its game on its target's engine, or on the game's own engine when
// the target's does not play the game
#[test]
fn a_module_runs_on_its_targets_engine_when_it_plays_the_game() {
    for target in Target::ALL {
        let quake = target.profile(Game::Quake);
        assert_eq!(
            (quake.game(), quake.engine()),
            (Game::Quake, target.engine())
        );
    }
    for game in [Game::QuakeWorld, Game::Hexen2] {
        let fte = Target::Fte.profile(game);
        assert_eq!((fte.game(), fte.engine()), (game, Engine::Fteqw));
        for target in Target::ALL.into_iter().filter(|t| *t != Target::Fte) {
            assert_eq!(target.profile(game), GameProfile::own(game));
        }
    }
}

// spec PRJ-2.17: a module's dialect selects the lexer and parser dialect one for one, so the
// parser and semantic model build it in the right profile (LANG-5, COMP-3).
#[test]
fn dialect_selects_the_lexer_dialect() {
    assert_eq!(
        qc_lexer::Dialect::from(Dialect::Vanilla),
        qc_lexer::Dialect::Vanilla
    );
    assert_eq!(
        qc_lexer::Dialect::from(Dialect::Fteqcc),
        qc_lexer::Dialect::Fteqcc
    );
    assert_eq!(
        qc_lexer::Dialect::from(Dialect::Gmqcc),
        qc_lexer::Dialect::Gmqcc
    );
}

// spec PRJ-2.1: an unknown key, a wrong type, a value outside its list or invalid TOML is an error
#[test]
fn invalid_manifests() {
    let cases = [
        (format!("{ONE_MODULE}colour = \"red\"\n"), "colour"),
        (
            format!("[project]\nauthor = \"me\"\n{ONE_MODULE}"),
            "author",
        ),
        (format!("[extra]\n{ONE_MODULE}"), "extra"),
        (
            "[[module]]\nkind = \"ssqc\"\nsrc = 3\n".to_owned(),
            "line 3:",
        ),
        (
            "[[module]]\nkind = \"server\"\nsrc = \"p.src\"\n".to_owned(),
            "server",
        ),
        (format!("[project]\ndialect = \"c\"\n{ONE_MODULE}"), "c"),
        (
            format!("[project]\ntarget = \"quake2\"\n{ONE_MODULE}"),
            "quake2",
        ),
        (
            format!("[project]\ntarget = \"vkQuake\"\n{ONE_MODULE}"),
            "vkQuake",
        ),
        (
            format!("{ONE_MODULE}target = \"quake_spasm\"\n"),
            "quake_spasm",
        ),
        ("[[module]]\nsrc = \"p.src\"\n".to_owned(), "kind"),
        ("[[module]]\nkind = \"ssqc\"\n".to_owned(), "src"),
        ("[[module]\n".to_owned(), "line 1:"),
    ];
    for (manifest, needle) in cases {
        let error = manifest_error(&manifest);
        assert!(matches!(error, ManifestError::Toml { .. }), "{error:?}");
        let message = error.to_string();
        assert!(message.contains(needle), "{manifest:?}: {message}");
    }
}

// spec PRJ-2.1: a manifest with no [[module]] is an error
#[test]
fn no_module_is_an_error() {
    assert_eq!(manifest_error(""), ManifestError::NoModule);
    assert_eq!(
        manifest_error("[project]\nname = \"x\"\n"),
        ManifestError::NoModule
    );
    assert_eq!(
        ManifestError::NoModule.to_string(),
        "no [[module]] is declared"
    );
}

// spec PRJ-2.3: the mod name is one directory name: not empty, not . or .., no / \ or :
#[test]
fn mod_names() {
    for bad in ["", ".", "..", "a/b", "a\\b", "c:d"] {
        let manifest = format!("[project]\nmod = {bad:?}\n{ONE_MODULE}");
        let error = manifest_error(&manifest);
        assert_eq!(error, ManifestError::BadModName(bad.to_owned()));
        assert!(
            error.to_string().contains("not a single directory name"),
            "{bad}"
        );
    }
    for good in ["mymod", "my mod", ".hidden", "a..b"] {
        let manifest = format!("[project]\nmod = {good:?}\n{ONE_MODULE}");
        assert_eq!(open_manifest(&manifest, &[]).unwrap().mod_name, good);
    }
}

// spec PRJ-2.13: base names one directory of the install beside id1: a single directory name
// that is not id1 and not the mod's, named or by default, in any letter case; a project
// without it has none
#[test]
fn bases() {
    let project = open_manifest(&format!("[project]\nbase = \"mg3\"\n{ONE_MODULE}"), &[]);
    assert_eq!(project.unwrap().base.as_deref(), Some("mg3"));
    assert_eq!(open_manifest(ONE_MODULE, &[]).unwrap().base, None);
    let named = format!("[project]\nmod = \"mymod\"\nbase = \"Hipnotic\"\n{ONE_MODULE}");
    assert_eq!(
        open_manifest(&named, &[]).unwrap().base.as_deref(),
        Some("Hipnotic")
    );
    for bad in ["", ".", "..", "a/b", "a\\b", "c:d", "id1", "ID1"] {
        let manifest = format!("[project]\nbase = {bad:?}\n{ONE_MODULE}");
        let error = manifest_error(&manifest);
        assert_eq!(error, ManifestError::BadBase(bad.to_owned()));
        assert_eq!(
            error.to_string(),
            format!("base {bad:?} is not a single directory name other than id1 and the mod's")
        );
    }
    // The mod's own name, as named and as the project directory's.
    for (project, bad) in [
        ("mod = \"mymod\"\nbase = \"mymod\"\n", "mymod"),
        ("mod = \"mymod\"\nbase = \"MyMod\"\n", "MyMod"),
        ("base = \"proj\"\n", "proj"),
        ("base = \"PROJ\"\n", "PROJ"),
    ] {
        let manifest = format!("[project]\n{project}{ONE_MODULE}");
        assert_eq!(
            manifest_error(&manifest),
            ManifestError::BadBase(bad.to_owned())
        );
    }
    // A mod named otherwise leaves the directory's name free.
    let free = format!("[project]\nmod = \"mymod\"\nbase = \"proj\"\n{ONE_MODULE}");
    assert_eq!(
        open_manifest(&free, &[]).unwrap().base.as_deref(),
        Some("proj")
    );
    let wrong = format!("[project]\nbase = 3\n{ONE_MODULE}");
    assert!(matches!(manifest_error(&wrong), ManifestError::Toml { .. }));
}

// spec PRJ-2.4: module names are unique, and a module without name is named after its kind
#[test]
fn module_names_are_unique() {
    let twice = format!("{ONE_MODULE}{ONE_MODULE}");
    let error = manifest_error(&twice);
    assert_eq!(error, ManifestError::DuplicateModule("ssqc".to_owned()));
    assert_eq!(error.to_string(), "module name \"ssqc\" is used twice");
    let named = "[[module]]\nkind = \"ssqc\"\nsrc = \"a.src\"\nname = \"x\"\n\
                 [[module]]\nkind = \"csqc\"\nsrc = \"b.src\"\nname = \"x\"\n";
    assert_eq!(
        manifest_error(named),
        ManifestError::DuplicateModule("x".to_owned())
    );
    let kinds = format!("{ONE_MODULE}[[module]]\nkind = \"csqc\"\nsrc = \"cs.src\"\n");
    let project = open_manifest(&kinds, &[]).unwrap();
    let names: Vec<&str> = project.modules.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["ssqc", "csqc"]);
}

// spec PRJ-2.5: an absolute src, output or include directory, or an output with .., is an error
#[test]
fn paths_stay_relative() {
    let base = "[[module]]\nkind = \"ssqc\"\n";
    let cases = [
        format!("{base}src = \"/abs/progs.src\"\n"),
        format!("{base}src = \"p.src\"\noutput = \"/abs/progs.dat\"\n"),
        format!("{base}src = \"p.src\"\noutput = \"build/../../x.dat\"\n"),
        format!("{base}src = \"p.src\"\ninclude_dirs = [\"/usr/include\"]\n"),
    ];
    let ssqc = || "ssqc".to_owned();
    let expected = [
        ManifestError::RootedSrc(ssqc()),
        ManifestError::OutputOutside(ssqc()),
        ManifestError::OutputOutside(ssqc()),
        ManifestError::RootedIncludeDir {
            module: ssqc(),
            dir: "/usr/include".to_owned(),
        },
    ];
    for (manifest, want) in cases.iter().zip(expected) {
        let error = manifest_error(manifest);
        assert!(error.to_string().starts_with("module ssqc: "), "{error}");
        assert_eq!(error, want);
    }
    let parent_src = format!("{base}src = \"../shared/progs.src\"\n");
    let project = open_manifest(&parent_src, &[]).unwrap();
    assert_eq!(project.modules[0].src, Path::new("shared/progs.src"));
}

// spec PRJ-2.6: an entry that is not NAME or NAME=VALUE with a QuakeC name is an error
#[test]
fn bad_defines() {
    for bad in ["", "=1", "1X", "A-B", "A B=1"] {
        let manifest = format!("{ONE_MODULE}defines = [{bad:?}]\n");
        let error = manifest_error(&manifest);
        assert_eq!(
            error,
            ManifestError::BadDefine {
                module: "ssqc".to_owned(),
                entry: bad.to_owned()
            }
        );
        let message = error.to_string();
        assert!(
            message.contains("is not NAME or NAME=VALUE"),
            "{bad}: {message}"
        );
    }
    for (good, name, value) in [("_X", "_X", ""), ("A1=", "A1", ""), ("B=x=y", "B", "x=y")] {
        assert_eq!(
            Define::parse(good),
            Some(Define {
                name: name.to_owned(),
                value: value.to_owned()
            })
        );
    }
}

// spec PRJ-2.7: #pragma sourcefile adds no modules to a project with quakec.toml
#[test]
fn sourcefile_adds_no_module() {
    let files = [
        ("proj/progs.src", "x.dat\n#pragma sourcefile cs.src\na.qc\n"),
        ("proj/a.qc", ""),
        ("proj/cs.src", "../csprogs.dat\n"),
    ];
    let project = open_manifest(ONE_MODULE, &files).unwrap();
    assert_eq!(project.modules.len(), 1);
    assert_eq!(
        project.modules[0].graph.sourcefiles,
        [PathBuf::from("proj/cs.src")]
    );
}

// spec PRJ-3.1: modules are separate programs: macros, include directories and once do not carry over
#[test]
fn modules_are_separate() {
    let manifest = "[[module]]\nkind = \"ssqc\"\nsrc = \"a.src\"\n\
                    [[module]]\nkind = \"csqc\"\nsrc = \"b.src\"\n";
    let files = [
        (
            "proj/a.src",
            "#define FROM_A\n#pragma includedir \"lib\"\n#include \"once.qh\"\n",
        ),
        ("proj/once.qh", "#pragma once\n"),
        (
            "proj/b.src",
            "#ifdef FROM_A\n#include \"a_only.qh\"\n#endif\n#include \"once.qh\"\n#include \"in_lib.qh\"\n",
        ),
        ("proj/a_only.qh", ""),
        ("proj/lib/in_lib.qh", ""),
    ];
    let project = open_manifest(manifest, &files).unwrap();
    let b: Vec<&Path> = project.modules[1]
        .graph
        .files
        .iter()
        .map(|f| f.path.as_path())
        .collect();
    assert_eq!(b, [Path::new("proj/b.src"), Path::new("proj/once.qh")]);
    let codes: Vec<&str> = project.modules[1]
        .graph
        .diagnostics
        .iter()
        .map(|d| d.code.as_str())
        .collect();
    assert_eq!(codes, ["E0111"]);
}

// spec PRJ-3.7: the default output is build/<mod>/ with the kind's file name
#[test]
fn default_outputs() {
    let manifest = "[project]\nmod = \"m\"\n\
                    [[module]]\nkind = \"ssqc\"\nsrc = \"a.src\"\n\
                    [[module]]\nkind = \"csqc\"\nsrc = \"b.src\"\n\
                    [[module]]\nkind = \"menuqc\"\nsrc = \"c.src\"\n";
    let project = open_manifest(manifest, &[]).unwrap();
    let outputs: Vec<PathBuf> = project.modules.iter().map(|m| m.output.clone()).collect();
    assert_eq!(
        outputs,
        [
            Path::new("proj/build/m").join(PRJ_SSQC_OUTPUT),
            Path::new("proj/build/m").join(PRJ_CSQC_OUTPUT),
            Path::new("proj/build/m").join(PRJ_MENUQC_OUTPUT),
        ]
    );
}

// spec PRJ-1.1: a quakec.toml that cannot be read is an error naming it
#[test]
fn unreadable_manifest_is_an_error() {
    struct Broken;
    impl crate::Loader for Broken {
        fn load(&mut self, _: &Path) -> std::io::Result<Vec<u8>> {
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "denied",
            ))
        }
    }
    let err = open_dir(&mut Broken, Path::new("proj")).unwrap_err();
    let shown = err.to_string();
    assert!(
        shown.starts_with("proj") && shown.ends_with("quakec.toml: denied"),
        "{shown}"
    );
    assert!(std::error::Error::source(&err).is_some());
}

// spec PRJ-3.5: a module gives the compilers its defines, its include directories and its
// options, so a key for any other part of a command line is an unknown key
#[test]
fn a_module_takes_no_other_compiler_option() {
    for key in ["flags", "warnings", "args"] {
        let error = manifest_error(&format!("{ONE_MODULE}{key} = [\"-Fqccx\"]\n"));
        assert!(
            matches!(error, ManifestError::Toml { .. }),
            "{key}: {error:?}"
        );
        let message = error.to_string();
        assert!(message.contains(key), "{key}: {message}");
    }
    let project = open_manifest(
        &format!("{ONE_MODULE}defines = [\"A=1\"]\ninclude_dirs = [\"inc\"]\n"),
        &[("proj/progs.src", "progs.dat\n")],
    )
    .unwrap();
    assert_eq!(project.modules.len(), 1);
}

// spec PRJ-2.10: [[task]] tables name commands, in order; a repeated or empty name is an error
#[test]
fn tasks_are_named_commands() {
    let manifest = format!(
        "{ONE_MODULE}[[task]]\nname = \"pack\"\ncommand = \"make pak\"\n\n\
         [[task]]\nname = \"lint\"\ncommand = \"true\"\n"
    );
    let project = open_manifest(
        &manifest,
        &[("proj/progs.src", "x.dat a.qc"), ("proj/a.qc", "")],
    )
    .unwrap();
    let tasks: Vec<(&str, &str)> = project
        .tasks
        .iter()
        .map(|t| (t.name.as_str(), t.command.as_str()))
        .collect();
    assert_eq!(tasks, [("pack", "make pak"), ("lint", "true")]);
    let twice = format!(
        "{ONE_MODULE}[[task]]\nname = \"a\"\ncommand = \"x\"\n[[task]]\nname = \"a\"\ncommand = \"y\"\n"
    );
    assert_eq!(
        manifest_error(&twice),
        ManifestError::BadTaskName("a".to_owned())
    );
    let empty = format!("{ONE_MODULE}[[task]]\nname = \"\"\ncommand = \"x\"\n");
    assert_eq!(
        manifest_error(&empty),
        ManifestError::BadTaskName(String::new())
    );
    let no_command = format!("{ONE_MODULE}[[task]]\nname = \"a\"\n");
    assert!(matches!(
        manifest_error(&no_command),
        ManifestError::Toml { .. }
    ));
    let bare = open_dir(
        &mut loader(&[("proj/progs.src", "x.dat a.qc"), ("proj/a.qc", "")]),
        Path::new("proj"),
    )
    .unwrap();
    assert!(bare.tasks.is_empty());
}

// spec PRJ-2.12: a module whose src cannot be read is E0402 on line 0 of quakec.toml, naming the
// module and the file, and the project still opens with its other modules
#[test]
fn a_module_whose_src_is_missing_is_the_manifests_error() {
    let manifest = "[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\n\
                    [[module]]\nkind = \"csqc\"\nsrc = \"nope.src\"\n";
    let project = open_manifest(
        manifest,
        &[("proj/progs.src", "x.dat a.qc"), ("proj/a.qc", "")],
    )
    .unwrap();
    let [ssqc, csqc] = project.modules.as_slice() else {
        panic!("two modules");
    };
    assert!(
        ssqc.graph.diagnostics.is_empty(),
        "{:?}",
        ssqc.graph.diagnostics
    );
    let [missing] = csqc.graph.diagnostics.as_slice() else {
        panic!("one diagnostic: {:?}", csqc.graph.diagnostics);
    };
    assert_eq!(missing.code, crate::Code::E0402);
    assert_eq!(missing.file, Path::new("proj/quakec.toml"));
    assert_eq!(missing.line, 0);
    assert!(
        missing.message.starts_with("module csqc: "),
        "{}",
        missing.message
    );
    assert!(missing.message.contains("nope.src"), "{}", missing.message);
}

const FILES: &[(&str, &str)] = &[("proj/progs.src", "x.dat a.qc"), ("proj/a.qc", "")];

// spec PRJ-2.15: title is the mod's name, none when absent; a blank title or one with a control
// character, a line break or a NUL among them, is an error
#[test]
fn the_title_is_read_and_checked() {
    let project = open_manifest(ONE_MODULE, FILES).unwrap();
    assert_eq!(project.title, None);
    let project = open_manifest(
        &format!("[project]\ntitle = \"Copper\"\n{ONE_MODULE}"),
        FILES,
    )
    .unwrap();
    assert_eq!(project.title.as_deref(), Some("Copper"));
    for title in ["", "  ", "two\\nlines", "a\\rb"] {
        assert_eq!(
            manifest_error(&format!("[project]\ntitle = \"{title}\"\n{ONE_MODULE}")),
            ManifestError::BadTitle(title.replace("\\n", "\n").replace("\\r", "\r")),
            "{title:?}"
        );
    }
    assert_eq!(
        manifest_error(&format!(
            "[project]\ntitle = \"\\u0000Copper\"\n{ONE_MODULE}"
        )),
        ManifestError::BadTitle("\u{0}Copper".to_owned())
    );
}

// spec PRJ-2.16: [[action]] tables are the mod's actions in order, each a label and an impulse
// or a command, with the line its table starts on; an impulse is its command `impulse N`
#[test]
fn actions_are_read_in_order() {
    let manifest = format!(
        "{ONE_MODULE}\n[[action]]\nlabel = \"Hook\"\nimpulse = 22\n\n[[action]]\nlabel = \"Dash\"\n\
         command = \"+dash\"\n"
    );
    let project = open_manifest(&manifest, FILES).unwrap();
    let [hook, dash] = project.actions.as_slice() else {
        panic!("two actions: {:?}", project.actions);
    };
    assert_eq!(hook.label, "Hook");
    assert_eq!(hook.binding, Binding::Impulse(Impulse::new(22).unwrap()));
    assert_eq!(hook.binding.command(), "impulse 22");
    assert_eq!(hook.line, 5);
    assert_eq!(dash.binding, Binding::Command("+dash".to_owned()));
    assert_eq!(dash.binding.command(), "+dash");
    assert_eq!(dash.line, 9);
    assert!(open_manifest(ONE_MODULE, FILES).unwrap().actions.is_empty());
}

// spec PRJ-2.16: an impulse is 1 to 255
#[test]
fn an_impulse_is_one_to_255() {
    for (value, ok) in [
        (0, false),
        (1, true),
        (255, true),
        (256, false),
        (-1, false),
    ] {
        assert_eq!(Impulse::new(value).is_some(), ok, "{value}");
    }
    assert_eq!(Impulse::new(255).unwrap().get(), 255);
}

// spec PRJ-2.16: an action with no binding or two, an impulse out of range, an empty label or
// command, a quote or a line break, the separator `-`, or a line QSS cannot hold is an error
// naming the table's line
#[test]
fn a_bad_action_is_an_error_naming_its_line() {
    let action = |body: &str| manifest_error(&format!("{ONE_MODULE}[[action]]\n{body}"));
    let at = |fault| ManifestError::BadAction { line: 4, fault };
    assert_eq!(action("label = \"a\"\n"), at(ActionFault::NoBinding));
    assert_eq!(
        action("label = \"a\"\nimpulse = 1\ncommand = \"b\"\n"),
        at(ActionFault::TwoBindings)
    );
    for value in [0, 256, -5] {
        assert_eq!(
            action(&format!("label = \"a\"\nimpulse = {value}\n")),
            at(ActionFault::ImpulseRange(value))
        );
    }
    assert_eq!(
        action("label = \"\"\nimpulse = 1\n"),
        at(ActionFault::Empty)
    );
    assert_eq!(
        action("label = \"a\"\ncommand = \"\"\n"),
        at(ActionFault::Empty)
    );
    for body in [
        "label = 'a\"b'\nimpulse = 1\n",
        "label = \"a\\nb\"\nimpulse = 1\n",
        "label = \"a\"\ncommand = 'x\"y'\n",
        "label = \"a\"\ncommand = \"x\\ry\"\n",
        "label = \"a\\u0000\"\nimpulse = 1\n",
        "label = \"a\"\ncommand = \"x\\ty\"\n",
    ] {
        assert_eq!(action(body), at(ActionFault::Unquotable), "{body}");
    }
    assert_eq!(
        action("label = \"a\"\ncommand = \"-\"\n"),
        at(ActionFault::Separator)
    );
    assert!(matches!(
        manifest_error(&format!("{ONE_MODULE}[[action]]\nlabel = \"a\"\n")),
        ManifestError::BadAction { line: 4, .. }
    ));
}

// spec PRJ-2.16: the line `"command" "label"` and its newline must be under QSS's 1024 bytes
#[test]
fn an_action_line_fits_qss() {
    // `"a" "<label>"\n` is the label's length and 7 bytes.
    let longest = "l".repeat(1023 - 7);
    let manifest =
        |label: &str| format!("{ONE_MODULE}[[action]]\nlabel = \"{label}\"\ncommand = \"a\"\n");
    assert!(
        open_manifest(&manifest(&longest), FILES).is_ok(),
        "1023 bytes"
    );
    assert_eq!(
        manifest_error(&manifest(&format!("{longest}l"))),
        ManifestError::BadAction {
            line: 4,
            fault: ActionFault::TooLong
        },
        "1024 bytes"
    );
}

// spec PRJ-2.15, PRJ-2.16: each fault reads as a sentence naming what is wrong
#[test]
fn faults_say_what_is_wrong() {
    let message = |fault| ManifestError::BadAction { line: 7, fault }.to_string();
    assert_eq!(
        message(ActionFault::ImpulseRange(300)),
        "line 7: [[action]]: impulse 300 is not 1 to 255"
    );
    assert!(message(ActionFault::TooLong).contains("1023 bytes"));
    assert!(message(ActionFault::Separator).contains("separator"));
    for fault in [
        ActionFault::NoBinding,
        ActionFault::TwoBindings,
        ActionFault::Empty,
        ActionFault::Unquotable,
    ] {
        assert!(message(fault).starts_with("line 7: [[action]]: it"));
    }
    assert!(
        ManifestError::BadTitle(" ".to_owned())
            .to_string()
            .contains("blank")
    );
}

// spec PRJ-5.19: fixed lists QuakeC names, kept on the module; a module without it fixes none
#[test]
fn fixed_names_are_read_from_a_module() {
    let manifest = "[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\
        fixed = [\"QUAKE_WORLD\", \"_N1\"]\n\
        [[module]]\nname = \"other\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n";
    let project = open_manifest(
        manifest,
        &[("proj/progs.src", "x.dat a.qc"), ("proj/a.qc", "")],
    )
    .unwrap();
    assert_eq!(project.modules[0].fixed, ["QUAKE_WORLD", "_N1"]);
    assert!(project.modules[1].fixed.is_empty());
}

// spec PRJ-5.19: a fixed entry that is not a QuakeC name, a NAME=VALUE among them, is an error
#[test]
fn a_fixed_entry_must_be_a_name() {
    for bad in ["", "A=1", "A=", "1A", "a b", "-x"] {
        let manifest = format!("{ONE_MODULE}fixed = [\"{bad}\"]\n");
        let error = manifest_error(&manifest);
        assert_eq!(
            error,
            ManifestError::BadFixed {
                module: "ssqc".to_owned(),
                entry: bad.to_owned()
            }
        );
        assert_eq!(
            error.to_string(),
            format!("module ssqc: fixed {bad:?} is not a name")
        );
    }
}

// spec PRJ-2.17: preqcc is read as the FTEQCC dialect is, its files opened by DOS's rules
// (PRJ-7.4); the other dialects open them as the host does
// spec PRJ-7.4: a preqcc module's PREPROGS.SRC names its files in any case, on every host
#[test]
fn preqcc_opens_its_files_by_dos_rules() {
    assert_eq!(Dialect::Preqcc.file_rules(), crate::FileRules::Dos);
    for dialect in [Dialect::Vanilla, Dialect::Fteqcc, Dialect::Gmqcc] {
        assert_eq!(dialect.file_rules(), crate::FileRules::Host);
    }
    assert_eq!(
        qc_lexer::Dialect::from(Dialect::Preqcc),
        qc_lexer::Dialect::Fteqcc
    );
    let manifest = "[project]\ndialect = \"preqcc\"\n\
        [[module]]\nkind = \"ssqc\"\nsrc = \"preprogs.src\"\n";
    let files = [
        (
            "proj/PREPROGS.SRC",
            "#include \"defs.qc\"\n\x1a\n#include \"x.qc\"\n",
        ),
        ("proj/Defs.qc", ""),
        ("proj/x.qc", ""),
    ];
    let project = open_manifest(manifest, &files).unwrap();
    let module = &project.modules[0];
    let paths: Vec<&Path> = module
        .graph
        .files
        .iter()
        .map(|f| f.path.as_path())
        .collect();
    assert_eq!(
        paths,
        [Path::new("proj/PREPROGS.SRC"), Path::new("proj/Defs.qc")]
    );
    assert!(module.graph.diagnostics.is_empty());
}

/// A module of `dialect` whose source is `progs.src`, with `options`.
fn with_options(dialect: &str, options: &str) -> String {
    format!(
        "[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\ndialect = \"{dialect}\"\n\
         options = [{options}]\n"
    )
}

// spec PRJ-2.18: a module's options are kept in order, and under FTEQCC's dialects each `-D` is a
// define after the module's own and each `-I` an include directory under the source's
#[test]
fn options_give_defines_and_include_dirs() {
    let mut manifest = with_options("fteqcc", r#""-DX=1", "-Fsubscope", "-I", "inc", "-DY""#);
    manifest.push_str("defines = [\"W\"]\n");
    let project = open_manifest(
        &manifest,
        &[("proj/progs.src", "x.dat a.qc"), ("proj/a.qc", "")],
    )
    .unwrap();
    let module = &project.modules[0];
    assert_eq!(module.options, ["-DX=1", "-Fsubscope", "-I", "inc", "-DY"]);
    let defines: Vec<(&str, &str)> = module
        .defines
        .iter()
        .map(|d| (d.name.as_str(), d.value.as_str()))
        .collect();
    assert_eq!(defines, [("W", ""), ("X", "1"), ("Y", "")]);
    assert_eq!(module.include_dirs, [PathBuf::from("proj/inc")]);
}

// spec PRJ-2.18: under FTEQCC's dialects an option that names a file, the source or the output,
// or has FTEQCC do something other than compile, is the manifest's error
#[test]
fn options_that_choose_files_are_refused() {
    for option in [
        "a.qc",
        "-srcfile",
        "-src",
        "-o",
        "-ofile.dat",
        "--version",
        "-E",
        "-qc",
        "-d",
        "-x",
        "-9",
    ] {
        let error = manifest_error(&with_options("fteqcc", &format!("\"{option}\"")));
        assert_eq!(
            error,
            ManifestError::BadOption {
                module: "ssqc".to_owned(),
                option: option.to_owned(),
            },
            "{option}"
        );
        assert_eq!(
            error.to_string(),
            format!(
                "module ssqc: option \"{option}\" chooses the files or the output, which src and \
                 output give"
            )
        );
    }
    // A value of an option that takes one is no file, and `?` and `/?` ask for the help.
    for help in ["?", "/?"] {
        let options = format!(r#""-I", "dir", "-max_regs", "9", "{help}""#);
        let project = open_manifest(
            &with_options("fteqcc", &options),
            &[("proj/progs.src", "x.dat a.qc"), ("proj/a.qc", "")],
        );
        assert!(project.is_ok(), "{help}: {project:?}");
    }
}

// spec PRJ-2.18: under the vanilla dialect the options are id's `qcc`'s: `-src DIR`, the first in
// any case, reads `DIR/progs.src` under the source's directory, and `-D` and `-I` are nothing
#[test]
fn ids_src_option_chooses_the_directory() {
    let project = open_manifest(
        &with_options(
            "vanilla",
            r#""-SRC", "sub", "-src", "other", "-DX", "a.qc""#,
        ),
        &[("proj/sub/progs.src", "x.dat a.qc"), ("proj/sub/a.qc", "")],
    )
    .unwrap();
    let module = &project.modules[0];
    assert_eq!(module.src, Path::new("proj/sub/progs.src"));
    assert!(module.defines.is_empty());
    assert_eq!(module.graph.files.len(), 1);
    // `-src` as the last option names no directory.
    let project = open_manifest(
        &with_options("vanilla", r#""-src""#),
        &[("proj/progs.src", "x.dat a.qc"), ("proj/a.qc", "")],
    )
    .unwrap();
    assert_eq!(project.modules[0].src, Path::new("proj/progs.src"));
}

// spec PRJ-2.18: the options `quakec-ide build` gives follow each module's own
#[test]
fn extra_options_follow_the_modules() {
    let all = [
        ("proj/quakec.toml", with_options("fteqcc", r#""-DA""#)),
        ("proj/progs.src", "x.dat a.qc".to_owned()),
        ("proj/a.qc", String::new()),
    ];
    let files: Vec<(&str, &str)> = all.iter().map(|(p, t)| (*p, t.as_str())).collect();
    let extra = ["-DB=2".to_owned()];
    let opening = |options| Opening {
        options,
        ..Opening::default()
    };
    let project = opening(&extra)
        .open_dir(&mut loader(&files), Path::new("proj"))
        .unwrap();
    let module = &project.modules[0];
    assert_eq!(module.options, ["-DA", "-DB=2"]);
    assert_eq!(module.defines.len(), 2);
    let refused = opening(&["-E".to_owned()]).open_dir(&mut loader(&files), Path::new("proj"));
    assert!(matches!(
        refused,
        Err(ProjectError::Manifest {
            error: ManifestError::BadOption { .. },
            ..
        })
    ));
}

// spec PRJ-4.16: with `-Facc` or `-std=reacc`, a module whose source is missing compiles the `.qc`
// files of the source's directory, ignoring case in their names' order and in the extension
#[test]
fn facc_lists_the_qc_files_when_there_is_no_source() {
    let files = [
        ("proj/b.QC", ""),
        ("proj/A.qc", ""),
        ("proj/c.qc", ""),
        ("proj/d.qcx", ""),
        ("proj/.qc", ""),
        ("proj/sub/e.qc", ""),
    ];
    for option in ["\"-Facc\"", "\"-std=reacc\""] {
        let project = open_manifest(&with_options("fteqcc", option), &files).unwrap();
        let module = &project.modules[0];
        let names: Vec<_> = module.graph.files.iter().map(|f| f.path.clone()).collect();
        assert_eq!(
            names,
            ["proj/A.qc", "proj/b.QC", "proj/c.qc"].map(PathBuf::from),
            "{option}"
        );
        assert!(module.graph.diagnostics.is_empty(), "{option}");
    }
    // `-Fno-acc` after it, and a source that is there, read the source.
    let off = open_manifest(&with_options("fteqcc", r#""-Facc", "-Fno-acc""#), &files).unwrap();
    assert_eq!(off.modules[0].graph.files.len(), 0);
    let source = [
        ("proj/progs.src", "x.dat c.qc"),
        ("proj/c.qc", ""),
        ("proj/A.qc", ""),
    ];
    let read = open_manifest(&with_options("fteqcc", r#""-Facc""#), &source).unwrap();
    assert_eq!(read.modules[0].graph.files.len(), 1);
}

// spec PRJ-4.16: with no `.qc` file either, the module's error is FTEQCC's "Couldn't find any qc
// files."
#[test]
fn facc_with_no_qc_file_is_an_error() {
    let project =
        open_manifest(&with_options("fteqcc", r#""-Facc""#), &[("proj/a.txt", "")]).unwrap();
    let messages: Vec<&str> = project.modules[0]
        .graph
        .diagnostics
        .iter()
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(messages, ["module ssqc: Couldn't find any qc files."]);
}

// spec PRJ-2.18: a project with no quakec.toml, and its file graphs, are read in the dialect it
// is given, its modules built with the options, whose `-D` and `-I` are their defines and include
// directories, and an option that chooses the files is the project's error
#[test]
fn a_bare_project_takes_options_in_its_dialect() {
    let files = [("bare/progs.src", "x.dat a.qc"), ("bare/a.qc", "")];
    let options = ["-DX=1".to_owned(), "-Iinc".to_owned()];
    let opening = Opening {
        options: &options,
        bare_dialect: Dialect::Fteqcc,
    };
    let project = (opening)
        .open_dir(&mut loader(&files), Path::new("bare"))
        .unwrap();
    assert_eq!(project.dialect, Dialect::Fteqcc);
    let module = &project.modules[0];
    assert_eq!(module.dialect, Dialect::Fteqcc);
    assert_eq!(module.options, options);
    assert_eq!(module.defines.len(), 1);
    assert_eq!(module.include_dirs, [PathBuf::from("bare/inc")]);
    // Its file graph is read in that dialect too, with the defines: the `#ifdef X` brings
    // `b.qc` in and `#merge` reads its progs into the build (FTEF-14.93).
    let read = [
        ("bare/progs.src", "x.dat a.qc"),
        (
            "bare/a.qc",
            "#merge \"m.dat\"\n#ifdef X\n#include \"b.qc\"\n#endif\n",
        ),
        ("bare/b.qc", ""),
        ("bare/m.dat", "progs"),
    ];
    let graph = |opening: Opening<'_>| {
        let project = opening
            .open_dir(&mut loader(&read), Path::new("bare"))
            .unwrap();
        let graph = project.modules[0].graph.clone();
        let files: Vec<PathBuf> = graph.files.iter().map(|f| f.path.clone()).collect();
        (files, graph.build_files.keys().cloned().collect::<Vec<_>>())
    };
    assert_eq!(
        graph(opening),
        (
            vec![PathBuf::from("bare/a.qc"), PathBuf::from("bare/b.qc")],
            vec![PathBuf::from("bare/m.dat")]
        )
    );
    assert_eq!(
        graph(Opening::default()),
        (vec![PathBuf::from("bare/a.qc")], Vec::new())
    );
    let refused = ["-srcfile".to_owned()];
    let error = (Opening {
        options: &refused,
        ..opening
    })
    .open_dir(&mut loader(&files), Path::new("bare"))
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "option \"-srcfile\" chooses the files or the output, which progs.src and the build \
         directory give"
    );
    // id's `-src DIR` reads the bare project's source from DIR.
    let sub = [("bare/sub/progs.src", "x.dat a.qc"), ("bare/sub/a.qc", "")];
    let src = ["-src".to_owned(), "sub".to_owned()];
    let project = (Opening {
        options: &src,
        ..Opening::default()
    })
    .open_dir(&mut loader(&sub), Path::new("bare"))
    .unwrap();
    assert_eq!(project.modules[0].src, Path::new("bare/sub/progs.src"));
}

// spec PRJ-2.19: a GMQCC module reads `gmqcc.ini` in its source's directory, or the file
// `-config=FILE` names, each setting an option after its own, its message a warning at its line
// spec QCD-7.122: W0403 is a warning with GMQCC's text of its settings file
#[test]
fn a_gmqcc_module_reads_its_settings_file() {
    let manifest = "[[module]]\nkind = \"ssqc\"\nsrc = \"qc/progs.src\"\ndialect = \"gmqcc\"\n\
        options = [\"-Wall\"]\n";
    let files = [
        ("proj/qc/progs.src", "x.dat\na.qc\n"),
        ("proj/qc/a.qc", ""),
        (
            "proj/qc/gmqcc.ini",
            "[warnings]\nMISSING_RETURN_VALUES = 0\nBOGUS = 1\n",
        ),
    ];
    let project = open_manifest(manifest, &files).unwrap();
    let module = &project.modules[0];
    assert_eq!(module.options, ["-Wall", "-Wno-missing-return-values"]);
    let warned: Vec<_> = module
        .graph
        .diagnostics
        .iter()
        .map(|d| (d.code, d.message.as_str(), d.file.as_path(), d.line))
        .collect();
    assert_eq!(
        warned,
        [(
            crate::Code::W0403,
            "invalid_variable `BOGUS` in section: `warnings`",
            Path::new("proj/qc/gmqcc.ini"),
            2
        )]
    );
    assert!(!crate::Code::W0403.is_error());

    let named = "[[module]]\nkind = \"ssqc\"\nsrc = \"qc/progs.src\"\ndialect = \"gmqcc\"\n\
        options = [\"-config=other.cfg\"]\n";
    let other = [
        ("proj/qc/progs.src", "x.dat\na.qc\n"),
        ("proj/qc/a.qc", ""),
        ("proj/qc/gmqcc.ini", "[flags]\nLNO = 1\n"),
        ("proj/qc/gmqcc.cfg", "[flags]\nUTF8 = 1\n"),
        ("proj/qc/other.cfg", "[flags]\nFTEPP = 0\n"),
    ];
    let project = open_manifest(named, &other).unwrap();
    assert_eq!(
        project.modules[0].options,
        ["-config=other.cfg", "-fno-ftepp"]
    );
    let fallback = [
        ("proj/qc/progs.src", "x.dat\na.qc\n"),
        ("proj/qc/a.qc", ""),
        ("proj/qc/gmqcc.cfg", "[flags]\nUTF8 = 1\n"),
    ];
    let gmqcc = "[[module]]\nkind = \"ssqc\"\nsrc = \"qc/progs.src\"\ndialect = \"gmqcc\"\n";
    let project = open_manifest(gmqcc, &fallback).unwrap();
    assert_eq!(project.modules[0].options, ["-futf8"]);
    let bare = [
        ("proj/progs.src", "x.dat\na.qc\n"),
        ("proj/a.qc", ""),
        ("proj/gmqcc.ini", "[flags]\nUTF8 = 1\n"),
    ];
    let opening = Opening {
        options: &[],
        bare_dialect: Dialect::Gmqcc,
    };
    let project = opening
        .open_dir(&mut loader(&bare), Path::new("proj"))
        .unwrap();
    assert_eq!(project.modules[0].options, ["-futf8"]);
    let fteqcc = "[[module]]\nkind = \"ssqc\"\nsrc = \"qc/progs.src\"\ndialect = \"fteqcc\"\n";
    let project = open_manifest(fteqcc, &fallback).unwrap();
    assert!(project.modules[0].options.is_empty());
    assert!(project.modules[0].graph.diagnostics.is_empty());
}

// spec PRJ-2.24: game takes quake, quakeworld and hexen2; any other value is an error naming
// the three; without it the game is found (PRJ-3.15)
#[test]
fn the_game_key() {
    use qc_progs::Game;
    for (name, game) in [
        ("quake", Game::Quake),
        ("quakeworld", Game::QuakeWorld),
        ("hexen2", Game::Hexen2),
    ] {
        let manifest = format!("[project]\ngame = \"{name}\"\n{ONE_MODULE}");
        let project = open_manifest(&manifest, &[]).unwrap();
        assert_eq!(project.game, Some(game));
    }
    for bad in ["Quake", "qw", "hexen", ""] {
        let error = manifest_error(&format!("[project]\ngame = \"{bad}\"\n{ONE_MODULE}"));
        assert!(matches!(error, ManifestError::Toml { .. }), "{error:?}");
        let message = error.to_string();
        assert!(
            message.contains("`quake`, `quakeworld`, `hexen2`"),
            "{bad}: {message}"
        );
    }
    let error = manifest_error(&format!("[project]\ngame = 1\n{ONE_MODULE}"));
    assert!(matches!(error, ManifestError::Toml { .. }), "{error:?}");
    let project = open_manifest(ONE_MODULE, &[]).unwrap();
    assert_eq!(project.game, None);
}

// spec PRJ-3.15, PRJ-3.7, QW-1.1: a project that names no game is QuakeWorld's when a module
// declares qwprogs.dat, in any case, and its server program is then written as qwprogs.dat;
// Hexen II's and Quake's as progs.dat; a stated game wins over the declared file
#[test]
fn a_qwprogs_project_is_quakeworlds() {
    use qc_progs::Game;
    for declared in ["qwprogs.dat", "../QWPROGS.DAT"] {
        let project =
            open_manifest(ONE_MODULE, &[("proj/progs.src", &format!("{declared}\n"))]).unwrap();
        assert_eq!(
            project.modules[0].stated_game(None),
            Some(Game::QuakeWorld),
            "{declared}"
        );
        assert_eq!(
            project.modules[0].output,
            Path::new("proj/build/proj/qwprogs.dat")
        );
    }
    for declared in ["progs.dat", "qwprogs.dat.bak", "qw/progs.dat"] {
        let project =
            open_manifest(ONE_MODULE, &[("proj/progs.src", &format!("{declared}\n"))]).unwrap();
        assert_eq!(project.modules[0].stated_game(None), None, "{declared}");
        assert_eq!(
            project.modules[0].output,
            Path::new("proj/build/proj").join(PRJ_SSQC_OUTPUT)
        );
    }
    for (game, file) in [("quakeworld", "qwprogs.dat"), ("hexen2", PRJ_SSQC_OUTPUT)] {
        let manifest = format!("[project]\ngame = \"{game}\"\n{ONE_MODULE}");
        let project = open_manifest(&manifest, &[("proj/progs.src", "progs.dat\n")]).unwrap();
        assert_eq!(
            project.modules[0].output,
            Path::new("proj/build/proj").join(file),
            "{game}"
        );
    }
    let manifest = format!("[project]\ngame = \"hexen2\"\n{ONE_MODULE}");
    let project = open_manifest(&manifest, &[("proj/progs.src", "qwprogs.dat\n")]).unwrap();
    assert_eq!(
        project.modules[0].output,
        Path::new("proj/build/proj").join(PRJ_SSQC_OUTPUT)
    );
}

// spec PRJ-2.21: a module's game takes quake, quakeworld and hexen2, and any other value is an
// error naming the three
#[test]
fn a_modules_game_key() {
    use qc_progs::Game;
    for (name, game) in [
        ("quake", Game::Quake),
        ("quakeworld", Game::QuakeWorld),
        ("hexen2", Game::Hexen2),
    ] {
        let manifest = format!("{ONE_MODULE}game = \"{name}\"\n");
        let project = open_manifest(&manifest, &[]).unwrap();
        assert_eq!(project.modules[0].game, Some(game));
    }
    let error = manifest_error(&format!("{ONE_MODULE}game = \"qw\"\n"));
    assert!(matches!(error, ManifestError::Toml { .. }), "{error:?}");
    assert!(
        error
            .to_string()
            .contains("`quake`, `quakeworld`, `hexen2`")
    );
    let project = open_manifest(ONE_MODULE, &[]).unwrap();
    assert_eq!(project.modules[0].game, None);
}

// spec PRJ-2.22: default_module names a module of the project; any other name is an error that
// names the project's modules
#[test]
fn the_default_module_key() {
    let two = "[[module]]\nname = \"lan\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\n\
               [[module]]\nname = \"internet\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n";
    let project = open_manifest(
        &format!("[project]\ndefault_module = \"internet\"\n{two}"),
        &[],
    )
    .unwrap();
    assert_eq!(project.default_module.as_deref(), Some("internet"));
    let error = manifest_error(&format!("[project]\ndefault_module = \"wan\"\n{two}"));
    assert_eq!(
        error,
        ManifestError::UnknownDefaultModule {
            name: "wan".to_owned(),
            modules: vec!["lan".to_owned(), "internet".to_owned()],
        }
    );
    assert!(error.to_string().contains("lan, internet"), "{error}");
    assert_eq!(open_manifest(two, &[]).unwrap().default_module, None);
}

// spec PRJ-3.15: a module's own game wins over the project's and over what its files say, and
// its default output is that game's server program (PRJ-3.7)
#[test]
fn a_modules_own_game_wins() {
    use qc_progs::Game;
    let manifest = format!("[project]\ngame = \"quake\"\n{ONE_MODULE}game = \"quakeworld\"\n");
    let project = open_manifest(&manifest, &[("proj/progs.src", "progs.dat\n")]).unwrap();
    let module = &project.modules[0];
    assert_eq!(module.stated_game(project.game), Some(Game::QuakeWorld));
    assert_eq!(module.output, Path::new("proj/build/proj/qwprogs.dat"));
    let manifest = format!("{ONE_MODULE}game = \"quake\"\n");
    let project = open_manifest(&manifest, &[("proj/progs.src", "qwprogs.dat\n")]).unwrap();
    let module = &project.modules[0];
    assert_eq!(module.stated_game(project.game), Some(Game::Quake));
    assert_eq!(
        module.output,
        Path::new("proj/build/proj").join(PRJ_SSQC_OUTPUT)
    );
    let manifest = format!("[project]\ngame = \"hexen2\"\n{ONE_MODULE}");
    let project = open_manifest(&manifest, &[("proj/progs.src", "qwprogs.dat\n")]).unwrap();
    assert_eq!(
        project.modules[0].stated_game(project.game),
        Some(Game::Hexen2)
    );
}

// spec PRJ-3.7, PRJ-3.15: in a project that names no game, each module's default output is
// its own game's: a Quake module beside a QuakeWorld one writes progs.dat and stays Quake's
#[test]
fn each_module_defaults_its_output_to_its_own_game() {
    use qc_progs::Game;
    let manifest = "[[module]]\nname = \"nq\"\nkind = \"ssqc\"\nsrc = \"nq/progs.src\"\n\n\
                    [[module]]\nname = \"qw\"\nkind = \"ssqc\"\nsrc = \"qw/progs.src\"\n";
    let project = open_manifest(
        manifest,
        &[
            ("proj/nq/progs.src", "../progs.dat\n"),
            ("proj/qw/progs.src", "../qwprogs.dat\n"),
        ],
    )
    .unwrap();
    let outputs: Vec<_> = project
        .modules
        .iter()
        .map(|module| (module.output.clone(), module.stated_game(None)))
        .collect();
    assert_eq!(
        outputs,
        [
            (Path::new("proj/build/proj").join(PRJ_SSQC_OUTPUT), None),
            (
                Path::new("proj/build/proj/qwprogs.dat").to_path_buf(),
                Some(Game::QuakeWorld)
            ),
        ]
    );
}

// spec PRJ-2.23: stating a module's game sets `game` in its own [[module]] table, keeps every
// other line as written, and the project read again has it
#[test]
fn a_modules_game_is_written_into_its_table() {
    use qc_progs::Game;
    let text = "# the lan build\n[[module]]\nname = \"lan\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\n\
                [[module]]\nname = \"internet\" # online\nkind = \"ssqc\"\nsrc = \"progs.src\"\n";
    let project = open_manifest(text, &[("proj/progs.src", "progs.dat\n")]).unwrap();
    let written = project
        .stating_games(
            Some(text),
            &[("internet".to_owned(), Game::QuakeWorld)],
            None,
        )
        .unwrap();
    assert!(written.starts_with("# the lan build\n"), "{written}");
    assert!(
        written.contains("name = \"internet\" # online\n"),
        "{written}"
    );
    let again = open_manifest(&written, &[("proj/progs.src", "progs.dat\n")]).unwrap();
    let games: Vec<_> = again.modules.iter().map(|m| m.game).collect();
    assert_eq!(games, [None, Some(Game::QuakeWorld)]);

    let inline = "module = [{ kind = \"ssqc\", src = \"progs.src\" }]\n";
    let project = open_manifest(inline, &[("proj/progs.src", "progs.dat\n")]).unwrap();
    let written = project
        .stating_games(Some(inline), &[("ssqc".to_owned(), Game::Hexen2)], None)
        .unwrap();
    let again = open_manifest(&written, &[("proj/progs.src", "progs.dat\n")]).unwrap();
    assert_eq!(again.modules[0].game, Some(Game::Hexen2));
}

// spec PRJ-2.23: a game for a module the project lacks names its modules; a text that does not
// parse, or declares other modules than the project's, is refused
#[test]
fn stating_a_game_refuses_what_is_not_the_project() {
    use crate::StatingError;
    use qc_progs::Game;
    let project = open_manifest(ONE_MODULE, &[("proj/progs.src", "progs.dat\n")]).unwrap();
    let error = project
        .stating_games(Some(ONE_MODULE), &[("lan".to_owned(), Game::Quake)], None)
        .unwrap_err();
    assert_eq!(
        error,
        StatingError::UnknownModule {
            name: "lan".to_owned(),
            modules: vec!["ssqc".to_owned()],
        }
    );
    assert_eq!(
        error.to_string(),
        "\"lan\" is not a module of the project; its modules are ssqc"
    );
    let quake = [("ssqc".to_owned(), Game::Quake)];
    for text in [
        "[[module]\n",
        "[project]\n",
        "module = 1\n",
        "module = [1]\n",
        "[module]\nkind = \"ssqc\"\n",
        "[[module]]\nkind = \"ssqc\"\n[[module]]\nkind = \"csqc\"\n",
        "module = [{ kind = \"ssqc\" }, { kind = \"csqc\" }]\n",
    ] {
        let error = project.stating_games(Some(text), &quake, None).unwrap_err();
        assert!(
            matches!(error, StatingError::Manifest(_)),
            "{text:?}: {error:?}"
        );
        assert!(error.to_string().starts_with("quakec.toml: "), "{error}");
    }
}

// spec PRJ-2.25: a dialect given is written as the project's: into the [project] table of the
// text, made when there is none, with each module's own dialect removed, and into a bare
// project's new file even when it is vanilla
#[test]
fn a_dialect_given_is_written_as_the_projects() {
    use qc_progs::Game;
    let files = [("proj/progs.src", "progs.dat\n")];
    let project = open_manifest(ONE_MODULE, &files).unwrap();
    let written = project
        .stating_games(Some(ONE_MODULE), &[], Some(Dialect::Fteqcc))
        .unwrap();
    let again = open_manifest(&written, &files).unwrap();
    assert_eq!(again.modules[0].dialect, Dialect::Fteqcc, "{written}");

    let text = "[project]\ndialect = \"fteqcc\" # set by hand\n\n[[module]]\nname = \"lan\"\n\
                kind = \"ssqc\"\nsrc = \"progs.src\"\n";
    let written = open_manifest(text, &files)
        .unwrap()
        .stating_games(
            Some(text),
            &[("lan".to_owned(), Game::Quake)],
            Some(Dialect::Vanilla),
        )
        .unwrap();
    assert_eq!(
        open_manifest(&written, &files).unwrap().modules[0].dialect,
        Dialect::Vanilla,
        "{written}"
    );

    let own = "[[module]]\nname = \"lan\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\
               dialect = \"vanilla\"\n";
    for text in [
        own,
        "module = [{ name = \"lan\", kind = \"ssqc\", src = \"progs.src\", dialect = \"vanilla\" }]\n",
    ] {
        let written = open_manifest(text, &files)
            .unwrap()
            .stating_games(Some(text), &[], Some(Dialect::Fteqcc))
            .unwrap();
        assert_eq!(
            open_manifest(&written, &files).unwrap().modules[0].dialect,
            Dialect::Fteqcc,
            "{written}"
        );
    }

    let bare = open_dir(&mut loader(&files), Path::new("proj")).unwrap();
    let written = bare
        .stating_games(None, &[], Some(Dialect::Vanilla))
        .unwrap();
    assert!(written.contains("dialect = \"vanilla\""), "{written}");
}

// spec PRJ-2.23: a bare project's games are written into a new quakec.toml that declares its
// modules by name, kind, source and dialect, so it opens again as the same project
#[test]
fn a_bare_projects_games_make_its_project_file() {
    use qc_progs::Game;
    let files = [
        ("proj/progs.src", "progs.dat\nworld.qc\n"),
        ("proj/world.qc", ""),
        ("proj/csprogs.src", "csprogs.dat\n"),
    ];
    let opening = Opening {
        options: &[],
        bare_dialect: Dialect::Fteqcc,
    };
    let bare = opening
        .open_dir(&mut loader(&files), Path::new("proj"))
        .unwrap();
    assert_eq!(bare.manifest, None);
    let text = bare
        .stating_games(None, &[("progs".to_owned(), Game::QuakeWorld)], None)
        .unwrap();
    let again = open_manifest(&text, &files).unwrap();
    let shape = |project: &Project| -> Vec<_> {
        project
            .modules
            .iter()
            .map(|m| (m.name.clone(), m.kind, m.src.clone(), m.dialect, m.target))
            .collect()
    };
    assert_eq!(shape(&again), shape(&bare));
    let games: Vec<_> = again.modules.iter().map(|m| m.game).collect();
    assert_eq!(games, [Some(Game::QuakeWorld), None]);

    // Two sources of one relative name: the second is stated by its path in the project.
    let twins = [
        (
            "proj/progs.src",
            "#pragma sourcefile a.src\n#pragma sourcefile a\n",
        ),
        ("proj/a.src", "a.dat\nworld.qc\n"),
        ("proj/a", "b.dat\nworld.qc\n"),
        ("proj/world.qc", ""),
    ];
    let bare = opening
        .open_dir(&mut loader(&twins), Path::new("proj"))
        .unwrap();
    let names: Vec<&str> = bare.modules.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names.first(), Some(&"a"), "{names:?}");
    let text = bare.stating_games(None, &[], None).unwrap();
    let stated: Vec<String> = open_manifest(&text, &twins)
        .unwrap()
        .modules
        .iter()
        .map(|m| m.name.clone())
        .collect();
    assert_eq!(stated, ["a", "a-2"].map(str::to_owned), "{text}");

    let vanilla = open_dir(&mut loader(&files), Path::new("proj")).unwrap();
    let text = vanilla.stating_games(None, &[], None).unwrap();
    assert!(!text.contains("[project]"), "{text}");
    assert_eq!(
        shape(&open_manifest(&text, &files).unwrap()),
        shape(&vanilla)
    );
}

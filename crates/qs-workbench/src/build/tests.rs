// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use std::path::{Path, PathBuf};

use qc_progs::{Progs, ReadOptions};
use qc_project::MemoryLoader;
use qs_commands::{Registry, Session};
use serde_json::json;

use crate::tools::COMPILE;
use crate::{
    BUILD_PROJECT, CHECK_PROJECT, Config, Dialect, Gravity, ModuleBuilt, OPEN_PROJECT, PlaceForm,
    Reported, Workbench, WorkbenchError, register,
};

/// What a test project holds; the default is one that builds.
struct ProjectSpec {
    world: String,
    progs_src: String,
}

impl Default for ProjectSpec {
    fn default() -> Self {
        Self {
            world: "void() worldspawn = { local float x; x = speed * 2; };\n".to_owned(),
            progs_src: "progs.dat\ndefs.qc\nworld.qc\n".to_owned(),
        }
    }
}

/// A fresh directory for the test `name`, where its program is written.
fn root(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("qs-workbench-build-{name}-{}", std::process::id()));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).unwrap();
    }
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A workbench over a bare project in `root`: a `progs.src` listing `defs.qc` and `world.qc`.
fn workbench(root: &Path, spec: &ProjectSpec) -> Workbench<MemoryLoader> {
    let mut loader = MemoryLoader::new();
    for (name, text) in [
        ("progs.src", spec.progs_src.as_str()),
        ("defs.qc", "float speed = 300;\n"),
        ("world.qc", spec.world.as_str()),
    ] {
        loader.insert(root.join(name), text.as_bytes().to_vec());
    }
    Workbench::new(loader, Config::default())
}

fn opened(root: &Path, spec: &ProjectSpec) -> Workbench<MemoryLoader> {
    let mut workbench = workbench(root, spec);
    workbench.open_project(root).unwrap();
    workbench
}

// No spec statement: building or checking needs an open project.
#[test]
fn building_or_checking_needs_a_project() {
    let dir = root("none");
    let mut workbench = workbench(&dir, &ProjectSpec::default());
    assert!(matches!(workbench.build(), Err(WorkbenchError::NoProject)));
    assert!(matches!(workbench.check(), Err(WorkbenchError::NoProject)));
    assert_eq!(WorkbenchError::NoProject.to_string(), "no project is open");
}

// spec PRJ-3.7, LNO-1.4: a bare project's module is written to `build/<mod>/progs.dat`, and its
// line map beside it with the extension `.lno`
#[test]
fn a_module_is_written_to_its_output_with_its_line_map() {
    let dir = root("ok");
    let mut workbench = opened(&dir, &ProjectSpec::default());
    let built = workbench.build().unwrap();
    // The mod is named after the project directory (PRJ-2.3).
    let output = dir
        .join("build")
        .join(dir.file_name().unwrap())
        .join("progs.dat");
    assert_eq!(built.len(), 1);
    assert_eq!(built[0].output, output);
    assert!(built[0].built);
    assert!(built[0].problems.is_empty(), "{:?}", built[0].problems);
    let progs = std::fs::read(&output).unwrap();
    // The test project declares no system globals, so its header's CRC is not id's (PROGS-15.8).
    let options = ReadOptions::UNCHECKED;
    let read = Progs::read_with(&progs, options).unwrap();
    assert!(
        read.functions()
            .iter()
            .any(|f| read.string(f.s_name) == Some(&b"worldspawn"[..]))
    );
    assert!(
        std::fs::read(output.with_extension("lno"))
            .unwrap()
            .starts_with(b"LNOF")
    );
}

// spec PRJ-3.7: a module with an error writes nothing, and its error is placed in its file
#[test]
fn a_module_with_an_error_writes_nothing() {
    let dir = root("error");
    let spec = ProjectSpec {
        world: "void() worldspawn = {\n  missing = 1;\n};\n".to_owned(),
        ..ProjectSpec::default()
    };
    let mut workbench = opened(&dir, &spec);
    let built = workbench.build().unwrap();
    assert!(!built[0].built);
    assert!(!built[0].output.exists());
    let error = &built[0].problems[0];
    assert_eq!(error.gravity, Gravity::Error);
    let place = error.place.as_ref().unwrap();
    assert_eq!(place.path, dir.join("world.qc"));
    assert_eq!((place.location.line(), place.location.column()), (2, 3));
    let checked = workbench.check().unwrap();
    assert!(
        checked
            .iter()
            .any(|p| p.gravity == Gravity::Error && p.code == error.code)
    );
}

// No spec statement: the build compiles the editor's text of an open file, not the disk's.
#[test]
fn the_build_compiles_the_editors_text() {
    let dir = root("edited");
    let mut workbench = opened(&dir, &ProjectSpec::default());
    workbench
        .update(
            &dir.join("world.qc"),
            b"void() worldspawn = { nope(); };\n".to_vec(),
        )
        .unwrap();
    assert!(!workbench.build().unwrap()[0].built);
    workbench
        .update(&dir.join("world.qc"), b"void() worldspawn = {};\n".to_vec())
        .unwrap();
    assert!(workbench.build().unwrap()[0].built);
}

// No spec statement: `project.build` and `project.check` run through the registry, as the
// window, the command line and the agent run them.
#[test]
fn build_and_check_are_commands() {
    let dir = root("commands");
    let mut registry = Registry::new();
    register(&mut registry).unwrap();
    let mut session = Session::new(workbench(&dir, &ProjectSpec::default()), registry);
    session
        .execute(OPEN_PROJECT, json!({ "path": dir }))
        .unwrap();
    let built: Vec<ModuleBuilt> =
        serde_json::from_value(session.execute(BUILD_PROJECT, json!({})).unwrap()).unwrap();
    assert!(built[0].built);
    let checked: Vec<Reported> =
        serde_json::from_value(session.execute(CHECK_PROJECT, json!({})).unwrap()).unwrap();
    assert!(checked.is_empty(), "{checked:?}");
    assert_eq!(session.undo_depth(), 0, "neither is a change to undo");
    assert!(session.execute(BUILD_PROJECT, json!({ "x": 1 })).is_err());
}

// spec PRJ-1.9: a dialect the editor gives is the build's too (PRJ-2.17), and a vanilla build of
// FTEQCC's QuakeC fails with a warning naming the dialect the project may need
#[test]
fn the_build_reads_the_project_in_the_editors_dialect() {
    let dir = root("dialect");
    let spec = ProjectSpec {
        world: "void() worldspawn = { float x = 1; x += 2; };\n".to_owned(),
        ..ProjectSpec::default()
    };
    let mut vanilla = workbench(&dir, &spec);
    vanilla.set_config(Config {
        dialect: Some(Dialect::Vanilla),
        ..Config::default()
    });
    vanilla.open_project(&dir).unwrap();
    let built = vanilla.build().unwrap();
    assert!(!built[0].built);
    let last = built[0].problems.last().unwrap();
    assert_eq!(
        (last.code.as_str(), last.gravity),
        ("dialect", Gravity::Warning)
    );
    assert!(
        last.message
            .starts_with("the project may need `dialect = \"fteqcc\"`"),
        "{}",
        last.message
    );
    // With no dialect given the bare project is read as FTEQCC's (PRJ-1.8).
    assert!(opened(&dir, &spec).build().unwrap()[0].built);
    let mut fte = workbench(&dir, &spec);
    fte.set_config(Config {
        dialect: Some(Dialect::Fteqcc),
        ..Config::default()
    });
    fte.open_project(&dir).unwrap();
    assert!(fte.build().unwrap()[0].built);
}

/// A workbench over `spec`'s bare project, read in the FTEQCC dialect for the KEX rerelease.
fn for_kex(dir: &Path, spec: &ProjectSpec) -> Workbench<MemoryLoader> {
    let mut workbench = workbench(dir, spec);
    workbench.set_config(Config {
        dialect: Some(Dialect::Fteqcc),
        target: Some(qc_project::Target::Rerelease),
        ..Config::default()
    });
    workbench.open_project(dir).unwrap();
    workbench
}

// spec ENGT-3.12: a program for KEX is written as the rerelease's build makes it, a `$` key
// string as it is
#[test]
fn a_kex_program_keeps_its_localized_keys() {
    let dir = root("kex");
    let spec = ProjectSpec {
        world: "string msg;\nvoid() worldspawn = { msg = \"$qc_need_silver_key\"; };\n".to_owned(),
        ..ProjectSpec::default()
    };
    let mut workbench = for_kex(&dir, &spec);
    let built = workbench.build().unwrap();
    assert!(built[0].built, "{:?}", built[0].problems);
    let progs = std::fs::read(&built[0].output).unwrap();
    let read = Progs::read_with(&progs, ReadOptions::UNCHECKED).unwrap();
    assert_eq!(read.header().version, 6);
    assert!(
        progs
            .windows(b"$qc_need_silver_key\0".len())
            .any(|w| w == b"$qc_need_silver_key\0")
    );
}

// spec ENGT-3.12: a program KEX cannot load, more globals than a version 6 statement reaches,
// is refused with the reason and not written
#[test]
fn a_program_kex_cannot_load_is_not_written() {
    use std::fmt::Write as _;
    let dir = root("kex-refused");
    let mut world = String::new();
    for n in 0..33_000 {
        writeln!(world, "float g{n};").unwrap();
    }
    world.push_str("void() worldspawn = { g0 = 1; };\n");
    let spec = ProjectSpec {
        world,
        ..ProjectSpec::default()
    };
    let mut workbench = for_kex(&dir, &spec);
    let built = workbench.build().unwrap();
    assert!(!built[0].built);
    let refused = built[0]
        .problems
        .iter()
        .find(|p| p.code == "target")
        .unwrap();
    assert_eq!(refused.gravity, Gravity::Error);
    assert!(
        refused
            .message
            .contains("a version 6 statement reaches 32768"),
        "{}",
        refused.message
    );
    assert!(!built[0].output.exists(), "nothing written");
}

// spec PRJ-6.5, PRJ-6.6: a module whose progs.src names a file that cannot be read reports the
// graph's E0402 and writes nothing, as `project.check` reports it
#[test]
fn a_missing_source_file_stops_the_build() {
    let dir = root("missing");
    let spec = ProjectSpec {
        progs_src: "progs.dat\ndefs.qc\nworld.qc\nmissing.qc\n".to_owned(),
        ..ProjectSpec::default()
    };
    let mut workbench = opened(&dir, &spec);
    let built = workbench.build().unwrap();
    assert_eq!(built.len(), 1);
    assert!(!built[0].built);
    let problem = &built[0].problems[0];
    assert_eq!(problem.code, "E0402");
    assert_eq!(problem.gravity, Gravity::Error);
    assert!(
        problem.message.contains("missing.qc"),
        "{}",
        problem.message
    );
    let place = problem.place.as_ref().unwrap();
    assert!(place.path.ends_with("progs.src"));
    assert_eq!(place.location.line(), 4);
    assert!(!built[0].output.exists());
}

// spec PRJ-5.2: a file a list-form progs.src includes is compiled at that point, under each
// dialect: its errors are the check's and the build's, and without them its functions are in
// the program
#[test]
fn a_file_a_list_includes_is_compiled() {
    for dialect in [Dialect::Vanilla, Dialect::Fteqcc] {
        let dir = root(&format!("include-{dialect:?}"));
        let open = |world: &str| {
            let spec = ProjectSpec {
                world: world.to_owned(),
                progs_src: "progs.dat\ndefs.qc\n#include \"world.qc\"\n".to_owned(),
            };
            let mut workbench = workbench(&dir, &spec);
            workbench.set_config(Config {
                dialect: Some(dialect),
                ..Config::default()
            });
            workbench.open_project(&dir).unwrap();
            workbench
        };
        let mut broken = open("void() worldspawn = { x = ; };\n");
        let problems = broken.check().unwrap();
        assert!(
            problems.iter().any(|p| p.gravity == Gravity::Error
                && p.place
                    .as_ref()
                    .is_some_and(|place| place.path.ends_with("world.qc"))),
            "{dialect:?}: {problems:?}"
        );
        assert!(!broken.build().unwrap()[0].built, "{dialect:?}");
        let mut fine = open("void() worldspawn = { speed = 1; };\n");
        let built = fine.build().unwrap();
        assert!(built[0].built, "{dialect:?}: {:?}", built[0].problems);
        let progs = std::fs::read(&built[0].output).unwrap();
        let options = ReadOptions::UNCHECKED;
        let read = Progs::read_with(&progs, options).unwrap();
        assert!(
            read.functions()
                .iter()
                .any(|f| read.string(f.s_name) == Some(&b"worldspawn"[..])),
            "{dialect:?}"
        );
    }
}

// spec PRJ-6.6: an include in a file the compiler reads is the compiler's to judge: one a false
// `#ifdef` skips builds, and one that is read and missing is the compiler's E0111, not written
#[test]
fn an_include_in_a_compiled_file_is_the_compilers() {
    let dir = root("include-in-qc");
    let skipped = ProjectSpec {
        world: "#ifdef NOPE\n#include \"missing.qc\"\n#endif\nvoid() worldspawn = {};\n".to_owned(),
        ..ProjectSpec::default()
    };
    let built = opened(&dir, &skipped).build().unwrap();
    assert!(built[0].built, "{:?}", built[0].problems);
    let read = ProjectSpec {
        world: "#include \"missing.qc\"\nvoid() worldspawn = {};\n".to_owned(),
        ..ProjectSpec::default()
    };
    let built = opened(&dir, &read).build().unwrap();
    assert!(!built[0].built);
    assert!(
        built[0].problems.iter().any(|p| p.code == "E0111"),
        "{:?}",
        built[0].problems
    );
}

// spec FTEF-21.41: a dump flag's file is written beside the program, named after it, and
// `dumpfilenames`' lists are what the build printed
#[test]
fn dumps_are_written_beside_the_program() {
    let dir = root("dumps");
    let spec = ProjectSpec {
        world: "#pragma flag enable dumpfields\n#pragma flag enable dumpfilenames\n\
                void(string s) precache_sound = #19;\n\
                void() worldspawn = { precache_sound(\"a.wav\"); };\n"
            .to_owned(),
        ..ProjectSpec::default()
    };
    let mut fte = workbench(&dir, &spec);
    fte.set_config(Config {
        dialect: Some(Dialect::Fteqcc),
        ..Config::default()
    });
    fte.open_project(&dir).unwrap();
    let built = fte.build().unwrap();
    assert!(built[0].built, "{:?}", built[0].problems);
    let mut fields = built[0].output.clone().into_os_string();
    fields.push(".fld");
    assert_eq!(std::fs::read(fields).unwrap(), b"    0 : (void) \n");
    assert!(
        built[0].printed.contains("\nFile lists:\npak0:\na.wav\n\n"),
        "{}",
        built[0].printed
    );
}

// spec FTEF-21.44: a `#message` prints its place and text as the file is read, in msvcstyle's
// form once that flag is on
// spec FTEF-21.45: under `debugmacros` a use of a macro with parameters prints its name and the
// text after its arguments
#[test]
fn the_preprocessor_prints_as_it_reads() {
    let dir = root("printing");
    let spec = ProjectSpec {
        world: "#message hello\n#define TWO(a) (a+a)\n#define ONE 1\n\
                #pragma flag enable debugmacros\nfloat y = TWO(3) + ONE;\n\
                #pragma flag enable msvcstyle\n#message styled\nvoid() worldspawn = {};\n"
            .to_owned(),
        ..ProjectSpec::default()
    };
    let mut fte = workbench(&dir, &spec);
    fte.set_config(Config {
        dialect: Some(Dialect::Fteqcc),
        ..Config::default()
    });
    fte.open_project(&dir).unwrap();
    let built = fte.build().unwrap();
    assert!(built[0].built, "{:?}", built[0].problems);
    let printed = &built[0].printed;
    let lines: Vec<&str> = printed.lines().collect();
    assert!(lines[0].ends_with(":1: #message:  hello"), "{printed}");
    assert!(lines[1].ends_with(":5: macro TWO:  + ONE;"), "{printed}");
    assert!(
        lines.iter().any(|l| l.ends_with("(7) : #message:  styled")),
        "{printed}"
    );
    assert!(!printed.contains("macro ONE"), "{printed}");
}

// spec FTEF-21.44: a problem found where `msvcstyle` is on is written in MSVC's form, one found
// before it in the default form
#[test]
fn msvcstyle_sets_the_form_of_the_problems_after_it() {
    let dir = root("msvcstyle");
    let spec = ProjectSpec {
        world: "float x;\nvoid() a = { x == 1; };\n#pragma flag enable msvcstyle\n\
                void() worldspawn = { x == 2; };\n"
            .to_owned(),
        ..ProjectSpec::default()
    };
    let mut fte = workbench(&dir, &spec);
    fte.set_config(Config {
        dialect: Some(Dialect::Fteqcc),
        ..Config::default()
    });
    fte.open_project(&dir).unwrap();
    let built = fte.build().unwrap();
    let forms: Vec<(u32, PlaceForm)> = built[0]
        .problems
        .iter()
        .filter(|p| p.code == "W0313")
        .map(|p| (p.place.as_ref().unwrap().location.line(), p.form))
        .collect();
    assert_eq!(forms, [(2, PlaceForm::Gnu), (4, PlaceForm::Msvc)]);
}

// spec FTEF-21.46: under `verbose`, from `-v` or the pragma, the build prints the locals' layout,
// the target's line, the tables' sizes, then the file's size, the line map and "Compile
// Complete"; without it, none of them
#[test]
fn verbose_prints_the_statistics() {
    let build = |world: &str, options: &[&str]| {
        let dir = root(&format!("verbose{}", options.len()));
        let spec = ProjectSpec {
            world: world.to_owned(),
            ..ProjectSpec::default()
        };
        let mut fte = workbench(&dir, &spec);
        fte.set_config(Config {
            dialect: Some(Dialect::Fteqcc),
            options: options.iter().map(|o| (*o).to_owned()).collect(),
            ..Config::default()
        });
        fte.open_project(&dir).unwrap();
        fte.build().unwrap().remove(0)
    };
    let world = "void() worldspawn = { local float a; a = 1; };\n";
    let quiet = build(world, &[]);
    assert!(quiet.built, "{:?}", quiet.problems);
    assert_eq!(quiet.printed, "");
    let loud = build(world, &["-v"]);
    let size = std::fs::metadata(&loud.output).unwrap().len();
    let printed = &loud.printed;
    assert!(
        printed.starts_with(
            "0 shared locals, 1 private, 1 total\nProgs should run on any QuakeC VM\n"
        ),
        "{printed}"
    );
    assert!(
        printed.contains(" numstatements (of 1048576)\n"),
        "{printed}"
    );
    assert!(
        printed.ends_with(&format!(
            "{size:6} TOTAL SIZE\nWriting {} for debugging\nCompile Complete\n\n",
            loud.output.with_extension("lno").display()
        )),
        "{printed}"
    );
    let pragma = build(
        &format!("#pragma flag enable verbose\n{world}"),
        &["-Fno-verbose"],
    );
    assert!(
        pragma.printed.contains("Compile Complete"),
        "{}",
        pragma.printed
    );
}

/// A workbench over a GMQCC project in `root`: `quakec.toml` and each `(name, text)` file.
fn gmqcc_project(root: &Path, files: &[(&str, &str)]) -> Workbench<MemoryLoader> {
    let mut loader = MemoryLoader::new();
    for (name, text) in files {
        loader.insert(root.join(name), text.as_bytes().to_vec());
    }
    let mut workbench = Workbench::new(loader, Config::default());
    workbench.open_project(root).unwrap();
    workbench
}

// No spec statement: a GMQCC module with an error gets the same diagnostics from the build as
// from the editor's check (COMP-2).
#[test]
fn a_gmqcc_modules_errors_are_the_checks() {
    let dir = root("gmqcc-error");
    let mut workbench = gmqcc_project(
        &dir,
        &[
            (
                "quakec.toml",
                "[project]\ndialect = \"gmqcc\"\n[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n",
            ),
            ("progs.src", "progs.dat\nworld.qc\n"),
            (
                "world.qc",
                "void worldspawn() {\n  float x = 1;\n  missing = x;\n  x += \"a\";\n}\n",
            ),
        ],
    );
    let built = workbench.build().unwrap();
    assert!(!built[0].built);
    let errors = |problems: &[Reported]| {
        let mut out: Vec<_> = problems
            .iter()
            .filter(|p| p.gravity == Gravity::Error)
            .map(|p| (p.code.clone(), p.message.clone(), p.place.clone()))
            .collect();
        out.sort_by(|a, b| format!("{a:?}").cmp(&format!("{b:?}")));
        out
    };
    let from_build = errors(&built[0].problems);
    assert!(!from_build.is_empty());
    assert!(
        from_build.iter().all(|(code, ..)| code != "internal"),
        "{from_build:?}"
    );
    assert_eq!(from_build, errors(&workbench.check().unwrap()));
}

// spec PRJ-3.7: a GMQCC project's server, client and menu modules are each written, and no
// problem says the compiler stopped
#[test]
fn a_gmqcc_project_builds_its_three_modules() {
    let dir = root("gmqcc-three");
    let mut workbench = gmqcc_project(
        &dir,
        &[
            (
                "quakec.toml",
                "[project]\ndialect = \"gmqcc\"\n\
                 [[module]]\nkind = \"ssqc\"\nsrc = \"server/progs.src\"\n\
                 [[module]]\nkind = \"csqc\"\nsrc = \"client/progs.src\"\n\
                 [[module]]\nkind = \"menuqc\"\nsrc = \"menu/progs.src\"\n",
            ),
            ("server/progs.src", "../progs.dat\nmain.qc\n"),
            (
                "server/main.qc",
                "entity self;\nvoid main() {}\nvoid worldspawn() { float x = 2; x *= 3; }\n",
            ),
            ("client/progs.src", "../csprogs.dat\nmain.qc\n"),
            (
                "client/main.qc",
                "float time;\nvoid CSQC_Init(float apilevel) { local vector v = '1 2 3'; \
                 time = v.y; }\n",
            ),
            ("menu/progs.src", "../menu.dat\nmain.qc\n"),
            (
                "menu/main.qc",
                "float frame;\nvoid m_init() { for (float i = 0; i < 3; ++i) frame += i; }\n",
            ),
        ],
    );
    let built = workbench.build().unwrap();
    assert_eq!(built.len(), 3);
    let names: Vec<_> = built
        .iter()
        .map(|m| m.output.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["progs.dat", "csprogs.dat", "menu.dat"]);
    for module in &built {
        assert!(module.built, "{}: {:?}", module.name, module.problems);
        assert!(module.output.is_file(), "{}", module.output.display());
        assert!(
            module
                .problems
                .iter()
                .all(|p| !p.message.contains("the compiler stopped")),
            "{}: {:?}",
            module.name,
            module.problems
        );
    }
}

/// A project of two server modules of one source, as Team Fortress builds `lan` and
/// `internet`, each written to a program of its own.
fn two_servers(dir: &Path) -> Workbench<MemoryLoader> {
    gmqcc_project(
        dir,
        &[
            (
                "quakec.toml",
                "[project]\ndialect = \"gmqcc\"\n\
                 [[module]]\nname = \"lan\"\nkind = \"ssqc\"\nsrc = \"lan/progs.src\"\n\
                 output = \"build/lan/progs.dat\"\n\
                 [[module]]\nname = \"internet\"\nkind = \"ssqc\"\nsrc = \"internet/progs.src\"\n\
                 output = \"build/internet/progs.dat\"\n",
            ),
            ("lan/progs.src", "../progs.dat\n../main.qc\n"),
            ("internet/progs.src", "../progs.dat\n../main.qc\n"),
            (
                "main.qc",
                "entity self;\nvoid main() {}\nvoid worldspawn() {}\n",
            ),
        ],
    )
}

// No spec statement: L-152: `project.compile` builds the module named alone, every module
// with none, and refuses a name the project has none of, naming those it has
#[test]
fn compile_builds_the_module_named() {
    let dir = root("compile-one");
    let mut registry = Registry::new();
    register(&mut registry).unwrap();
    let mut session = Session::new(two_servers(&dir), registry);
    let names = session.context().module_names();
    assert_eq!(names.len(), 2, "{names:?}");
    let built = |answer: serde_json::Value| -> Vec<String> {
        answer["modules"]
            .as_array()
            .unwrap()
            .iter()
            .map(|module| module["name"].as_str().unwrap().to_owned())
            .collect()
    };
    let every = session.execute(COMPILE, json!({})).unwrap();
    assert_eq!(built(every), names);
    let second = &names[1];
    let one = session
        .execute(COMPILE, json!({ "module": second }))
        .unwrap();
    assert_eq!(built(one), std::slice::from_ref(second));
    let refused = session
        .execute(COMPILE, json!({ "module": "nope" }))
        .unwrap_err()
        .to_string();
    assert!(
        refused.contains("\"nope\"") && refused.contains(second.as_str()),
        "{refused}"
    );
}

// No spec statement: L-152: the module chosen is the one Play builds and runs; a name the
// project has none of is refused; another project opening forgets the choice, the same one
// opening again keeps it
#[test]
fn the_module_chosen_is_the_one_played() {
    let dir = root("choose-module");
    let mut workbench = two_servers(&dir);
    let names = workbench.module_names();
    let played = |workbench: &mut Workbench<MemoryLoader>| workbench.built_program().unwrap();
    // PRJ-3.11: the game folder is the project's mod, whatever folder the module builds to.
    let mod_name = dir.file_name().unwrap().to_str().unwrap().to_owned();
    let first = played(&mut workbench);
    assert_eq!(first.mod_name, mod_name);
    assert_eq!(
        first.progs,
        dir.join("build").join(&mod_name).join("progs.dat")
    );
    workbench.choose_module(Some(names[1].clone())).unwrap();
    assert_eq!(workbench.module(), Some(names[1].as_str()));
    let built = workbench.build().unwrap();
    let (lan, internet) = (built[0].output.clone(), built[1].output.clone());
    std::fs::remove_file(&lan).unwrap();
    std::fs::remove_file(&internet).unwrap();
    assert_eq!(played(&mut workbench).mod_name, mod_name);
    assert!(internet.exists(), "the module chosen was built");
    assert!(!lan.exists(), "the other module was not built");
    assert!(matches!(
        workbench.choose_module(Some("nope".to_owned())),
        Err(WorkbenchError::UnknownModule { .. })
    ));
    assert_eq!(
        workbench.module(),
        Some(names[1].as_str()),
        "a refusal changes nothing"
    );
    workbench.open_project(&dir).unwrap();
    assert_eq!(
        workbench.module(),
        Some(names[1].as_str()),
        "the same project"
    );
    let other = root("choose-module-other");
    workbench.open_project(&other).unwrap();
    assert_eq!(workbench.module(), None, "another project");
}

// spec PRJ-3.13: opening a project chooses the module its settings keep, which the CLI and MCP
// open as the app does; a kept name the project lacks is not chosen; with none chosen Play
// plays the project's default_module, and a module chosen wins over it
#[test]
fn the_module_kept_and_the_default_are_played() {
    let dir = root("kept-module");
    let settings = qs_settings::project_settings_path(&dir);
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    std::fs::write(&settings, "[game]\nmodule = \"internet\"\n").unwrap();
    let workbench = two_servers(&dir);
    assert_eq!(workbench.module(), Some("internet"));
    assert_eq!(workbench.played_module().as_deref(), Some("internet"));
    std::fs::write(&settings, "[game]\nmodule = \"wan\"\n").unwrap();
    let workbench = two_servers(&dir);
    assert_eq!(workbench.module(), None);
    assert_eq!(workbench.played_module(), None);
    std::fs::remove_file(&settings).unwrap();
    let mut workbench = gmqcc_project(
        &dir,
        &[
            (
                "quakec.toml",
                "[project]\ndialect = \"gmqcc\"\ndefault_module = \"internet\"\n\
                 [[module]]\nname = \"lan\"\nkind = \"ssqc\"\nsrc = \"lan/progs.src\"\n\
                 output = \"build/lan/progs.dat\"\n\
                 [[module]]\nname = \"internet\"\nkind = \"ssqc\"\nsrc = \"internet/progs.src\"\n\
                 output = \"build/internet/progs.dat\"\n",
            ),
            ("lan/progs.src", "../progs.dat\n../main.qc\n"),
            ("internet/progs.src", "../progs.dat\n../main.qc\n"),
            (
                "main.qc",
                "entity self;\nvoid main() {}\nvoid worldspawn() {}\n",
            ),
        ],
    );
    assert_eq!(workbench.played_module().as_deref(), Some("internet"));
    workbench.built_program().unwrap();
    assert!(dir.join("build/internet/progs.dat").exists());
    assert!(
        !dir.join("build/lan/progs.dat").exists(),
        "only the default was built"
    );
    workbench.choose_module(Some("lan".to_owned())).unwrap();
    assert_eq!(workbench.played_module().as_deref(), Some("lan"));
}

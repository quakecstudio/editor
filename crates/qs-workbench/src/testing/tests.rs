// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use std::path::PathBuf;

use qc_progs::{Engine, Game, GameProfile};
use qc_project::{FsLoader, MemoryLoader};
use qs_commands::{Registry, Session};
use qs_sim::scenario::{Check, Report};
use serde_json::json;

use super::{
    RUN_TESTS, RunTestsParams, TestKind, TestResult, TestRun, TestRunError, Verdict,
    scenario_verdict,
};
use crate::map::compile::tests::Context;
use crate::preview::{Preview, PreviewConfig};
use crate::vm_run::VmRunParams;
use crate::vm_run::tests::system_defs;
use crate::{Config, OPEN_PROJECT, Workbench, register, register_preview};

/// What a test project holds; the default has passing, failing and erroring tests, in the
/// vanilla dialect with no project file.
pub(crate) struct ProjectSpec {
    pub(crate) code: String,
    pub(crate) scenarios: Vec<(&'static str, &'static str)>,
    /// The project's `quakec.toml`, when it has one.
    pub(crate) manifest: Option<&'static str>,
    /// Other files of the project, by path under it, with their text.
    pub(crate) extra: Vec<(&'static str, &'static str)>,
}

impl Default for ProjectSpec {
    fn default() -> Self {
        Self {
            code: "\
float counter;\n\
void(string e) error = #10;\n\
void() helper = { counter = counter + 1; };\n\
void() test_adds = { helper(); if (counter != 1) error(\"counter is not 1\"); };\n\
void() test_expects_two = { if (counter != 2) error(\"expected 2\"); };\n\
void(float x) test_takes_a_parameter = {};\n\
void() test_null_entity = { local entity e; e.health = 1; };\n\
void() test_sees_a_fresh_vm = { if (counter != 0) error(\"counter leaked\"); };\n"
                .to_owned(),
            scenarios: Vec::new(),
            manifest: None,
            extra: Vec::new(),
        }
    }
}

/// A fresh directory for test `name` holding `spec`'s scenarios, and a workbench over its
/// project, open; its program is written there.
pub(crate) fn project(name: &str, spec: &ProjectSpec) -> (PathBuf, Workbench<MemoryLoader>) {
    let root = std::env::temp_dir().join(format!(
        "qs-workbench-testing-{name}-{}",
        std::process::id()
    ));
    if root.exists() {
        std::fs::remove_dir_all(&root).unwrap();
    }
    std::fs::create_dir_all(&root).unwrap();
    for (file, text) in &spec.scenarios {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let mut loader = MemoryLoader::new();
    loader.insert(root.join("progs.src"), b"progs.dat\ncode.qc\n".to_vec());
    if let Some(manifest) = spec.manifest {
        loader.insert(root.join("quakec.toml"), manifest.as_bytes().to_vec());
    }
    for (file, text) in &spec.extra {
        loader.insert(root.join(file), text.as_bytes().to_vec());
    }
    loader.insert(
        root.join("code.qc"),
        format!("{}{}", system_defs(), spec.code).into_bytes(),
    );
    let mut workbench = Workbench::new(loader, Config::default());
    workbench.open_project(&root).unwrap();
    (root, workbench)
}

fn verdicts(run: &TestRun) -> Vec<(&str, Verdict)> {
    run.tests
        .iter()
        .map(|test| (test.name.as_str(), test.verdict))
        .collect()
}

// spec QCT-1.1, QCT-2.1, QCT-2.2, QCT-4.1: the test_ functions with no parameters run in the
// order they are defined, each in a fresh VM; one that returns passes, one that calls error
// or stops on a run error fails with the error's message
#[test]
fn unit_tests_are_found_and_judged() {
    let (_, mut workbench) = project("units", &ProjectSpec::default());
    let run = workbench
        .run_tests(&RunTestsParams::default(), &crate::Installs::default())
        .unwrap();
    assert_eq!(
        verdicts(&run),
        [
            ("test_adds", Verdict::Passed),
            ("test_expects_two", Verdict::Failed),
            ("test_null_entity", Verdict::Failed),
            ("test_sees_a_fresh_vm", Verdict::Passed),
        ],
        "helper and test_takes_a_parameter are not tests"
    );
    assert!(run.tests.iter().all(|test| test.kind == TestKind::Unit));
    assert!(
        run.tests[1]
            .message
            .as_deref()
            .unwrap()
            .contains("expected 2"),
        "{:?}",
        run.tests[1].message
    );
    assert!(run.tests[2].message.is_some());
    assert_eq!(run.tests[0].message, None);
    assert!(!run.passed);
    assert_eq!(
        (run.passed_count, run.failed_count, run.skipped_count),
        (2, 2, 0)
    );
}

/// A project of one server program for FTEQW.
const FTEQW: &str = "[project]\ndialect = \"fteqcc\"\ntarget = \"fte\"\n\n\
    [[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n";

// spec FTEVM-1.1: a test runs with its project's engine's opcodes: a program with FTE's passes for
// FTEQW, and stops at the first of them for id's engine
#[test]
fn unit_tests_run_with_the_projects_opcodes() {
    const IDS: &str = "[project]\ndialect = \"fteqcc\"\ntarget = \"quake\"\n\n\
        [[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n";
    let run_for = |name: &str, manifest: &'static str| {
        let spec = ProjectSpec {
            code: "\
#pragma target fte\n\
void(string e) error = #10;\n\
string(float f) ftos = #26;\n\
int many[3];\n\
void() test_points = { int *at = &many[1]; at[1] = 40i + 2i; \
if (many[2] != 42i) error(\"many\"); };\n\
void() test_text = { string s = ftos(7); if (s != \"7\") error(s); };\n"
                .to_owned(),
            manifest: Some(manifest),
            ..ProjectSpec::default()
        };
        let (_, mut workbench) = project(name, &spec);
        workbench
            .run_tests(&RunTestsParams::default(), &crate::Installs::default())
            .unwrap()
    };
    let run = run_for("opcodes-fteqw", FTEQW);
    assert!(run.passed, "{:?}", run.tests);
    let run = run_for("opcodes-ids", IDS);
    let message = run.tests[0].message.as_deref().unwrap();
    assert!(message.contains("Bad opcode"), "{message}");
}

// spec QCT-4.1, FTEVM-17.2: a unit test answers each line that the VM warned with, and passes
// spec BRIDGE-5.1, FTEVM-19.1: `vm.run` sets and answers FTE's numbers
#[test]
fn a_program_for_fteqw_answers_its_warnings_and_numbers() {
    let spec = ProjectSpec {
        code: "#pragma target fte\nvoid(string e) error = #10;\nint bits; __int64 big;\n\
void() test_warns = { bits = -2147418113i; string *at = (string *)&bits; \
if (*at == \"x\") error(\"x\"); };\n\
void() double_it = { big = big + big; };\n"
            .to_owned(),
        manifest: Some(FTEQW),
        ..ProjectSpec::default()
    };
    let (_, mut workbench) = project("warnings-fteqw", &spec);
    let run = workbench
        .run_tests(&RunTestsParams::default(), &crate::Installs::default())
        .unwrap();
    assert!(run.passed, "{:?}", run.tests);
    assert_eq!(run.tests[0].warnings, ["invalid temp string 8000ffff"]);

    let built = workbench.build().unwrap().remove(0).output;
    let bytes = std::fs::read(&built).unwrap();
    let profile = GameProfile::new(Game::Quake, Engine::Fteqw).unwrap();
    let call = |big: serde_json::Value| {
        let params = VmRunParams {
            function: "double_it".to_owned(),
            globals: [("big".to_owned(), big)].into(),
            ..VmRunParams::default()
        };
        params.run(built.clone(), &bytes, profile)
    };
    let ran = call(json!(4_294_967_297_i64)).unwrap();
    assert_eq!(ran.error, None);
    let change = ran.changes.iter().find(|c| c.place == "global big");
    assert_eq!(
        change.unwrap().after,
        json!({ "type": "int64", "value": 8_589_934_594_i64 })
    );
    assert!(call(json!(1.5)).is_err());
}

// spec FTEBI-1.4: a builtin that a program for FTEQW declares by name is found in `vm.run` too
#[test]
fn vm_run_finds_a_builtin_by_its_name() {
    let spec = ProjectSpec {
        code: "#pragma target fte\nfloat(float f) fabs = #0;\nfloat measured;\n\
void() measure = { measured = fabs(-3); };\n"
            .to_owned(),
        manifest: Some(FTEQW),
        ..ProjectSpec::default()
    };
    let (_, mut workbench) = project("named-fteqw", &spec);
    let built = workbench.build().unwrap().remove(0).output;
    let bytes = std::fs::read(&built).unwrap();
    let profile = GameProfile::new(Game::Quake, Engine::Fteqw).unwrap();
    let params = VmRunParams {
        function: "measure".to_owned(),
        ..VmRunParams::default()
    };
    let ran = params.run(built, &bytes, profile).unwrap();
    assert_eq!(ran.error, None);
    let change = ran.changes.iter().find(|c| c.place == "global measured");
    assert_eq!(
        change.unwrap().after,
        json!({ "type": "float", "value": 3.0 })
    );
}

// spec QCT-1.3: a filter keeps the tests whose name contains it
#[test]
fn a_filter_keeps_some_tests() {
    let (_, mut workbench) = project("filter", &ProjectSpec::default());
    let params = RunTestsParams {
        filter: Some("fresh".to_owned()),
        ..RunTestsParams::default()
    };
    let run = workbench
        .run_tests(&params, &crate::Installs::default())
        .unwrap();
    assert_eq!(verdicts(&run), [("test_sees_a_fresh_vm", Verdict::Passed)]);
    assert!(run.passed);
}

// spec QCT-4.1: a project with no tests passes; one where no module builds answers no tests
// but the build's problems
#[test]
fn no_tests_and_no_build() {
    let empty = ProjectSpec {
        code: "void() helper = {};\n".to_owned(),
        ..ProjectSpec::default()
    };
    let (_, mut workbench) = project("empty", &empty);
    let run = workbench
        .run_tests(&RunTestsParams::default(), &crate::Installs::default())
        .unwrap();
    assert!(run.passed && run.tests.is_empty());
    let broken = ProjectSpec {
        code: "void() test_x = { nowhere = 1; };\n".to_owned(),
        ..ProjectSpec::default()
    };
    let (_, mut workbench) = project("broken", &broken);
    let error = workbench
        .run_tests(&RunTestsParams::default(), &crate::Installs::default())
        .unwrap_err();
    assert!(matches!(error, TestRunError::NothingBuilt(_)));
    assert!(error.to_string().contains("nowhere"), "{error}");
    let mut nothing_open = Workbench::new(MemoryLoader::new(), Config::default());
    assert!(matches!(
        nothing_open.run_tests(&RunTestsParams::default(), &crate::Installs::default()),
        Err(TestRunError::Build(_))
    ));
}

// spec QCT-1.2, QCT-3.3: the .scenario files under tests/, at any depth, follow the unit tests
// in name order; with no game, each is skipped, saying why, and the run still passes
#[test]
fn scenario_tests_are_found_and_skipped_without_a_game() {
    let spec = ProjectSpec {
        code: "void() test_one = {};\n".to_owned(),
        scenarios: vec![
            ("tests/start.scenario", "map start\nframes 1\n"),
            ("tests/e1/e1m1.scenario", "map e1m1\nframes 1\n"),
            ("tests/notes.txt", "not a scenario"),
            ("other.scenario", "map start\n"),
        ],
        manifest: None,
        ..ProjectSpec::default()
    };
    let (root, mut workbench) = project("scenarios", &spec);
    let no_game = root.join("no-game-here");
    std::fs::create_dir_all(&no_game).unwrap();
    let params = RunTestsParams {
        game: Some(no_game),
        ..RunTestsParams::default()
    };
    let run = workbench
        .run_tests(&params, &crate::Installs::default())
        .unwrap();
    assert_eq!(
        verdicts(&run),
        [
            ("test_one", Verdict::Passed),
            ("tests/e1/e1m1.scenario", Verdict::Skipped),
            ("tests/start.scenario", Verdict::Skipped),
        ]
    );
    assert!(run.tests[1..].iter().all(|test| {
        test.kind == TestKind::Scenario && test.message.as_deref().is_some_and(|m| !m.is_empty())
    }));
    assert!(run.passed);
    assert_eq!(
        (run.passed_count, run.failed_count, run.skipped_count),
        (1, 0, 2)
    );
}

// spec QCT-3.1, QCT-3.2: with a game folder given, each scenario is played over its files with
// the project's built program; one whose map the game lacks, or whose text does not read,
// fails saying why
// spec SCN-2.7: a map the project compiled is put where the game reads maps first, so it is
// the one played
#[test]
fn scenario_tests_play_over_the_game_given() {
    let spec = ProjectSpec {
        code: String::new(),
        scenarios: vec![
            ("tests/missing_map.scenario", "map nomap\nframes 1\n"),
            ("tests/own.scenario", "map own\nframes 1\n"),
            ("tests/unreadable.scenario", "frobnicate\n"),
        ],
        manifest: None,
        ..ProjectSpec::default()
    };
    let (root, mut workbench) = project("scenarios-game", &spec);
    std::fs::create_dir_all(root.join("maps")).unwrap();
    std::fs::write(root.join("maps/own.bsp"), b"the project's own, and no BSP").unwrap();
    let game = root.join("game");
    std::fs::create_dir_all(game.join("id1")).unwrap();
    // The full game, so a mod may run over it (FS-4.2): id's pop table in gfx/pop.lmp.
    let pop: Vec<u8> = qs_vfs::FS_POP_TABLE
        .iter()
        .flat_map(|value| value.to_be_bytes())
        .collect();
    let pak0 = qs_pak::write_pak(&[(qs_vfs::FS_POP_PATH, pop)]).unwrap();
    std::fs::write(game.join("id1/pak0.pak"), pak0).unwrap();
    let params = RunTestsParams {
        game: Some(game),
        ..RunTestsParams::default()
    };
    let run = workbench
        .run_tests(&params, &crate::Installs::default())
        .unwrap();
    assert_eq!(
        verdicts(&run),
        [
            ("tests/missing_map.scenario", Verdict::Failed),
            ("tests/own.scenario", Verdict::Failed),
            ("tests/unreadable.scenario", Verdict::Failed),
        ]
    );
    let message = |n: usize| run.tests[n].message.clone().unwrap_or_default();
    assert!(
        message(0).contains("maps/nomap.bsp"),
        "the program was found and the map was looked for: {}",
        message(0)
    );
    // The project's own map was found and read: it fails as no BSP, not as missing.
    assert!(!message(1).contains("search path"), "{}", message(1));
    assert!(message(2).starts_with("line 1"), "{}", message(2));
    assert!(!run.passed);
}

// spec PRJ-3.15, SCN-2.9: the scenarios are played over the install of the module played's
// game: a Quake module's over Quake's, though another module of the project is Hexen II's
#[test]
fn scenarios_play_over_the_played_modules_game() {
    let spec = ProjectSpec {
        code: String::new(),
        scenarios: vec![("tests/missing_map.scenario", "map nomap\nframes 1\n")],
        manifest: Some(
            "[[module]]\nname = \"quake\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\n\
             [[module]]\nname = \"hexen\"\nkind = \"ssqc\"\nsrc = \"hexen.src\"\n\
             output = \"build/hexen/progs.dat\"\n",
        ),
        extra: vec![("hexen.src", "progs.dat\nh.hc\n"), ("h.hc", "")],
    };
    let (root, mut workbench) = project("scenarios-module-game", &spec);
    let game = root.join("game");
    std::fs::create_dir_all(game.join("id1")).unwrap();
    let pop: Vec<u8> = qs_vfs::FS_POP_TABLE
        .iter()
        .flat_map(|value| value.to_be_bytes())
        .collect();
    let pak0 = qs_pak::write_pak(&[(qs_vfs::FS_POP_PATH, pop)]).unwrap();
    std::fs::write(game.join("id1/pak0.pak"), pak0).unwrap();
    let params = RunTestsParams {
        game: Some(game),
        ..RunTestsParams::default()
    };
    let run = workbench
        .run_tests(&params, &crate::Installs::default())
        .unwrap();
    let message = run.tests[0].message.clone().unwrap_or_default();
    assert!(
        message.contains("maps/nomap.bsp"),
        "played over Quake's install: {message}"
    );
}

// spec PRJ-2.14: the scenarios of a project built on an add-on are played over the add-on's
// files too: a map only the add-on has is found, where a project naming no base does not
// find it; with a game that lacks the add-on each is skipped, saying which add-on
#[test]
fn scenario_tests_play_over_the_add_on_the_project_is_built_on() {
    const BUILT_ON: &str = "[project]\nmod = \"onpack\"\nbase = \"pack\"\n\n\
        [[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n";
    const ON_THE_GAME: &str =
        "[project]\nmod = \"onpack\"\n\n[[module]]\nkind = \"ssqc\"\nsrc = \"progs.src\"\n";
    let played = |name: &str, manifest: &'static str, with_pack: bool| {
        let spec = ProjectSpec {
            code: String::new(),
            scenarios: vec![("tests/packmap.scenario", "map packmap\nframes 1\n")],
            manifest: Some(manifest),
            ..ProjectSpec::default()
        };
        let (root, mut workbench) = project(name, &spec);
        let game = root.join("game");
        std::fs::create_dir_all(game.join("id1")).unwrap();
        let pop: Vec<u8> = qs_vfs::FS_POP_TABLE
            .iter()
            .flat_map(|value| value.to_be_bytes())
            .collect();
        let pak0 = qs_pak::write_pak(&[(qs_vfs::FS_POP_PATH, pop)]).unwrap();
        std::fs::write(game.join("id1/pak0.pak"), pak0).unwrap();
        if with_pack {
            std::fs::create_dir_all(game.join("pack")).unwrap();
            let map = ("maps/packmap.bsp", b"the add-on's, and no BSP".to_vec());
            let pak = qs_pak::write_pak(&[map]).unwrap();
            std::fs::write(game.join("pack/pak0.pak"), pak).unwrap();
        }
        let params = RunTestsParams {
            game: Some(game),
            ..RunTestsParams::default()
        };
        let run = workbench
            .run_tests(&params, &crate::Installs::default())
            .unwrap();
        let test = run.tests.into_iter().next().unwrap();
        (root, test.verdict, test.message.unwrap_or_default())
    };

    let (root, verdict, message) = played("addon-found", BUILT_ON, true);
    // The add-on's map was found and read: it fails as no BSP, not as missing.
    assert_eq!(verdict, Verdict::Failed);
    assert!(!message.contains("search path"), "{message}");
    assert!(
        root.join("build/run/original/pack").exists(),
        "the add-on is linked"
    );

    let (root, verdict, message) = played("addon-unnamed", ON_THE_GAME, true);
    assert_eq!(verdict, Verdict::Failed);
    assert!(message.contains("maps/packmap.bsp"), "{message}");
    assert!(!root.join("build/run/original/pack").exists());

    let (_, verdict, message) = played("addon-missing", BUILT_ON, false);
    assert_eq!(verdict, Verdict::Skipped);
    assert!(
        message.starts_with("the project is built on \"pack\""),
        "{message}"
    );
}

// spec QCT-3.2: a scenario passes when its report passed, and fails naming each failed
// assertion's line, text and value, and the frame's error
#[test]
fn a_scenario_report_is_a_verdict() {
    let check = |line, passed| Check {
        line,
        text: format!("global g{line} == 1"),
        passed,
        found: "0".to_owned(),
    };
    let passed = Report {
        passed: true,
        frames: 3,
        checks: vec![check(2, true)],
        screenshots: Vec::new(),
        error: None,
    };
    assert_eq!(scenario_verdict(&passed), (Verdict::Passed, None));
    let failed = Report {
        passed: false,
        checks: vec![check(2, true), check(4, false)],
        error: Some("runaway loop".to_owned()),
        ..passed
    };
    assert_eq!(
        scenario_verdict(&failed),
        (
            Verdict::Failed,
            Some("line 4: expect global g4 == 1: found 0\nframe 3: runaway loop".to_owned())
        )
    );
}

// spec QCT-4.2: project.test through the registry, as the palette and the agent run it,
// answers what the workbench answers, outside the undo history
#[test]
fn the_command_answers_the_same() {
    let (_, mut direct) = project("command-direct", &ProjectSpec::default());
    let expected = direct
        .run_tests(&RunTestsParams::default(), &crate::Installs::default())
        .unwrap();
    let (_, mut session) = on_disk("command", &ProjectSpec::default(), None);
    let answered: TestRun =
        serde_json::from_value(session.execute(RUN_TESTS, json!({})).unwrap()).unwrap();
    assert_eq!(answered.tests.len(), expected.tests.len());
    for (got, want) in answered.tests.iter().zip(&expected.tests) {
        assert_eq!(
            (&got.name, got.verdict, got.kind),
            (&want.name, want.verdict, want.kind)
        );
    }
    assert_eq!(session.undo_depth(), 0);
    let filtered: TestRun = serde_json::from_value(
        session
            .execute(RUN_TESTS, json!({ "filter": "adds" }))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        filtered.tests,
        [TestResult {
            kind: TestKind::Unit,
            name: "test_adds".to_owned(),
            verdict: Verdict::Passed,
            message: None,
            warnings: Vec::new(),
        }]
    );
    assert!(session.execute(RUN_TESTS, json!({ "x": 1 })).is_err());
}

/// A session over the project `spec` describes, written to a fresh directory for test `name`
/// and open, with `game` the game folder Play reads from.
fn on_disk(name: &str, spec: &ProjectSpec, game: Option<PathBuf>) -> (PathBuf, Session<Context>) {
    let (root, _) = project(name, spec);
    std::fs::write(root.join("progs.src"), "progs.dat\ncode.qc\n").unwrap();
    std::fs::write(
        root.join("code.qc"),
        format!("{}{}", system_defs(), spec.code),
    )
    .unwrap();
    if let Some(manifest) = spec.manifest {
        std::fs::write(root.join("quakec.toml"), manifest).unwrap();
    }
    for (file, text) in &spec.extra {
        std::fs::write(root.join(file), text).unwrap();
    }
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
        .execute(OPEN_PROJECT, json!({ "path": root }))
        .unwrap();
    (root, session)
}

// spec QCT-3.1: with no game named, project.test plays its scenarios over the game folder Play
// reads from (L-161), not the first install found
#[test]
fn the_command_plays_over_the_game_play_reads() {
    let spec = ProjectSpec {
        code: String::new(),
        scenarios: vec![("tests/start.scenario", "map start\nframes 1\n")],
        manifest: None,
        ..ProjectSpec::default()
    };
    let chosen = std::env::temp_dir().join(format!("qs-workbench-chosen-{}", std::process::id()));
    std::fs::create_dir_all(&chosen).unwrap();
    let (_, mut session) = on_disk("chosen-game", &spec, Some(chosen.clone()));
    let run: TestRun =
        serde_json::from_value(session.execute(RUN_TESTS, json!({})).unwrap()).unwrap();
    let message = run.tests[0].message.clone().unwrap_or_default();
    assert!(
        message.starts_with(&format!("{}: no Quake game here", chosen.display())),
        "{message}"
    );
}

// spec PRJ-3.14: project.test plays over the install of the tested module's own game: a Quake
// module named while the default module plays Hexen II reads the Quake folder
#[test]
fn the_command_plays_over_the_tested_modules_game() {
    let spec = ProjectSpec {
        code: String::new(),
        scenarios: vec![("tests/start.scenario", "map start\nframes 1\n")],
        manifest: Some(
            "[project]\ndefault_module = \"h2\"\n\
             [[module]]\nname = \"nq\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\
             output = \"build/nq/progs.dat\"\n\
             [[module]]\nname = \"h2\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\
             output = \"build/h2/progs.dat\"\ngame = \"hexen2\"\n",
        ),
        ..ProjectSpec::default()
    };
    let chosen = std::env::temp_dir().join(format!("qs-workbench-tested-{}", std::process::id()));
    std::fs::create_dir_all(&chosen).unwrap();
    let (_, mut session) = on_disk("tested-game", &spec, Some(chosen.clone()));
    let run: TestRun = serde_json::from_value(
        session
            .execute(RUN_TESTS, json!({ "module": "nq" }))
            .unwrap(),
    )
    .unwrap();
    let message = run.tests[0].message.clone().unwrap_or_default();
    assert!(
        message.starts_with(&format!("{}: no Quake game here", chosen.display())),
        "{message}"
    );
    // With no module named or chosen, the module tested is the first that builds, a Quake
    // one, so the Quake folder is read though a later module plays Hexen II.
    let spec = ProjectSpec {
        manifest: Some(
            "[[module]]\nname = \"nq\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\
             output = \"build/nq/progs.dat\"\n\
             [[module]]\nname = \"h2\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\
             output = \"build/h2/progs.dat\"\ngame = \"hexen2\"\n",
        ),
        ..spec
    };
    let (_, mut session) = on_disk("first-built-game", &spec, Some(chosen.clone()));
    let run: TestRun =
        serde_json::from_value(session.execute(RUN_TESTS, json!({})).unwrap()).unwrap();
    let message = run.tests[0].message.clone().unwrap_or_default();
    assert!(
        message.starts_with(&format!("{}: no Quake game here", chosen.display())),
        "{message}"
    );
}

// spec PRJ-3.13: `project.test` tests the module its `module` parameter names, else the one Play
// plays, the project's default_module when none is chosen; a name the project lacks is refused
#[test]
fn the_module_tested_is_the_one_played() {
    let spec = ProjectSpec {
        manifest: Some(
            "[project]\ndefault_module = \"b\"\n\
             [[module]]\nname = \"a\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\
             output = \"build/a/progs.dat\"\n\
             [[module]]\nname = \"b\"\nkind = \"ssqc\"\nsrc = \"b.src\"\n\
             output = \"build/b/progs.dat\"\n",
        ),
        extra: vec![
            ("b.src", "progs.dat\ncode.qc\nb.qc\n"),
            ("b.qc", "void() test_only_in_b = {};\n"),
        ],
        ..ProjectSpec::default()
    };
    let (_root, mut workbench) = project("module-tested", &spec);
    let names = |run: &TestRun| run.tests.iter().any(|test| test.name == "test_only_in_b");
    let run = workbench
        .run_tests(&RunTestsParams::default(), &crate::Installs::default())
        .unwrap();
    assert!(names(&run), "the default module is tested");
    let named = RunTestsParams {
        module: Some("a".to_owned()),
        ..RunTestsParams::default()
    };
    assert!(
        !names(
            &workbench
                .run_tests(&named, &crate::Installs::default())
                .unwrap()
        ),
        "the one named"
    );
    workbench.choose_module(Some("a".to_owned())).unwrap();
    let run = workbench
        .run_tests(&RunTestsParams::default(), &crate::Installs::default())
        .unwrap();
    assert!(!names(&run), "the one chosen wins over the default");
    let unknown = RunTestsParams {
        module: Some("c".to_owned()),
        ..RunTestsParams::default()
    };
    assert!(matches!(
        workbench.run_tests(&unknown, &crate::Installs::default()),
        Err(TestRunError::Build(
            crate::WorkbenchError::UnknownModule { .. }
        ))
    ));
}

// spec PRJ-3.13: vm.run calls the function in the program of the module Play plays: the
// project's default_module, else the one chosen
#[test]
fn vm_run_calls_into_the_module_played() {
    let spec = ProjectSpec {
        manifest: Some(
            "[project]\ndefault_module = \"b\"\n\
             [[module]]\nname = \"a\"\nkind = \"ssqc\"\nsrc = \"progs.src\"\n\
             output = \"build/a/progs.dat\"\n\
             [[module]]\nname = \"b\"\nkind = \"ssqc\"\nsrc = \"b.src\"\n\
             output = \"build/b/progs.dat\"\n",
        ),
        extra: vec![
            ("b.src", "progs.dat\ncode.qc\nb.qc\n"),
            ("b.qc", "void() only_in_b = {};\n"),
        ],
        ..ProjectSpec::default()
    };
    let (_root, mut session) = on_disk("vm-run-module", &spec, None);
    let call = json!({ "function": "only_in_b" });
    assert!(
        session.execute("vm.run", call.clone()).is_ok(),
        "the default"
    );
    session
        .execute("project.choose_module", json!({ "module": "a" }))
        .unwrap();
    assert!(session.execute("vm.run", call).is_err(), "the one chosen");
}

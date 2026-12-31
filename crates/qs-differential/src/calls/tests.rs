// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the compiler differential's scripted calls (DIFF-12), on programs `qc-codegen`
//! compiles from a `defs.qc` written from the system globals and fields of EDICT-2 and
//! EDICT-3.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap, index or panic is a failed test"
)]
#![expect(
    clippy::print_stderr,
    reason = "test code: the ignored debug tests print what they replay"
)]

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use qc_codegen::compile_module;
use qc_edict::system::{SYSTEM_FIELDS, SYSTEM_GLOBALS, SystemDefs};
use qc_progs::opcode::Opcode;
use qc_progs::{Definitions, GameProfile, Progs};
use qc_sema::{Db, FileId, ModuleInput};
use qc_types::Etype;
use qc_vm::{ErrorKind, ServerState};

use super::draw::{Draw, Drawer, Name, NameKind, Pools, Rng};
use super::{
    COVERAGE_BAR, CallsError, CodebaseReport, Difference, Engine, Oracle, Report, Value, World,
    coverage, run_calls, run_codebase,
};
use crate::runner::scenarios;
use crate::scenario::{self, Scenario};

/// Quake on vkQuake.
fn vkquake() -> GameProfile {
    GameProfile::new(qc_progs::Game::Quake, qc_progs::Engine::VkQuake).unwrap()
}

/// The type `defs.qc` declares a system variable with.
fn type_name(etype: Etype) -> &'static str {
    match etype {
        Etype::String => "string",
        Etype::Float => "float",
        Etype::Vector => "vector",
        Etype::Entity => "entity",
        Etype::Function => "void()",
        other => panic!("no system variable has type {other:?}"),
    }
}

/// The system part of a `defs.qc`: the globals of EDICT-2.1 and the fields of EDICT-3.1, in
/// slot order, each section closed as id's `defs.qc` closes it.
fn system_defs() -> String {
    let mut text = String::new();
    for var in SYSTEM_GLOBALS {
        writeln!(text, "{} {};", type_name(var.etype), var.name).unwrap();
    }
    text.push_str("void end_sys_globals;\n");
    for var in SYSTEM_FIELDS {
        writeln!(text, ".{} {};", type_name(var.etype), var.name).unwrap();
    }
    text.push_str("void end_sys_fields;\n");
    text.push_str(
        "void(string e) error = #10;\nvoid(entity e) remove = #15;\n\
         void(string s) dprint = #25;\nvoid(float style, string value) lightstyle = #35;\n",
    );
    text
}

/// The bodies of the engine's entry points (EDICT-9.1), so the setup runs.
const ENTRY_POINTS: &str = "void() main = {};\nvoid() StartFrame = {};\n\
    void() info_notnull = {};\n\
    void() PlayerPreThink = {};\nvoid() PlayerPostThink = {};\nvoid() ClientKill = {};\n\
    void() ClientConnect = {};\nvoid() PutClientInServer = {};\n\
    void() ClientDisconnect = {};\nvoid() SetNewParms = {};\nvoid() SetChangeParms = {};\n";

/// Globals after the program's own. `qcc` passes every parameter with `STORE_V`
/// (QC-22), which reads three slots, so a string or float immediate passed last in a program
/// with nothing after it would read past the globals (VM-1.4).
const PADDING: &str = "vector padding;\n";

/// The entry points [`ENTRY_POINTS`] defines that `source` does not.
fn entry_points(source: &str) -> String {
    ENTRY_POINTS
        .lines()
        .filter(|line| {
            let head = line.split('=').next().unwrap_or_default();
            !source.contains(head.trim_end())
        })
        .fold(String::new(), |mut joined, line| {
            _ = writeln!(joined, "{line}");
            joined
        })
}

/// The progs `qc-codegen` writes for `source` after the system defs and the entry points.
fn compile(source: &str) -> Vec<u8> {
    let files = [
        ("defs.qc", system_defs()),
        ("entry.qc", entry_points(source)),
        ("t.qc", format!("{source}{PADDING}")),
    ];
    let mut db = Db::new();
    let mut input = ModuleInput::default();
    for (i, (name, text)) in files.iter().enumerate() {
        db.set_file(
            FileId::new(i),
            PathBuf::from(name),
            text.as_bytes().to_vec(),
        );
        input.compiled.push(FileId::new(i));
    }
    let names: Vec<String> = files.iter().map(|(n, _)| (*n).to_owned()).collect();
    let compiled = compile_module(&mut db, &input, |id| names[id.index()].clone())
        .unwrap_or_else(|e| panic!("{source:?} did not compile: {e:?}"));
    qc_progs::write(&compiled.progs).unwrap()
}

/// The progs `qc-codegen` writes for `source` in the FTEQCC dialect, after the system defs
/// and the entry points.
fn compile_fteqcc(source: &str) -> Vec<u8> {
    let files = [
        ("defs.qc", system_defs()),
        ("entry.qc", entry_points(source)),
        ("t.qc", format!("{source}{PADDING}")),
    ];
    let mut db = Db::new();
    db.set_dialect(qc_syntax::Dialect::Fteqcc);
    let mut input = ModuleInput::default();
    for (i, (name, text)) in files.iter().enumerate() {
        db.set_file(
            FileId::new(i),
            PathBuf::from(name),
            text.as_bytes().to_vec(),
        );
        input.compiled.push(FileId::new(i));
    }
    let names: Vec<String> = files.iter().map(|(n, _)| (*n).to_owned()).collect();
    let compiled = compile_module(&mut db, &input, |id| names[id.index()].clone())
        .unwrap_or_else(|e| panic!("{source:?} did not compile: {e:?}"));
    qc_progs::write(&compiled.progs).unwrap()
}

// spec DIFF-12.11: a function definition whose value is a QuakeC function of its name is no
// local, whichever of the functions sharing the name it holds: FTEQCC makes an `ArrayGet*a`
// for each `for` statement that subscripts a local array (FTEF-19.78), each a global made
// while the body is read, below the body's block of locals (FTE-21.9).
#[test]
fn an_array_function_made_in_a_body_is_not_a_local() {
    let bytes = compile_fteqcc(
        "float() f = { local float a[4]; local float i, s; \
         for (i = 0; i < 4; i = i + 1) a[i] = a[i] + 1; \
         for (i = 0; i < 4; i = i + 1) s = s + a[i]; local float t = s; return t; };\n",
    );
    let progs = Progs::read(&bytes).unwrap();
    let program = super::Program::new(&progs);
    let getters: Vec<&super::Global> = program
        .globals
        .iter()
        .filter(|(name, ..)| name == b"ArrayGet*a")
        .collect();
    assert_eq!(getters.len(), 2, "{:?}", program.globals);
    for getter in getters {
        assert!(!program.is_local(getter), "{getter:?}");
    }
}

/// One client in the world of [`WORLD`].
fn scenario() -> Scenario {
    scenario::read(b"progs progs.dat\nclients 1\n", Path::new(".")).unwrap()
}

/// The world and one `info_notnull`, so three edicts are in use with the client.
const WORLD: &[u8] = b"{\n\"classname\" \"worldspawn\"\n}\n{\n\"classname\" \"info_notnull\"\n}\n";

fn run(theirs: &[u8], ours: &[u8], rounds: u32) -> Report {
    run_calls(
        Oracle::Qcc,
        theirs,
        ours,
        &scenario(),
        WORLD,
        rounds,
        GameProfile::default(),
    )
    .unwrap()
}

/// The first divergence of a run of the two sources, with the call's function.
fn first(theirs: &str, ours: &str) -> (Option<String>, Difference) {
    let report = run(&compile(theirs), &compile(ours), 16);
    let divergence = report
        .divergences
        .first()
        .unwrap_or_else(|| panic!("no divergence: {report:?}"))
        .clone();
    (
        divergence.function.map(|f| String::from_utf8(f).unwrap()),
        divergence.what,
    )
}

const WITH_ARITHMETIC: &str = "float x;\nvector v;\n\
    void() worldspawn = { x = 1 + 2; };\n\
    void() f = { x = 2 * 3 + time; v = '1 2 3' * 2; };\n\
    void(float a, entity e, string s) g = { if (a > 1 + 1) x = a; else x = 0 - a; \
        if (e) x = x + 1; if (s == \"player\") x = x * 2; };\n";

/// [`WITH_ARITHMETIC`] with its constant arithmetic folded by hand.
const BY_HAND: &str = "float x;\nvector v;\n\
    void() worldspawn = { x = 3; };\n\
    void() f = { x = 6 + time; v = '2 4 6'; };\n\
    void(float a, entity e, string s) g = { if (a > 2) x = a; else x = 0 - a; \
        if (e) x = x + 1; if (s == \"player\") x = x * 2; };\n";

// spec DIFF-12.20, DIFF-12.3: a program and the same program with its constant arithmetic
// folded by hand have other statements and globals, yet every call agrees by name and type.
#[test]
fn a_program_folded_and_not_agrees() {
    let (plain, folded) = (compile(WITH_ARITHMETIC), compile(BY_HAND));
    let (a, b) = (Progs::read(&plain).unwrap(), Progs::read(&folded).unwrap());
    assert!(a.statements().len() > b.statements().len());
    assert_ne!(a.globals().len(), b.globals().len());
    let report = run(&plain, &folded, 8);
    assert_eq!(report.divergences, []);
    assert!(report.calls > 0);
}

// spec DIFF-12.3: a named global that ends with another value is a divergence.
#[test]
fn a_global_that_differs_is_a_divergence() {
    let (function, what) = first(
        "float x;\nvoid() f = { x = 1; };\n",
        "float x;\nvoid() f = { x = 2; };\n",
    );
    assert_eq!(function.as_deref(), Some("f"));
    assert_eq!(
        what,
        Difference::Global(
            b"x".to_vec(),
            Value::Bits(1.0_f32.to_bits()),
            Value::Bits(2.0_f32.to_bits())
        )
    );
}

// spec DIFF-12.3: a value found to agree is not read again while both worlds hold the bits
// they are restored to, and is read again once either does not: a global or a field written
// after it agreed is a divergence, and so is the next one written after that. An engine
// string is never held to be as it was, its text being the engine's.
#[test]
fn what_agreed_is_compared_again_once_it_is_written() {
    let progs = compile("float x;\nstring s;\n");
    let progs = Progs::read(&progs).unwrap();
    let scenario = scenario();
    let world = || World::new(&progs, &scenario, WORLD, &Engine::default()).unwrap();
    let (mut a, b) = (world(), world());
    let pair = super::Pair::new(Oracle::Qcc, &a, &b);
    let globals = pair.globals.as_deref().unwrap();
    let mut known = super::Known::default();
    assert_eq!(super::state_difference(&a, &b, globals, &mut known), None);
    let unknown: Vec<_> = globals
        .iter()
        .zip(&known.globals)
        .filter(|(_, agreed)| !**agreed)
        .map(|((theirs, _), _)| String::from_utf8_lossy(&a.program.globals[*theirs].0).into_owned())
        .collect();
    assert_eq!(unknown, ["mapname"]);
    // Edict 0 is free in this world, and a free edict's fields are not compared.
    assert_eq!(known.edicts, [false, true, true]);
    assert_eq!(super::state_difference(&a, &b, globals, &mut known), None);

    let slot = |name: &[u8]| {
        let (_, _, ofs) = a.program.globals.iter().find(|g| g.0 == name).unwrap();
        *ofs
    };
    let (x, s) = (slot(b"x"), slot(b"s"));
    let float = qc_types::DefType::Known(Etype::Float);
    let string = qc_types::DefType::Known(Etype::String);
    assert!(a.global_is_restored(float, x));
    assert!(a.global_is_restored(string, s));
    a.host
        .set_global_slot(i32::try_from(x).unwrap(), qc_types::Slot::from_f32(4.0));
    assert!(!a.global_is_restored(float, x));
    assert!(matches!(
        super::state_difference(&a, &b, globals, &mut known),
        Some(Difference::Global(name, ..)) if name == b"x"
    ));
    a.host.machine.restore_from(&a.machine);
    assert_eq!(super::state_difference(&a, &b, globals, &mut known), None);

    // `mapname` is the engine's string in the world as it is restored.
    let mapname = slot(b"mapname");
    assert!(a.host.machine.globals()[mapname].as_i32() < 0);
    assert!(!a.global_is_restored(string, mapname));

    assert!(a.edict_is_restored(2));
    a.host
        .machine
        .edicts_mut()
        .set_field(
            qc_edict::EdictNumber::new(2),
            0,
            qc_types::Slot::from_f32(9.0),
        )
        .unwrap();
    assert!(!a.edict_is_restored(2));
    assert!(matches!(
        super::state_difference(&a, &b, globals, &mut known),
        Some(Difference::Field(2, ..))
    ));
}

// spec DIFF-12.3: a field of an edict that ends with another value is a divergence, named by
// the edict and the field.
#[test]
fn a_field_that_differs_is_a_divergence() {
    let (_, what) = first(
        "void() f = { self.health = 1; };\n",
        "void() f = { self.health = 3; };\n",
    );
    let (one, three) = (
        Value::Bits(1.0_f32.to_bits()),
        Value::Bits(3.0_f32.to_bits()),
    );
    assert!(
        matches!(&what, Difference::Field(n, name, a, b)
            if *n > 0 && name == b"health" && *a == one && *b == three),
        "{what:?}"
    );
}

// spec DIFF-12.3: a string compares by its text, so two programs whose string tables differ
// agree when the texts do.
#[test]
fn strings_compare_by_text() {
    let report = run(
        &compile("string s;\nvoid() f = { s = \"a\"; };\n"),
        &compile("string s;\nvoid() f = { s = \"zzz\"; s = \"a\"; };\n"),
        4,
    );
    assert_eq!(report.divergences, []);
    let (_, what) = first(
        "string s;\nvoid() f = { s = \"a\"; };\n",
        "string s;\nvoid() f = { s = \"b\"; };\n",
    );
    assert_eq!(
        what,
        Difference::Global(
            b"s".to_vec(),
            Value::Text(Some(b"a".to_vec())),
            Value::Text(Some(b"b".to_vec()))
        )
    );
}

// spec DIFF-12.3: a function value compares by the function's name.
#[test]
fn functions_compare_by_name() {
    let (_, what) = first(
        "void() a = {};\nvoid() b = {};\n.void() th;\nvoid() f = { self.th = a; };\n",
        "void() a = {};\nvoid() b = {};\n.void() th;\nvoid() f = { self.th = b; };\n",
    );
    let (a, b) = (
        Value::Function(Some(b"a".to_vec())),
        Value::Function(Some(b"b".to_vec())),
    );
    assert!(
        matches!(&what, Difference::Field(_, name, x, y) if name == b"th" && *x == a && *y == b),
        "{what:?}"
    );
}

// spec DIFF-12.3: a vector compares by its three slots.
#[test]
fn vectors_compare_by_their_slots() {
    let (_, what) = first(
        "vector v;\nvoid() f = { v = '1 2 3'; };\n",
        "vector v;\nvoid() f = { v = '1 2 4'; };\n",
    );
    let bits = |z: f32| [1.0_f32.to_bits(), 2.0_f32.to_bits(), z.to_bits()];
    assert!(
        matches!(&what, Difference::Global(name, Value::Vector(a), Value::Vector(b))
            if name == b"v" && *a == bits(3.0) && *b == bits(4.0)),
        "{what:?}"
    );
}

// spec DIFF-12.3: a call that ends in an error where the other returns is a divergence.
#[test]
fn an_ending_that_differs_is_a_divergence() {
    let (_, what) = first(
        "void() f = { error(\"no\"); };\n",
        "void() f = { dprint(\"no\"); };\n",
    );
    assert!(
        matches!(&what, Difference::Ending(Some(_), None)),
        "{what:?}"
    );
}

// spec DIFF-12.3: the builtins called are compared in order.
#[test]
fn builtins_that_differ_are_a_divergence() {
    let (_, what) = first("void() f = { dprint(\"a\"); };\n", "void() f = {};\n");
    assert_eq!(what, Difference::Builtins(vec![25], vec![]));
}

// spec DIFF-12.3: the mock engine's state is compared.
#[test]
fn an_engine_state_that_differs_is_a_divergence() {
    let (_, what) = first(
        "void() f = { lightstyle(0, \"a\"); };\n",
        "void() f = { lightstyle(0, \"b\"); };\n",
    );
    assert_eq!(what, Difference::Engine);
}

// spec DIFF-12.3: an edict free after one call and in use after the other is a divergence.
#[test]
fn an_edict_freed_in_one_is_a_divergence() {
    let (_, what) = first(
        "void() f = { remove(other); };\n",
        "void() f = { remove(self); };\n",
    );
    assert!(matches!(what, Difference::Free(_)), "{what:?}");
}

// spec DIFF-12.3: two programs that name other globals cannot be compared by name.
#[test]
fn other_definitions_are_a_divergence() {
    let (_, what) = first(
        "float x;\nvoid() f = { x = 1; };\n",
        "float x;\nfloat y;\nvoid() f = { x = 1; y = 1; };\n",
    );
    assert_eq!(what, Difference::Definitions);
}

// spec DIFF-12.3: a function the second program lacks is a global it lacks, found when the
// worlds are compared after the setup.
#[test]
fn a_missing_function_is_found_at_the_setup() {
    let report = run(
        &compile("void() f = {};\nvoid() h = {};\n"),
        &compile("void() f = {};\n"),
        2,
    );
    let found: Vec<_> = report
        .divergences
        .iter()
        .map(|d| (d.function.clone(), d.what.clone()))
        .collect();
    assert_eq!(found, [(None, Difference::Definitions)]);
}

// spec DIFF-12.4: with the same statements, the calls must execute the same ones, even when
// they end in the same state.
#[test]
fn the_same_statements_must_run_the_same_way() {
    let source = |k: u8| format!("float x;\nvoid() f = {{ if ({k} > 5.5) x = 1; else x = 1; }};\n");
    let (theirs, ours) = (compile(&source(5)), compile(&source(6)));
    assert!(
        Progs::read(&theirs)
            .unwrap()
            .statements()
            .iter()
            .eq(Progs::read(&ours).unwrap().statements().iter())
    );
    let report = run(&theirs, &ours, 1);
    let functions: Vec<_> = report
        .divergences
        .iter()
        .map(|d| (d.function.clone(), d.what.clone()))
        .collect();
    // DIFF-12.16: a branch no round took gives `f` another batch, which diverges the same way.
    assert!(!functions.is_empty());
    assert!(
        functions
            .iter()
            .all(|f| *f == (Some(b"f".to_vec()), Difference::Statements))
    );
}

// spec DIFF-12.20: the two worlds are compared after the setup, before any call.
#[test]
fn a_setup_that_differs_is_a_divergence_and_stops_the_run() {
    let report = run(
        &compile("float x;\nvoid() worldspawn = { x = 1; };\n"),
        &compile("float x;\nvoid() worldspawn = { x = 2; };\n"),
        4,
    );
    assert_eq!(report.calls, 0);
    let [divergence] = report.divergences.as_slice() else {
        panic!("{report:?}");
    };
    assert_eq!(divergence.function, None);
    assert!(matches!(divergence.what, Difference::Global(..)));
}

// spec DIFF-12.20: the setup runs the scenario's frames, so a frame's work is in the world the
// two progs' setups are compared by, and a frame that fails is a failed setup.
#[test]
fn the_setup_runs_the_scenarios_frames() {
    let framed = scenario::read(b"progs progs.dat\nclients 1\nframes 3\n", Path::new(".")).unwrap();
    let frames = |source: &str| compile(source);
    let counting = frames("float n;\nvoid() PlayerPreThink = { n = n + 1; };\n");
    let report = run_calls(
        Oracle::Qcc,
        &counting,
        &counting,
        &framed,
        WORLD,
        1,
        GameProfile::default(),
    )
    .unwrap();
    assert!(report.divergences.is_empty(), "{report:?}");
    let other = frames("float n;\nvoid() PlayerPreThink = { n = n + 2; };\n");
    let report = run_calls(
        Oracle::Qcc,
        &counting,
        &other,
        &framed,
        WORLD,
        1,
        GameProfile::default(),
    )
    .unwrap();
    assert_eq!(report.calls, 0);
    let [divergence] = report.divergences.as_slice() else {
        panic!("{report:?}");
    };
    assert_eq!(divergence.function, None);
    assert!(
        matches!(divergence.what, Difference::Global(..)),
        "{divergence:?}"
    );
    // With no frames the two never differ: a client's `PlayerPreThink` runs only in
    // a scenario frame, after the clients enter; the settle frames come before.
    let none = scenario::read(b"progs progs.dat\nclients 1\nframes 0\n", Path::new(".")).unwrap();
    let report = run_calls(
        Oracle::Qcc,
        &counting,
        &other,
        &none,
        WORLD,
        1,
        GameProfile::default(),
    )
    .unwrap();
    assert!(
        report.divergences.iter().all(|d| d.function.is_some()),
        "{report:?}"
    );
    let failing = frames("void() PlayerPreThink = { error(\"x\"); };\n");
    let setup = run_calls(
        Oracle::Qcc,
        &counting,
        &failing,
        &framed,
        WORLD,
        1,
        GameProfile::default(),
    );
    assert!(matches!(setup, Err(CallsError::Setup(_))), "{setup:?}");
    // Both ending in the same error agree, with nothing to call; two different errors do not.
    let report = run_calls(
        Oracle::Qcc,
        &failing,
        &failing,
        &framed,
        WORLD,
        1,
        GameProfile::default(),
    )
    .unwrap();
    assert_eq!((report.calls, report.divergences.len()), (0, 0));
    assert!(report.executed.is_empty());
    let other_failing = frames("void() PlayerPreThink = { error(\"y\"); };\n");
    let setup = run_calls(
        Oracle::Qcc,
        &failing,
        &other_failing,
        &framed,
        WORLD,
        1,
        GameProfile::default(),
    );
    assert!(matches!(setup, Err(CallsError::Setup(_))), "{setup:?}");
}

// spec DIFF-12.20: a progs that is refused, or a setup that fails, leaves nothing to call.
#[test]
fn a_refused_progs_or_a_failed_setup_is_an_error() {
    let good = compile("void() f = {};\n");
    let refused = run_calls(
        Oracle::Qcc,
        b"not a progs",
        &good,
        &scenario(),
        WORLD,
        1,
        GameProfile::default(),
    );
    assert!(
        matches!(refused, Err(CallsError::Refused(_))),
        "{refused:?}"
    );
    let refused = run_calls(
        Oracle::Qcc,
        &good,
        b"",
        &scenario(),
        WORLD,
        1,
        GameProfile::default(),
    );
    assert!(
        matches!(refused, Err(CallsError::Refused(_))),
        "{refused:?}"
    );
    let failing = compile("void() worldspawn = { error(\"x\"); };\n");
    let setup = run_calls(
        Oracle::Qcc,
        &failing,
        &good,
        &scenario(),
        WORLD,
        1,
        GameProfile::default(),
    );
    assert!(matches!(setup, Err(CallsError::Setup(_))), "{setup:?}");
    let entering = compile("void() PutClientInServer = { error(\"x\"); };\n");
    let setup = run_calls(
        Oracle::Qcc,
        &good,
        &entering,
        &scenario(),
        WORLD,
        1,
        GameProfile::default(),
    );
    assert!(matches!(setup, Err(CallsError::Setup(_))), "{setup:?}");
    for error in [
        CallsError::Scenario("s".to_owned()),
        CallsError::Setup("s".to_owned()),
    ] {
        assert!(error.to_string().contains('s'));
    }
}

// spec DIFF-12.5: coverage counts the first progs' distinct statements, the setup's
// included, over `numstatements - 1`.
#[test]
fn coverage_counts_the_first_progs_statements() {
    let source = "float x;\nvoid() worldspawn = { x = 1; };\nvoid(float a) f = { if (a) x = 2; else x = 3; };\n";
    let progs = compile(source);
    let report = run(&progs, &progs, 8);
    let total = Progs::read(&progs).unwrap().statements().len() - 1;
    assert_eq!(usize::try_from(report.total_statements).unwrap(), total);
    assert!(
        report
            .executed
            .iter()
            .all(|&s| s >= 1 && usize::try_from(s).unwrap() <= total)
    );
    assert!(
        (report.coverage() - coverage(&report.executed, report.total_statements)).abs() < 1e-12
    );
    // Every statement but the entry points' and worldspawn's DONE runs in some round.
    assert!(report.coverage() > 0.9, "{report:?}");
    assert!(coverage(&BTreeSet::new(), 0).abs() < f64::EPSILON);
    assert!((coverage(&BTreeSet::from([1, 2]), 4) - 0.5).abs() < f64::EPSILON);
}

// spec DIFF-12.5: a codebase passes with no divergence and at least 90% of its statements
// executed over the scenarios together.
#[test]
fn a_codebase_passes_at_the_bar() {
    let report = |executed: BTreeSet<i32>, divergences| {
        let mut scenario = Report {
            calls: 1,
            divergences: Vec::new(),
            executed: executed.clone(),
            total_statements: 10,
            setup_error: None,
        };
        if divergences {
            scenario.divergences.push(super::Divergence {
                function: None,
                round: 0,
                what: Difference::Engine,
            });
        }
        CodebaseReport {
            scenarios: vec![("s", scenario)],
            executed,
            total_statements: 10,
        }
    };
    let nine: BTreeSet<i32> = (1..=9).collect();
    let eight: BTreeSet<i32> = (1..=8).collect();
    assert!((COVERAGE_BAR - 0.9).abs() < f64::EPSILON);
    assert!(report(nine.clone(), false).passes());
    assert!(!report(eight, false).passes());
    assert!(!report(nine.clone(), true).passes());
    assert_eq!(report(nine, true).divergences(), 1);
}

// spec DIFF-12.30: each pair is a row of the results table: the codebase, the oracle's progs and
// ours, the divergences, the statements executed, and whether it passes.
#[test]
fn a_report_is_a_row_of_the_results_table() {
    let scenario = Report {
        calls: 3,
        divergences: Vec::new(),
        executed: (1..=9).collect(),
        total_statements: 10,
        setup_error: None,
    };
    let mut report = CodebaseReport {
        scenarios: vec![("s", scenario)],
        executed: (1..=9).collect(),
        total_statements: 10,
    };
    assert_eq!(
        report.summary_row("rerelease", "oracle.dat", "ours.dat"),
        "| rerelease | oracle.dat | ours.dat | 0 | 9 of 10 (90.0%) | pass |\n"
    );
    report.executed = (1..=8).collect();
    assert_eq!(
        report.summary_row("id-1.01", "qcc.dat", "ours.dat"),
        "| id-1.01 | qcc.dat | ours.dat | 0 | 8 of 10 (80.0%) | fail |\n"
    );
}

// spec DIFF-12.20, DIFF-12.5: a codebase runs every world of the differential scenarios and
// unions their statements; each scenario reports its progress, the last report every function
#[test]
fn a_codebase_runs_every_scenario() {
    let progs = compile(WITH_ARITHMETIC);
    let folded = compile(BY_HAND);
    let reported = std::sync::Mutex::new(Vec::new());
    let progress = |name: &str, done: usize, of: usize| {
        reported.lock().unwrap().push((name.to_owned(), done, of));
    };
    let report = run_codebase(
        "",
        Oracle::Qcc,
        &progs,
        &folded,
        2,
        GameProfile::default(),
        &progress,
    )
    .unwrap();
    let reported = reported.into_inner().unwrap();
    for spec in scenarios("") {
        let last = reported.iter().rfind(|(n, _, _)| n == spec.name).unwrap();
        assert_eq!(last.1, last.2, "{}: every function called", spec.name);
        assert!(last.2 > 0);
    }
    let names: Vec<_> = report.scenarios.iter().map(|(n, _)| *n).collect();
    let expected: Vec<_> = scenarios("").iter().map(|s| s.name).collect();
    assert_eq!(names, expected);
    assert_eq!(report.divergences(), 0);
    let union: BTreeSet<i32> = report
        .scenarios
        .iter()
        .flat_map(|(_, r)| r.executed.iter().copied())
        .collect();
    assert_eq!(report.executed, union);
    assert!(
        run_codebase(
            "",
            Oracle::Qcc,
            b"",
            &folded,
            1,
            GameProfile::default(),
            &|_, _, _| {}
        )
        .is_err()
    );
}

// spec DIFF-12.2: the generator is seeded by the function's name and the round, so a context
// is the same on every run and differs between rounds.
#[test]
fn the_generator_is_deterministic() {
    let draws = |name: &[u8], round| {
        let mut rng = Rng::new(name, round);
        (0..16).map(|_| rng.next()).collect::<Vec<_>>()
    };
    assert_eq!(draws(b"f", 1), draws(b"f", 1));
    assert_ne!(draws(b"f", 1), draws(b"f", 2));
    assert_ne!(draws(b"f", 1), draws(b"g", 1));
    let mut rng = Rng::new(b"f", 0);
    assert_eq!(rng.below(0), 0);
    assert!((0..100).all(|_| rng.below(7) < 7));
    assert_eq!(rng.pick::<u8>(&[]), None);
    assert_eq!(rng.pick(&[5]), Some(&5));
}

// spec DIFF-12.2: the float pool holds whole numbers from -1000 to 2^24, flag bits and masks,
// and fractions, every one exact in an f32.
#[test]
fn the_float_pool_is_what_it_says() {
    let mut rng = Rng::new(b"pool", 0);
    let values: Vec<f32> = (0..4000).map(|_| rng.float()).collect();
    assert!(
        values
            .iter()
            .all(|v| v.is_finite() && *v > -1000.0 && *v < 16_777_216.0)
    );
    assert!(values.iter().any(|v| v.fract() != 0.0));
    assert!(values.iter().any(|v| *v < 0.0));
    assert!(values.iter().any(|v| *v >= 65536.0));
    assert!(
        values
            .iter()
            .any(|v| (-1.0..=10.0).contains(v) && v.fract() == 0.0)
    );
}

/// The drawer over the first world of [`WITH_ARITHMETIC`], with a function's record by name.
fn with_drawer(test: impl FnOnce(&Drawer<'_, '_>, &Progs<'_>)) {
    with_drawer_of(WITH_ARITHMETIC, test);
}

/// The drawer over the first world of `source`.
fn with_drawer_of(source: &str, test: impl FnOnce(&Drawer<'_, '_>, &Progs<'_>)) {
    let bytes = compile(source);
    let progs = Progs::read(&bytes).unwrap();
    let scenario = scenario();
    let world = World::new(&progs, &scenario, WORLD, &Engine::default()).unwrap();
    let drawer = Drawer::new(&world);
    test(&drawer, &progs);
}

/// A compared name of `kind` (DIFF-12.28).
fn name(kind: NameKind, name: &[u8]) -> Name {
    Name {
        kind,
        name: name.to_vec(),
    }
}

fn function(progs: &Progs<'_>, name: &[u8]) -> qc_progs::Function {
    progs.ed_find_function(name).unwrap()
}

// spec DIFF-12.2: a function's own constants are the floats and strings its statements name.
#[test]
fn a_functions_constants_are_its_operands() {
    with_drawer(|drawer, progs| {
        let Pools { numbers, texts, .. } = drawer.pools(function(progs, b"g"));
        let numbers: Vec<f32> = numbers.iter().map(|b| f32::from_bits(*b)).collect();
        assert!(numbers.contains(&1.0), "{numbers:?}");
        assert_eq!(texts, [b"player".to_vec()]);
        assert_eq!(drawer.pools(function(progs, b"main")), Pools::default());
    });
}

// spec DIFF-12.21: a function's statements name the fields and variables drawn for its call,
// and a round above 0 draws them one time in two each, from the function's own constants.
#[test]
fn a_functions_named_fields_and_variables_are_drawn() {
    const NAMED: &str = "float x;\nfloat y;\n\
        void() h = { if (self.frags == 3 && self.netname == \"player\") x = self.frags; \
        if (other.health == 7) y = other.health; };\n\
        void() k = { };\n";
    with_drawer_of(NAMED, |drawer, progs| {
        let h = function(progs, b"h");
        let pools = drawer.pools(h);
        assert_eq!(
            pools.fields,
            [b"frags".to_vec(), b"health".to_vec(), b"netname".to_vec()]
        );
        assert_eq!(pools.variables, [b"x".to_vec(), b"y".to_vec()]);
        let draw = |round| drawer.draw(&mut Rng::new(b"h", round), (h, &pools), round);
        assert!(draw(0).fields.is_empty() && draw(0).globals.is_empty());
        let contexts: Vec<_> = (1..32).map(draw).collect();
        // Some round sets `self.frags` to 3 and `self.netname` to "player" together, the
        // values the body compares them with, and some round sets `other.health` to 7.
        assert!(contexts.iter().any(|c| {
            let has = |name: &[u8], value: &Draw| {
                c.fields
                    .iter()
                    .rev()
                    .find(|(edict, field, _)| *edict == c.self_edict && field == name)
                    .is_some_and(|(_, _, draw)| draw == value)
            };
            has(b"frags", &Draw::Float(3.0)) && has(b"netname", &Draw::Text(b"player".to_vec()))
        }));
        assert!(contexts.iter().any(|c| {
            c.fields
                .iter()
                .rev()
                .find(|(edict, field, _)| *edict == c.other_edict && field == b"health")
                .is_some_and(|(_, _, draw)| *draw == Draw::Float(7.0))
        }));
        assert!(
            contexts
                .iter()
                .any(|c| c.globals.iter().any(|(name, _)| name == b"x"))
        );
        // A function naming no field or variable draws as DIFF-12.2 alone does.
        let k = function(progs, b"k");
        let pools = drawer.pools(k);
        assert!(pools.fields.is_empty() && pools.variables.is_empty());
    });
}

// spec DIFF-12.22: the values a function's statements compare a field, a variable or a
// parameter with are read from its body, a name compared with another pairs them, and a
// round draws a name to one of its compared values, the second of a pair to the first's.
#[test]
fn compared_values_are_mined_and_drawn() {
    const COMPARED: &str = "float x;\nfloat y;\n.float lastteam;\n\
        float(float n, string s) h = { local float t; t = self.frags; \
        if (t == 3 || self.health > 7) x = 1; if (self.armorvalue > x) y = 1; \
        if (self.armortype <= 2 || self.waterlevel >= 3 || self.watertype < 4) y = 8; \
        if (self.ammo_shells < self.ammo_nails) y = 9; \
        if (self.netname == \"carrier\") y = 2; \
        if (self.items & 32) y = 3; \
        if (!self.enemy) y = 4; \
        if (self.team == self.lastteam) y = 5; \
        if (n == 9 && s == \"go\") y = 6; \
        if (x == y) y = 7; return y; };\n";
    with_drawer_of(COMPARED, |drawer, progs| {
        let h = function(progs, b"h");
        let pools = drawer.pools(h);
        let numbers = |name: &[u8]| -> Vec<f32> {
            pools.compared[name]
                .numbers
                .iter()
                .map(|bits| f32::from_bits(*bits))
                .collect()
        };
        // A field read into a local, then compared: the constant is the field's.
        assert_eq!(numbers(b"frags"), [3.0]);
        // An ordering with a constant: the constant and its two neighbours (the set is by
        // bits, so the order is 6, 7, 8 by their bit patterns).
        let mut health = numbers(b"health");
        health.sort_by(f32::total_cmp);
        assert_eq!(health, [6.0, 7.0, 8.0]);
        // An ordering with a zero global, `x`: 0 and its neighbours, and the pair.
        let mut armor = numbers(b"armorvalue");
        armor.sort_by(f32::total_cmp);
        assert_eq!(armor, [-1.0, 0.0, 1.0]);
        assert!(pools.pairs.contains(&(
            name(NameKind::Field, b"armorvalue"),
            name(NameKind::Variable, b"x")
        )));
        // Every ordering opcode draws the neighbours.
        for (name, want) in [
            (&b"armortype"[..], [1.0, 2.0, 3.0]),
            (&b"waterlevel"[..], [2.0, 3.0, 4.0]),
            (&b"watertype"[..], [3.0, 4.0, 5.0]),
        ] {
            let mut got = numbers(name);
            got.sort_by(f32::total_cmp);
            assert_eq!(got, want, "{}", String::from_utf8_lossy(name));
        }
        // An ordering of two fields pairs them and draws no neighbours.
        assert!(numbers(b"ammo_shells").is_empty());
        assert!(pools.pairs.contains(&(
            name(NameKind::Field, b"ammo_shells"),
            name(NameKind::Field, b"ammo_nails")
        )));
        assert_eq!(
            pools.compared[&b"netname"[..]].texts,
            BTreeSet::from([b"carrier".to_vec()])
        );
        // A bit test gives the mask and 0; a truth test 0 and 1, "" and world.
        assert_eq!(numbers(b"items"), [0.0, 32.0]);
        assert!(pools.compared[&b"enemy"[..]].world);
        assert_eq!(numbers(b"enemy"), [0.0, 1.0]);
        // Parameters by name.
        assert_eq!(numbers(b"n"), [9.0]);
        assert_eq!(
            pools.compared[&b"s"[..]].texts,
            BTreeSet::from([b"go".to_vec()])
        );
        // Two names compared pair them.
        assert!(pools.pairs.contains(&(
            name(NameKind::Field, b"team"),
            name(NameKind::Field, b"lastteam")
        )));
        assert!(pools.pairs.contains(&(
            name(NameKind::Variable, b"x"),
            name(NameKind::Variable, b"y")
        )));
        let draw = |round| drawer.draw(&mut Rng::new(b"h", round), (h, &pools), round);
        let contexts: Vec<_> = (1..32).map(draw).collect();
        let last_field = |c: &super::draw::Context, edict: usize, name: &[u8]| {
            c.fields
                .iter()
                .rev()
                .find(|(e, field, _)| *e == edict && field == name)
                .map(|(_, _, draw)| draw.clone())
        };
        assert!(
            contexts
                .iter()
                .any(|c| { last_field(c, c.self_edict, b"frags") == Some(Draw::Float(3.0)) })
        );
        // A neighbour of an ordered constant is drawn, not only mined.
        assert!(contexts.iter().any(|c| {
            matches!(
                last_field(c, c.self_edict, b"health"),
                Some(Draw::Float(v)) if [6.0_f32, 8.0].contains(&v)
            )
        }));
        assert!(contexts.iter().any(|c| {
            last_field(c, c.self_edict, b"netname") == Some(Draw::Text(b"carrier".to_vec()))
        }));
        assert!(
            contexts
                .iter()
                .any(|c| { last_field(c, c.self_edict, b"enemy") == Some(Draw::Entity(0)) })
        );
        // The second of a pair takes the first's value.
        assert!(contexts.iter().any(|c| {
            let team = last_field(c, c.self_edict, b"team");
            team.is_some() && last_field(c, c.self_edict, b"lastteam") == team
        }));
        assert!(
            contexts
                .iter()
                .any(|c| { c.parms == [Draw::Float(9.0), Draw::Text(b"go".to_vec())] })
        );
    });
}

// spec DIFF-12.2: each parameter is drawn by its type, round 0 of four draws no field or
// variable, later rounds draw some, and every eighth round runs with the server loading.
#[test]
fn contexts_follow_the_rounds() {
    with_drawer(|drawer, progs| {
        let g = function(progs, b"g");
        let pools = drawer.pools(g);
        let draw = |round| drawer.draw(&mut Rng::new(b"g", round), (g, &pools), round);
        let first = draw(0);
        assert!(first.fields.is_empty() && first.globals.is_empty());
        assert!(matches!(
            first.parms.as_slice(),
            [Draw::Float(_), Draw::Entity(_), Draw::Text(_)]
        ));
        assert_eq!(first.server, ServerState::Active);
        assert_eq!(draw(0), first);
        assert!((1..4).any(|round| !draw(round).fields.is_empty()));
        assert_eq!(draw(7).server, ServerState::Loading);
        assert_eq!(draw(15).server, ServerState::Loading);
        assert_eq!(draw(6).server, ServerState::Active);
        let f = function(progs, b"f");
        let pools = drawer.pools(f);
        assert!(
            drawer
                .draw(&mut Rng::new(b"f", 3), (f, &pools), 3)
                .parms
                .is_empty()
        );
    });
}

// spec DIFF-12.7: when the tables differ, a call that returns another value is a divergence,
// though it leaves every named global and field the same.
#[test]
fn a_return_value_that_differs_is_a_divergence() {
    let (function, what) = first(
        "float() f = { return 3; };\n",
        "float() f = { return 4; };\n",
    );
    assert_eq!(function.as_deref(), Some("f"));
    assert_eq!(
        what,
        Difference::Return(
            Value::Bits(3.0_f32.to_bits()),
            Value::Bits(4.0_f32.to_bits())
        )
    );
}

// spec DIFF-12.7: a return value agrees when any reading of its first word does: a string by
// its text, though the string tables differ.
#[test]
fn a_return_value_agrees_by_any_reading() {
    let report = run(
        &compile("string() f = { return \"a\"; };\n"),
        &compile("string() f = { return \"a\"; };\nvoid() g = { dprint(\"b\"); };\n"),
        2,
    );
    assert!(
        report
            .divergences
            .iter()
            .all(|d| d.function.as_deref() != Some(b"f".as_slice())),
        "{report:?}"
    );
}

// spec DIFF-12.7: a QuakeC function the second progs has only as a builtin is a divergence.
#[test]
fn a_function_that_is_a_builtin_in_the_second_is_missing() {
    let report = run(
        &compile("void() h = {};\n"),
        &compile("void() h = #99;\n"),
        1,
    );
    assert!(
        report.divergences.iter().any(
            |d| d.function.as_deref() == Some(b"h".as_slice()) && d.what == Difference::Missing
        ),
        "{report:?}"
    );
}

// spec DIFF-12.20: the setups are compared as two calls are, the builtins they call in order
// before the engine's state.
#[test]
fn a_setup_that_calls_other_builtins_is_a_divergence() {
    let report = run(
        &compile("void() worldspawn = { dprint(\"a\"); dprint(\"b\"); };\n"),
        &compile("void() worldspawn = { dprint(\"a\"); };\n"),
        1,
    );
    let [divergence] = report.divergences.as_slice() else {
        panic!("{report:?}");
    };
    assert_eq!(divergence.function, None);
    assert!(
        matches!(divergence.what, Difference::Builtins(..)),
        "{divergence:?}"
    );
}

// spec DIFF-12.3: an entity reads as its edict's number and a field as its name; a value
// that names neither reads as its bits.
#[test]
fn entities_and_fields_read_by_edict_and_name() {
    let progs = compile("entity e;\n.float f;\n");
    let progs = Progs::read(&progs).unwrap();
    let scenario = scenario();
    let mut world = World::new(&progs, &scenario, WORLD, &Engine::default()).unwrap();
    let size = world.host.machine.edicts().layout().edict_size();
    let entity = |world: &World<'_, '_, '_>| {
        world
            .global(qc_types::DefType::Known(Etype::Entity), 28)
            .value()
    };
    world
        .host
        .set_global_slot(28, qc_types::Slot::from_i32(2 * size));
    assert_eq!(entity(&world), Value::Entity(2));
    world
        .host
        .set_global_slot(28, qc_types::Slot::from_i32(2 * size + 1));
    assert_eq!(
        entity(&world),
        Value::Bits(u32::try_from(2 * size + 1).unwrap())
    );
    let (_, (_, slot)) = world
        .program
        .fields
        .iter()
        .find(|(n, _)| n.as_slice() == b"f")
        .unwrap();
    let slot = i32::try_from(*slot).unwrap();
    world
        .host
        .set_global_slot(28, qc_types::Slot::from_i32(slot));
    assert_eq!(
        world
            .global(qc_types::DefType::Known(Etype::Field), 28)
            .value(),
        Value::FieldName(b"f".to_vec())
    );
    world.host.set_global_slot(28, qc_types::Slot::from_i32(-7));
    assert!(matches!(
        world
            .global(qc_types::DefType::Known(Etype::Field), 28)
            .value(),
        Value::Bits(_)
    ));
}

/// The divergences of a run of the two sources against the oracle `oracle`.
fn against(oracle: Oracle, theirs: &str, ours: &str) -> Vec<Difference> {
    let (theirs, ours) = (compile(theirs), compile(ours));
    run_calls(
        oracle,
        &theirs,
        &ours,
        &scenario(),
        WORLD,
        4,
        GameProfile::default(),
    )
    .unwrap()
    .divergences
    .into_iter()
    .map(|d| d.what)
    .collect()
}

// spec DIFF-12.11: against FTEQCC, which names fewer globals, ours may name more, but each of
// FTEQCC's must be among ours in the same order.
#[test]
fn against_fteqcc_ours_may_name_more_globals() {
    let fewer = "float x;\nvoid() f = { x = 1; };\n";
    let more = "float x;\nfloat y;\nvoid() f = { x = 1; };\n";
    assert_eq!(against(Oracle::Fteqcc, fewer, more), []);
    assert_eq!(against(Oracle::Qcc, fewer, more), [Difference::Definitions]);
    assert_eq!(
        against(Oracle::Fteqcc, more, fewer),
        [Difference::Definitions]
    );
    let swapped = "float y;\nfloat x;\nvoid() f = { x = 1; };\n";
    assert_eq!(
        against(Oracle::Fteqcc, more, swapped),
        [Difference::Definitions]
    );
}

// spec DIFF-12.11: against FTEQCC a function's locals are not compared, so a global is paired
// with ours of its name outside every function's locals.
#[test]
fn against_fteqcc_a_local_is_not_paired_with_a_global() {
    let theirs = "void() g = { local float y; y = 2; };\nfloat x;\nvoid() f = { x = 1; };\n";
    let ours = "void() g = { local float x; x = 2; };\nfloat x;\nvoid() f = { x = 1; };\n";
    assert_eq!(against(Oracle::Fteqcc, theirs, ours), []);
}

// spec DIFF-12.11: against FTEQCC two calls that both run away agree, whatever each had done when
// it was stopped; against qcc they must leave the same state.
#[test]
fn against_fteqcc_two_runaway_calls_agree() {
    let theirs = "float x;\nvoid() f = { while (1) x = x + 1; };\n";
    let ours = "float x;\nvoid() f = { while (1) { x = x + 1; x = x + 0; } };\n";
    assert_eq!(against(Oracle::Fteqcc, theirs, ours), []);
    assert!(!against(Oracle::Qcc, theirs, ours).is_empty());
    let returns = "float x;\nvoid() f = { x = 1; };\n";
    assert!(matches!(
        against(Oracle::Fteqcc, theirs, returns).first(),
        Some(Difference::Ending(..))
    ));
}

// spec DIFF-12.11: against FTEQCC a function definition inside a body's locals, as a state's
// `[frame, next]` declares `next` there, is a global and is paired with FTEQCC's.
#[test]
fn against_fteqcc_a_states_next_function_is_a_global() {
    let theirs =
        "void() a;\nvoid() b;\nvoid() a = [1, b] { local float q; q = 1; };\nvoid() b = {};\n";
    let ours = "void() a = [1, b] { local float q; q = 1; };\nvoid() b = {};\n";
    assert_eq!(against(Oracle::Fteqcc, theirs, ours), []);
}

/// `bytes`, a version 6 progs, with global definition `name` given the type number `ty`.
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test code: offsets inside a small progs the test compiled"
)]
fn retyped(mut bytes: Vec<u8>, name: &str, ty: u16) -> Vec<u8> {
    let word = |b: &[u8], at: usize| {
        usize::try_from(i32::from_le_bytes(b[at..at + 4].try_into().unwrap())).unwrap()
    };
    let (defs, count, strings) = (word(&bytes, 16), word(&bytes, 20), word(&bytes, 40));
    for i in 0..count {
        let at = defs + i * 8;
        let s_name = strings + word(&bytes, at + 4);
        let end = s_name + bytes[s_name..].iter().position(|&b| b == 0).unwrap();
        if &bytes[s_name..end] == name.as_bytes() {
            bytes[at..at + 2].copy_from_slice(&ty.to_le_bytes());
        }
    }
    bytes
}

// spec DIFF-12.10: a global of FTEQCC's struct type is not compared, so two programs whose
// struct-typed global holds the same string at another place in each string table agree
#[test]
fn a_struct_typed_global_is_not_compared() {
    let theirs = compile("string s;\nvoid() f = { s = \"a\"; };\n");
    let ours = compile("string s;\nvoid() g = { s = \"zz\"; };\nvoid() f = { s = \"a\"; };\n");
    let run = |theirs: &[u8], ours: &[u8]| {
        run_calls(
            Oracle::Fteqcc,
            theirs,
            ours,
            &scenario(),
            WORLD,
            4,
            GameProfile::default(),
        )
        .unwrap()
        .divergences
        .into_iter()
        .map(|d| d.what)
        .filter(|d| matches!(d, Difference::Global(..)))
        .count()
    };
    let float_typed = (
        retyped(theirs.clone(), "s", 2),
        retyped(ours.clone(), "s", 2),
    );
    assert_ne!(run(&float_typed.0, &float_typed.1), 0);
    let struct_typed = (retyped(theirs, "s", 14), retyped(ours, "s", 14));
    assert_eq!(run(&struct_typed.0, &struct_typed.1), 0);
}

/// `bytes` with each one-letter global name `from` written as `to`.
#[expect(
    clippy::arithmetic_side_effects,
    reason = "test code: offsets inside a small progs the test compiled"
)]
fn renamed(mut bytes: Vec<u8>, from: u8, to: u8) -> Vec<u8> {
    let word = |b: &[u8], at: usize| {
        usize::try_from(i32::from_le_bytes(b[at..at + 4].try_into().unwrap())).unwrap()
    };
    let (defs, count, strings) = (word(&bytes, 16), word(&bytes, 20), word(&bytes, 40));
    for i in 0..count {
        let s_name = strings + word(&bytes, defs + i * 8 + 4);
        if bytes[s_name] == from && bytes[s_name + 1] == 0 {
            bytes[s_name] = to;
        }
    }
    bytes
}

// spec DIFF-12.11: a context writes a global by name to a float or string definition of the
// name, so a drawn float is not written to a field global of its name
#[test]
fn a_global_written_by_name_goes_to_a_scalar_definition() {
    let bytes = compile(".float z;\nfloat y;\nvoid() f = { y = 1; };\n");
    let bytes = renamed(bytes, b'y', b'z');
    let progs = Progs::read(&bytes).unwrap();
    let program = super::Program::new(&progs);
    let slot = program.global_slots[b"z".as_slice()];
    let float = program
        .globals
        .iter()
        .find(|(name, ty, _)| name == b"z" && *ty == qc_types::DefType::Known(Etype::Float))
        .unwrap();
    assert_eq!(slot, float.2);
}

// spec DIFF-12.12: a context clears the parameter slots past the parameters it draws, so a call
// reads none of what earlier calls left there
#[test]
fn a_context_clears_the_slots_past_its_parameters() {
    let progs = compile("float x;\n");
    let progs = Progs::read(&progs).unwrap();
    let scenario = scenario();
    let mut world = World::new(&progs, &scenario, WORLD, &Engine::default()).unwrap();
    for slot in 4..28 {
        world
            .host
            .set_global_slot(slot, qc_types::Slot::from_f32(7.0));
    }
    let context = super::draw::Context {
        self_edict: 0,
        other_edict: 0,
        fields: Vec::new(),
        globals: Vec::new(),
        parms: vec![Draw::Float(1.0)],
        server: ServerState::Active,
    };
    context.apply(&mut world.host, &world.program);
    let slot = |n: i32| world.host.machine.global(n).unwrap();
    assert_eq!(slot(4), qc_types::Slot::from_f32(1.0));
    assert!((7..28).all(|n| slot(n) == qc_types::Slot::ZERO));
}

// spec DIFF-12.13: the report lists each function with unexecuted statements, the most first,
// and leaves out a function the calls ran through
#[test]
fn uncovered_lists_each_functions_unexecuted_statements() {
    let bytes = compile("float x;\nvoid() a = { x = 1; x = 2; x = 3; };\nvoid() b = { x = 4; };\n");
    let progs = Progs::read(&bytes).unwrap();
    let start = |name: &str| {
        progs
            .functions()
            .iter()
            .find(|f| progs.string(f.s_name) == Some(name.as_bytes()))
            .unwrap()
            .first_statement
    };
    let (a, b) = (start("a"), start("b"));
    let executed: BTreeSet<i32> = [b, b + 1].into_iter().collect();
    let text = super::uncovered(&bytes, &executed).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert!(
        lines.contains(&format!("{}\t{}\ta", b - a, b - a).as_str()),
        "{text}"
    );
    assert!(!lines.iter().any(|l| l.ends_with("\tb")), "{text}");
}

// spec DIFF-15.8: the setup's functions are those the scenarios' setups run, the spawn and
// client functions and the functions they call; a function nothing runs while the world is set
// up is not one
#[test]
fn the_setup_functions_are_those_the_setups_run() {
    let bytes = compile(
        "float n;\nvoid() helper = { n = 1; };\nvoid() worldspawn = { helper(); };\n\
         void() PutClientInServer = { n = 2; };\nvoid() unused = { n = 3; };\n",
    );
    let names = super::setup_functions("", &bytes, GameProfile::default()).unwrap();
    for name in ["worldspawn", "helper", "PutClientInServer"] {
        assert!(names.contains(name.as_bytes()), "{name}: {names:?}");
    }
    assert!(!names.contains(b"unused".as_slice()), "{names:?}");
}

// spec DIFF-15.5: each executed statement is listed by the function whose body holds it and its
// offset from that body's first statement, and nothing else is
#[test]
fn executed_statements_are_listed_by_function_and_offset() {
    let bytes = compile("float x;\nvoid() a = { x = 1; x = 2; x = 3; };\nvoid() b = { x = 4; };\n");
    let progs = Progs::read(&bytes).unwrap();
    let start = |name: &str| {
        progs
            .functions()
            .iter()
            .find(|f| progs.string(f.s_name) == Some(name.as_bytes()))
            .unwrap()
            .first_statement
    };
    let (a, b) = (start("a"), start("b"));
    let executed: BTreeSet<i32> = [a + 1, b].into_iter().collect();
    let text = super::executed_by_function(&bytes, &executed).unwrap();
    assert_eq!(text, "a\t1\nb\t0\n");
    assert_eq!(
        super::executed_by_function(&bytes, &BTreeSet::new()).unwrap(),
        ""
    );
}

// spec DIFF-12.15: each function is listed with the edicts whose function fields hold it, the
// edicts `self` is drawn from one time in two
#[test]
fn a_function_is_owned_by_the_edicts_that_hold_it() {
    let bytes =
        compile("void() f = {};\nvoid() g = {};\nvoid() worldspawn = { self.think = f; };\n");
    let progs = Progs::read(&bytes).unwrap();
    let scenario = scenario();
    let world = World::new(&progs, &scenario, WORLD, &Engine::default()).unwrap();
    let first = |name: &str| {
        progs
            .functions()
            .iter()
            .find(|f| progs.string(f.s_name) == Some(name.as_bytes()))
            .unwrap()
            .first_statement
    };
    let owners = super::draw::owners(&world, &progs);
    assert_eq!(owners.get(&first("f")), Some(&vec![0]));
    assert_eq!(owners.get(&first("g")), None);
}

// spec DIFF-12.16: a function with statements no call reached is called in one more batch, a
// quarter of its rounds, and no more once a batch reaches nothing new; a function its rounds
// cover is called no more
#[test]
fn a_partly_covered_function_gets_one_more_batch() {
    let calls = |source: &str| {
        let bytes = compile(source);
        run_calls(
            Oracle::Qcc,
            &bytes,
            &bytes,
            &scenario(),
            WORLD,
            8,
            GameProfile::default(),
        )
        .unwrap()
        .calls
    };
    let covered = calls("float x;\nvoid() f = { x = 1; };\n");
    let partly = calls("float x;\nvoid() f = { if (0) x = 2; x = 1; };\n");
    assert_eq!(partly, covered + 2);
}

/// [`against`] for two programs compiled in the FTEQCC dialect.
fn against_fteqcc(theirs: &str, ours: &str) -> Vec<Difference> {
    let (theirs, ours) = (compile_fteqcc(theirs), compile_fteqcc(ours));
    run_calls(
        Oracle::Fteqcc,
        &theirs,
        &ours,
        &scenario(),
        WORLD,
        4,
        GameProfile::default(),
    )
    .unwrap()
    .divergences
    .into_iter()
    .map(|d| d.what)
    .collect()
}

// spec DIFF-12.23: a `__va_list[N]` element agrees when its first word agrees under any
// reading, a string by its text though the string tables differ, and differs when none does
#[test]
fn a_va_list_element_agrees_by_any_reading() {
    let theirs = "void(string a, ...) v = { };\nvoid() f = { v(\"x\", \"y\"); };\n";
    let ours = "string pad = \"zzzz\";\nvoid(string a, ...) v = { };\n\
                void() f = { v(\"x\", \"y\"); };\n";
    assert_eq!(against_fteqcc(theirs, ours), []);
    let other = "string pad = \"zzzz\";\nvoid(string a, ...) v = { };\n\
                 void() f = { v(\"x\", \"z\"); };\n";
    let divergences = against_fteqcc(theirs, other);
    assert!(
        divergences
            .iter()
            .any(|d| matches!(d, Difference::Global(name, _, _) if name == b"__va_list[0]")),
        "{divergences:?}"
    );
}

// spec DIFF-12.7: functions of one name, the accessors of two local arrays named alike, are
// paired by their index, each with its own
#[test]
fn same_named_functions_are_paired_by_index() {
    let source = "string(float i) f = { local string tab[2]; tab[0] = \"a\"; tab[1] = \"b\"; \
                  return tab[i]; };\n\
                  string(float i) g = { local string tab[2]; tab[0] = \"ccc\"; tab[1] = \"dddd\"; \
                  return tab[i]; };\n";
    assert_eq!(against_fteqcc(source, source), []);
}

// spec DIFF-12.23: an element's other two words must hold the same bits, so a vector argument
// that differs in a later component is a divergence, and a float argument agrees by its bits
#[test]
fn a_va_list_elements_other_words_are_compared() {
    let vector =
        |v: &str| format!("void(string a, ...) v = {{ }};\nvoid() f = {{ v(\"x\", '{v}'); }};\n");
    assert_eq!(against_fteqcc(&vector("1 2 3"), &vector("1 2 3")), []);
    let divergences = against_fteqcc(&vector("1 2 3"), &vector("1 2 4"));
    assert!(
        divergences
            .iter()
            .any(|d| matches!(d, Difference::Global(name, _, _) if name == b"__va_list[0]")),
        "{divergences:?}"
    );
    let float =
        |n: u32| format!("void(string a, ...) v = {{ }};\nvoid() f = {{ v(\"x\", {n}); }};\n");
    assert_eq!(against_fteqcc(&float(5), &float(5)), []);
    assert!(!against_fteqcc(&float(5), &float(6)).is_empty());
}

// spec DIFF-12.24: an accessor is called once for every index of its array after its rounds,
// so every leaf of its tree runs; a function that is not an accessor gets no such calls
#[test]
fn accessors_are_called_for_every_index() {
    let source = "float arr[40]; float x;\nvoid() worldspawn = { x = 1; };\n\
        float(float i) get = { return arr[i]; };\nvoid(float i, float v) set = { arr[i] = v; };\n";
    let bytes = compile_fteqcc(source);
    let progs = Progs::read(&bytes).unwrap();
    let report = run(&bytes, &bytes, 1);
    assert!(report.divergences.is_empty(), "{:?}", report.divergences);
    let functions = progs.functions();
    let body = |name: &[u8]| {
        let (i, f) = functions
            .iter()
            .enumerate()
            .find(|(_, f)| progs.string(f.s_name) == Some(name))
            .unwrap_or_else(|| panic!("no {}", String::from_utf8_lossy(name)));
        let end = functions
            .iter()
            .skip(i + 1)
            .map(|g| g.first_statement)
            .filter(|&s| s > f.first_statement)
            .min()
            .unwrap_or_else(|| i32::try_from(progs.statements().len()).unwrap());
        f.first_statement..end
    };
    for name in [&b"ArrayGet*arr"[..], &b"ArraySet*arr"[..]] {
        let body = body(name);
        let missed: Vec<i32> = body
            .clone()
            .filter(|s| !report.executed.contains(s))
            .collect();
        assert!(body.len() > 40, "a tree over 40 elements: {}", body.len());
        // Every leaf runs; what may stay is the bound check's error call at the end, which
        // ends the call before its statement is recorded, and the trailing DONE.
        assert!(
            missed.iter().all(|s| *s >= body.end - 3),
            "{} missed {missed:?}",
            String::from_utf8_lossy(name)
        );
    }
    // One round of `get` plus the accessor calls: 42 each for the getter and the setter.
    assert!(report.calls >= 2 * 42 + 3, "{}", report.calls);
    assert!(super::draw::is_accessor(b"ArrayGet*arr"));
    assert!(super::draw::is_accessor(b"ArraySet*tab"));
    assert!(!super::draw::is_accessor(b"get"));
}

// spec DIFF-12.25: a function that precaches runs with the server loading in every round,
// so its statements past the precache execute
#[test]
fn precaching_functions_run_loading() {
    let source = "float x;\nvoid() worldspawn = { x = 1; };\n\
        void(string s) precache_model = #20;\n\
        void() spawn_thing = { precache_model(\"progs/t.mdl\"); x = 2; x = 3; x = 4; };\n";
    let bytes = compile(source);
    let progs = Progs::read(&bytes).unwrap();
    let report = run(&bytes, &bytes, 4);
    assert!(report.divergences.is_empty(), "{:?}", report.divergences);
    let f = progs
        .functions()
        .iter()
        .find(|f| progs.string(f.s_name) == Some(b"spawn_thing"))
        .unwrap();
    // Its eighth round runs with the server active, the reverse of any other function.
    with_drawer_of(source, |drawer, progs| {
        for (name, precaches) in [(&b"spawn_thing"[..], true), (&b"worldspawn"[..], false)] {
            let f = function(progs, name);
            let pools = drawer.pools(f);
            assert_eq!(pools.precaches, precaches);
            let server = |round| {
                drawer
                    .draw(&mut Rng::new(name, round), (f, &pools), round)
                    .server
            };
            let (usual, eighth) = if precaches {
                (ServerState::Loading, ServerState::Active)
            } else {
                (ServerState::Active, ServerState::Loading)
            };
            assert_eq!(server(3), usual);
            assert_eq!(server(7), eighth);
        }
    });
    // Every statement of the body ran in rounds 0 to 3, none of which is an eighth round.
    let body = f.first_statement..f.first_statement + 6;
    let missed: Vec<i32> = body.filter(|s| !report.executed.contains(s)).collect();
    assert!(missed.is_empty(), "{missed:?}");
}

// spec DIFF-12.25: a function that precaches through another function it calls runs with the
// server loading in every round too
#[test]
fn precaching_through_a_wrapper_runs_loading() {
    let source = "float x;\nvoid() worldspawn = { x = 1; };\n\
        void(string s) precache_model = #20;\n\
        void(string s) precache_safe = { precache_model(s); };\n\
        void(string s) precache_twice = { precache_safe(s); };\n\
        void() spawn_thing = { precache_twice(\"progs/t.mdl\"); x = 2; x = 3; x = 4; };\n";
    let bytes = compile(source);
    let progs = Progs::read(&bytes).unwrap();
    let report = run(&bytes, &bytes, 4);
    assert!(report.divergences.is_empty(), "{:?}", report.divergences);
    with_drawer_of(source, |drawer, progs| {
        assert!(drawer.pools(function(progs, b"spawn_thing")).precaches);
        assert!(drawer.pools(function(progs, b"precache_twice")).precaches);
        assert!(!drawer.pools(function(progs, b"worldspawn")).precaches);
    });
    let f = progs
        .functions()
        .iter()
        .find(|f| progs.string(f.s_name) == Some(b"spawn_thing"))
        .unwrap();
    let body = f.first_statement..f.first_statement + 6;
    let missed: Vec<i32> = body.filter(|s| !report.executed.contains(s)).collect();
    assert!(missed.is_empty(), "{missed:?}");
}

// spec DIFF-12.26: a builtin number the profile does not implement does nothing and returns
// 0 in the compiler differential, so the call runs on
#[test]
fn unimplemented_builtins_return_zero() {
    let source = "float x;\nvoid() worldspawn = { x = 1; };\n\
        float(float a) mystery = #5;\n\
        void() f = { x = mystery(2) + 5; x = x + 1; };\n";
    let bytes = compile(source);
    let progs = Progs::read(&bytes).unwrap();
    let report = run(&bytes, &bytes, 1);
    assert!(report.divergences.is_empty(), "{:?}", report.divergences);
    let f = progs
        .functions()
        .iter()
        .find(|f| progs.string(f.s_name) == Some(b"f"))
        .unwrap();
    let body = f.first_statement..f.first_statement + 4;
    let missed: Vec<i32> = body.filter(|s| !report.executed.contains(s)).collect();
    assert!(missed.is_empty(), "{missed:?}");
}

// spec DIFF-12.28: a pair of names of two types passes no value: a float field paired with an
// entity field leaves the entity field's draws entities, and a pair of one type still passes
#[test]
fn a_pair_passes_values_only_between_one_type() {
    let source = "float x; .float fx; .float fy; .float fz; .entity owner;\n\
        void() worldspawn = { x = 1; };\n\
        void() f = { x = self.fx + self.fy + self.fz; x = self.owner.fx; };\n";
    with_drawer_of(source, |drawer, progs| {
        let f = function(progs, b"f");
        let mut pools = drawer.pools(f);
        let field = |name: &[u8]| Name {
            kind: NameKind::Field,
            name: name.to_vec(),
        };
        let parm = Name {
            kind: NameKind::Parm,
            name: b"fx".to_vec(),
        };
        pools.pairs = vec![
            (field(b"fx"), field(b"owner")),
            (field(b"fx"), field(b"fy")),
        ];
        let parm_pair = (parm, field(b"fz"));
        let mut passed = false;
        for round in 0..256 {
            let c = drawer.draw(&mut Rng::new(b"f", round), (f, &pools), round);
            for (edict, name, draw) in &c.fields {
                if name == b"owner" {
                    assert!(matches!(draw, Draw::Entity(_)), "round {round}: {draw:?}");
                }

                if name == b"fy"
                    && c.fields
                        .iter()
                        .any(|(e, n, d)| e == edict && n == b"fx" && d == draw)
                {
                    passed = true;
                }
            }
        }
        assert!(passed, "a float pair passes its value");
        // A pair of a parameter and a field draws exactly what no pair does.
        let mut crossed = drawer.pools(f);
        crossed.pairs = vec![(parm_pair.0.clone(), parm_pair.1)];
        let mut none = drawer.pools(f);
        none.pairs = Vec::new();
        for round in 0..64 {
            let a = drawer.draw(&mut Rng::new(b"f", round), (f, &crossed), round);
            let b = drawer.draw(&mut Rng::new(b"f", round), (f, &none), round);
            assert_eq!(a.fields, b.fields, "round {round}");
        }
    });
}

// spec DIFF-12.27: an entity variable a function's statements name is drawn, so a guard on
// it against the world is passed in some round
#[test]
fn entity_variables_are_drawn() {
    let source = "float x; entity keeper;\nvoid() worldspawn = { x = 1; };\n\
        void() f = { if (keeper == world) return; x = 2; x = 3; };\n";
    let bytes = compile(source);
    let progs = Progs::read(&bytes).unwrap();
    let report = run(&bytes, &bytes, 16);
    assert!(report.divergences.is_empty(), "{:?}", report.divergences);
    with_drawer_of(source, |drawer, progs| {
        let f = function(progs, b"f");
        let pools = drawer.pools(f);
        assert_eq!(pools.variables, [b"keeper".to_vec(), b"x".to_vec()]);
        // Its comparison with the world marks the world among its values.
        assert!(pools.compared[&b"keeper".to_vec()].world);
        let drawn = (1..8).filter(|&round| {
            let c = drawer.draw(&mut Rng::new(b"f", round), (f, &pools), round);
            c.globals.iter().any(|(name, _)| name == b"keeper")
        });
        assert!(drawn.count() > 0);
    });
    let f = progs
        .functions()
        .iter()
        .find(|f| progs.string(f.s_name) == Some(b"f"))
        .unwrap();
    let body = f.first_statement..f.first_statement + 5;
    let missed: Vec<i32> = body.filter(|s| !report.executed.contains(s)).collect();
    assert!(missed.is_empty(), "{missed:?}");
}

#[test]
#[ignore = "debug: GEN_DIR names a generated program's directory"]
fn debug_pairing() {
    let Ok(dir) = std::env::var("GEN_DIR") else {
        return;
    };
    let theirs = std::fs::read(format!("{dir}/progs.dat")).unwrap();
    let ours = std::fs::read(format!("{dir}/ours.dat")).unwrap();
    let (tp, op) = (Progs::read(&theirs).unwrap(), Progs::read(&ours).unwrap());
    let (a, b) = (super::Program::new(&tp), super::Program::new(&op));
    eprintln!("fields equal: {}", a.fields.keys().eq(b.fields.keys()));
    let fa: Vec<_> = a
        .fields
        .keys()
        .map(|k| String::from_utf8_lossy(k).into_owned())
        .collect();
    let fb: Vec<_> = b
        .fields
        .keys()
        .map(|k| String::from_utf8_lossy(k).into_owned())
        .collect();
    if fa != fb {
        eprintln!("theirs fields {fa:?}\nours fields {fb:?}");
    }
    let mut rest = b
        .globals
        .iter()
        .enumerate()
        .filter(|(_, g)| !b.is_local(g))
        .peekable();
    for (i, g) in a.globals.iter().enumerate() {
        if g.2 == 0 || a.is_local(g) {
            continue;
        }
        let found = rest.find(|(_, o)| o.0 == g.0);
        if found.is_none() {
            eprintln!(
                "unpaired theirs #{i} {:?} type {:?} ofs {}",
                String::from_utf8_lossy(&g.0),
                g.1,
                g.2
            );
            let ctx: Vec<String> = a.globals[i.saturating_sub(3)..(i + 4).min(a.globals.len())]
                .iter()
                .map(|g| {
                    format!(
                        "{}@{}{}",
                        String::from_utf8_lossy(&g.0),
                        g.2,
                        if a.is_local(g) { "L" } else { "" }
                    )
                })
                .collect();
            eprintln!("theirs ctx {ctx:?}");
            let ours_all: Vec<String> = b
                .globals
                .iter()
                .map(|g| {
                    format!(
                        "{}@{}{}",
                        String::from_utf8_lossy(&g.0),
                        g.2,
                        if b.is_local(g) { "L" } else { "" }
                    )
                })
                .collect();
            let pos = ours_all
                .iter()
                .position(|s| s.starts_with(&format!("{}@", String::from_utf8_lossy(&g.0))));
            eprintln!(
                "ours around the name {:?}",
                pos.map(|p| &ours_all[p.saturating_sub(3)..(p + 4).min(ours_all.len())])
            );
            return;
        }
    }
    let pairs = super::Oracle::Fteqcc.pair_globals(&a, &b).unwrap();
    for (i, j) in &pairs {
        let (ga, gb) = (&a.globals[*i], &b.globals[*j]);
        if ga.1 != gb.1 {
            eprintln!(
                "type mismatch {:?}: theirs {:?} ours {:?}",
                String::from_utf8_lossy(&ga.0),
                ga.1,
                gb.1
            );
            return;
        }
    }
    eprintln!("all paired, same types");
}

/// The store opcodes, whose result is their `b`.
const STORES: [Opcode; 6] = [
    Opcode::StoreF,
    Opcode::StoreV,
    Opcode::StoreS,
    Opcode::StoreEnt,
    Opcode::StoreFld,
    Opcode::StoreFnc,
];

/// The call opcodes, whose `a` is a function, not a value.
const CALLS: [Opcode; 9] = [
    Opcode::Call0,
    Opcode::Call1,
    Opcode::Call2,
    Opcode::Call3,
    Opcode::Call4,
    Opcode::Call5,
    Opcode::Call6,
    Opcode::Call7,
    Opcode::Call8,
];

/// Whether the stored opcode `op` is one of `set`.
fn opcode_in(op: u32, set: &[Opcode]) -> bool {
    set.iter().any(|o| u32::from(o.number()) == op)
}

/// One executed statement as the value replay records it: its index, opcode, the words at
/// its `a` and `b` after it ran, its function and the words at its result.
type ValuedStep = (i32, u16, [u32; 3], [u32; 3], i32, [u32; 3]);

#[test]
#[ignore = "debug: GEN_DIR, FN, ROUND and SCENARIO replay one call of a generated program"]
#[expect(
    clippy::too_many_lines,
    reason = "test code: one debug replay, its inputs, traces and value comparison together"
)]
fn debug_replay() {
    let Ok(dir) = std::env::var("GEN_DIR") else {
        return;
    };
    let fn_name = std::env::var("FN").unwrap();
    let round: u32 = std::env::var("ROUND").unwrap().parse().unwrap();
    let which = std::env::var("SCENARIO").unwrap();
    let theirs = std::fs::read(format!("{dir}/progs.dat")).unwrap();
    let ours = std::fs::read(format!("{dir}/ours.dat")).unwrap();
    let (tp, op) = (Progs::read(&theirs).unwrap(), Progs::read(&ours).unwrap());
    let spec = scenarios("").into_iter().find(|s| s.name == which).unwrap();
    let text = format!("progs progs.dat\n{}", spec.directives);
    let scenario = scenario::read(text.as_bytes(), Path::new(".")).unwrap();
    let entities = spec.entities.unwrap_or_default();
    let profile = match std::env::var("ENGINE").as_deref() {
        Ok("vkquake") => vkquake(),
        _ => GameProfile::default(),
    };
    let mut tw = World::new(&tp, &scenario, &entities, &profile.into()).unwrap();
    let mut ow = World::new(&op, &scenario, &entities, &profile.into()).unwrap();
    let mut pair = super::Pair::new(Oracle::Fteqcc, &tw, &ow);
    let drawer = Drawer::new(&tw);
    let function = tp.ed_find_function(fn_name.as_bytes()).unwrap();
    let their_index = tp
        .functions()
        .iter()
        .position(|f| f.first_statement == function.first_statement)
        .unwrap();
    let our_index = ow.program.functions[fn_name.as_bytes()][0];
    let pools = drawer.pools(function);
    let mut context = drawer.draw(
        &mut Rng::new(fn_name.as_bytes(), round),
        (function, &pools),
        round,
    );
    // DIFF-12.24: an accessor's index call, at round cap + position, takes its index.
    if let Some(index) = std::env::var("INDEX")
        .ok()
        .and_then(|i| i.parse::<f32>().ok())
        && let Some(first) = context.parms.first_mut()
    {
        *first = Draw::Float(index);
    }
    eprintln!(
        "self {} other {} server {:?}",
        context.self_edict, context.other_edict, context.server
    );
    for (e, name, draw) in &context.fields {
        eprintln!("  field {e}.{} = {draw:?}", String::from_utf8_lossy(name));
    }
    for (name, draw) in &context.globals {
        eprintln!("  global {} = {draw:?}", String::from_utf8_lossy(name));
    }
    eprintln!("  parms {:?}", context.parms);
    let t = tw.call(i32::try_from(their_index).unwrap(), &context);
    let o = ow.call(our_index, &context);
    eprintln!(
        "theirs: {:?} {} statements; ours: {:?} {} statements",
        t.error,
        t.executed.len(),
        o.error,
        o.executed.len()
    );
    // The operands' values before each statement: the first step whose values differ shows
    // which earlier statement computed, or named, something else.
    struct Values {
        statements: Vec<qc_progs::Statement>,
        steps: Vec<ValuedStep>,
    }
    impl qc_vm::Observer for Values {
        fn run(&mut self, _machine: &qc_vm::Machine, _function: i32) {}
        fn step(&mut self, m: &qc_vm::Machine, f: i32, s: i32, op: u16, _b: Option<u32>) {
            let st = self.statements.get(usize::try_from(s).unwrap()).copied();
            let read = |ofs: i32| {
                let w = |k: i32| m.global(ofs.wrapping_add(k)).map_or(0, |v| v.bits());
                [w(0), w(1), w(2)]
            };
            // `step` runs after the statement: the operands and the result, its `c` or a
            // store's `b`, are read as the statement left them.
            let (a, b, c) = st.map_or(([0; 3], [0; 3], [0; 3]), |st| {
                let target = if opcode_in(st.op, &STORES) {
                    st.b
                } else {
                    st.c
                };
                (read(st.a), read(st.b), read(target))
            });
            self.steps.push((s, op, a, b, f, c));
        }
        fn exit(&mut self, _machine: &qc_vm::Machine) {}
        fn error(&mut self, _machine: &qc_vm::Machine, _error: &qc_vm::RunError) {}
    }
    let values = |p: &Progs<'_>| Values {
        statements: p.statements().iter().collect(),
        steps: Vec::new(),
    };
    let skip: usize = std::env::var("SKIP")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let (_, tv) = tw.call_observed(i32::try_from(their_index).unwrap(), &context, values(&tp));
    let (_, ov) = ow.call_observed(our_index, &context, values(&op));
    let fn_name_of = |p: &Progs<'_>, f: i32| {
        p.functions()
            .get(usize::try_from(f).unwrap_or(usize::MAX))
            .and_then(|f| p.string(f.s_name))
            .map_or_default(|n| String::from_utf8_lossy(n).into_owned())
    };
    let show = |p: &Progs<'_>, v: &Values, i: usize| -> String {
        let Some(step) = v.steps.get(i) else {
            return String::new();
        };
        let st = p
            .statements()
            .get(usize::try_from(step.0).unwrap())
            .unwrap();
        let f = |w: u32| format!("{w}={}", f32::from_bits(w));
        format!(
            "{}:{} op{} a@{}={} b@{}={} -> {}",
            fn_name_of(p, step.4),
            step.0,
            step.1,
            st.a,
            f(step.2[0]),
            st.b,
            f(step.3[0]),
            f(step.5[0])
        )
    };
    let mut k = 0;
    let mut skipped = 0;
    while k < tv.steps.len().min(ov.steps.len()) {
        let (a, b) = (&tv.steps[k], &ov.steps[k]);
        use Opcode as O;
        let op_a = u32::from(a.1);
        let vector_a = opcode_in(
            op_a,
            &[
                O::MulV,
                O::MulVf,
                O::AddV,
                O::SubV,
                O::EqV,
                O::NeV,
                O::StoreV,
                O::StorepV,
                O::NotV,
            ],
        );
        let vector_b = opcode_in(op_a, &[O::MulV, O::MulFv, O::AddV, O::SubV, O::EqV, O::NeV]);
        // Two string offsets naming the same text are the same value: the tables differ.
        let text = |p: &Progs<'_>, w: &World<'_, '_, '_>, n: u32| {
            let n = i32::from_ne_bytes(n.to_ne_bytes());
            if n > 0 {
                p.string(n).map(<[u8]>::to_vec)
            } else if n < 0 {
                w.host.builtins.engine().strings.text(n).map(<[u8]>::to_vec)
            } else {
                None
            }
        };
        let same_word = |x: u32, y: u32| {
            x == y || (text(&tp, &tw, x).is_some() && text(&tp, &tw, x) == text(&op, &ow, y))
        };
        let same = |x: &[u32; 3], y: &[u32; 3], v: bool| {
            if v { x == y } else { same_word(x[0], y[0]) }
        };
        // A jump's offset and a call's function number are not values.
        let (check_a, check_b) = if opcode_in(op_a, &CALLS) || opcode_in(op_a, &[O::Goto]) {
            (false, false)
        } else if opcode_in(op_a, &[O::If, O::IfNot]) {
            (true, false)
        } else {
            (true, true)
        };
        // An operand the statement itself overwrote shows the result, compared on its own.
        let clobbered = |p: &Progs<'_>, step: &ValuedStep| {
            let st = p
                .statements()
                .get(usize::try_from(step.0).unwrap())
                .unwrap();
            let target = if opcode_in(st.op, &STORES) {
                st.b
            } else {
                st.c
            };
            let three = [O::MulFv, O::MulVf, O::AddV, O::SubV, O::LoadV, O::StoreV];
            let words = if opcode_in(st.op, &three) { 3 } else { 1 };
            let hit = |x: i32| x >= target && x < target + words;
            (hit(st.a), hit(st.b))
        };
        let (ca, cb) = clobbered(&tp, a);
        let (check_a, check_b) = (check_a && !ca, check_b && !cb);
        let no_result = [
            O::StorepF,
            O::StorepV,
            O::StorepS,
            O::StorepEnt,
            O::StorepFld,
            O::StorepFnc,
            O::If,
            O::IfNot,
            O::Goto,
            O::State,
        ];
        let result_differs =
            !opcode_in(op_a, &no_result) && !opcode_in(op_a, &CALLS) && !same_word(a.5[0], b.5[0]);
        if a.1 != b.1
            || (check_a && !same(&a.2, &b.2, vector_a))
            || (check_b && !same(&a.3, &b.3, vector_b))
            || result_differs
        {
            if skipped < skip {
                skipped += 1;
                k += 1;
                continue;
            }
            eprintln!("first operand value difference at executed statement {k}:");
            for i in k.saturating_sub(8)..(k + 2) {
                eprintln!("  {i:4} {:<60} | {}", show(&tp, &tv, i), show(&op, &ov, i));
            }
            break;
        }
        k += 1;
    }
    if k == tv.steps.len().min(ov.steps.len()) {
        eprintln!("no operand value difference in {k} steps");
    }
    let name = |p: &Progs<'_>, f: i32| {
        p.functions()
            .get(usize::try_from(f).unwrap_or(usize::MAX))
            .and_then(|f| p.string(f.s_name))
            .map_or_default(|n| String::from_utf8_lossy(n).into_owned())
    };
    let seq = |p: &Progs<'_>, ex: &[super::Executed]| -> Vec<String> {
        ex.iter()
            .map(|e| {
                let st = p
                    .statements()
                    .get(usize::try_from(e.statement).unwrap())
                    .unwrap();
                format!(
                    "{}:{} op{} {} {} {}{}",
                    name(p, e.function),
                    e.statement,
                    st.op,
                    st.a,
                    st.b,
                    st.c,
                    e.builtin.map_or_default(|b| format!(" #{b}"))
                )
            })
            .collect()
    };
    let (ts, os) = (seq(&tp, &t.executed), seq(&op, &o.executed));
    let ops = |s: &str| s.split(' ').nth(1).unwrap_or("").to_owned();
    let mut i = 0;
    while i < ts.len().min(os.len()) && ops(&ts[i]) == ops(&os[i]) {
        i += 1;
    }
    eprintln!("first opcode difference at executed statement {i}");
    for k in i.saturating_sub(6)..(i + 6).min(ts.len().max(os.len())) {
        eprintln!(
            "  {:<52} | {}",
            ts.get(k).cloned().unwrap_or_default(),
            os.get(k).cloned().unwrap_or_default()
        );
    }
    if let Ok(range) = std::env::var("SHOW") {
        let (from, to) = range.split_once("..").unwrap();
        let (from, to): (usize, usize) = (from.parse().unwrap(), to.parse().unwrap());
        for k in from..to.min(ts.len().max(os.len())) {
            eprintln!(
                "  {k:3} {:<52} | {}",
                ts.get(k).cloned().unwrap_or_default(),
                os.get(k).cloned().unwrap_or_default()
            );
        }
    }
    if let Ok(slot) = std::env::var("SLOT") {
        let slot: i32 = slot.parse().unwrap();
        for (k, e) in o.executed.iter().enumerate() {
            let st = op
                .statements()
                .get(usize::try_from(e.statement).unwrap())
                .unwrap();
            if st.b == slot || st.c == slot || st.a == slot {
                eprintln!(
                    "  ours touches slot {slot} at executed {k}: {} | theirs {}",
                    os[k],
                    ts.get(k).cloned().unwrap_or_default()
                );
            }
        }
    }
    eprintln!("differ: {:?}", pair.differ(&tw, &t, &ow, &o));
}

#[test]
#[ignore = "debug: GEN_FILE names a generated t.qc to compile to ours-dbg.dat beside it"]
fn debug_compile_file() {
    let Ok(file) = std::env::var("GEN_FILE") else {
        return;
    };
    let text = std::fs::read(&file).unwrap();
    let mut db = Db::new();
    db.set_dialect(qc_syntax::Dialect::Fteqcc);
    let mut input = ModuleInput::default();
    db.set_file(FileId::new(0), PathBuf::from("t.qc"), text);
    input.compiled.push(FileId::new(0));
    let compiled = compile_module(&mut db, &input, |_| "t.qc".to_owned())
        .unwrap_or_else(|e| panic!("did not compile: {e:?}"));
    let out = std::path::Path::new(&file).with_file_name("ours-dbg.dat");
    std::fs::write(&out, qc_progs::write(&compiled.progs).unwrap()).unwrap();
    eprintln!("wrote {}", out.display());
}

// spec DIFF-12.19: a world set up under vkQuake's profile takes its runaway count, so a spawn
// function that runs about 250000 statements finishes there and fails with id's runaway under
// id's; a drawn call of the same loop then runs under id's count
#[test]
fn a_vkquake_world_runs_past_ids_runaway() {
    let progs = compile(
        "float x;\nvoid() worldspawn = { x = 0; while (x < 50000) x = x + 1; };\n\
         void() spin = { x = 0; while (x < 50000) x = x + 1; };\n",
    );
    let progs = Progs::read(&progs).unwrap();
    let scenario = scenario();
    let vkquake = World::new(&progs, &scenario, WORLD, &vkquake().into());
    assert!(vkquake.is_ok(), "{:?}", vkquake.err());
    let mut world = vkquake.unwrap();
    let spin = (0_i32..)
        .zip(progs.functions().iter())
        .find(|(_, f)| progs.string(f.s_name) == Some(b"spin".as_slice()))
        .unwrap()
        .0;
    let context = super::draw::Context {
        self_edict: 0,
        other_edict: 0,
        fields: Vec::new(),
        globals: Vec::new(),
        parms: Vec::new(),
        server: ServerState::Active,
    };
    let outcome = world.call(spin, &context);
    assert_eq!(
        outcome.kind,
        Some(ErrorKind::Runaway),
        "{:?}",
        outcome.error
    );
    let Err(CallsError::Setup(message)) = World::new(&progs, &scenario, WORLD, &Engine::default())
    else {
        panic!("id's runaway ends the setup");
    };
    assert!(message.contains("Runaway"), "{message}");
}

/// The progs `qc-codegen` writes for `source` after QuakeWorld's system defs, with `infokey`
/// (QW-9.6) and QuakeWorld's entry points.
fn compile_quakeworld(source: &str) -> Vec<u8> {
    let defs = format!(
        "{}string(entity e, string key) infokey = #80;\nvoid(string e) error = #10;\n",
        SystemDefs::of(Definitions::QuakeWorld).defs_source()
    );
    let entry = "void() main = {};\nvoid() StartFrame = {};\n\
        void() PlayerPreThink = {};\nvoid() PlayerPostThink = {};\nvoid() ClientKill = {};\n\
        void() ClientConnect = {};\nvoid() PutClientInServer = {};\n\
        void() ClientDisconnect = {};\nvoid() SetNewParms = {};\nvoid() SetChangeParms = {};\n\
        void() info_notnull = {};\n";
    let files = [
        ("defs.qc", defs),
        ("entry.qc", entry.to_owned()),
        ("t.qc", format!("{source}{PADDING}")),
    ];
    let mut db = Db::new();
    let mut input = ModuleInput::default();
    for (i, (name, text)) in files.iter().enumerate() {
        db.set_file(
            FileId::new(i),
            PathBuf::from(name),
            text.as_bytes().to_vec(),
        );
        input.compiled.push(FileId::new(i));
    }
    let names: Vec<String> = files.iter().map(|(n, _)| (*n).to_owned()).collect();
    let compiled = compile_module(&mut db, &input, |id| names[id.index()].clone())
        .unwrap_or_else(|e| panic!("{source:?} did not compile: {e:?}"));
    qc_progs::write(&compiled.progs).unwrap()
}

// spec DIFF-12.31: a QuakeWorld progs is read under QuakeWorld's definition and its world set
// up on QuakeWorld's slots; `--gamedir` puts `*gamedir` in the serverinfo, so a mod that
// refuses to run without one, as Team Fortress does, sets up
#[test]
fn a_quakeworld_world_has_its_game_directory() {
    let bytes = compile_quakeworld(
        "void() worldspawn = { if (infokey(world, \"*gamedir\") != \"fortress\") \
         error(\"no gamedir\"); };\n",
    );
    let engine = |gamedir: Option<&str>| Engine {
        profile: GameProfile::own(qc_progs::Game::QuakeWorld),
        gamedir: gamedir.map(str::to_owned),
    };
    let progs = engine(None).read(&bytes).unwrap();
    assert!(
        Engine::default().read(&bytes).is_err(),
        "a QuakeWorld progs is refused under Quake's definition"
    );
    let scenario = scenario();
    let world = World::new(&progs, &scenario, WORLD, &engine(Some("fortress")));
    assert!(world.is_ok(), "{:?}", world.err());
    let Err(CallsError::Setup(message)) = World::new(&progs, &scenario, WORLD, &engine(None))
    else {
        panic!("with no game directory the progs refuses to set up");
    };
    assert!(message.contains("no gamedir"), "{message}");
}

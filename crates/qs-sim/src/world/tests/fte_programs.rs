// SPDX-License-Identifier: GPL-3.0-or-later

//! The programs that a server runs beside its first under FTEQW (FTEVM-24, FTEBI-52).

use std::rc::Rc;

use qc_builtins::system::{Host, MemorySystem, System};
use qc_progs::{Def, Engine, Format, Progs, ReadOptions};
use qc_types::Slot;
use qs_bsp::BspVersion;

use super::{
    P, Running, World, bsp, compile, compile_for_fteqw, compile_texts, entity, ledge, quake_on,
    running_from, running_on,
};
use crate::rerelease::BuiltinTable;
use crate::{LoadOptions, QcValue, SaveError};

/// What the programs here call.
const CALLS: &str = "void(string text, ...) dprint = #25;\n\
     float(string name) addprogs = #202;\n\
     __variant(float program, string name) externvalue = #203;\n\
     void(float program, __variant value, string name) externset = #204;\n\
     __variant(float program, string name, ...) externcall = #201;\n\
     string(float number) ftos = #26;\n\
     string(string text, ...) strcat = #115;\n\
     void(string name, string value) cvar_set = #72;\n\
     void(string text) say = { dprint(text, \"\\n\"); };\n";

/// A program for any game: its checksum is 0.
fn addon(source: &str) -> Vec<u8> {
    const CRC_AT: core::ops::Range<usize> = 4..8;
    let mut bytes = compile_for_fteqw(&format!("{CALLS}{source}"));
    bytes[CRC_AT].copy_from_slice(&0_i32.to_le_bytes());
    bytes
}

/// What a game with `files` loads its level with.
fn options(files: &[(&str, &[u8])], settings: &[(&str, &str)]) -> LoadOptions {
    LoadOptions {
        profile: quake_on(Engine::Fteqw),
        program_file: "progs.dat".to_owned(),
        system: Some(Host::Given(Rc::new(MemorySystem::new(b"id1", files)))),
        settings: settings
            .iter()
            .chain(&[("developer", "1")])
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect(),
        ..LoadOptions::default()
    }
}

/// `files` as a level reads them.
fn owned(files: &[(&str, &[u8])]) -> Vec<(String, Vec<u8>)> {
    let files = files.iter();
    files
        .map(|(name, bytes)| ((*name).to_owned(), bytes.to_vec()))
        .collect()
}

/// A level whose game has `files`, with one entity of the class `ticker`.
fn level(source: &str, files: &[(&str, &[u8])], settings: &[(&str, &str)]) -> Running {
    level_with(source, files, options(files, settings))
}

/// [`level`] with other options.
fn level_with(source: &str, files: &[(&str, &[u8])], options: LoadOptions) -> Running {
    running_from(
        &ledge(),
        compile_for_fteqw(&format!("{CALLS}{source}")),
        &entity("ticker", "0 0 0", ""),
        owned(files),
        options,
    )
}

/// Why a level does not load.
fn failure(source: &str, files: &[(&str, &[u8])], settings: &[(&str, &str)]) -> String {
    let progs = compile_for_fteqw(&format!("{CALLS}{source}"));
    let progs = Progs::read_with(&progs, ReadOptions::UNCHECKED).unwrap();
    let mut map = bsp(&ledge());
    let ticker = entity("ticker", "0 0 0", "");
    let lump = format!("{{\n\"classname\" \"worldspawn\"\n}}\n{ticker}");
    map.entity_lump = Box::leak(lump.into_bytes().into_boxed_slice());
    let options = options(files, settings);
    let files = owned(files);
    let read = move |name: &str| {
        let found = files.iter().find(|(file, _)| file == name);
        found.map(|(_, bytes)| bytes.clone())
    };
    let loaded = World::load(&progs, "test", &map, Rc::new(read), options);
    loaded.err().unwrap().to_string()
}

/// The lines that the programs have printed that start with `+`.
fn said(run: &Running) -> Vec<String> {
    let console = String::from_utf8_lossy(&run.world.server.console_out);
    let lines = console.lines().filter_map(|line| line.strip_prefix('+'));
    lines.map(str::to_owned).collect()
}

fn console(run: &Running) -> String {
    String::from_utf8_lossy(&run.world.server.console_out).into_owned()
}

// spec FTEBI-52.1: `addprogs` gives the program's number
// spec FTEBI-52.2: a second time it is the same program
// spec FTEVM-24.2, FTEVM-24.3: each program has its own globals and its own texts, and the other
// reads both
// spec FTEVM-24.5: a function of one program runs when another calls its value
// spec FTEBI-19.6: `externcall` comes back to its caller, whatever the function calls
#[test]
fn a_program_adds_another_and_calls_it() {
    let added = addon(
        "var float total = 3; string name = \"the added\";\n\
         float(float more) add = { total += more; say(strcat(\"+added \", ftos(total))); return total * 2; };\n",
    );
    let run = level(
        "var float total = 100;\n\
         void() ticker = {\n\
           float program = addprogs(\"more.dat\");\n\
           say(strcat(\"+number \", ftos(program), \" \", ftos(addprogs(\"more.dat\"))));\n\
           float(float) f = externvalue(program, \"add\");\n\
           say(strcat(\"+called \", ftos(f(4))));\n\
           say(strcat(\"+called \", ftos(externcall(program, \"add\", 1))));\n\
           say(strcat(\"+holds \", ftos(externvalue(program, \"total\")), \" \", ftos(total)));\n\
           string name = externvalue(program, \"name\");\n\
           say(strcat(\"+named \", name));\n\
           externset(program, 50, \"total\");\n\
           say(strcat(\"+called \", ftos(f(0))));\n\
         };\n",
        &[("more.dat", &added)],
        &[],
    );
    assert_eq!(
        said(&run),
        [
            "number 1 1",
            "added 7",
            "called 14",
            "added 8",
            "called 16",
            "holds 8 100",
            "named the added",
            "added 50",
            "called 100",
        ],
        "{}",
        console(&run)
    );
}

// spec FTEBI-52.1: no name is no program
// spec FTEBI-52.2: a name with no room and a file that is not there give -1
// spec FTEBI-52.4: a program of another game's is refused, and so is a file that is no program
#[test]
fn a_program_that_cannot_be_added_is_minus_1() {
    let mut other_game = addon("float total = 1;");
    other_game[4..8].copy_from_slice(&54730_i32.to_le_bytes());
    let mut old = addon("float total = 1;");
    old[..4].copy_from_slice(&5_i32.to_le_bytes());
    let run = level(
        &format!(
            "void() ticker = {{\n\
               say(strcat(\"+\", ftos(addprogs(\"\"))));\n\
               say(strcat(\"+\", ftos(addprogs(\"{}\"))));\n\
               say(strcat(\"+\", ftos(addprogs(\"none.dat\"))));\n\
               say(strcat(\"+\", ftos(addprogs(\"qw.dat\"))));\n\
               say(strcat(\"+\", ftos(addprogs(\"old.dat\"))));\n\
             }};\n",
            "n".repeat(128)
        ),
        &[("qw.dat", &other_game), ("old.dat", &old)],
        &[],
    );
    assert_eq!(said(&run), ["-1"; 5]);
    let console = console(&run);
    for line in [
        "\nFailed to load none.dat\n",
        "\nUnable to load \"qw.dat\" due to mismatched gametype/progdefs\nFailed to load qw.dat\n",
        "\nold.dat has wrong version number (5 should be 6)\nFailed to load old.dat\n",
    ] {
        assert!(console.contains(line), "{line}\n{console}");
    }
    assert!(!console.contains("Failed to load nnnn"), "{console}");
}

// spec FTEBI-52.5: a program is told the engine's version, and says its own
#[test]
fn a_program_is_told_the_version() {
    let added = addon(
        "float(float version) VersionChat = { say(strcat(\"+chat \", ftos(version))); return 2.5; };\n\
         void(float version) FTE_init = { say(strcat(\"+init \", ftos(version))); };\n",
    );
    let run = level(
        "void() ticker = { addprogs(\"more.dat\"); };",
        &[("more.dat", &added)],
        &[],
    );
    assert_eq!(said(&run), ["chat 10700", "init 10700"]);
    let warning = "Warning: Progs may not be fully compatible\n (2.50 != 10700)\n";
    assert!(console(&run).contains(warning), "{}", console(&run));
}

// spec FTEBI-52.6: the programs that the files and the settings name are added in FTE's order, each
// with the number of the one before it
// spec FTEBI-49.2: `initents` of every program runs once the entities are there
#[test]
fn the_game_names_the_programs_to_start_with() {
    let program = |name: &str| {
        addon(&format!(
            "void(float before) init = {{ say(strcat(\"+{name} \", ftos(before))); }};\n\
             void() initents = {{ say(\"+{name} ents\"); }};\n"
        ))
    };
    let (a, b, c, d) = (program("a"), program("b"), program("c"), program("d"));
    let run = level(
        "void(float before) init = { say(strcat(\"+first \", ftos(before))); };\n\
         void() initents = { say(\"+first ents\"); };\n\
         void() ticker = {};\n",
        &[
            ("a.dat", &a),
            ("b.dat", &b),
            ("fteadd.dat", &c),
            ("d.dat", &d),
            // The two characters after the `=` are passed over.
            (
                "mod.gam",
                b"game=x\nextraprogs=xxa.dat;b.dat;a.dat;no\nmore=1\n",
            ),
        ],
        &[("addon3", "d.dat"), ("addon4", "b.dat")],
    );
    assert_eq!(
        said(&run),
        [
            "a 0",
            "b 1",
            "c 2",
            "first 3",
            "d 0",
            "first ents",
            "a ents",
            "b ents",
            "c ents",
            "d ents",
        ],
        "{}",
        console(&run)
    );
}

// spec FTEBI-52.6: a first program with `AddAddonProgs` adds the programs itself
#[test]
fn the_first_program_may_add_the_rest() {
    let added = addon("void(float before) init = { say(\"+never\"); };\n");
    let run = level(
        "void(string name) AddAddonProgs = { say(strcat(\"+asked \", name, \" \", ftos(addprogs(name)))); };\n\
         void() ticker = {};\n",
        &[("d.dat", &added)],
        &[("addon0", "d.dat")],
    );
    assert_eq!(said(&run), ["asked d.dat 1"]);
}

// spec FTEVM-24.4: a program that is added before the entities are made may give them fields; one
// that is added later may use the ones there are
#[test]
fn an_added_program_brings_its_fields() {
    let early = addon(
        ".float t_new;\n\
         void(entity e) mark = { e.t_new = 7; e.frags = e.t_new + 1; };\n",
    );
    let run = level(
        ".float t_new2;\n\
         void() ticker = { self.t_new2 = 2; void(entity e) f = externvalue(1, \"mark\"); f(self); \
         say(strcat(\"+\", ftos(self.frags), \" \", ftos(self.t_new2))); };\n",
        &[("e.dat", &early)],
        &[("addon0", "e.dat")],
    );
    assert_eq!(said(&run), ["8 2"], "{}", console(&run));
}

// spec FTEVM-24.7: a program that is added late and needs a new field ends the game
#[test]
fn a_late_program_cannot_give_a_field() {
    let late = addon(
        ".float t_new;\n\
         void(entity e) mark = { e.t_new = 7; };\n",
    );
    let failed = std::panic::catch_unwind(core::panic::AssertUnwindSafe(|| {
        level(
            "void() ticker = { addprogs(\"late.dat\"); };",
            &[("late.dat", &late)],
            &[],
        )
    }));
    assert!(failed.is_err(), "the level does not start");
}

// spec FTEBI-51.1, FTEBI-51.2: a global of a setting makes it, and takes its value
// spec FTEBI-51.3: it follows the setting from the next call on, in every program
#[test]
fn a_global_holds_a_setting() {
    let added = addon(
        "var float autocvar_t_speed = 9;\n\
         void() tell = { say(strcat(\"+added \", ftos(autocvar_t_speed))); };\n",
    );
    let run = level(
        "var float autocvar_t_speed = 5; var string autocvar_t_name = \"none\";\n\
         vector autocvar_t_way = '1 2 3'; float autocvar_t_set = 1;\n\
         void() ticker = {\n\
           say(strcat(\"+\", ftos(autocvar_t_speed), \" \", autocvar_t_name, \" \", ftos(autocvar_t_way_y), \" \", ftos(autocvar_t_set)));\n\
           void() tell = externvalue(1, \"tell\"); tell();\n\
           cvar_set(\"t_speed\", \"12\"); cvar_set(\"t_name\", \"new\"); cvar_set(\"t_way\", \"4 5 6\");\n\
           say(strcat(\"+\", ftos(autocvar_t_speed), \" \", autocvar_t_name, \" \", ftos(autocvar_t_way_y)));\n\
           tell();\n\
         };\n",
        &[("a.dat", &added)],
        &[("t_set", "8"), ("addon0", "a.dat")],
    );
    assert_eq!(
        said(&run),
        ["5 none 2 8", "added 5", "12 new 5", "added 12"],
        "{}",
        console(&run)
    );
}

// spec FTEBI-51.4: a text in a global is as the player's language has it
#[test]
fn a_text_is_translated() {
    let texts = b"msgid \"Hello\"\nmsgstr \"Hallo\"\nmsgid \"Bye\"\nmsgstr \"\"\n";
    let run = level(
        "string dotranslate_hello = \"Hello\"; string dotranslate_bye = \"Bye\";\n\
         void() ticker = { say(strcat(\"+\", dotranslate_hello, \" \", dotranslate_bye)); };\n",
        &[("progs.dat.de.po", texts)],
        &[("lang", "de-AT")],
    );
    assert_eq!(said(&run), ["Hallo Bye"], "{}", console(&run));
}

// spec FTEBI-52.4: a program with the game's own checksum may be added
// spec FTEVM-24.6: the server's programs have `self` in common
#[test]
fn a_program_of_the_same_game_may_be_added() {
    let added = compile("void() ticker = { self.frags = 4; };");
    let run = level(
        "void() ticker = { addprogs(\"old.dat\"); void() f = externvalue(1, \"ticker\"); f(); \
         say(strcat(\"+\", ftos(self.frags))); };\n",
        &[("old.dat", &added)],
        &[],
    );
    assert_eq!(said(&run), ["4"], "{}", console(&run));
}

// spec FTEVM-24.5: a function that a program declares `extern` is the one of that name in another,
// and none when no program has it
#[test]
fn an_added_program_calls_the_first_by_name() {
    let added = addon(
        "extern void(float x) of_the_first; extern void() of_nobody;\n\
         void() back = { of_the_first(3); if (!of_nobody) say(\"+nobody\"); else of_nobody(); };\n",
    );
    let run = level(
        "void(float x) of_the_first = { say(strcat(\"+told \", ftos(x))); };\n\
         void() ticker = { void() f = externvalue(addprogs(\"more.dat\"), \"back\"); f(); };\n",
        &[("more.dat", &added)],
        &[],
    );
    assert_eq!(said(&run), ["told 3", "nobody"], "{}", console(&run));
    let warning =
        "Warning: Runtime-linked function of_nobody could not be found (loading more.dat)\n";
    assert!(console(&run).contains(warning), "{}", console(&run));
}

// spec FTEVM-24.1: a program knows its number
// spec FTEVM-24.2: a pointer of one program changes the other's global
#[test]
fn a_program_points_to_its_own_globals() {
    let added = addon(
        "float thisprogs; var float held = 6; float *at;\n\
         void() point = { at = &held; };\n\
         void() tell = { say(strcat(\"+\", ftos(thisprogs), \" \", ftos(*at), \" \", ftos(held))); };\n",
    );
    let run = level(
        "float thisprogs;\n\
         void() ticker = {\n\
           addprogs(\"a.dat\"); addprogs(\"b.dat\");\n\
           externcall(1, \"point\"); externcall(2, \"point\");\n\
           float *at = externvalue(2, \"at\"); *at = 9;\n\
           say(strcat(\"+\", ftos(thisprogs)));\n\
           for (float n = 1; n <= 2; n++) { void() tell = externvalue(n, \"tell\"); tell(); }\n\
         };\n",
        &[("a.dat", &added), ("b.dat", &added)],
        &[],
    );
    assert_eq!(said(&run), ["0", "1 6 6", "2 9 9"], "{}", console(&run));
}

// spec FTEVM-24.6: a shared global has one value in both programs, when each has it in the same
// slot; one that is not shared has two
#[test]
fn programs_share_a_global_by_its_slot() {
    // Both programs are the same up to here, so both have the globals in the same slots.
    const HELD: &str = "shared float common; float apart; shared vector way;\n";
    let added = addon(&format!(
        "{HELD}void() change = {{ common += 1; apart += 1; way_z += 2; }};\n"
    ));
    let run = level(
        &format!(
            "{HELD}void() ticker = {{\n\
               void() change = externvalue(addprogs(\"more.dat\"), \"change\");\n\
               common = 10; apart = 20; way = '1 2 3';\n\
               change(); change();\n\
               say(strcat(\"+\", ftos(common), \" \", ftos(apart), \" \", ftos(way_x), \" \", ftos(way_z)));\n\
             }};\n"
        ),
        &[("more.dat", &added)],
        &[],
    );
    assert_eq!(said(&run), ["12 20 1 7"], "{}", console(&run));
}

// spec FTEVM-24.7: a program whose globals hold no string is not added
#[test]
fn a_program_with_no_string_is_not_added() {
    let files = [(
        "t.qc",
        "#pragma target fte\nentity self;\nvoid() nothing = {};\n".to_owned(),
    )];
    let (mut bare, _) = compile_texts(&files, qc_sema::Dialect::Fteqcc);
    bare[4..8].copy_from_slice(&0_i32.to_le_bytes());
    let run = level(
        "void() ticker = { say(strcat(\"+\", ftos(addprogs(\"bare.dat\")))); };",
        &[("bare.dat", &bare)],
        &[],
    );
    assert_eq!(said(&run), ["-1"], "{}", console(&run));
    assert!(console(&run).contains("load a string-stripped progs as an addon"));
}

// spec FTEVM-24.7: there are at most 64 programs, the first included
#[test]
fn there_are_as_many_programs_as_ftes() {
    const ADDED: usize = 65;
    let added = addon("var float held = 2;");
    let names: Vec<String> = (0..ADDED).map(|n| format!("p{n}.dat")).collect();
    let files: Vec<(&str, &[u8])> = names.iter().map(|name| (&**name, &*added)).collect();
    let run = level(
        &format!(
            "void() ticker = {{ float last;\n\
               for (float n = 0; n < {ADDED}; n++) {{\n\
                 float number = addprogs(strcat(\"p\", ftos(n), \".dat\"));\n\
                 if (number > 0) last = number; else say(strcat(\"+none for \", ftos(n)));\n\
               }}\n\
               say(strcat(\"+\", ftos(last), \" \", ftos(externvalue(last, \"held\"))));\n\
             }};\n"
        ),
        &files,
        &[],
    );
    assert_eq!(
        said(&run),
        ["none for 63", "none for 64", "63 2"],
        "{}",
        console(&run)
    );
}

// spec FTEVM-24.8: a builtin that an added program calls writes the first program's globals
#[test]
fn the_engine_has_the_first_programs_globals() {
    let added = addon(
        "void(vector angles) turned = #1;\n\
         void() turn = { v_forward = '5 6 7'; turned('0 90 0'); say(strcat(\"+\", ftos(v_forward_y))); };\n",
    );
    let run = level(
        "void() ticker = { externcall(addprogs(\"more.dat\"), \"turn\"); \
         say(strcat(\"+\", ftos(v_forward_y))); };\n",
        &[("more.dat", &added)],
        &[],
    );
    assert_eq!(said(&run), ["6", "1"], "{}", console(&run));
}

// spec WORLD-10.8: a game whose program has added others is not reloaded, and goes on
#[test]
fn a_game_with_added_programs_is_not_reloaded() {
    let added = addon("float total = 1;");
    let source = "void() ticker = { addprogs(\"more.dat\"); };";
    let mut run = level(source, &[("more.dat", &added)], &[]);
    let old = Progs::read_with(&run.progs, ReadOptions::UNCHECKED).unwrap();
    let reloaded = run.world.reload(&old, &old, BuiltinTable::Id);
    assert_eq!(
        reloaded.err().unwrap().to_string(),
        "the program runs with others that it added (more.dat), so it cannot be reloaded: start \
         the level again"
    );
    run.frames(1, 0.05).unwrap();
}

// spec WORLD-10.7: a reloaded program has its builtins of number 0 by name
#[test]
fn a_reloaded_program_finds_its_builtins_by_name() {
    let source = "string(string s) strtoupper = #0;\n\
                  void() tick = { say(strtoupper(\"+again\")); self.nextthink = time + 0.1; };\n\
                  void() ticker = { self.think = tick; self.nextthink = time + 0.1; };\n";
    let mut run = level(source, &[], &[]);
    let old = Progs::read_with(&run.progs, ReadOptions::UNCHECKED).unwrap();
    run.world.reload(&old, &old, BuiltinTable::Id).unwrap();
    run.world.server.console_out.clear();
    run.frames(3, 0.1).unwrap();
    assert!(
        said(&run).contains(&"AGAIN".to_owned()),
        "{}",
        console(&run)
    );
}

// spec FTEVM-24.11: a game whose program has added others is not saved
#[test]
fn a_game_with_added_programs_is_not_saved() {
    let added = addon("float total = 1;");
    let source = "void() ticker = { if (cvar(\"t_adds\")) addprogs(\"more.dat\"); };";
    let source = format!("float(string name) cvar = #45;\n{source}");
    for (adds, refused) in [("0", None), ("1", Some(SaveError::Added))] {
        let mut run = level(&source, &[("more.dat", &added)], &[("t_adds", adds)]);
        run.connect();
        run.world.set_float_field(P, "health", 100.0);
        let progs = Progs::read_with(&run.progs, ReadOptions::UNCHECKED).unwrap();
        assert_eq!(run.world.save_game(&progs).err(), refused);
    }
}

// spec FTEBI-49.7: a class has the function of the last program that has one
#[test]
fn the_last_program_spawns_an_entity() {
    let says = |name: &str| {
        addon(&format!(
            "void() ticker = {{ say(strcat(\"+{name} \", self.classname)); }};\n"
        ))
    };
    let (first, last) = (says("one"), says("two"));
    let files: [(&str, &[u8]); 2] = [("a.dat", &first), ("b.dat", &last)];
    let run = level(
        "void() ticker = { say(\"+the first\"); };",
        &files,
        &[("addon0", "a.dat"), ("addon1", "b.dat")],
    );
    assert_eq!(said(&run), ["two ticker"]);
}

// spec FTEBI-52.5: a program that gives a version below 0 ends the game
#[test]
fn a_program_may_refuse_the_engine() {
    let added = addon("float(float version) VersionChat = { return -1; };\n");
    let source = "void() ticker = { addprogs(\"more.dat\"); };";
    let error = failure(source, &[("more.dat", &added)], &[]);
    let message = "PR_LoadProgs: progs.dat is not compatible with EXE version";
    assert!(error.contains(message), "{error}");
}

// spec BRIDGE-3.4, WORLD-9.4: the debugger reads the functions, globals and fields of the program
// that it stopped in
#[test]
fn the_debugger_knows_the_added_programs() {
    let early = addon(
        "var float total = 3; .float t_new; .void() t_then;\n\
         void() after = {};\n\
         void(float more) add = { local float twice; twice = more * 2; total = twice; };\n\
         void(entity e) mark = { e.t_new = 7; e.t_then = after; };\n",
    );
    let run = level(
        "var float total = 100;\n\
         void() ticker = { externcall(1, \"mark\", self); externcall(1, \"add\", 4); };\n",
        &[("e.dat", &early)],
        &[("addon0", "e.dat")],
    );
    let progs = Progs::read_with(&run.progs, ReadOptions::UNCHECKED).unwrap();
    let world = &run.world;
    let add = world.function_index(&progs, b"add").unwrap();
    let value = |function, name| world.evaluate(&progs, function, name);
    assert_eq!(value(None, "total"), Ok(QcValue::Float(100.0)));
    assert_eq!(value(Some(add), "total"), Ok(QcValue::Float(8.0)));
    // A local is what it was before the call once the function has returned (VM-12).
    assert_eq!(value(Some(add), "twice"), Ok(QcValue::Float(0.0)));
    assert!(value(None, "twice").is_err(), "a local of another function");

    let ticker = (1..world.num_edicts())
        .find(|&n| world.classname(&progs, n) == "ticker")
        .unwrap();
    let then = QcValue::Function("after".to_owned());
    let has = |name| world.edict_field(&progs, ticker, name);
    assert_eq!(has("t_new"), Some(QcValue::Float(7.0)));
    assert_eq!(has("t_then"), Some(then.clone()));
    let fields = world.edict_fields(&progs, ticker).unwrap();
    assert!(fields.iter().any(|f| f.name == "t_then" && f.value == then));

    let first = world.machine().function(&progs, add).unwrap();
    let at = world.locate(&progs, &[1], add, first.first_statement);
    assert_eq!((at.function.as_str(), at.source), ("add", None));
}

// spec PHYS-13.7: `profile` counts the functions of every program
#[test]
fn a_profile_has_the_added_programs() {
    let added = addon("void() busy = { local float i; for (i = 0; i < 100; i++) i = i + 0; };\n");
    let mut run = level(
        "void() ticker = { addprogs(\"more.dat\"); };\n\
         void() StartFrame = { externcall(1, \"busy\"); };\n",
        &[("more.dat", &added)],
        &[],
    );
    run.frames(1, 0.1).unwrap();
    let progs = Progs::read_with(&run.progs, ReadOptions::UNCHECKED).unwrap();
    run.world.server.console_out.clear();
    run.world.console("profile\n");
    run.world.execute_console(&progs);
    let console = console(&run);
    let busiest = console.lines().next().unwrap_or_default();
    assert!(busiest.ends_with(" busy"), "{console}");
}

// spec FTEBI-16.8: a core has the functions and the globals of each program
#[test]
fn a_core_has_every_program() {
    let added = addon(
        "void() coredump = #0:coredump;\n\
         var float t_held = 3;\n\
         void() inner = { local float t_local = 6; coredump(); say(ftos(t_local)); };\n",
    );
    let files: [(&str, &[u8]); 1] = [("more.dat", &added)];
    let kept = Rc::new(MemorySystem::new(b"mod", &files));
    let options = LoadOptions {
        system: Some(Host::Given(kept.clone())),
        ..options(&files, &[])
    };
    level_with(
        "var float t_first = 2;\n\
         void() ticker = { externcall(addprogs(\"more.dat\"), \"inner\"); };\n",
        &files,
        options,
    );
    let core = String::from_utf8(kept.read(b"core.txt").unwrap()).unwrap();
    let (stack, globals) = core.split_once("globals 0 {").unwrap();
    assert!(stack.contains("\t\t\"t_local\"\t\"6\"\n"), "{core}");
    let (first, second) = globals.split_once("globals 1 {").unwrap();
    assert!(first.contains("\"t_first\" \"2\"\n"), "{core}");
    assert!(!first.contains("t_held"), "{core}");
    assert!(second.contains("\"t_held\" \"3\"\n"), "{core}");
}

// spec FTEVM-24.5: a file of the 32-bit layout does not run without the function that it declares
// `extern`
#[test]
fn a_wide_program_needs_its_functions() {
    let added = addon(
        "extern void() of_nobody;\n\
         void() back = { of_nobody(); };\n",
    );
    let mut file = Progs::read_with(&added, ReadOptions::UNCHECKED)
        .unwrap()
        .to_file();
    file.format = Format::Fte32;
    file.layout = None;
    let added = qc_progs::write(&file).unwrap();
    let source = "void() ticker = { addprogs(\"more.dat\"); };";
    let error = failure(source, &[("more.dat", &added)], &[]);
    assert!(error.contains("of_nobody"), "{error}");
}

// spec FTEBI-52.6: a map of Half-Life's format has a program of its own, whose `init` runs in place
// of the first's
#[test]
fn a_half_life_map_has_its_own_program() {
    let added = addon("void(float before) init = { say(\"+of the map\"); };\n");
    let source = "void(float before) init = { say(\"+first\"); }; void() ticker = {};\n";
    let with: [(&str, &[u8]); 1] = [("hlbsp.dat", &added)];
    for (version, files, expected) in [
        (BspVersion::Valve, &with[..], "of the map"),
        (BspVersion::Valve, &[], "first"),
        (BspVersion::Bsp29, &with[..], "first"),
    ] {
        let mut map = bsp(&ledge());
        map.version = version;
        let run = running_on(
            map,
            compile_for_fteqw(&format!("{CALLS}{source}")),
            &entity("ticker", "0 0 0", ""),
            owned(files),
            options(files, &[]),
        );
        assert_eq!(said(&run), [expected], "{version:?}");
    }
}

// spec FTEVM-24.3: a text outside the program's own strings stays as it is, with a warning
#[test]
fn a_text_that_is_not_there_is_told() {
    let added = addon("string t_text = \"a text\";\n");
    let mut file = Progs::read_with(&added, ReadOptions::UNCHECKED)
        .unwrap()
        .to_file();
    let named = |def: &&Def| {
        let name = usize::try_from(def.s_name).unwrap();
        file.strings[name..].starts_with(b"t_text\0")
    };
    let text = file.global_defs.iter().find(named).unwrap().ofs;
    file.globals[usize::try_from(text).unwrap()] = Slot::from_i32(0x0100_0000);
    let added = qc_progs::write(&file).unwrap();
    let run = level(
        "void() ticker = { say(strcat(\"+\", ftos(addprogs(\"more.dat\")))); };",
        &[("more.dat", &added)],
        &[],
    );
    assert_eq!(said(&run), ["1"]);
    let warning = "PR_LoadProgs: invalid string value (1000000 >= ";
    assert!(console(&run).contains(warning), "{}", console(&run));
}

// spec FTEBI-19.1: program -2 is the first that has the function and -3 the last
#[test]
fn a_function_may_be_in_any_program() {
    let added = |name: &str| addon(&format!("void() told = {{ say(\"+{name}\"); }};\n"));
    let run = level(
        "void() ticker = { externcall(-2, \"told\"); externcall(-3, \"told\"); };\n",
        &[("one.dat", &added("one")), ("two.dat", &added("two"))],
        &[("addon0", "one.dat"), ("addon1", "two.dat")],
    );
    assert_eq!(said(&run), ["one", "two"]);
}

// spec FTEBI-19.1: a number past 64 is told
#[test]
fn a_program_past_the_last_is_told() {
    let run = level(
        "void() ticker = { externcall(64, \"none\"); externcall(65, \"none\"); };\n",
        &[],
        &[],
    );
    let told = console(&run);
    assert!(!told.contains("Progsnum 64 "), "{told}");
    assert!(told.contains("Progsnum 65 out of bounds\n"), "{told}");
}

// spec FTEBI-16.8: a function whose number is past the first program's last is shown as bad
#[test]
fn a_core_measures_functions_by_the_first_program() {
    use core::fmt::Write as _;

    let mut source = "void() coredump = #0:coredump;\n".to_owned();
    for number in 0..100 {
        writeln!(source, "void() unused{number} = {{}};").unwrap();
    }
    source.push_str("void() inner = { local void() held = unused99; coredump(); held(); };\n");
    let added = addon(&source);
    let files: [(&str, &[u8]); 1] = [("more.dat", &added)];
    let kept = Rc::new(MemorySystem::new(b"mod", &files));
    let options = LoadOptions {
        system: Some(Host::Given(kept.clone())),
        ..options(&files, &[])
    };
    level_with(
        "void() ticker = { externcall(addprogs(\"more.dat\"), \"inner\"); };\n",
        &files,
        options,
    );
    let core = String::from_utf8(kept.read(b"core.txt").unwrap()).unwrap();
    assert!(core.contains("\t\t\"held\"\t\"bad function 1:"), "{core}");
}

// spec FTEBI-13.4: bytes that are not all in memory give an empty text
#[test]
fn bytes_that_are_not_there_encode_to_nothing() {
    let run = level(
        "string(const void *data, int size) base64encode = #0:base64encode;\n\
         void(int size) encoded = {\n\
           say(strcat(\"+\", base64encode((void *)strcat(\"f\", \"oo\"), size), \".\"));\n\
         };\n\
         void() ticker = { encoded(2i); encoded(3i); encoded(4i); };\n",
        &[],
        &[],
    );
    assert_eq!(said(&run), ["Zm8=.", ".", "."]);
}

// spec FTEVM-24.6: a shared global keeps its value when a builtin that an added program calls runs
// another function of that program
#[test]
fn a_builtin_runs_a_function_with_the_shared_globals() {
    const HELD: &str = "shared float common;\n";
    let added = addon(&format!(
        "{HELD}void() inner = {{ say(strcat(\"+in \", ftos(common))); common += 1; }};\n\
         void() outer = {{ common = 5; externcall(1, \"inner\"); say(strcat(\"+out \", ftos(common))); }};\n"
    ));
    let run = level(
        &format!(
            "{HELD}void() ticker = {{\n\
               void() outer = externvalue(addprogs(\"more.dat\"), \"outer\");\n\
               common = 1; outer(); say(strcat(\"+\", ftos(common)));\n\
             }};\n"
        ),
        &[("more.dat", &added)],
        &[],
    );
    assert_eq!(said(&run), ["in 5", "out 6", "6"], "{}", console(&run));
}

// spec FTEBI-52.6: the list is found however long `mod.gam` is
#[test]
fn a_long_list_of_programs_is_read() {
    const BEFORE: usize = 5000;
    let added = addon("void(float before) init = { say(\"+there\"); };\n");
    let list = format!("// {}\nextraprogs=xxa.dat;\n", "x".repeat(BEFORE));
    let run = level(
        "void() ticker = {};\n",
        &[("a.dat", &added), ("mod.gam", list.as_bytes())],
        &[],
    );
    assert_eq!(said(&run), ["there"], "{}", console(&run));
}

// spec FTEVM-24.6: what reads the globals of a program knows the type of a shared one
#[test]
fn a_shared_global_is_read_by_its_type() {
    let run = level(
        "shared float common;\nvoid() ticker = { common = 7; };\n",
        &[],
        &[],
    );
    let progs = Progs::read_with(&run.progs, ReadOptions::UNCHECKED).unwrap();
    let globals = run.world.named_globals(&progs);
    let common = globals.iter().find(|global| global.name == "common");
    assert_eq!(common.unwrap().value, QcValue::Float(7.0));
}

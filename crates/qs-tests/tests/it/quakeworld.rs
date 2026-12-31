// SPDX-License-Identifier: GPL-3.0-or-later

//! QuakeWorld's system definitions compiled by our compiler give the header CRC QuakeWorld's
//! engine requires, and the program loads under that game only (L-93, QW-1).

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use std::fmt::Write as _;
use std::path::PathBuf;

use qc_builtins::{EngineState, MockBuiltins, Precache, Unimplemented};
use qc_codegen::compile_module;
use qc_edict::EdictNumber;
use qc_edict::system::SystemDefs;
use qc_progs::{Def, Definitions, Game, GameProfile, Progs, ReadError, ReadOptions};
use qc_sema::{Db, FileId, ModuleInput};
use qc_types::{Etype, Slot};
use qc_vm::{ErrorKind, Machine, NoObserver, RunError, ServerState};

mod client;
mod server;

/// The progs our compiler writes for system definitions `definitions`, each entry point an
/// empty function.
fn defs_progs(definitions: Definitions) -> Vec<u8> {
    progs_with(definitions, "")
}

/// The progs our compiler writes for system definitions `definitions` and `source`, each entry
/// point `source` does not define an empty function.
pub(crate) fn progs_with(definitions: Definitions, source: &str) -> Vec<u8> {
    let defs = SystemDefs::of(definitions);
    let mut bodies = String::new();
    for var in defs.globals() {
        // An entry point the source defines is its own.
        if var.etype == Etype::Function && !source.contains(&format!("void() {} =", var.name)) {
            _ = writeln!(bodies, "void() {} = {{}};", var.name);
        }
    }
    // spec FTE-24.6: Hexen II's definitions get its CRC on FTEQCC's Hexen II target.
    let (dialect, target) = match definitions.game() {
        Game::Hexen2 => (qc_syntax::Dialect::Fteqcc, "#pragma target hexen2\n"),
        Game::Quake | Game::QuakeWorld => (qc_syntax::Dialect::Vanilla, ""),
    };
    let files = [
        ("defs.qc", format!("{target}{}", defs.defs_source())),
        ("bodies.qc", bodies),
        ("source.qc", source.to_owned()),
    ];
    let names = files.each_ref().map(|(name, _)| (*name).to_owned());
    let mut db = Db::new();
    db.set_dialect(dialect);
    let mut input = ModuleInput::default();
    for (i, (name, text)) in files.into_iter().enumerate() {
        db.set_file(FileId::new(i), PathBuf::from(name), text.into_bytes());
        input.compiled.push(FileId::new(i));
    }
    let compiled = compile_module(&mut db, &input, |id| names[id.index()].clone()).unwrap();
    qc_progs::write(&compiled.progs).unwrap()
}

// spec QW-1.2: QuakeWorld's system definitions compiled carry header CRC 54730, which
// QuakeWorld's engine loads and Quake's refuses; Quake's carry 5927 and the reverse holds
// spec H2-1.1: each of Hexen II's three sets compiled carries its CRC, which Hexen II's engine
// loads and the others refuse
#[test]
fn each_games_definitions_compile_to_its_header_crc() {
    for definitions in Definitions::ALL {
        let bytes = defs_progs(definitions);
        let game = definitions.game();
        let progs = Progs::read_with(&bytes, ReadOptions::of(game)).unwrap();
        assert_eq!(
            progs.header().crc,
            definitions.header_crc(),
            "{definitions:?}"
        );
        for other in Game::ALL.into_iter().filter(|&other| other != game) {
            assert_eq!(
                Progs::read_with(&bytes, ReadOptions::of(other)).map(drop),
                Err(ReadError::HeaderCrc {
                    crc: definitions.header_crc()
                }),
                "{definitions:?} under {other:?}"
            );
        }
    }
}

// spec QW-1.3, QW-1.4: a program compiled against QuakeWorld's definitions puts each system
// global and field at the slot QuakeWorld's table gives
#[test]
fn quake_world_definitions_compile_to_their_slots() {
    let bytes = defs_progs(Definitions::QuakeWorld);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let defs = SystemDefs::QUAKE_WORLD;
    let name = |def: Def| String::from_utf8_lossy(progs.string(def.s_name).unwrap()).into_owned();
    for (table, defs_of_progs) in [
        (
            defs.globals(),
            progs.global_defs().iter().collect::<Vec<_>>(),
        ),
        (defs.fields(), progs.field_defs().iter().collect()),
    ] {
        for var in table {
            let def = defs_of_progs
                .iter()
                .find(|def| name(**def) == var.name)
                .unwrap();
            assert_eq!(usize::try_from(def.ofs).unwrap(), var.slot, "{}", var.name);
        }
    }
    assert_eq!(progs.header().entityfields, 102);
}

/// A machine that has run `run` from `source`, compiled against `game`'s definitions, on a
/// fresh edict as `self` at time 2: the machine, the edict, `run`'s function number, what the
/// run returned and the builtins after it.
struct Ran {
    machine: Machine,
    edict: EdictNumber,
    run: i32,
    result: Result<(), RunError>,
    builtins: MockBuiltins,
}

fn run_in(definitions: Definitions, source: &str) -> Ran {
    let builtins = builtins_of(GameProfile::own(definitions.game()));
    run_with(definitions, source, builtins)
}

/// The mock builtins of `profile`.
fn builtins_of(profile: GameProfile) -> MockBuiltins {
    MockBuiltins::with_engine(EngineState::new(profile, "test", 0, 1))
}

/// The mock builtins of QuakeWorld's own server.
fn quake_worlds() -> MockBuiltins {
    builtins_of(GameProfile::own(Game::QuakeWorld))
}

/// `run` of `source` compiled against `definitions`, called through `builtins`.
fn run_with(definitions: Definitions, source: &str, mut builtins: MockBuiltins) -> Ran {
    let bytes = progs_with(definitions, source);
    let progs = Progs::read_with(&bytes, ReadOptions::of(definitions.game())).unwrap();
    let mut machine = Machine::new(&progs, 0).unwrap();
    let edict = machine.edicts_mut().alloc(1.0).unwrap().number();
    let value = machine
        .edicts()
        .edict_num(i32::try_from(edict.index()).unwrap())
        .unwrap();
    let defs = SystemDefs::of(definitions);
    let global = |name| i32::try_from(defs.global_by_name(name).unwrap().slot).unwrap();
    machine
        .set_global(global("self"), Slot::from_i32(value.bits()))
        .unwrap();
    machine
        .set_global(global("time"), Slot::from_f32(2.0))
        .unwrap();
    let run = progs
        .functions()
        .iter()
        .position(|f| progs.string(f.s_name).unwrap() == b"run")
        .unwrap();
    let run = i32::try_from(run).unwrap();
    let result = machine.execute_program(
        &progs,
        ServerState::Active,
        &mut builtins,
        &mut NoObserver,
        run,
    );
    Ran {
        machine,
        edict,
        run,
        result,
        builtins,
    }
}

impl Ran {
    /// Slot `offset` of QuakeWorld's field `name` on the edict.
    fn field(&self, name: &str, offset: usize) -> Slot {
        let start = SystemDefs::QUAKE_WORLD.field_by_name(name).unwrap().slot;
        let slot = start.checked_add(offset).unwrap();
        self.machine.edicts().field(self.edict, slot).unwrap()
    }

    fn vector(&self, name: &str) -> [f32; 3] {
        [0, 1, 2].map(|i| self.field(name, i).as_f32())
    }
}

// spec QW-1.5: STATE and a builtin write each system field at the slot QuakeWorld's
// definitions give it: frame, think and nextthink from STATE, mins, maxs and size from setsize
#[test]
fn state_and_builtins_write_quake_world_slots() {
    let ran = run_in(
        Definitions::QuakeWorld,
        "void(entity e, vector min, vector max) setsize = #4;\n\
         void() run = [7, run] { setsize(self, '1 2 3', '4 6 8'); };\n",
    );
    ran.result.as_ref().unwrap();
    assert_eq!(ran.field("frame", 0).as_f32(), 7.0);
    assert_eq!(ran.field("think", 0).as_i32(), ran.run);
    assert_eq!(ran.field("nextthink", 0).as_f32(), 2.1);
    assert_eq!(ran.vector("mins"), [1.0, 2.0, 3.0]);
    assert_eq!(ran.vector("maxs"), [4.0, 6.0, 8.0]);
    assert_eq!(ran.vector("size"), [3.0, 4.0, 5.0]);
}

/// The source of `run` calling builtin `number` declared as `void() b`.
fn calling(number: u32) -> String {
    format!("void() b = #{number};\nvoid() run = {{ b(); }};\n")
}

// spec QW-3.1: QuakeWorld's table has 83 builtins, so #82 is there and #83 is past it; Quake's
// ends at 79
#[test]
fn quake_worlds_table_has_83_builtins() {
    let past = |game, number| {
        let ran = run_in(game, &calling(number));
        ran.result.map_err(|e| e.kind)
    };
    assert_eq!(
        past(Definitions::QuakeWorld, 83),
        Err(ErrorKind::BadBuiltin)
    );
    assert_ne!(
        past(Definitions::QuakeWorld, 82),
        Err(ErrorKind::BadBuiltin)
    );
    assert_eq!(past(Definitions::Quake, 79), Err(ErrorKind::BadBuiltin));
}

// spec QW-3.2: #48 is PF_Fixme in QuakeWorld's table, "unimplemented bulitin", where Quake's is
// particle
#[test]
fn quake_worlds_48_is_unimplemented() {
    let source = "void(vector o, vector d, float c, float n) b = #48;\n\
                  void() run = { b('0 0 0', '0 0 0', 0, 0); };\n";
    let qw = run_in(Definitions::QuakeWorld, source).result.unwrap_err();
    assert_eq!(qw.message(), "unimplemented bulitin");
    run_in(Definitions::Quake, source).result.unwrap();
}

// spec QW-3.4: QuakeWorld's #48 is still PF_Fixme and #83 is still past the table on every engine but
// FTEQW; the compiler differential's mode returns 0
// spec FTEBI-1.2: FTEQW gives #48 to `particle`, which asks for it as an extension
#[test]
fn quake_worlds_table_holds_under_every_profile() {
    let source = "void(vector o, vector d, float c, float n) b = #48;\n\
                  void() run = { b('0 0 0', '0 0 0', 0, 0); };\n";
    for profile in GameProfile::of_game(Game::QuakeWorld) {
        let run =
            |source: &str| run_with(Definitions::QuakeWorld, source, builtins_of(profile)).result;
        let failed = run(source).unwrap_err();
        if profile.runs_fte_vm() {
            assert!(failed.message().contains("builtin 48, particle, "));
            continue;
        }
        assert_eq!(failed.message(), "unimplemented bulitin", "{profile:?}");
        let past = run(&calling(83)).map_err(|e| e.kind);
        assert_eq!(past, Err(ErrorKind::BadBuiltin), "{profile:?}");
    }
    let mut zero = quake_worlds();
    zero.engine_mut().unimplemented = Unimplemented::ReturnsZero;
    run_with(Definitions::QuakeWorld, source, zero)
        .result
        .unwrap();
}

// spec QW-3.3: stof is atof of its string, and logfrag of two non-clients returns having
// logged nothing
#[test]
fn stof_and_logfrag_in_quake_world() {
    let ran = run_in(
        Definitions::QuakeWorld,
        "float(string s) stof = #81;\n\
         void(entity a, entity b) logfrag = #79;\n\
         void() run = { self.frags = stof(\"2.5e1x\"); logfrag(world, self); };\n",
    );
    ran.result.as_ref().unwrap();
    assert_eq!(ran.field("frags", 0).as_f32(), 25.0);
}

// spec QW-4.1: an engine string is compared by its text: ftos's result equals the literal of
// the same text
#[test]
fn quake_world_engine_strings_compare_by_text() {
    let ran = run_in(
        Definitions::QuakeWorld,
        "string(float f) ftos = #26;\n\
         void() run = { if (ftos(3) == \"3\") self.frags = 1; };\n",
    );
    ran.result.as_ref().unwrap();
    assert_eq!(ran.field("frags", 0).as_f32(), 1.0);
}

// spec QW-4.2: id's code cannot fill the 1024-entry string table, so none is modelled: 2000
// ftos results in one run are each a string
#[test]
fn quake_world_has_no_string_table_limit() {
    let ran = run_in(
        Definitions::QuakeWorld,
        "string(float f) ftos = #26;\n\
         void() run = { local float i; while (i < 2000) { if (ftos(i) != \"\") i = i + 1; } \
         self.frags = i; };\n",
    );
    ran.result.as_ref().unwrap();
    assert_eq!(ran.field("frags", 0).as_f32(), 2000.0);
}

// spec QW-3.3: logfrag reads both parameters with NUM_FOR_EDICT, so a value that names no edict,
// the float 1 here, fails as invalid entity (BUILTIN-2.9) in either place
#[test]
fn logfrag_checks_its_edicts() {
    let source = |first: &str| {
        format!(
            "void(float a, float b) logfrag = #79;\n\
             void() run = {{ logfrag({first}); }};\n"
        )
    };
    let killer = run_in(Definitions::QuakeWorld, &source("1, 0"))
        .result
        .unwrap_err();
    assert_eq!(killer.message(), "invalid entity");
    let killed = run_in(Definitions::QuakeWorld, &source("0, 1"))
        .result
        .unwrap_err();
    assert_eq!(killed.message(), "invalid entity");
    run_in(Definitions::QuakeWorld, &source("0, 0"))
        .result
        .unwrap();
}

/// `game`'s builtins with `progs/x.mdl` and `misc/x.wav` precached.
fn precached(game: Game) -> MockBuiltins {
    let mut builtins = builtins_of(GameProfile::own(game));
    let engine = builtins.engine_mut();
    engine.precache(Precache::Model, "progs/x.mdl").unwrap();
    engine.precache(Precache::Sound, "misc/x.wav").unwrap();
    builtins
}

// spec QW-3.6: setmodel of a model that is not inline sets model and modelindex but neither sizes
// nor links the edict, where Quake's sizes it from the model
#[test]
fn quake_worlds_setmodel_sizes_only_inline_models() {
    let source = "void(entity e, string m) setmodel = #3;\n\
                  void(entity e, vector min, vector max) setsize = #4;\n\
                  void() run = { setsize(self, '1 1 1', '2 2 2'); self.origin = '100 0 0';\n\
                  setmodel(self, \"progs/x.mdl\"); };\n";
    let qw = run_with(Definitions::QuakeWorld, source, precached(Game::QuakeWorld));
    qw.result.as_ref().unwrap();
    assert_eq!(qw.field("modelindex", 0).as_f32(), 2.0);
    assert_eq!(qw.vector("mins"), [1.0; 3]);
    assert_eq!(qw.vector("size"), [1.0; 3]);
    assert_eq!(qw.vector("absmin"), [0.0; 3], "not linked again");
    let quake = run_with(Definitions::Quake, source, precached(Game::Quake));
    quake.result.as_ref().unwrap();
    let mins = SystemDefs::QUAKE.field_by_name("mins").unwrap().slot;
    let quake_mins = quake.machine.edicts().field(quake.edict, mins).unwrap();
    assert_eq!(quake_mins.as_f32(), -16.0);
}

// spec QW-3.7: setsize takes backwards bounds, keeping a negative size, where Quake's fails
#[test]
fn quake_worlds_setsize_takes_backwards_bounds() {
    let source = "void(entity e, vector min, vector max) setsize = #4;\n\
                  void() run = { setsize(self, '4 0 0', '1 0 0'); };\n";
    let qw = run_in(Definitions::QuakeWorld, source);
    qw.result.as_ref().unwrap();
    assert_eq!(qw.vector("size"), [-3.0, 0.0, 0.0]);
    let quake = run_in(Definitions::Quake, source).result.unwrap_err();
    assert_eq!(quake.message(), "backwards mins/maxs");
}

// spec QW-3.8: sound takes a volume of 0 to 255 and an attenuation of 0 to 4, failing outside
// them in that order
#[test]
fn quake_worlds_sound_checks_volume_then_attenuation() {
    let source = |volume: &str, atten: &str| {
        format!(
            "void(entity e, float c, string s, float v, float a) sound = #8;\n\
             void() run = {{ sound(self, 0, \"misc/x.wav\", {volume}, {atten}); }};\n"
        )
    };
    let qw = |volume: &str, atten: &str| {
        run_with(
            Definitions::QuakeWorld,
            &source(volume, atten),
            precached(Game::QuakeWorld),
        )
        .result
    };
    qw("0", "0").unwrap();
    qw("1", "4").unwrap();
    assert_eq!(
        qw("2", "5").unwrap_err().message(),
        "SV_StartSound: volume = 510"
    );
    assert_eq!(
        qw("-0.01", "1").unwrap_err().message(),
        "SV_StartSound: volume = -2"
    );
    assert_eq!(
        qw("1", "4.5").unwrap_err().message(),
        "SV_StartSound: attenuation = 4.500000"
    );
    assert_eq!(
        qw("1", "-1").unwrap_err().message(),
        "SV_StartSound: attenuation = -1.000000"
    );
}

// spec QW-3.8: sound takes channels to 15 and fails at 16, where Quake's fails at 8; a sample not
// precached, the empty one among them, does nothing before the edict is read; a full datagram
// does not drop the sound
#[test]
fn quake_worlds_sound() {
    let source = |entity: &str, channel: u32, sample: &str| {
        format!(
            "void(entity e, float c, string s, float v, float a) sound = #8;\n\
             void() run = {{ sound({entity}, {channel}, \"{sample}\", 1, 1); }};\n"
        )
    };
    let qw =
        |text: &str| run_with(Definitions::QuakeWorld, text, precached(Game::QuakeWorld)).result;
    qw(&source("self", 15, "misc/x.wav")).unwrap();
    let past = qw(&source("self", 16, "misc/x.wav")).unwrap_err();
    assert_eq!(past.message(), "SV_StartSound: channel = 16");
    let quake = run_with(
        Definitions::Quake,
        &source("self", 8, "misc/x.wav"),
        precached(Game::Quake),
    );
    assert_eq!(
        quake.result.unwrap_err().message(),
        "SV_StartSound: channel = 8"
    );
    // A float of 1 names no edict.
    let bad = "void(float e, float c, string s, float v, float a) sound = #8;\n\
               void() run = { sound(1, 0, \"misc/y.wav\", 1, 1); };\n";
    qw(bad).unwrap();
    qw(&bad.replace("misc/y.wav", "")).unwrap();
    let mut full = precached(Game::QuakeWorld);
    full.engine_mut().buffers.unreliable = usize::MAX;
    let read = run_with(
        Definitions::QuakeWorld,
        &bad.replace("misc/y.wav", "misc/x.wav"),
        full,
    );
    assert_eq!(read.result.unwrap_err().message(), "invalid entity");
}

// spec QW-3.9: stuffcmd fails for an edict that is not a client, and its text "disconnect"
// marks the client to be dropped instead of sending it
#[test]
fn quake_worlds_stuffcmd_drops_on_disconnect() {
    let source = |entity: &str, text: &str| {
        format!(
            "void(entity e, string s) stuffcmd = #21;\n\
             entity(entity e) nextent = #47;\n\
             void() run = {{ stuffcmd({entity}, \"{text}\"); }};\n"
        )
    };
    let qw = |entity: &str, text: &str| run_in(Definitions::QuakeWorld, &source(entity, text));
    let world = qw("world", "echo\\n").result.unwrap_err();
    assert_eq!(world.message(), "Parm 0 not a client");
    let echo = qw("nextent(world)", "echo\\n");
    echo.result.unwrap();
    assert!(echo.builtins.engine().drops.is_empty());
    let gone = qw("nextent(world)", "disconnect\\n");
    gone.result.unwrap();
    assert_eq!(
        gone.builtins
            .engine()
            .drops
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        [0]
    );
    // Without its newline the text is sent like any other.
    let plain = qw("nextent(world)", "disconnect");
    assert!(plain.builtins.engine().drops.is_empty());
}

// spec QW-3.9: bprint, sprint and centerprint read their text, and the two to a client return
// for an edict that is not one; changelevel adds "map <s>" once a level
#[test]
fn quake_worlds_prints_and_changelevel() {
    let source = "void(float l, string s) bprint = #23;\n\
                  void(entity e, float l, string s) sprint = #24;\n\
                  void(entity e, string s) centerprint = #73;\n\
                  void(string s) changelevel = #70;\n\
                  void() run = { bprint(2, \"a\"); sprint(world, 2, \"b\"); sprint(self, 2, \"c\");\n\
                  centerprint(world, \"d\"); centerprint(self, \"e\");\n\
                  changelevel(\"e1m2\"); changelevel(\"e1m3\"); };\n";
    let ran = run_in(Definitions::QuakeWorld, source);
    ran.result.unwrap();
    assert_eq!(ran.builtins.engine().command_buffer, b"map e1m2\n");
    // Each reads its text whatever the edict, so a bad string fails even for the world, where
    // Quake's sprint and centerprint return first. 1000000000's bits are no string offset.
    for call in [
        "bprint(2, 1000000000)",
        "sprint(world, 2, 1000000000)",
        "centerprint(world, 1000000000)",
    ] {
        let source = format!(
            "void(float l, float s) bprint = #23;\n\
             void(entity e, float l, float s) sprint = #24;\n\
             void(entity e, float s) centerprint = #73;\n\
             void() run = {{ {call}; }};\n"
        );
        assert!(
            run_in(Definitions::QuakeWorld, &source).result.is_err(),
            "{call}"
        );
    }
}

// spec QW-3.10: a destination of exactly 1.0 is msg_entity's client, which must be one; a
// destination that only truncates to 1 is "Shouldn't be at MSG_ONE"
#[test]
fn quake_worlds_msg_one_is_a_float_test() {
    let source = |entity: &str, dest: &str| {
        format!(
            "void(float to, float b) WriteByte = #52;\n\
             entity(entity e) nextent = #47;\n\
             void() run = {{ msg_entity = {entity}; WriteByte({dest}, 1); }};\n"
        )
    };
    let qw =
        |entity: &str, dest: &str| run_in(Definitions::QuakeWorld, &source(entity, dest)).result;
    qw("nextent(world)", "1").unwrap();
    // world, and the test's edict past the 32 client slots
    for entity in ["world", "self"] {
        assert_eq!(
            qw(entity, "1").unwrap_err().message(),
            "WriteDest: not a client"
        );
    }
    assert_eq!(
        qw("nextent(world)", "1.5").unwrap_err().message(),
        "Shouldn't be at MSG_ONE"
    );
    assert_eq!(
        qw("nextent(world)", "5").unwrap_err().message(),
        "WriteDest: bad destination"
    );
}

// spec QW-3.10: MSG_INIT is written only while the map loads, and each destination counts into
// its own buffer: a write's bytes, a string's with its NUL
#[test]
fn quake_worlds_write_destinations() {
    let source = "void(float to, float b) WriteByte = #52;\n\
                  void(float to, float b) WriteShort = #54;\n\
                  void(float to, float b) WriteLong = #55;\n\
                  void(float to, string s) WriteString = #58;\n\
                  void(float to, entity e) WriteEntity = #59;\n\
                  void(float to, float f) WriteCoord = #56;\n\
                  void() run = { WriteByte(0, 1); WriteShort(2, 1); WriteLong(4, 1);\n\
                  WriteCoord(4, 1); WriteEntity(4, self);\n\
                  WriteString(3, \"abc\"); WriteEntity(3, self); };\n";
    let ran = run_in(Definitions::QuakeWorld, source);
    ran.result.unwrap();
    let buffers = ran.builtins.engine().buffers;
    assert_eq!(
        (
            buffers.unreliable,
            buffers.reliable,
            buffers.multicast,
            buffers.signon
        ),
        (1, 2, 8, 6)
    );
    let mut loaded = quake_worlds();
    loaded.engine_mut().server_active = true;
    let late = run_with(Definitions::QuakeWorld, source, loaded)
        .result
        .unwrap_err();
    assert_eq!(
        late.message(),
        "PF_Write_*: MSG_INIT can only be written in spawn functions"
    );
}

// spec QW-3.10: a buffer holds 1450 bytes; the datagram empties to take a write that does not
// fit and fails only for one longer than itself, and the others fail
#[test]
fn quake_worlds_buffers_overflow() {
    let source = |dest: u32| {
        format!(
            "void(float to, string s) WriteString = #58;\n\
             void() run = {{ WriteString({dest}, \"0123456789\"); }};\n"
        )
    };
    let full = |dest: u32, used: usize| {
        let mut builtins = quake_worlds();
        let buffers = &mut builtins.engine_mut().buffers;
        match dest {
            0 => buffers.unreliable = used,
            2 => buffers.reliable = used,
            _ => buffers.multicast = used,
        }
        let ran = run_with(Definitions::QuakeWorld, &source(dest), builtins);
        (ran.result, ran.builtins.engine().buffers)
    };
    let (fits, buffers) = full(2, 1450 - 11);
    fits.unwrap();
    assert_eq!(buffers.reliable, 1450);
    for dest in [2, 4] {
        let (over, _) = full(dest, 1450 - 10);
        assert_eq!(
            over.unwrap_err().message(),
            "SZ_GetSpace: overflow without allowoverflow set (1450)"
        );
    }
    let (cleared, buffers) = full(0, 1450 - 10);
    cleared.unwrap();
    assert_eq!(buffers.unreliable, 11);
    let long = format!(
        "void(float to, string s) WriteString = #58;\n\
         void() run = {{ WriteString(0, \"{}\"); }};\n",
        "x".repeat(1450)
    );
    let larger = run_in(Definitions::QuakeWorld, &long).result.unwrap_err();
    assert_eq!(larger.message(), "SZ_GetSpace: 1451 is > full buffer size");
}

// spec QW-3.10: multicast fails for a kind past 0 to 5 and otherwise empties the multicast
// buffer
#[test]
fn quake_worlds_multicast() {
    let source = |to: &str| {
        format!(
            "void(float to, float b) WriteByte = #52;\n\
             void(vector o, float to) multicast = #82;\n\
             void() run = {{ WriteByte(4, 1); WriteByte(4, 1); multicast('0 0 0', {to}); }};\n"
        )
    };
    for to in ["0", "5", "5.9"] {
        let ran = run_in(Definitions::QuakeWorld, &source(to));
        ran.result.unwrap();
        assert_eq!(ran.builtins.engine().buffers.multicast, 0, "{to}");
    }
    for (to, shown) in [("6", 6), ("-1", -1)] {
        let error = run_in(Definitions::QuakeWorld, &source(to))
            .result
            .unwrap_err();
        assert_eq!(error.message(), format!("SV_Multicast: bad to:{shown}"));
    }
}

// spec QW-9.6: infokey of an edict past the 32 client slots is "", not a client's address
#[test]
fn quake_worlds_infokey_past_the_clients_is_empty() {
    // The test's edict, `self`, is the first after the client slots, 33.
    let source = "string(entity e, string k) infokey = #80;\n\
                  void(string s) error = #10;\n\
                  void() run = { if (infokey(self, \"ip\") != \"\") error(\"an address\"); };\n";
    run_in(Definitions::QuakeWorld, source).result.unwrap();
}

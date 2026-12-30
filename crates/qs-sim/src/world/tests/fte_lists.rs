// SPDX-License-Identifier: GPL-3.0-or-later

//! What the clients of a program under FTEQW learn of its lists, its lights and its info strings
//! (FTEBI-30 to FTEBI-35), and what its models are.

use qc_progs::{OpcodeSet, Progs, ReadOptions};

use super::super::HostCommand;
use super::fte_messages::{ALL, NONE, Told, who};
use super::{Running, compile_for_fteqw, ledge, running_from, sprite_file};
use crate::fixtures::MapSpec;
use crate::{EngineProfile, LoadOptions, MaxPlayers};

const TIC: f64 = 0.05;

const BUILTINS: &str = "void(float style, string text, ...) lightstyle = #35;\n\
    void(entity e, string key, string value) forceinfokey = #0;\n\
    void(entity e, float colors) setcolor = #401;\n\
    void(string key, string value) setserverkey = #0;\n\
    void(float pause) setpause = #531;\n\
    void(string to, string text) SendPacket = #242;\n\
    void(string map, string spot) changelevel = #70;\n\
    float(string name, ...) checkextension = #99;\n\
    entity() spawnclient = #454;\n\
    float(string name) particleeffectnum = #0;\n\
    string(string name) precache_sound = #19;\n";

/// What two players are sent for `calls`.
fn sent(calls: &str) -> [Vec<u8>; 2] {
    Told::on(&ledge(), calls, BUILTINS, &[]).go()
}

// spec FTEBI-32.2: a style in id's message, and in FTE's when it has a colour or a high number
#[test]
fn a_light_style_is_told_with_its_color() {
    for (call, message) in [
        ("lightstyle(3, \"abc\");", b"\x0c\x03abc\0".as_slice()),
        ("lightstyle(3, \"abc\", '1 0 1');", b"\x39\x03\x05abc\0"),
        (
            "lightstyle(3, \"abc\", '1 0.5 0');",
            b"\x39\x03\x87\0\x04\0\x02\0\0abc\0",
        ),
        ("lightstyle(300, \"abc\");", b"\x39\x2c\x47\x01abc\0"),
    ] {
        assert_eq!(who(&sent(call), message), ALL, "{call}");
    }
}

// spec FTEBI-30.3, FTEBI-30.7: the clients are told of a name that is added late
#[test]
fn a_late_name_is_told() {
    let sound = sent("precache_sound(\"misc/late.wav\");");
    assert_eq!(who(&sound, b"misc/late.wav\0"), ALL);
    let effect = sent("particleeffectnum(\"late.smoke\");");
    assert_eq!(who(&effect, b"\x4d\x01\x40late.smoke\0"), ALL);
}

// spec FTEBI-34.10: every client is told of a key, by id's message when there is one
#[test]
fn a_changed_key_is_told() {
    let hat = sent("forceinfokey(second, \"hat\", \"red\");");
    assert_eq!(who(&hat, b"\x09//ui 1 \"hat\" \"red\"\n\0"), ALL);
    let name = sent("forceinfokey(second, \"name\", \"Grunt\");");
    assert_eq!(who(&name, b"\x0d\x01Grunt\0"), ALL);
    let colors = sent("setcolor(second, 0x4d);");
    assert_eq!(who(&colors, b"\x11\x01\x4d"), ALL);
    let private = sent("forceinfokey(second, \"_hat\", \"red\");");
    assert_eq!(who(&private, b"_hat"), NONE);
    let server = sent("setserverkey(\"rule\", \"none\");");
    assert_eq!(who(&server, b"\x09//svi \"rule\" \"none\"\n\0"), ALL);
    let long = format!("setserverkey(\"rule\", \"{}\");", "x".repeat(64));
    assert_eq!(who(&sent(&long), b"rule"), NONE);
}

// spec FTEBI-35.2: the clients are told once that the game stops
// spec FTEBI-35.6: the program counts the time that the game has stopped, and says who may stop it
#[test]
fn a_program_stops_the_game() {
    let more = format!(
        "{BUILTINS}void(float time) SV_PausedTic = {{ print(\"<\", ftos(time), \">\"); }};\n\
         float(float stops) SV_ShouldPause = {{ print(\"?\", ftos(stops)); \
         return self == first; }};"
    );
    let mut told = Told::on(&ledge(), "setpause(1); setpause(1);", &more, &[]);
    let pauses = told.go();
    assert_eq!(who(&pauses, b"\x18\x01"), ALL);
    let twice = pauses[0].windows(2).filter(|part| *part == b"\x18\x01");
    assert_eq!(twice.count(), 1);
    told.printed();
    told.run.frames(1, 0.5).unwrap();
    let said = told.printed();
    let time: f32 = said
        .trim_matches(['<', '>'])
        .parse()
        .unwrap_or_else(|_| panic!("{said}"));
    assert!((0.5..0.7).contains(&time), "{said}");

    // The second player may not let it go on, and the first may.
    let first = crate::ClientId::FIRST;
    let second = crate::ClientId::new(1).unwrap();
    told.run.world.client_command(second, "pause");
    told.run.frames(1, TIC).unwrap();
    assert!(told.printed().contains("?0"));
    assert!(told.run.world.server.paused);
    told.run.world.client_command(first, "pause");
    told.run.frames(1, TIC).unwrap();
    assert!(!told.run.world.server.paused);
}

// spec FTEBI-35.4: no packet is sent
#[test]
fn a_packet_goes_nowhere() {
    let sent = sent("SendPacket(\"127.0.0.1:1\", \"a mark\");");
    assert_eq!(who(&sent, b"a mark"), NONE);
}

// spec FTEBI-33.8: the first of two asked for, with its start spot
#[test]
fn a_level_changes_once() {
    let calls = "changelevel(\"e1m2\", \"north\"); changelevel(\"e1m3\", \"\");";
    let mut told = Told::on(&ledge(), calls, BUILTINS, &[]);
    told.go();
    let progs = Progs::read_with(&told.run.progs, ReadOptions::UNCHECKED).unwrap();
    told.run.world.execute_console(&progs);
    let changelevel = HostCommand::Changelevel {
        map: "e1m2".to_owned(),
        spot: Some("north".to_owned()),
    };
    assert_eq!(told.run.world.take_host_command(), Some(changelevel));
}

// spec FTEBI-36.2: an extension that a client must know is not there for a bot
#[test]
fn a_bot_knows_no_extension() {
    let calls = "if (first.frags) return 1; first.frags = 1; entity bot = spawnclient(); \
        print(ftos(checkextension(\"DP_ENT_ALPHA\")), \
        ftos(checkextension(\"DP_ENT_ALPHA\", first)), \
        ftos(checkextension(\"DP_ENT_ALPHA\", bot)));";
    let options = LoadOptions::default();
    let mut told = Told::with_slots(&ledge(), calls, BUILTINS, &[], options, 3);
    told.go();
    assert!(told.printed().contains("110"));
}

/// The box that `setmodel` gives an entity, in a level with a sprite of 32 by 64 and a brush model
/// `*1`.
fn box_of(model: &str, settings: &[(&str, &str)]) -> String {
    let map = MapSpec {
        submodels: vec![([-1.0, -2.0, -3.0], [4.0, 5.0, 6.0])],
        ..ledge()
    };
    let source = format!(
        "void(string s, ...) print = #339;\nstring(vector v) vtos = #27;\n\
         entity() spawn = #14;\nvoid(entity e, string m) setmodel = #3;\n\
         void(entity e, vector min, vector max) setsize = #4;\n\
         string(string name) precache_model = #20;\n\
         void() worldspawn = {{ precache_model(\"progs/a.spr\"); entity e = spawn(); \
         setsize(e, '1 1 1', '2 2 2'); setmodel(e, \"{model}\"); \
         print(vtos(e.mins), vtos(e.maxs), vtos(e.size)); }};\n"
    );
    let options = LoadOptions {
        profile: EngineProfile::Fteqw,
        opcodes: OpcodeSet::Fteqw,
        maxplayers: MaxPlayers::new(1),
        settings: settings
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect(),
        ..LoadOptions::default()
    };
    let files = vec![("progs/a.spr".to_owned(), sprite_file(32, 64))];
    let run: Running = running_from(&map, compile_for_fteqw(&source), "", files, options);
    let mut told = Told { run };
    told.printed()
}

// spec FTEBI-31.5: the box of each kind of model
#[test]
fn a_model_has_a_box() {
    let plain = "'-16.0 -16.0 -16.0''16.0 16.0 16.0''32.0 32.0 32.0'";
    let own = "'-1.0 -2.0 -3.0''4.0 5.0 6.0''5.0 7.0 9.0'";
    let kept = "'1.0 1.0 1.0''2.0 2.0 2.0''1.0 1.0 1.0'";
    let is = |settings: &[(&str, &str)], model: &str, wanted: &str| {
        let shown = box_of(model, settings);
        let numbers = |text: &str| -> Vec<f32> {
            text.replace('\'', " ")
                .split_whitespace()
                .filter_map(|number| number.parse().ok())
                .collect()
        };
        assert_eq!(numbers(&shown), numbers(wanted), "{model}: {shown}");
    };
    is(&[], "progs/a.spr", plain);
    is(&[], "*1", own);
    is(&[], "*9", kept);
    let real = [("sv_gameplayfix_setmodelrealbox", "1")];
    is(&real, "progs/a.spr", "'-16 -16 -32' '16 16 32' '32 32 64'");
}

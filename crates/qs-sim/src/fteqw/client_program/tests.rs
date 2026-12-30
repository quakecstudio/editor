// SPDX-License-Identifier: GPL-3.0-or-later

//! Programs of a client's, run on a small map: what each is told, and what it may ask.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::rc::Rc;

use qc_builtins::engine_state::Cvars;
use qc_builtins::fte::ProgramKind;
use qc_builtins::fte::system::{Host, MemorySystem};
use qc_edict::{EdictNumber, FittedProgram};
use qc_progs::{Progs, ReadOptions};
use qs_bsp::Bsp;
use qs_units::Vec3;

use super::{
    Access, Beside, ClientDevices, ClientFrame, ClientProgram, ClientStart, ClothesColor,
    Connection, Event, Footing, Going, Hosting, HudFunction, Input, Length, Lent, Move, Pace,
    Packet, Pause, Player, ProgramError, Scores, Screen, Seat, SentMoves, SentShape, SentSolid,
    ServerSound, StartError, Turn,
};
use crate::fixtures::{MapSpec, bsp, plane};
use crate::fteqw::keys::KeyNumber;
use crate::reading::Reader;
use crate::world::tests::{bsp_file, compile_texts, ledge, sprite_file};

mod consoles;
mod effects;
mod entities;
mod input;
mod menu;
mod pictures;
mod programs;
mod scene;
mod screen;

/// What every program of these tests starts with. A client's program may have its globals and
/// fields in any order.
const DEFS: &str = "#pragma target fte
float time, frametime;
entity self, other, world;
vector v_forward, v_up, v_right;
void end_sys_globals;
.float modelindex, entnum, solid;
.string classname, model, message;
.vector origin, angles, mins, maxs, size;
.float nextthink;
.void() think;
void end_sys_fields;
void(vector ang) makevectors = #1;
entity() spawn = #14;
void(entity e) remove = #15;
string(float f) ftos = #26;
string(vector v) vtos = #27;
float(string name) cvar = #45;
float(string name) checkextension = #99;
void(string s, ...) print = #339;
string(string s, ...) sprintf = #627;
";

/// The header's checksum of a program for DarkPlaces, and where the header has it.
const DARKPLACES: i32 = 52195;
const CRC_AT: core::ops::Range<usize> = 4..8;

/// How a test's program is started.
struct Spec<'a> {
    source: &'a str,
    access: Access,
    frame: ClientFrame,
    /// The checksum of the header, when it is not the compiler's.
    crc: Option<i32>,
    entities: &'a str,
    settings: &'a [(&'a str, &'a str)],
    /// The server's models and sounds, when it has more than the map.
    models: &'a [&'a str],
    sounds: &'a [&'a str],
    effects: &'a [&'a str],
    devices: ClientDevices,
    files: Vec<(&'static str, Vec<u8>)>,
    beside: Beside,
}

fn named(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

impl Default for Spec<'_> {
    fn default() -> Self {
        let seat = Seat::default();
        Self {
            source: "",
            access: Access::Game,
            frame: ClientFrame {
                now: 10.0,
                time: 3.0,
                last_time: 2.95,
                server_time: 3.0,
                frame_time: 0.05,
                game_speed: 1.0,
                connection: Connection::Active,
                screen: Screen {
                    size: [320.0, 240.0],
                    pixels: [640.0, 480.0],
                    ..Screen::default()
                },
                seats: vec![seat],
                players: vec![Player::default(); 4],
                pending: vec![Move::default()],
                ..ClientFrame::default()
            },
            crc: None,
            entities: "",
            settings: &[],
            models: &[],
            sounds: &[],
            effects: &[],
            devices: ClientDevices::default(),
            files: Vec::new(),
            beside: Beside::Nothing,
        }
    }
}

/// A program that runs, and what its client has.
struct Client {
    bytes: Vec<u8>,
    program: ClientProgram,
    frame: ClientFrame,
    settings: Cvars,
}

fn read(bytes: &[u8]) -> Progs<'_> {
    Progs::read_with(bytes, ReadOptions::UNCHECKED).unwrap()
}

/// Programs after `defs` with the function `t_<name>` for each builtin of a `kind` of program, which
/// calls it without parameters, and the names. `GameCommand` runs the function that it is given.
/// Each program has some of the builtins, since there are not enough free numbers for all.
fn calls_of_all(kind: ProgramKind, defs: &str) -> Vec<(String, Vec<&'static str>)> {
    const AT_ONCE: usize = 100;
    let names: BTreeSet<_> = kind.builtins().collect();
    let names: Vec<_> = names.into_iter().collect();
    let some = names.chunks(AT_ONCE);
    some.map(|names| (calls_of(names, defs), names.to_vec()))
        .collect()
}

/// Each builtin with the program that calls it.
fn each<'a>(
    programs: &'a [(String, Vec<&'static str>)],
) -> impl Iterator<Item = (&'a str, &'static str)> {
    let programs = programs.iter();
    programs.flat_map(|(source, names)| names.iter().map(|name| (source.as_str(), *name)))
}

fn calls_of(names: &[&str], defs: &str) -> String {
    let mut source = "void(string name) callfunction = #605;\n".to_owned();
    for name in names {
        if !defs.contains(&format!(" {name} = ")) && *name != "callfunction" {
            writeln!(source, "void(...) {name} = #0;").unwrap();
        }
        writeln!(source, "void() t_{name} = {{ {name}(); }};").unwrap();
    }
    source.push_str("void(string name) GameCommand = { callfunction(name); };");
    source
}

fn fitted(compiled: &[u8]) -> Vec<u8> {
    let program = FittedProgram::new(&read(compiled)).unwrap();
    program.bytes().to_vec()
}

impl Spec<'_> {
    fn try_start(self) -> Result<Client, StartError> {
        let files = [("t.qc", format!("{DEFS}{}", self.source))];
        let (mut compiled, _) = compile_texts(&files, qc_sema::Dialect::Fteqcc);
        if let Some(crc) = self.crc {
            compiled[CRC_AT].copy_from_slice(&crc.to_le_bytes());
        }
        let bytes = fitted(&compiled);
        let progs = read(&bytes);
        let bsp = Bsp {
            entity_lump: self.entities.as_bytes(),
            ..bsp(&ledge())
        };
        let mut frame = self.frame;
        let written = self.files.iter();
        let written: Vec<_> = written.map(|(name, bytes)| (*name, &**bytes)).collect();
        let system = MemorySystem::new(b"id1", &written);
        let files = self.files;
        let mut settings = Cvars::default();
        for (name, value) in self.settings {
            // One that still has its first value would get FTEQW's own.
            settings.create(name, "");
            settings.set(name, value);
        }
        let start = ClientStart {
            map: "test",
            level_name: b"The Ledge",
            bsp: &bsp,
            model_names: &named(self.models),
            sound_names: &named(self.sounds),
            effect_names: &named(self.effects),
            devices: self.devices,
            models: Rc::new(move |name| {
                let file = files.iter().find(|(known, _)| *known == name);
                file.map(|(_, bytes)| bytes.clone())
            }),
            system: Host::new(Rc::new(system)),
            access: self.access,
            beside: self.beside,
            renderer: b"a test",
        };
        let mut lent = Lent {
            frame: &mut frame,
            settings: &mut settings,
        };
        let program = ClientProgram::start(&progs, start, &mut lent)?;
        Ok(Client {
            program,
            frame,
            settings,
            bytes,
        })
    }

    fn start(self) -> Client {
        self.try_start().unwrap()
    }
}

impl Client {
    fn with<T>(
        &mut self,
        act: impl FnOnce(&mut ClientProgram, &Progs<'_>, &mut Lent<'_>) -> T,
    ) -> T {
        let progs = read(&self.bytes);
        let mut lent = Lent {
            frame: &mut self.frame,
            settings: &mut self.settings,
        };
        act(&mut self.program, &progs, &mut lent)
    }

    fn tell(&mut self, event: Event<'_>) -> bool {
        self.with(|program, progs, lent| program.tell(progs, lent, event))
            .unwrap()
    }

    /// Runs `body` of the program's `GameCommand`, and what it prints.
    fn command(&mut self) -> String {
        self.printed();
        self.tell(Event::GameCommand(b""));
        self.printed()
    }

    fn printed(&mut self) -> String {
        String::from_utf8(self.program.take_console()).unwrap()
    }

    fn read(&mut self, bytes: &[u8], packet: Packet) -> (Result<bool, ProgramError>, usize) {
        let mut reader = Reader::new(bytes);
        let done = self.with(|program, progs, lent| program.read(progs, lent, &mut reader, packet));
        (done, reader.at())
    }
}

/// What a program prints that does `body` as the console's `cl_cmd` runs it.
fn said(body: &str) -> String {
    Spec {
        source: &format!("void(string s) GameCommand = {{ {body} }};"),
        ..Spec::default()
    }
    .start()
    .command()
}

// spec CSM-6.1: `init` and `initents` run first, then `CSQC_Init` with the engine's name, then the
// renderer's and the map's functions
// spec CSM-6.2: the world has the level's name before `CSQC_Init`, and its model after it
#[test]
fn a_program_starts_in_ftes_order() {
    let mut client = Spec {
        source: "
void(float before) init = { print(sprintf(\"init %g\\n\", before)); };
void(float before) initents = { print(sprintf(\"initents %g\\n\", before)); };
void(float api, string engine, float version) CSQC_Init = {
    print(sprintf(\"CSQC_Init %g '%s' %g '%s' '%s'\\n\", api, engine, version, world.message, world.model));
};
void(string renderer) CSQC_RendererRestarted = { print(\"renderer \", renderer, \"\\n\"); };
void() CSQC_WorldLoaded = {
    print(sprintf(\"loaded %s %g %g\\n\", world.model, world.modelindex, world.solid));
};
void() CSQC_Shutdown = { print(\"over\\n\"); };",
        ..Spec::default()
    }
    .start();
    assert_eq!(
        client.printed(),
        "init -1\ninitents -1\nCSQC_Init 1 'FTE QW' 10700 'The Ledge' ''\nrenderer a test\n\
         loaded maps/test.bsp 1 4\n"
    );
    client
        .with(|program, progs, lent| program.shut_down(progs, lent))
        .unwrap();
    assert_eq!(client.printed(), "over\n");
}

// spec CSM-6.2: a program for DarkPlaces has `CSQC_Init` called again once the map is there
#[test]
fn a_program_for_darkplaces_starts_on_the_map() {
    let source = "void() CSQC_Init = { print(\"<\", world.model, \">\"); };";
    let of = |crc| {
        let spec = Spec {
            source,
            crc,
            ..Spec::default()
        };
        spec.start().printed()
    };
    assert_eq!(of(None), "<>");
    assert_eq!(of(Some(DARKPLACES)), "<><maps/test.bsp>");
}

// spec CSM-6.4: a program that is not a client's draws only the status bar, and must have a
// function for that
// spec CSM-6.5: it sees no place of the player, and does not have the view's functions called
#[test]
fn a_program_for_the_status_bar_sees_no_more() {
    let source = "vector pmove_org;
vector view_angles;
float() CSQC_Parse_StuffCmd = { print(\"no\\n\"); return 1; };
void(float w, float h) CSQC_UpdateView = { print(\"no\\n\"); };";
    let spec = |source, access| {
        let mut spec = Spec {
            source,
            access,
            ..Spec::default()
        };
        spec.frame.seats[0].origin = Vec3::new(1.0, 2.0, 3.0);
        spec.frame.seats[0].view_angles = [10.0, 20.0, 0.0];
        spec
    };
    let refused = spec(source, Access::HudOnly)
        .try_start()
        .err()
        .map(|error| error.error);
    assert!(matches!(refused, Some(ProgramError::NoHud)));

    let hud = "void(vector size, float scores) CSQC_DrawHud = {
    print(sprintf(\"%v %g %v %v\\n\", size, scores, pmove_org, view_angles)); };";
    let both = format!("{source}{hud}");
    let draw = |client: &mut Client| {
        client
            .with(|program, progs, lent| {
                program.draw_hud(progs, lent, (HudFunction::Bar, Scores::Both))
            })
            .unwrap()
    };
    let mut client = spec(&both, Access::HudOnly).start();
    assert!(draw(&mut client));
    assert_eq!(client.printed(), "320 240 0 3 0 0 0 0 0 0\n");
    assert!(!client.tell(Event::Stuffed {
        seat: 0,
        line: b"echo",
    }));
    // A program that draws the view draws its own status bar.
    let mut client = spec(&both, Access::Game).start();
    assert!(!draw(&mut client));
    let mut client = spec(
        &format!("vector pmove_org, view_angles;{hud}"),
        Access::Game,
    )
    .start();
    assert!(draw(&mut client));
    assert_eq!(client.printed(), "320 240 0 3 1 2 3 10 20 0\n");
}

// spec CSM-6.6: the program's own frames run up to the server's time, then the view is drawn with
// the clocks of the client
#[test]
fn the_view_is_drawn_after_the_programs_own_frames() {
    let mut spec = Spec {
        source: "
float physics_mode = 1;
float clframetime, intermission, servertime, serverprevtime, serverdeltatime, cltime;
void() ticks = { print(sprintf(\"think %.2f\\n\", time)); };
void() CSQC_Init = { entity e = spawn(); e.think = ticks; e.nextthink = 0.25; };
void() StartFrame = { print(sprintf(\"frame %.2f\\n\", time)); };
void(float w, float h, float open) CSQC_UpdateView = {
    print(sprintf(\"view %g %g %g %.2f %.2f\", w, h, open, time, frametime));
    print(sprintf(\" %.2f %g %g %g %g\\n\", clframetime, intermission, serverprevtime, servertime, serverdeltatime));
};",
        ..Spec::default()
    };
    spec.frame.server_time = 0.35;
    spec.frame.intermission = 2;
    spec.frame.message_times = Some([0.25, 0.5]);
    let mut client = spec.start();
    let drawn = client.with(|program, progs, lent| program.draw_view(progs, lent));
    assert!(drawn.unwrap());
    let printed = client.printed();
    assert_eq!(printed.matches("think").count(), 1);
    // From 0.1, which the program's time starts at, by no more than 0.1 at a time.
    assert!(printed.matches("frame ").count() > 2, "{printed}");
    assert!(
        printed.ends_with("view 320 240 1 0.35 0.05 0.05 2 0.25 0.5 0.25\n"),
        "{printed}"
    );
}

// spec CSM-6.7: each of the client's players has a view of its own, and the program is at the view
// of the one that an event is for
#[test]
fn an_event_is_for_one_of_the_clients_players() {
    let mut spec = Spec {
        source: "
float player_localnum, player_localentnum, pmove_onground;
vector pmove_org, view_angles;
float(string line) CSQC_ConsoleCommand = {
    print(sprintf(\"%s: %g %g %v %v %g\\n\", line, player_localnum, player_localentnum, pmove_org,
        view_angles, pmove_onground));
    return line == \"mine\";
};",
        ..Spec::default()
    };
    spec.frame.seats = vec![
        Seat {
            player: 2,
            view_entity: 7,
            ..Seat::default()
        },
        Seat {
            player: 1,
            origin: Vec3::new(1.0, 2.0, 3.0),
            view_angles: [5.0, 6.0, 0.0],
            footing: Footing::OnGround,
            ..Seat::default()
        },
    ];
    let mut client = spec.start();
    let mut ask = |seat, line| client.tell(Event::Command { seat, line });
    assert!(ask(0, b"mine"));
    assert!(!ask(1, b"other"));
    assert_eq!(
        client.printed(),
        "mine: 2 7 0 0 0 0 0 0 0\nother: 1 2 1 2 3 5 6 0 1\n"
    );
}

fn with_players(source: &str) -> Spec<'_> {
    let mut spec = Spec {
        source,
        ..Spec::default()
    };
    spec.frame.players[1] = Player {
        name: b"ranger".to_vec(),
        userid: 12,
        frags: 5,
        ping: 30,
        lost: 2,
        entered_at: 4.0,
        shirt: ClothesColor::Mixed([255, 0, 51]),
        ..Player::default()
    };
    spec.frame.players[3] = Player {
        name: b"grunt".to_vec(),
        frags: 9,
        ..Player::default()
    };
    spec.frame.players[1].stats.set_number(4, 2.5);
    spec.frame.players[1].stats.set_whole(5, 7);
    let stats = &mut spec.frame.seats[0].stats;
    stats.set_whole(1, 0x00f0_0010);
    stats.set_number(2, 1.5);
    stats.set_text(3, b"a text");
    spec
}

// spec CSM-7.1: a stat is a whole number, a float and a text
// spec CSM-7.2: `getstatf` with a first bit and a count gives those bits of the whole number
#[test]
fn a_program_reads_the_players_stats() {
    let mut client = with_players(
        "
int(float n) getstati = #330;
float(float n, ...) getstatf = #331;
string(float n) getstats = #332;
void(string s) GameCommand = {
    print(sprintf(\"%i %i %g %g\", getstati(1), getstati(2), getstatf(2), getstatf(1, 20, 4)));
    print(sprintf(\" %g %g '%s' '%s'\\n\", getstatf(1, 4), getstatf(1, 5), getstats(3), getstats(1)));
    print(sprintf(\"%i\\n\", getstati(256)));
};",
    )
    .start();
    assert_eq!(
        client.command(),
        "15728656 1 1.5 15 1 0 'a text' ''\n\
         PF_cs_getstat_int: invalid stat index (256)\n0\n"
    );
}

// spec CSM-7.3: `getplayerstat` gives a stat of any player as the type that is asked for
#[test]
fn a_program_reads_another_players_stats() {
    let mut client = with_players(
        "
__variant(float p, float n, float type) getplayerstat = #0;
void(string s) GameCommand = {
    float f = getplayerstat(1, 4, 2); int i = getplayerstat(1, 5, 8);
    vector v = getplayerstat(1, 4, 3); float none = getplayerstat(9, 4, 2);
    print(sprintf(\"%g %i %v %g\\n\", f, i, v, none));
};",
    )
    .start();
    assert_eq!(client.command(), "2.5 7 2.5 7 0 0\n");
}

// spec CSM-6.3: a player's number below 0 counts them by their frags
// spec CSM-7.4: what a program may ask of a player
#[test]
fn a_program_asks_about_the_players() {
    let mut client = with_players(
        "
string(float p, string key) getplayerkeyvalue = #348;
float(float p, string key, ...) getplayerkeyfloat = #0;
void(float p) all = {
    print(getplayerkeyvalue(p, \"viewentity\"), \" \", getplayerkeyvalue(p, \"frags\"));
    print(\" \", getplayerkeyvalue(p, \"ping\"), \" \", getplayerkeyvalue(p, \"pl\"));
    print(\" \", getplayerkeyvalue(p, \"userid\"), \" \", getplayerkeyvalue(p, \"activetime\"));
    print(\" \", getplayerkeyvalue(p, \"topcolor_rgb\"), \" \", getplayerkeyvalue(p, \"ignored\"));
    print(sprintf(\" %g %g\\n\", getplayerkeyfloat(p, \"frags\", 77), getplayerkeyfloat(p, \"none\")));
};
void(string s) GameCommand = { all(1); all(0); all(-1); all(-2); all(-3); all(9); };",
    )
    .start();
    let ranger = "2 5 30 2 12 6.000000 '1 0 0.2' 0 5 0\n";
    assert_eq!(
        client.command(),
        format!(
            "{ranger}1        77 0\n4 9 0 0 0 10.000000 '0 0 0' 0 9 0\n{ranger}{0}{0}",
            "        77 0\n"
        )
    );
}

// spec CSM-7.5: what a program may ask of the server
#[test]
fn a_program_asks_about_the_server() {
    let mut spec = Spec {
        source: "
string(string key) serverkey = #354;
float(string key, ...) serverkeyfloat = #0;
void(string s) GameCommand = {
    print(serverkey(\"constate\"), \" \", serverkey(\"maxplayers\"), \" \", serverkey(\"pausestate\"));
    print(\" \", serverkey(\"ip\"), \" \", serverkey(\"servername\"), \" '\", serverkey(\"dlstate\"));
    print(sprintf(\"' %g %g\\n\", serverkeyfloat(\"maxplayers\"), serverkeyfloat(\"none\", 6)));
};",
        ..Spec::default()
    };
    spec.frame.address = b"1.2.3.4:26000".to_vec();
    spec.frame.server_name = b"home".to_vec();
    spec.frame.pause = Pause::Paused;
    let mut client = spec.start();
    assert_eq!(client.command(), "active 4 1 1.2.3.4:26000 home '' 4 6\n");
    client.frame.connection = Connection::Connecting;
    assert!(client.command().starts_with("connecting "));
}

/// The numbers of two moves that a client has sent, and of the one that it makes now.
const EARLIER: i32 = 40;
const SENT: i32 = 41;
const MAKING: i32 = 42;

fn moving(source: &str) -> Spec<'_> {
    let mut spec = Spec {
        source,
        ..Spec::default()
    };
    let sent = |sequence, yaw| SentMoves {
        sequence,
        sent_at: 9.5,
        moves: vec![Move {
            sequence,
            milliseconds: 25.0,
            angles: [0, yaw, 0],
            forward: 400,
            side: -20,
            buttons: 3,
            ..Move::default()
        }],
    };
    // An eighth of a turn.
    spec.frame.sent = vec![sent(EARLIER, 0), sent(SENT, 8192)];
    spec.frame.answered = EARLIER;
    spec.frame.sequence = MAKING;
    spec
}

/// The globals of a move, and a function that prints them.
const MOVE: &str = "
float input_sequence, input_timelength, input_buttons, input_impulse;
vector input_angles, input_movevalues;
float(float n, ...) getinputstate = #345;
void() show = {
    print(sprintf(\"%g %g %v %v %g\\n\", input_sequence, input_timelength, input_angles, input_movevalues, input_buttons));
};";

// spec CSM-8.1: the globals of a move
// spec CSM-8.3: a move that was sent is as it was, the one that is being made lasts from the one
// before to now, and there is none of another number or, in a game that stands still, of one that
// the server has not answered
#[test]
fn a_program_reads_the_moves_that_were_sent() {
    let source = format!(
        "{MOVE} void(string s) GameCommand = {{
    for (float n = 39; n < 44; n++) if (getinputstate(n)) show(); else print(\"none\\n\"); }};"
    );
    let mut client = moving(&source).start();
    assert_eq!(
        client.command(),
        "none\n40 0.025 0 0 0 400 -20 0 3\n41 0.025 0 45 0 400 -20 0 3\n\
         42 0.5 0 45 0 400 -20 0 3\nnone\n"
    );
    client.frame.pause = Pause::Paused;
    client.frame.answered = SENT;
    assert_eq!(
        client.command(),
        "none\n40 0.025 0 0 0 400 -20 0 3\nnone\nnone\nnone\n"
    );
}

// spec CSM-8.4: `RotateMoves` turns the moves that the server has not answered
#[test]
fn a_program_turns_the_moves_of_the_player() {
    let source = format!(
        "{MOVE} void(vector by) CL_RotateMoves = #0; void(string s) GameCommand = {{
    CL_RotateMoves('0 90 0'); getinputstate(40); print(vtos(input_angles));
    getinputstate(41); print(vtos(input_angles)); }};"
    );
    let printed = moving(&source).start().command();
    let numbers: Vec<f32> = printed
        .split(|c: char| c == '\'' || c.is_whitespace())
        .filter_map(|word| word.parse().ok())
        .collect();
    let [_, earlier, _, _, later, _] = numbers.try_into().unwrap();
    assert_eq!(earlier.to_bits(), 0.0_f32.to_bits());
    // The way the player looks, 45 degrees, as the axes that the turn is to have it.
    assert!((later + 45.0).abs() < 0.1, "{later}");
}

// spec CSM-8.2: `CSQC_Input_Frame` may change what the player asks for, and what the program has
// no global for stays
#[test]
fn a_program_changes_what_the_player_asks_for() {
    let source = format!(
        "{MOVE} float clientcommandframe;
void() CSQC_Input_Frame = {{ show(); print(ftos(clientcommandframe));
    input_angles = '0 90 0'; input_movevalues_x = 10; input_buttons = 5; input_timelength *= 2; }};"
    );
    let mut client = moving(&source).start();
    let asked = Move {
        milliseconds: 50.0,
        up: 7,
        buttons: 1,
        weapon: 9,
        light_level: 3,
        ..Move::default()
    };
    let changed = client
        .with(|program, progs, lent| program.change_move(progs, lent, (0, asked)))
        .unwrap();
    assert_eq!(client.printed(), "0 0.05 0 0 0 0 0 7 1\n42");
    let expected = Move {
        milliseconds: 100.0,
        angles: [0, 16384, 0],
        forward: 10,
        buttons: 5,
        ..asked
    };
    assert_eq!(changed, expected);
}

// spec CSM-8.5: `setpause` and `setsensitivityscaler` ask the client, which goes on doing it until
// it is asked otherwise
#[test]
fn a_program_asks_its_client() {
    let mut client = Spec {
        source: "void(float on) setpause = #531;
void(float scale) setsensitivityscaler = #346;
void(string s, ...) cprint = #338;
void(string s) GameCommand = { setpause(1); setsensitivityscaler(0.5); cprint(\"mid\", \"dle\"); };",
        ..Spec::default()
    }
    .start();
    let asked = client.program.take_asked();
    assert_eq!((asked.pause, asked.sensitivity), (Pause::Running, 1.0));
    client.command();
    let asked = client.program.take_asked();
    assert_eq!((asked.pause, asked.sensitivity), (Pause::Paused, 0.5));
    assert_eq!(asked.centre, [(0, b"middle".to_vec())]);
    let later = client.program.take_asked();
    assert_eq!(later.pause, Pause::Paused);
    assert!(later.centre.is_empty());
}

/// The functions that read a message.
const READS: &str = "
float() readbyte = #360; float() readshort = #362; float() readlong = #363;
float() readcoord = #364; string() readstring = #366; float() readfloat = #367;
float() readentitynum = #368; __int64() readint64 = #0; __double() readdouble = #0;
";

// spec CSM-9.1: a program reads the server's message in order, only while it is given one
// spec CSM-9.2: a number of an entity past 32767 has a third byte
// spec CSM-9.4: `readdouble` leaves the number to be read again
// spec CSM-9.5: the bits that a 64-bit number starts with say how many bytes follow
#[test]
fn a_program_reads_an_event() {
    let source = format!(
        "{READS} void() CSQC_Parse_Event = {{
    print(sprintf(\"%g %g %g %g '%s' %g\", readbyte(), readshort(), readlong(), readcoord(), readstring(), readfloat()));
    print(sprintf(\" %g %g\", readentitynum(), readentitynum()));
    print(sprintf(\" %li %li\", readint64(), readint64()));
    print(sprintf(\" %g %g\\n\", (float)readdouble(), (float)readdouble())); }};
void(string s) GameCommand = {{ readbyte(); }};"
    );
    let mut client = Spec {
        source: &source,
        ..Spec::default()
    }
    .start();
    let mut bytes = vec![200, 0xfe, 0xff, 1, 0, 1, 0, 0x14, 0];
    bytes.extend(b"text\0");
    bytes.extend(1.5_f32.to_le_bytes());
    // 5, then 5 with a third byte 9: 5 * 256 + 9.
    bytes.extend([5, 0, 5, 0x80, 9]);
    // -3 as (2 * 2 | 1), then 100 as 200, which takes a second byte.
    bytes.extend([5, 0x80, 200]);
    bytes.extend(2.25_f64.to_le_bytes());
    let packet = Packet::Event {
        seat: 0,
        length: Length::Unknown,
    };
    let (done, _) = client.read(&bytes, packet);
    assert!(done.unwrap());
    assert_eq!(
        client.printed(),
        "200 -2 65537 2.5 'text' 1.5 5 1289 -3 100 2.25 2.25\n"
    );
    let failed = client
        .with(|program, progs, lent| program.tell(progs, lent, Event::GameCommand(b"")))
        .unwrap_err();
    assert!(
        failed
            .to_string()
            .contains("PF_ReadByte is not valid at this time")
    );
}

// spec CSM-9.3: a text may be longer than 2047 bytes, and a byte 255 does not end it
#[test]
fn a_program_reads_a_long_text() {
    let source = format!(
        "{READS} float(string s) strlen = #114;
void() CSQC_Parse_Event = {{ print(ftos(strlen(readstring()))); }};"
    );
    let mut client = Spec {
        source: &source,
        ..Spec::default()
    }
    .start();
    let mut bytes = vec![255_u8; 5000];
    bytes.push(0);
    let packet = Packet::Event {
        seat: 0,
        length: Length::Unknown,
    };
    assert_eq!(client.read(&bytes, packet).1, bytes.len());
    assert_eq!(client.printed(), "5000");
}

// spec CSM-9.6: `sendevent` writes each parameter with its type, then the event's name
#[test]
fn a_program_sends_an_event() {
    let source = "void(string name, string types, ...) sendevent = #359;
void(string s) GameCommand = {
    entity e = spawn(); e.entnum = 6; sendevent(\"Hit\", \"fsvie\", 1.5, \"ab\", '1 2 3', 7i, e); };";
    let mut client = Spec {
        source,
        ..Spec::default()
    }
    .start();
    client.command();
    let mut expected = vec![81, 2];
    expected.extend(1.5_f32.to_le_bytes());
    expected.extend([1, b'a', b'b', 0, 3]);
    for part in [1.0_f32, 2.0, 3.0] {
        expected.extend(part.to_le_bytes());
    }
    expected.extend([8, 7, 0, 0, 0, 4, 6, 0, 0]);
    expected.extend(b"Hit\0");
    assert_eq!(client.program.take_asked().to_server, expected);
    assert!(client.program.take_asked().to_server.is_empty());
}

// spec CSM-10.1: only the first warning of what a program should no longer do is printed, and the
// others are counted when it ends
// spec CSM-10.2: the size of the screen as a setting
#[test]
fn a_program_is_warned_once() {
    let mut client = Spec {
        source: "void(string s) GameCommand = {
    print(ftos(cvar(\"vid_conwidth\")), \" \", ftos(cvar(\"vid_conheight\")), \"\\n\"); };",
        ..Spec::default()
    }
    .start();
    assert_eq!(
        client.command(),
        "^&E0csqc deprecation warning: vid_conwidth - use (vector)getviewprop(VF_SCREENVSIZE)\n\
         320 240\n"
    );
    client
        .with(|program, progs, lent| program.shut_down(progs, lent))
        .unwrap();
    assert_eq!(
        client.printed(),
        "total 1 csqc deprecation warnings suppressed\n"
    );
}

// spec CSM-10.3: a builtin that only a server has ends the program, and one that no client has
#[test]
fn a_program_that_calls_a_servers_builtin_ends() {
    let fails = |source: &str| {
        let mut client = Spec {
            source,
            ..Spec::default()
        }
        .start();
        client
            .with(|program, progs, lent| program.tell(progs, lent, Event::GameCommand(b"")))
            .unwrap_err()
            .to_string()
    };
    let error = fails(
        "void(entity e, string s) forceinfokey = #213;
void(string s) GameCommand = { forceinfokey(self, s); };",
    );
    assert!(
        error.contains(
            "\nBuiltin 213:forceinfokey does not make sense in csqc.\nCSQC is not compatible."
        ),
        "{error}"
    );
    let error = fails("void() nothing = #0;\nvoid(string s) GameCommand = { nothing(); };");
    assert!(
        error.contains("not implemented.\nCSQC is not compatible."),
        "{error}"
    );
}

// spec CSM-10.4: `remove` of an entity that is free, of the world, and of another
#[test]
fn a_program_removes_entities() {
    let printed = said("entity e = spawn(); remove(world); remove(e); remove(e);");
    assert_eq!(
        printed,
        "Unable to remove the world.\n^&E0csqc deprecation warning: Tried removing free entity\n"
    );
}

// spec CSM-10.5: `getentitytoken` gives the words of a text, or of the map's entities
#[test]
fn a_program_reads_the_maps_entities() {
    let mut client = Spec {
        source: "string(...) getentitytoken = #355;
void() all = { string s; while ((s = getentitytoken())) print(\"[\", s, \"]\"); print(\"\\n\"); };
void(string s) GameCommand = { getentitytoken(\"a \\\"b c\\\"\"); all(); getentitytoken(\"\"); all(); };",
        entities: "{\n\"classname\" \"light\"\n}\n",
        ..Spec::default()
    }
    .start();
    let printed = client.command();
    assert!(printed.starts_with("[a][b c]\n"), "{printed}");
    assert!(printed.ends_with("[{][classname][light][}]\n"), "{printed}");
}

// spec CSM-10.6: a client says it has an extension only when it has each builtin of it, and
// compares the letters' case
#[test]
fn a_program_asks_for_extensions() {
    let printed = said(
        "print(ftos(checkextension(\"DP_QC_SPRINTF\")), ftos(checkextension(\"dp_qc_sprintf\")));",
    );
    assert_eq!(printed, "10");
}

// spec CSM-11.2: a key that comes up is told only when it went down, the mouse is told in the
// units that pictures are drawn in, and a setting keeps later kinds of input from the program
#[test]
fn a_program_is_told_of_input() {
    let source = "float(float kind, float a, float b, float c) CSQC_InputEvent = {
    print(sprintf(\"%g %g %g %g\\n\", kind, a, b, c)); return kind == 0; };";
    let key = |going, key| {
        Event::Input(Input::Key {
            going,
            key: KeyNumber::new(key),
            character: 97,
            device: 1,
        })
    };
    let moved = Event::Input(Input::MouseMoved {
        by: [10.0, -4.0],
        device: 0,
    });
    let mut client = Spec {
        source,
        ..Spec::default()
    }
    .start();
    assert!(!client.tell(key(Going::Up, 97)));
    assert!(client.tell(key(Going::Down, 97)));
    assert!(!client.tell(key(Going::Up, 97)));
    assert!(!client.tell(moved));
    client.tell(Event::Input(Input::MouseAt {
        place: [640.0, 0.0],
        device: 0,
    }));
    client.tell(Event::Input(Input::Accelerated([1.0, 2.0, 3.0])));
    client.tell(Event::Input(Input::Stick {
        axis: 2,
        value: 0.5,
        device: 4,
    }));
    client.tell(Event::Input(Input::Turned([4.0, 5.0, 6.0])));
    assert_eq!(
        client.printed(),
        "0 97 97 1\n1 97 97 1\n2 5 -2 0\n3 320 0 0\n4 1 2 3\n6 2 0.5 4\n7 4 5 6\n"
    );

    let mut client = Spec {
        source,
        settings: &[("dpcompat_csqcinputeventtypes", "2")],
        ..Spec::default()
    }
    .start();
    client.tell(key(Going::Down, 97));
    client.tell(moved);
    assert_eq!(client.printed(), "0 97 97 1\n");
}

// spec CSM-11.1: what the engine tells the program of, and which answers it goes by
// spec CSM-11.3: a stuffed command has its end of the line, and is the program's when it has the
// function
#[test]
fn a_program_is_told_of_what_happens() {
    let source = "
float(float save, float take, vector from) CSQC_Parse_Damage = { print(sprintf(\"damage %g %g %v\\n\", save, take, from)); return take > 5; };
void(string line) CSQC_Parse_StuffCmd = { print(\"stuff \", line); };
float(string text) CSQC_Parse_CenterPrint = { print(\"centre \", text, \"\\n\"); return 0; };
float(vector to, float by) CSQC_Parse_SetAngles = { print(sprintf(\"angles %v %g\\n\", to, by)); return 1; };
float(string text, string about) CSQC_ConsoleLink = { print(text, \"|\", about, \"\\n\"); return 1; };
void(float n) CSQC_PlayerInfoChanged = { print(sprintf(\"player %g\\n\", n)); };
void() CSQC_ServerInfoChanged = { print(\"server\\n\"); };
void(int n, string text) CSQC_MapEntityEdited = { print(sprintf(\"entity %i %s\\n\", n, text)); };";
    let events = [
        Event::Damage {
            seat: 0,
            saved: 1.0,
            taken: 5.0,
            from: Vec3::new(1.0, 2.0, 3.0),
        },
        Event::Stuffed {
            seat: 0,
            line: b"bf",
        },
        Event::Centre {
            seat: 0,
            text: b"hello",
        },
        Event::Angles {
            seat: 0,
            angles: [1.0, 2.0, 3.0],
            turn: Turn::By,
        },
        Event::Link {
            text: b"name",
            about: b"\\player\\1",
        },
    ];
    let start = |crc| {
        Spec {
            source,
            crc,
            ..Spec::default()
        }
        .start()
    };
    let mut client = start(None);
    let answers = events.map(|event| client.tell(event));
    assert_eq!(answers, [false, true, false, true, true]);
    for event in [
        Event::PlayerChanged(3),
        Event::ServerChanged,
        Event::MapEntity {
            place: 4,
            text: b"{}",
        },
    ] {
        client.tell(event);
    }
    assert_eq!(
        client.printed(),
        "damage 1 5 1 2 3\nstuff bf\ncentre hello\nangles 1 2 3 1\nname|\\player\\1\n\
         player 3\nserver\nentity 4 {}\n"
    );
    // A program for DarkPlaces has always seen to a text for the middle of the screen.
    let mut client = start(Some(DARKPLACES));
    let centre = Event::Centre { seat: 0, text: b"" };
    assert!(client.tell(centre));
    // And one with none of the functions sees to nothing.
    let mut client = Spec::default().start();
    assert_eq!(events.map(|event| client.tell(event)), [false; 5]);
}

// spec CSM-11.4: a program gets each whole line that is printed, and a chat that goes on has one
// mark at its start
#[test]
fn a_program_prints_whole_lines() {
    let mut client = Spec {
        source: "float(string s) strlen = #114;
void(string text, float level) CSQC_Parse_Print = {
    print(ftos(strlen(text)), \"@\", ftos(level), \" \"); };",
        ..Spec::default()
    }
    .start();
    let mut say = |text: &[u8], level| client.tell(Event::Print { text, level });
    assert!(say(b"\x01half ", 3));
    assert!(say(b"\x01a line\nand", 2));
    assert!(say(b"\n", 1));
    // Longer than the 8191 bytes that wait for the line's end.
    assert!(say(&[b'x'; 9000], 0));
    assert_eq!(client.printed(), "13@2 4@1 8191@0 ");
}

// spec CSM-11.5: a sound of the server's is the program's to play when it says so
#[test]
fn a_program_is_told_of_sounds() {
    let sound = Event::Sound(ServerSound {
        entity: EdictNumber::new(3),
        channel: 2,
        name: b"misc/talk.wav",
        place: Vec3::new(1.0, 2.0, 3.0),
        volume: 0.5,
        attenuation: 1.0,
        pitch: 1.5,
        starts_at: 0.25,
        flags: 4,
    });
    let mut client = Spec {
        source: "float(float e, float ch, string name, float vol, float att, vector at, float pitch, float flags) CSQC_Event_Sound = {
    print(sprintf(\"%g %g %s %g %g %v\", e, ch, name, vol, att, at)); print(sprintf(\" %g %g\\n\", pitch, flags)); return 1; };",
        ..Spec::default()
    }
    .start();
    assert!(client.tell(sound));
    assert_eq!(client.printed(), "3 2 misc/talk.wav 0.5 1 1 2 3 150 4\n");

    // The older function is only for an entity that the program knows.
    let mut client = Spec {
        source: "void(float new) CSQC_Ent_Update = {};
float(float ch, string name, vector at, float vol, float att, float flags, float start) CSQC_ServerSound = {
    print(sprintf(\"%g %g %s %v %g %g\", self.entnum, ch, name, at, vol, att)); print(sprintf(\" %g %g\\n\", flags, start)); return 1; };",
        ..Spec::default()
    }
    .start();
    assert!(!client.tell(sound));
    let (done, _) = client.read(&[3, 0, 0, 0], Packet::Entities(Length::Unknown));
    assert!(done.unwrap());
    assert!(client.tell(sound));
    assert_eq!(client.printed(), "3 2 misc/talk.wav 1 2 3 0.5 1 4 0.25\n");
}

/// A program that keeps the entities that the server sends it.
const ENTITIES: &str = "
void(float new) CSQC_Ent_Update = { self.solid = readbyte(); print(sprintf(\"%g:%g=%g \", self.entnum, new, self.solid)); };
void() CSQC_Ent_Remove = { print(sprintf(\"-%g \", self.entnum)); remove(self); };";

// spec CSM-11.7: an entity that the server sends is the same one of the program's each time, until
// the server says that it goes
#[test]
fn a_program_gets_the_servers_entities() {
    let source = format!("{READS}{ENTITIES}");
    let mut client = Spec {
        source: &source,
        ..Spec::default()
    }
    .start();
    let unsized_ = Packet::Entities(Length::Unknown);
    // Entity 5, entity 0x4000 + 1 (whose number has a third byte), then the end.
    let (done, at) = client.read(&[5, 0, 11, 1, 0x40, 1, 12, 0, 0, 99], unsized_);
    assert!(done.unwrap());
    assert_eq!(at, 9);
    client
        .read(&[5, 0, 13, 5, 0x80, 6, 0x80, 0, 0], unsized_)
        .0
        .unwrap();
    client.read(&[5, 0, 14, 0, 0], unsized_).0.unwrap();
    assert_eq!(client.printed(), "5:1=11 16385:1=12 5:0=13 -5 5:1=14 ");
    let (failed, _) = client.read(&[0, 0x80], unsized_);
    assert!(matches!(failed, Err(ProgramError::RemovesWorld)));
}

// spec CSM-11.8: with the length of each entity, the program that reads more or less of one is
// told, and the next is read from where it is
#[test]
fn a_program_that_misreads_an_entity_goes_on() {
    let source = format!("{READS}{ENTITIES}");
    let mut client = Spec {
        source: &source,
        ..Spec::default()
    }
    .start();
    let given = Packet::Entities(Length::Given);
    let bytes = [5, 0, 3, 0, 11, 12, 13, 6, 0, 1, 0, 14, 0, 0];
    let (done, at) = client.read(&bytes, given);
    assert!(done.unwrap());
    assert_eq!(at, bytes.len());
    let printed = client.printed();
    assert!(
        printed.contains("CSQC underread entity 5. Size 3, read 1, first byte is 12(c)\n"),
        "{printed}"
    );
    assert!(printed.contains("6:1=14 "), "{printed}");
}

// spec CSM-11.9: `CSQC_Ent_Spawn` makes the entity itself
#[test]
fn a_program_makes_its_entities_itself() {
    let source = format!(
        "{READS} void(float n) CSQC_Ent_Spawn = {{ self = spawn(); self.entnum = n * 10; }};
{ENTITIES}"
    );
    let mut client = Spec {
        source: &source,
        ..Spec::default()
    }
    .start();
    let unsized_ = Packet::Entities(Length::Unknown);
    client
        .read(&[5, 0, 11, 5, 0, 12, 0, 0], unsized_)
        .0
        .unwrap();
    assert_eq!(client.printed(), "50:1=11 50:0=12 ");
}

// spec CSM-11.6: a temporary entity that the program does not take is the engine's to read, and an
// event goes to the older function when the program has no `CSQC_Parse_Event`
#[test]
fn a_program_may_leave_a_temporary_entity() {
    let source = format!("{READS} float() CSQC_Parse_TempEntity = {{ return readbyte() == 7; }};");
    let mut client = Spec {
        source: &source,
        ..Spec::default()
    }
    .start();
    let (done, at) = client.read(&[7, 1], Packet::TempEntity);
    assert_eq!((done.unwrap(), at), (true, 1));
    let (done, at) = client.read(&[8, 1], Packet::TempEntity);
    assert_eq!((done.unwrap(), at), (false, 0));

    let given = Packet::Event {
        seat: 0,
        length: Length::Given,
    };
    let (done, at) = client.read(&[2, 0, 7, 9, 9], given);
    assert_eq!((done.unwrap(), at), (true, 4));
    assert_eq!(
        client.printed(),
        "Gamecode misread a gamecode packet (-1 bytes too much)\n"
    );

    let mut client = Spec::default().start();
    let (done, at) = client.read(&[2, 0, 7, 9, 9], given);
    assert_eq!((done.unwrap(), at), (false, 4));
    let unknown = Packet::Event {
        seat: 0,
        length: Length::Unknown,
    };
    let (failed, _) = client.read(&[7], unknown);
    assert!(matches!(failed, Err(ProgramError::NoEvents(7))));
    let (failed, _) = client.read(&[0, 0], Packet::Entities(Length::Unknown));
    assert!(matches!(failed, Err(ProgramError::NoEntities)));
}

/// Builtins that move things and name models.
const WORLD: &str = "
float solid_not;
float trace_fraction, trace_startsolid, trace_allsolid;
vector trace_endpos;
entity trace_ent;
float trace_networkentity;
.float modelflags, movetype, flags, gravity, pmove_flags;
.vector velocity;
void(entity e, vector v) setorigin = #2;
void(entity e, string m) setmodel = #3;
void(entity e, vector mins, vector maxs) setsize = #4;
void(vector a, vector b, float flags, entity e) traceline = #16;
void(string s) precache_sound = #19;
void(string s) precache_model = #20;
float() droptofloor = #34;
float(string s) precache_file = #68;
void(vector a, vector mins, vector maxs, vector b, float flags, entity e) tracebox = #90;
float(string s, optional float query) getmodelindex = #200;
float(string s, optional float query) getsoundindex = #0;
string(string m, int frame, float time) spriteframe = #0;
void(entity e, float index) setmodelindex = #333;
string(float index) modelnameforindex = #334;
void(entity e) runstandardplayerphysics = #347;
void(entity e, string name, optional string text) setcustomskin = #376;
float(string name, optional string text) loadcustomskin = #377;
void(entity e, float skin) applycustomskin = #378;
void(float skin) releasecustomskin = #379;
";

/// A program with the builtins of [`WORLD`] that does `body` as the map is loaded.
fn in_world(body: &str) -> String {
    format!("{WORLD}void() CSQC_WorldLoaded = {{ {body} }};")
}

// spec CSM-12.1: the server's models have its numbers, and the program's own are below 0
// spec CSM-12.2: a name is added once, and not at all when the program only asks
// spec CSM-12.7: the entity has the model's name, box and flags; a number without a model changes
// nothing else
#[test]
fn a_program_names_models_of_its_own() {
    let source = in_world(
        "
    local entity e = spawn();
    print(sprintf(\"%g %g\\n\", getmodelindex(\"progs/s.spr\", 1), getmodelindex(\"progs/server.mdl\")));
    precache_model(\"progs/none.mdl\");
    setmodel(e, \"progs/s.spr\");
    print(sprintf(\"%g %s %v %v\\n\", e.modelindex, e.model, e.mins, e.size));
    setmodel(e, \"progs/none.mdl\");
    print(sprintf(\"%g %s %v %g\\n\", e.modelindex, e.model, e.mins, e.modelflags));
    setmodelindex(e, 99);
    print(sprintf(\"%g %s\\n\", e.modelindex, e.model));
    setmodel(e, \"\");
    print(sprintf(\"%g %s\\n\", e.modelindex, e.model));
    print(sprintf(\"'%s' '%s' '%s'\\n\", modelnameforindex(2), modelnameforindex(-2), modelnameforindex(9)));
    precache_model(\"*1\");
    print(modelnameforindex(getmodelindex(\"*1\")), \"\\n\");",
    );
    let mut client = Spec {
        source: &source,
        models: &["", "maps/test.bsp", "progs/server.mdl"],
        files: vec![("progs/s.spr", sprite_file(20, 40))],
        ..Spec::default()
    }
    .start();
    assert_eq!(
        client.printed(),
        "0 2\n^&C0Unable to load progs/none.mdl\n-2 progs/s.spr -10 -10 -20 20 20 40\n\
         -1 progs/none.mdl -16 -16 -16 0\n99 progs/none.mdl\n0 progs/none.mdl\n\
         'progs/server.mdl' 'progs/s.spr' ''\n*1:maps/test.bsp\n"
    );
}

// spec CSM-12.2: a list with no room ends the program's run
#[test]
fn a_program_can_name_only_so_many_models() {
    let source = in_world(
        "for (float i = 0; i < 2047; i++) precache_model(sprintf(\"*%gx\", i));
    print(ftos(getmodelindex(\"*2046x\")), \"\\n\");
    precache_model(\"*more\");
    print(\"not here\");",
    );
    let started = Spec {
        source: &source,
        settings: &[("pr_maxloop", "0")],
        ..Spec::default()
    }
    .try_start();
    assert!(matches!(
        started.err().map(|error| error.error),
        Some(ProgramError::Run(_))
    ));
}

/// A door of the server's, 100 units over the floor.
fn door() -> SentSolid {
    SentSolid {
        entity: EdictNumber::new(5),
        shape: SentShape::Box(qs_units::Bounds::new(
            Vec3::new(-20.0, -20.0, 0.0),
            Vec3::new(20.0, 20.0, 10.0),
        )),
        origin: Vec3::new(0.0, 0.0, 100.0),
        angles: [0.0; 3],
        skin: 0.0,
    }
}

// spec CSM-12.3: a trace says what it met in the program's globals
// spec CSM-12.4: a trace meets the brush models that the server has sent, and not its boxes
#[test]
fn a_trace_meets_what_the_server_has_sent() {
    let source = in_world(
        "
    traceline('0 0 200', '0 0 -200', 0, world);
    print(sprintf(\"%g %v %g %g\\n\", trace_fraction, trace_endpos, trace_networkentity, trace_startsolid));
    traceline('0 0 -20', '0 0 20', 0, world);
    print(sprintf(\"%g %g\\n\", trace_startsolid, trace_fraction));",
    );
    let box_ = MapSpec {
        planes: vec![
            plane([0.0, 0.0, 1.0], 10.0, 2),
            plane([0.0, 0.0, 1.0], 34.0, 2),
        ],
        ..MapSpec::default()
    };
    let start = |shape| {
        let mut spec = Spec {
            source: &source,
            models: &["", "maps/test.bsp", "maps/b_door.bsp"],
            files: vec![("maps/b_door.bsp", bsp_file(&box_, [-20.0; 3], [20.0; 3]))],
            ..Spec::default()
        };
        spec.frame.solids = Rc::new([SentSolid { shape, ..door() }]);
        spec.start().printed()
    };
    let model = start(SentShape::Model(2));
    let (first, second) = model.split_once('\n').unwrap();
    assert!(first.ends_with(" 5 0"), "{model}");
    let height: f32 = first.split(' ').nth(3).unwrap().parse().unwrap();
    assert!((height - 110.0).abs() < 0.1, "{model}");
    assert!(second.starts_with("1 "), "{model}");
    // What is a box to a player is nothing to a trace.
    let boxed = start(door().shape);
    assert!(boxed.lines().next().unwrap().ends_with(" 0 0"), "{boxed}");
}

// spec CSM-12.5: an entity is dropped onto a floor that is up to 512 units below it
#[test]
fn droptofloor_looks_twice_as_far() {
    let source = in_world(
        "
    self = spawn();
    setsize(self, '-16 -16 -24', '16 16 32');
    setorigin(self, '0 0 500');
    print(sprintf(\"%g %.0f %g\\n\", droptofloor(), self.origin_z, self.flags));
    setorigin(self, '0 0 600');
    print(sprintf(\"%g %.0f\\n\", droptofloor(), self.origin_z));",
    );
    let mut client = Spec {
        source: &source,
        ..Spec::default()
    }
    .start();
    assert_eq!(client.printed(), "1 24 512\n0 600\n");
}

// spec CSM-12.6: an entity is moved as a player by the program's own `input_` globals, at the
// speed that the server lets the player go, and cannot pass what the server has sent
#[test]
fn an_entity_can_be_moved_as_the_player_is() {
    let source = &format!(
        "{WORLD}
float input_timelength, input_buttons;
vector input_angles, input_movevalues;
void() CSQC_WorldLoaded = {{
    self = spawn();
    self.solid = 3;
    self.entnum = 1;
    setsize(self, '-16 -16 -24', '16 16 32');
    setorigin(self, '-200 0 24.1');
    input_timelength = 0.05;
    input_angles = '0 0 0';
    input_movevalues = '800 0 0';
    for (float i = 0; i < 40; i++) runstandardplayerphysics(self);
    print(sprintf(\"%g %g %g\\n\", self.origin_x, self.velocity_x, self.flags & 512));
}};"
    );
    let run = |top_speed: f32, wall: bool| -> Vec<f32> {
        let mut spec = Spec {
            source,
            ..Spec::default()
        };
        let seat = &mut spec.frame.seats[0];
        seat.pace = Pace {
            top_speed,
            ..Pace::default()
        };
        if wall {
            let (mins, maxs) = (Vec3::splat(-20.0), Vec3::new(20.0, 20.0, 100.0));
            spec.frame.solids = Rc::new([SentSolid {
                shape: SentShape::Box(qs_units::Bounds::new(mins, maxs)),
                origin: Vec3::ZERO,
                ..door()
            }]);
        }
        let printed = spec.start().printed();
        let words = printed.split_whitespace();
        words.map(|word| word.parse().unwrap()).collect()
    };
    let slow = run(100.0, false);
    assert!((slow[1] - 100.0).abs() < 1.0, "{slow:?}");
    assert!(slow[2] > 0.0, "{slow:?}");
    assert!(run(200.0, false)[0] > slow[0] + 50.0);
    // The box's side at -20, less half of the player's width.
    let stopped = run(200.0, true);
    assert!((stopped[0] + 36.0).abs() < 1.0, "{stopped:?}");
}

// spec CSM-12.8: the world of the program is another map once `setmodel` has made it so, and the
// client is told to draw that map
#[test]
fn a_program_can_go_to_another_map() {
    let source = in_world(
        "
    local entity e = spawn();
    setmodel(world, \"maps/other.bsp\");
    print(sprintf(\"%s %g %v\\n\", world.model, world.modelindex, world.size));
    traceline('300 0 200', '300 0 -200', 0, world);
    print(sprintf(\"%.0f\\n\", trace_endpos_z));
}
void(string s) GameCommand = {
    setmodel(world, \"maps/test.bsp\");
    print(world.model);",
    );
    let other = MapSpec {
        planes: vec![
            plane([0.0, 0.0, 1.0], 50.0, 2),
            plane([0.0, 0.0, 1.0], 74.0, 2),
        ],
        ..MapSpec::default()
    };
    let mut client = Spec {
        source: &source,
        files: vec![("maps/other.bsp", bsp_file(&other, [-100.0; 3], [100.0; 3]))],
        ..Spec::default()
    }
    .start();
    assert_eq!(client.printed(), "maps/other.bsp -1 202 202 202\n50\n");
    let asked = client.program.take_asked();
    assert_eq!(asked.world.as_deref(), Some("maps/other.bsp"));
    assert_eq!(client.program.take_asked().world, None);
    assert_eq!(
        client.command(),
        "setmodel on readonly entity 0\nmaps/other.bsp"
    );
}

// spec CSM-12.9: a sound that the server has not named has no number, and is loaded
// spec CSM-12.10: a file is there when the game has it, and always where the server runs too
#[test]
fn a_program_asks_for_sounds_and_files() {
    let source = in_world(
        "
    precache_sound(\"\");
    precache_sound(\"misc/a.wav\");
    print(sprintf(\"%g %g \", getsoundindex(\"items/b.wav\"), getsoundindex(\"misc/c.wav\", 1)));
    print(sprintf(\"%g \", getsoundindex(\"misc/d.wav\")));
    print(sprintf(\"%g %g \", precache_file(\"here.txt\"), precache_file(\"gone.txt\")));
    print(sprintf(\"%g %g\", precache_file(\"*1\"), precache_file(\"package/x\")));",
    );
    let start = |hosting| {
        let mut spec = Spec {
            source: &source,
            sounds: &["", "items/b.wav"],
            files: vec![("here.txt", vec![1])],
            ..Spec::default()
        };
        spec.frame.hosting = hosting;
        spec.start()
    };
    let mut client = start(Hosting::Elsewhere);
    assert_eq!(client.printed(), "1 0 0 1 0 1 1");
    let asked = client.program.take_asked().sounds;
    assert_eq!(asked, [b"misc/a.wav", b"misc/d.wav"]);
    for hosting in [Hosting::Alone, Hosting::Shared] {
        assert_eq!(start(hosting).printed(), "1 0 0 1 1 1 1");
    }
}

/// A sprite of a frame that is one picture, a timed one and one of a picture for each side, of two
/// pictures each.
fn sprite_of_groups() -> Vec<u8> {
    let mut out = sprite_file(8, 8);
    // `numframes`, which the frames start 12 bytes after.
    out[24..28].copy_from_slice(&3_i32.to_le_bytes());
    let picture: Vec<u8> = [0, 0, 1, 1]
        .into_iter()
        .flat_map(i32::to_le_bytes)
        .collect();
    for kind in [1_i32, 2] {
        out.extend(kind.to_le_bytes());
        out.extend(2_i32.to_le_bytes());
        out.extend(0.25_f32.to_le_bytes());
        out.extend(0.5_f32.to_le_bytes());
        for _ in 0..2 {
            out.extend(&picture);
            out.push(0);
        }
    }
    out
}

// spec CSM-12.11: the picture of a frame at a time
#[test]
fn a_sprites_frame_has_a_picture() {
    let source = in_world(
        "
    string s = \"progs/g.spr\";
    print(spriteframe(s, 0i, 0), \" \", spriteframe(s, 1i, 0.2), \" \");
    print(spriteframe(s, 1i, 0.3), \" \", spriteframe(s, 1i, 0.8), \" \", spriteframe(s, 2i, 2.5), \"\\n\");
    print(\"'\", spriteframe(s, 3i, 0), spriteframe(s, -1i, 0), spriteframe(\"maps/test.bsp\", 0i, 0), \"'\");",
    );
    let mut client = Spec {
        source: &source,
        files: vec![("progs/g.spr", sprite_of_groups())],
        ..Spec::default()
    }
    .start();
    assert_eq!(
        client.printed(),
        "progs/g.spr_0.tga progs/g.spr_1_0.tga progs/g.spr_1_1.tga progs/g.spr_1_0.tga \
         progs/g.spr_2_1.tga\n''"
    );
}

// spec CSM-13.3: a skin is made from a text or a file, and the first free number is its own
// spec CSM-13.4: a skin that nothing uses goes, and its number is free again
#[test]
fn skins_go_when_nothing_uses_them() {
    let source = in_world(
        "
    local entity e = spawn();
    local entity f = spawn();
    print(sprintf(\"%g \", loadcustomskin(\"\", \"head,one\")));
    print(sprintf(\"%g \", loadcustomskin(\"a.skin\")));
    print(sprintf(\"%g \", loadcustomskin(\"a.skin\")));
    print(sprintf(\"%g \", loadcustomskin(\"none.skin\")));
    releasecustomskin(2);
    print(sprintf(\"%g \", loadcustomskin(\"\", \"a,b\")));
    releasecustomskin(1);
    setcustomskin(e, \"\", \"head,own\");
    applycustomskin(f, 2);
    print(sprintf(\"%g \", loadcustomskin(\"\", \"a,b\")));
    remove(e);
    print(sprintf(\"%g\", loadcustomskin(\"\", \"head,again\")));",
    );
    let mut client = Spec {
        source: &source,
        files: vec![("a.skin", b"head,from_file".to_vec())],
        ..Spec::default()
    }
    .start();
    assert_eq!(client.printed(), "1 2 2 0 3 4 1");
    let skins = &client
        .program
        .hosted
        .server
        .fteqw
        .client
        .as_ref()
        .unwrap()
        .skins;
    assert_eq!(skins.of(EdictNumber::new(1)), None);
    let shown = skins.of(EdictNumber::new(2)).unwrap();
    assert_eq!(shown.parts[0].shader, b"from_file");
}

// spec CSM-10.9: every builtin that FTEQW has for a client's program has an answer here
#[test]
fn every_builtin_of_a_client_is_answered() {
    let programs = calls_of_all(ProgramKind::Client, DEFS);
    for (source, name) in each(&programs) {
        let mut client = Spec {
            source,
            ..Spec::default()
        }
        .start();
        let done = client.with(|program, progs, lent| {
            let name = format!("t_{name}");
            program.tell(progs, lent, Event::GameCommand(name.as_bytes()))
        });
        let error = done.err().map(|error| error.to_string());
        let error = error.unwrap_or_default();
        assert!(!error.contains("not implemented"), "{name}: {error}");
    }
}

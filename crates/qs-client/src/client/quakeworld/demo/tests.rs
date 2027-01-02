// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code: a failed unwrap or index is a failed test, and the records are small"
)]

use std::rc::Rc;

use qs_sim::protocol::quakeworld::{
    MAX_MSGLEN, SVC_DISCONNECT, SVC_MODELLIST, SVC_PACKETENTITIES, SVC_SERVERDATA, SVC_STUFFTEXT,
};
use qs_sim::{Files, MemoryFiles};

use super::{
    DEM_CMD, DEM_READ, DEM_SET, QuakeWorldDemo, RecordedState, USERCMD_BYTES, WORD,
    with_default_extension,
};
use crate::client::quakeworld::Stage;
use crate::client::quakeworld::download::tests::printed;
use crate::client::quakeworld::tests::{
    AnyModel, Msg, NoRand, QPORT, list, packet, qw, read, signed_on,
};
use crate::client::{Client, DemoPace, Event, MissionPacks, ParseError};

/// Where the tests' recordings are written: `com_gamedir` under the base directory `base`.
const DEMO: &str = "base/qw/d1.qwd";

/// The words of a command.
fn words(line: &str) -> Vec<Vec<u8>> {
    line.split(' ').map(|w| w.as_bytes().to_vec()).collect()
}

/// A client signed on and given its first frame, so active, writing to `files`.
fn active(files: &Rc<MemoryFiles>) -> Client {
    let mut client = signed_on();
    client.set_files(Files::new(files.clone()), "base");
    read(
        &mut client,
        0.0,
        Msg::default().byte(SVC_PACKETENTITIES).short(0),
    )
    .unwrap();
    assert_eq!(qw(&client).stage(), Stage::Active);
    client
}

/// A demo's records as they lie in the file: each its time, type and body.
#[derive(Default)]
struct File(Vec<u8>);

impl File {
    fn record(mut self, time: f32, kind: u8, body: &[u8]) -> Self {
        self.0.extend(time.to_le_bytes());
        self.0.push(kind);
        self.0.extend(body);
        self
    }

    /// A `dem_read` of `msg` with the sequences `seq`.
    fn read(self, time: f32, seq: i32, msg: &Msg) -> Self {
        let mut body = i32::try_from(msg.0.len() + 8)
            .unwrap()
            .to_le_bytes()
            .to_vec();
        body.extend(seq.to_le_bytes());
        body.extend(seq.to_le_bytes());
        body.extend(&msg.0);
        self.record(time, DEM_READ, &body)
    }

    fn demo(self) -> QuakeWorldDemo {
        QuakeWorldDemo::open(self.0)
    }
}

/// The records of a written demo: each its type and body, read as `CL_GetDemoMessage` does.
fn records(bytes: &[u8]) -> Vec<(u8, Vec<u8>)> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let kind = bytes[at + WORD];
        at += WORD + 1;
        let len = match kind {
            DEM_CMD => USERCMD_BYTES + 3 * WORD,
            DEM_READ => {
                let len = i32::from_le_bytes(bytes[at..at + WORD].try_into().unwrap());
                at += WORD;
                usize::try_from(len).unwrap()
            }
            _ => 2 * WORD,
        };
        out.push((kind, bytes[at..at + len].to_vec()));
        at += len;
    }
    out
}

/// A serverdata of `protocol` for slot 0 naming no game directory, the level "Room".
fn serverdata(protocol: i32) -> Msg {
    let mut msg = Msg::default()
        .byte(SVC_SERVERDATA)
        .long(protocol)
        .long(3)
        .string("qw")
        .byte(0)
        .string("Room");
    for var in 0..10_u8 {
        msg = msg.float(f32::from(var));
    }
    msg
}

/// A client playing `demo` at `pace`.
fn playing(demo: QuakeWorldDemo, pace: DemoPace) -> Client {
    let mut client = Client::quake_world(MissionPacks::Standard, 0, QPORT);
    client.play_quakeworld_demo(demo, pace).unwrap();
    client
}

/// One frame of `frametime` of a playing client.
fn frame(client: &mut Client, frametime: f32) -> Result<Vec<Event>, ParseError> {
    client.frame(frametime, &[], &mut AnyModel, &mut NoRand)
}

// spec QW-26.3: `record` takes one name, and only an active client records
#[test]
fn record_needs_a_name_and_an_active_client() {
    let files = Rc::new(MemoryFiles::default());
    let mut client = signed_on();
    client.set_files(Files::new(files.clone()), "base");
    let events = client.record_quakeworld(&words("record")).unwrap();
    assert_eq!(printed(&events), ["record <demoname>\n"]);
    let events = client.record_quakeworld(&words("record d1")).unwrap();
    assert_eq!(printed(&events), ["You must be connected to record.\n"]);
    assert!(!client.quakeworld_recording());
    assert_eq!(files.file(DEMO), None);
}

// spec QW-26.3: the file is `com_gamedir`'s, `.qwd` added; one that cannot be made says so
#[test]
fn record_says_the_file_it_writes() {
    let files = Rc::new(MemoryFiles::default());
    let mut client = active(&files);
    let events = client.record_quakeworld(&words("record d1")).unwrap();
    assert_eq!(printed(&events), [format!("recording to {DEMO}.\n")]);
    assert!(client.quakeworld_recording());
    assert!(files.file(DEMO).is_some());
}

// spec QW-26.1: each record is its time, its type and its body
// spec QW-26.3: the start is the serverdata with "none in demos" for the CD track and the
// serverinfo, the lists, the baselines and `cmd spawn`, the players, the light styles and
// stats with `skins`, each with its own sequence from 1, then the channel's sequences
#[test]
fn record_writes_the_state_that_brings_a_client_here() {
    let files = Rc::new(MemoryFiles::default());
    let mut client = active(&files);
    client.record_quakeworld(&words("record d1")).unwrap();
    let records = records(&files.file(DEMO).unwrap());
    let (kind, first) = &records[0];
    assert_eq!(*kind, DEM_READ);
    assert_eq!(first[..8], [1, 0, 0, 0, 1, 0, 0, 0], "sequence 1 twice");
    assert_eq!(first[8], SVC_SERVERDATA);
    let seqs: Vec<u8> = records
        .iter()
        .filter(|(kind, _)| *kind == DEM_READ)
        .map(|(_, body)| body[0])
        .collect();
    let expected: Vec<u8> = (1..=u8::try_from(seqs.len()).unwrap()).collect();
    assert_eq!(seqs, expected, "each message its own sequence");
    let text = |body: &[u8]| String::from_utf8_lossy(body).into_owned();
    assert!(
        records
            .iter()
            .any(|(_, b)| text(b).contains("cmd spawn 7 0\n"))
    );
    assert!(records.iter().any(|(_, b)| text(b).contains("skins\n")));
    let (kind, set) = records.last().unwrap();
    assert_eq!(*kind, DEM_SET);
    let outgoing = u32::from_le_bytes(set[..4].try_into().unwrap());
    assert_eq!(outgoing, qw(&client).connection.netchan.outgoing());
    // spec QW-26.6: the recording's model list starts with the world, so it plays over its map
    let demo = QuakeWorldDemo::open(files.file(DEMO).unwrap());
    assert_eq!(demo.map().as_deref(), Some("room"));
}

// spec FTEBI-30.9, FTEBI-30.10: a demo has the lists in parts that a message has room for, and then
// what FTE's server told of late
#[test]
fn a_demo_has_long_lists_in_parts() {
    let files = Rc::new(MemoryFiles::default());
    let mut client = active(&files).on_fteqw_server();
    for n in 0..300 {
        let name = format!("sound/with/a/long/name/{n}.wav");
        client.qw_mut().unwrap().sound_names.push(name);
        let style = format!("abcdefghijklmnopqrstuvwxyz{n}");
        let [low, high] = u16::try_from(100 + n).unwrap().to_le_bytes();
        let told = Msg::default().byte(57).byte(low).byte(0x47).byte(high);
        let sent = packet(&client, told.string(&style));
        client
            .frame(0.0, &[sent], &mut AnyModel, &mut NoRand)
            .unwrap();
    }
    client.record_quakeworld(&words("record d1")).unwrap();
    let bytes = files.file(DEMO).unwrap();
    for (_, body) in records(&bytes) {
        assert!(body.len() <= 1450, "{} bytes", body.len());
    }
    assert!(records(&bytes).len() < 100, "and not one for each name");
    let mut player = Client::quake_world(MissionPacks::Standard, 0, QPORT).on_fteqw_server();
    let demo = QuakeWorldDemo::open(bytes);
    player
        .play_quakeworld_demo(demo, DemoPace::EveryFrame)
        .unwrap();
    while player.quakeworld_demo_playing() {
        frame(&mut player, 0.0).unwrap();
    }
    assert_eq!(qw(&player).sound_names, qw(&client).sound_names);
    assert_eq!(player.lightstyles(), client.lightstyles());
}

// spec QW-26.2: while recording, each packet read is written as it is read, and each command
// sent with the view's angles
#[test]
fn a_recording_takes_each_packet_and_command() {
    let files = Rc::new(MemoryFiles::default());
    let mut client = active(&files);
    client.record_quakeworld(&words("record d1")).unwrap();
    let before = records(&files.file(DEMO).unwrap()).len();
    let msg = Msg::default().byte(SVC_STUFFTEXT).string("echo hi\n");
    let sent = packet(&client, msg);
    client
        .frame(0.0, std::slice::from_ref(&sent), &mut AnyModel, &mut NoRand)
        .unwrap();
    let records = records(&files.file(DEMO).unwrap());
    let new = &records[before..];
    assert_eq!(new[0], (DEM_READ, sent));
    assert!(new.iter().any(|(kind, _)| *kind == DEM_CMD));
}

// spec QW-26.4: `stop` with no recording says so; else the recording ends with an
// out-of-band `svc_disconnect` of "EndOfDemo"
#[test]
fn stop_ends_the_recording_with_end_of_demo() {
    let files = Rc::new(MemoryFiles::default());
    let mut client = active(&files);
    let events = client.stop_quakeworld_recording();
    assert_eq!(printed(&events), ["Not recording a demo.\n"]);
    client.record_quakeworld(&words("record d1")).unwrap();
    let events = client.stop_quakeworld_recording();
    assert_eq!(printed(&events), ["Completed demo\n"]);
    assert!(!client.quakeworld_recording());
    let records = records(&files.file(DEMO).unwrap());
    let mut end = (-1_i32).to_le_bytes().to_vec();
    end.push(SVC_DISCONNECT);
    end.extend(b"EndOfDemo\0");
    assert_eq!(records.last().unwrap(), &(DEM_READ, end));
}

// spec QW-26.4: `rerecord` takes one name; on a connected client its `CL_Disconnect` ends
// the new recording at once, as id's does, and the client connects again
#[test]
fn rerecord_on_a_connected_client_ends_its_own_recording() {
    let files = Rc::new(MemoryFiles::default());
    let mut client = active(&files);
    let events = client.rerecord_quakeworld(&words("rerecord")).unwrap();
    assert_eq!(printed(&events), ["rerecord <demoname>\n"]);
    let events = client.rerecord_quakeworld(&words("rerecord d1")).unwrap();
    assert_eq!(
        printed(&events)[..2],
        [
            format!("recording to {DEMO}.\n"),
            "Completed demo\n".to_owned()
        ]
    );
    assert!(!client.quakeworld_recording());
    assert_eq!(
        records(&files.file(DEMO).unwrap()).len(),
        1,
        "EndOfDemo alone"
    );
    assert_eq!(qw(&client).stage(), Stage::Disconnected);
    assert!(!client.take_sent_out_of_band().is_empty(), "getchallenge");
}

// spec QW-26.4: a disconnected client's `rerecord` keeps its recording for the connection it
// starts
#[test]
fn rerecord_while_disconnected_records_the_next_connection() {
    let files = Rc::new(MemoryFiles::default());
    let mut client = Client::quake_world(MissionPacks::Standard, 0, QPORT);
    client.set_files(Files::new(files), "base");
    client.qw_mut().unwrap().connection.stage = Stage::Disconnected;
    let events = client.rerecord_quakeworld(&words("rerecord d1")).unwrap();
    assert_eq!(
        printed(&events),
        [
            format!("recording to {DEMO}.\n"),
            "Connecting to 127.0.0.1:27500...\n".to_owned()
        ]
    );
    assert!(client.quakeworld_recording());
}

// spec QW-26.5: a demo's packets are read in the server's place, each when its time comes,
// warping while the client is not yet on the server
#[test]
fn a_demo_is_read_in_the_servers_place() {
    let demo = File::default()
        .read(5.0, 1, &serverdata(28))
        .read(
            5.0,
            2,
            &Msg::default().byte(SVC_STUFFTEXT).string("echo a\n"),
        )
        .demo();
    let mut client = playing(demo, DemoPace::Timed);
    assert!(client.quakeworld_demo_playing());
    let events = frame(&mut client, 0.0).unwrap();
    assert!(printed(&events).iter().any(|p| p.contains("Room")));
    assert!(events.contains(&Event::StuffText(b"echo a\n".to_vec())));
    // QW-26.5: a file at its end stops the demo and disconnects the client.
    assert!(!client.quakeworld_demo_playing());
    assert_eq!(qw(&client).stage(), Stage::Disconnected);
}

// spec QW-26.5: a demo may be of protocol 26 to 28, a server only 28
#[test]
fn a_demo_may_be_of_an_older_protocol() {
    let demo = File::default().read(0.0, 1, &serverdata(26)).demo();
    let mut client = playing(demo, DemoPace::Timed);
    let events = frame(&mut client, 0.0).unwrap();
    assert!(printed(&events).iter().any(|p| p.contains("Room")));
    let mut live = Client::quake_world(MissionPacks::Standard, 0, QPORT);
    let bytes = packet(&live, serverdata(26));
    let refused = live.frame(0.0, &[bytes], &mut AnyModel, &mut NoRand);
    assert!(refused.is_err(), "{refused:?}");
}

// spec QW-26.5: a record of another type is a corrupted demo, which stops it; a packet past
// `MAX_MSGLEN` is an error, and one of a negative size stops the demo
#[test]
fn a_corrupted_demo_stops() {
    let demo = File::default().record(0.0, 9, &[]).demo();
    let mut client = playing(demo, DemoPace::Timed);
    let events = frame(&mut client, 0.0).unwrap();
    assert_eq!(printed(&events), ["Corrupted demo.\n"]);
    assert!(!client.quakeworld_demo_playing());
    let demo = File::default()
        .record(0.0, DEM_READ, &i32::MAX.to_le_bytes())
        .demo();
    let mut client = playing(demo, DemoPace::Timed);
    assert!(matches!(
        frame(&mut client, 0.0),
        Err(ParseError::DemoTooLong)
    ));
    // A negative size fails id's `fread`: the demo stops.
    let demo = File::default()
        .record(0.0, DEM_READ, &(-5_i32).to_le_bytes())
        .demo();
    let mut client = playing(demo, DemoPace::Timed);
    assert_eq!(frame(&mut client, 0.0).unwrap(), []);
    assert!(!client.quakeworld_demo_playing());
}

// spec QW-26.5: a packet may have as many bytes as the longest that a server sends, and no more
#[test]
fn a_demo_has_packets_of_the_longest_kind() {
    let plays = |length: usize| {
        let text = "x".repeat(length);
        let text = Msg::default().byte(SVC_STUFFTEXT).string(&text);
        let demo = File::default().read(0.0, 1, &text).demo();
        frame(&mut playing(demo, DemoPace::Timed), 0.0).is_ok()
    };
    // The packet has its two sequences first, and the text a byte on each side of it.
    let longest = MAX_MSGLEN - 8 - 2;
    assert!(plays(longest));
    assert!(!plays(longest + 1));
}

// spec FTENET-6.1: FTE's server sends longer packets, and a demo of them plays
#[test]
fn a_demo_of_ftes_server_has_long_packets() {
    let long = "x".repeat(2000);
    let text = Msg::default()
        .byte(SVC_STUFFTEXT)
        .string(&format!("echo {long}\n"));
    let demo = || File::default().read(0.0, 1, &text).demo();
    let mut client = Client::quake_world(MissionPacks::Standard, 0, QPORT).on_fteqw_server();
    client
        .play_quakeworld_demo(demo(), DemoPace::Timed)
        .unwrap();
    let events = frame(&mut client, 0.0).unwrap();
    assert!(
        matches!(&events[..], [Event::StuffText(text)] if text.len() > 2000),
        "{events:?}"
    );
    let mut of_ids = playing(demo(), DemoPace::Timed);
    assert!(matches!(
        frame(&mut of_ids, 0.0),
        Err(ParseError::DemoTooLong)
    ));
}

// spec QW-26.5: a command record is the frame's command, sent at the record's time, and the
// view's angles, the outgoing sequence one on; a set record sets both sequences
#[test]
fn command_and_set_records_move_the_channel() {
    let mut cmd = vec![0_u8; USERCMD_BYTES];
    cmd[0] = 13;
    let mut body = cmd;
    for angle in [10.0_f32, 20.0, 30.0] {
        body.extend(angle.to_le_bytes());
    }
    let mut set = 40_u32.to_le_bytes().to_vec();
    set.extend(30_u32.to_le_bytes());
    let demo = File::default()
        .record(3.0, DEM_SET, &set)
        .record(3.5, DEM_CMD, &body)
        .demo();
    let mut client = playing(demo, DemoPace::Timed);
    // On the server, past the records' time, so each is read as it is.
    client.qw_mut().unwrap().connection.stage = Stage::OnServer;
    client.qw_mut().unwrap().connection.realtime = 4.0;
    frame(&mut client, 0.0).unwrap();
    assert_eq!(client.player.viewangles, [10.0, 20.0, 30.0]);
    assert_eq!(qw(&client).connection.netchan.outgoing(), 41);
    assert_eq!(qw(&client).connection.netchan.incoming(), 30);
    let sent = qw(&client).frame(40).unwrap();
    assert_eq!(sent.cmd.msec, 13);
    assert!(
        (sent.senttime - 3.5).abs() < 1e-9,
        "the record's time, not the clock's"
    );
}

// spec QW-26.5: at its own pace, on the server, a demo waits for its time: a record more
// than a second ahead pulls the clock to a second behind it, and one ahead waits
#[test]
fn a_timed_demo_waits_for_each_record() {
    let late = || Msg::default().byte(SVC_STUFFTEXT).string("echo late\n");
    let demo = File::default()
        .read(
            0.0,
            1,
            &Msg::default().byte(SVC_STUFFTEXT).string("echo a\n"),
        )
        .read(10.0, 2, &late())
        .read(10.0, 3, &late())
        .demo();
    let mut client = playing(demo, DemoPace::Timed);
    client.qw_mut().unwrap().connection.stage = Stage::OnServer;
    let events = frame(&mut client, 0.0).unwrap();
    assert_eq!(events, [Event::StuffText(b"echo a\n".to_vec())]);
    assert!(
        (qw(&client).connection.realtime - 9.0).abs() < 1e-9,
        "a second behind"
    );
    client.qw_mut().unwrap().connection.realtime = 9.5;
    let events = frame(&mut client, 0.0).unwrap();
    assert!(events.is_empty(), "still ahead");
    client.qw_mut().unwrap().connection.realtime = 10.0;
    let events = frame(&mut client, 0.0).unwrap();
    assert_eq!(events.len(), 2, "both records of the time: {events:?}");
}

// spec QW-26.7: a timedemo reads one frame's records a frame, its clock starting on the first
// frame the client is active
#[test]
fn a_timedemo_reads_a_frame_a_frame_and_starts_its_clock_once() {
    let demo = File::default()
        .read(1.0, 1, &serverdata(28))
        .read(
            2.0,
            2,
            &Msg::default().byte(SVC_STUFFTEXT).string("echo b\n"),
        )
        .read(
            3.0,
            3,
            &Msg::default().byte(SVC_STUFFTEXT).string("echo c\n"),
        )
        .demo();
    let mut client = playing(demo, DemoPace::EveryFrame);
    assert!(client.quakeworld_timedemo());
    let events = frame(&mut client, 0.0).unwrap();
    assert!(!events.contains(&Event::StuffText(b"echo b\n".to_vec())));
    assert!(!client.take_quakeworld_timedemo_start(), "not active");
    client.qw_mut().unwrap().connection.stage = Stage::Active;
    let events = frame(&mut client, 0.0).unwrap();
    assert!(events.contains(&Event::StuffText(b"echo b\n".to_vec())));
    assert!(client.take_quakeworld_timedemo_start());
    assert!(!client.take_quakeworld_timedemo_start(), "once");
}

// spec QW-26.6: a demo's map is its first model list's world, and a level of it is given
// back with the demo from the record of its serverdata
#[test]
fn a_demos_map_is_its_model_lists_world() {
    let models = list(SVC_MODELLIST, 0, &["maps/e1m1.bsp", "progs/player.mdl"], 0);
    let file = File::default().read(
        0.0,
        1,
        &Msg::default().byte(SVC_STUFFTEXT).string("echo x\n"),
    );
    // The serverdata's record starts after the first's.
    let serverdata_at = file.0.len();
    let file = file.read(0.0, 2, &serverdata(28)).read(0.0, 3, &models);
    let demo = file.demo();
    assert_eq!(demo.map().as_deref(), Some("e1m1"));
    assert_eq!(File::default().demo().map(), None);
    let mut client = playing(demo, DemoPace::Timed);
    frame(&mut client, 0.0).unwrap();
    let (map, from) = client.take_quakeworld_demo_level().unwrap();
    assert_eq!(map, "e1m1");
    assert_eq!(from.at, serverdata_at);
    assert_eq!(client.take_quakeworld_demo_level(), None, "once");
}

// spec QW-26.5: stopping playback disconnects the client; a client not playing is left as it
// is
#[test]
fn stopping_playback_disconnects() {
    let demo = File::default().read(0.0, 1, &serverdata(28)).demo();
    let mut client = playing(demo, DemoPace::Timed);
    assert_eq!(qw(&client).stage(), Stage::DemoStart);
    client.stop_playback();
    assert!(!client.quakeworld_demo_playing());
    assert_eq!(qw(&client).stage(), Stage::Disconnected);
    let files = Rc::new(MemoryFiles::default());
    let mut live = active(&files);
    live.stop_playback();
    assert_eq!(qw(&live).stage(), Stage::Active);
}

// spec QW-26.3: `COM_DefaultExtension` adds `.qwd` unless the last part of the path has a
// `.`, its first character not looked at
#[test]
fn the_default_extension_looks_at_the_last_part() {
    assert_eq!(with_default_extension("d1"), "d1.qwd");
    assert_eq!(with_default_extension("d1.dem"), "d1.dem");
    assert_eq!(with_default_extension("a.b/d1"), "a.b/d1.qwd");
    assert_eq!(with_default_extension(".d1"), ".d1.qwd");
    assert_eq!(with_default_extension("x/.d1"), "x/.d1");
    assert_eq!(Client::quakeworld_demo_name("d2"), "d2.qwd");
}

// spec QW-26.3: a static entity's model is the first of the list from 1 of its name, the
// first past the list for none, and 0 past `MAX_MODELS`
#[test]
fn a_static_entitys_model_is_found_by_name() {
    let names: Vec<String> = ["", "maps/a.bsp", "progs/b.mdl", "progs/b.mdl"]
        .map(str::to_owned)
        .to_vec();
    assert_eq!(
        RecordedState::static_model(3, &names),
        2,
        "the first of the name"
    );
    assert_eq!(
        RecordedState::static_model(0, &names),
        4,
        "none: past the list"
    );
    assert_eq!(RecordedState::static_model(9, &names), 4);
    let many = vec![String::new(); 300];
    assert_eq!(RecordedState::static_model(0, &many), 0, "j == MAX_MODELS");
}

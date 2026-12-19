// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::float_cmp,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::panic,
    clippy::too_many_lines,
    reason = "test code: a failed unwrap or index is a failed test; the numbers are the spec's"
)]

use qs_mdl::mdl::{MDL_MAGIC, MDL_VERSION, Mdl};
use qs_sim::Message;
use qs_units::{Axis, Vec3};

mod devstats;

use crate::{
    CLIENT_MAX_DLIGHTS, CLIENT_MAX_EDICTS, CLIENT_MAX_STATIC_ENTITIES, CLIENT_MAX_TEMP_ENTITIES,
    CLIENT_MAX_VISEDICTS, CLIENT_SIGNONS, Client, ClientLimits, Console, ConsoleHold, ConsoleSpeed,
    Contents, Dialect, Drift, DriftRules, Event, Footing, FrameInfo, Hit, IdleSettings,
    LcdSettings, LerpSettings, MissionPacks, ModelIndex, ModelInfo, ModelKind, Models,
    PART_ABSOLUTE_MIN_PARTICLES, PART_RAMP1, PART_RAMP3, ParseError, ParticleType, Particles,
    Random, Reader, RefdefBounds, Scores, ScreenPic, ScreenSettings, SoundEntity, SoundRef, Trail,
    TrailSpacing, ViewGame, ViewInput, ViewSettings, ViewSize, ViewState, WHITE_LIGHT, angledelta,
    flags, gamma_table, stat,
};

/// `rand ()` returning the values given, then 0.
struct Fixed(Vec<i32>);

impl Random for Fixed {
    fn rand(&mut self) -> i32 {
        if self.0.is_empty() {
            0
        } else {
            self.0.remove(0)
        }
    }
}

/// A `rand ()` whose values climb, so each draw differs.
struct Counting(i32);

impl Random for Counting {
    fn rand(&mut self) -> i32 {
        self.0 += 7;
        self.0 & 0x7fff
    }
}

/// The models the tests' maps name: an alias model with two frames (one a group of three
/// poses at 0.2 seconds), a rotating one with random sync, a brush model, a sprite and a
/// rocket.
struct TestModels;

fn alias(flags: i32, random_sync: bool) -> ModelInfo {
    ModelInfo {
        kind: ModelKind::Alias {
            frames: vec![
                FrameInfo {
                    first_pose: 0,
                    poses: 1,
                    interval: 0.0,
                },
                FrameInfo {
                    first_pose: 1,
                    poses: 3,
                    interval: 0.2,
                },
            ],
        },
        flags,
        random_sync,
        nolerp: false,
        crc: 0,
        bounds: (Vec3::ZERO, Vec3::ZERO),
    }
}

impl Models for TestModels {
    fn describe(&mut self, name: &str) -> Option<ModelInfo> {
        match name {
            "maps/test.bsp" | "*1" => Some(ModelInfo::brush()),
            "progs/player.mdl" | "progs/t.mdl" | "progs/bolt.mdl" | "progs/bolt2.mdl"
            | "progs/bolt3.mdl" | "progs/beam.mdl" => Some(alias(0, false)),
            "progs/spin.mdl" => Some(alias(flags::ROTATE, true)),
            "progs/rocket.mdl" => Some(alias(flags::ROCKET, false)),
            "progs/gib.mdl" => Some(alias(flags::GIB, false)),
            "progs/s.spr" => Some(ModelInfo {
                kind: ModelKind::Sprite { frames: 1 },
                flags: 0,
                random_sync: false,
                nolerp: false,
                crc: 0,
                bounds: (Vec3::ZERO, Vec3::ZERO),
            }),
            _ => None,
        }
    }

    fn load(&mut self, _name: &str) -> Option<Vec<u8>> {
        None
    }
}

/// The default model list: the world, the player, a thing, the beams, the spinner, a
/// rocket, a gib and a sprite.
const MODELS: [&str; 11] = [
    "maps/test.bsp",
    "progs/player.mdl",
    "progs/t.mdl",
    "progs/bolt.mdl",
    "progs/bolt2.mdl",
    "progs/bolt3.mdl",
    "progs/beam.mdl",
    "progs/spin.mdl",
    "progs/rocket.mdl",
    "progs/gib.mdl",
    "progs/s.spr",
];
const WORLD: usize = 1;
const PLAYER: usize = 2;
const THING: usize = 3;
const BOLT: usize = 4;
const SPIN: usize = 8;
const ROCKET: usize = 9;
const GIB: usize = 10;

fn msg() -> Message {
    Message::new(65536, qs_sim::Overflow::Fatal)
}

/// A serverinfo message for `models` and `sounds`, maxclients 1, then `svc_setview` 1.
fn serverinfo(models: &[&str], sounds: &[&str]) -> Vec<u8> {
    let mut m = msg();
    m.write_byte(11);
    m.write_long(15);
    m.write_byte(1);
    m.write_byte(0);
    m.write_string(b"The Test");
    for model in models {
        m.write_string(model.as_bytes());
    }
    m.write_byte(0);
    for sound in sounds {
        m.write_string(sound.as_bytes());
    }
    m.write_byte(0);
    m.write_byte(5);
    m.write_short(1);
    m.take()
}

/// `svc_spawnbaseline` for entity `n`.
fn baseline(n: i32, model: i32, origin: [f32; 3], angles: [f32; 3]) -> Vec<u8> {
    let mut m = msg();
    m.write_byte(22);
    m.write_short(n);
    m.write_byte(model);
    m.write_byte(0);
    m.write_byte(0);
    m.write_byte(0);
    for i in 0..3 {
        m.write_coord(origin[i]);
        m.write_angle(angles[i]);
    }
    m.take()
}

/// A datagram: `svc_time`, a minimal client data (health 100), then `updates`.
fn datagram(time: f32, updates: &[Vec<u8>]) -> Vec<u8> {
    let mut m = msg();
    m.write_byte(7);
    m.write_float(time);
    m.write_byte(15);
    m.write_short(1 << 9 | 1 << 14);
    m.write_long(0);
    m.write_byte(0);
    m.write_short(100);
    for _ in 0..5 {
        m.write_byte(0);
    }
    m.write_byte(0);
    for u in updates {
        m.write_bytes(u);
    }
    m.take()
}

/// An entity update of entity `n` with the fields given: the origin and angles under their
/// bits, and the model, frame, effects when `Some`.
fn update(
    n: i32,
    origin: Option<[f32; 3]>,
    angles: Option<[f32; 3]>,
    model: Option<i32>,
    frame: Option<i32>,
    effects: Option<i32>,
    step: bool,
) -> Vec<u8> {
    let mut bits = 0;
    if origin.is_some() {
        bits |= 2 | 4 | 8;
    }
    if angles.is_some() {
        bits |= 1 << 8 | 1 << 4 | 1 << 9;
    }
    if model.is_some() {
        bits |= 1 << 10;
    }
    if frame.is_some() {
        bits |= 1 << 6;
    }
    if effects.is_some() {
        bits |= 1 << 13;
    }
    if step {
        bits |= 1 << 5;
    }
    if n >= 256 {
        bits |= 1 << 14;
    }
    if bits >= 256 {
        bits |= 1;
    }
    let mut m = msg();
    m.write_byte(bits | 128);
    if bits & 1 != 0 {
        m.write_byte(bits >> 8);
    }
    if n >= 256 {
        m.write_short(n);
    } else {
        m.write_byte(n);
    }
    if let Some(model) = model {
        m.write_byte(model);
    }
    if let Some(frame) = frame {
        m.write_byte(frame);
    }
    if let Some(effects) = effects {
        m.write_byte(effects);
    }
    for i in 0..3 {
        if let Some(o) = origin {
            m.write_coord(o[i]);
        }
        if let Some(a) = angles {
            m.write_angle(a[i]);
        }
    }
    m.take()
}

/// A client past the serverinfo, with the default models, no sounds, and baselines for the
/// world, the player (model `PLAYER`) and a thing (model `THING` at (100, 0, 0)).
/// A client connected to a map in the WinQuake mode, whose limits are id's, as the
/// statements of CLIENT-1 to CLIENT-6 state them (CLIENT-8.2).
fn connected() -> Client {
    connected_with(ClientLimits::WINQUAKE)
}

/// A client connected to a map, keeping to `limits`.
fn connected_with(limits: ClientLimits) -> Client {
    let mut client = Client::with_limits(MissionPacks::Standard, limits);
    let mut packets = vec![serverinfo(&MODELS, &["a.wav", "b.wav"])];
    packets.push(baseline(0, WORLD as i32, [0.0; 3], [0.0; 3]));
    packets.push(baseline(1, PLAYER as i32, [0.0; 3], [0.0; 3]));
    packets.push(baseline(2, THING as i32, [100.0, 0.0, 0.0], [0.0; 3]));
    let mut signon = msg();
    signon.write_byte(25);
    signon.write_byte(3);
    packets.push(signon.take());
    client
        .frame(0.0, &packets, &mut TestModels, &mut Fixed(vec![]))
        .unwrap();
    client
}

fn frame(client: &mut Client, frametime: f32, packets: &[Vec<u8>]) -> Vec<Event> {
    client
        .frame(frametime, packets, &mut TestModels, &mut Fixed(vec![]))
        .unwrap()
}

// spec CLIENT-1.4: a message's bytes are read as id reads them: a coordinate is a short
// over 8 and an angle a byte over 256 of a turn; a string ends at its NUL
#[test]
fn the_reader_decodes_the_wire() {
    let mut m = msg();
    m.write_byte(200);
    m.write_short(-300);
    m.write_long(70000);
    m.write_float(1.5);
    m.write_string(b"hi");
    m.write_coord(-0.125);
    m.write_angle(90.0);
    let bytes = m.take();
    let mut r = Reader::new(&bytes);
    assert_eq!(r.byte(), 200);
    assert_eq!(r.short(), -300);
    assert_eq!(r.long(), 70000);
    assert_eq!(r.float(), 1.5);
    assert_eq!(r.string(), b"hi");
    assert_eq!(r.coord(), -0.125);
    assert_eq!(r.angle(), 90.0);
    assert!(r.done());
    assert!(!r.bad());
    assert_eq!(r.byte(), -1, "past the end");
    assert!(r.bad());
    let mut r = Reader::new(&[7, 0]);
    assert_eq!(r.short(), 7);
    assert_eq!(r.char(), -1);
    assert_eq!(r.long(), -1);
    assert_eq!(r.float(), -1.0);
    assert_eq!(
        Reader::new(b"abc").string(),
        b"abc",
        "the end ends a string too"
    );
}

// spec CLIENT-1.1: the serverinfo clears the client, checks the protocol and maxclients,
// reads the level name and the model and sound names, loads every model, and makes the
// world model 1
#[test]
fn the_serverinfo_starts_a_map() {
    let mut client = Client::new(MissionPacks::Standard);
    let events = frame(&mut client, 0.0, &[serverinfo(&MODELS, &["a.wav"])]);
    assert_eq!(client.maxclients(), 1);
    assert_eq!(client.levelname(), b"The Test");
    assert_eq!(client.viewentity(), 1);
    assert_eq!(client.entities()[0].model, 1, "the world");
    assert!(matches!(
        client.model(ModelIndex::new(THING)),
        Some(ModelInfo {
            kind: ModelKind::Alias { .. },
            ..
        })
    ));
    assert!(client.model(ModelIndex::new(0)).is_none());
    assert!(client.model(ModelIndex::new(12)).is_none());
    // The divider and the level's name come first (CLIENT-1.7).
    assert_eq!(
        events[2..],
        [Event::NewMap {
            level: b"The Test".to_vec(),
            models: MODELS.iter().map(|m| (*m).to_owned()).collect(),
            sounds: vec!["a.wav".to_owned()],
        }]
    );
    let mut bad = serverinfo(&MODELS, &[]);
    bad[1] = 14;
    assert_eq!(
        Client::new(MissionPacks::Standard).frame(0.0, &[bad], &mut TestModels, &mut Fixed(vec![])),
        Err(ParseError::Version(14))
    );
    let mut bad = serverinfo(&MODELS, &[]);
    bad[5] = 17;
    assert_eq!(
        Client::new(MissionPacks::Standard).frame(0.0, &[bad], &mut TestModels, &mut Fixed(vec![])),
        Err(ParseError::MaxClients(17))
    );
    assert_eq!(
        Client::new(MissionPacks::Standard).frame(
            0.0,
            &[serverinfo(&["maps/test.bsp", "progs/nope.mdl"], &[])],
            &mut TestModels,
            &mut Fixed(vec![])
        ),
        Err(ParseError::ModelNotFound("progs/nope.mdl".to_owned()))
    );
    assert_eq!(
        ParseError::Version(1).to_string(),
        "Server returned version 1, not 15 or 666 or 999"
    );
}

// spec CLIENT-1.2: a slot past num_entities raises it; MAX_EDICTS is an error
// spec CLIENT-1.3: a baseline sets the slot's model, frame, colormap, skin, origin and
// angles; a static entity is drawn from its baseline, at most 128 of them
#[test]
fn baselines_and_statics() {
    let mut client = connected();
    assert_eq!(client.entities().len(), 3);
    let b = client.entities()[2].baseline;
    assert_eq!(
        (b.modelindex, b.origin),
        (THING, Vec3::new(100.0, 0.0, 0.0))
    );
    frame(
        &mut client,
        0.0,
        &[baseline(9, THING as i32, [1.0; 3], [0.0; 3])],
    );
    assert_eq!(client.entities().len(), 10);
    let error = client.frame(
        0.0,
        &[baseline(CLIENT_MAX_EDICTS as i32, 1, [0.0; 3], [0.0; 3])],
        &mut TestModels,
        &mut Fixed(vec![]),
    );
    assert_eq!(error, Err(ParseError::EntityNumber(600)));
    let mut stat = baseline(0, THING as i32, [5.0, 6.0, 7.0], [0.0, 90.0, 0.0]);
    stat[0] = 20;
    stat.remove(1);
    stat.remove(1);
    frame(&mut client, 0.0, std::slice::from_ref(&stat));
    let s = client.statics()[0];
    assert_eq!(
        (s.model, s.origin, s.angles[1]),
        (THING, Vec3::new(5.0, 6.0, 7.0), 90.0)
    );
    let scene = client.scene();
    assert_eq!(scene.statics.len(), 1);
    assert_eq!(scene.statics[0].origin, Vec3::new(5.0, 6.0, 7.0));
    for _ in 1..CLIENT_MAX_STATIC_ENTITIES {
        frame(&mut client, 0.0, std::slice::from_ref(&stat));
    }
    assert_eq!(
        client.frame(0.0, &[stat], &mut TestModels, &mut Fixed(vec![])),
        Err(ParseError::TooManyStatics)
    );
}

// spec CLIENT-8.1: by default a client keeps QuakeSpasm's limits: past id's 128 static
// entities up to 4096, the next one refused; a map reload keeps the limits
#[test]
fn quakespasm_limits_are_the_default() {
    assert_eq!(ClientLimits::default(), ClientLimits::QUAKESPASM);
    assert_eq!(
        (
            ClientLimits::QUAKESPASM.statics,
            ClientLimits::QUAKESPASM.visedicts,
            ClientLimits::QUAKESPASM.dlights,
            ClientLimits::QUAKESPASM.beams,
            ClientLimits::QUAKESPASM.temp_entities
        ),
        (4096, 4096, 64, 32, 256)
    );
    let mut client = connected_with(ClientLimits::default());
    let mut stat = baseline(0, THING as i32, [5.0, 6.0, 7.0], [0.0, 90.0, 0.0]);
    stat[0] = 20;
    stat.remove(1);
    stat.remove(1);
    for _ in 0..4096 {
        frame(&mut client, 0.0, std::slice::from_ref(&stat));
    }
    assert_eq!(client.statics().len(), 4096);
    assert_eq!(
        client.frame(0.0, &[stat], &mut TestModels, &mut Fixed(vec![])),
        Err(ParseError::TooManyStatics)
    );
    // spec CLIENT-8.2: the WinQuake mode keeps id's
    assert_eq!(ClientLimits::WINQUAKE.statics, CLIENT_MAX_STATIC_ENTITIES);
    assert_eq!(ClientLimits::WINQUAKE.dlights, CLIENT_MAX_DLIGHTS);
}

// spec CLIENT-1.1, CLIENT-1.2, CLIENT-8.2, CLIENT-8.3: a precache list of one entry less than
// the limit, with entry 0, is read and a longer one refused, as an entity numbered at the limit
// is: QuakeSpasm's counts by default, id's when asked for
#[test]
fn what_a_message_names_is_held_to_the_limits() {
    for (limits, counts) in [
        (ClientLimits::QUAKESPASM, [32_000, 4096, 2048]),
        (ClientLimits::WINQUAKE, [600, 256, 256]),
    ] {
        let [edicts, models, sounds] = counts;
        assert_eq!([limits.edicts, limits.models, limits.sounds], counts);
        let read = |models: usize, sounds: usize, entity: usize| {
            let info = serverinfo(&vec![MODELS[0]; models], &vec!["a.wav"; sounds]);
            let entity = baseline(i32::try_from(entity).unwrap(), 1, [0.0; 3], [0.0; 3]);
            Client::with_limits(MissionPacks::Standard, limits)
                .frame(0.0, &[info, entity], &mut TestModels, &mut Fixed(vec![]))
                .map(|_| ())
        };
        assert_eq!(read(models - 1, sounds - 1, edicts - 1), Ok(()));
        assert_eq!(read(models, 1, 1), Err(ParseError::TooManyPrecaches));
        assert_eq!(read(1, sounds, 1), Err(ParseError::TooManyPrecaches));
        assert_eq!(
            read(1, 1, edicts),
            Err(ParseError::EntityNumber(i32::try_from(edicts).unwrap()))
        );
    }
}

// spec CLIENT-8.3: a list past id's 256 warns a developer, and one of 2048 models anyone
#[test]
fn long_precache_lists_warn() {
    let printed = |models: usize, developer: f32| {
        let mut client = Client::new(MissionPacks::Standard);
        client.set_screen_settings(ScreenSettings {
            developer,
            ..ScreenSettings::default()
        });
        let info = serverinfo(&vec![MODELS[0]; models], &["a.wav"; 255]);
        let events = frame(&mut client, 0.0, &[info]);
        let mut warnings = Vec::new();
        for event in events {
            if let Event::Print(text) = event
                && text.starts_with(b"\x02Warning: ")
            {
                warnings.push(String::from_utf8(text[10..].to_vec()).unwrap());
            }
        }
        warnings
    };
    let always = "2048 models exceeds QS limit of 2048 (max = 4096).\n";
    let models = "256 models exceeds standard limit of 256 (max = 4096).\n";
    let sounds = "256 sounds exceeds standard limit of 256 (max = 2048).\n";
    assert_eq!(printed(254, 0.0), Vec::<String>::new());
    assert_eq!(printed(255, 0.0), Vec::<String>::new());
    assert_eq!(printed(254, 1.0), [sounds]);
    assert_eq!(printed(255, 1.0), [models, sounds]);
    assert_eq!(printed(2047, 0.0), [always]);
}

/// A message of `svc_stufftext` strings, then, when `disconnect`, `svc_disconnect`.
fn stuffed(strings: &[&[u8]], disconnect: bool) -> Vec<u8> {
    let mut m = msg();
    for s in strings {
        m.write_byte(9);
        m.write_string(s);
    }
    if disconnect {
        m.write_byte(2);
    }
    m.take()
}

/// The stuffed text among `events`.
fn stuffed_text(events: &[Event]) -> Vec<Vec<u8>> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::StuffText(text) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

// spec CLIENT-1.8: the strings one message stuffs run as one text, so a command stuffed in
// pieces is one line; each line, `;`-separated commands among them, goes on, and a line with no
// word goes nowhere
#[test]
fn stuffed_pieces_run_as_one_text() {
    let mut client = connected();
    let message = stuffed(
        &[b"color ", b"13", b"\n", b"\n", b"alias a b; echo x\n"],
        false,
    );
    let events = frame(&mut client, 0.1, &[message]);
    assert_eq!(
        stuffed_text(&events),
        [
            b"color 13\n".to_vec(),
            b"alias a b\n".to_vec(),
            b" echo x\n".to_vec()
        ]
    );
    let events = frame(&mut client, 0.1, &[stuffed(&[], false)]);
    assert!(stuffed_text(&events).is_empty());
}

// spec CLIENT-1.8: `bf` is the client's own command, which flashes the view (VIEW-4.2) and is
// not handed on; the text a message stuffed before `svc_disconnect` still runs
// spec H2-25.12: Quake's client has no `df` or `wf`, which are handed on
#[test]
fn the_client_runs_its_own_bonus_flash() {
    let mut client = connected();
    assert_eq!(client.scene().blend[3], 0.0, "no shift before");
    let events = frame(
        &mut client,
        0.0,
        &[stuffed(&[b"bf\n", b"df\n", b"impulse 1\n"], true)],
    );
    assert_eq!(
        stuffed_text(&events),
        [b"df\n".to_vec(), b"impulse 1\n".to_vec()]
    );
    assert_eq!(events.last(), Some(&Event::Disconnect));
    assert!(client.scene().blend[3] > 0.0, "the bonus flash shows");
}

// spec CLIENT-1.10: `svc_disconnect` stops every sound before the game ends
// spec CLIENT-1.4: each command of a server message; an unknown one and a short one are
// errors; stuffed text is handed on once the message is read (CLIENT-1.8)
// spec CLIENT-4.2: a static sound's origin, index, volume and attenuation go to the mixer
#[test]
fn every_command_is_read() {
    let mut client = connected();
    let mut m = msg();
    m.write_byte(1); // nop
    m.write_byte(4);
    m.write_long(15); // version
    m.write_byte(8);
    m.write_string(b"printed");
    m.write_byte(26);
    m.write_string(b"centred");
    m.write_byte(9);
    m.write_string(b"cmd\n");
    m.write_byte(10);
    m.write_angle(10.0);
    m.write_angle(20.0);
    m.write_angle(30.0);
    m.write_byte(5);
    m.write_short(2); // setview
    m.write_byte(12);
    m.write_byte(3);
    m.write_string(b"az"); // lightstyle
    m.write_byte(16);
    m.write_short((5 << 3) | 2); // stopsound
    m.write_byte(13);
    m.write_byte(0);
    m.write_string(b"Ranger"); // updatename
    m.write_byte(14);
    m.write_byte(0);
    m.write_short(-2); // updatefrags
    m.write_byte(17);
    m.write_byte(0);
    m.write_byte(0x4d); // updatecolors
    m.write_byte(24);
    m.write_byte(1); // setpause
    m.write_byte(27); // killedmonster
    m.write_byte(28); // foundsecret
    m.write_byte(3);
    m.write_byte(stat::TOTALSECRETS as i32);
    m.write_long(7); // updatestat
    m.write_byte(29);
    m.write_coord(1.0);
    m.write_coord(2.0);
    m.write_coord(3.0);
    m.write_byte(2);
    m.write_byte(128);
    m.write_byte(64); // spawnstaticsound
    m.write_byte(32);
    m.write_byte(4);
    m.write_byte(5); // cdtrack
    m.write_byte(33); // sellscreen
    m.write_byte(30); // intermission
    let events = frame(&mut client, 0.1, &[m.take()]);
    assert_eq!(
        events,
        [
            Event::Print(b"printed".to_vec()),
            Event::CenterPrint(b"centred".to_vec()),
            Event::StopSound {
                entity: SoundEntity::new(5),
                channel: 2
            },
            Event::Pause(true),
            Event::StaticSound {
                origin: Vec3::new(1.0, 2.0, 3.0),
                sound: 2,
                volume: 128,
                attenuation: 64
            },
            Event::CdTrack {
                track: 4,
                loop_track: 5
            },
            Event::SellScreen,
            Event::StuffText(b"cmd\n".to_vec()),
        ]
    );
    assert_eq!(client.viewangles(), [9.84375, 19.6875, 29.53125]);
    assert_eq!(client.viewentity(), 2);
    assert_eq!(client.lightstyles()[3], b"az");
    assert_eq!(client.scores()[0].name, b"Ranger");
    assert_eq!(client.scores()[0].frags, -2);
    assert_eq!(client.scores()[0].colors, 0x4d);
    assert_eq!(
        client.scene().colors[0],
        0x4d,
        "the scene carries each slot's colours"
    );
    assert!(client.paused());
    assert_eq!(client.stats()[stat::MONSTERS], 1);
    assert_eq!(client.stats()[stat::SECRETS], 1);
    assert_eq!(client.stats()[stat::TOTALSECRETS], 7);
    assert_eq!(client.intermission(), 1);
    assert_eq!(
        client.completed_time(),
        0.1,
        "the clock when the message was read"
    );
    let mut finale = msg();
    finale.write_byte(31);
    finale.write_string(b"The End");
    assert_eq!(
        frame(&mut client, 0.0, &[finale.take()]),
        [Event::CenterPrint(b"The End".to_vec())]
    );
    assert_eq!(client.intermission(), 2);
    let mut cutscene = msg();
    cutscene.write_byte(34);
    cutscene.write_string(b"...");
    frame(&mut client, 0.0, &[cutscene.take()]);
    assert_eq!(client.intermission(), 3);
    let mut bye = msg();
    bye.write_byte(2);
    bye.write_byte(99);
    assert_eq!(
        frame(&mut client, 0.0, &[bye.take()]),
        [Event::StopAllSounds, Event::Disconnect],
        "every sound stopped (CLIENT-1.10), and nothing is read after a disconnect"
    );
    let errors: [(Vec<u8>, ParseError); 8] = [
        (vec![99], ParseError::Illegible(99)),
        (vec![4, 14, 0, 0, 0], ParseError::Version(14)),
        (vec![7, 0], ParseError::BadMessage),
        (vec![12, 64, 0], ParseError::LightStyle(64)),
        (vec![13, 1, 0], ParseError::Scoreboard(1)),
        (vec![25, 3], ParseError::Signon(3, 3)),
        (vec![3, 32, 0, 0, 0, 0], ParseError::Stat(32)),
        (vec![23, 14], ParseError::TempEntity(14)),
    ];
    for (bytes, want) in errors {
        let mut client = connected();
        assert_eq!(
            client.frame(
                0.0,
                std::slice::from_ref(&bytes),
                &mut TestModels,
                &mut Fixed(vec![])
            ),
            Err(want.clone()),
            "{bytes:?}"
        );
        assert!(!want.to_string().is_empty());
    }
}

// spec RRE-2.2: svc_localsound's index is a byte, a short under SND_LARGESOUND, and one at or
// past MAX_SOUNDS is the error
// spec RRE-2.3: svc_achievement's string is read and ignored
// spec RRE-2.5: the bound is id's 256, and a negative index is the same error
#[test]
fn the_rereleases_local_sound_and_achievement() {
    let mut client = connected();
    let mut m = msg();
    m.write_byte(52);
    m.write_string(b"ACH_BEAT_E1"); // achievement
    m.write_byte(56);
    m.write_byte(0);
    m.write_byte(255); // localsound
    m.write_byte(56);
    m.write_byte(1 << 4);
    m.write_short(7); // localsound, large
    m.write_byte(56);
    m.write_byte(0x0f);
    m.write_byte(3); // localsound, the other bits ignored
    assert_eq!(
        frame(&mut client, 0.1, &[m.take()]),
        [
            Event::LocalSound(255),
            Event::LocalSound(7),
            Event::LocalSound(3)
        ]
    );
    let errors: [(Vec<u8>, ParseError); 2] = [
        (vec![56, 1 << 4, 0, 1], ParseError::LocalSound(256)),
        (vec![56, 1 << 4, 0xff, 0xff], ParseError::LocalSound(-1)),
    ];
    for (bytes, want) in errors {
        let mut client = connected();
        assert_eq!(
            client.frame(
                0.0,
                std::slice::from_ref(&bytes),
                &mut TestModels,
                &mut Fixed(vec![])
            ),
            Err(want),
            "{bytes:?}"
        );
    }
    assert_eq!(
        ParseError::LocalSound(256).to_string(),
        "CL_ParseLocalSound: 256 > MAX_SOUNDS"
    );
}

// spec CLIENT-1.5: the signon stages climb and the first update after 3 completes them
#[test]
fn the_signon_completes_on_the_first_update() {
    let mut client = Client::new(MissionPacks::Standard);
    frame(&mut client, 0.0, &[serverinfo(&MODELS, &[])]);
    let mut s = msg();
    s.write_byte(25);
    s.write_byte(1);
    assert_eq!(frame(&mut client, 0.0, &[s.take()]), [Event::Signon(1)]);
    assert_eq!(client.signon(), 1);
    let mut s = msg();
    s.write_byte(25);
    s.write_byte(3);
    frame(&mut client, 0.0, &[s.take()]);
    assert_eq!(client.signon(), 3);
    frame(
        &mut client,
        0.0,
        &[datagram(
            1.0,
            &[update(
                1,
                None,
                None,
                Some(PLAYER as i32),
                None,
                None,
                false,
            )],
        )],
    );
    assert_eq!(client.signon(), CLIENT_SIGNONS);
}

// spec CLIENT-2.1: the update's bits, a second byte under U_MOREBITS and a short entity
// under U_LONGENTITY
// spec CLIENT-2.3: each field is read under its bit and taken from the baseline otherwise
// spec CLIENT-1.6: a colormap is a client slot, and one past maxclients is an error
#[test]
fn updates_read_their_bits() {
    let mut client = connected();
    frame(
        &mut client,
        0.0,
        &[datagram(
            1.0,
            &[
                update(2, None, None, None, Some(1), Some(8), false),
                update(
                    300,
                    Some([1.0, 2.0, 3.0]),
                    Some([0.0, 90.0, 0.0]),
                    Some(THING as i32),
                    None,
                    None,
                    false,
                ),
            ],
        )],
    );
    let thing = client.entities()[2];
    assert_eq!(thing.frame, 1);
    assert_eq!(thing.effects, 8);
    assert_eq!(
        thing.msg_origins[0],
        Vec3::new(100.0, 0.0, 0.0),
        "from the baseline"
    );
    assert_eq!(thing.model, THING);
    let far = client.entities()[300];
    assert_eq!(far.msg_origins[0], Vec3::new(1.0, 2.0, 3.0));
    assert_eq!(far.msg_angles[0], [0.0, 90.0, 0.0]);
    assert_eq!(far.model, THING);
    let mut m = msg();
    m.write_byte(128 | 1);
    m.write_byte(1 << 3); // U_COLORMAP in the high byte
    m.write_byte(2);
    m.write_byte(1);
    frame(&mut client, 0.0, &[m.take()]);
    assert_eq!(client.entities()[2].colormap, 1);
    let mut m = msg();
    m.write_byte(128 | 1);
    m.write_byte(1 << 3);
    m.write_byte(2);
    m.write_byte(2);
    assert_eq!(
        client.frame(0.0, &[m.take()], &mut TestModels, &mut Fixed(vec![])),
        Err(ParseError::BadColormap(2))
    );
    let mut m = msg();
    m.write_byte(128 | 1);
    m.write_byte(1 << 2); // U_MODEL
    m.write_byte(2);
    m.write_byte(255);
    assert!(
        client
            .frame(0.0, &[m.take()], &mut TestModels, &mut Fixed(vec![]))
            .is_ok(),
        "model 255 is below MAX_MODELS; it has no info"
    );
}

// spec CLIENT-2.2: a slot whose msgtime is not the previous message's is forced
// spec CLIENT-2.4: a model change draws a random sync base for ST_RAND, 0 otherwise; no
// model forces the update
// spec CLIENT-2.5: U_NOLERP forces the slot and a forced update copies the position
#[test]
fn forced_updates_and_sync_bases() {
    let mut client = connected();
    // A fresh slot's msgtime is 0, as mtime[1] is: id does not force the first update, so
    // the previous position is the zero the slot held.
    let first = datagram(
        1.0,
        &[update(
            2,
            Some([10.0, 0.0, 0.0]),
            None,
            None,
            None,
            None,
            false,
        )],
    );
    frame(&mut client, 1.0, &[first]);
    let thing = client.entities()[2];
    assert_eq!(thing.msg_origins, [Vec3::new(10.0, 0.0, 0.0), Vec3::ZERO]);
    assert_eq!(thing.origin, Vec3::new(10.0, 0.0, 0.0), "at frac 1");
    // Left out of the next message, then back: forced.
    frame(&mut client, 0.1, &[datagram(1.1, &[])]);
    assert_eq!(client.entities()[2].model, 0);
    let back = datagram(
        1.2,
        &[update(
            2,
            Some([20.0, 0.0, 0.0]),
            None,
            Some(THING as i32),
            None,
            None,
            false,
        )],
    );
    frame(&mut client, 0.1, &[back]);
    let thing = client.entities()[2];
    assert_eq!(
        thing.msg_origins,
        [Vec3::new(20.0, 0.0, 0.0); 2],
        "forced: the position is copied"
    );
    assert_eq!(thing.origin, Vec3::new(20.0, 0.0, 0.0));
    assert!(!thing.forcelink, "relinked and cleared");
    let stepped = datagram(
        1.3,
        &[update(
            2,
            Some([30.0, 0.0, 0.0]),
            None,
            None,
            None,
            None,
            true,
        )],
    );
    client
        .frame(0.1, &[stepped], &mut TestModels, &mut Fixed(vec![]))
        .unwrap();
    assert!(client.entities()[2].lerpflags.movestep);
    let spin = datagram(
        1.4,
        &[update(2, None, None, Some(SPIN as i32), None, None, false)],
    );
    client
        .frame(0.1, &[spin], &mut TestModels, &mut Fixed(vec![0x3fff]))
        .unwrap();
    let thing = client.entities()[2];
    assert_eq!(thing.model, SPIN);
    assert!((thing.syncbase - 0.5).abs() < 1e-3, "{}", thing.syncbase);
    let plain = datagram(
        1.5,
        &[update(2, None, None, Some(THING as i32), None, None, false)],
    );
    client
        .frame(0.1, &[plain], &mut TestModels, &mut Fixed(vec![0x3fff]))
        .unwrap();
    assert_eq!(client.entities()[2].syncbase, 0.0);
    let none = datagram(
        1.6,
        &[update(
            2,
            Some([40.0, 0.0, 0.0]),
            None,
            Some(0),
            None,
            None,
            false,
        )],
    );
    frame(&mut client, 0.1, &[none]);
    let thing = client.entities()[2];
    assert_eq!(thing.model, 0);
    assert_eq!(
        thing.msg_origins[1],
        Vec3::new(40.0, 0.0, 0.0),
        "no model forces the update"
    );
}

// spec CLIENT-3.1: the client data's view height, ideal pitch, punch angles and velocity
// under their bits, with defaults
// spec CLIENT-3.2: the items' flash times, the weapon frame, armour, weapon, health, ammo
// and the active weapon, as a bit index for the mission packs
// spec CLIENT-3.3: onground is cleared by every message and set by SU_ONGROUND
#[test]
fn the_client_data_is_read() {
    let mut client = connected();
    let mut m = msg();
    m.write_byte(15);
    m.write_short(1 | 2 | 4 | 64 | 512 | 1024 | 2048 | 4096 | 8192 | 16384);
    m.write_byte(30); // viewheight
    m.write_byte(-5_i32 & 255); // idealpitch
    m.write_byte(3); // punch x
    m.write_byte(-2_i32 & 255); // velocity y / 16
    m.write_long(5 | 32);
    m.write_byte(4); // weaponframe
    m.write_byte(50); // armor
    m.write_byte(PLAYER as i32); // weapon model
    m.write_short(77);
    m.write_byte(9);
    for i in 1..=4 {
        m.write_byte(i);
    }
    m.write_byte(3);
    let bytes = m.take();
    frame(&mut client, 0.25, std::slice::from_ref(&bytes));
    assert_eq!(client.idealpitch(), -5.0);
    assert!(client.onground() == Footing::OnGround && client.inwater());
    assert_eq!(client.items(), 5 | 32);
    assert_eq!(client.item_gettime()[0], 0.25);
    assert_eq!(client.item_gettime()[5], 0.25);
    assert_eq!(client.item_gettime()[1], 0.0);
    let s = client.stats();
    assert_eq!(s[stat::WEAPONFRAME], 4);
    assert_eq!(s[stat::ARMOR], 50);
    assert_eq!(s[stat::WEAPON], PLAYER as i32);
    assert_eq!(s[stat::HEALTH], 77);
    assert_eq!(s[stat::AMMO], 9);
    assert_eq!(&s[stat::SHELLS..=stat::CELLS], [1, 2, 3, 4]);
    assert_eq!(s[stat::ACTIVEWEAPON], 3);
    let view = client.scene().view;
    assert_eq!(
        view.origin[Axis::Z],
        30.0,
        "the view height, no bob at rest, the nudge bounded at 30 above the origin"
    );
    frame(&mut client, 0.1, &[datagram(1.0, &[])]);
    assert_eq!(
        client.onground(),
        Footing::InAir,
        "cleared by the next message"
    );
    assert_eq!(client.idealpitch(), 0.0);
    assert_eq!(client.stats()[stat::ARMOR], 0);
    for game in [
        MissionPacks::Hipnotic,
        MissionPacks::Rogue,
        MissionPacks::HipnoticRogue,
    ] {
        let mut pack = Client::new(game);
        frame(&mut pack, 0.0, &[serverinfo(&MODELS, &[])]);
        frame(&mut pack, 0.0, std::slice::from_ref(&bytes));
        assert_eq!(pack.stats()[stat::ACTIVEWEAPON], 8, "1 << byte in {game:?}");
    }
}

// spec CLIENT-4.1: a sound's flags, volume, attenuation, entity and channel, index and
// origin; an entity past MAX_EDICTS is an error
#[test]
fn sounds_are_read() {
    let mut client = connected();
    let mut m = msg();
    m.write_byte(6);
    m.write_byte(3);
    m.write_byte(128);
    m.write_byte(128);
    m.write_short((7 << 3) | 5);
    m.write_byte(2);
    m.write_coord(1.0);
    m.write_coord(2.0);
    m.write_coord(3.0);
    m.write_byte(6);
    m.write_byte(0);
    m.write_short(2 << 3);
    m.write_byte(1);
    m.write_coord(0.0);
    m.write_coord(0.0);
    m.write_coord(0.0);
    let events = frame(&mut client, 0.0, &[m.take()]);
    let Event::Sound(first) = &events[0] else {
        panic!("{events:?}");
    };
    assert_eq!((first.entity, first.channel), (SoundEntity::new(7), 5));
    assert_eq!(first.sound, SoundRef::Index(2));
    assert_eq!(first.origin, Vec3::new(1.0, 2.0, 3.0));
    assert!((first.volume - 128.0 / 255.0).abs() < 1e-6);
    assert_eq!(first.attenuation, 2.0);
    let Event::Sound(second) = &events[1] else {
        panic!("{events:?}");
    };
    assert_eq!((second.volume, second.attenuation), (1.0, 1.0));
    assert_eq!(second.sound, SoundRef::Index(1));
    let mut m = msg();
    m.write_byte(6);
    m.write_byte(0);
    m.write_short(601 << 3);
    assert_eq!(
        client.frame(0.0, &[m.take()], &mut TestModels, &mut Fixed(vec![])),
        Err(ParseError::SoundEntity(601))
    );
}

// spec CLIENT-5.1: each frame the clock advances by frametime before the messages are read
// spec CLIENT-5.2: the lerp fraction between the two latest message times, a gap over 0.1
// treated as 0.1, the fraction clamped and the clock pulled in past 1 percent
// spec CLIENT-5.3: the velocity is interpolated and bobjrotate is 100 degrees a second
#[test]
fn the_clock_and_the_lerp_fraction() {
    let mut client = connected();
    frame(&mut client, 0.5, &[datagram(1.0, &[])]);
    assert_eq!(
        client.time(),
        0.9,
        "the gap from 0 to 1.0 counts as 0.1, and the clock more than 1 percent behind snaps to it"
    );
    frame(
        &mut client,
        0.05,
        &[datagram(
            1.1,
            &[update(
                2,
                Some([110.0, 0.0, 0.0]),
                None,
                None,
                None,
                None,
                false,
            )],
        )],
    );
    assert_eq!(
        client.time(),
        1.0,
        "0.95 is behind 1.0 by more than 1 percent"
    );
    frame(
        &mut client,
        0.05,
        &[datagram(
            1.2,
            &[update(
                2,
                Some([120.0, 0.0, 0.0]),
                None,
                None,
                None,
                None,
                false,
            )],
        )],
    );
    // frac = (1.1 - 1.1) / 0.1 = 0: the thing is drawn at the previous message's spot.
    assert_eq!(client.entities()[2].origin, Vec3::new(110.0, 0.0, 0.0));
    frame(&mut client, 0.05, &[]);
    assert!(
        (client.entities()[2].origin[Axis::X] - 115.0).abs() < 1e-3,
        "{:?}",
        client.entities()[2].origin
    );
    frame(&mut client, 0.5, &[]);
    assert_eq!(
        client.time(),
        1.2,
        "past the latest message by more than 1 percent, the clock snaps to it"
    );
    assert_eq!(client.entities()[2].origin, Vec3::new(120.0, 0.0, 0.0));
    // A gap of 0.5 between messages counts as 0.1.
    frame(
        &mut client,
        0.0,
        &[datagram(
            1.7,
            &[update(
                2,
                Some([130.0, 0.0, 0.0]),
                None,
                None,
                None,
                None,
                false,
            )],
        )],
    );
    assert_eq!(client.message_time(), 1.7);
    assert_eq!(
        client.time(),
        1.6,
        "below the earlier message by more than 1 percent: the clock snaps to mtime[1]"
    );
    assert_eq!(client.entities()[2].origin, Vec3::new(120.0, 0.0, 0.0));
    let spin = datagram(
        1.8,
        &[update(2, None, None, Some(SPIN as i32), None, None, false)],
    );
    frame(&mut client, 0.1, &[spin]);
    frame(
        &mut client,
        0.1,
        &[datagram(
            1.9,
            &[update(2, None, None, Some(SPIN as i32), None, None, false)],
        )],
    );
    let yaw = client.entities()[2].angles[1];
    assert!(
        (yaw - 180.0).abs() < 0.1,
        "bobjrotate at 1.8 seconds, the clock: {yaw}"
    );
}

// spec CLIENT-5.4: a slot not in the latest message loses its model; a forced slot takes
// its latest position; a move over 100 units is a teleport drawn at the new spot; angles
// are interpolated the short way round
// spec CLIENT-5.6: the view entity is not drawn, every other slot joins the visible list
#[test]
fn relinking_interpolates_and_drops() {
    let mut client = connected();
    frame(
        &mut client,
        1.0,
        &[datagram(
            1.0,
            &[
                update(
                    1,
                    Some([0.0; 3]),
                    None,
                    Some(PLAYER as i32),
                    None,
                    None,
                    false,
                ),
                update(
                    2,
                    Some([0.0; 3]),
                    Some([0.0, 350.0, 0.0]),
                    None,
                    None,
                    None,
                    false,
                ),
            ],
        )],
    );
    frame(
        &mut client,
        0.05,
        &[datagram(
            1.1,
            &[
                update(
                    1,
                    Some([0.0; 3]),
                    None,
                    Some(PLAYER as i32),
                    None,
                    None,
                    false,
                ),
                update(
                    2,
                    Some([0.0, 10.0, 0.0]),
                    Some([0.0, 10.0, 0.0]),
                    None,
                    None,
                    None,
                    false,
                ),
            ],
        )],
    );
    assert_eq!(client.time(), 1.05);
    let thing = client.entities()[2];
    assert!((thing.origin[Axis::Y] - 5.0).abs() < 1e-3);
    assert!(
        (thing.angles[1] + 0.703).abs() < 0.01,
        "halfway from -11.25 to 9.84 the short way: {}",
        thing.angles[1]
    );
    let scene = client.scene();
    assert_eq!(
        scene.entities.len(),
        1,
        "the player, the view entity, is not drawn"
    );
    assert_eq!(scene.entities[0].model.get(), THING);
    frame(
        &mut client,
        0.05,
        &[datagram(
            1.2,
            &[
                update(
                    1,
                    Some([0.0; 3]),
                    None,
                    Some(PLAYER as i32),
                    None,
                    None,
                    false,
                ),
                update(2, Some([0.0, 500.0, 0.0]), None, None, None, None, false),
            ],
        )],
    );
    frame(&mut client, 0.05, &[]);
    assert_eq!(
        client.entities()[2].origin,
        Vec3::new(0.0, 500.0, 0.0),
        "a teleport is not interpolated"
    );
    frame(
        &mut client,
        0.0,
        &[datagram(
            1.3,
            &[update(
                1,
                Some([0.0; 3]),
                None,
                Some(PLAYER as i32),
                None,
                None,
                false,
            )],
        )],
    );
    assert_eq!(client.entities()[2].model, 0, "not in the latest message");
    assert!(client.scene().entities.is_empty());
}

// spec CLIENT-5.8: the rerelease's quad and pentagram lights are dim lights in blue and red,
// allocated after the dim light, which every other light is white
#[test]
fn the_rerelease_power_up_lights_are_coloured() {
    let mut client = connected();
    let lit = |slot, effects| {
        update(
            slot,
            Some([0.0; 3]),
            None,
            Some(THING as i32),
            None,
            Some(effects),
            false,
        )
    };
    let packets = [datagram(
        1.0,
        &[lit(2, 16), lit(3, 32), lit(4, 8), lit(5, 8 | 16 | 32)],
    )];
    client
        .frame(1.0, &packets, &mut TestModels, &mut Counting(0))
        .unwrap();
    let mut colors: Vec<[f32; 3]> = client.scene().lights.iter().map(|l| l.color).collect();
    colors.sort_by(|a, b| a.partial_cmp(b).unwrap());
    // Slot 5's three share its key, so its pentagram light, last, remains.
    assert_eq!(
        colors,
        [
            [0.25, 0.25, 1.0],
            [1.0, 0.25, 0.25],
            [1.0, 0.25, 0.25],
            WHITE_LIGHT
        ]
    );
    assert!(
        client
            .scene()
            .lights
            .iter()
            .all(|l| l.radius >= 200.0 && l.radius < 232.0 && l.minlight == 0.0)
    );
}

// spec CLIENT-5.5: EF_ROTATE takes the rotation yaw; EF_BRIGHTFIELD makes the field;
// muzzle flash, bright and dim lights allocate lights keyed by the slot; model flags leave
// trails and a rocket lights
// spec CLIENT-5.7: a keyed light is reused, else a dead one, else light 0; lights decay
#[test]
fn effects_lights_and_trails() {
    let mut client = connected();
    let packets = [datagram(
        1.0,
        &[
            update(
                2,
                Some([0.0; 3]),
                None,
                Some(THING as i32),
                None,
                Some(1 | 2 | 4 | 8),
                false,
            ),
            update(
                3,
                Some([0.0; 3]),
                None,
                Some(ROCKET as i32),
                None,
                None,
                false,
            ),
            update(4, Some([0.0; 3]), None, Some(GIB as i32), None, None, false),
        ],
    )];
    client
        .frame(1.0, &packets, &mut TestModels, &mut Counting(0))
        .unwrap();
    let scene = client.scene();
    // The flash, the bright light and the dim light share the slot's keyed light, so the
    // dim light, last, is what remains; the rocket has its own.
    assert_eq!(scene.lights.len(), 2, "{:?}", scene.lights);
    assert!(
        scene
            .lights
            .iter()
            .any(|l| l.radius > 200.0 && l.radius < 232.0 && l.minlight == 0.0)
    );
    assert_eq!(
        scene.lights.iter().filter(|l| l.radius == 200.0).count(),
        1,
        "the rocket's"
    );
    assert_eq!(
        client.particles().active().len(),
        162,
        "the bright field; the trails have no length yet"
    );
    let packets = [datagram(
        1.1,
        &[
            update(
                3,
                Some([30.0, 0.0, 0.0]),
                None,
                Some(ROCKET as i32),
                None,
                None,
                false,
            ),
            update(
                4,
                Some([0.0, 9.0, 0.0]),
                None,
                Some(GIB as i32),
                None,
                None,
                false,
            ),
        ],
    )];
    client
        .frame(0.1, &packets, &mut TestModels, &mut Counting(0))
        .unwrap();
    let scene = client.scene();
    let fire = client
        .particles()
        .active()
        .iter()
        .filter(|p| p.kind == ParticleType::Fire)
        .count();
    let blood = client
        .particles()
        .active()
        .iter()
        .filter(|p| p.kind == ParticleType::Grav)
        .count();
    assert_eq!(fire, 10, "a rocket trail every 3 units over 30");
    assert_eq!(blood, 3, "a blood trail every 3 units over 9");
    assert!(
        scene.lights.len() <= 2,
        "the short-lived lights died: {:?}",
        scene.lights
    );
    // An explosion's light (key 0) decays by 300 a second.
    let mut te = msg();
    te.write_byte(23);
    te.write_byte(3);
    te.write_coord(0.0);
    te.write_coord(0.0);
    te.write_coord(0.0);
    frame(&mut client, 0.0, &[te.take()]);
    let before = client
        .scene()
        .lights
        .iter()
        .map(|l| l.radius)
        .fold(0.0_f32, f32::max);
    assert_eq!(before, 350.0);
    // The clock only moves with the server's: a tenth later by its message.
    let later = client.message_time() + 0.1;
    frame(&mut client, 0.1, &[datagram(later, &[])]);
    let after = client
        .scene()
        .lights
        .iter()
        .map(|l| l.radius)
        .fold(0.0_f32, f32::max);
    assert!((after - 320.0).abs() < 1e-3, "{after}");
    // Every light taken: the next explosion reuses light 0.
    for _ in 0..CLIENT_MAX_DLIGHTS {
        let mut te = msg();
        te.write_byte(23);
        te.write_byte(3);
        te.write_coord(1.0);
        te.write_coord(0.0);
        te.write_coord(0.0);
        frame(&mut client, 0.0, &[te.take()]);
    }
    assert!(client.scene().lights.len() <= CLIENT_MAX_DLIGHTS);
}

// spec CLIENT-6.1: each temporary entity's particles and sound
// spec CLIENT-6.2: a beam reuses its entity's slot, else a free one; 24 at most
// spec CLIENT-6.3: an unknown type is an error
// spec CLIENT-6.4: temporary entities every 30 units along a live beam, with its pitch and
// yaw and a random roll; one of the view entity starts at it
#[test]
fn temporary_entities_and_beams() {
    let mut client = connected();
    let tent = |kind: i32, extra: &[i32]| {
        let mut m = msg();
        m.write_byte(23);
        m.write_byte(kind);
        m.write_coord(1.0);
        m.write_coord(2.0);
        m.write_coord(3.0);
        for e in extra {
            m.write_byte(*e);
        }
        m.take()
    };
    let cases: [(i32, usize, Option<&str>); 9] = [
        (7, 30, Some("wizard/hit.wav")),
        (8, 20, Some("hknight/hit.wav")),
        (0, 10, Some("weapons/tink1.wav")),
        (1, 20, Some("weapons/tink1.wav")),
        (2, 20, None),
        (3, 1024, Some("weapons/r_exp3.wav")),
        (4, 1024, Some("weapons/r_exp3.wav")),
        (10, 1024, None),
        (11, 8 * 8 * 14, None),
    ];
    for (kind, count, sound) in cases {
        let mut client = connected();
        // The particles draw five values each before the sound draws its own.
        let mut draws = vec![0; count * 5];
        draws.push(1);
        let events = client
            .frame(0.0, &[tent(kind, &[])], &mut TestModels, &mut Fixed(draws))
            .unwrap();
        assert_eq!(client.particles().active().len(), count, "type {kind}");
        match sound {
            Some(name) => {
                let Some(Event::Sound(s)) = events.first() else {
                    panic!("type {kind}: {events:?}");
                };
                assert_eq!(s.sound, SoundRef::Name(name), "type {kind}");
                assert_eq!(
                    (s.entity, s.channel, s.volume, s.attenuation),
                    (SoundEntity::TEMPORARY, 0, 1.0, 1.0)
                );
            }
            None => assert!(events.is_empty(), "type {kind}: {events:?}"),
        }
    }
    // One spike in five ricochets: rand % 5 of 0, then rand & 3 picks the sound.
    let after = |first: i32, second: i32, count: usize| {
        let mut draws = vec![0; count * 5];
        draws.push(first);
        draws.push(second);
        Fixed(draws)
    };
    let events = client
        .frame(0.0, &[tent(0, &[])], &mut TestModels, &mut after(5, 1, 10))
        .unwrap();
    assert!(
        matches!(&events[0], Event::Sound(s) if s.sound == SoundRef::Name("weapons/ric1.wav")),
        "{events:?}"
    );
    let events = client
        .frame(0.0, &[tent(1, &[])], &mut TestModels, &mut after(10, 2, 20))
        .unwrap();
    assert!(matches!(&events[0], Event::Sound(s) if s.sound == SoundRef::Name("weapons/ric2.wav")));
    let events = client
        .frame(0.0, &[tent(1, &[])], &mut TestModels, &mut after(15, 3, 20))
        .unwrap();
    assert!(matches!(&events[0], Event::Sound(s) if s.sound == SoundRef::Name("weapons/ric3.wav")));
    frame(&mut client, 0.0, &[tent(12, &[4, 3])]);
    assert!(
        client
            .particles()
            .active()
            .iter()
            .any(|p| p.color == 4 && p.kind == ParticleType::Blob)
    );
    // A beam from entity 7, 90 units long along x.
    let beam = |ent: i32, kind: i32, end_x: f32| {
        let mut m = msg();
        m.write_byte(23);
        m.write_byte(kind);
        m.write_short(ent);
        m.write_coord(0.0);
        m.write_coord(0.0);
        m.write_coord(0.0);
        m.write_coord(end_x);
        m.write_coord(0.0);
        m.write_coord(0.0);
        m.take()
    };
    let mut client = connected();
    client
        .frame(
            0.0,
            &[beam(7, 5, 90.0)],
            &mut TestModels,
            &mut Fixed(vec![45]),
        )
        .unwrap();
    let scene = client.scene();
    let bolts: Vec<_> = scene
        .entities
        .iter()
        .filter(|e| e.model.get() == BOLT)
        .collect();
    assert_eq!(bolts.len(), 3);
    assert_eq!(bolts[0].origin, Vec3::ZERO);
    assert_eq!(bolts[1].origin, Vec3::new(30.0, 0.0, 0.0));
    assert_eq!(bolts[0].angles, [0.0, 0.0, 45.0]);
    client
        .frame(
            0.0,
            &[beam(7, 5, 30.0)],
            &mut TestModels,
            &mut Fixed(vec![]),
        )
        .unwrap();
    assert_eq!(
        client
            .scene()
            .entities
            .iter()
            .filter(|e| e.model.get() == BOLT)
            .count(),
        1,
        "the same entity's beam is replaced"
    );
    client
        .frame(0.0, &[beam(8, 6, 0.0)], &mut TestModels, &mut Fixed(vec![]))
        .unwrap();
    assert_eq!(
        client
            .scene()
            .entities
            .iter()
            .filter(|e| e.model.get() == BOLT + 1)
            .count(),
        0,
        "a beam of no length places nothing"
    );
    let mut up = msg();
    up.write_byte(23);
    up.write_byte(13);
    up.write_short(9);
    for c in [0.0, 0.0, 0.0, 0.0, 0.0, 60.0] {
        up.write_coord(c);
    }
    frame(&mut client, 0.0, &[up.take()]);
    let beams: Vec<_> = client
        .scene()
        .entities
        .iter()
        .filter(|e| e.model.get() == BOLT + 3)
        .cloned()
        .collect();
    assert_eq!(beams.len(), 2);
    assert_eq!(beams[0].angles[0], 90.0, "straight up");
    let mut down = msg();
    down.write_byte(23);
    down.write_byte(9);
    down.write_short(10);
    for c in [0.0, 0.0, 0.0, 30.0, 30.0, -30.0] {
        down.write_coord(c);
    }
    frame(&mut client, 0.0, &[down.take()]);
    let bolt3 = client
        .scene()
        .entities
        .iter()
        .find(|e| e.model.get() == BOLT + 2)
        .copied()
        .unwrap();
    assert_eq!(bolt3.angles[1], 45.0, "yaw from atan2");
    assert_eq!(
        bolt3.angles[0], 325.0,
        "pitch -35.26 truncated and raised by 360"
    );
    let later = client.message_time() + 0.3;
    frame(&mut client, 0.3, &[datagram(later, &[])]);
    assert!(
        client
            .scene()
            .entities
            .iter()
            .all(|e| e.model.get() < BOLT || e.model.get() > BOLT + 3),
        "every beam ended"
    );
    for i in 0..CLIENT_MAX_TEMP_ENTITIES as i32 + 10 {
        frame(&mut client, 0.0, &[beam(100 + i, 5, 30.0)]);
    }
    assert_eq!(
        client
            .scene()
            .entities
            .iter()
            .filter(|e| e.model.get() == BOLT)
            .count(),
        24,
        "24 beams, one segment each"
    );
    let mut client = connected();
    frame(
        &mut client,
        1.0,
        &[datagram(
            1.0,
            &[update(
                1,
                Some([50.0, 0.0, 0.0]),
                None,
                Some(PLAYER as i32),
                None,
                None,
                false,
            )],
        )],
    );
    frame(&mut client, 0.0, &[beam(1, 5, 80.0)]);
    let bolts: Vec<_> = client
        .scene()
        .entities
        .iter()
        .filter(|e| e.model.get() == BOLT)
        .cloned()
        .collect();
    assert_eq!(
        bolts[0].origin,
        Vec3::new(50.0, 0.0, 0.0),
        "the view entity's beam starts at it"
    );
    assert_eq!(bolts.len(), 1);
    let mut client = connected();
    frame(&mut client, 0.0, &[beam(1, 5, 30.0 * 70.0)]);
    assert_eq!(
        client
            .scene()
            .entities
            .iter()
            .filter(|e| e.model.get() == BOLT)
            .count(),
        CLIENT_MAX_TEMP_ENTITIES
    );
    let _ = CLIENT_MAX_VISEDICTS;
}

// spec CLIENT-7.1: a gap over 0.2 seconds, a model change, a dropped slot or a new one and
// a muzzle flash restart the animation lerp; U_STEP marks a stepping entity
// spec CLIENT-7.3: the pose of a frame group follows the clock; a pose change starts a
// lerp of the frame's interval, 0.1 for a single pose; the blend is clamped; r_lerpmodels 0
// draws the pose alone
#[test]
fn animation_lerps() {
    let mut client = connected();
    frame(
        &mut client,
        0.0,
        &[datagram(
            1.0,
            &[update(2, Some([0.0; 3]), None, None, Some(0), None, false)],
        )],
    );
    let scene = client.scene();
    let poses = scene.entities[0].poses.unwrap();
    assert_eq!(
        (poses.previous, poses.current),
        (0, 0),
        "a new slot restarts the lerp"
    );
    frame(
        &mut client,
        0.05,
        &[datagram(
            1.05,
            &[update(2, Some([0.0; 3]), None, None, Some(1), None, false)],
        )],
    );
    let poses = client.scene().entities[0].poses.unwrap();
    // Frame 1 is a group of 3 poses at 0.2 seconds: at 1.05 its pose is 1 + (int)(1.05 / 0.2) % 3 =
    // 1 + 5 % 3 = 3.
    assert_eq!((poses.previous, poses.current), (0, 3));
    assert!(poses.blend < 0.01, "the lerp just started: {}", poses.blend);
    frame(
        &mut client,
        0.1,
        &[datagram(
            1.15,
            &[update(2, Some([0.0; 3]), None, None, Some(1), None, false)],
        )],
    );
    let poses = client.scene().entities[0].poses.unwrap();
    assert!(
        (poses.blend - 0.5).abs() < 0.01,
        "halfway through 0.2 seconds: {}",
        poses.blend
    );
    // Back to the single frame 0 at 1.19: a lerp of 0.1 seconds from pose 3 to pose 0.
    frame(
        &mut client,
        0.04,
        &[datagram(
            1.19,
            &[update(2, Some([0.0; 3]), None, None, Some(0), None, false)],
        )],
    );
    let poses = client.scene().entities[0].poses.unwrap();
    assert_eq!((poses.previous, poses.current), (3, 0));
    frame(
        &mut client,
        0.1,
        &[datagram(
            1.29,
            &[update(2, Some([0.0; 3]), None, None, Some(0), None, false)],
        )],
    );
    let poses = client.scene().entities[0].poses.unwrap();
    assert_eq!(poses.blend, 1.0);
    assert_eq!(
        (poses.previous, poses.current),
        (0, 0),
        "a finished lerp makes the previous pose the current"
    );
    frame(
        &mut client,
        0.26,
        &[datagram(
            1.55,
            &[update(2, Some([0.0; 3]), None, None, Some(0), None, false)],
        )],
    );
    let poses = client.scene().entities[0].poses.unwrap();
    assert_eq!(
        (poses.previous, poses.current, poses.blend),
        (0, 0, 1.0),
        "a gap over 0.2 restarts"
    );
    frame(
        &mut client,
        0.1,
        &[datagram(
            1.65,
            &[update(
                2,
                Some([0.0; 3]),
                None,
                None,
                Some(0),
                Some(2),
                false,
            )],
        )],
    );
    frame(
        &mut client,
        0.1,
        &[datagram(
            1.75,
            &[update(2, Some([0.0; 3]), None, None, Some(1), None, false)],
        )],
    );
    let poses = client.scene().entities[0].poses.unwrap();
    assert_eq!(
        poses.previous, poses.current,
        "a muzzle flash restarts twice"
    );
    frame(
        &mut client,
        0.1,
        &[datagram(
            1.85,
            &[update(2, Some([0.0; 3]), None, None, Some(0), None, false)],
        )],
    );
    let poses = client.scene().entities[0].poses.unwrap();
    assert_ne!(
        poses.previous, poses.current,
        "the second restart was spent: it lerps again"
    );
    client.set_lerp(LerpSettings {
        models: false,
        moves: true,
    });
    frame(
        &mut client,
        0.05,
        &[datagram(
            1.9,
            &[update(2, Some([0.0; 3]), None, None, Some(1), None, false)],
        )],
    );
    let poses = client.scene().entities[0].poses.unwrap();
    assert_eq!(
        (poses.previous, poses.current, poses.blend),
        (poses.current, poses.current, 1.0)
    );
}

// spec CLIENT-7.2: a stepping entity is relinked at its latest position and moved by its
// own lerp
// spec CLIENT-7.4: the move lerp runs over 0.1 seconds from the previous to the current
// position, angles the short way round; a teleport resets it; r_lerpmove 0 draws the
// position itself
#[test]
fn move_lerps() {
    let mut client = connected();
    frame(
        &mut client,
        0.0,
        &[datagram(
            1.0,
            &[update(
                2,
                Some([0.0; 3]),
                Some([0.0, 350.0, 0.0]),
                None,
                None,
                None,
                true,
            )],
        )],
    );
    frame(
        &mut client,
        0.1,
        &[datagram(
            1.1,
            &[update(
                2,
                Some([10.0, 0.0, 0.0]),
                Some([0.0, 10.0, 0.0]),
                None,
                None,
                None,
                true,
            )],
        )],
    );
    let drawn = client.scene().entities[0];
    assert_eq!(
        client.entities()[2].origin,
        Vec3::new(10.0, 0.0, 0.0),
        "relinked at the latest spot"
    );
    assert!(
        (drawn.origin[Axis::X] - 0.0).abs() < 1e-3,
        "the move lerp just started: {:?}",
        drawn.origin
    );
    frame(&mut client, 0.05, &[]);
    let drawn = client.scene().entities[0];
    assert!(
        (drawn.origin[Axis::X] - 5.0).abs() < 1e-3,
        "{:?}",
        drawn.origin
    );
    // 350 and 10 degrees arrive as -11.25 and 9.84375: halfway is -0.703.
    assert!((drawn.angles[1] + 0.703).abs() < 0.01, "{:?}", drawn.angles);
    frame(&mut client, 0.1, &[]);
    assert_eq!(client.scene().entities[0].origin, Vec3::new(10.0, 0.0, 0.0));
    // A stepping entity's update is always forced, so a teleport of one is lerped over 0.1
    // seconds, as QuakeSpasm does; the reset is for the others.
    frame(
        &mut client,
        0.0,
        &[datagram(
            1.25,
            &[update(
                2,
                Some([500.0, 0.0, 0.0]),
                None,
                None,
                None,
                None,
                true,
            )],
        )],
    );
    assert_eq!(client.scene().entities[0].origin, Vec3::new(10.0, 0.0, 0.0));
    frame(
        &mut client,
        0.1,
        &[datagram(
            1.35,
            &[update(
                2,
                Some([500.0, 0.0, 0.0]),
                None,
                None,
                None,
                None,
                true,
            )],
        )],
    );
    assert_eq!(
        client.scene().entities[0].origin,
        Vec3::new(500.0, 0.0, 0.0)
    );
    // A walking entity that teleports is drawn at its new spot at once.
    frame(
        &mut client,
        0.0,
        &[datagram(
            1.4,
            &[update(2, Some([0.0; 3]), None, None, None, None, false)],
        )],
    );
    frame(
        &mut client,
        0.075,
        &[datagram(
            1.45,
            &[update(
                2,
                Some([1.0, 0.0, 0.0]),
                None,
                None,
                None,
                None,
                false,
            )],
        )],
    );
    let [x, _, _] = client.scene().entities[0].origin.get();
    assert!(
        (x - 0.5).abs() < 1e-5,
        "lerped by the frame's fraction: {x}"
    );
    client.set_lerp(LerpSettings {
        models: true,
        moves: false,
    });
    frame(
        &mut client,
        0.0,
        &[datagram(
            1.5,
            &[update(
                2,
                Some([520.0, 0.0, 0.0]),
                None,
                None,
                None,
                None,
                true,
            )],
        )],
    );
    assert_eq!(
        client.scene().entities[0].origin,
        Vec3::new(520.0, 0.0, 0.0)
    );
}

// spec PART-1.1: the pool holds 2048 particles, at least 512; clearing frees them all
// spec PART-1.2: an effect stops when the pool is empty
// spec PART-2.1: an explosion's 1024 particles, half explode and half explode2, with the
// scatter of (r % 32) - 16 and (r % 512) - 256
// spec PART-2.2: the colour-mapped explosion's 512 blobs cycle the colours
// spec PART-2.3: the blob explosion's colours and lives
// spec PART-2.4: the run effect's count, colour and velocity dir * 15; 1024 is an explosion
// spec PART-2.5: the lava splash's 1024 particles rise at 50 to 113
// spec PART-2.6: the teleport splash's particles leave along their offsets
// spec PART-2.7: a trail's particles by type: fire, smoke, blood, tracers, slight blood,
// voor, one per 3 units (1 past 128)
// spec PART-2.8: the entity field's 162 particles at 64 along each normal plus 16 forward
#[test]
fn every_effect_fills_the_pool_its_way() {
    let mut pool = Particles::new(10);
    assert_eq!(pool.capacity(), PART_ABSOLUTE_MIN_PARTICLES);
    assert_eq!(Particles::default().capacity(), 2048);
    pool.explosion(&mut Counting(0), 1.0, Vec3::ZERO);
    assert_eq!(
        pool.active().len(),
        PART_ABSOLUTE_MIN_PARTICLES,
        "the pool ran out"
    );
    pool.clear();
    assert!(pool.active().is_empty());
    let mut pool = Particles::default();
    let mut rand = Fixed(vec![17, 300, 5, 100, 20, 600]);
    pool.explosion(&mut rand, 1.0, Vec3::new(10.0, 10.0, 10.0));
    let p = pool.active();
    assert_eq!(p.len(), 1024);
    let last = p[p.len() - 1];
    assert_eq!(last.kind, ParticleType::Explode2, "particle 0 is even");
    assert_eq!(last.ramp, 1.0, "17 & 3");
    assert_eq!(last.color, PART_RAMP1[0]);
    // The draws alternate per axis: origin, velocity, origin, velocity, ...
    assert_eq!(
        last.origin,
        Vec3::new(
            10.0 + 300.0 % 32.0 - 16.0,
            10.0 + 100.0 % 32.0 - 16.0,
            10.0 + 600.0 % 32.0 - 16.0
        )
    );
    assert_eq!(
        last.velocity,
        Vec3::new(5.0 - 256.0, 20.0 - 256.0, 0.0 - 256.0)
    );
    assert_eq!(last.die, 6.0);
    assert_eq!(p[p.len() - 2].kind, ParticleType::Explode);
    let mut pool = Particles::default();
    pool.explosion2(&mut Counting(0), 1.0, Vec3::ZERO, 100, 3);
    let p = pool.active();
    assert_eq!(p.len(), 512);
    assert_eq!(p[511].color, 100);
    assert_eq!(p[510].color, 101);
    assert_eq!(p[508].color, 100);
    assert!(
        p.iter()
            .all(|q| q.kind == ParticleType::Blob && (q.die - 1.3).abs() < 1e-6)
    );
    let mut pool = Particles::default();
    pool.blob_explosion(&mut Fixed(vec![8, 5, 0, 0, 0, 0, 0, 0, 7]), 1.0, Vec3::ZERO);
    let p = pool.active();
    assert_eq!(p.len(), 1024);
    assert_eq!(p[1023].kind, ParticleType::Blob2);
    assert_eq!(p[1023].die, 1.0 + 1.0 + 8.0 * 0.05);
    assert_eq!(p[1023].color, 155);
    assert_eq!(p[1022].kind, ParticleType::Blob);
    assert_eq!(p[1022].die, 2.0, "1 + 1 + (7 & 8) * 0.05");
    assert_eq!(p[1022].color, 66, "the draws ran out: 66 + 0");
    let mut pool = Particles::default();
    pool.run_effect(
        &mut Fixed(vec![3, 2, 16, 32, 48]),
        1.0,
        Vec3::ZERO,
        Vec3::new(1.0, 0.0, 0.0),
        73,
        2,
    );
    let p = pool.active();
    assert_eq!(p.len(), 2);
    assert_eq!(p[1].die, 1.3);
    assert_eq!(p[1].color, 72 + 2);
    assert_eq!(p[1].kind, ParticleType::SlowGrav);
    assert_eq!(p[1].origin, Vec3::new(-8.0, -8.0, -8.0));
    assert_eq!(p[1].velocity, Vec3::new(15.0, 0.0, 0.0));
    pool.run_effect(&mut Counting(0), 1.0, Vec3::ZERO, Vec3::ZERO, 0, 1024);
    assert_eq!(pool.active().len(), 1026, "1024 is an explosion");
    let mut pool = Particles::default();
    pool.lava_splash(&mut Fixed(vec![]), 1.0, Vec3::ZERO);
    let p = pool.active();
    assert_eq!(p.len(), 1024);
    assert!(
        p.iter()
            .all(|q| q.color == 224 && q.die == 3.0 && q.kind == ParticleType::SlowGrav)
    );
    let last = p[1023];
    assert_eq!(last.origin, Vec3::new(-128.0, -128.0, 0.0));
    assert!(
        (last.velocity[Axis::Z] - 50.0 * 256.0 / (128.0_f32 * 128.0 * 2.0 + 256.0 * 256.0).sqrt())
            .abs()
            < 0.01
    );
    let mut pool = Particles::default();
    pool.teleport_splash(&mut Fixed(vec![]), 1.0, Vec3::ZERO);
    let p = pool.active();
    assert_eq!(p.len(), 8 * 8 * 14);
    let last = p[p.len() - 1];
    assert_eq!(last.origin, Vec3::new(-16.0, -16.0, -24.0));
    assert_eq!(last.color, 7);
    assert!((last.die - 1.2).abs() < 1e-6);
    let mut pool = Particles::default();
    pool.rocket_trail(
        &mut Fixed(vec![]),
        1.0,
        (Vec3::ZERO, Vec3::new(9.0, 0.0, 0.0)),
        Trail::Rocket,
        TrailSpacing::Normal,
    );
    let p = pool.active();
    assert_eq!(p.len(), 3);
    assert_eq!(p[2].origin, Vec3::new(-3.0, -3.0, -3.0));
    assert_eq!(p[2].color, PART_RAMP3[0]);
    assert_eq!(p[2].kind, ParticleType::Fire);
    assert_eq!(p[1].origin, Vec3::new(1.0 - 3.0, -3.0, -3.0));
    pool.clear();
    pool.rocket_trail(
        &mut Fixed(vec![]),
        1.0,
        (Vec3::ZERO, Vec3::new(3.0, 0.0, 0.0)),
        Trail::Smoke,
        TrailSpacing::Normal,
    );
    assert_eq!(
        pool.active()[0].color,
        PART_RAMP3[2],
        "smoke starts two steps up the ramp"
    );
    pool.clear();
    pool.rocket_trail(
        &mut Fixed(vec![]),
        1.0,
        (Vec3::ZERO, Vec3::new(3.0, 0.0, 0.0)),
        Trail::Blood,
        TrailSpacing::Normal,
    );
    assert_eq!(
        (pool.active()[0].kind, pool.active()[0].color),
        (ParticleType::Grav, 67)
    );
    pool.clear();
    pool.rocket_trail(
        &mut Fixed(vec![]),
        1.0,
        (Vec3::ZERO, Vec3::new(6.0, 0.0, 0.0)),
        Trail::Tracer,
        TrailSpacing::Normal,
    );
    let p = pool.active();
    assert_eq!(p.len(), 2);
    assert_eq!(p[1].die, 1.5);
    assert_eq!(p[1].color, 52);
    assert_eq!(
        p[1].velocity,
        Vec3::new(0.0, -30.0, 0.0),
        "the first tracer, an odd count, turns right"
    );
    assert_eq!(p[0].velocity, Vec3::new(0.0, 30.0, 0.0));
    pool.clear();
    pool.rocket_trail(
        &mut Fixed(vec![]),
        1.0,
        (Vec3::ZERO, Vec3::new(3.0, 0.0, 0.0)),
        Trail::Tracer2,
        TrailSpacing::Normal,
    );
    assert_eq!(pool.active()[0].color, 230);
    pool.clear();
    pool.rocket_trail(
        &mut Fixed(vec![]),
        1.0,
        (Vec3::ZERO, Vec3::new(12.0, 0.0, 0.0)),
        Trail::SlightBlood,
        TrailSpacing::Normal,
    );
    assert_eq!(
        pool.active().len(),
        2,
        "slight blood takes 6 units a particle"
    );
    pool.clear();
    pool.rocket_trail(
        &mut Fixed(vec![]),
        1.0,
        (Vec3::ZERO, Vec3::new(3.0, 0.0, 0.0)),
        Trail::Voor,
        TrailSpacing::Normal,
    );
    assert_eq!((pool.active()[0].color, pool.active()[0].die), (152, 1.3));
    assert_eq!(pool.active()[0].origin, Vec3::new(-8.0, -8.0, -8.0));
    pool.clear();
    pool.rocket_trail(
        &mut Fixed(vec![]),
        1.0,
        (Vec3::ZERO, Vec3::new(3.0, 0.0, 0.0)),
        Trail::Rocket,
        TrailSpacing::Dense,
    );
    assert_eq!(pool.active().len(), 3, "128 and up step by 1");
    pool.clear();
    pool.entity_field(&mut Fixed(vec![]), 0.0, Vec3::new(1.0, 2.0, 3.0));
    let p = pool.active();
    assert_eq!(p.len(), 162);
    assert!(
        p.iter().all(|q| q.color == 0x6f
            && q.kind == ParticleType::Explode
            && q.velocity == Vec3::ZERO)
    );
    let first = p[161];
    assert!(
        (first.origin[Axis::X] - (1.0 + 16.0 + (-0.525731 * 64.0))).abs() < 0.01,
        "{:?}",
        first.origin
    );
}

// spec PART-3.1: the dead are freed; each type moves and recolours: fire climbs its ramp
// and rises, explode falls and speeds up, explode2 slows, blobs, gravity
#[test]
fn particles_move_by_their_type() {
    let mut pool = Particles::default();
    pool.rocket_trail(
        &mut Fixed(vec![]),
        1.0,
        (Vec3::ZERO, Vec3::new(3.0, 0.0, 0.0)),
        Trail::Rocket,
        TrailSpacing::Normal,
    );
    pool.explosion(&mut Fixed(vec![]), 1.0, Vec3::ZERO);
    pool.blob_explosion(&mut Fixed(vec![]), 1.0, Vec3::ZERO);
    pool.update(0.0, 0.0, 800.0);
    let blobs = pool.active().to_vec();
    pool.clear();
    for p in blobs.iter().take(4) {
        pool.rocket_trail(
            &mut Fixed(vec![]),
            1.0,
            (Vec3::ZERO, Vec3::ZERO),
            Trail::Rocket,
            TrailSpacing::Normal,
        );
        let _ = p;
    }
    pool.clear();
    pool.rocket_trail(
        &mut Fixed(vec![]),
        1.0,
        (Vec3::ZERO, Vec3::new(3.0, 0.0, 0.0)),
        Trail::Rocket,
        TrailSpacing::Normal,
    );
    pool.explosion(&mut Fixed(vec![]), 1.0, Vec3::ZERO);
    pool.blob_explosion(&mut Fixed(vec![]), 1.0, Vec3::ZERO);
    pool.clear();
    pool.rocket_trail(
        &mut Fixed(vec![]),
        1.0,
        (Vec3::ZERO, Vec3::new(3.0, 0.0, 0.0)),
        Trail::Rocket,
        TrailSpacing::Normal,
    );
    pool.explosion(&mut Fixed(vec![]), 1.0, Vec3::ZERO);
    pool.explosion2(&mut Fixed(vec![]), 1.0, Vec3::ZERO, 66, 1);
    pool.teleport_splash(&mut Fixed(vec![]), 1.0, Vec3::ZERO);
    let before = pool.active().len();
    pool.update(1.0, 0.1, 800.0);
    assert_eq!(pool.active().len(), before, "nothing dies at its own time");
    let grav = 0.1 * 800.0 * 0.05;
    for p in pool.active() {
        match p.kind {
            ParticleType::Fire => {
                assert_eq!(p.ramp, 0.5);
                assert_eq!(p.color, PART_RAMP3[0]);
                assert_eq!(p.velocity[Axis::Z], grav);
            }
            ParticleType::Explode => {
                assert_eq!(p.ramp, 1.0);
                assert_eq!(p.color, PART_RAMP1[1]);
                assert!((p.velocity[Axis::X] - (-256.0 * 1.4)).abs() < 1e-3);
                assert!((p.velocity[Axis::Z] - (-256.0 * 1.4 - grav)).abs() < 1e-3);
            }
            ParticleType::Explode2 => {
                assert_eq!(p.ramp, 1.5);
                assert!((p.velocity[Axis::X] - (-256.0 * 0.9)).abs() < 1e-3);
            }
            ParticleType::Blob => assert!((p.velocity[Axis::X] - (-256.0 * 1.4)).abs() < 1e-3),
            ParticleType::Blob2 => {
                assert!((p.velocity[Axis::X] - (-256.0 * 0.6)).abs() < 1e-3);
                assert!((p.velocity[Axis::Z] - (-256.0 - grav)).abs() < 1e-3);
            }
            ParticleType::SlowGrav | ParticleType::Grav | ParticleType::Static => {}
        }
    }
    let slow = pool
        .active()
        .iter()
        .find(|p| p.kind == ParticleType::SlowGrav)
        .unwrap();
    assert!(
        slow.velocity[Axis::Z] < 0.0 || slow.origin[Axis::Z] != -24.0,
        "moved and pulled down"
    );
    for _ in 0..20 {
        pool.update(2.0, 0.1, 800.0);
    }
    assert!(
        pool.active().iter().all(|p| p.kind != ParticleType::Fire),
        "the fire ran its ramp and died"
    );
    pool.update(10.0, 0.1, 800.0);
    assert!(pool.active().is_empty(), "everything died by 10 seconds");
}

/// Quake's drift at `time` for a frame of `frametime`, with the command's `forwardmove`.
fn quake_drift(
    time: f32,
    frametime: f32,
    footing: Footing,
    forwardmove: f32,
    idealpitch: f32,
) -> Drift {
    Drift {
        time,
        frametime,
        footing,
        forwardmove,
        rules: DriftRules::Quake { idealpitch },
    }
}

/// `svc_damage`'s bytes and point against the view entity at `origin` turned to `angles`.
fn hit(armor: i32, blood: i32, from: [f32; 3], origin: [f32; 3], angles: [f32; 3]) -> Hit {
    Hit {
        armor,
        blood,
        from: Vec3::from(from),
        origin: Vec3::from(origin),
        angles,
    }
}

// spec AGPLAY-3.3: each `svc_damage` read is counted, one that the armour took all of too,
// and the count is kept with the view
#[test]
fn each_damage_read_is_counted() {
    let mut view = ViewState::default();
    assert_eq!(view.damage_read(), 0);
    let settings = ViewSettings::default();
    let hurt = hit(0, 10, [0.0; 3], [64.0, 0.0, 0.0], [0.0; 3]);
    view.damage(1.0, &hurt, Dialect::Quake, &settings);
    let armour = hit(10, 0, [0.0; 3], [64.0, 0.0, 0.0], [0.0; 3]);
    view.damage(1.5, &armour, Dialect::Quake, &settings);
    assert_eq!(view.damage_read(), 2);
    assert_eq!(view.clone().damage_read(), 2);
}

// spec VIEW-1.1: the roll is the sideways speed over 200 times 2 degrees, capped at 2
// spec VIEW-1.2: the bob follows the cycle and the speed, between -7 and 4
#[test]
fn roll_and_bob() {
    assert_eq!(
        ViewSettings::default().calc_roll([0.0; 3], Vec3::new(0.0, -100.0, 0.0)),
        1.0,
        "half the roll speed to the right"
    );
    assert_eq!(
        ViewSettings::default().calc_roll([0.0; 3], Vec3::new(0.0, 400.0, 0.0)),
        -2.0,
        "capped, to the left"
    );
    assert_eq!(ViewSettings::default().calc_roll([0.0; 3], Vec3::ZERO), 0.0);
    assert_eq!(ViewSettings::default().calc_bob(0.0, Vec3::ZERO), 0.0);
    // At speed 320 the bob is 6.4 * 0.3 + 6.4 * 0.7 * sin (cycle): at cycle 0 that is 1.92.
    assert!(
        (ViewSettings::default().calc_bob(0.0, Vec3::new(320.0, 0.0, 0.0)) - 1.92).abs() < 1e-3
    );
    // A quarter into the cycle, sin (pi / 2) = 1: 6.4, capped at 4.
    assert_eq!(
        ViewSettings::default().calc_bob(0.15, Vec3::new(320.0, 0.0, 0.0)),
        4.0
    );
    // Three quarters in: sin (3 pi / 2) = -1: 1.92 - 4.48 = -2.56.
    assert!(
        (ViewSettings::default().calc_bob(0.45, Vec3::new(320.0, 0.0, 0.0)) + 2.56).abs() < 1e-3
    );
    assert!(
        ViewSettings::default().calc_bob(0.45, Vec3::new(2000.0, 0.0, 0.0)) == -7.0,
        "floored at -7"
    );
}

// spec VIEW-2.1: the drift starts with the centre speed unless the drift was stopped this
// very time; stopping records the time
// spec VIEW-2.2: not on the ground nothing drifts; with nodrift, running forward long
// enough starts the drift
// spec VIEW-2.4: a new client drifts from the start, `cl` cleared to 0
// spec VIEW-2.3: the pitch moves toward the ideal, faster each frame, landing exactly
#[test]
fn pitch_drift() {
    let mut view = ViewState::default();
    let mut angles = [20.0, 0.0, 0.0];
    view.drift_pitch(
        &quake_drift(1.0, 0.1, Footing::OnGround, 0.0, 0.0),
        &mut angles,
        &ViewSettings::default(),
    );
    assert_eq!(angles[0], 20.0, "the velocity starts at 0");
    view.drift_pitch(
        &quake_drift(1.0, 0.01, Footing::OnGround, 0.0, 0.0),
        &mut angles,
        &ViewSettings::default(),
    );
    assert!(
        (angles[0] - 19.5).abs() < 1e-4,
        "drifting from the start, 0.01 * 50: {}",
        angles[0]
    );
    view.stop_pitch_drift(0.5);
    let mut angles = [20.0, 0.0, 0.0];
    view.drift_pitch(
        &quake_drift(1.0, 0.1, Footing::OnGround, 0.0, 0.0),
        &mut angles,
        &ViewSettings::default(),
    );
    assert_eq!(angles[0], 20.0, "nodrift once stopped");
    view.drift_pitch(
        &quake_drift(1.0, 0.1, Footing::OnGround, 200.0, 0.0),
        &mut angles,
        &ViewSettings::default(),
    );
    assert!(view.nodrift, "0.1 of running is short of 0.15");
    view.drift_pitch(
        &quake_drift(1.0, 0.1, Footing::OnGround, 200.0, 0.0),
        &mut angles,
        &ViewSettings::default(),
    );
    assert!(
        !view.nodrift,
        "0.2 of running is past 0.15: the drift starts"
    );
    assert_eq!(angles[0], 20.0, "nothing moves the frame it starts");
    view.drift_pitch(
        &quake_drift(1.0, 0.01, Footing::OnGround, 0.0, 0.0),
        &mut angles,
        &ViewSettings::default(),
    );
    assert!(
        (angles[0] - 15.0).abs() < 1e-3,
        "move 0.01 * 500: {}",
        angles[0]
    );
    view.drift_pitch(
        &quake_drift(1.0, 0.01, Footing::OnGround, 0.0, 0.0),
        &mut angles,
        &ViewSettings::default(),
    );
    assert!(
        (angles[0] - 9.95).abs() < 1e-3,
        "the velocity grew by 5 to 505: {}",
        angles[0]
    );
    view.drift_pitch(
        &quake_drift(1.0, 0.01, Footing::OnGround, 0.0, 0.0),
        &mut angles,
        &ViewSettings::default(),
    );
    assert!((angles[0] - 4.85).abs() < 1e-3, "{}", angles[0]);
    view.drift_pitch(
        &quake_drift(1.0, 0.01, Footing::OnGround, 0.0, 0.0),
        &mut angles,
        &ViewSettings::default(),
    );
    assert_eq!(
        angles[0], 0.0,
        "5.15 would overshoot: it lands on the ideal"
    );
    view.drift_pitch(
        &quake_drift(1.0, 0.01, Footing::OnGround, 0.0, 0.0),
        &mut angles,
        &ViewSettings::default(),
    );
    assert_eq!(angles[0], 0.0);
    let mut angles = [-10.0, 0.0, 0.0];
    view.drift_pitch(
        &quake_drift(1.0, 0.01, Footing::OnGround, 0.0, 0.0),
        &mut angles,
        &ViewSettings::default(),
    );
    assert_eq!(angles[0], -10.0, "the velocity starts from 0 again");
    view.drift_pitch(
        &quake_drift(1.0, 0.01, Footing::OnGround, 0.0, 0.0),
        &mut angles,
        &ViewSettings::default(),
    );
    assert!(
        angles[0] > -10.0 && angles[0] <= 0.0,
        "upward too: {}",
        angles[0]
    );
    view.drift_pitch(
        &quake_drift(1.0, 0.1, Footing::InAir, 0.0, 0.0),
        &mut angles,
        &ViewSettings::default(),
    );
    let held = angles[0];
    view.drift_pitch(
        &quake_drift(1.0, 0.1, Footing::InAir, 0.0, 0.0),
        &mut angles,
        &ViewSettings::default(),
    );
    assert_eq!(angles[0], held, "not on the ground");
    view.stop_pitch_drift(5.0);
    assert!(view.nodrift);
    view.start_pitch_drift(5.0, &ViewSettings::default());
    assert!(view.nodrift, "stopped at this very time");
    view.start_pitch_drift(5.1, &ViewSettings::default());
    assert!(!view.nodrift);
    let mut angles = [0.0; 3];
    view.drift_pitch(
        &quake_drift(1.0, 0.1, Footing::OnGround, 0.0, 0.0),
        &mut angles,
        &ViewSettings::default(),
    );
    assert_eq!(angles[0], 0.0, "no delta");
}

// spec VIEW-3.1: the eye is the origin plus the view height and the bob, nudged by 1/32
// spec VIEW-3.2: the movement roll, the damage kick while it lasts, and the dead roll
// spec VIEW-3.3: the idle sway, 0 by default
// spec VIEW-3.4: the offsets along the entity's axes, bounded about the origin
// spec VIEW-3.5: the weapon's angles follow the view, with the gun lag swinging back at 20
// degrees a second
// spec VIEW-3.6: the weapon sits at the view height, bobbing, lifted by the view size
// spec VIEW-3.7: a step up is smoothed at 80 units a second, at most 12 behind
// spec VIEW-3.8: the intermission looks from the entity with the idle sway at 1
// spec VIEW-3.9: no view before the map's entities arrive
#[test]
fn the_eye_and_the_weapon() {
    let mut view = ViewState::default();
    let settings = ViewSettings::default();
    let still = ViewInput {
        time: 1.0,
        frametime: 0.1,
        steptime: 0.1,
        origin: Vec3::new(10.0, 20.0, 30.0),
        entity_angles: [0.0, 0.0, 0.0],
        viewangles: [5.0, 90.0, 0.0],
        velocity: Vec3::ZERO,
        viewheight: 22.0,
        punchangle: [0.0, 0.0, 1.0],
        onground: Footing::OnGround,
        body: Body::Alive,
        intermission: false,
        weapon: (3, 2),
        game: ViewGame::Quake,
    };
    // The first frame on the ground starts the step smoothing from oldz 0, as id's static
    // does: prime it in the air.
    view.render(
        &ViewInput {
            onground: Footing::InAir,
            ..still
        },
        &settings,
    );
    let r = view.render(&still, &settings);
    assert_eq!(
        r.origin,
        Vec3::new(10.0 + 1.0 / 32.0, 20.0 + 1.0 / 32.0, 52.0 + 1.0 / 32.0)
    );
    assert_eq!(r.angles, [5.0, 90.0, 1.0], "the punch angle added");
    assert_eq!(r.entity_angles, [-5.0, 90.0, 0.0]);
    assert_eq!(r.weapon.model.get(), 3);
    assert_eq!(r.weapon.frame, 2);
    assert_eq!(
        r.weapon.origin,
        Vec3::new(10.0, 20.0, 52.0 + 2.0),
        "lifted 2 at view size 100"
    );
    assert_eq!(r.weapon.angles, [-5.0, 90.0, 0.0]);
    let moving = ViewInput {
        velocity: Vec3::new(0.0, -100.0, 0.0),
        ..still
    };
    let r = view.render(&moving, &settings);
    assert!(
        (r.angles[2] - 1.0).abs() < 1e-3,
        "rolling right at half the roll speed, 100 along -y, the right of yaw 90: {}",
        r.angles[2]
    );
    let dead = ViewInput {
        body: Body::Dead,
        ..still
    };
    assert_eq!(
        view.render(&dead, &settings).angles[2],
        81.0,
        "the dead roll, then the punch"
    );
    // A damage kick from straight ahead pitches the view by 0.6 * 10 at its start.
    view.damage(
        1.0,
        &hit(
            0,
            5,
            [100.0, 20.0, 30.0],
            still.origin.get(),
            [0.0, 0.0, 0.0],
        ),
        Dialect::Quake,
        &ViewSettings::default(),
    );
    let r = view.render(&still, &settings);
    assert!((r.angles[0] - (5.0 + 6.0)).abs() < 1e-3, "{}", r.angles[0]);
    assert!((view.dmg_time - 0.4).abs() < 1e-6);
    let swayed = ViewSettings {
        idle: IdleSettings {
            scale: 1.0,
            ..settings.idle
        },
        ..settings
    };
    let mut fresh = ViewState::default();
    fresh.render(
        &ViewInput {
            onground: Footing::InAir,
            ..still
        },
        &settings,
    );
    let r = fresh.render(&still, &swayed);
    // `v_iroll_cycle` 0.5 and `v_iroll_level` 0.1 on the roll, `v_ipitch_cycle` 1 and
    // `v_ipitch_level` 0.3 on the pitch, `v_iyaw_cycle` 2 and `v_iyaw_level` 0.3 on the yaw.
    let sway = |cycle: f32, level: f32| cycle.sin() * level;
    assert!(
        (r.angles[2] - (1.0 + sway(0.5, 0.1))).abs() < 1e-5,
        "{}",
        r.angles[2]
    );
    assert!(
        (r.angles[0] - (5.0 + sway(1.0, 0.3))).abs() < 1e-5,
        "{}",
        r.angles[0]
    );
    assert!(
        (r.angles[1] - (90.0 + sway(2.0, 0.3))).abs() < 1e-4,
        "{}",
        r.angles[1]
    );
    let offset = ViewSettings {
        offsets: [100.0, 0.0, 0.0],
        ..settings
    };
    let r = fresh.render(&still, &offset);
    assert_eq!(
        r.origin[Axis::Y],
        20.0 + 14.0,
        "bounded at 14 along the yaw's forward"
    );
    // The weapon lag: a view that turned 30 degrees since the gun last looked swings back.
    let mut lagged = ViewState::default();
    let r = lagged.render(&still, &settings);
    assert_eq!(r.weapon.angles[1], 90.0);
    // Stepping up 10 units: the old z climbs 8 a frame.
    let mut stepping = ViewState::default();
    stepping.render(
        &ViewInput {
            onground: Footing::InAir,
            ..still
        },
        &settings,
    );
    let up = ViewInput {
        origin: Vec3::new(10.0, 20.0, 40.0),
        ..still
    };
    let r = stepping.render(&up, &settings);
    assert!(
        (r.origin[Axis::Z] - (62.0 + 1.0 / 32.0 - 2.0)).abs() < 1e-3,
        "8 of the 10 caught up: {}",
        r.origin[Axis::Z]
    );
    let high = ViewInput {
        origin: Vec3::new(10.0, 20.0, 100.0),
        ..still
    };
    let r = stepping.render(&high, &settings);
    assert!(
        (r.origin[Axis::Z] - (122.0 + 1.0 / 32.0 - 12.0)).abs() < 1e-3,
        "at most 12 behind: {}",
        r.origin[Axis::Z]
    );
    let inter = ViewInput {
        intermission: true,
        entity_angles: [1.0, 2.0, 3.0],
        ..still
    };
    let r = view.render(&inter, &settings);
    assert_eq!(r.origin, still.origin);
    assert_eq!(r.weapon.model.get(), 0);
    // `v_iyaw_cycle` 2 and `v_iyaw_level` 0.3 at `v_idlescale` 1.
    assert!((r.angles[1] - (2.0 + (2.0_f32).sin() * 0.3)).abs() < 1e-5);
    let mut client = Client::new(MissionPacks::Standard);
    assert_eq!(client.scene().view.origin, Vec3::ZERO, "no map yet");
}

// spec VIEW-6.8: with lcd_x set the first view turns lcd_yaw left and moves lcd_x along the
// last V_CalcRoll's `right`, the second twice that the other way from it; none at lcd_x 0, an
// intermission keeps `right`, and QuakeWorld has no second view
#[test]
fn lcd_x_gives_two_views() {
    let mut view = ViewState::default();
    let settings = ViewSettings::default();
    let input = ViewInput {
        time: 1.0,
        frametime: 0.1,
        steptime: 0.1,
        origin: Vec3::new(10.0, 20.0, 30.0),
        entity_angles: [0.0; 3],
        viewangles: [5.0, 90.0, 0.0],
        velocity: Vec3::ZERO,
        viewheight: 22.0,
        punchangle: [0.0; 3],
        onground: Footing::InAir,
        body: Body::Alive,
        intermission: false,
        weapon: (0, 0),
        game: ViewGame::Quake,
    };
    let refdef = view.render(&input, &settings);
    let lcd = LcdSettings { x: 2.0, yaw: 3.0 };
    assert_eq!(view.stereo(&refdef, LcdSettings { x: 0.0, yaw: 3.0 }), None);
    // At yaw 90, `right` is +x (and a rounding's worth of y).
    let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5);
    let both = view.stereo(&refdef, lcd).unwrap();
    let [x, y, z] = refdef.origin.get();
    assert!(near(both.even.origin.get(), [x - 2.0, y, z]), "{both:?}");
    assert!(near(both.odd.origin.get(), [x + 2.0, y, z]), "{both:?}");
    assert_eq!(both.even.angles[1], refdef.angles[1] - 3.0);
    assert_eq!(both.odd.angles[1], refdef.angles[1] - 3.0 + 6.0);
    assert_eq!(both.even.angles[0], refdef.angles[0]);
    assert_eq!(both.odd.angles[2], refdef.angles[2]);
    // The intermission looks at yaw 0, where `right` would be -y, but keeps the last one.
    let inter = view.render(
        &ViewInput {
            intermission: true,
            ..input
        },
        &settings,
    );
    let kept = view.stereo(&inter, lcd).unwrap();
    let [x, y, z] = inter.origin.get();
    assert!(near(kept.even.origin.get(), [x - 2.0, y, z]), "{kept:?}");
    // A fresh view has moved no eye yet: `right` is 0.
    let fresh = ViewState::default().stereo(&refdef, lcd).unwrap();
    assert_eq!(fresh.even.origin, refdef.origin);
    // The client's scene: Quake's two views, QuakeWorld's one.
    let lcd_settings = ViewSettings { lcd, ..settings };
    let mut quake = Client::new(MissionPacks::Standard);
    let _bounded = quake.set_view_settings(lcd_settings);
    assert!(quake.scene().stereo.is_some());
    let mut quake_world = Client::quake_world(MissionPacks::Standard, 0, 1000);
    let _bounded = quake_world.set_view_settings(lcd_settings);
    assert_eq!(quake_world.scene().stereo, None);
}

// spec VIEW-4.3: a leaf's contents as the shift tells them apart: empty and solid their own,
// lava and slime theirs, water, sky and any other water's
#[test]
fn a_leafs_contents_for_the_shift() {
    for (leaf, seen) in [
        (qs_bsp::BSP_CONTENTS_EMPTY, Contents::Empty),
        (qs_bsp::BSP_CONTENTS_SOLID, Contents::Solid),
        (qs_bsp::BSP_CONTENTS_WATER, Contents::Water),
        (qs_bsp::BSP_CONTENTS_SLIME, Contents::Slime),
        (qs_bsp::BSP_CONTENTS_LAVA, Contents::Lava),
        (qs_bsp::BSP_CONTENTS_SKY, Contents::Water),
        (-9, Contents::Water),
    ] {
        assert_eq!(Contents::of_leaf(leaf), seen, "{leaf}");
    }
}

// spec VIEW-4.1: damage shifts the colour by the blood and armour, at least 10, up to 150
// spec VIEW-4.2: the bonus flash
// spec VIEW-4.3: the contents shift
// spec VIEW-4.4: the powerup shift by the first item set
// spec VIEW-4.5: the damage and bonus percents fade
// spec VIEW-4.6: the blend folds the shifts in order
// spec VIEW-4.7: the gamma table is the identity at 1
#[test]
fn colour_shifts_and_the_blend() {
    let mut view = ViewState::default();
    view.damage(
        1.0,
        &hit(10, 2, [1.0, 0.0, 0.0], [0.0; 3], [0.0; 3]),
        Dialect::Quake,
        &ViewSettings::default(),
    );
    assert_eq!(view.shifts[1].color, [200, 100, 100]);
    assert_eq!(view.shifts[1].percent, 30, "count 6 raised to 10, times 3");
    assert_eq!(view.faceanimtime, 1.2);
    view.damage(
        1.0,
        &hit(2, 3, [1.0, 0.0, 0.0], [0.0; 3], [0.0; 3]),
        Dialect::Quake,
        &ViewSettings::default(),
    );
    assert_eq!(
        view.shifts[1].color,
        [220, 50, 50],
        "some armour, less than the blood"
    );
    view.damage(
        1.0,
        &hit(0, 100, [1.0, 0.0, 0.0], [0.0; 3], [0.0; 3]),
        Dialect::Quake,
        &ViewSettings::default(),
    );
    assert_eq!(view.shifts[1].color, [255, 0, 0]);
    assert_eq!(view.shifts[1].percent, 150, "capped");
    view.bonus_flash();
    assert_eq!(
        (view.shifts[2].color, view.shifts[2].percent),
        ([215, 186, 69], 50)
    );
    view.set_contents(Contents::Lava, Dialect::Quake, &ViewSettings::default());
    assert_eq!(view.shifts[0].percent, 150);
    view.set_contents(Contents::Slime, Dialect::Quake, &ViewSettings::default());
    assert_eq!(view.shifts[0].color, [0, 25, 5]);
    view.set_contents(Contents::Water, Dialect::Quake, &ViewSettings::default());
    assert_eq!(view.shifts[0].percent, 128);
    view.set_contents(Contents::Empty, Dialect::Quake, &ViewSettings::default());
    assert_eq!(view.shifts[0].percent, 0);
    view.powerup_shift(4_194_304 | 2_097_152);
    assert_eq!(
        (view.shifts[3].color, view.shifts[3].percent),
        ([0, 0, 255], 30),
        "quad first"
    );
    view.powerup_shift(2_097_152);
    assert_eq!(view.shifts[3].color, [0, 255, 0]);
    view.powerup_shift(524_288);
    assert_eq!(view.shifts[3].percent, 100);
    view.powerup_shift(1_048_576);
    assert_eq!(view.shifts[3].color, [255, 255, 0]);
    view.powerup_shift(0);
    assert_eq!(view.shifts[3].percent, 0);
    view.fade(0.5);
    assert_eq!(view.shifts[1].percent, 75);
    assert_eq!(view.shifts[2].percent, 0);
    view.fade(1.0);
    assert_eq!(view.shifts[1].percent, 0);
    let mut only = ViewState::default();
    only.bonus_flash();
    let [r, g, b, a] = only.blend(100.0);
    assert!((a - 50.0 / 255.0).abs() < 1e-6);
    assert!(
        (r - 215.0 / 255.0).abs() < 1e-6
            && (g - 186.0 / 255.0).abs() < 1e-6
            && (b - 69.0 / 255.0).abs() < 1e-6
    );
    only.set_contents(Contents::Lava, Dialect::Quake, &ViewSettings::default());
    let [r, _, _, a] = only.blend(100.0);
    // a = 150/255; then the bonus: a = a + 50/255 * (1 - a).
    let a1 = 150.0 / 255.0;
    let want = a1 + 50.0 / 255.0 * (1.0 - a1);
    assert!((a - want).abs() < 1e-6, "{a} {want}");
    assert!(r < 1.0 && r > 215.0 / 255.0 * 0.1);
    assert_eq!(only.blend(0.0), [0.0; 4], "gl_cshiftpercent 0");
    let table = gamma_table(1.0);
    assert!(table.iter().enumerate().all(|(i, &v)| usize::from(v) == i));
    let dark = gamma_table(2.0);
    assert_eq!(dark[0], 0);
    assert_eq!(dark[255], 255);
    assert!(dark[128] < 128);
    assert_eq!(angledelta(270.0), -90.0);
    assert!(
        (angledelta(-10.0) + 10.0).abs() < 0.01,
        "{}",
        angledelta(-10.0)
    );
}

use crate::{
    Anchor, CenterMode, CenterPrint, CenterWrap, HUD_CENTER_LINE_LENGTH, HudInput, HudItem,
    KeyDest, LmpX, Placed, RRE_CENTER_WRAP_COLUMNS, Score, sort_frags,
};

fn hud_input<'a>(
    stats: &'a [i32; 32],
    gettime: &'a [f32; 32],
    scores: &'a [Score],
) -> HudInput<'a> {
    HudInput {
        time: 10.0,
        items: 0,
        item_gettime: gettime,
        stats,
        faceanimtime: 0.0,
        maxclients: 1,
        gametype: 0,
        scores,
        viewentity: 1,
        levelname: b"Test",
        intermission: 0,
        completed_time: 0.0,
        showscores: Scores::Hidden,
        lines: 48,
        game: MissionPacks::Standard,
        teamplay: 0.0,
    }
}

fn pics(items: &[Placed]) -> Vec<(String, i32, i32)> {
    items
        .iter()
        .filter_map(|p| match &p.item {
            HudItem::Pic { name, x, y } | HudItem::BarBack { name, x, y } => {
                Some((name.clone(), *x, *y))
            }
            _ => None,
        })
        .collect()
}

fn chars(items: &[Placed]) -> Vec<(i32, i32, u8)> {
    items
        .iter()
        .filter_map(|p| match &p.item {
            HudItem::Char { x, y, ch } => Some((*x, *y, *ch)),
            _ => None,
        })
        .collect()
}

// spec HUD-1.1: nothing with no lines; the bar alone at 24; the inventory above 24 and the
// frag list with more than one client; the scoreboard with the scores shown or dead
// spec HUD-1.2: the armour number and picture, 666 and the disc when invulnerable, the health
// and ammo numbers, red when low, and the ammo icon by the first ammo item
// spec HUD-1.6: a number keeps its last digits and right-aligns short ones by 24 a digit
#[test]
fn the_status_bar_shows_the_player() {
    let mut stats = [0; 32];
    stats[stat::HEALTH] = 100;
    stats[stat::ARMOR] = 7;
    stats[stat::AMMO] = 1234;
    let gettime = [0.0; 32];
    let scores = [Score {
        name: b"me".to_vec(),
        frags: 0,
        colors: 0,
    }];
    let mut input = hud_input(&stats, &gettime, &scores);
    input.items = 8192 | 256;
    input.lines = 0;
    assert!(input.status_bar(200).is_empty());
    input.lines = 24;
    let bar = input.status_bar(200);
    let p = pics(&bar);
    assert_eq!(p[0], ("sbar".to_owned(), 0, 0));
    assert!(
        p.contains(&("anum_7".to_owned(), 24 + 48, 0)),
        "7 armour, red, right-aligned: {p:?}"
    );
    assert!(p.contains(&("sb_armor1".to_owned(), 0, 0)));
    assert!(p.contains(&("face1".to_owned(), 112, 0)));
    assert!(p.contains(&("num_1".to_owned(), 136, 0)) && p.contains(&("num_0".to_owned(), 160, 0)));
    assert!(p.contains(&("sb_shells".to_owned(), 224, 0)));
    assert!(
        p.contains(&("num_2".to_owned(), 248, 0)) && p.contains(&("num_4".to_owned(), 296, 0)),
        "1234 keeps 234"
    );
    assert!(
        !p.iter().any(|(n, _, _)| n == "ibar"),
        "no inventory at 24 lines"
    );
    assert!(bar.iter().all(|p| p.anchor == Anchor::Bar));
    input.lines = 48;
    input.items = 32768 | 2048 | 1_048_576;
    let mut stats2 = stats;
    stats2[stat::AMMO] = 9;
    stats2[stat::ARMOR] = -5;
    let input2 = HudInput {
        stats: &stats2,
        ..input.clone()
    };
    let p = pics(&input2.status_bar(200));
    assert!(p.iter().any(|(n, _, _)| n == "ibar"));
    assert!(
        p.contains(&("anum_6".to_owned(), 24, 0)) && p.contains(&("disc".to_owned(), 0, 0)),
        "invulnerable: 666 in red"
    );
    assert!(p.contains(&("sb_cells".to_owned(), 224, 0)));
    assert!(
        p.contains(&("anum_9".to_owned(), 248 + 48, 0)),
        "9 ammo is low"
    );
    let input4 = HudInput {
        items: 32768 | 16384,
        ..input2.clone()
    };
    let p = pics(&input4.status_bar(200));
    assert!(
        p.contains(&("sb_armor3".to_owned(), 0, 0)),
        "the armour picture by the first bit set"
    );
    let input3 = HudInput {
        items: 16384,
        ..input2.clone()
    };
    let p = pics(&input3.status_bar(200));
    assert!(p.contains(&("sb_armor2".to_owned(), 0, 0)));
    assert!(
        p.contains(&("anum_minus".to_owned(), 24 + 24, 0))
            && p.contains(&("anum_5".to_owned(), 24 + 48, 0)),
        "-5: {p:?}"
    );
    let mut stats3 = stats;
    stats3[stat::HEALTH] = 0;
    let dead = HudInput {
        stats: &stats3,
        ..input.clone()
    };
    let p = pics(&dead.status_bar(200));
    assert!(p.contains(&("scorebar".to_owned(), 0, 0)));
    assert!(!p.iter().any(|(n, _, _)| n == "sbar"));
    stats3[stat::HEALTH] = 50;
    let shown = HudInput {
        stats: &stats3,
        showscores: Scores::Shown,
        ..input.clone()
    };
    assert!(
        pics(&shown.status_bar(200))
            .iter()
            .any(|(n, _, _)| n == "scorebar")
    );
}

// spec HUD-1.3: the face by the powerups, else by the health in fifths, the pain face while
// the damage animation runs
#[test]
fn the_face_follows_health_and_powerups() {
    let mut stats = [0; 32];
    let gettime = [0.0; 32];
    let scores = [];
    let mut face = |health: i32, items: i32, pain: bool| {
        stats[stat::HEALTH] = health;
        let mut input = hud_input(&stats, &gettime, &scores);
        input.items = items;
        input.faceanimtime = if pain { 11.0 } else { 0.0 };
        pics(&input.status_bar(200))
            .into_iter()
            .find(|(n, x, _)| n.starts_with("face") && *x == 112)
            .unwrap()
            .0
    };
    assert_eq!(face(100, 0, false), "face1");
    assert_eq!(face(99, 0, false), "face1", "99 / 20 is 4");
    assert_eq!(face(79, 0, false), "face2");
    assert_eq!(face(45, 0, false), "face3");
    assert_eq!(face(1, 0, false), "face5");
    assert_eq!(face(45, 0, true), "face_p3");
    assert_eq!(face(50, 524_288 | 1_048_576, false), "face_inv2");
    assert_eq!(face(50, 4_194_304, false), "face_quad");
    assert_eq!(face(50, 524_288, false), "face_invis");
    assert_eq!(face(50, 1_048_576, false), "face_invul2");
}

// spec HUD-1.4: `flashon` is `(flashon % 5) + 2` with C's remainder, so a clock behind the
// pickup time gives index 0 or 1, the plain or the active weapon's picture
#[test]
fn a_clock_behind_the_pickup_draws_the_plain_or_active_picture() {
    let stats = [0; 32];
    let mut gettime = [0.0; 32];
    gettime[0] = 10.25;
    gettime[1] = 10.125;
    let scores = [];
    let mut input = hud_input(&stats, &gettime, &scores);
    input.items = 1 | 2;
    let p = pics(&input.status_bar(200));
    assert!(
        p.contains(&("inv_shotgun".to_owned(), 0, -16)),
        "-2: index 0 {p:?}"
    );
    assert!(
        p.contains(&("inv2_sshotgun".to_owned(), 24, -16)),
        "-1: index 1 {p:?}"
    );
}

// spec HUD-1.4: each owned weapon's picture, flashing for a second after it is taken and
// highlighted when active; the ammo counts as small yellow digits; the items and sigils
#[test]
fn the_inventory_lists_weapons_ammo_and_items() {
    let mut stats = [0; 32];
    stats[stat::SHELLS] = 25;
    stats[stat::NAILS] = 100;
    stats[stat::CELLS] = 7;
    stats[stat::ACTIVEWEAPON] = 4;
    let mut gettime = [0.0; 32];
    gettime[0] = 10.0;
    gettime[2] = 9.0;
    let scores = [];
    let mut input = hud_input(&stats, &gettime, &scores);
    input.items = 1 | 4 | 64 | (1 << 17) | (1 << 22) | (1 << 28) | (1 << 31);
    let bar = input.status_bar(200);
    let p = pics(&bar);
    assert!(p.contains(&("ibar".to_owned(), 0, -24)));
    assert!(
        p.contains(&("inva1_shotgun".to_owned(), 0, -16)),
        "just taken: frame (0 % 5) + 2: {p:?}"
    );
    assert!(
        p.contains(&("inv2_nailgun".to_owned(), 48, -16)),
        "the active weapon, a second on"
    );
    assert!(p.contains(&("inv_lightng".to_owned(), 144, -16)));
    assert!(!p.iter().any(|(n, _, _)| n.contains("sshotgun")));
    assert!(p.contains(&("sb_key1".to_owned(), 192, -16)));
    assert!(p.contains(&("sb_quad".to_owned(), 192 + 80, -16)));
    assert!(
        p.contains(&("sb_sigil1".to_owned(), 288, -16))
            && p.contains(&("sb_sigil4".to_owned(), 288 + 24, -16))
    );
    let c = chars(&bar);
    // " 25": the 2 at column 2 and the 5 at column 3 of the first group, as characters 20 and 23.
    assert!(c.contains(&((2 * 8 - 2) + 4, -24, 20)), "{c:?}");
    assert!(c.contains(&((3 * 8 - 2) + 4, -24, 23)));
    assert!(
        c.contains(&((7 * 8 - 2) + 4, -24, 19)),
        "100 fills all three"
    );
    assert!(
        !c.iter().any(|&(x, _, _)| x == 8 - 2 + 4),
        "a leading space is not drawn"
    );
    input.time = 10.35;
    let p = pics(&input.status_bar(200));
    assert!(
        p.contains(&("inva4_shotgun".to_owned(), 0, -16)),
        "frame (3 % 5) + 2: {p:?}"
    );
    input.time = 10.72;
    let p = pics(&input.status_bar(200));
    assert!(
        p.contains(&("inva3_shotgun".to_owned(), 0, -16)),
        "frame (7 % 5) + 2"
    );
}

// spec HUD-1.5: up to four clients by frags, colour blocks and the frags, the local one
// bracketed
#[test]
fn the_frag_list_ranks_the_clients() {
    let stats = [0; 32];
    let gettime = [0.0; 32];
    let scores = [
        Score {
            name: b"a".to_vec(),
            frags: 3,
            colors: 0x4d,
        },
        Score {
            name: b"b".to_vec(),
            frags: 7,
            colors: 0,
        },
        Score {
            name: Vec::new(),
            frags: 99,
            colors: 0,
        },
        Score {
            name: b"d".to_vec(),
            frags: 7,
            colors: 0,
        },
    ];
    assert_eq!(
        sort_frags(&scores),
        [1, 3, 0],
        "ties keep slot order; the unnamed is left out"
    );
    let mut input = hud_input(&stats, &gettime, &scores);
    input.maxclients = 4;
    input.viewentity = 1;
    let bar = input.status_bar(400);
    let fills: Vec<_> = bar
        .iter()
        .filter_map(|p| match p.item {
            HudItem::Fill { x, y, w, h, color } => Some((x, y, w, h, color)),
            _ => None,
        })
        .collect();
    assert_eq!(
        fills[0],
        (23 * 8 + 10, -23, 28, 4, 8),
        "b's shirt row 0 plus 8"
    );
    assert_eq!(fills[1], (23 * 8 + 10, -19, 28, 3, 8));
    assert_eq!(fills[4], (31 * 8 + 10, -23, 28, 4, 0x40 + 8), "a's shirt");
    assert_eq!(fills[5].4, 0xd0 + 8, "a's trousers");
    let c = chars(&bar);
    assert!(c.contains(&((24 * 8) + 4, -24, b' ')) && c.contains(&((26 * 8) + 4, -24, b'7')));
    assert!(
        c.contains(&((31 * 8 + 2) + 4, -24, 16)) && c.contains(&((35 * 8 - 4) + 4, -24, 17)),
        "a, the local client, is bracketed: {c:?}"
    );
}

// spec HUD-2.1: the solo scoreboard's monsters, secrets, time and level name
// spec HUD-2.2: the deathmatch overlay: the ranking picture, each named client's blocks,
// frags and name, the local one marked
#[test]
fn the_scoreboards() {
    let mut stats = [0; 32];
    stats[stat::MONSTERS] = 3;
    stats[stat::TOTALMONSTERS] = 10;
    stats[stat::SECRETS] = 1;
    stats[stat::TOTALSECRETS] = 2;
    let gettime = [0.0; 32];
    let scores = [
        Score {
            name: b"me".to_vec(),
            frags: 2,
            colors: 0x30,
        },
        Score {
            name: b"you".to_vec(),
            frags: 5,
            colors: 0x01,
        },
    ];
    let mut input = hud_input(&stats, &gettime, &scores);
    input.showscores = Scores::Shown;
    input.time = 65.0;
    input.levelname = b"the Slipgate";
    let bar = input.status_bar(200);
    let c = chars(&bar);
    let text = |y: i32, x0: i32| -> String {
        let mut s: Vec<(i32, u8)> = c
            .iter()
            .filter(|&&(_, cy, _)| cy == y)
            .map(|&(x, _, ch)| (x, ch))
            .collect();
        s.sort_unstable();
        s.iter()
            .filter(|&&(x, _)| x >= x0)
            .map(|&(_, ch)| char::from(ch))
            .collect()
    };
    assert_eq!(text(4, 8), "Monsters:  3 / 10Time :  1:05");
    assert_eq!(text(12, 8), "Secrets :  1 /  2the Slipgate");
    assert!(
        c.contains(&(232 - 12 * 4, 12, b't')),
        "the level name centred on 232"
    );
    assert!(
        !bar.iter().any(|p| matches!(p.item, HudItem::Lmp { .. })),
        "no overlay in single player"
    );
    input.gametype = 1;
    input.maxclients = 2;
    input.viewentity = 2;
    let bar = input.status_bar(200);
    let lmp = bar
        .iter()
        .find(|p| matches!(p.item, HudItem::Lmp { .. }))
        .unwrap();
    assert_eq!(
        lmp,
        &Placed {
            anchor: Anchor::Screen,
            item: HudItem::Lmp {
                path: "gfx/ranking.lmp".to_owned(),
                x: LmpX::Centred,
                y: 8
            }
        }
    );
    let centered: Vec<_> = bar
        .iter()
        .filter(|p| p.anchor == Anchor::Centered)
        .collect();
    assert!(
        matches!(
            centered[0].item,
            HudItem::Fill {
                x: 80,
                y: 40,
                w: 40,
                h: 4,
                color: 8
            }
        ),
        "you first: {:?}",
        centered[0]
    );
    assert!(
        matches!(
            centered[1].item,
            HudItem::Fill {
                x: 80,
                y: 44,
                w: 40,
                h: 4,
                color: 24
            }
        ),
        "{:?}",
        centered[1]
    );
    assert!(
        centered.iter().any(|p| matches!(
            p.item,
            HudItem::Char {
                x: 72,
                y: 40,
                ch: 12
            }
        )),
        "the local client, slot 1, is marked"
    );
    assert!(centered.iter().any(|p| matches!(
        p.item,
        HudItem::Char {
            x: 144,
            y: 40,
            ch: b'y'
        }
    )));
    assert!(
        centered.iter().any(|p| matches!(
            p.item,
            HudItem::Fill {
                x: 80,
                y: 50,
                w: 40,
                h: 4,
                color: 0x38
            }
        )),
        "me second, shirt 3"
    );
}

// spec HUD-2.3: the intermission overlay's pictures and numbers, the deathmatch overlay in
// deathmatch, the finale picture centred
#[test]
fn the_intermission_overlay() {
    let mut stats = [0; 32];
    stats[stat::MONSTERS] = 12;
    stats[stat::TOTALMONSTERS] = 100;
    stats[stat::SECRETS] = 1;
    stats[stat::TOTALSECRETS] = 3;
    let gettime = [0.0; 32];
    let scores = [Score {
        name: b"me".to_vec(),
        frags: 0,
        colors: 0,
    }];
    let mut input = hud_input(&stats, &gettime, &scores);
    input.intermission = 1;
    input.completed_time = 125.0;
    let overlay = input.intermission_overlay();
    assert!(overlay.iter().all(|p| p.anchor == Anchor::Screen));
    let lmps: Vec<_> = overlay
        .iter()
        .filter_map(|p| match &p.item {
            HudItem::Lmp { path, x, y } => Some((path.clone(), *x, *y)),
            _ => None,
        })
        .collect();
    assert_eq!(
        lmps,
        [
            ("gfx/complete.lmp".to_owned(), LmpX::At(64), 24),
            ("gfx/inter.lmp".to_owned(), LmpX::At(0), 56)
        ]
    );
    let p = pics(&overlay);
    assert!(
        p.contains(&("num_2".to_owned(), 160 + 48, 64)),
        "2 minutes: {p:?}"
    );
    assert!(p.contains(&("num_colon".to_owned(), 234, 64)));
    assert!(
        p.contains(&("num_0".to_owned(), 246, 64)) && p.contains(&("num_5".to_owned(), 266, 64))
    );
    assert!(
        p.contains(&("num_1".to_owned(), 160 + 48, 104))
            && p.contains(&("num_slash".to_owned(), 232, 104))
            && p.contains(&("num_3".to_owned(), 240 + 48, 104))
    );
    assert!(
        p.contains(&("num_1".to_owned(), 160 + 24, 144))
            && p.contains(&("num_2".to_owned(), 160 + 48, 144))
    );
    assert!(
        p.contains(&("num_1".to_owned(), 240, 144)) && p.contains(&("num_0".to_owned(), 264, 144))
    );
    input.gametype = 1;
    let overlay = input.intermission_overlay();
    assert!(matches!(&overlay[0].item, HudItem::Lmp { path, .. } if path == "gfx/ranking.lmp"));
    input.intermission = 2;
    let overlay = input.intermission_overlay();
    assert_eq!(overlay.len(), 1);
    assert!(
        matches!(&overlay[0].item, HudItem::Lmp { path, x: LmpX::Centred, y: 16 } if path == "gfx/finale.lmp")
    );
    assert_eq!(crate::color_for_map(0x90), 0x98);
}

// spec RRE-5.2: with scr_usekfont set a centre print is kept wrapped at 40 columns, its
// added lines counted and drawn as lines; a text already kept stays as it was, and with the
// setting back at 0 the next is kept as it came
#[test]
fn a_centre_print_wraps_while_the_font_setting_is_set() {
    let text = b"The Machine stirs. Gather the four runes of the old ones and bring them here.";
    let mut center = CenterPrint::default();
    center.set(text, 1.0, 2.0);
    assert_eq!(center.lines(), 1);
    let unwrapped = shown(&mut center, 0.1, 1.1, CenterMode::Timed, 640, 480);
    assert_eq!(unwrapped.len(), HUD_CENTER_LINE_LENGTH, "one line, cut");

    center.set_wrap(CenterWrap::Kfont);
    assert_eq!(center.lines(), 1, "the text kept is not wrapped again");
    center.set(text, 1.0, 2.0);
    assert_eq!(center.lines(), 2);
    let items = shown(&mut center, 0.1, 1.1, CenterMode::Timed, 640, 480);
    // "The Machine stirs. Gather the four runes" is 40 columns; the space after it is used up.
    let second = b"of the old ones and bring them here.";
    assert_eq!(second.len(), 36);
    assert_eq!(items.len(), RRE_CENTER_WRAP_COLUMNS + second.len());
    assert_eq!(
        items[RRE_CENTER_WRAP_COLUMNS],
        HudItem::Char {
            // (640 - 8 * 36) / 2
            x: 176,
            y: 168 + 8,
            ch: b'o'
        }
    );

    // The 1024 bytes hold the wrapped text: 1023 bytes at most.
    // Eight words and their spaces fill a line: 40 bytes and a newline, 24 times, then 39.
    center.set(&b"word ".repeat(400), 1.0, 2.0);
    assert_eq!(center.lines(), 25);
    let mut long = CenterPrint::default();
    long.set_wrap(CenterWrap::Kfont);
    long.set(&[b'x'; 2000], 1.0, 2.0);
    assert_eq!(
        long.lines(),
        25,
        "24 lines of 40 and their newlines, then 39 bytes"
    );

    center.set_wrap(CenterWrap::Off);
    center.set(text, 1.0, 2.0);
    assert_eq!(center.lines(), 1);
}

// spec RRE-5.2: the setting is C's truth of the value
#[test]
fn any_value_but_zero_sets_the_font_setting() {
    assert_eq!(CenterWrap::from_setting(0.0), CenterWrap::Off);
    assert_eq!(CenterWrap::from_setting(-0.0), CenterWrap::Off);
    for value in [1.0, -1.0, 0.25, f32::NAN] {
        assert_eq!(CenterWrap::from_setting(value), CenterWrap::Kfont);
    }
}

/// A frame of the centre print: `frametime` taken off its time, then drawn at `time`.
fn shown(
    center: &mut CenterPrint,
    frametime: f32,
    time: f32,
    mode: CenterMode,
    width: i32,
    height: i32,
) -> Vec<HudItem> {
    center.advance(frametime);
    center.draw(time, mode, [width, height], 8.0)
}

// spec HUD-3.1: a centre print keeps at most 1023 bytes, resets its time and counts lines
// spec HUD-3.2: it is drawn while its time lasts or in an intermission, each line centred
// and cut at 40 characters, from 0.35 of the height for up to four lines and 48 for more
// spec HUD-3.3: in an intermission the characters appear at 8 a second, the first at once
#[test]
fn the_centre_print() {
    let mut center = CenterPrint::default();
    assert!(
        shown(&mut center, 0.1, 1.0, CenterMode::Timed, 640, 480).is_empty(),
        "nothing set"
    );
    center.set(b"hello\nworld", 1.0, 2.0);
    assert_eq!(center.lines(), 2);
    let items = shown(&mut center, 0.1, 1.1, CenterMode::Timed, 640, 480);
    assert_eq!(items.len(), 10);
    assert_eq!(
        items[0],
        HudItem::Char {
            x: 300,
            y: 168,
            ch: b'h'
        }
    );
    assert_eq!(
        items[5],
        HudItem::Char {
            x: 300,
            y: 176,
            ch: b'w'
        }
    );
    shown(&mut center, 1.0, 2.1, CenterMode::Timed, 640, 480);
    assert!(
        shown(&mut center, 1.0, 3.1, CenterMode::Timed, 640, 480).is_empty(),
        "two seconds are up"
    );
    center.set(b"a\nb\nc\nd\ne", 3.1, 2.0);
    assert_eq!(
        shown(&mut center, 0.0, 3.1, CenterMode::Timed, 640, 480)[0],
        HudItem::Char {
            x: 316,
            y: 48,
            ch: b'a'
        },
        "five lines start at 48"
    );
    let long = [b'x'; 50];
    center.set(&long, 4.0, 2.0);
    assert_eq!(
        shown(&mut center, 0.0, 4.0, CenterMode::Timed, 640, 480).len(),
        40,
        "cut at 40"
    );
    let huge = vec![b'y'; 2000];
    center.set(&huge, 5.0, 2.0);
    assert_eq!(
        shown(&mut center, 0.0, 5.0, CenterMode::Timed, 640, 480).len(),
        40
    );
    center.set(b"the end", 10.0, 2.0);
    assert_eq!(
        shown(&mut center, 0.0, 10.0, CenterMode::Intermission, 320, 200).len(),
        1,
        "the first character at once"
    );
    assert_eq!(
        shown(&mut center, 0.0, 10.5, CenterMode::Intermission, 320, 200).len(),
        5,
        "8 a second: 4 more"
    );
    assert_eq!(
        shown(&mut center, 5.0, 20.0, CenterMode::Intermission, 320, 200).len(),
        7,
        "all of it, and the time no longer matters"
    );
}

// spec HUD-1.1, HUD-3.2: the client's hud: the bar, the overlay in an intermission and the
// centre print the messages set
#[test]
fn the_client_builds_its_hud() {
    let mut client = connected();
    let hud = client.hud([640, 480], KeyDest::Game);
    assert!(!hud.bar.is_empty() && hud.overlay.is_empty() && hud.center.is_empty());
    let mut m = msg();
    m.write_byte(26);
    m.write_string(b"Hi");
    frame(&mut client, 0.0, &[m.take()]);
    assert_eq!(client.hud([640, 480], KeyDest::Game).center.len(), 2);
    // VIEW-6.4: a view size of 120 leaves the bar no lines, and the scores still show.
    let _bounded = client.set_view_settings(ViewSettings {
        viewsize: 120.0,
        ..ViewSettings::default()
    });
    client.set_showscores(Scores::Shown);
    assert!(
        pics(&client.hud([640, 480], KeyDest::Game).bar)
            .iter()
            .any(|(n, _, _)| n == "scorebar")
    );
    let mut m = msg();
    m.write_byte(30);
    frame(&mut client, 0.0, &[m.take()]);
    let hud = client.hud([640, 480], KeyDest::Game);
    assert!(hud.bar.is_empty() && !hud.overlay.is_empty());
}

/// What a client's hud draws on 640 by 480 with the keys at `dest`: whether it has a status bar,
/// its overlay's pictures by path and how many centre print characters it has.
fn drawn(client: &mut Client, dest: KeyDest) -> (bool, Vec<String>, usize) {
    let hud = client.hud([640, 480], dest);
    let lmps = hud
        .overlay
        .iter()
        .filter_map(|p| match &p.item {
            HudItem::Lmp { path, .. } => Some(path.clone()),
            _ => None,
        })
        .collect();
    (!hud.bar.is_empty(), lmps, hud.center.len())
}

// spec HUD-6.1: with the game's keys, the level's end draws its overlay alone, the finale its
// picture and the centre print, a cutscene the centre print alone, and play the bar and the
// centre print; with the keys the console's or the menu's, the bar alone whatever the
// intermission
#[test]
fn the_screen_draws_what_the_intermission_and_the_keys_pick() {
    let play = |message: &[(i32, &[u8])]| {
        let mut client = connected();
        let mut m = msg();
        for &(cmd, text) in message {
            m.write_byte(cmd);
            if !text.is_empty() {
                m.write_string(text);
            }
        }
        frame(&mut client, 0.0, &[m.take()]);
        client
    };
    let all_keys =
        |client: &mut Client| [KeyDest::Console, KeyDest::Menu].map(|dest| drawn(client, dest));
    let bar_alone = (true, Vec::new(), 0);
    let mut client = play(&[(26, b"Hi")]);
    assert_eq!(
        drawn(&mut client, KeyDest::Game),
        (true, Vec::new(), 2),
        "play"
    );
    assert_eq!(
        all_keys(&mut client),
        [bar_alone.clone(), bar_alone.clone()]
    );
    let mut client = play(&[(26, b"Hi"), (30, b"")]);
    let (bar, overlay, center) = drawn(&mut client, KeyDest::Game);
    assert_eq!(
        (bar, center),
        (false, 0),
        "the level's end: no bar or centre print"
    );
    assert!(
        overlay.iter().any(|p| p == "gfx/complete.lmp"),
        "{overlay:?}"
    );
    assert_eq!(
        all_keys(&mut client),
        [bar_alone.clone(), bar_alone.clone()]
    );
    let mut client = play(&[(31, b"The end")]);
    assert_eq!(
        drawn(&mut client, KeyDest::Game),
        (false, vec!["gfx/finale.lmp".to_owned()], 1),
        "the finale: its picture and the first character typed out"
    );
    assert_eq!(
        all_keys(&mut client),
        [bar_alone.clone(), bar_alone.clone()]
    );
    let mut client = play(&[(34, b"Meanwhile")]);
    assert_eq!(
        drawn(&mut client, KeyDest::Game),
        (false, Vec::new(), 1),
        "a cutscene: the centre print alone"
    );
    assert_eq!(all_keys(&mut client), [bar_alone.clone(), bar_alone]);
}

// spec HUD-6.2: each line is centred on the screen the frame is drawn on, whatever screen the
// client had when it read the centre print, as `SCR_DrawCenterString` reads `vid.width` as it
// draws
#[test]
fn a_centre_print_is_centred_on_the_screen_it_is_drawn_on() {
    let mut client = connected();
    let mut m = msg();
    m.write_byte(26);
    m.write_string(b"Pass into the maw for EASY");
    frame(&mut client, 0.0, &[m.take()]);
    let hud = client.hud([1280, 960], KeyDest::Game);
    // (1280 - 8 * 26) / 2 across, 0.35 of 960 down.
    assert_eq!(
        hud.center[0].item,
        HudItem::Char {
            x: 536,
            y: 336,
            ch: b'P'
        }
    );
}

/// An `.mdl` with one vertex, one triangle, a 1 by 1 skin and one frame group of
/// `intervals.len()` poses ending at `intervals`.
fn group_mdl(intervals: &[f32]) -> Vec<u8> {
    let mut out = Vec::new();
    let int = |out: &mut Vec<u8>, v: i32| out.extend(v.to_le_bytes());
    let float = |out: &mut Vec<u8>, v: f32| out.extend(v.to_le_bytes());
    out.extend(MDL_MAGIC);
    int(&mut out, MDL_VERSION);
    for v in [1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0] {
        float(&mut out, v);
    }
    // One 4 by 4 skin (the width a multiple of 4), one vertex, one triangle, one frame.
    for v in [1, 4, 4, 1, 1, 1, 0, 0] {
        int(&mut out, v);
    }
    float(&mut out, 1.0);
    int(&mut out, 0);
    out.extend([0; 16]);
    for v in [0, 0, 0] {
        int(&mut out, v);
    }
    for v in [1, 0, 0, 0] {
        int(&mut out, v);
    }
    int(&mut out, 1);
    int(&mut out, i32::try_from(intervals.len()).unwrap());
    out.extend([0, 0, 0, 0, 255, 255, 255, 0]);
    for interval in intervals {
        float(&mut out, *interval);
    }
    for _ in intervals {
        out.extend([0, 0, 0, 0, 255, 255, 255, 0]);
        out.extend([b'f'; 16]);
        out.extend([1, 2, 3, 0]);
    }
    out
}

// spec REND-4.4: a frame group's interval is the group's first interval
#[test]
fn a_frame_groups_interval_is_its_first() {
    let bytes = group_mdl(&[0.1, 0.3, 0.6]);
    let mdl = Mdl::read(&bytes).unwrap();
    let info = ModelInfo::alias(&mdl);
    let ModelKind::Alias { frames } = info.kind else {
        panic!("an alias model");
    };
    assert_eq!(
        frames[0],
        FrameInfo {
            first_pose: 0,
            poses: 3,
            interval: 0.1,
        }
    );
}

// spec VIEW-3.5: the weapon's angles come from the view angles as the roll, the damage kick
// and the idle have left them, before the punch
#[test]
fn the_weapon_follows_the_kicked_view() {
    let mut view = ViewState::default();
    let settings = ViewSettings::default();
    let input = ViewInput {
        time: 1.0,
        frametime: 0.01,
        steptime: 0.01,
        origin: Vec3::ZERO,
        entity_angles: [0.0; 3],
        viewangles: [5.0, 90.0, 0.0],
        velocity: Vec3::ZERO,
        viewheight: 22.0,
        punchangle: [0.0; 3],
        onground: Footing::OnGround,
        body: Body::Alive,
        intermission: false,
        weapon: (3, 2),
        game: ViewGame::Quake,
    };
    // Hit from behind: a pitch kick.
    view.damage(
        1.0,
        &hit(0, 20, [-100.0, 0.0, 0.0], [0.0; 3], [0.0, 0.0, 0.0]),
        Dialect::Quake,
        &ViewSettings::default(),
    );
    let r = view.render(&input, &settings);
    assert_ne!(r.angles[0], 5.0, "the kick moved the view's pitch");
    assert_eq!(r.weapon.angles[0], -r.angles[0]);
    assert_eq!(r.weapon.angles[1], r.angles[1]);
}

// spec VIEW-4.8: the shift percents are ints: the damage's `3*count` and the fades truncate
// toward zero
#[test]
fn shift_percents_are_ints() {
    let mut view = ViewState::default();
    // blood 25: count 12.5, times 3 is 37.5, stored as 37.
    view.damage(
        1.0,
        &hit(0, 25, [1.0, 0.0, 0.0], [0.0; 3], [0.0; 3]),
        Dialect::Quake,
        &ViewSettings::default(),
    );
    assert_eq!(view.shifts[1].percent, 37);
    view.damage(
        1.0,
        &hit(0, 100, [1.0, 0.0, 0.0], [0.0; 3], [0.0; 3]),
        Dialect::Quake,
        &ViewSettings::default(),
    );
    assert_eq!(view.shifts[1].percent, 150);
    // At 72 Hz: 150 - 2.083 is 147.9, stored as 147.
    view.fade(1.0 / 72.0);
    assert_eq!(view.shifts[1].percent, 147);
    view.bonus_flash();
    view.fade(0.499);
    assert_eq!(view.shifts[2].percent, 0, "50 - 49.9 is 0.1, stored as 0");
}

// spec VIEW-2.1: the drift does not start on the frame the drift was stopped, from
// V_CalcRefdef's own start as well
#[test]
fn the_drift_waits_for_a_frame_after_a_stop() {
    let mut view = ViewState::default();
    let mut angles = [20.0, 0.0, 0.0];
    view.stop_pitch_drift(5.0);
    view.drift_pitch(
        &quake_drift(5.0, 0.2, Footing::OnGround, 200.0, 0.0),
        &mut angles,
        &ViewSettings::default(),
    );
    assert!(view.nodrift, "stopped at this very time");
    view.drift_pitch(
        &quake_drift(5.1, 0.2, Footing::OnGround, 200.0, 0.0),
        &mut angles,
        &ViewSettings::default(),
    );
    assert!(!view.nodrift);
}

// spec CLIENT-1.7: a new server prints the divider, then the level's name in the other colour
#[test]
fn a_new_server_prints_its_level_name() {
    let mut client = Client::with_limits(MissionPacks::Standard, ClientLimits::WINQUAKE);
    let packets = vec![serverinfo(&MODELS, &["a.wav", "b.wav"])];
    let events = client
        .frame(0.0, &packets, &mut TestModels, &mut Fixed(vec![]))
        .unwrap();
    let printed: Vec<&Vec<u8>> = events
        .iter()
        .filter_map(|event| match event {
            Event::Print(text) => Some(text),
            _ => None,
        })
        .collect();
    let divider = printed
        .iter()
        .position(|text| text.starts_with(b"\n\n\x1d"))
        .unwrap();
    assert_eq!(printed[divider].len(), 2 + 1 + 35 + 1 + 2);
    assert_eq!(printed[divider + 1][0], 2);
    assert!(printed[divider + 1].ends_with(b"\n"));
}

// spec CLIENT-1.6: entities 1 to maxclients are the clients, each drawn through its own slot's
// colours; the world and every later entity are not a client
#[test]
fn an_entity_slot_names_its_client() {
    use crate::EntitySlot;
    assert_eq!(EntitySlot::new(1).player(4), Some(0));
    assert_eq!(EntitySlot::new(4).player(4), Some(3));
    assert_eq!(EntitySlot::new(5).player(4), None);
    assert_eq!(EntitySlot::NONE.player(4), None);
    assert_eq!(EntitySlot::new(1).player(0), None);
    assert_eq!(EntitySlot::new(7).get(), 7);
    assert_eq!(EntitySlot::default(), EntitySlot::NONE);
}

use crate::client::Role;
use crate::{Body, CrossPixmap, Crosshair, CrosshairSettings, Layout, QuakeWorldView};

/// QuakeWorld's view of a living player standing still at `[10, 20, 30]`, looking along
/// `[5, 90, 0]`, with a punch.
fn quakeworld_still() -> ViewInput {
    ViewInput {
        time: 1.0,
        frametime: 0.1,
        steptime: 0.1,
        origin: Vec3::new(10.0, 20.0, 30.0),
        entity_angles: [0.0; 3],
        viewangles: [5.0, 90.0, 0.0],
        velocity: Vec3::ZERO,
        viewheight: 0.0,
        punchangle: [3.0, 0.0, 1.0],
        onground: Footing::OnGround,
        body: Body::Alive,
        intermission: false,
        weapon: (3, 2),
        game: ViewGame::QuakeWorld(QuakeWorldView {
            body: Body::Alive,
            role: Role::Player,
            moved: Footing::OnGround,
        }),
    }
}

/// `input` with QuakeWorld's own fields changed.
fn with_quakeworld(input: ViewInput, body: Body, role: Role, moved: Footing) -> ViewInput {
    ViewInput {
        game: ViewGame::QuakeWorld(QuakeWorldView { body, role, moved }),
        ..input
    }
}

/// A view whose step smoothing has caught up with `input`'s origin: one frame in the air.
fn primed(input: &ViewInput, settings: &ViewSettings) -> ViewState {
    let mut view = ViewState::default();
    let air = ViewInput {
        onground: Footing::InAir,
        ..*input
    };
    view.render(
        &with_quakeworld(air, Body::Alive, Role::Player, Footing::InAir),
        settings,
    );
    view
}

// spec VIEW-5.1: QuakeWorld's eye is the predicted origin nudged by 1/16 with 22 for the view
// height, -16 for a corpse and 8 for a gib, the dead roll 80, no offsets
// spec VIEW-5.4: the weapon at 22 with no model on a dead player, the punch on the pitch alone
#[test]
fn quakeworlds_eye_and_weapon() {
    let settings = ViewSettings {
        offsets: [100.0, 0.0, 0.0],
        ..ViewSettings::default()
    };
    let still = quakeworld_still();
    let mut view = primed(&still, &settings);
    let r = view.render(&still, &settings);
    let nudge = 1.0 / 16.0;
    assert_eq!(
        r.origin,
        Vec3::new(10.0 + nudge, 20.0 + nudge, 52.0 + nudge),
        "no scr_ofs offset"
    );
    assert_eq!(r.angles, [8.0, 90.0, 0.0], "the punch on the pitch alone");
    assert_eq!(r.weapon.model.get(), 3);
    assert_eq!(r.weapon.frame, 2);
    assert_eq!(
        r.weapon.origin,
        Vec3::new(10.0, 20.0, 54.0),
        "lifted 2 at size 100"
    );
    assert_eq!(r.weapon.angles, [-5.0, 90.0, 0.0]);
    assert_eq!(r.fov_x, 90.0);
    for (body, height) in [(Body::Dead, -16.0), (Body::Gibbed, 8.0)] {
        let input = with_quakeworld(still, body, Role::Player, Footing::OnGround);
        let r = view.render(&input, &settings);
        assert_eq!(r.origin[Axis::Z], 30.0 + height + nudge, "{body:?}");
        assert_eq!(r.angles[2], 80.0, "{body:?}");
        assert_eq!(r.weapon.model.get(), 0, "{body:?}");
    }
}

// spec VIEW-5.2: QuakeWorld's bob runs on its own clock of host frames, keeps its last value
// while the last move left the player off the ground, and is 0 for a spectator
#[test]
fn quakeworlds_bob_keeps_its_own_clock() {
    let settings = ViewSettings::default();
    let running = ViewInput {
        velocity: Vec3::new(100.0, 0.0, 0.0),
        ..quakeworld_still()
    };
    let mut view = primed(&running, &settings);
    let eye = |view: &mut ViewState, input: &ViewInput| {
        view.render(input, &settings).origin[Axis::Z] - (52.0 + 1.0 / 16.0)
    };
    // bobtime 0.1: a sixth of the 0.6 cycle, under `cl_bobup` 0.5 of it.
    let speed_bob = 100.0 * 0.02;
    let first = speed_bob * 0.3 + speed_bob * 0.7 * (std::f32::consts::PI / 3.0).sin();
    assert!((eye(&mut view, &running) - first).abs() < 1e-5);
    let air = with_quakeworld(running, Body::Alive, Role::Player, Footing::InAir);
    assert!((eye(&mut view, &air) - first).abs() < 1e-5, "the old value");
    // bobtime 0.3, not 0.4: the frame in the air did not count. Half the cycle is pi.
    let later = ViewInput {
        frametime: 0.2,
        ..running
    };
    assert!((eye(&mut view, &later) - speed_bob * 0.3).abs() < 1e-5);
    let watching = with_quakeworld(running, Body::Alive, Role::Spectator, Footing::OnGround);
    assert_eq!(eye(&mut view, &watching), 0.0, "a spectator");
}

// spec VIEW-5.3: QuakeWorld's drift goes toward 0, not the ideal pitch, and counts a forward
// move of 200 or more, not `cl_forwardspeed`
#[test]
fn quakeworlds_pitch_drifts_to_level() {
    let settings = ViewSettings {
        forwardspeed: 400.0,
        ..ViewSettings::default()
    };
    let quake = DriftRules::Quake { idealpitch: 30.0 };
    let drift = |forwardmove: f32, rules: DriftRules| Drift {
        time: 1.0,
        frametime: 0.1,
        footing: Footing::OnGround,
        forwardmove,
        rules,
    };
    let mut view = ViewState::default();
    let mut angles = [10.0, 0.0, 0.0];
    view.drift_pitch(&drift(0.0, DriftRules::QuakeWorld), &mut angles, &settings);
    view.drift_pitch(&drift(0.0, DriftRules::QuakeWorld), &mut angles, &settings);
    assert_eq!(angles[0], 5.0, "toward 0 by 0.1 * 50");
    let mut quakes = ViewState::default();
    let mut toward = [10.0, 0.0, 0.0];
    quakes.drift_pitch(&drift(0.0, quake), &mut toward, &settings);
    quakes.drift_pitch(&drift(0.0, quake), &mut toward, &settings);
    assert_eq!(toward[0], 15.0, "Quake's toward the ideal pitch");
    for rules in [DriftRules::QuakeWorld, quake] {
        let mut view = ViewState::default();
        view.stop_pitch_drift(0.0);
        for _ in 0..2 {
            view.drift_pitch(&drift(300.0, rules), &mut angles, &settings);
        }
        assert_eq!(
            view.nodrift,
            rules == quake,
            "300 is past QuakeWorld's 200, under this cl_forwardspeed: {rules:?}"
        );
    }
}

// spec VIEW-5.5: QuakeWorld's solid contents give slime's shift, and `v_contentblend 0` the
// empty shift for any contents
// spec VIEW-4.9: v_cshift sets the empty shift's colour and percent, which Quake's empty and
// solid contents and QuakeWorld's v_contentblend 0 copy, and a new level keeps it
#[test]
fn the_empty_shift_and_quakeworlds_contents() {
    let blend = ViewSettings::default();
    let mut view = ViewState::default();
    view.set_contents(Contents::Solid, Dialect::QuakeWorld, &blend);
    assert_eq!(
        (view.shifts[0].color, view.shifts[0].percent),
        ([0, 25, 5], 150)
    );
    view.set_contents(Contents::Solid, Dialect::Quake, &blend);
    assert_eq!(view.shifts[0].percent, 0);
    view.set_empty_shift([1, 2, 3], 40);
    let view = view.cleared();
    let mut view = view;
    for (contents, dialect, settings) in [
        (Contents::Empty, Dialect::Quake, blend),
        (Contents::Solid, Dialect::Quake, blend),
        (Contents::Empty, Dialect::QuakeWorld, blend),
        (
            Contents::Lava,
            Dialect::QuakeWorld,
            ViewSettings {
                contentblend: 0.0,
                ..blend
            },
        ),
    ] {
        view.set_contents(contents, dialect, &settings);
        assert_eq!(
            (view.shifts[0].color, view.shifts[0].percent),
            ([1, 2, 3], 40),
            "{contents:?} {dialect:?}"
        );
    }
    let mut client = connected();
    let words: Vec<Vec<u8>> = ["v_cshift", "10", "20", "30", "50"]
        .iter()
        .map(|w| w.as_bytes().to_vec())
        .collect();
    client.color_shift(&words);
    frame(&mut client, 0.1, &[]);
    let mut scene = client.scene();
    client.tint(&mut scene, Contents::Empty);
    assert_eq!(
        (
            client.view().shifts[0].color,
            client.view().shifts[0].percent
        ),
        ([10, 20, 30], 50)
    );
    client.color_shift(&words[..2]);
    frame(&mut client, 0.1, &[]);
    let mut scene = client.scene();
    client.tint(&mut scene, Contents::Empty);
    assert_eq!(
        (
            client.view().shifts[0].color,
            client.view().shifts[0].percent
        ),
        ([10, 0, 0], 0),
        "a word not given is 0"
    );
}

// spec VIEW-6.1: viewsize is bounded to 30 to 120 and fov to 10 to 170, each moved setting
// returned to be set; the view is drawn at fov; Quake with more than one client zeroes the
// eye's offsets
#[test]
fn the_view_settings_are_bounded() {
    let mut client = connected();
    let wide = ViewSettings {
        viewsize: 10.0,
        fov: 200.0,
        offsets: [1.0, 0.0, 2.0],
        ..ViewSettings::default()
    };
    assert_eq!(
        client.set_view_settings(wide),
        [("viewsize", 30.0), ("fov", 170.0)]
    );
    assert_eq!(
        client.view_settings().offsets,
        [1.0, 0.0, 2.0],
        "one client"
    );
    let narrow = ViewSettings {
        viewsize: 130.0,
        fov: 5.0,
        ..ViewSettings::default()
    };
    assert_eq!(
        client.set_view_settings(narrow),
        [("viewsize", 120.0), ("fov", 10.0)]
    );
    assert_eq!(
        client.set_view_settings(ViewSettings::default()),
        [],
        "in bounds"
    );
    let still = ViewInput {
        game: ViewGame::Quake,
        ..quakeworld_still()
    };
    let zoomed = ViewSettings {
        fov: 40.0,
        ..ViewSettings::default()
    };
    assert_eq!(ViewState::default().render(&still, &zoomed).fov_x, 40.0);
    let mut info = serverinfo(&MODELS, &[]);
    info[5] = 4;
    let mut many = Client::new(MissionPacks::Standard);
    frame(&mut many, 0.0, &[info]);
    assert_eq!(many.maxclients(), 4);
    assert_eq!(
        many.set_view_settings(wide),
        [
            ("viewsize", 30.0),
            ("fov", 170.0),
            ("scr_ofsx", 0.0),
            ("scr_ofsz", 0.0)
        ]
    );
    assert_eq!(many.view_settings().offsets, [0.0; 3]);
}

// spec H2-25.15: uHexen2 bounds viewsize to 30 to 130 by its integer, so 130.5 stays and 29.5
// becomes 30; fov keeps id's bounds
#[test]
fn hexen2s_viewsize_is_bounded_by_its_integer() {
    let bounded = |viewsize, fov| {
        let mut settings = ViewSettings {
            viewsize,
            fov,
            ..ViewSettings::default()
        };
        let moved = settings.bound(RefdefBounds::Hexen2);
        (moved, settings.viewsize)
    };
    assert_eq!(bounded(130.5, 90.0), (vec![], 130.5));
    assert_eq!(bounded(131.0, 90.0), (vec![("viewsize", 130.0)], 130.0));
    assert_eq!(bounded(29.5, 90.0), (vec![("viewsize", 30.0)], 30.0));
    assert_eq!(bounded(30.0, 90.0), (vec![], 30.0));
    assert_eq!(bounded(125.0, 171.0), (vec![("fov", 170.0)], 125.0));
    assert_eq!(
        ViewSettings {
            viewsize: 125.0,
            ..ViewSettings::default()
        }
        .bound(RefdefBounds::Quake),
        [("viewsize", 120.0)],
        "id's bounds stop at 120"
    );
}

// spec VIEW-6.3: no crosshair at 0; Quake's '+' at the view's centre; QuakeWorld's '+' 4 back
// and its cross 3 back at crosshair 2, each moved by cl_crossx and cl_crossy, the cross in
// crosshaircolor
#[test]
fn the_crosshair_is_placed_on_the_view() {
    let vrect = [10, 20, 640, 432];
    let at = |crosshair: f32, offset: [f32; 2], dialect: Dialect| {
        CrosshairSettings {
            crosshair,
            offset,
            color: 79.0,
        }
        .place(vrect, dialect)
    };
    assert_eq!(at(0.0, [0.0; 2], Dialect::Quake), None);
    assert_eq!(at(0.0, [0.0; 2], Dialect::QuakeWorld), None);
    let char_at = |x, y| Some(Crosshair::Char { x, y, ch: b'+' });
    assert_eq!(at(1.0, [5.0, 5.0], Dialect::Quake), char_at(330, 236));
    assert_eq!(at(2.0, [0.0; 2], Dialect::Quake), char_at(330, 236));
    assert_eq!(at(1.0, [0.0; 2], Dialect::QuakeWorld), char_at(326, 232));
    assert_eq!(at(3.0, [2.5, -1.0], Dialect::QuakeWorld), char_at(328, 231));
    assert_eq!(
        at(2.0, [1.0, 2.0], Dialect::QuakeWorld),
        Some(Crosshair::Cross {
            pixmap: CrossPixmap::QuakeWorld,
            x: 328,
            y: 235,
            color: 79
        })
    );
    let mut client = connected();
    let set = |crosshair| ViewSettings {
        crosshair: CrosshairSettings {
            crosshair,
            ..ViewSettings::default().crosshair
        },
        ..ViewSettings::default()
    };
    assert!(client.set_view_settings(set(1.0)).is_empty());
    assert_eq!(
        client.hud([640, 480], crate::KeyDest::Game).crosshair,
        Some((set(1.0).crosshair, Dialect::Quake))
    );
}

// spec VIEW-6.4: `sb_lines` follows the view size: 48 below 110, 24 from 110, 0 from 120 and
// in an intermission
#[test]
fn the_bar_lines_follow_the_view_size() {
    for (size, lines) in [
        (30.0, 48),
        (100.0, 48),
        (109.9, 48),
        (110.0, 24),
        (119.0, 24),
    ] {
        assert_eq!(ViewSize::Playing(size).bar_lines(), lines, "{size}");
    }
    assert_eq!(ViewSize::Playing(120.0).bar_lines(), 0);
    assert_eq!(ViewSize::Intermission(30.0).bar_lines(), 0);
}

// spec HUD-1.1, VIEW-6.4: the client's bar reads its rows from `viewsize`: the inventory
// below 110, the bar alone from 110, nothing from 120
#[test]
fn the_client_draws_the_bar_its_view_size_leaves() {
    let mut client = connected();
    // `svc_updatestat`: alive, so the bar, not the scores.
    let mut m = msg();
    m.write_byte(3);
    m.write_byte(0);
    m.write_long(100);
    frame(&mut client, 0.0, &[m.take()]);
    for (size, ibar, sbar) in [
        (100.0, true, true),
        (110.0, false, true),
        (120.0, false, false),
    ] {
        let _bounded = client.set_view_settings(ViewSettings {
            viewsize: size,
            ..ViewSettings::default()
        });
        let names: Vec<String> = pics(&client.hud([640, 480], KeyDest::Game).bar)
            .into_iter()
            .map(|(n, _, _)| n)
            .collect();
        assert_eq!(names.iter().any(|n| n == "ibar"), ibar, "{size}: {names:?}");
        assert_eq!(names.iter().any(|n| n == "sbar"), sbar, "{size}: {names:?}");
    }
}

// spec VIEW-7.1: the centre print shows for `scr_centertime` as it was when printed, the
// finale types `scr_printspeed` characters a second, and the console slides `scr_conspeed`
// lines a second and keeps notify lines `con_notifytime` seconds
#[test]
fn the_screen_settings_time_the_text() {
    let mut client = connected();
    client.set_screen_settings(ScreenSettings {
        centertime: 0.5,
        ..ScreenSettings::default()
    });
    let mut m = msg();
    m.write_byte(26);
    m.write_string(b"Hi");
    frame(&mut client, 0.0, &[m.take()]);
    client.set_screen_settings(ScreenSettings::default());
    frame(&mut client, 0.4, &[]);
    assert_eq!(client.hud([640, 480], KeyDest::Game).center.len(), 2);
    frame(&mut client, 0.2, &[]);
    assert!(client.hud([640, 480], KeyDest::Game).center.is_empty());
    let mut center = CenterPrint::default();
    center.set(b"abcdefgh", 0.0, 2.0);
    assert_eq!(
        center
            .draw(1.0, CenterMode::Intermission, [640, 480], 4.0)
            .len(),
        5,
        "four characters a second, and the one the count reaches 0 on"
    );
    let mut console = Console::new();
    console.resize(640);
    assert_eq!(
        console.slide(
            480,
            (ConsoleHold::Sliding, KeyDest::Console),
            0.1,
            ConsoleSpeed {
                conspeed: 1000.0,
                timescale: 1.0
            },
            Layout::GlQuake
        ),
        100
    );
    console.print(b"line\n", 1.0);
    assert!(!console.notify(2.0, 1.0).is_empty());
    assert!(console.notify(2.1, 1.0).is_empty());
}

// spec VIEW-7.6: the client's hud carries the pause picture in the ordinary branch, not over
// the intermission's overlay
#[test]
fn the_hud_carries_the_screens_pictures() {
    let mut client = connected();
    let mut m = msg();
    m.write_byte(24); // svc_setpause
    m.write_byte(1);
    frame(&mut client, 0.0, &[m.take()]);
    assert!(client.paused());
    assert_eq!(
        client.hud([640, 480], KeyDest::Game).screen,
        [ScreenPic::Pause]
    );
    assert_eq!(
        client.hud([640, 480], KeyDest::Console).screen,
        [ScreenPic::Pause]
    );
    let mut m = msg();
    m.write_byte(30);
    frame(&mut client, 0.0, &[m.take()]);
    assert!(client.hud([640, 480], KeyDest::Game).screen.is_empty());
}

// spec VIEW-7.7: the plaque is drawn only with the client signed on; it puts the centre
// print's time up, and the one screen it asks for has the bar and loading.lmp alone
#[test]
fn the_loading_plaque_is_one_screen_once_signed_on() {
    let mut client = connected();
    assert!(
        !client.begin_loading_plaque(),
        "signon 3 is not yet signed on"
    );
    let player = update(1, None, None, Some(PLAYER as i32), None, None, false);
    frame(&mut client, 0.0, &[datagram(1.0, &[player])]);
    assert_eq!(client.signon(), CLIENT_SIGNONS);
    let mut m = msg();
    m.write_byte(26);
    m.write_string(b"Hi");
    frame(&mut client, 0.0, &[m.take()]);
    assert!(!client.hud([640, 480], KeyDest::Game).center.is_empty());
    assert!(client.begin_loading_plaque());
    let plaque = client.hud([640, 480], KeyDest::Console);
    assert_eq!(plaque.screen, [ScreenPic::Loading]);
    assert!(plaque.center.is_empty());
    assert!(plaque.crosshair.is_none());
    assert!(plaque.overlay.is_empty());
    assert!(!plaque.bar.is_empty());
    let after = client.hud([640, 480], KeyDest::Game);
    assert!(after.screen.is_empty(), "the plaque is one screen");
    assert!(after.center.is_empty(), "scr_centertime_off = 0");
}

// spec HUD-1.1: a console filling the screen leaves no bar, one part way down leaves it, and
// the console is drawn either way
#[test]
fn a_full_console_leaves_no_bar() {
    use crate::{Anchor, Hud, HudItem, Placed};
    let placed = |item| Placed {
        anchor: Anchor::Screen,
        item,
    };
    let back = |lines| {
        placed(HudItem::ConsoleBack {
            lines,
            height: 480,
            forced: ConsoleHold::Sliding,
        })
    };
    let sbar = placed(HudItem::Pic {
        name: "sbar".to_owned(),
        x: 0,
        y: 0,
    });
    let mut hud = Hud {
        bar: vec![sbar.clone()],
        ..Hud::default()
    };
    hud.set_console(vec![back(240)]);
    assert_eq!(hud.bar, std::slice::from_ref(&sbar));
    assert_eq!(hud.console, [back(240)]);
    hud.set_console(Vec::new());
    assert_eq!(hud.bar, [sbar]);
    hud.set_console(vec![back(480)]);
    assert!(hud.bar.is_empty());
    assert_eq!(hud.console, [back(480)]);
}

// spec CLIENT-1.9: `MSG_ReadString` stops at a NUL, a byte 255 or the end, reading the stop, and
// at 2047 bytes, leaving the next byte
#[test]
fn a_string_stops_at_a_nul_a_255_the_end_or_2047_bytes() {
    let mut r = Reader::new(b"ab\0cd\xffef");
    assert_eq!(r.string(), b"ab");
    assert_eq!(r.string(), b"cd");
    assert_eq!(r.string(), b"ef");
    assert_eq!(r.string(), b"");
    assert_eq!(r.byte(), -1);
    let mut long = vec![b'x'; 2048];
    long.push(0);
    let mut r = Reader::new(&long);
    assert_eq!(r.string().len(), 2047);
    assert_eq!(r.byte(), i32::from(b'x'));
    assert_eq!(r.byte(), 0);
}

// spec AGPLAY-2.12: the lines read after the first `since` are given, oldest first, of the last
// HEARD_KEPT, an empty one not kept; a count past what was read gives none, and the oldest go once more are read
#[test]
fn the_lines_heard_since_a_count() {
    use crate::client::Heard;
    use crate::{HEARD_KEPT, Shown};
    let mut heard = Heard::default();
    assert_eq!(heard.since(0), (Vec::new(), 0));
    heard.read(Shown::Console, b"");
    assert_eq!(heard.since(0), (Vec::new(), 0), "an empty line is no line");
    heard.read(Shown::Console, b"one");
    heard.read(Shown::Centre, b"two");
    let (lines, read) = heard.since(1);
    assert_eq!(read, 2);
    assert_eq!(lines.len(), 1);
    assert_eq!(
        (lines[0].shown, lines[0].text.as_slice()),
        (Shown::Centre, b"two".as_slice())
    );
    assert!(heard.since(2).0.is_empty());
    assert!(heard.since(9).0.is_empty());
    for n in 0..HEARD_KEPT {
        heard.read(Shown::Console, n.to_string().as_bytes());
    }
    let total = u64::try_from(HEARD_KEPT).unwrap() + 2;
    let (lines, read) = heard.since(0);
    assert_eq!(read, total);
    assert_eq!(lines.len(), HEARD_KEPT);
    assert_eq!(lines[0].text, b"0");
    assert_eq!(
        heard.since(total - 1).0[0].text,
        (HEARD_KEPT - 1).to_string().as_bytes()
    );
}

// spec AGPLAY-2.12: a new level keeps the lines read and their count, so a line printed as a
// level loads is still given after it
#[test]
fn a_new_level_keeps_the_lines_heard() {
    let mut client = connected();
    let (_, given) = client.heard_since(0);
    let mut m = msg();
    m.write_byte(8);
    m.write_string(b"before");
    client
        .frame(1.0, &[m.take()], &mut TestModels, &mut Fixed(vec![]))
        .unwrap();
    client
        .frame(
            2.0,
            &[serverinfo(&MODELS, &[])],
            &mut TestModels,
            &mut Fixed(vec![]),
        )
        .unwrap();
    let (lines, read) = client.heard_since(given);
    assert_eq!(lines[0].text, b"before", "{lines:?}");
    assert_eq!(
        read,
        given + u64::try_from(lines.len()).unwrap(),
        "the count runs on"
    );
}

/// An `svc_sound` (6) of sound `index` from entity 2 at `origin`, with id's volume and
/// attenuation.
fn sound_at(index: i32, origin: [f32; 3]) -> Vec<u8> {
    let mut m = msg();
    m.write_byte(6);
    m.write_byte(0);
    m.write_short(2 << 3);
    m.write_byte(index);
    for axis in origin {
        m.write_coord(axis);
    }
    m.take()
}

// spec AGPLAY-2.16: the sounds heard are named as the server precached them, of the last
// SOUNDS_KEPT, one out of hearing not counted; a new level keeps them and their count
#[test]
fn a_new_level_keeps_the_sounds_heard() {
    use crate::SOUNDS_KEPT;
    let mut client = Client::new(MissionPacks::Standard);
    let read = |client: &mut Client, message: Vec<u8>| {
        client
            .frame(0.1, &[message], &mut TestModels, &mut Fixed(vec![]))
            .unwrap();
    };
    read(&mut client, serverinfo(&MODELS, &["a.wav", "b.wav"]));
    assert_eq!(client.sounds_since(0).1, 0);
    read(&mut client, sound_at(1, [100.0, 0.0, 0.0]));
    read(&mut client, sound_at(2, [0.0, 2000.0, 0.0]));
    read(&mut client, sound_at(2, [0.0, 100.0, 0.0]));
    let (sounds, heard) = client.sounds_since(0);
    let names: Vec<&str> = sounds.iter().map(|sound| sound.name.as_str()).collect();
    assert_eq!((names, heard), (vec!["a.wav", "b.wav"], 2));
    assert!(
        sounds[1].volumes.left > sounds[1].volumes.right,
        "to the left"
    );
    assert_eq!(client.sounds_before_level(), 0);
    read(&mut client, serverinfo(&MODELS, &["c.wav"]));
    assert_eq!(client.sounds_since(0).0.len(), 2, "a new level keeps them");
    assert_eq!(client.sounds_before_level(), 2, "which are not its own");
    for _ in 0..SOUNDS_KEPT {
        read(&mut client, sound_at(1, [100.0, 0.0, 0.0]));
    }
    let (sounds, heard) = client.sounds_since(0);
    assert_eq!(sounds.len(), SOUNDS_KEPT);
    assert_eq!(sounds[0].name, "c.wav");
    assert_eq!(heard, u64::try_from(SOUNDS_KEPT).unwrap() + 2);
}

// spec AGPLAY-2.14: the hits read after a count are given oldest first, of the last HITS_KEPT,
// with each one's bytes and point; a count already read gives none; a new level keeps them
#[test]
fn the_hits_read_since_a_count() {
    use crate::{Damage, HITS_KEPT};
    let mut view = ViewState::default();
    let settings = ViewSettings::default();
    assert!(view.hits_since(0).is_empty());
    view.damage(
        1.0,
        &hit(2, 8, [5.0, 6.0, 7.0], [0.0; 3], [0.0; 3]),
        Dialect::Quake,
        &settings,
    );
    let first = Damage {
        armor: 2,
        blood: 8,
        from: Vec3::new(5.0, 6.0, 7.0),
    };
    assert_eq!(view.hits_since(0), vec![first]);
    assert!(view.hits_since(1).is_empty());
    for n in 0..HITS_KEPT {
        let from = [f32::from(u16::try_from(n).unwrap()), 0.0, 0.0];
        view.damage(
            2.0,
            &hit(0, 1, from, [0.0; 3], [0.0; 3]),
            Dialect::Quake,
            &settings,
        );
    }
    let all = view.hits_since(0);
    assert_eq!(all.len(), HITS_KEPT);
    assert_eq!(all[0].from, Vec3::ZERO, "the oldest kept, the first gone");
    let last = view.hits_since(view.damage_read().wrapping_sub(1));
    assert_eq!(last.len(), 1);
    assert_eq!(last[0].from[Axis::X], 15.0);
    let cleared = view.cleared();
    assert_eq!(
        cleared.damage_read(),
        view.damage_read(),
        "a new level keeps the count"
    );
    assert_eq!(cleared.hits_since(0), all, "and the hits");
}

// spec AGPLAY-2.12: a line is read as plain text: a console print's colour mark dropped, the top
// bits cleared, a rule drawn as hyphens and other control bytes dropped; a centre print keeps a
// first byte of 2 as any other control byte, dropped
#[test]
fn a_line_heard_reads_as_plain_text() {
    use crate::{HeardLine, Shown};
    let line = |shown, text: &[u8]| {
        HeardLine {
            shown,
            text: text.to_vec(),
        }
        .plain()
    };
    assert_eq!(
        line(Shown::Console, b"\x02The Pumping Station\n"),
        "The Pumping Station\n"
    );
    assert_eq!(line(Shown::Console, b"\x01hi"), "hi");
    assert_eq!(line(Shown::Console, b"\x1d\x1e\x1e\x1f\n"), "----\n");
    assert_eq!(line(Shown::Console, &[b'A' | 0x80, b'\t', b'b']), "Ab");
    assert_eq!(line(Shown::Centre, b"\x02x\x02"), "x");
    assert_eq!(line(Shown::Console, b""), "");
    assert_eq!(line(Shown::Console, b"a\x02"), "a");
}

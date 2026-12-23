// SPDX-License-Identifier: GPL-3.0-or-later

//! The messages a Hexen II server writes where they are not Quake's (H2-13).

#![expect(
    clippy::expect_used,
    reason = "test code: a missing message is a failed test"
)]

use qs_units::Vec3;
use std::fmt::Write as _;

use qc_builtins::hexen2_strings::HostStrings;
use qc_builtins::mock::{H2_NET_MAXMESSAGE, LIMIT_MAX_DATAGRAM};
use qs_vfs::{GameEdition, Hexen2Edition, MissionPack};

use qc_progs::{Progs, ReadOptions};

use super::Reader;
use crate::ClientId;
use crate::LoadOptions;
use crate::builtins::SimCall;
use crate::fixtures::{CONTENTS_EMPTY, CONTENTS_SOLID};
use crate::messages::hexen2::EntityFrames;
use crate::messages::{Inventory, NET_MAX_DATAGRAM, Overflow};
use crate::messages::{Pvs, Vis};
use crate::world::tests::hexen2::{FIRST, hexen2_ledge, hexen2_with};
use crate::world::tests::{Running, entity, ledge, running_with};

/// `PROGS_V112_CRC`.
const H2_PROGS_V112_CRC: i32 = 26905;

/// Hexen II's `svc_updateclass`.
const SVC_UPDATECLASS: u8 = 37;

/// A Hexen II world of `source` and `entities`, loaded with `options`, its client connected.
fn connected(source: &str, entities: &str, options: LoadOptions) -> Running {
    let mut run = hexen2_with(&hexen2_ledge(), source, entities, Vec::new(), options);
    run.connect();
    run
}

/// The serverinfo `run`'s client was sent, read up to the level name: the version line, the
/// protocol, maxclients, the game type and the king of the hill when there is one.
fn serverinfo_head(r: &mut Reader<'_>) -> (String, i32, u8, u8, Option<i16>) {
    assert_eq!(r.byte(), 8, "svc_print");
    let print = r.string();
    assert_eq!(r.byte(), 11, "svc_serverinfo");
    let protocol = r.long();
    let maxclients = r.byte();
    let game = r.byte();
    let king = (game == 1).then(|| r.short());
    (print, protocol, maxclients, game, king)
}

/// The options of a Hexen II host with `settings` and `strings.txt` holding two lines.
fn hexen2_host(settings: &[(&str, &str)]) -> LoadOptions {
    LoadOptions {
        host_strings: HostStrings::parse(b"First level\nSecond level\n").unwrap(),
        settings: settings
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect(),
        ..LoadOptions::default()
    }
}

// spec H2-13.5: the serverinfo: version 1.29, protocol 19, maxclients, the game type, the
// level's line of strings.txt, the models and sounds, the CD track twice and the MIDI name,
// the view entity and signon 1
// spec H2-13.4: an entity's MIDI and CD keys, in any case, set the music
#[test]
fn hexen2_serverinfo_names_the_level_and_its_music() {
    let source = "void() worldspawn = { self.message = 2; self.netname = \"Fallback\"; };\n\
        void() music = { };\n";
    let keys = "\"midi\" \"casa1\"\n\"Cd\" \"300\"\n";
    let mut run = connected(source, &entity("music", "0 0 0", keys), hexen2_host(&[]));
    let packets = run.packets();
    let mut r = Reader::new(&packets[0]);
    let (print, protocol, maxclients, game, king) = serverinfo_head(&mut r);
    assert!(
        print.starts_with("\x02\nVERSION 1.29 SERVER ("),
        "{print:?}"
    );
    assert_eq!((protocol, maxclients, game, king), (19, 1, 0, None));
    assert_eq!(r.string(), "Second level");
    assert_eq!(r.string(), "maps/test.bsp");
    while r.byte() != 0 {}
    while r.byte() != 0 {}
    // `(byte)atoi("300")` is 44.
    assert_eq!((r.byte(), r.byte(), r.byte()), (32, 44, 44), "svc_cdtrack");
    assert_eq!(r.byte(), 36, "svc_midi_name");
    assert_eq!(r.string(), "casa1");
    assert_eq!(r.byte(), 5, "svc_setview");
    assert_eq!(r.short(), 1);
    assert_eq!((r.byte(), r.byte()), (25, 1));
    // The keys are no fields: the entity is spawned without a complaint.
    assert_eq!(run.world.float(FIRST, "frags"), 0.0);
}

// spec H2-13.5: an index outside 1 to the strings' count names the world's netname; the game
// type reads coop and deathmatch truncated, and a deathmatch carries the king of the hill, 0
#[test]
fn hexen2_serverinfo_falls_back_to_the_netname() {
    for (message, settings, game, king) in [
        ("3", &[][..], 0, None),
        ("0", &[("deathmatch", "1")][..], 1, Some(0)),
        (
            "0.9",
            &[("deathmatch", "1"), ("coop", "0.5")][..],
            1,
            Some(0),
        ),
    ] {
        let source = format!(
            "void() worldspawn = {{ self.message = {message}; self.netname = \"Fallback\"; }};\n"
        );
        let mut run = connected(&source, "", hexen2_host(settings));
        let packets = run.packets();
        let mut r = Reader::new(&packets[0]);
        let (_, _, _, kind, kept) = serverinfo_head(&mut r);
        assert_eq!((kind, kept), (game, king), "{message} {settings:?}");
        assert_eq!(r.string(), "Fallback", "{message}");
    }
}

/// The reliable bytes `run`'s client was sent since the last read, every packet joined.
fn sent(run: &mut Running) -> Vec<u8> {
    run.world.take_messages(ClientId::FIRST).packets.concat()
}

/// Whether `bytes` hold `svc_updateclass` for slot 0 with `class`.
fn updates_class(bytes: &[u8], class: u8) -> bool {
    bytes.windows(3).any(|w| w == [SVC_UPDATECLASS, 0, class])
}

// spec H2-13.6: the client sends its class before its colours; the spawn message lists each
// slot's class after its name; the spawned player's edict has its slot's class
#[test]
fn hexen2_clients_bring_their_class() {
    let source = "void() ClassChangeWeapon = { self.frags = self.frags + 1; };\n";
    let mut run = connected(source, "", hexen2_host(&[("_cl_playerclass", "3")]));
    let all = sent(&mut run);
    assert!(updates_class(&all, 3), "{all:?}");
    // The spawn message's svc_updatename for slot 0, then its class.
    let name = all
        .windows(2)
        .position(|w| w == [13, 0])
        .expect("svc_updatename");
    let end = name + 2 + all[name + 2..].iter().position(|&b| b == 0).unwrap();
    assert_eq!(all[end + 1..end + 4], [SVC_UPDATECLASS, 0, 3]);
    assert_eq!(run.world.float(1, "playerclass"), 3.0);
}

// spec H2-13.6: playerclass from a client: a class from 0 to 5; the Demoness needs the mission
// pack and progs 1.12; a client with a class keeps its edict's; ClassChangeWeapon runs and
// svc_updateclass goes to every client; with no argument the local class is printed
#[test]
fn hexen2_playerclass_changes_the_class() {
    let source = "void() ClassChangeWeapon = { self.frags = self.frags + 1; };\n";
    let mut run = connected(source, "", hexen2_host(&[("_cl_playerclass", "0")]));
    run.world.take_console_output();
    sent(&mut run);
    let say = |run: &mut Running, text: &str| -> (Vec<u8>, Vec<u8>) {
        run.world.client_command(ClientId::FIRST, text);
        run.frames(1, 0.1).unwrap();
        (sent(run), run.world.take_console_output().concat())
    };
    let frags = run.world.float(1, "frags");
    for refused in ["playerclass 6", "playerclass -1"] {
        let (_, console) = say(&mut run, refused);
        assert_eq!(console, b"Invalid player class.", "{refused}");
        assert_eq!(run.world.float(1, "frags"), frags, "{refused}");
    }
    let (_, console) = say(&mut run, "playerclass 5");
    assert_eq!(
        console,
        b"That class is only available in the mission pack."
    );
    let (bytes, _) = say(&mut run, "playerclass 4.7");
    assert!(updates_class(&bytes, 4), "{bytes:?}");
    assert_eq!(run.world.float(1, "playerclass"), 4.7);
    assert_eq!(run.world.float(1, "frags"), frags + 1.0);
    // A class already held keeps the edict's.
    let (bytes, _) = say(&mut run, "playerclass 2");
    assert!(updates_class(&bytes, 4), "{bytes:?}");
    let (_, console) = say(&mut run, "playerclass");
    assert_eq!(console, b"\"playerclass\" is 0 (\"unknown\")");
    let options = LoadOptions {
        edition: GameEdition::Hexen2 {
            edition: Hexen2Edition::Registered,
            mission_pack: MissionPack::Present,
        },
        ..hexen2_host(&[("_cl_playerclass", "2")])
    };
    let mut run = connected(source, "", options);
    run.world.take_console_output();
    let (_, console) = say(&mut run, "playerclass 5");
    assert_eq!(console, b"progs.dat in use doesn't support that class.");
    let (_, console) = say(&mut run, "playerclass");
    assert_eq!(console, b"\"playerclass\" is 2 (\"Crusader\")");
}

// spec H2-13.6: one argument is the class, quotes and all removed; a client with a class keeps
// its edict's when that is not 0, else its own; only Hexen II's clients have the command
#[test]
fn hexen2_playerclass_prefers_the_edict() {
    // The edict's class trails the client's by one change.
    let source = "void() ClassChangeWeapon = { self.frags = self.frags + 1; \
        self.playerclass = self.frags - 1; };\n";
    let mut run = connected(source, "", hexen2_host(&[("_cl_playerclass", "0")]));
    sent(&mut run);
    let mut say = |text: &str| -> Vec<u8> {
        run.world.client_command(ClientId::FIRST, text);
        run.frames(1, 0.1).unwrap();
        sent(&mut run)
    };
    assert!(updates_class(&say("playerclass \"1\""), 1));
    // The edict's 0, the client's 1.
    assert!(updates_class(&say("playerclass 2"), 1));
    // The edict's 1, the client's 1.
    assert!(updates_class(&say("playerclass 3"), 1));
    // The edict's 2, the client's 1.
    assert!(updates_class(&say("playerclass 4"), 2));
    let source = "void() ClassChangeWeapon = { self.frags = self.frags + 1; };\n";
    let mut run = running_with(&ledge(), source, "", Vec::new(), LoadOptions::default());
    run.connect();
    run.world.client_command(ClientId::FIRST, "playerclass 3");
    run.frames(1, 0.1).unwrap();
    assert_eq!(run.world.float(1, "frags"), 0.0);
}

// spec H2-13.6: the Demoness is refused only while the server is active with another progs;
// progs 1.12's CRC takes her
#[test]
fn hexen2_demoness_needs_progs_112() {
    let source = "void() ClassChangeWeapon = { };\n";
    let options = LoadOptions {
        edition: GameEdition::Hexen2 {
            edition: Hexen2Edition::Registered,
            mission_pack: MissionPack::Present,
        },
        ..hexen2_host(&[("_cl_playerclass", "0")])
    };
    let mut run = connected(source, "", options);
    sent(&mut run);
    run.world.builtins.messages.crc.header = H2_PROGS_V112_CRC;
    run.world.client_command(ClientId::FIRST, "playerclass 5");
    run.frames(1, 0.1).unwrap();
    assert!(updates_class(&sent(&mut run), 5));
}

/// The client's place, in the open above the floor, and a thing on the floor that the
/// tests change: model 1, the map's own, with a frame, skin, scale, light and drawflags.
const SCENE: &str = "\
void() PutClientInServer = { self.flags = 8; self.view_ofs = '0 0 20'; \
    setorigin(self, '0 0 40'); };
void() thing = { setmodel(self, \"maps/test.bsp\"); self.frame = 3; self.skin = 1; \
    self.scale = 0.5; self.abslight = 0.25; self.drawflags = 4; self.colormap = 2; \
    self.effects = 8; self.angles = '0 90 0'; };
";

/// The thing's edict.
const THING: usize = FIRST;

/// One entity update of a Hexen II datagram: the edict, its bits and the bytes after them.
#[derive(Debug, PartialEq)]
struct Update {
    number: usize,
    bits: i32,
    fields: Vec<u8>,
}

/// What `SV_PrepareClientEntities` wrote: the frame and the sequence, the updates and the
/// edicts removed.
#[derive(Debug, PartialEq)]
struct Prepared {
    frame: u8,
    sequence: u8,
    updates: Vec<Update>,
    removed: Vec<i16>,
}

impl Prepared {
    /// The update of edict `number`.
    fn of(&self, number: usize) -> Option<&Update> {
        self.updates.iter().find(|update| update.number == number)
    }
}

/// The bytes each field Hexen II's update bits name takes, in the order they are written.
const FIELDS: [(i32, usize); 13] = [
    (1 << 10, 2),
    (1 << 6, 1),
    (1 << 19, 1),
    (1 << 16, 2),
    (1 << 17, 1),
    (1 << 1, 2),
    (1 << 8, 1),
    (1 << 2, 2),
    (1 << 4, 1),
    (1 << 3, 2),
    (1 << 9, 1),
    (1 << 18, 2),
    (0, 0),
];

/// Reads what [`prepare`] wrote.
fn read_prepared(bytes: &[u8]) -> Prepared {
    let mut r = Reader::new(bytes);
    assert_eq!(r.byte(), 47, "svc_reference");
    let (frame, sequence) = (r.byte(), r.byte());
    let mut updates = Vec::new();
    loop {
        let first = r.byte();
        if first == 48 {
            break;
        }
        assert_ne!(first & 128, 0, "U_SIGNAL");
        let mut bits = i32::from(first & 127);
        if bits & 1 != 0 {
            bits |= i32::from(r.byte()) << 8;
        }
        if bits & (1 << 15) != 0 {
            bits |= i32::from(r.byte()) << 16;
        }
        let number = if bits & (1 << 14) != 0 {
            usize::try_from(r.short()).unwrap()
        } else {
            usize::from(r.byte())
        };
        let mut fields = Vec::new();
        for (bit, size) in FIELDS {
            if bits & bit != 0 {
                for _ in 0..size {
                    fields.push(r.byte());
                }
            }
        }
        updates.push(Update {
            number,
            bits,
            fields,
        });
    }
    let count = r.byte();
    let removed = (0..count).map(|_| r.short()).collect();
    assert!(r.done());
    Prepared {
        frame,
        sequence,
        updates,
        removed,
    }
}

/// The scene with `settings`, its client connected.
fn scene(settings: &[(&str, &str)], more: &str) -> Running {
    let source = format!("{SCENE}{more}");
    let entities = entity("thing", "10 20 30", "");
    connected(&source, &entities, hexen2_host(settings))
}

/// Runs `body` on a call into `run`'s world.
fn with_call<T>(run: &mut Running, body: impl FnOnce(&mut SimCall<'_, '_, '_>) -> T) -> T {
    let progs = Progs::read_with(&run.progs, ReadOptions::UNCHECKED).unwrap();
    run.world.with_call(&progs, body)
}

/// Client 0's entities, `SV_PrepareClientEntities` run once.
fn prepare(run: &mut Running) -> Prepared {
    let mut msg = run
        .world
        .builtins
        .messages
        .message(NET_MAX_DATAGRAM, Overflow::Fatal);
    with_call(run, |call| call.hexen2_entities(ClientId::FIRST, &mut msg)).unwrap();
    read_prepared(&msg.take())
}

/// Client 0's frames.
fn frames(run: &mut Running) -> &mut EntityFrames {
    &mut run
        .world
        .builtins
        .messages
        .clients
        .get_mut(ClientId::FIRST)
        .and_then(|slot| slot.hexen2_mut())
        .unwrap()
        .entities
}

/// The client's move arrives with its `clc_frame`.
fn acknowledge(run: &mut Running) {
    frames(run).read_acknowledgement();
}

/// Bits of the updates.
const U_MOREBITS: i32 = 1;
const U_ORIGIN3: i32 = 1 << 3;
const U_FRAME: i32 = 1 << 6;
const U_CLEAR_ENT: i32 = 1 << 11;
const U_LONGENTITY: i32 = 1 << 14;
const U_MOREBITS2: i32 = 1 << 15;
const U_EFFECTS: i32 = 1 << 17;
const U_COLORMAP: i32 = 1 << 19;

// spec H2-13.10: a client that acknowledged nothing starts a sequence at frame 1; frames
// unacknowledged move on to the sixth and stay there; an acknowledged frame starts the next
// sequence; an acknowledgement of frame 0, 6 or 255 starts it too, one of another frame
// moves the frame on; the sequence is a byte
// spec H2-13.13: the client acknowledges the first frame of each sequence it reads, once it
// has read an update
#[test]
fn hexen2_entities_follow_the_acknowledged_frame() {
    let mut run = scene(&[], "");
    let mut seen = Vec::new();
    for _ in 0..7 {
        let prepared = prepare(&mut run);
        seen.push((prepared.frame, prepared.sequence));
    }
    assert_eq!(
        seen,
        [(1, 1), (2, 1), (3, 1), (4, 1), (5, 1), (6, 1), (6, 1)]
    );
    acknowledge(&mut run);
    let prepared = prepare(&mut run);
    assert_eq!((prepared.frame, prepared.sequence), (1, 2));
    acknowledge(&mut run);
    assert_eq!(
        (frames(&mut run).last_frame, frames(&mut run).last_sequence),
        (1, 2)
    );
    for (last_frame, current_frame, expected) in [
        (0, 3, (1, 3)),
        (6, 3, (1, 3)),
        (255, 3, (1, 3)),
        (254, 3, (4, 2)),
        (254, 6, (6, 2)),
        (4, 3, (4, 2)),
        (3, 3, (1, 3)),
    ] {
        let state = frames(&mut run);
        state.last_frame = last_frame;
        state.current_frame = current_frame;
        state.last_sequence = 2;
        state.current_sequence = 2;
        let prepared = prepare(&mut run);
        assert_eq!(
            (prepared.frame, prepared.sequence),
            expected,
            "{last_frame} {current_frame}"
        );
    }
    let state = frames(&mut run);
    state.last_frame = 0;
    state.last_sequence = 255;
    state.current_sequence = 255;
    assert_eq!(prepare(&mut run).sequence, 0);
    // A client not yet signed on sends no acknowledgement.
    let mut run = scene(&[("sv_update_player", "0"), ("sv_update_misc", "0")], "");
    let prepared = prepare(&mut run);
    assert!(prepared.updates.is_empty());
    acknowledge(&mut run);
    assert_eq!(frames(&mut run).last_frame, 254);
    // Within a sequence the client keeps acknowledging its first frame.
    let mut run = scene(&[], "");
    for _ in 0..3 {
        prepare(&mut run);
    }
    acknowledge(&mut run);
    assert_eq!(frames(&mut run).last_frame, 1);
}

/// `U_ORIGIN1`, `U_ANGLE2`, `U_NOLERP`, `U_SKIN` and `U_SCALE`.
const U_ORIGIN1: i32 = 1 << 1;
const U_ANGLE2: i32 = 1 << 4;
const U_NOLERP: i32 = 1 << 5;
const U_SKIN: i32 = 1 << 16;
const U_SCALE: i32 = 1 << 18;

// spec H2-13.12: the skin goes with the drawflags, the scale with the abslight, each in the
// third byte of bits; an angle that differs is sent, MOVETYPE_STEP is U_NOLERP, and an origin
// moved back past the tolerance is sent
#[test]
fn hexen2_entities_send_skin_scale_and_origin() {
    let mut run = scene(&[], "");
    prepare(&mut run);
    acknowledge(&mut run);
    run.world.set_float_field(THING, "skin", 3.0);
    let prepared = prepare(&mut run);
    let thing = prepared.of(THING).unwrap();
    assert_eq!(thing.bits, U_MOREBITS | U_MOREBITS2 | U_SKIN);
    assert_eq!(thing.fields, [3, 4], "the skin, then the drawflags");
    acknowledge(&mut run);
    run.world.set_float_field(THING, "drawflags", 6.0);
    let prepared = prepare(&mut run);
    assert_eq!(
        prepared.of(THING).unwrap().fields,
        [3, 6],
        "the drawflags alone"
    );
    acknowledge(&mut run);
    with_call(&mut run, |call| {
        call.set_vector(THING, "angles", Vec3::new(0.0, 45.0, 0.0))
    });
    let prepared = prepare(&mut run);
    let thing = prepared.of(THING).unwrap();
    // 45 degrees is 32 of 256.
    assert_eq!(
        (thing.bits, thing.fields.as_slice()),
        (U_ANGLE2, [32].as_slice())
    );
    acknowledge(&mut run);
    // MOVETYPE_STEP sends U_NOLERP each frame.
    run.world.set_float_field(THING, "movetype", 4.0);
    for _ in 0..2 {
        assert_eq!(prepare(&mut run).of(THING).unwrap().bits, U_NOLERP);
        acknowledge(&mut run);
    }
    run.world.set_float_field(THING, "movetype", 0.0);
    run.world.set_float_field(THING, "scale", 1.0);
    let prepared = prepare(&mut run);
    let thing = prepared.of(THING).unwrap();
    assert_eq!(thing.bits, U_MOREBITS | U_MOREBITS2 | U_SCALE);
    // 1.0 * 100, then 0.25 * 255.
    assert_eq!(thing.fields, [100, 63]);
    acknowledge(&mut run);
    with_call(&mut run, |call| {
        call.set_vector(THING, "origin", Vec3::new(5.0, 20.0, 30.0))
    });
    let prepared = prepare(&mut run);
    assert_eq!(prepared.of(THING).unwrap().bits, U_ORIGIN1);
}

// spec H2-13.11: the fat PVS is taken at the client's origin plus its view_ofs, or at its
// cameramode's origin; an edict in no leaf of it, or with model index 0, is removed, the
// client's own edict always sent
#[test]
fn hexen2_entities_send_what_the_eye_sees() {
    let mut run = scene(&[], "");
    let leafs = run.world.builtins.collision.leafs_of(THING).to_vec();
    assert!(!leafs.is_empty());
    let row = 64;
    let mut seen = vec![0_u8; row];
    for leaf in &leafs {
        let leaf = usize::try_from(*leaf).unwrap();
        seen[leaf >> 3] |= 1 << (leaf & 7);
    }
    let unseen = seen.iter().map(|byte| !byte).collect();
    // Past 25 on every axis is leaf 1, which sees the thing; anywhere else leaf 2, which
    // sees everything but it.
    run.world.builtins.messages.vis = Vis {
        nodes: vec![(0, [1, -3]), (1, [2, -3]), (2, [-2, -3])],
        planes: vec![
            (Vec3::new(1.0, 0.0, 0.0), 25.0),
            (Vec3::new(0.0, 1.0, 0.0), 25.0),
            (Vec3::new(0.0, 0.0, 1.0), 25.0),
        ],
        leafs: vec![CONTENTS_SOLID, CONTENTS_EMPTY, CONTENTS_EMPTY],
        pvs: Pvs::of_rows(&[Vec::new(), seen, unseen]),
        phs: Vec::new(),
        row,
    };
    // The eye at 40.25 on each axis; the origin less, or times, the view_ofs is not.
    with_call(&mut run, |call| {
        call.set_vector(1, "origin", Vec3::splat(0.25));
        call.set_vector(1, "view_ofs", Vec3::splat(40.0));
    });
    // Whether the thing is sent, and what is removed: never the client.
    let thing = i16::try_from(THING).unwrap();
    let sent = |run: &mut Running| {
        let prepared = prepare(run);
        acknowledge(run);
        (prepared.of(THING).is_some(), prepared.removed)
    };
    assert_eq!(sent(&mut run), (true, vec![]));
    // The camera at the thing, at 10 20 30: leaf 2.
    with_call(&mut run, |call| call.set_entity(1, "cameramode", THING));
    assert_eq!(sent(&mut run), (false, vec![thing]));
    with_call(&mut run, |call| call.set_entity(1, "cameramode", 0));
    assert_eq!(sent(&mut run), (true, vec![]));
    // A model but no model index.
    run.world.set_float_field(THING, "modelindex", 0.0);
    assert_eq!(sent(&mut run), (false, vec![thing]));
}

// spec H2-13.12: an update sends what differs from the reference frame, or the baseline for
// an edict the client does not have, its bytes in order; an edict unchanged is not sent; one
// no longer visible goes in svc_clear_edicts
// spec H2-13.11: an edict with EF_NODRAW is removed, the client's own edict always sent
#[test]
fn hexen2_entities_send_what_changed() {
    let mut run = scene(&[], "");
    let prepared = prepare(&mut run);
    // The client's origin moved and its colormap is not its baseline's own number.
    let client = prepared.of(1).unwrap();
    assert_eq!(
        client.bits,
        U_MOREBITS | U_MOREBITS2 | U_ORIGIN3 | U_COLORMAP
    );
    assert_eq!(client.fields, [0, 64, 1]);
    let thing = prepared.of(THING).unwrap();
    assert_eq!(
        thing.bits,
        U_MOREBITS | U_MOREBITS2 | U_COLORMAP | U_EFFECTS
    );
    assert_eq!(thing.fields, [2, 8]);
    assert!(prepared.removed.is_empty());
    acknowledge(&mut run);
    let prepared = prepare(&mut run);
    assert!(prepared.updates.is_empty(), "{prepared:?}");
    run.world.set_float_field(THING, "frame", 260.0);
    acknowledge(&mut run);
    let prepared = prepare(&mut run);
    assert_eq!(prepared.of(THING).unwrap().bits, U_FRAME);
    // The frame's byte, 260 & 255.
    assert_eq!(prepared.of(THING).unwrap().fields, [4]);
    acknowledge(&mut run);
    // A byte kept is not the float it came from: 260 is sent each frame.
    assert_eq!(prepare(&mut run).of(THING).unwrap().bits, U_FRAME);
    run.world.set_float_field(THING, "effects", 128.0);
    acknowledge(&mut run);
    let prepared = prepare(&mut run);
    assert_eq!(prepared.removed, [i16::try_from(THING).unwrap()]);
    assert_eq!(prepared.of(THING), None);
    acknowledge(&mut run);
    let prepared = prepare(&mut run);
    assert!(prepared.removed.is_empty(), "removed once");
}

/// Clears the thing's edict, as a new allocation would, and gives it its model and place
/// again.
fn clear_thing(run: &mut Running) {
    with_call(run, |call| {
        call.context
            .machine()
            .edicts_mut()
            .clear_edict(qc_edict::EdictNumber::new(THING));
        let model = call.entity_raw(0, "model");
        call.set_entity_raw(THING, "model", model);
        call.set_float(THING, "modelindex", 1.0);
        call.set_vector(THING, "origin", Vec3::new(10.0, 20.0, 30.0));
    });
}

// spec H2-13.11: an edict cleared since its baseline is sent whole and cleared, from zeros,
// until the client has acknowledged it twice; after that the reference stands, and an edict
// that comes back into view starts from its baseline, all zeros once it was cleared
// spec H2-5.4: clearing an edict clears its baseline
#[test]
fn hexen2_entities_clear_new_edicts() {
    let mut run = scene(&[], "");
    prepare(&mut run);
    acknowledge(&mut run);
    clear_thing(&mut run);
    // The origin's three coordinates and the model, from zeros.
    let whole = U_MOREBITS | U_CLEAR_ENT | (1 << 10) | (1 << 1) | (1 << 2) | U_ORIGIN3;
    for _ in 0..2 {
        let prepared = prepare(&mut run);
        assert_eq!(prepared.of(THING).unwrap().bits, whole, "{prepared:?}");
        assert_eq!(
            prepared.of(THING).unwrap().fields,
            [1, 0, 80, 0, 160, 0, 240, 0]
        );
        acknowledge(&mut run);
    }
    for _ in 0..3 {
        let prepared = prepare(&mut run);
        assert_eq!(prepared.of(THING), None, "{prepared:?}");
        acknowledge(&mut run);
    }
    run.world.set_float_field(THING, "effects", 128.0);
    prepare(&mut run);
    acknowledge(&mut run);
    run.world.set_float_field(THING, "effects", 0.0);
    let prepared = prepare(&mut run);
    assert_eq!(
        prepared.of(THING).unwrap().bits,
        U_MOREBITS | (1 << 10) | (1 << 1) | (1 << 2) | U_ORIGIN3
    );
    // Unacknowledged, the cleared edict stays cleared in each frame.
    let mut run = scene(&[], "");
    clear_thing(&mut run);
    for _ in 0..4 {
        let bits = prepare(&mut run).of(THING).unwrap().bits;
        assert_ne!(bits & U_CLEAR_ENT, 0);
    }
}

// spec H2-13.11: sv_update_player, sv_update_monsters, sv_update_missiles and sv_update_misc
// send their kind of edict in each sequence their value divides, none at 0; an edict not sent
// keeps its entry, and one the client has none of gets none
#[test]
fn hexen2_entities_send_each_kind_at_its_rate() {
    let mut run = scene(&[("sv_update_misc", "2")], "");
    let prepared = prepare(&mut run);
    assert_eq!(prepared.sequence, 1);
    assert!(prepared.of(1).is_some());
    assert_eq!(prepared.of(THING), None);
    acknowledge(&mut run);
    let prepared = prepare(&mut run);
    assert_eq!(prepared.sequence, 2);
    assert!(prepared.of(THING).is_some());
    run.world.set_float_field(THING, "frame", 9.0);
    acknowledge(&mut run);
    let prepared = prepare(&mut run);
    assert_eq!((prepared.sequence, prepared.of(THING)), (3, None));
    assert!(prepared.removed.is_empty());
    acknowledge(&mut run);
    let prepared = prepare(&mut run);
    assert_eq!(prepared.of(THING).unwrap().bits, U_FRAME);
    for (flags, movetype, setting) in [
        (32.0, 0.0, "sv_update_monsters"),
        (0.0, 9.0, "sv_update_missiles"),
        (0.0, 11.0, "sv_update_missiles"),
        (0.0, 10.0, "sv_update_missiles"),
        (8.0, 9.0, "sv_update_player"),
    ] {
        let mut run = scene(&[(setting, "0")], "");
        run.world.set_float_field(THING, "flags", flags);
        run.world.set_float_field(THING, "movetype", movetype);
        let prepared = prepare(&mut run);
        assert_eq!(prepared.of(THING), None, "{setting}");
        let mut run = scene(&[("sv_update_misc", "0")], "");
        run.world.set_float_field(THING, "flags", flags);
        run.world.set_float_field(THING, "movetype", movetype);
        let prepared = prepare(&mut run);
        assert!(prepared.of(THING).is_some(), "{setting}");
    }
}

// spec H2-13.12: a flag in the top byte is the error naming the class; a class-dependent
// model takes the client's class as its fifth byte from the end
// spec H2-13.9: a model not precached prints its name and is 0
#[test]
fn hexen2_entities_check_flags_and_classes() {
    let mut run = scene(&[], "");
    run.world.set_float_field(THING, "flags", 16_777_216.0);
    let mut msg = run
        .world
        .builtins
        .messages
        .message(NET_MAX_DATAGRAM, Overflow::Fatal);
    let error = with_call(&mut run, |call| {
        call.hexen2_entities(ClientId::FIRST, &mut msg)
    })
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Invalid flags setting for class thing"),
        "{error}"
    );
    let mut run = scene(&[("_cl_playerclass", "2")], "");
    run.world.set_float_field(THING, "flags", 2_097_152.0);
    run.world.take_console_output();
    let prepared = prepare(&mut run);
    assert_eq!(
        run.world.take_console_output().concat(),
        b"SV_ModelIndex: model maps/tes2.bsp not precached"
    );
    let thing = prepared.of(THING).unwrap();
    assert_ne!(thing.bits & (1 << 10), 0);
    assert_eq!(thing.fields.get(..2), Some(&[0, 0][..]));
}

// spec H2-13.12: an edict from 256 on is sent as a short; a frame keeps at most 150 entries
#[test]
fn hexen2_entities_fill_one_frame() {
    let spawn = |hidden: u32, shown: u32| {
        format!(
            "void() worldspawn = {{ local float i; local entity e; \
             while (i < {total}) {{ e = spawn(); setmodel(e, \"maps/test.bsp\"); \
             if (i < {hidden}) e.effects = 128; i = i + 1; }} }};\n",
            total = hidden + shown,
        )
    };
    let mut run = scene(&[], &spawn(223, 30));
    let prepared = prepare(&mut run);
    // The client, the 30 shown, 255 to 284 as worldspawn spawned them first, and the thing.
    assert_eq!(prepared.updates.len(), 32);
    assert_eq!(prepared.of(254), None);
    assert_eq!(prepared.of(255).unwrap().bits & U_LONGENTITY, 0);
    assert_ne!(prepared.of(256).unwrap().bits & U_LONGENTITY, 0);
    assert_eq!(prepared.updates.last().unwrap().number, THING + 253);
    let mut run = scene(&[], &spawn(0, 200));
    let prepared = prepare(&mut run);
    assert_eq!(prepared.updates.len(), 150);
    acknowledge(&mut run);
    let prepared = prepare(&mut run);
    assert!(prepared.updates.is_empty());
}

// spec H2-5.4: a client dropped from a Hexen II server has its edict cleared; Quake's keeps it
#[test]
fn hexen2_dropped_clients_are_cleared() {
    let mut run = scene(&[], "");
    let progs = Progs::read_with(&run.progs, ReadOptions::UNCHECKED).unwrap();
    assert_eq!(run.world.vector(1, "origin"), [0.0, 0.0, 40.0]);
    run.world.disconnect(&progs, ClientId::FIRST).unwrap();
    assert_eq!(run.world.vector(1, "origin"), [0.0; 3]);
    let source = "void() PutClientInServer = { self.origin = '0 0 40'; };\n";
    let mut run = running_with(&ledge(), source, "", Vec::new(), LoadOptions::default());
    run.connect();
    let progs = Progs::read_with(&run.progs, ReadOptions::UNCHECKED).unwrap();
    run.world.disconnect(&progs, ClientId::FIRST).unwrap();
    assert_eq!(run.world.vector(1, "origin"), [0.0, 0.0, 40.0]);
}

/// Client 0's client data, `SV_WriteClientdataToMessage` run once, and what went to its
/// reliable message.
fn clientdata(run: &mut Running) -> (Vec<u8>, Vec<u8>) {
    sent(run);
    let mut msg = run
        .world
        .builtins
        .messages
        .message(NET_MAX_DATAGRAM, Overflow::Fatal);
    with_call(run, |call| {
        call.write_clientdata(1, &mut msg, Inventory::ClientMessage)
    })
    .unwrap();
    let reliable = run
        .world
        .builtins
        .messages
        .clients
        .get_mut(ClientId::FIRST)
        .unwrap()
        .message
        .take();
    (msg.take(), reliable)
}

/// The view bits of every field, `send_all_v`'s.
const SEND_ALL: u16 = 29_183;
/// `SU_IDEALPITCH`, `SU_VELOCITY1`, `SU_WEAPON` and `SU_IDEALROLL`.
const SU_IDEALPITCH: i16 = 2;
const SU_VELOCITY1: i16 = 32;
const SU_WEAPON: i16 = 16_384;
const SU_IDEALROLL: i16 = 256;

// spec H2-13.14: each view field that differs from the last sent sets its own bit, the punch
// and the velocity each axis, written in their order; FL_ONGROUND sets the ground's; the turn
// adds each view field in order, one each third client data, round again after the twelfth
#[test]
fn hexen2_clientdata_sends_each_view_field() {
    let entities = entity("thing", "10 20 30", "");
    let mut run = hexen2_with(
        &hexen2_ledge(),
        SCENE,
        &entities,
        Vec::new(),
        hexen2_host(&[]),
    );
    run.connect();
    sent(&mut run);
    with_call(&mut run, |call| {
        call.set_vector(1, "punchangle", Vec3::new(1.0, 2.0, 3.0));
        call.set_vector(1, "velocity", Vec3::new(16.0, 32.0, 48.0));
    });
    // The second client data, the spawn's the first.
    let (data, _) = clientdata(&mut run);
    assert_eq!(data, [15, 252, 0, 1, 1, 2, 2, 3, 3]);
    // The third: nothing changed, the turn's ideal pitch.
    let (data, _) = clientdata(&mut run);
    assert_eq!(data, [15, 2, 0, 0]);
    for (name, value) in [
        ("idealpitch", 5.0),
        ("idealroll", 6.0),
        ("weaponframe", 7.0),
        ("armorvalue", 8.0),
    ] {
        run.world.set_float_field(1, name, value);
    }
    with_call(&mut run, |call| {
        call.set_vector(1, "view_ofs", Vec3::new(0.0, 0.0, 9.0))
    });
    let (data, _) = clientdata(&mut run);
    // SU_VIEWHEIGHT, SU_IDEALPITCH, SU_IDEALROLL, SU_WEAPONFRAME and SU_ARMOR.
    assert_eq!(data, [15, 3, 49, 9, 5, 6, 7, 8]);
    // On the ground, SV_SetIdealPitch levels the ideal pitch to 0, which is sent too.
    run.world.set_float_field(1, "flags", 8.0 + 512.0);
    let (data, _) = clientdata(&mut run);
    assert_eq!(data, [15, 2, 4, 0]);
    let mut turn = Vec::new();
    for n in 6..=41 {
        let (data, _) = clientdata(&mut run);
        let mut r = Reader::new(&data);
        assert_eq!(r.byte(), 15);
        let bits = r.short();
        assert_eq!(bits & SU_ONGROUND, SU_ONGROUND, "{n}");
        if n % 3 == 0 {
            turn.push(bits & !SU_ONGROUND);
        } else {
            assert_eq!(bits, SU_ONGROUND, "{n}");
        }
    }
    assert_eq!(turn, [256, 32, 64, 128, 4, 8, 16, 4096, 8192, 16_384, 1, 2]);
}

/// `SU_ONGROUND`.
const SU_ONGROUND: i16 = 1024;

// spec H2-13.14: the spawn message's client data sends every view field, then the whole
// inventory, its eight bytes of bits all set; after that only what differs from the last
// sent, a field in turn each third time, and svc_update_inv on the client's message only for
// an inventory that changed
#[test]
fn hexen2_clientdata_sends_what_changed() {
    let entities = entity("thing", "10 20 30", "");
    let mut run = hexen2_with(
        &hexen2_ledge(),
        SCENE,
        &entities,
        Vec::new(),
        hexen2_host(&[]),
    );
    run.connect();
    let all = sent(&mut run);
    let [low, high] = SEND_ALL.to_le_bytes();
    let at = all
        .windows(3)
        .position(|w| w == [15, low, high])
        .expect("svc_clientdata");
    // The view height, then 12 bytes of zeros, then the inventory.
    let inventory = at + 3 + 13;
    assert_eq!(all.get(at + 3), Some(&20));
    assert_eq!(
        all.get(inventory..inventory + 10),
        Some(&[49, 255, 255, 255, 255, 255, 255, 255, 255, 255][..])
    );
    // 2 + 8 + 4 + 15 + 4 + 4 + 1 + 1 + 4 + 1 + 4 bytes of the first set, 4 + 4 + 4 + 4 + 4 +
    // 8 + 2 + 1 + 4 of the second, 8 of the objectives.
    assert_eq!(
        all.get(inventory + 10 + 48 + 35 + 8),
        Some(&25),
        "svc_signonnum"
    );
    let (data, reliable) = clientdata(&mut run);
    assert_eq!(data, [15, 0, 0]);
    assert!(reliable.is_empty());
    run.world.set_float_field(1, "health", 300.0);
    run.world.set_float_field(1, "velocity", 40.0);
    let (data, reliable) = clientdata(&mut run);
    // The third client data adds the second field of the turn, the ideal pitch.
    let mut r = Reader::new(&data);
    assert_eq!((r.byte(), r.short()), (15, SU_IDEALPITCH | SU_VELOCITY1));
    assert_eq!((r.byte(), r.byte()), (0, 2));
    assert_eq!(reliable, [49, 1, 1, 44, 1]);
    run.world
        .builtins
        .mock
        .engine_mut()
        .objectives
        .set_masks([4, 0]);
    let (_, reliable) = clientdata(&mut run);
    assert_eq!(reliable, [49, 64, 64, 4, 0, 0, 0]);
    assert!(clientdata(&mut run).1.is_empty());
    let model = with_call(&mut run, |call| call.entity_raw(0, "model"));
    with_call(&mut run, |call| {
        call.set_entity_raw(1, "weaponmodel", model)
    });
    // The sixth adds the third of the turn, the ideal roll.
    let (data, _) = clientdata(&mut run);
    let mut r = Reader::new(&data);
    assert_eq!((r.byte(), r.short()), (15, SU_WEAPON | SU_IDEALROLL));
    assert_eq!((r.byte(), r.short()), (0, 1));
}

// spec H2-13.14: a new game's objectives are 0, and in a deathmatch not coop the second
// mask's top bit
#[test]
fn hexen2_objectives_start_by_the_game() {
    for (settings, second) in [
        (&[][..], 0),
        (&[("deathmatch", "1")][..], 0x8000_0000),
        (&[("deathmatch", "1"), ("coop", "1")][..], 0),
    ] {
        let run = scene(settings, "");
        assert_eq!(
            run.world.builtins.mock.engine().objectives.masks(),
            [0, second],
            "{settings:?}"
        );
    }
}

// spec H2-13.14: Hexen II's ideal pitch leaves a flying player's alone, and puts the player's
// hull back after its traces
// spec NET-4.2: a player on the ground over a flat floor has an ideal pitch of 0
#[test]
fn hexen2_ideal_pitch_skips_flyers() {
    for (movetype, pitch) in [(3.0, 0.0), (5.0, 7.0)] {
        let mut run = scene(&[], "");
        run.world.set_float_field(1, "flags", 512.0);
        run.world.set_float_field(1, "movetype", movetype);
        run.world.set_float_field(1, "idealpitch", 7.0);
        run.world.set_float_field(1, "hull", 3.0);
        clientdata(&mut run);
        assert_eq!(run.world.float(1, "idealpitch"), pitch, "{movetype}");
        assert_eq!(run.world.float(1, "hull"), 3.0);
    }
}

/// The message builtins of Hexen II's that write what Quake's do not, a precache of `a.wav`
/// then 260 more sounds, and a static entity and an ambient sound in the signon.
fn message_builtins() -> String {
    let precaches: String = (0..260).fold(String::new(), |mut all, n| {
        write!(all, "precache_sound(\"s{n}.wav\"); ").unwrap();
        all
    });
    format!(
        "string(string s) precache_sound = #19;
entity(entity e) nextent = #47;
void(entity e, float chan, string samp, float vol, float atten) sound = #8;
void(entity e, float chan) updateSoundPos = #105;
void(entity e, float chan) stopSound = #106;
void(vector org, vector dmin, vector dmax, float color, float effect, float count) particle2 = #42;
void(vector org, vector box, float color, float effect, float count) particle3 = #85;
void(vector org, float radius, float color, float effect, float count) particle4 = #86;
void(vector mn, vector mx, vector size, vector dir, float color, float count) rain_go = #80;
void(vector org, float color, float radius, float counter) particleexplosion = #81;
void() doWhiteFlash = #104;
float(float type, ...) starteffect = #88;
void(float to, float slot) endeffect = #89;
void(vector pos, string samp, float vol, float atten) ambientsound = #74;
void(float to, float index) plaque_draw = #79;
void(float style, float value) lightstylestatic = #5;
void(entity e) makestatic = #69;
float smoke;
void() worldspawn = {{ precache_sound(\"a.wav\"); {precaches}
    local entity e; e = spawn(); setmodel(e, \"maps/test.bsp\"); e.frame = 2; e.colormap = 3;
    e.skin = 1; e.scale = 0.5; e.drawflags = 4; e.abslight = 0.5; setorigin(e, '8 16 24');
    e.angles = '0 90 0'; makestatic(e); ambientsound('8 16 24', \"s259.wav\", 0.5, 2); }};
void() noises = {{ local entity c; c = nextent(world);
    sound(c, 3, \"a.wav\", 0.5, 2); sound(c, 1, \"s259.wav\", 1, 1);
    sound(c, 2, \"misc/null.wav\", 1, 1); updateSoundPos(c, 4); stopSound(c, 5); }};
void() bursts = {{ particle2('1 2 3', '0.5 0 0', '0 0 0.25', 300, 4, 5);
    particle3('1 2 3', '7 8 9.9', 300, 4, 5); particle4('1 2 3', 12.7, 300, 4, 5);
    rain_go('8 16 24', '32 40 48', '1 2 3', '45.9 90 0', 300, 7);
    particleexplosion('1 2 3', 300, 400, 500); doWhiteFlash(); plaque_draw(2, 0);
    lightstylestatic(3, 30); }};
void() start_effects = {{ starteffect(3, '8 0 0', 300); smoke = starteffect(4, '8 0 0', '1 2 3', 0.5);
    starteffect(18, '8 0 0'); starteffect(4, '1000 0 0', '1 2 3', 0.5); }};
void() end_effects = {{ endeffect(0, smoke); endeffect(0, smoke); }};
void() end_free = {{ endeffect(0, 7); }};
void() edge_smokes = {{ starteffect(4, '250 300 40', '1 2 3', 0.5);
    starteffect(4, '250 301 40', '1 2 3', 0.5); }};
void() near_smokes = {{ starteffect(4, '100 100 40', '1 2 3', 0.5);
    starteffect(4, '100 100 40', '1 2 3', 0.5); }};
void() sparks = {{ particle2('1 2 3', '0.5 0 0', '0 0 0.25', 300, 4, 5);
    particle3('1 2 3', '7 8 9.9', 300, 4, 5); particle4('1 2 3', 12.7, 300, 4, 5); }};
void() static_style = {{ lightstylestatic(3, 30); }};
void() unheard = {{ ambientsound('8 16 24', \"nothing.wav\", 0.5, 2); }};
"
    )
}

/// Runs progs function `name` once.
fn call_named(run: &mut Running, name: &str) {
    with_call(run, |call| {
        let progs = call.context.progs();
        let function = progs
            .functions()
            .iter()
            .position(|f| progs.string(f.s_name) == Some(name.as_bytes()))
            .unwrap();
        call.run(i32::try_from(function).unwrap()).unwrap();
    });
}

/// The server's unreliable datagram, emptied, and its reliable one.
fn server_datagrams(run: &mut Running) -> (Vec<u8>, Vec<u8>) {
    let messages = &mut run.world.builtins.messages;
    (messages.datagram.take(), messages.reliable_datagram.take())
}

/// Sound `name`'s precache entry.
fn sound_index(run: &Running, name: &str) -> u8 {
    let engine = run.world.builtins.mock.engine();
    let index = engine
        .precache_index(qc_builtins::Precache::Sound, name)
        .unwrap();
    u8::try_from(index & 255).unwrap()
}

/// `8 16 24` and `1 2 3` as coordinates.
const COORDS_8_16_24: [u8; 6] = [64, 0, 128, 0, 192, 0];
const COORDS_1_2_3: [u8; 6] = [8, 0, 16, 0, 24, 0];

// spec H2-13.16: sound sends its number less 256 with SND_OVERFLOW past 255, the entity and
// channel a short; misc/null.wav stops the channel; updatesoundpos and stopsound send the
// entity and channel, the first with the entity's centre
#[test]
fn hexen2_sounds() {
    let mut run = scene(&[], &message_builtins());
    server_datagrams(&mut run);
    call_named(&mut run, "noises");
    let (datagram, _) = server_datagrams(&mut run);
    let a = sound_index(&run, "a.wav");
    let s259 = sound_index(&run, "s259.wav");
    // The client's centre, its origin 0 0 40.
    let centre = [0, 0, 0, 0, 64, 1];
    let mut expected = vec![6, 3, 127, 128, 11, 0, a];
    expected.extend(centre);
    expected.extend([6, 4, 9, 0, s259]);
    expected.extend(centre);
    expected.extend([16, 10, 0, 53, 12, 0]);
    expected.extend(centre);
    expected.extend([16, 13, 0]);
    assert_eq!(datagram, expected);
    assert!(sound_index(&run, "s259.wav") < 10, "s259.wav is past 255");
}

// spec H2-13.16: particle2's floats, particle3's bytes and particle4's radius byte, each then
// the colour short, the count and the effect; rain_go's corner, size and the direction's ints
// as angles; particleexplosion's shorts; the white flash and the plaque reliable; a static
// lightstyle to each client
#[test]
fn hexen2_particles_and_flashes() {
    let mut run = scene(&[], &message_builtins());
    server_datagrams(&mut run);
    sent(&mut run);
    call_named(&mut run, "bursts");
    let (datagram, reliable) = server_datagrams(&mut run);
    let mut expected = vec![34];
    expected.extend(COORDS_1_2_3);
    for f in [0.5_f32, 0.0, 0.0, 0.0, 0.0, 0.25] {
        expected.extend(f.to_le_bytes());
    }
    expected.extend([44, 1, 5, 4, 38]);
    expected.extend(COORDS_1_2_3);
    expected.extend([7, 8, 9, 44, 1, 5, 4, 39]);
    expected.extend(COORDS_1_2_3);
    expected.extend([12, 44, 1, 5, 4, 21]);
    // The minimum's x and y and the maximum's z, 8 16 48.
    expected.extend([64, 0, 128, 0, 128, 1]);
    expected.extend(COORDS_1_2_3);
    // 45 and 90 degrees.
    expected.extend([32, 64, 44, 1, 7, 0, 45]);
    expected.extend(COORDS_1_2_3);
    expected.extend([44, 1, 144, 1, 244, 1]);
    assert_eq!(datagram, expected);
    assert_eq!(reliable, b"\x09wf\n\x00\x2c\x00\x00");
    let message = run
        .world
        .builtins
        .messages
        .clients
        .get_mut(ClientId::FIRST)
        .unwrap()
        .message
        .take();
    assert_eq!(message, b"\x0c\x03z\x00", "the last style, z");
}

// spec H2-13.16: makestatic sends the model a short, the frame, colormap and skin, the scale,
// drawflags and abslight bytes, then each axis's coordinate and angle; ambientsound's sound
// is a short
#[test]
fn hexen2_statics() {
    let run = scene(&[], &message_builtins());
    let signon = run.world.builtins.messages.signon.bytes();
    let mut stat = vec![20, 1, 0, 2, 3, 1, 50, 4, 127];
    for (coord, angle) in [([64, 0], 0), ([128, 0], 64), ([192, 0], 0)] {
        stat.extend(coord);
        stat.push(angle);
    }
    assert!(signon.windows(stat.len()).any(|w| w == stat), "{signon:?}");
    let s259 = sound_index(&run, "s259.wav");
    let mut ambient = vec![29];
    ambient.extend(COORDS_8_16_24);
    ambient.extend([s259, 1, 127, 128]);
    assert!(
        signon.windows(ambient.len()).any(|w| w == ambient),
        "{signon:?}"
    );
}

/// The effects [`message_builtins`]' `start_effects` starts, in slots 0 to 3.
fn effect_bytes(slot: u8) -> Vec<u8> {
    let at_8 = [64, 0, 0, 0, 0, 0];
    let mut bytes = vec![42, slot];
    match slot {
        0 => {
            bytes.push(3);
            bytes.extend(at_8);
            bytes.extend(300.0_f32.to_le_bytes());
        }
        1 | 3 => {
            bytes.push(4);
            if slot == 1 {
                bytes.extend(at_8);
            } else {
                bytes.extend([64, 31, 0, 0, 0, 0]);
            }
            for f in [1.0_f32, 2.0, 3.0, 0.5, 0.0] {
                bytes.extend(f.to_le_bytes());
            }
        }
        _ => {
            bytes.push(18);
            bytes.extend(at_8);
        }
    }
    bytes
}

// spec H2-13.17: an effect started goes to the reliable datagram; with sv_ce_scale above 0 a
// kind tested goes to each active client within its distance times the scale, on its own
// datagram, which the next datagram carries after the server's and empties; endeffect of a
// taken slot sends svc_end_effect; a spawning client is sent every effect held
#[test]
fn hexen2_effects_go_where_they_are_seen() {
    let mut run = scene(&[], &message_builtins());
    server_datagrams(&mut run);
    call_named(&mut run, "start_effects");
    let (_, reliable) = server_datagrams(&mut run);
    assert_eq!(reliable, [0, 1, 2, 3].map(effect_bytes).concat());
    call_named(&mut run, "end_effects");
    assert_eq!(
        server_datagrams(&mut run).1,
        [43, 1],
        "the second end finds it free"
    );
    let held = with_call(&mut run, |call| call.hexen2_update_effects()).unwrap();
    assert_eq!(held, [0, 2, 3].map(effect_bytes).concat());
    // The spawn message carries them after the stats, before svc_setangle.
    sent(&mut run);
    with_call(&mut run, |call| call.spawn_message(ClientId::FIRST)).unwrap();
    let spawn = run
        .world
        .builtins
        .messages
        .clients
        .get_mut(ClientId::FIRST)
        .unwrap()
        .message
        .take();
    let at = spawn
        .windows(held.len())
        .position(|w| w == held)
        .expect("the effects");
    assert_eq!(spawn.get(at + held.len()), Some(&10), "svc_setangle");

    let mut run = scene(&[("sv_ce_scale", "1")], &message_builtins());
    server_datagrams(&mut run);
    call_named(&mut run, "start_effects");
    let (_, reliable) = server_datagrams(&mut run);
    assert_eq!(reliable, effect_bytes(2), "the rider's death is not tested");
    let own = [0, 1].map(effect_bytes).concat();
    let hexen2 = |run: &mut Running| {
        run.world
            .builtins
            .messages
            .clients
            .get_mut(ClientId::FIRST)
            .unwrap()
            .hexen2_mut()
            .unwrap()
            .datagram
            .bytes()
            .to_vec()
    };
    assert_eq!(hexen2(&mut run), own, "the far smoke is not sent");
    let datagram = with_call(&mut run, |call| call.client_datagram(ClientId::FIRST)).unwrap();
    assert!(datagram.ends_with(&own));
    assert!(hexen2(&mut run).is_empty());

    // A quarter of the distance: the quake's 175 reaches the client, 40.8 away, and the
    // smoke's 62.5 does too; with sv_ce_max_size 10 the first fills the datagram.
    let mut run = scene(
        &[("sv_ce_scale", "0.25"), ("sv_ce_max_size", "10")],
        &message_builtins(),
    );
    call_named(&mut run, "start_effects");
    assert_eq!(hexen2(&mut run), effect_bytes(0));
    let mut run = scene(&[("sv_ce_scale", "0.1")], &message_builtins());
    call_named(&mut run, "start_effects");
    assert_eq!(hexen2(&mut run), effect_bytes(0), "25 does not reach 40.8");
}

// spec H2-13.15: the datagrams and the signon hold 16384 bytes, a client's message 20000
#[test]
fn hexen2_buffers_are_its_own() {
    let mut run = scene(&[], "");
    let messages = &mut run.world.builtins.messages;
    assert_eq!(
        [
            messages.datagram.max(),
            messages.reliable_datagram.max(),
            messages.signon.max()
        ],
        [16_384; 3]
    );
    let slot = messages.clients.get_mut(ClientId::FIRST).unwrap();
    assert_eq!(slot.message.max(), 20_000);
}

// spec H2-13.16: a message the engine refuses, a datagram past its slack, a sound not
// precached or an effect not in use, sends nothing
#[test]
fn hexen2_refused_messages_send_nothing() {
    let mut run = scene(&[], &message_builtins());
    server_datagrams(&mut run);
    sent(&mut run);
    let full = LIMIT_MAX_DATAGRAM.saturating_sub(3);
    run.world.builtins.mock.engine_mut().buffers.unreliable = full;
    call_named(&mut run, "noises");
    call_named(&mut run, "sparks");
    let (datagram, _) = server_datagrams(&mut run);
    assert!(datagram.is_empty(), "{datagram:?}");
    call_named(&mut run, "end_free");
    assert!(server_datagrams(&mut run).1.is_empty());
    let signon = run.world.builtins.messages.signon.bytes().len();
    call_named(&mut run, "unheard");
    assert_eq!(run.world.builtins.messages.signon.bytes().len(), signon);
}

// spec H2-13.17: the client's own datagram is added only when the two together are under the
// datagram's maximum
#[test]
fn hexen2_own_datagram_must_fit_under_the_maximum() {
    let mut run = scene(&[], &message_builtins());
    server_datagrams(&mut run);
    let send = |run: &mut Running, own: usize| {
        let slot = run
            .world
            .builtins
            .messages
            .clients
            .get_mut(ClientId::FIRST)
            .unwrap();
        slot.hexen2_mut()
            .unwrap()
            .datagram
            .write_bytes(&vec![0; own]);
        with_call(run, |call| call.client_datagram(ClientId::FIRST))
            .unwrap()
            .len()
    };
    // The entity updates cycle over three datagrams, so each base comes round again.
    let bases: Vec<usize> = (0..3).map(|_| send(&mut run, 0)).collect();
    let max = H2_NET_MAXMESSAGE;
    assert_eq!(
        send(&mut run, max - bases[0]),
        bases[0],
        "equal to the maximum is not added"
    );
    assert_eq!(send(&mut run, max - bases[1] - 1), max - 1);
    assert_eq!(
        send(&mut run, 0),
        bases[2],
        "and the own datagram is emptied"
    );
}

/// Client 0's own datagram.
fn own_datagram(run: &mut Running) -> Vec<u8> {
    let slot = run
        .world
        .builtins
        .messages
        .clients
        .get_mut(ClientId::FIRST)
        .unwrap();
    slot.hexen2_mut().unwrap().datagram.bytes().to_vec()
}

/// A scene with `settings` whose client stands at (100, 100, 40).
fn moved_client(settings: &[(&str, &str)]) -> Running {
    let mut run = scene(settings, &message_builtins());
    with_call(&mut run, |call| {
        call.set_vector(
            ClientId::FIRST.edict(),
            "origin",
            Vec3::new(100.0, 100.0, 40.0),
        );
    });
    run
}

// spec H2-13.17: an effect reaches a client exactly at its distance and not past it, measured
// on each axis from the client's origin; a client datagram already over sv_ce_max_size takes
// no more, one at it does
#[test]
fn hexen2_effects_reach_to_their_distance() {
    let smoke = effect_bytes(1).len();
    let mut run = moved_client(&[("sv_ce_scale", "1")]);
    call_named(&mut run, "edge_smokes");
    let own = own_datagram(&mut run);
    assert_eq!(
        (own.len(), own.first()),
        (smoke, Some(&42)),
        "250 away, not 250.4"
    );
    let max = smoke.to_string();
    let mut run = moved_client(&[("sv_ce_scale", "1"), ("sv_ce_max_size", &max)]);
    call_named(&mut run, "near_smokes");
    assert_eq!(own_datagram(&mut run).len(), 2 * smoke);
}

// spec H2-13.16: a static lightstyle goes to each client that is active or spawned
#[test]
fn hexen2_static_styles_reach_spawned_clients() {
    let mut run = scene(&[], &message_builtins());
    sent(&mut run);
    let slot = run
        .world
        .builtins
        .messages
        .clients
        .get_mut(ClientId::FIRST)
        .unwrap();
    let client = slot.hexen2_mut().unwrap();
    client.flags.active = false;
    client.flags.spawned = true;
    call_named(&mut run, "static_style");
    let slot = run
        .world
        .builtins
        .messages
        .clients
        .get_mut(ClientId::FIRST)
        .unwrap();
    assert_eq!(slot.message.take().first(), Some(&12));
}

// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code: a failed unwrap, index or overflow is a failed test"
)]

use crate::LoadOptions;
use crate::messages::{GameKind, Overflow};
use crate::rerelease::{BuiltinTable, patch_builtins};
use crate::world::tests::{player_from, player_progs, player_with_options};
use qc_builtins::localization::Localization;
use qc_progs::{GameProfile, Progs};
use qc_vm::convert::{double_to_float, float_to_int};
use qs_bytes::crc::crc_block;
use qs_units::Vec3;

use super::{Message, NET_MAX_DATAGRAM, NET_MAX_MSGLEN, Pvs, Vis};
use crate::UserCmd;
use crate::fixtures::{CONTENTS_EMPTY, CONTENTS_SOLID, MapSpec, bsp};
use crate::protocol::{Protocol, ProtocolVersion};
use crate::world::tests::{
    PLAYER_SIZE, Running, compile, entity, ledge, ledge_over, moved, player, run_on, running_from,
    running_with,
};

/// Id's protocol 15, which the NET statements of id's server describe.
fn netquake() -> LoadOptions {
    speaking(Protocol::NETQUAKE)
}

/// Reads a message back, as the client will.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    fn byte(&mut self) -> u8 {
        let b = self.bytes[self.at];
        self.at += 1;
        b
    }

    fn char(&mut self) -> i8 {
        i8::from_le_bytes([self.byte()])
    }

    fn short(&mut self) -> i16 {
        i16::from_le_bytes([self.byte(), self.byte()])
    }

    fn long(&mut self) -> i32 {
        i32::from_le_bytes([self.byte(), self.byte(), self.byte(), self.byte()])
    }

    fn float(&mut self) -> f32 {
        f32::from_le_bytes([self.byte(), self.byte(), self.byte(), self.byte()])
    }

    fn string(&mut self) -> String {
        let end = self.bytes[self.at..].iter().position(|&b| b == 0).unwrap();
        let text = String::from_utf8_lossy(&self.bytes[self.at..self.at + end]).into_owned();
        self.at += end + 1;
        text
    }

    fn coord(&mut self) -> f32 {
        f32::from(self.short()) / 8.0
    }

    fn angle(&mut self) -> f32 {
        f32::from(self.char()) * (360.0 / 256.0)
    }

    fn done(&self) -> bool {
        self.at == self.bytes.len()
    }

    fn rest(&self) -> &'a [u8] {
        &self.bytes[self.at..]
    }
}

/// A connected player on `spec` with the map's `entities`, as [`player`] but with entities.
fn player_with(spec: &MapSpec, more: &str, entities: &str) -> Running {
    let source = format!(
        "{more}void() PutClientInServer = {{ self.health = 100; self.solid = 3; \
         self.movetype = 3; self.view_ofs = '0 0 22'; {PLAYER_SIZE} }};\n"
    );
    let mut run = run_on(spec, &source, entities);
    run.settle();
    run.connect();
    run
}

impl Running {
    fn settle(&mut self) {
        let progs = Progs::read(&self.progs).unwrap();
        self.world.settle(&progs).unwrap();
    }

    fn packets(&mut self) -> Vec<Vec<u8>> {
        self.world.take_messages(crate::ClientId::FIRST).packets
    }
}

/// The datagram's entity updates after the time and the client data, as `(number, bits)`
/// with the fields read past, and what follows them.
fn skip_clientdata(r: &mut Reader<'_>) {
    assert_eq!(r.byte(), 15, "svc_clientdata");
    let bits = r.short();
    for bit in [0, 1] {
        if bits & (1 << bit) != 0 {
            r.char();
        }
    }
    for i in 0..3 {
        if bits & (1 << (2 + i)) != 0 {
            r.char();
        }
        if bits & (1 << (5 + i)) != 0 {
            r.char();
        }
    }
    r.long();
    for bit in [12, 13, 14] {
        if bits & (1 << bit) != 0 {
            r.byte();
        }
    }
    r.short();
    for _ in 0..5 {
        r.byte();
    }
    r.byte();
}

/// One entity update: its number, bits and the bytes of its fields.
fn update(r: &mut Reader<'_>) -> (usize, u16, Vec<u8>) {
    let first = r.byte();
    assert!(first & 128 != 0, "an update starts with U_SIGNAL");
    let mut bits = u16::from(first & 127);
    if bits & 1 != 0 {
        bits |= u16::from(r.byte()) << 8;
    }
    let number = if bits & (1 << 14) != 0 {
        usize::try_from(r.short()).unwrap()
    } else {
        usize::from(r.byte())
    };
    let start = r.at;
    for bit in [10, 6, 11, 12, 13] {
        if bits & (1 << bit) != 0 {
            r.byte();
        }
    }
    for (i, angle_bit) in [8, 4, 9].into_iter().enumerate() {
        if bits & (1 << (1 + i)) != 0 {
            r.short();
        }
        if bits & (1 << angle_bit) != 0 {
            r.byte();
        }
    }
    (number, bits, r.bytes[start..r.at].to_vec())
}

/// One entity update as read back: its number, bits and field bytes.
type Update = (usize, u16, Vec<u8>);

/// The datagram of a frame: `svc_time`'s value, the updates and the bytes after them.
fn datagram(bytes: &[u8]) -> (f32, Vec<Update>, Vec<u8>) {
    let mut r = Reader::new(bytes);
    assert_eq!(r.byte(), 7, "svc_time");
    let time = r.float();
    skip_clientdata(&mut r);
    let mut updates = Vec::new();
    while !r.done() && r.bytes[r.at] & 128 != 0 {
        updates.push(update(&mut r));
    }
    (time, updates, r.rest().to_vec())
}

// spec NET-1.1: a byte is the low 8 bits, a short the low 16 little-endian, a long all 32, a
// float its bytes, a string its text and a NUL, a coord (int) (f * 8) and an angle
// ((int) f * 256 / 360) & 255
#[test]
fn the_writers_encode_as_id_does() {
    let mut m = Message::new(64, Overflow::Fatal);
    m.write_byte(0x1ff);
    m.write_byte(-1);
    m.write_short(-2);
    m.write_short(0x12345);
    m.write_long(-3);
    m.write_float(1.5);
    m.write_string(b"hi\0cut");
    m.write_string(b"");
    m.write_coord(1.5);
    m.write_coord(-0.9);
    m.write_angle(-90.0);
    m.write_angle(359.9);
    m.write_angle(360.0);
    assert_eq!(
        m.bytes(),
        [
            0xff, 0xff, 0xfe, 0xff, 0x45, 0x23, 0xfd, 0xff, 0xff, 0xff, 0, 0, 0xc0, 0x3f, b'h',
            b'i', 0, 0, 12, 0, 0xf9, 0xff, 192, 255, 0
        ]
    );
    assert_eq!(m.len(), 25);
    assert_eq!(m.max(), 64);
}

// spec NET-1.2: a buffer that may not overflow drops a write that does not fit; a client's
// message empties itself, marks the overflow and takes the write, unless the write alone is
// too big
#[test]
fn buffers_hold_their_size() {
    let mut strict = Message::new(4, Overflow::Fatal);
    strict.write_long(1);
    strict.write_byte(2);
    assert_eq!(strict.len(), 4);
    assert!(!strict.overflowed());
    let mut loose = Message::new(4, Overflow::Allowed);
    loose.write_long(1);
    loose.write_short(2);
    assert_eq!(loose.bytes(), [2, 0]);
    assert!(loose.overflowed());
    loose.write_bytes(&[0; 5]);
    assert_eq!(
        loose.bytes(),
        [2, 0],
        "a write larger than the buffer is dropped"
    );
    loose.clear();
    assert!(loose.is_empty());
    assert_eq!(Message::default().max(), 0);
}

/// A player on the ledge whose `StartFrame` runs `each` and `PlayerPreThink` runs `pre`.
fn framed(each: &str, pre: &str) -> Running {
    let more = format!("void() StartFrame = {{ {each} }};\n");
    player(&ledge(), "", pre, &more)
}

// spec NET-1.2: the datagram is cleared each frame before the moves and the physics
// spec NET-1.5: a datagram is svc_time, the client data, the entities and then sv.datagram
// spec NET-1.6: a spawned client is sent its datagram, then its reliable message when it
// holds anything
#[test]
fn a_frame_sends_the_datagram_then_the_reliable_message() {
    let mut run = framed("particle('1 2 3', '0 0 1', 7, 2); bprint(\"hello\");", "");
    run.packets();
    run.frames(1, 0.1).unwrap();
    let packets = run.packets();
    assert_eq!(packets.len(), 2, "{packets:?}");
    let (time, updates, rest) = datagram(&packets[0]);
    assert_eq!(time, double_to_float(run.world.time()));
    assert_eq!(updates.iter().map(|u| u.0).collect::<Vec<_>>(), [1]);
    // svc_particle, the origin as coords, the direction times 16, the count and colour.
    assert_eq!(rest, [18, 8, 0, 16, 0, 24, 0, 0, 0, 16, 2, 7]);
    let mut r = Reader::new(&packets[1]);
    assert_eq!(r.byte(), 8, "svc_print");
    assert_eq!(r.string(), "hello");
    assert!(r.done());
    run.frames(1, 0.1).unwrap();
    let packets = run.packets();
    let (_, _, rest) = datagram(&packets[0]);
    assert_eq!(rest.len(), 12, "the last frame's particle is gone");
}

// spec NAV-3.6: a copy to try moves in sends no datagrams, and the game in it goes on as in the one
// it was copied from
#[test]
fn a_copy_to_try_moves_in_sends_no_datagram() {
    let mut run = framed(
        "particle('1 2 3', '0 0 1', 7, 2);",
        "self.fixangle = 1; self.angles_y = self.angles_y + 10;",
    );
    run.packets();
    let mut copy = Running {
        world: run.world.copy_to_try(),
        progs: run.progs.clone(),
    };
    for _ in 0..3 {
        run.frames(1, 0.1).unwrap();
        copy.frames(1, 0.1).unwrap();
        assert_eq!(run.packets().len(), 1);
        assert_eq!(copy.packets(), Vec::<Vec<u8>>::new());
    }
    let progs = Progs::read(&run.progs).unwrap();
    // The one who plays the copy turns at once, as no client is told to (BOT-1.10).
    let fields = |run: &Running| {
        let mut fields = run.world.edict_fields(&progs, 1).unwrap();
        fields.retain(|field| field.name != "v_angle");
        format!("{fields:?}")
    };
    assert_eq!(fields(&copy), fields(&run));
    assert_eq!(
        copy.world.edict_field(&progs, 1, "v_angle"),
        copy.world.edict_field(&progs, 1, "angles")
    );
}

// spec RRE-1.9: with a localization loaded, bprint's text is its localized format with the
// placeholders filled, and WriteString writes its string localized
// spec RRE-1.6: with none, the text and the string are written as they are; the file is the
// host's from before the map, so a spawn function's write is localized too
#[test]
fn printed_and_written_strings_are_localized_with_a_file_loaded() {
    let each = "bprint(\"$qc_hi\"); WriteString(2, \"$qc_hi\");";
    let more = format!("void() StartFrame = {{ {each} }};\n");
    let read = |run: &mut Running| {
        run.packets();
        run.frames(1, 0.1).unwrap();
        let packets = run.packets();
        let mut r = Reader::new(&packets[1]);
        assert_eq!(r.byte(), 8, "svc_print");
        let printed = r.string();
        (printed, r.string())
    };
    let mut plain = player_with_options(&ledge(), "", "", &more, LoadOptions::default());
    assert_eq!(read(&mut plain), ("$qc_hi".to_owned(), "$qc_hi".to_owned()));
    let options = LoadOptions {
        localization: Localization::loc_load_file(b"qc_hi = \"Hi {}!\"\n"),
        ..LoadOptions::default()
    };
    let mut localized = player_with_options(&ledge(), "", "", &more, options);
    assert_eq!(
        read(&mut localized),
        ("Hi !".to_owned(), "Hi {}!".to_owned())
    );
}

// spec RRE-1.9: centerprint reads its text with PF_VarString, so the centre print a client
// is sent is the localized format, a placeholder past the arguments empty; with no file it
// is the text as it is
#[test]
fn the_centre_print_is_localized_with_a_file_loaded() {
    let centred = |options: LoadOptions| {
        let pre = "centerprint(self, \"$qc_hi\");";
        let mut run = player_with_options(&ledge(), "", pre, "", options);
        run.packets();
        run.frames(1, 0.1).unwrap();
        let all = run.packets().concat();
        let at = all.iter().position(|&b| b == 26).unwrap();
        let text = &all[at + 1..];
        let end = text.iter().position(|&b| b == 0).unwrap();
        String::from_utf8(text[..end].to_vec()).unwrap()
    };
    assert_eq!(centred(LoadOptions::default()), "$qc_hi");
    let options = LoadOptions {
        localization: Localization::loc_load_file(b"qc_hi = \"Hi {}!\"\n"),
        ..LoadOptions::default()
    };
    assert_eq!(centred(options), "Hi !");
}

// spec NET-1.4: a change of frags sends svc_updatefrags to every active client, once, and
// the reliable datagram is appended to the client's message and cleared
#[test]
fn frags_and_the_reliable_datagram_reach_the_client() {
    let mut run = framed("WriteByte(2, 77); WriteShort(2, 300);", "self.frags = 3;");
    run.packets();
    run.frames(1, 0.1).unwrap();
    let packets = run.packets();
    let mut r = Reader::new(&packets[1]);
    assert_eq!(r.byte(), 14, "svc_updatefrags");
    assert_eq!(r.byte(), 0);
    assert_eq!(r.short(), 3);
    assert_eq!(r.byte(), 77);
    assert_eq!(r.short(), 300);
    assert!(r.done());
    run.frames(1, 0.1).unwrap();
    let packets = run.packets();
    assert_eq!(packets[1], [77, 44, 1], "the frags did not change again");
}

// spec NET-1.6: after the messages are sent every edict loses EF_MUZZLEFLASH, so the flash
// is sent once
#[test]
fn muzzle_flashes_are_sent_once() {
    let source = "void() gun = { self.effects = 2; };\n";
    let mut run = player(&ledge(), "self.effects = 2 + 4;", "", source);
    run.packets();
    run.frames(1, 0.1).unwrap();
    let (_, updates, _) = datagram(&run.packets()[0]);
    let (number, bits, fields) = &updates[0];
    assert_eq!(*number, 1);
    assert!(bits & (1 << 13) != 0, "U_EFFECTS");
    let before = [10, 6, 11, 12]
        .iter()
        .filter(|&&b| bits & (1 << b) != 0)
        .count();
    assert_eq!(fields[before], 6);
    assert_eq!(run.world.float(1, "effects"), 4.0);
}

// spec NET-2.1: after the settle frames every client slot and every edict with a model has
// a baseline in the signon buffer: the client's colormap is its number and its model the
// player's, another's its own model
// spec NET-2.3: prespawn sends the signon buffer, then signon 2
#[test]
fn baselines_describe_the_spawn_state() {
    let source = "void() worldspawn = { precache_model(\"progs/t.mdl\"); };\n\
        void() thing = { setmodel(self, \"progs/t.mdl\"); self.frame = 3; self.skin = 1; \
        self.angles = '0 90 0'; };\n\
        void() bare = { };\n";
    let entities = [entity("thing", "10 20 30", ""), entity("bare", "0 0 0", "")].concat();
    let mut run = run_on(&ledge(), source, &entities);
    run.settle();
    run.connect();
    let packets = run.packets();
    assert_eq!(
        packets.len(),
        3,
        "the serverinfo, the prespawn, the spawn and begin"
    );
    let all = packets.concat();
    let mut r = Reader::new(&all);
    // Past the serverinfo (NET-2.2) to the signon buffer.
    while r.byte() != 25 {}
    assert_eq!(r.byte(), 1, "signon 1");
    let mut baselines = Vec::new();
    while r.bytes[r.at] == 22 {
        r.byte();
        let number = r.short();
        let fields = [r.byte(), r.byte(), r.byte(), r.byte()];
        let mut origin = [0.0; 3];
        let mut angles = [0.0; 3];
        for i in 0..3 {
            origin[i] = r.coord();
            angles[i] = r.angle();
        }
        baselines.push((number, fields, origin, angles));
    }
    assert_eq!(r.byte(), 25);
    assert_eq!(r.byte(), 2, "signon 2 after the signon buffer");
    // The models: the world is 1, the player's 2 and t.mdl 3.
    assert_eq!(
        baselines,
        [
            (0, [1, 0, 0, 0], [0.0; 3], [0.0; 3]),
            (1, [2, 0, 1, 0], [0.0; 3], [0.0; 3]),
            (2, [3, 3, 0, 1], [10.0, 20.0, 30.0], [0.0, 90.0, 0.0]),
        ],
        "the world, the client and the thing; the bare entity has no baseline"
    );
}

// spec NET-2.2: the serverinfo: the version print, the protocol, maxclients, the game type,
// the world's message, the model and sound names, the cd track, the view entity, signon 1
#[test]
fn the_serverinfo_names_the_game() {
    let source = "void() worldspawn = { precache_sound(\"misc/a.wav\"); \
        self.message = \"Hello\"; self.sounds = 4; };\n";
    let progs = compile(source);
    let file_crc = crc_block(&progs);
    let header_crc = Progs::read_with(&progs, qc_progs::ReadOptions::UNCHECKED)
        .unwrap()
        .header()
        .crc;
    assert_ne!(i32::from(file_crc), header_crc);
    let mut run = running_from(&ledge(), progs, "", Vec::new(), netquake());
    run.connect();
    let packets = run.packets();
    let mut r = Reader::new(&packets[0]);
    assert_eq!(r.byte(), 8);
    // spec PROGS-6.2: the CRC printed is the whole file's, `pr_crc`, not the header's
    assert_eq!(
        r.string(),
        format!("\x02\nVERSION 1.09 SERVER ({file_crc} CRC)")
    );
    assert_eq!(r.byte(), 11, "svc_serverinfo");
    assert_eq!(r.long(), 15);
    assert_eq!(r.byte(), 1, "maxclients");
    assert_eq!(r.byte(), 0, "GAME_COOP");
    assert_eq!(r.string(), "Hello");
    assert_eq!(r.string(), "maps/test.bsp");
    assert_eq!(r.string(), "progs/player.mdl");
    assert_eq!(r.byte(), 0, "the end of the models");
    assert_eq!(r.string(), "misc/a.wav");
    assert_eq!(r.byte(), 0, "the end of the sounds");
    assert_eq!(r.byte(), 32, "svc_cdtrack");
    assert_eq!((r.byte(), r.byte()), (4, 4));
    assert_eq!(r.byte(), 5, "svc_setview");
    assert_eq!(r.short(), 1);
    assert_eq!(r.byte(), 25);
    assert_eq!(r.byte(), 1);
}

// spec NET-2.2: the game type is GAME_DEATHMATCH when coop is 0 and deathmatch is not, and
// GAME_COOP when both are set
#[test]
fn the_serverinfo_names_a_deathmatch() {
    for (settings, game) in [
        (&[("deathmatch", "1")][..], 1),
        (&[("deathmatch", "1"), ("coop", "1")][..], 0),
    ] {
        let options = LoadOptions {
            settings: settings
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
            ..netquake()
        };
        let mut run = running_with(&ledge(), "", "", Vec::new(), options);
        run.connect();
        let packets = run.packets();
        let mut r = Reader::new(&packets[0]);
        assert_eq!(r.byte(), 8);
        r.string();
        assert_eq!(r.byte(), 11, "svc_serverinfo");
        r.long();
        r.byte();
        assert_eq!(r.byte(), game, "{settings:?}");
    }
}

// spec NET-2.4: the spawn message: the time, each slot's name, frags and colours, the 64
// light styles, the four stats, the client's setangle, the client data, signon 3
// spec NET-2.5: datagrams start with the frame after the begin
// spec PHYS-10.8: the client's name and colours follow the spawn message
#[test]
fn the_spawn_message_lists_the_client_state() {
    let more = "void() worldspawn = { lightstyle(0, \"m\"); lightstyle(63, \"az\"); \
        total_monsters = 5; found_secrets = 2; };\n";
    let mut run = player(&ledge(), "self.angles = '10 20 30';", "", more);
    let packets = run.packets();
    let _ = Progs::read(&run.progs).unwrap();
    assert_eq!(packets.len(), 3, "no datagram before the first frame");
    let all = packets.concat();
    let mut r = Reader::new(&all);
    while r.byte() != 25 {}
    r.byte();
    while r.byte() != 25 {}
    assert_eq!(r.byte(), 2);
    assert_eq!(r.byte(), 7, "svc_time");
    assert_eq!(r.float(), double_to_float(run.world.time()));
    assert_eq!((r.byte(), r.byte(), r.string().as_str()), (13, 0, "player"));
    assert_eq!((r.byte(), r.byte(), r.short()), (14, 0, 0));
    assert_eq!((r.byte(), r.byte(), r.byte()), (17, 0, 0));
    for i in 0..64_u8 {
        assert_eq!((r.byte(), r.byte()), (12, i));
        let style = r.string();
        match i {
            0 => assert_eq!(style, "m"),
            63 => assert_eq!(style, "az"),
            _ => assert_eq!(style, ""),
        }
    }
    for (stat, value) in [(11, 0), (12, 5), (13, 2), (14, 0)] {
        assert_eq!((r.byte(), r.byte(), r.long()), (3, stat, value));
    }
    assert_eq!(r.byte(), 10, "svc_setangle");
    assert_eq!([r.angle(), r.angle(), r.angle()], [9.84375, 19.6875, 0.0]);
    skip_clientdata(&mut r);
    assert_eq!((r.byte(), r.byte()), (25, 3));
    // PHYS-10.8: the name and colours the client sent before spawn, after the spawn message.
    assert_eq!((r.byte(), r.byte(), r.string().as_str()), (13, 0, "player"));
    assert_eq!((r.byte(), r.byte(), r.byte()), (17, 0, 0));
    assert!(r.done());
    run.frames(1, 0.1).unwrap();
    assert_eq!(run.packets().len(), 1, "a datagram, and nothing reliable");
}

// spec NET-3.1: the fat PVS is the OR of the PVS of every non-solid leaf within 8 units of
// the point: on one side only that side's leaf, within 8 of the plane both
#[test]
fn the_fat_pvs_reaches_the_leafs_near_the_eye() {
    // One plane at x = 0: front is leaf 1, back is leaf 2; leaf 0 is solid.
    let vis = Vis {
        nodes: vec![(0, [-2, -3])],
        planes: vec![(Vec3::new(1.0, 0.0, 0.0), 0.0)],
        leafs: vec![CONTENTS_SOLID, CONTENTS_EMPTY, CONTENTS_EMPTY],
        pvs: Pvs::of_rows(&[vec![0xff], vec![0b01], vec![0b10]]),
        phs: Vec::new(),
        row: 1,
    };
    assert_eq!(vis.fat_pvs(Vec3::new(20.0, 0.0, 0.0)), [0b01]);
    assert_eq!(vis.fat_pvs(Vec3::new(-20.0, 0.0, 0.0)), [0b10]);
    assert_eq!(vis.fat_pvs(Vec3::new(5.0, 0.0, 0.0)), [0b11]);
    assert_eq!(
        vis.fat_pvs(Vec3::new(-8.0, 0.0, 0.0)),
        [0b11],
        "exactly 8 is both"
    );
    let solid = Vis {
        nodes: vec![(0, [-1, -3])],
        ..vis
    };
    assert_eq!(
        solid.fat_pvs(Vec3::new(20.0, 0.0, 0.0)),
        [0],
        "a solid leaf adds nothing"
    );
    assert_eq!(Vis::default().fat_pvs(Vec3::ZERO), Vec::<u8>::new());
}

// spec NET-3.2: the client is always sent; an entity with no model, or one not linked into
// any leaf, is not; fewer than 16 bytes left end the entities
#[test]
fn entities_are_sent_when_they_are_visible() {
    let source = "void() worldspawn = { precache_model(\"progs/t.mdl\"); };\n\
        void() thing = { setmodel(self, \"progs/t.mdl\"); };\n\
        void() bare = { };\n\
        void() ghost = { self.modelindex = 2; self.model = \"progs/t.mdl\"; };\n";
    let entities = [
        entity("bare", "0 0 0", ""),
        entity("thing", "10 20 30", ""),
        entity("ghost", "0 0 0", ""),
    ]
    .concat();
    let mut run = player_with(&ledge(), source, &entities);
    run.packets();
    run.frames(1, 0.1).unwrap();
    let (_, updates, _) = datagram(&run.packets()[0]);
    assert_eq!(
        updates.iter().map(|u| u.0).collect::<Vec<_>>(),
        [1, 3],
        "the client and the thing; not the bare one nor the unlinked ghost"
    );
    // Many moving things: 300 updates of 8 bytes do not fit the datagram.
    let many = "void() worldspawn = { precache_model(\"progs/t.mdl\"); local float i; i = 0; \
        while (i < 300) { local entity e; e = spawn(); setmodel(e, \"progs/t.mdl\"); \
        setorigin(e, '0 0 0' + i * '1 0 0'); e.movetype = 8; e.velocity = '100 100 100'; \
        i = i + 1; } };\n";
    let mut crowded = player_with_options(&ledge(), "", "", many, netquake());
    crowded.packets();
    crowded.frames(1, 0.1).unwrap();
    let packets = crowded.packets();
    let (_, updates, rest) = datagram(&packets[0]);
    assert!(
        updates.len() < 300 && updates.len() > 100,
        "{}",
        updates.len()
    );
    assert!(packets[0].len() > NET_MAX_DATAGRAM - 16 - 16);
    assert!(rest.is_empty());
    assert_eq!(updates[0].0, 1, "the client first");
}

// spec NET-3.3: the bits are set for an origin more than 0.1 from the baseline, an angle
// that differs, MOVETYPE_STEP, and each field that differs; the number is a short past 255
// and the high bits need U_MOREBITS
#[test]
fn update_bits_follow_the_baseline() {
    let source = "void() worldspawn = { precache_model(\"progs/t.mdl\"); \
        precache_model(\"progs/u.mdl\"); };\n\
        void() thing = { setmodel(self, \"progs/t.mdl\"); self.frame = 3; };\n\
        void() nudge = { self.origin_x = self.origin_x + 0.05; self.nextthink = time + 0.1; \
        self.think = nudge; };\n\
        void() change = { self.frame = 4; self.skin = 2; self.colormap = 1; \
        self.effects = 8; setmodel(self, \"progs/u.mdl\"); self.angles = '0 45 0'; \
        self.movetype = 4; self.origin = '20 0 0'; };\n";
    let entities = [
        // The thinks run in the first frame after the settle frames and the baselines.
        entity(
            "thing",
            "0 0 0",
            "\"think\" \"nudge\"\n\"nextthink\" \"1.25\"\n",
        ),
        entity(
            "thing",
            "0 0 0",
            "\"think\" \"change\"\n\"nextthink\" \"1.25\"\n",
        ),
    ]
    .concat();
    let mut run = player_with(&ledge(), source, &entities);
    run.packets();
    run.frames(1, 0.1).unwrap();
    let (_, updates, _) = datagram(&run.packets()[0]);
    let nudged = &updates[1];
    assert_eq!(nudged.0, 2);
    assert_eq!(nudged.1, 0, "within 0.1 of the baseline on every count");
    let changed = &updates[2];
    assert_eq!(changed.0, 3);
    let bits = changed.1;
    for (bit, name) in [
        (0, "U_MOREBITS"),
        (1, "U_ORIGIN1"),
        (4, "U_ANGLE2"),
        (5, "U_NOLERP"),
        (6, "U_FRAME"),
        (10, "U_MODEL"),
        (11, "U_COLORMAP"),
        (12, "U_SKIN"),
        (13, "U_EFFECTS"),
    ] {
        assert!(bits & (1 << bit) != 0, "{name} in {bits:#x}");
    }
    for bit in [2, 3, 8, 9, 14] {
        assert!(bits & (1 << bit) == 0, "bit {bit} clear in {bits:#x}");
    }
    // modelindex 4 (u.mdl after the world, the player's and t), frame, colormap, skin,
    // effects, then the x coord 20 and the yaw 45.
    assert_eq!(changed.2, [4, 4, 1, 2, 8, 160, 0, 32]);
    // An entity numbered past 255 is a short with U_LONGENTITY and U_MOREBITS.
    let far = "void() worldspawn = { precache_model(\"progs/t.mdl\"); local float i; i = 0; \
        while (i < 255) { spawn(); i = i + 1; } };\n\
        void() thing = { setmodel(self, \"progs/t.mdl\"); };\n";
    let mut run = player_with(&ledge(), far, &entity("thing", "0 0 0", ""));
    run.packets();
    run.frames(1, 0.1).unwrap();
    let (_, updates, _) = datagram(&run.packets()[0]);
    let last = updates.last().unwrap();
    assert!(last.0 >= 256, "{}", last.0);
    assert!(last.1 & (1 << 14) != 0 && last.1 & 1 != 0);
}

// spec NET-4.1: damage taken sends svc_damage with the inflictor's centre and clears it
// spec NET-4.3: a fixangle sends svc_setangle once
// spec NET-4.4: the bits and the data of svc_clientdata
// spec NET-4.5: the items long carries items2 when the progs defines it, else serverflags
#[test]
fn the_client_data_carries_the_player() {
    let more = "void() worldspawn = { precache_model(\"progs/v_shot.mdl\"); serverflags = 3; };\n";
    let pre = "self.dmg_take = 7; self.dmg_save = 2; \
        self.dmg_inflictor = world; self.view_ofs = '0 0 30'; self.idealpitch = -5; \
        self.punchangle = '1 0 -2'; self.velocity = '32 -16 0'; self.weaponframe = 4; \
        self.armorvalue = 50; self.weaponmodel = \"progs/v_shot.mdl\"; self.health = 77; \
        self.currentammo = 9; self.ammo_shells = 1; self.ammo_nails = 2; \
        self.ammo_rockets = 3; self.ammo_cells = 4; self.weapon = 8; self.items = 5; \
        self.waterlevel = 2; self.fixangle = 1; self.angles = '0 90 0';";
    let mut run = player(&ledge(), "self.movetype = 8;", pre, more);
    run.packets();
    run.frames(1, 0.1).unwrap();
    let packets = run.packets();
    let mut r = Reader::new(&packets[0]);
    assert_eq!(r.byte(), 7);
    r.float();
    assert_eq!(r.byte(), 19, "svc_damage");
    assert_eq!((r.byte(), r.byte()), (2, 7));
    assert_eq!([r.coord(), r.coord(), r.coord()], [0.0; 3]);
    assert_eq!(r.byte(), 10, "svc_setangle");
    assert_eq!([r.angle(), r.angle(), r.angle()], [0.0, 90.0, 0.0]);
    assert_eq!(r.byte(), 15, "svc_clientdata");
    let bits = r.short();
    let want = 1 | 2 | 4 | 16 | 32 | 64 | 512 | 2048 | 4096 | 8192 | 16384;
    assert_eq!(bits, want, "{bits:#x}");
    assert_eq!(r.char(), 30, "viewheight");
    assert_eq!(r.char(), -5, "idealpitch");
    assert_eq!(r.char(), 1, "punch x");
    assert_eq!(r.char(), 2, "velocity x / 16");
    assert_eq!(r.char(), -1, "velocity y / 16");
    assert_eq!(r.char(), -2, "punch z");
    assert_eq!(r.long(), 5 | (3 << 28), "items with serverflags");
    assert_eq!(r.byte(), 4, "weaponframe");
    assert_eq!(r.byte(), 50, "armor");
    assert_eq!(r.byte(), 3, "the weapon model's index");
    assert_eq!(r.short(), 77);
    assert_eq!(
        [r.byte(), r.byte(), r.byte(), r.byte(), r.byte()],
        [9, 1, 2, 3, 4]
    );
    assert_eq!(r.byte(), 8, "the weapon in standard Quake");
    assert_eq!(run.world.float(1, "dmg_take"), 0.0);
    assert_eq!(run.world.float(1, "fixangle"), 0.0);
    // Rogue and Hipnotic send the weapon's bit; items2 replaces the serverflags.
    let more2 = format!(".float items2;\n{more}void() PlayerPostThink = {{ self.items2 = 6; }};\n");
    let mut run = player(&ledge(), "self.movetype = 8;", pre, &more2);
    run.world.set_game(GameKind::MissionPack);
    run.packets();
    run.frames(1, 0.1).unwrap();
    let packets = run.packets();
    let mut r = Reader::new(&packets[0]);
    r.byte();
    r.float();
    while r.byte() != 15 {}
    r.short();
    for _ in 0..6 {
        r.char();
    }
    assert_eq!(r.long(), 5 | (6 << 23), "items with items2");
    r.byte();
    r.byte();
    r.byte();
    r.short();
    for _ in 0..5 {
        r.byte();
    }
    assert_eq!(r.byte(), 3, "weapon 8 is bit 3");
}

// spec NET-4.2: on flat ground the ideal pitch is 0; near a dropoff, or with a single step,
// it is left as it is
#[test]
fn the_ideal_pitch_follows_the_floor() {
    let put = "self.idealpitch = 5; self.angles = '0 0 0'; setorigin(self, '0 0 24');";
    let mut run = player(&ledge(), put, "", "");
    run.world
        .set_command(crate::ClientId::FIRST, UserCmd::default());
    run.frames(2, 0.1).unwrap();
    assert_eq!(run.world.float(1, "idealpitch"), 0.0, "flat ground");
    let put_deep = "self.idealpitch = 5; self.angles = '0 0 0'; setorigin(self, '80 0 24');";
    let mut deep = player(&ledge_over(200.0), put_deep, "", "");
    let w = moved(&mut deep, UserCmd::default(), 2, 0.1);
    assert_eq!(
        w.float(1, "idealpitch"),
        5.0,
        "near a dropoff nothing changes"
    );
    let put_edge = "self.idealpitch = 5; self.angles = '0 0 0'; setorigin(self, '20 0 24');";
    let mut edge = player(&ledge(), put_edge, "", "");
    let w = moved(&mut edge, UserCmd::default(), 2, 0.1);
    assert!(
        float_to_int(w.float(1, "flags")) & 512 != 0,
        "on the ground"
    );
    assert_eq!(w.float(1, "idealpitch"), 5.0, "one step down is not enough");
    let mut airborne = player(&ledge(), "self.idealpitch = 5; self.movetype = 8;", "", "");
    let w = moved(&mut airborne, UserCmd::default(), 1, 0.1);
    assert_eq!(w.float(1, "idealpitch"), 5.0, "not on the ground");
}

// spec NET-5.1: the bytes the builtins write beside the counts of `qc-builtins`: sound, particle and
// a broadcast write to the datagram; ambientsound, makestatic and an init write to the
// signon; lightstyle, bprint, sprint, centerprint, stuffcmd and MSG_ONE writes to the
// client's message; an MSG_ALL write to the reliable datagram
// spec BUILTIN-12.3: svc_sound's flags, volume, attenuation, channel and centre
// spec BUILTIN-12.4: svc_spawnstaticsound's coords, index, volume and attenuation
// spec BUILTIN-12.8: svc_spawnstatic's model index, frame, colormap, skin, origin and angles
// spec BUILTIN-13.2: each Write builtin's encoding
#[test]
fn the_builtins_bytes_match_their_counts() {
    let more = format!(
        "void() worldspawn = {{ precache_model(\"progs/t.mdl\"); precache_sound(\"a.wav\"); \
         precache_sound(\"b.wav\"); ambientsound('1 2 3', \"b.wav\", 0.5, 2); \
         lightstyle(2, \"abc\"); }};\n\
         void() statue = {{ setmodel(self, \"progs/t.mdl\"); self.frame = 2; self.skin = 1; \
         self.angles = '0 180 0'; makestatic(self); }};\n\
         void() StartFrame = {{ sound(world, 3, \"a.wav\", 0.5, 2); \
         sound(world, 0, \"b.wav\", 1, 1); particle('0 0 0', '10 -10 0', 73, 5); \
         WriteByte(0, 200); WriteByte(2, 9); WriteByte(3, 1); lightstyle(1, \"z\"); \
         bprint(\"bc\"); }};\n\
         void() PlayerPreThink = {{ sprint(self, \"st\"); centerprint(self, \"c\"); \
         stuffcmd(self, \"cmd\\n\"); msg_entity = self; WriteByte(1, 7); \
         WriteChar(1, -1); WriteShort(1, 300); WriteLong(1, 70000); WriteCoord(1, 1.5); \
         WriteAngle(1, -90); WriteString(1, \"hi\"); WriteEntity(1, self); {PLAYER_SIZE} }};\n"
    );
    // Id's 15, whose sizes `qc-builtins` counts against.
    let statue = entity("statue", "4 8 12", "");
    let mut run = running_with(&ledge(), &more, &statue, Vec::new(), netquake());
    {
        let m = run.world.messages();
        let e = run.world.engine();
        assert_eq!(m.signon.len(), e.buffers.signon);
        let mut r = Reader::new(m.signon.bytes());
        assert_eq!(r.byte(), 29, "svc_spawnstaticsound");
        assert_eq!([r.coord(), r.coord(), r.coord()], [1.0, 2.0, 3.0]);
        assert_eq!([r.byte(), r.byte(), r.byte()], [2, 127, 128]);
        assert_eq!(r.byte(), 20, "svc_spawnstatic");
        // The world, the player's model and then t.mdl: index 3.
        assert_eq!([r.byte(), r.byte(), r.byte(), r.byte()], [3, 2, 0, 1]);
        assert_eq!(r.coord(), 4.0);
        assert_eq!(r.angle(), 0.0);
        assert_eq!(r.coord(), 8.0);
        assert_eq!(r.angle(), -180.0, "byte 128 read back as a char");
        assert_eq!(r.coord(), 12.0);
        assert_eq!(r.angle(), 0.0);
        assert!(r.done());
        assert!(
            run.world
                .server
                .clients
                .get(crate::ClientId::FIRST)
                .unwrap()
                .message
                .is_empty(),
            "lightstyle while loading writes to no client"
        );
    }
    run.connect();
    run.packets();
    run.frames(1, 0.1).unwrap();
    let m = run.world.messages();
    let e = run.world.engine();
    // The signon holds the baselines too (NET-2.1), 16 bytes each, which `qc-builtins` has no
    // count for.
    let baselines = m
        .signon
        .bytes()
        .iter()
        .map(|&b| usize::from(b == 22))
        .sum::<usize>();
    assert_eq!(baselines, 2, "the world and the client");
    assert_eq!(m.signon.len(), e.buffers.signon + 16 * baselines);
    assert_eq!(m.datagram.len(), e.buffers.unreliable);
    assert_eq!(
        e.buffers.reliable, 0,
        "the MSG_ALL byte `qc-builtins` counted went out with the reliable datagram (NET-1.4)"
    );
    let packets = run
        .world
        .server
        .clients
        .get(crate::ClientId::FIRST)
        .unwrap()
        .outbox
        .clone();
    let (_, _, rest) = datagram(&packets[0]);
    let mut r = Reader::new(&rest);
    assert_eq!(r.byte(), 6, "svc_sound");
    assert_eq!(r.byte(), 3, "volume and attenuation flags");
    assert_eq!(r.byte(), 127);
    assert_eq!(r.byte(), 128);
    assert_eq!(r.short(), 3, "(world << 3) | channel 3");
    assert_eq!(r.byte(), 1, "a.wav");
    assert_eq!(
        [r.coord(), r.coord(), r.coord()],
        [0.0; 3],
        "the world has no mins or maxs, so its centre is its origin"
    );
    assert_eq!(r.byte(), 6);
    assert_eq!(r.byte(), 0, "no flags at full volume and attenuation 1");
    assert_eq!(r.short(), 0);
    assert_eq!(r.byte(), 2);
    for _ in 0..3 {
        r.coord();
    }
    assert_eq!(r.byte(), 18, "svc_particle");
    assert_eq!([r.coord(), r.coord(), r.coord()], [0.0; 3]);
    assert_eq!([r.char(), r.char(), r.char()], [127, -128, 0]);
    assert_eq!([r.byte(), r.byte()], [5, 73]);
    assert_eq!(r.byte(), 200, "WriteByte to MSG_BROADCAST");
    assert!(r.done());
    let mut r = Reader::new(&packets[1]);
    assert_eq!(r.byte(), 12, "svc_lightstyle");
    assert_eq!(r.byte(), 1);
    assert_eq!(r.string(), "z");
    assert_eq!(r.byte(), 8);
    assert_eq!(r.string(), "bc");
    assert_eq!(r.byte(), 8, "sprint");
    assert_eq!(r.string(), "st");
    assert_eq!(r.byte(), 26, "centerprint");
    assert_eq!(r.string(), "c");
    assert_eq!(r.byte(), 9, "stuffcmd");
    assert_eq!(r.string(), "cmd\n");
    assert_eq!(r.byte(), 7);
    assert_eq!(r.char(), -1);
    assert_eq!(r.short(), 300);
    assert_eq!(r.long(), 70000);
    assert_eq!(r.coord(), 1.5);
    assert_eq!(r.angle(), -90.0);
    assert_eq!(r.string(), "hi");
    assert_eq!(r.short(), 1, "WriteEntity");
    assert_eq!(r.byte(), 9, "the MSG_ALL write, appended last");
    assert!(r.done());
    assert_eq!(
        run.world
            .server
            .clients
            .get(crate::ClientId::FIRST)
            .unwrap()
            .message
            .max(),
        NET_MAX_MSGLEN
    );
}

// spec NET-5.1: the byte counts of `qc-builtins` empty with the sim's buffers each frame, so a sound
// is written on every frame of a long game, not only while the count is under its
// limit
#[test]
fn the_counts_follow_the_buffers_every_frame() {
    let more = "void() worldspawn = { precache_sound(\"a.wav\"); };\n";
    let mut run = player(&ledge(), "", "sound(self, 3, \"a.wav\", 1, 1);", more);
    run.packets();
    for _ in 0..3 {
        run.frames(1, 0.1).unwrap();
        let m = run.world.messages();
        let e = run.world.engine();
        assert_eq!(m.datagram.len(), e.buffers.unreliable);
        assert_eq!(e.buffers.reliable, 0);
        let (_, _, rest) = datagram(&run.packets()[0]);
        assert_eq!(rest.first(), Some(&6), "svc_sound every frame");
    }
}

// spec NET-2.4: the spawn message starts with a clear, so what PutClientInServer wrote to
// the client is dropped
#[test]
fn the_spawn_message_drops_what_put_client_in_server_wrote() {
    let mut run = player(&ledge(), "sprint(self, \"hello\");", "", "");
    let packets = run.packets();
    assert_eq!(packets.len(), 3);
    assert_eq!(packets[2][0], 7, "svc_time first");
    let all = packets.concat();
    assert!(
        !all.windows(5).any(|w| w == b"hello"),
        "the sprint was cleared"
    );
}

// spec NET-1.6: an overflowed message is cleared and its flag reset, so the client's later
// messages go out
#[test]
fn an_overflowed_message_starts_over() {
    let mut message = Message::new(4, Overflow::Allowed);
    message.write_bytes(&[1, 2, 3]);
    message.write_bytes(&[4, 5]);
    assert!(message.overflowed());
    assert_eq!(
        message.bytes(),
        [4, 5],
        "emptied, then the write that overflowed"
    );
    message.clear();
    assert!(message.overflowed(), "SZ_Clear keeps the flag");
    message.reset_overflow();
    assert!(!message.overflowed());
    message.write_byte(9);
    assert_eq!(message.bytes(), [9]);
}

// spec NET-1.6: SV_CleanupEnts stores `(int)effects & ~EF_MUZZLEFLASH` for every edict, so a
// fractional effects is truncated whether or not it flashes
#[test]
fn cleanup_truncates_every_edicts_effects() {
    let mut run = player(&ledge(), "self.effects = 7.5;", "", "");
    run.packets();
    run.frames(1, 0.1).unwrap();
    assert_eq!(
        run.world.float(1, "effects"),
        5.0,
        "7.5 as an int is 7, less the flash"
    );
}

/// The rerelease's builtins by number, as its progs has them once patched (RRE-4.1).
const RERELEASE_BUILTINS: &str = "float() finaleFinished = #79;\n\
    void(entity e, string s) localsound = #80;\n\
    void() draw_point = #81;\n\
    void() draw_cylinder = #89;\n\
    float() CheckPlayerEXFlags = #90;\n\
    float() walkpathtogoal = #91;\n\
    void() bot_movetopoint = #92;\n\
    void() past = #93;\n";

/// A worldspawn precaching `misc/b.wav` then `misc/a.wav`, so `misc/a.wav` is sound 2.
const TWO_SOUNDS: &str = "void() worldspawn = { precache_sound(\"misc/b.wav\"); \
    precache_sound(\"misc/a.wav\"); };\n";

/// A player whose progs has the rerelease's builtins, with `table`, and [`TWO_SOUNDS`];
/// `PlayerPreThink` runs `pre`.
fn rerelease_player(pre: &str, table: BuiltinTable) -> Running {
    let more = format!("{RERELEASE_BUILTINS}{TWO_SOUNDS}");
    let options = LoadOptions {
        builtins: table,
        ..LoadOptions::default()
    };
    player_with_options(&ledge(), "", pre, &more, options)
}

// spec RRE-2.1: localsound writes svc_localsound, a field byte and the sample's precache
// index, to the client; a non-client or a sample not precached sends nothing
#[test]
fn localsound_sends_the_sound_to_the_client() {
    let pre = "localsound(world, \"misc/a.wav\"); localsound(self, \"misc/nope.wav\"); \
        localsound(self, \"misc/a.wav\");";
    let mut run = rerelease_player(pre, BuiltinTable::Rerelease);
    run.packets();
    run.frames(1, 0.1).unwrap();
    let packets = run.packets();
    assert_eq!(packets[1], [56, 0, 2]);
}

// spec RRE-2.4: localsound's entity is the byte offset divided by the edict size, truncated,
// so an offset inside the client's edict is the client and -1 is the world; a number past the
// edicts in use, or below 0, is the host error NUM_FOR_EDICT: bad pointer
#[test]
fn localsound_reads_its_entity_as_quakespasm_does() {
    let run_with = |value: fn(i32, i32) -> i32| {
        let mut run = rerelease_player(
            "localsound(msg_entity, \"misc/a.wav\");",
            BuiltinTable::Rerelease,
        );
        run.packets();
        let raw = value(run.edict_size(), run.num_edicts());
        run.set_raw_global("msg_entity", raw);
        let result = run.frames(1, 0.1).map_err(|e| e.to_string());
        (result, run.packets())
    };
    let (result, packets) = run_with(|size, _| size + 1);
    assert_eq!(result, Ok(()));
    assert_eq!(
        packets[1],
        [56, 0, 2],
        "an offset inside edict 1 is edict 1"
    );
    let (result, packets) = run_with(|_, _| -1);
    assert_eq!(result, Ok(()));
    assert_eq!(packets.len(), 1, "-1 is the world, no client: no message");
    for value in [|size: i32, n: i32| size * n, |size: i32, _| -size] {
        let (result, _) = run_with(value);
        let error = result.unwrap_err();
        assert!(error.contains("NUM_FOR_EDICT: bad pointer"), "{error}");
    }
    let (result, _) = run_with(|size, n| size * n - 1);
    assert_eq!(result, Ok(()), "the last edict in use is no error");
}

// spec RRE-2.1: a client message with fewer than 4 bytes free drops the sound
#[test]
fn localsound_is_dropped_from_a_full_message() {
    let fill = |free: usize| {
        let mut run =
            rerelease_player("localsound(self, \"misc/a.wav\");", BuiltinTable::Rerelease);
        run.packets();
        let message = &mut run
            .world
            .server
            .clients
            .get_mut(crate::ClientId::FIRST)
            .unwrap()
            .message;
        while message.max() - message.len() > free {
            message.write_byte(1);
        }
        let before = message.len();
        run.frames(1, 0.1).unwrap();
        (before, run.packets()[1].clone())
    };
    let (before, sent) = fill(3);
    assert_eq!(sent.len(), before, "3 bytes free: dropped");
    let (_, sent) = fill(4);
    assert!(sent.ends_with(&[56, 0, 2]), "4 bytes free: sent");
}

// spec RRE-4.2: in the rerelease's table finaleFinished, CheckPlayerEXFlags and
// walkpathtogoal return 0, and 81 to 89 and 92 are the run error unimplemented builtin
#[test]
fn the_rereleases_table_runs_to_92() {
    let pre = "self.frags = 5 + finaleFinished() + CheckPlayerEXFlags() + walkpathtogoal();";
    let mut run = rerelease_player(pre, BuiltinTable::Rerelease);
    run.frames(1, 0.1).unwrap();
    assert_eq!(run.world.float(1, "frags"), 5.0);
    for call in ["draw_point();", "draw_cylinder();", "bot_movetopoint();"] {
        let mut run = rerelease_player(call, BuiltinTable::Rerelease);
        let error = run.frames(1, 0.1).unwrap_err().to_string();
        assert!(error.contains("unimplemented builtin"), "{call} {error}");
    }
}

// spec RRE-4.2: past 92 the rerelease's table has no builtin, and in id's 79 is past its end
#[test]
fn the_rereleases_table_ends_at_92() {
    let mut run = rerelease_player("past();", BuiltinTable::Rerelease);
    let past = run.frames(1, 0.1).unwrap_err().to_string();
    assert!(!past.contains("unimplemented builtin"), "{past}");
    let mut run = rerelease_player("finaleFinished();", BuiltinTable::Id);
    let id = run.frames(1, 0.1).unwrap_err().to_string();
    assert!(!id.contains("unimplemented builtin"), "{id}");
    assert_eq!(past.replace("93", "79"), id);
}

/// `progs` with function `name`'s `first_statement` set to 0, as FTEQCC writes a builtin
/// declared `#0:name`, the rerelease's form.
fn as_named_builtin(progs: &mut [u8], name: &str) {
    let read = Progs::read(progs).unwrap();
    let index = read
        .functions()
        .iter()
        .position(|f| read.string(f.s_name) == Some(name.as_bytes()))
        .unwrap();
    let at = usize::try_from(read.header().ofs_functions).unwrap() + 36 * index;
    progs[at..at + 4].copy_from_slice(&0_i32.to_le_bytes());
}

// spec RRE-4.1: a compiled progs naming ex_localsound as a builtin #0 is patched to builtin
// 80, and the table patch_builtins returns runs it
// spec RRE-4.2: the patched progs gets the rerelease's table
#[test]
fn a_patched_progs_runs_the_rereleases_builtins() {
    let more = format!("void(entity e, string s) ex_localsound = #80;\n{TWO_SOUNDS}");
    let mut progs = player_progs("", "ex_localsound(self, \"misc/a.wav\");", &more);
    as_named_builtin(&mut progs, "ex_localsound");
    let builtins = patch_builtins(&mut progs, GameProfile::default());
    assert_eq!(builtins, BuiltinTable::Rerelease);
    let options = LoadOptions {
        builtins,
        ..LoadOptions::default()
    };
    let mut run = player_from(&ledge(), progs, options);
    run.packets();
    run.frames(1, 0.1).unwrap();
    assert_eq!(run.packets()[1], [56, 0, 2]);
}

/// `options` with the server writing in `protocol`, the host's launch protocol (NET-6.11).
fn speaking(protocol: Protocol) -> LoadOptions {
    LoadOptions {
        protocol: protocol.version(),
        ..LoadOptions::default()
    }
}

/// The serverinfo's protocol, its flags when it is 999, and maxclients after them, of a world
/// speaking `protocol`.
fn serverinfo_protocol(protocol: Protocol) -> (i32, Option<i32>, u8) {
    let mut run = running_with(&ledge(), "", "", Vec::new(), speaking(protocol));
    run.connect();
    let packets = run.packets();
    let mut r = Reader::new(&packets[0]);
    assert_eq!(r.byte(), 8);
    r.string();
    assert_eq!(r.byte(), 11, "svc_serverinfo");
    let version = r.long();
    let flags = (version == 999).then(|| r.long());
    (version, flags, r.byte())
}

// spec NET-6.1: the serverinfo names the protocol, 666 by default, and 999 its flags after it;
// the version line is id's
#[test]
fn the_serverinfo_names_the_protocol() {
    let mut run = running_with(&ledge(), "", "", Vec::new(), LoadOptions::default());
    run.connect();
    let packets = run.packets();
    let mut r = Reader::new(&packets[0]);
    assert_eq!(r.byte(), 8);
    assert!(r.string().starts_with("\x02\nVERSION 1.09 SERVER ("));
    assert_eq!(serverinfo_protocol(Protocol::FITZQUAKE), (666, None, 1));
    assert_eq!(serverinfo_protocol(Protocol::NETQUAKE), (15, None, 1));
    assert_eq!(
        serverinfo_protocol(Protocol::RMQ),
        (999, Some((1 << 7) | (1 << 1)), 1)
    );
}

// spec NET-6.2: every buffer writes in the server's protocol: under 999 a builtin's WriteCoord
// is a long of sixteenths and its WriteAngle a short
#[test]
fn the_builtins_write_in_the_servers_protocol() {
    let body = "WriteCoord(2, 1.5); WriteAngle(2, 90);";
    let more = format!("void() StartFrame = {{ {body} }};\n");
    let written = |protocol| {
        let mut run = player_with_options(&ledge(), "", "", &more, speaking(protocol));
        run.packets();
        run.frames(1, 0.1).unwrap();
        run.packets()[1].clone()
    };
    assert_eq!(written(Protocol::NETQUAKE), [12, 0, 64]);
    assert_eq!(written(Protocol::FITZQUAKE), [12, 0, 64]);
    assert_eq!(written(Protocol::RMQ), [24, 0, 0, 0, 0, 0x40]);
}

// spec NET-6.2: a Message written in a protocol encodes as it says
#[test]
fn a_message_writes_in_its_protocol() {
    let mut m = Message::new(64, Overflow::Fatal).with_protocol(Protocol::FITZQUAKE);
    m.write_coord(1.99);
    m.write_angle(359.9);
    m.write_angle16(90.0);
    assert_eq!(m.bytes(), [16, 0, 0, 0, 0x40]);
    assert_eq!(m.protocol(), Protocol::FITZQUAKE);
    let mut id = Message::new(64, Overflow::Fatal);
    id.write_coord(1.99);
    assert_eq!(id.bytes(), [15, 0], "id's 15 until told otherwise");
}

/// The entity updates of a FitzQuake datagram, each its number, its bits through the extend
/// bytes and its field bytes, the coordinates shorts and the angles bytes (666's).
fn fitz_updates(bytes: &[u8]) -> Vec<(usize, u32, Vec<u8>)> {
    let mut r = Reader::new(bytes);
    assert_eq!(r.byte(), 7, "svc_time");
    r.float();
    assert_eq!(r.byte(), 15, "svc_clientdata");
    let mut cbits = u32::from(u16::from_le_bytes([r.byte(), r.byte()]));
    if cbits & (1 << 15) != 0 {
        cbits |= u32::from(r.byte()) << 16;
    }
    if cbits & (1 << 23) != 0 {
        cbits |= u32::from(r.byte()) << 24;
    }
    let skip = |r: &mut Reader<'_>, n: usize| {
        for _ in 0..n {
            r.byte();
        }
    };
    let singles = [0, 1, 2, 5, 3, 6, 4, 7]
        .iter()
        .filter(|&&b| cbits & (1 << b) != 0)
        .count();
    skip(&mut r, singles);
    skip(&mut r, 4);
    skip(
        &mut r,
        [12, 13, 14]
            .iter()
            .filter(|&&b| cbits & (1 << b) != 0)
            .count(),
    );
    skip(&mut r, 2 + 5 + 1);
    skip(
        &mut r,
        (16..=25)
            .filter(|&b| b != 23 && cbits & (1 << b) != 0)
            .count(),
    );
    let mut out = Vec::new();
    while !r.done() && r.bytes[r.at] & 128 != 0 {
        let first = r.byte();
        let mut bits = u32::from(first & 127);
        if bits & 1 != 0 {
            bits |= u32::from(r.byte()) << 8;
        }
        if bits & (1 << 15) != 0 {
            bits |= u32::from(r.byte()) << 16;
        }
        if bits & (1 << 23) != 0 {
            bits |= u32::from(r.byte()) << 24;
        }
        let number = if bits & (1 << 14) != 0 {
            usize::try_from(r.short()).unwrap()
        } else {
            usize::from(r.byte())
        };
        let start = r.at;
        for bit in [10, 6, 11, 12, 13] {
            if bits & (1 << bit) != 0 {
                r.byte();
            }
        }
        for (i, angle_bit) in [8, 4, 9].into_iter().enumerate() {
            if bits & (1 << (1 + i)) != 0 {
                r.short();
            }
            if bits & (1 << angle_bit) != 0 {
                r.byte();
            }
        }
        for bit in [16, 20, 17, 18, 19] {
            if bits & (1 << bit) != 0 {
                r.byte();
            }
        }
        out.push((number, bits, r.bytes[start..r.at].to_vec()));
    }
    out
}

/// The datagram of the next frame of `run`.
fn next_datagram(run: &mut Running) -> Vec<u8> {
    run.packets();
    run.frames(1, 0.1).unwrap();
    run.packets()[0].clone()
}

const THING: &str = "void() worldspawn = { precache_model(\"progs/t.mdl\"); };\n\
    .float alpha; .float scale; entity the_thing;\n\
    void() thing = { setmodel(self, \"progs/t.mdl\"); the_thing = self; };\n";

// spec NET-6.3: under 666 a frame past a byte sets U_FRAME2 and U_EXTEND1, the high byte last;
// an alpha other than the baseline's sets U_ALPHA; under 15 neither
#[test]
fn entity_updates_carry_fitzquakes_bits() {
    let entities = entity("thing", "10 20 30", "");
    let source = format!("{THING}void() StartFrame = {{ the_thing.alpha = 0.5; }};\n");
    let mut run = player_with_entities(&source, &entities, Protocol::FITZQUAKE);
    // After the baselines, which the settle frames' StartFrame came before.
    run.world.set_float_field(2, "frame", 300.0);
    let updates = fitz_updates(&next_datagram(&mut run));
    let (_, bits, rest) = updates.iter().find(|u| u.0 == 2).unwrap().clone();
    assert_ne!(bits & (1 << 6), 0, "U_FRAME");
    assert_ne!(bits & (1 << 17), 0, "U_FRAME2");
    assert_ne!(bits & (1 << 16), 0, "U_ALPHA");
    assert_ne!(bits & (1 << 15), 0, "U_EXTEND1");
    // The frame's low byte, then no origin or angle moved, then the alpha and the high byte.
    assert_eq!(&rest[..3], [44, 128, 1]);
    let mut id = player_with_entities(&source, &entities, Protocol::NETQUAKE);
    id.world.set_float_field(2, "frame", 300.0);
    let (_, updates, _) = datagram(&next_datagram(&mut id));
    let (_, bits, rest) = updates.iter().find(|u| u.0 == 2).unwrap().clone();
    assert_eq!(u32::from(bits) & !0x7fff, 0, "no bit past 14");
    assert_eq!(rest[0], 44, "the frame's low byte alone");
}

/// A connected player whose map has `entities`, the server speaking `protocol`.
fn player_with_entities(source: &str, entities: &str, protocol: Protocol) -> Running {
    let source = format!(
        "{source}void() PutClientInServer = {{ self.health = 100; self.solid = 3; \
         self.movetype = 3; self.view_ofs = '0 0 22'; {PLAYER_SIZE} }};\n"
    );
    let mut run = running_with(&ledge(), &source, entities, Vec::new(), speaking(protocol));
    run.settle();
    run.connect();
    run
}

// spec NET-6.3: under 666 an entity whose alpha is ENTALPHA_ZERO is not sent unless it has
// effects; under 15 it is
#[test]
fn an_invisible_entity_is_not_sent() {
    let entities = entity("thing", "10 20 30", "");
    let source = format!("{THING}void() StartFrame = {{ the_thing.alpha = -1; }};\n");
    let numbers = |protocol| {
        let mut run = player_with_entities(&source, &entities, protocol);
        let mut seen = Vec::new();
        for effects in [0.0, 4.0] {
            run.world.set_float_field(2, "effects", effects);
            let bytes = next_datagram(&mut run);
            let numbers: Vec<usize> = if protocol == Protocol::NETQUAKE {
                datagram(&bytes).1.iter().map(|u| u.0).collect()
            } else {
                fitz_updates(&bytes).iter().map(|u| u.0).collect()
            };
            seen.push(numbers);
        }
        seen
    };
    assert_eq!(numbers(Protocol::NETQUAKE), [vec![1, 2], vec![1, 2]]);
    assert_eq!(
        numbers(Protocol::FITZQUAKE),
        [vec![1], vec![1, 2]],
        "invisible, then with effects"
    );
}

// spec NET-6.4: under 666 an entity spawned with an alpha key has svc_spawnbaseline2 with
// B_ALPHA and the alpha byte last; under 15 svc_spawnbaseline
#[test]
fn a_baseline_with_alpha_is_spawnbaseline2() {
    let entities = entity("thing", "8 0 0", "\"alpha\" \"0.5\"\n");
    let signon = |protocol| {
        let run = player_with_entities(THING, &entities, protocol);
        run.world.server.messages.signon.bytes().to_vec()
    };
    let fitz = signon(Protocol::FITZQUAKE);
    let at = fitz.iter().position(|&b| b == 42).unwrap();
    assert_eq!(&fitz[at..at + 4], [42, 2, 0, 1 << 2], "edict 2, B_ALPHA");
    // model, frame, colormap, skin, then three coords and angles, then the alpha.
    assert_eq!(fitz[at + 4 + 4 + 9], 128);
    let id = signon(Protocol::NETQUAKE);
    assert!(!id.contains(&42) || id.iter().position(|&b| b == 22).is_some());
    assert!(
        id.windows(3).any(|w| w == [22, 2, 0]),
        "svc_spawnbaseline for edict 2"
    );
}

// spec NET-6.5: makestatic under 666 writes svc_spawnstatic2 with B_ALPHA for an alpha, and
// nothing for ENTALPHA_ZERO; under 15 svc_spawnstatic for both
#[test]
fn statics_with_alpha() {
    let source = "void() worldspawn = { precache_model(\"progs/t.mdl\"); };\n\
        void() thing = { setmodel(self, \"progs/t.mdl\"); makestatic(self); };\n";
    let signon = |protocol, alpha: &str| {
        let entities = entity("thing", "8 0 0", &format!("\"alpha\" \"{alpha}\"\n"));
        let run = player_with_entities(source, &entities, protocol);
        run.world.server.messages.signon.bytes().to_vec()
    };
    let half = signon(Protocol::FITZQUAKE, "0.5");
    let at = half.iter().position(|&b| b == 43).unwrap();
    assert_eq!(half[at + 1], 1 << 2, "B_ALPHA");
    assert_eq!(
        half[at + 2 + 4 + 9],
        128,
        "the alpha after the origin and angles"
    );
    assert!(!signon(Protocol::FITZQUAKE, "-1").contains(&20));
    assert!(!signon(Protocol::FITZQUAKE, "-1").contains(&43));
    assert!(signon(Protocol::NETQUAKE, "-1").contains(&20));
    assert!(signon(Protocol::NETQUAKE, "0.5").contains(&20));
}

// spec NET-6.6: under 666 ammo past a byte sets its high-byte bit and SU_EXTEND1, the high
// byte after the weapon; under 15 it is the low byte alone
#[test]
fn client_data_sends_high_bytes() {
    let put = "self.ammo_nails = 300; self.weapon = 1;";
    let data = |protocol| {
        let mut run = player_with_options(&ledge(), put, "", "", speaking(protocol));
        run.packets();
        run.frames(1, 0.1).unwrap();
        run.packets()[0].clone()
    };
    let fitz = data(Protocol::FITZQUAKE);
    assert_eq!(fitz[5], 15, "svc_clientdata");
    let bits = u32::from(u16::from_le_bytes([fitz[6], fitz[7]])) | (u32::from(fitz[8]) << 16);
    assert_ne!(bits & (1 << 15), 0, "SU_EXTEND1");
    assert_ne!(bits & (1 << 20), 0, "SU_NAILS2");
    let id = data(Protocol::NETQUAKE);
    let id_bits = u16::from_le_bytes([id[6], id[7]]);
    assert_eq!(id_bits & (1 << 15), 0);
    assert_eq!(
        fitz.len(),
        id.len() + 2,
        "the extend byte and the high byte"
    );
    let nails2 = fitz.len() - id.len();
    assert_eq!(nails2, 2);
}

/// A connected player whose server has 300 sounds precached, the last `big.wav`, past id's
/// 256 (as vkQuake's limits allow), the server speaking `protocol`; `pre` is the player's
/// `PlayerPreThink`.
fn many_sounds(pre: &str, protocol: Protocol) -> Running {
    let mut run = player_with_options(&ledge(), "", pre, "", speaking(protocol));
    let engine = run.world.server.builtins.engine_mut();
    while engine.sound_precache.len() < 300 {
        let n = engine.sound_precache.len();
        engine.sound_precache.push(format!("s{n}.wav"));
    }
    engine.sound_precache.push("big.wav".to_owned());
    run
}

// spec NET-6.7: under 666 a sound past 255 is SND_LARGESOUND and a short; under 15 it is not
// sent
#[test]
fn a_large_sound_is_sent_as_a_short() {
    let pre = "sound(self, 1, \"big.wav\", 1, 1);";
    let fitz = next_datagram(&mut many_sounds(pre, Protocol::FITZQUAKE));
    let at = fitz.iter().position(|&b| b == 6).unwrap();
    assert_eq!(fitz[at + 1], 1 << 4, "SND_LARGESOUND");
    // The entity and channel short, then the sound, 300, as a short.
    assert_eq!(&fitz[at + 2..at + 6], [(1 << 3) | 1, 0, 44, 1]);
    let id = next_datagram(&mut many_sounds(pre, Protocol::NETQUAKE));
    assert!(!id.windows(2).any(|w| w == [6, 0]), "no svc_sound");
    let last = "sound(self, 1, \"s255.wav\", 1, 1);";
    let id = next_datagram(&mut many_sounds(last, Protocol::NETQUAKE));
    let sent = [6, 0, (1 << 3) | 1, 0, 255];
    assert!(id.windows(sent.len()).any(|w| w == sent), "255 is a byte");
}

// spec NET-6.5: under 666 an ambient sound past 255 is svc_spawnstaticsound2 with the sound as
// a short; under 15 it is not written
#[test]
fn a_large_ambient_sound_is_spawnstaticsound2() {
    let pre = "ambientsound('8 0 0', \"big.wav\", 1, 1);";
    let signon = |protocol| {
        let mut run = many_sounds(pre, protocol);
        next_datagram(&mut run);
        run.world.server.messages.signon.bytes().to_vec()
    };
    let fitz = signon(Protocol::FITZQUAKE);
    let at = fitz.iter().rposition(|&b| b == 44).unwrap();
    // Three coordinates, then the sound 300 as a short, the volume and the attenuation.
    assert_eq!(fitz[at - 1 - 6], 44, "svc_spawnstaticsound2");
    assert_eq!(&fitz[at..at + 4], [44, 1, 255, 64]);
    let id = signon(Protocol::NETQUAKE);
    assert!(!id.contains(&44));
}

// spec NET-6.9: under 666 an entity that thinks at an interval other than a tenth sends
// U_LERPFINISH with the time to its next think in 255ths; one at a tenth does not, nor does
// any under 15
#[test]
fn the_next_think_is_sent() {
    let finish = |interval: f32, protocol: Protocol| {
        let source = format!(
            "{THING}void() tick = {{ self.nextthink = time + {interval}; }};\n\
             void() walker = {{ setmodel(self, \"progs/t.mdl\"); self.movetype = 4; \
             self.think = tick; self.nextthink = time + {interval}; }};\n"
        );
        let entities = entity("walker", "10 20 30", "");
        let mut run = player_with_entities(&source, &entities, protocol);
        let mut seen = Vec::new();
        for _ in 0..12 {
            let bytes = next_datagram(&mut run);
            if protocol == Protocol::NETQUAKE {
                continue;
            }
            if let Some((_, bits, tail)) = fitz_updates(&bytes).into_iter().find(|u| u.0 == 2)
                && bits & (1 << 19) != 0
            {
                seen.push(*tail.last().unwrap());
            }
        }
        seen
    };
    let fifth = finish(0.2, Protocol::FITZQUAKE);
    assert!(!fifth.is_empty());
    assert!(fifth.iter().all(|&b| b <= 51), "{fifth:?}");
    assert!(
        finish(0.1, Protocol::FITZQUAKE).is_empty(),
        "a tenth is not sent"
    );
    assert!(finish(0.2, Protocol::NETQUAKE).is_empty());
}

// spec NET-6.1: under 666 and 999 the buffers are QuakeSpasm's, so 300 moving things, which do
// not fit id's 1024-byte datagram, are all sent
#[test]
fn fitzquake_buffers_hold_what_ids_cannot() {
    let many = "void() worldspawn = { precache_model(\"progs/t.mdl\"); local float i; i = 0; \
        while (i < 300) { local entity e; e = spawn(); setmodel(e, \"progs/t.mdl\"); \
        setorigin(e, '0 0 0' + i * '1 0 0'); e.movetype = 8; e.velocity = '100 100 100'; \
        i = i + 1; } };\n";
    let mut rmq = player_with_options(&ledge(), "", "", many, speaking(Protocol::RMQ));
    let datagram = next_datagram(&mut rmq);
    assert!(datagram.len() > NET_MAX_DATAGRAM, "{}", datagram.len());
    let mut id = player_with_options(&ledge(), "", "", many, netquake());
    assert!(next_datagram(&mut id).len() <= NET_MAX_DATAGRAM);
}

/// The protocol the serverinfo of `run`'s world names.
fn protocol_sent(run: &mut Running) -> i32 {
    run.connect();
    let packets = run.packets();
    let mut r = Reader::new(&packets[0]);
    r.byte();
    r.string();
    r.byte();
    r.long()
}

/// A world loaded with `options`, its console's lines taken.
fn loaded(options: LoadOptions) -> (Running, Vec<String>) {
    let mut run = running_with(&ledge(), "", "", Vec::new(), options);
    let lines = run
        .world
        .take_console_output()
        .iter()
        .map(|line| String::from_utf8_lossy(line).into_owned())
        .collect();
    (run, lines)
}

/// [`LoadOptions`] with the startup text `text`.
fn starting(text: &str, protocol: ProtocolVersion) -> LoadOptions {
    LoadOptions {
        startup: text.as_bytes().to_vec(),
        protocol,
        ..LoadOptions::default()
    }
}

// spec NET-6.11: the map loads in sv_protocol's protocol: the launch protocol, 666 by default,
// then what the console set before the map; a value other than 15, 666 or 999 is refused
// and the protocol kept
#[test]
fn sv_protocol_chooses_the_maps_protocol() {
    let with =
        |text: &str, launch: ProtocolVersion| protocol_sent(&mut loaded(starting(text, launch)).0);
    assert_eq!(with("", ProtocolVersion::default()), 666);
    assert_eq!(with("", ProtocolVersion::NetQuake), 15);
    assert_eq!(with("", ProtocolVersion::Rmq), 999);
    assert_eq!(
        with("sv_protocol 15", ProtocolVersion::Rmq),
        15,
        "the console's wins"
    );
    assert_eq!(with("sv_protocol 999", ProtocolVersion::default()), 999);
    assert_eq!(
        with("sv_protocol 16", ProtocolVersion::NetQuake),
        15,
        "refused, kept"
    );
    assert_eq!(with("sv_protocol 666", ProtocolVersion::NetQuake), 666);
    assert_eq!(with("sv_protocol 666", ProtocolVersion::Rmq), 666);
    let (mut both, _) = loaded(starting(
        "skill 3; sv_protocol 15",
        ProtocolVersion::default(),
    ));
    assert_eq!(both.world.setting("skill"), Some(3.0));
    assert_eq!(protocol_sent(&mut both), 15);
    let (_, lines) = loaded(starting("sv_protocol junk", ProtocolVersion::default()));
    assert_eq!(lines, ["sv_protocol must be 15 or 666 or 999"]);
    let (_, lines) = loaded(starting("sv_protocol 15", ProtocolVersion::default()));
    assert!(lines.is_empty(), "no map is running yet: {lines:?}");
}

/// What the console prints for `text` while the map runs.
fn typed(run: &mut Running, text: &str) -> Vec<String> {
    run.world.console(text);
    run.world.execute_console(&Progs::read(&run.progs).unwrap());
    run.world
        .take_console_output()
        .iter()
        .map(|line| String::from_utf8_lossy(line).into_owned())
        .collect()
}

/// A world under `protocol` whose worldspawn precaches `count` models and as many sounds, and
/// spawns `count` edicts; `startup` runs before it.
fn crowded(
    count: usize,
    protocol: ProtocolVersion,
    startup: &str,
) -> Result<crate::World, crate::WorldError> {
    let source = format!(
        "string(float f) ftos = #26;\n\
         void() worldspawn = {{ local float n; local string s; n = 0; while (n < {count}) {{ \
         s = ftos(n); precache_model(s); precache_sound(s); spawn(); n = n + 1; }} }};\n"
    );
    let progs_bytes = compile(&source);
    let progs = Progs::read(&progs_bytes).map_err(|e| crate::WorldError::Progs(e.to_string()))?;
    let mut map = bsp(&ledge());
    map.entity_lump = b"{\n\"classname\" \"worldspawn\"\n}\n";
    let files = std::rc::Rc::new(|_: &str| None);
    crate::World::load(&progs, "test", &map, files, starting(startup, protocol))
}

// spec NET-6.12, EDICT-1.10, LIMIT-6.3: under QuakeSpasm's protocols a map past id's counts is
// spawned, in an array of `max_edicts`, from 600 to 32000; under 15 the counts are id's
#[test]
fn the_protocol_gives_the_counts() {
    for protocol in [ProtocolVersion::FitzQuake, ProtocolVersion::Rmq] {
        let capacity = |startup: &str| {
            let world = crowded(1, protocol, startup).unwrap();
            world.machine().edicts().capacity().get()
        };
        assert_eq!(capacity(""), 8192);
        assert_eq!(capacity("max_edicts 1000"), 1000);
        assert_eq!(capacity("max_edicts 256"), 600);
        assert_eq!(capacity("max_edicts -1"), 600);
        assert_eq!(capacity("max_edicts 99999"), 32_000);
        let world = crowded(700, protocol, "").unwrap();
        assert!(world.num_edicts() > 700);
        assert_eq!(
            world.server.builtins.engine().precache_room,
            Some(qc_builtins::PrecacheRoom {
                models: 4096,
                sounds: 2048
            })
        );
        let full = crowded(700, protocol, "max_edicts 650").err().unwrap();
        assert!(full.to_string().contains("no free edicts"), "{full}");
        let full = crowded(2048, protocol, "").err().unwrap();
        assert!(
            full.to_string().contains("PF_precache_sound: overflow"),
            "{full}"
        );
    }
    let full = crowded(300, ProtocolVersion::NetQuake, "").err().unwrap();
    assert!(full.to_string().contains("overflow"), "{full}");
    let id = crowded(1, ProtocolVersion::NetQuake, "max_edicts 9000").unwrap();
    assert_eq!(
        id.machine().edicts().capacity(),
        qc_edict::EdictCapacity::ID
    );
}

// spec NET-6.12: Max_Edicts_f's message, for a set that changes the value while a map runs
#[test]
fn max_edicts_changes_on_the_next_map() {
    let (mut run, lines) = loaded(starting("max_edicts 1000", ProtocolVersion::default()));
    assert!(lines.is_empty(), "no map is running yet: {lines:?}");
    assert!(typed(&mut run, "max_edicts 1000\n").is_empty());
    assert_eq!(
        typed(&mut run, "max_edicts 2000\n"),
        ["Changes to max_edicts will not take effect until the next time a map is loaded."]
    );
    assert_eq!(run.world.machine().edicts().capacity().get(), 1000);
}

// spec NET-6.11: SV_Protocol_f's answers: the value with no argument, the usage with more than
// one, a change while a map runs taking the next level, which the host state carries; it is
// no setting
#[test]
fn sv_protocol_answers_as_quakespasm_does() {
    let (mut run, _) = loaded(starting("", ProtocolVersion::default()));
    assert_eq!(
        typed(&mut run, "sv_protocol\n"),
        ["\"sv_protocol\" is \"666\""]
    );
    assert_eq!(
        typed(&mut run, "sv_protocol 15 999\n"),
        ["usage: sv_protocol <protocol>"]
    );
    assert_eq!(
        typed(&mut run, "sv_protocol 15\n"),
        ["changes will not take effect until the next level load."]
    );
    assert_eq!(
        typed(&mut run, "sv_protocol\n"),
        ["\"sv_protocol\" is \"15\""]
    );
    assert_eq!(run.world.setting("sv_protocol"), None);
    assert_eq!(protocol_sent(&mut run), 666, "this map keeps its protocol");
    let host = run.world.host_state();
    let mut next = running_from(
        &ledge(),
        run.progs.clone(),
        "",
        Vec::new(),
        LoadOptions {
            host: Some(host),
            protocol: ProtocolVersion::Rmq,
            ..LoadOptions::default()
        },
    );
    assert_eq!(
        protocol_sent(&mut next),
        15,
        "the kept host's, not the launch's"
    );
}

mod hexen2;

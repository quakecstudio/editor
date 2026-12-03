// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::cast_possible_truncation,
    reason = "test code: a failed unwrap, index or match is a failed test, and each nail byte is \
              its twelve bits' share"
)]

use qs_sim::protocol::quakeworld::{
    PF_COMMAND, PF_DEAD, PF_GIB, PF_MODEL, PF_MSEC, PF_SKINNUM, PF_VELOCITY1, PF_WEAPONFRAME,
    PROTOCOL_VERSION, STAT_ITEMS, SVC_BIGKICK, SVC_DELTAPACKETENTITIES, SVC_DISCONNECT,
    SVC_MODELLIST, SVC_NAILS, SVC_PACKETENTITIES, SVC_PLAYERINFO, SVC_SERVERDATA, SVC_SERVERINFO,
    SVC_SETINFO, SVC_SOUNDLIST, SVC_STUFFTEXT, SVC_TEMP_ENTITY, SVC_UPDATESTAT, SVC_UPDATEUSERINFO,
    TE_BLOOD, TE_EXPLOSION, TE_GUNSHOT, TE_LIGHTNINGBLOOD, U_COLORMAP, U_MOREBITS, U_ORIGIN1,
    U_REMOVE,
};

use super::{QuakeWorld, Role, Stage};
use crate::client::{Client, Event, MissionPacks, ParseError, stat};
use crate::models::{ModelInfo, ModelKind, Models, Random};

/// The map's `checksum2` the tests' clients play.
const MAP_CHECK: u32 = 0xdead_beef;
/// The serverdata's level count.
const SERVERCOUNT: i32 = 7;

/// The CRC the tests' `progs/player.mdl` has.
const PLAYER_CRC: u16 = 0x1234;
/// The CRC the tests' `progs/eyes.mdl` has.
const EYES_CRC: u16 = 0x5678;

/// Models that are all there: the explosion a sprite of three frames, every other a brush;
/// player.mdl and eyes.mdl with CRCs of their own.
struct AnyModel;

impl Models for AnyModel {
    fn describe(&mut self, name: &str) -> Option<ModelInfo> {
        let kind = if name == "progs/s_explod.spr" {
            ModelKind::Sprite { frames: 3 }
        } else {
            ModelKind::Brush
        };
        let crc = match name {
            "progs/player.mdl" => PLAYER_CRC,
            "progs/eyes.mdl" => EYES_CRC,
            _ => 0,
        };
        Some(ModelInfo {
            kind,
            crc,
            ..ModelInfo::brush()
        })
    }
}

/// `rand ()` always 0.
struct NoRand;

impl Random for NoRand {
    fn rand(&mut self) -> i32 {
        0
    }
}

/// A message as the server writes it.
#[derive(Default)]
struct Msg(Vec<u8>);

impl Msg {
    fn byte(mut self, b: u8) -> Self {
        self.0.push(b);
        self
    }

    fn short(mut self, s: i16) -> Self {
        self.0.extend(s.to_le_bytes());
        self
    }

    fn long(mut self, l: i32) -> Self {
        self.0.extend(l.to_le_bytes());
        self
    }

    fn float(mut self, f: f32) -> Self {
        self.0.extend(f.to_le_bytes());
        self
    }

    fn string(mut self, s: &str) -> Self {
        self.0.extend(s.as_bytes());
        self.0.push(0);
        self
    }

    /// A coordinate in eighths of a unit.
    fn coord(self, c: f32) -> Self {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "test code: each coordinate is a whole number of eighths in a short"
        )]
        let eighths = (c * 8.0) as i16;
        self.short(eighths)
    }

    fn coords(self, c: [f32; 3]) -> Self {
        self.coord(c[0]).coord(c[1]).coord(c[2])
    }
}

/// `svc_serverdata` for slot `playernum`, its spectator bit as given.
fn serverdata(playernum: u8) -> Msg {
    let mut msg = Msg::default()
        .byte(SVC_SERVERDATA)
        .long(PROTOCOL_VERSION)
        .long(SERVERCOUNT)
        .string("qw")
        .byte(playernum)
        .string("The Room");
    for var in 0..10_u8 {
        msg = msg.float(f32::from(var));
    }
    msg
}

/// A list message: its first count, the names, the empty string and the next part's count.
fn list(svc: u8, first: u8, names: &[&str], next: u8) -> Msg {
    let mut msg = Msg::default().byte(svc).byte(first);
    for name in names {
        msg = msg.string(name);
    }
    msg.byte(0).byte(next)
}

/// The server commands the events ask for.
fn commands(events: &[Event]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::ServerCommand(text) => Some(String::from_utf8(text.clone()).unwrap()),
            _ => None,
        })
        .collect()
}

/// Reads `msg` as one packet in a frame of `frametime`.
fn read(client: &mut Client, frametime: f32, msg: Msg) -> Result<Vec<Event>, ParseError> {
    client.frame(frametime, &[msg.0], &mut AnyModel, &mut NoRand)
}

/// A client given the serverdata for slot 0 and both lists, player.mdl and spike.mdl the
/// server's first two models.
fn signed_on() -> Client {
    let mut client = Client::quake_world(MissionPacks::Standard, MAP_CHECK);
    read(&mut client, 0.0, serverdata(0)).unwrap();
    read(
        &mut client,
        0.0,
        list(SVC_SOUNDLIST, 0, &["weapons/r_exp3.wav"], 0),
    )
    .unwrap();
    read(
        &mut client,
        0.0,
        list(
            SVC_MODELLIST,
            0,
            &["maps/room.bsp", "progs/player.mdl", "progs/spike.mdl"],
            0,
        ),
    )
    .unwrap();
    client
}

fn qw(client: &Client) -> &QuakeWorld {
    client.quake_world_state().unwrap()
}

// spec QW-14.2: the serverdata clears the client, takes the slot without the spectator bit,
// prints the level under the divider and asks for the first sound list; a protocol other than
// 28 ends the connection
#[test]
fn the_serverdata_starts_the_signon() {
    let mut client = Client::quake_world(MissionPacks::Standard, MAP_CHECK);
    assert_eq!(qw(&client).stage(), Stage::Connected);
    let events = read(&mut client, 0.0, serverdata(128 | 3)).unwrap();
    let qw = qw(&client);
    assert_eq!(qw.stage(), Stage::OnServer);
    assert_eq!(qw.role(), Role::Spectator);
    assert_eq!(qw.playernum(), 3);
    assert_eq!(qw.map_check(), MAP_CHECK);
    assert_eq!(client.viewentity(), 4);
    assert_eq!(client.scores().len(), 32);
    assert_eq!(commands(&events), ["soundlist 7 0"]);
    let Event::Print(name) = &events[1] else {
        panic!("{events:?}")
    };
    assert_eq!(name, b"\x02The Room\n");
    read(&mut client, 0.0, serverdata(0)).unwrap();
    assert_eq!(client.quake_world_state().unwrap().role(), Role::Player);
    let mut wrong = Msg::default().byte(SVC_SERVERDATA).long(15);
    wrong.0.extend(&serverdata(0).0[5..]);
    assert!(matches!(
        read(&mut client, 0.0, wrong),
        Err(ParseError::Version(15))
    ));
}

// spec QW-14.2: a list with more to come asks for its next part; the sound list whole asks for
// the models, and the model list whole loads each model, the client's own after the server's,
// and asks for the signon buffers with the map's checksum
#[test]
fn the_lists_come_in_parts_and_end_in_prespawn() {
    let mut client = Client::quake_world(MissionPacks::Standard, MAP_CHECK);
    read(&mut client, 0.0, serverdata(0)).unwrap();
    let events = read(&mut client, 0.0, list(SVC_SOUNDLIST, 0, &["a.wav"], 1)).unwrap();
    assert_eq!(commands(&events), ["soundlist 7 1"]);
    let events = read(&mut client, 0.0, list(SVC_SOUNDLIST, 1, &["b.wav"], 0)).unwrap();
    assert_eq!(commands(&events), ["modellist 7 0"]);
    let events = read(
        &mut client,
        0.0,
        list(SVC_MODELLIST, 0, &["maps/room.bsp"], 1),
    )
    .unwrap();
    assert_eq!(commands(&events), ["modellist 7 1"]);
    let events = read(
        &mut client,
        0.0,
        list(SVC_MODELLIST, 1, &["progs/player.mdl", "progs/eyes.mdl"], 0),
    )
    .unwrap();
    let Some(Event::NewMap { models, sounds, .. }) =
        events.iter().find(|e| matches!(e, Event::NewMap { .. }))
    else {
        panic!("{events:?}")
    };
    assert_eq!(
        models,
        &[
            "maps/room.bsp",
            "progs/player.mdl",
            "progs/eyes.mdl",
            "progs/bolt.mdl",
            "progs/bolt2.mdl",
            "progs/bolt3.mdl",
            "progs/s_explod.spr"
        ]
    );
    assert_eq!(sounds, &["a.wav", "b.wav"]);
    assert_eq!(
        commands(&events),
        [
            format!("setinfo pmodel {PLAYER_CRC}"),
            format!("setinfo emodel {EYES_CRC}"),
            format!("prespawn 7 0 {}", MAP_CHECK.cast_signed())
        ]
    );
    assert_eq!(client.entities()[0].model, 1);
}

// spec QW-15.10: the stuffed strings of one packet run as one text once it is read, so a
// command stuffed in pieces runs whole; a packet's unfinished last line still runs
#[test]
fn a_packets_stuffed_text_runs_as_one() {
    let mut client = signed_on();
    let packet = Msg::default()
        .byte(SVC_STUFFTEXT)
        .string("color ")
        .byte(SVC_STUFFTEXT)
        .string("13")
        .byte(SVC_STUFFTEXT)
        .string("\ncmd say")
        .byte(SVC_STUFFTEXT)
        .string(" hi\nskin");
    let events = read(&mut client, 0.0, packet).unwrap();
    let stuffed: Vec<&[u8]> = events
        .iter()
        .filter_map(|e| match e {
            Event::StuffText(text) => Some(text.as_slice()),
            _ => None,
        })
        .collect();
    assert_eq!(stuffed, [&b"color 13\n"[..], b"skin\n"]);
    assert_eq!(commands(&events), ["say hi"]);
}

// spec QW-15.10: text stuffed before a disconnect in the same packet still runs, before the
// disconnect, as `Host_EndGame` leaves `Cbuf_AddText`'s buffer to run
#[test]
fn stuffed_text_before_a_disconnect_runs() {
    let mut client = signed_on();
    let packet = Msg::default()
        .byte(SVC_STUFFTEXT)
        .string("color 13\n")
        .byte(SVC_DISCONNECT);
    let events = read(&mut client, 0.0, packet).unwrap();
    assert_eq!(
        events.get(events.len().saturating_sub(2)..),
        Some(&[Event::StuffText(b"color 13\n".to_vec()), Event::Disconnect][..])
    );
}

// spec QW-14.2: a stuffed `cmd` line goes to the server without its first word, a full
// serverinfo replaces the client's, `changing` waits for the next serverdata and `reconnect`
// then asks for it; any other line is the host's
// spec QW-14.5: `skins` asks to begin while the client is not yet active, and not after
#[test]
fn stuffed_text_runs_the_clients_commands() {
    let mut client = signed_on();
    let stuffed = |text: &str| Msg::default().byte(SVC_STUFFTEXT).string(text);
    let events = read(
        &mut client,
        0.0,
        stuffed("cmd spawn 7 0\nskins\nfullserverinfo \"\\maxfps\\72\"\nbind x y\ncmd\n"),
    )
    .unwrap();
    assert_eq!(commands(&events), ["spawn 7 0", "begin 7"]);
    assert_eq!(qw(&client).serverinfo(), b"\\maxfps\\72");
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::StuffText(t) if t == b"bind x y\n"))
    );
    let events = read(&mut client, 0.0, stuffed("fullserverinfo\n")).unwrap();
    assert!(matches!(&events[0], Event::Print(t) if t.starts_with(b"usage")));
    let events = read(&mut client, 0.0, stuffed("reconnect\n")).unwrap();
    assert!(commands(&events).is_empty(), "not while on the server");
    read(
        &mut client,
        0.0,
        Msg::default().byte(SVC_PACKETENTITIES).short(0),
    )
    .unwrap();
    assert_eq!(qw(&client).stage(), Stage::Active);
    let events = read(&mut client, 0.0, stuffed("skins\n")).unwrap();
    assert!(commands(&events).is_empty(), "already active");
    read(&mut client, 0.0, stuffed("changing\n")).unwrap();
    assert_eq!(qw(&client).stage(), Stage::Connected);
    let events = read(&mut client, 0.0, stuffed("reconnect\n")).unwrap();
    assert_eq!(commands(&events), ["new"]);
}

/// `svc_playerinfo` for slot `num` at `origin`, looking at `angles`, with `flags` beyond the
/// command and the velocity's first axis.
fn playerinfo(num: u8, origin: [f32; 3], angles: [f32; 3], flags: i32) -> Msg {
    let flags = flags | PF_MSEC | PF_COMMAND | PF_VELOCITY1;
    let mut msg = Msg::default()
        .byte(SVC_PLAYERINFO)
        .byte(num)
        .short(i16::try_from(flags).unwrap())
        .coords(origin)
        .byte(4)
        .byte(13)
        // The command: CM_ANGLE1 | CM_ANGLE2, the pitch and yaw, then msec.
        .byte(0x01 | 0x80)
        .short(angle16(angles[0]))
        .short(angle16(angles[1]))
        .byte(13)
        .short(100);
    if flags & PF_WEAPONFRAME != 0 {
        msg = msg.byte(5);
    }
    msg
}

/// An angle in 65536ths of a turn.
fn angle16(degrees: f32) -> i16 {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "test code: each angle is a whole number of steps"
    )]
    let steps = (degrees * 65536.0 / 360.0) as i32;
    i16::try_from(steps).unwrap()
}

// spec QW-14.3: each player in the frame is put in its slot at its origin, its body's pitch a
// third of its view's, and each packet entity from its baseline, keeping a colormap only for a
// player's model; a frame with a removal in its full update is dropped
// spec QW-14.7: the first frame after the signon makes the client active; its own player is the
// view's, its velocity and weapon frame, the view 22 units up, -16 dead and 8 gibbed
#[test]
fn a_frame_places_the_players_and_entities() {
    let mut client = signed_on();
    assert_eq!(qw(&client).stage(), Stage::OnServer);
    let mut msg = playerinfo(0, [8.0, 16.0, 24.0], [30.0, 90.0, 0.0], PF_WEAPONFRAME);
    msg.0
        .extend(playerinfo(1, [-8.0, 0.0, 24.0], [-15.0, 0.0, 0.0], PF_DEAD).0);
    // Entity 40 on player.mdl (2) wearing slot 2's colours; 41 on spike.mdl (3) with them.
    let entity = |m: Msg, number: i16, model: u8| {
        m.short(number | u16::try_from(U_MOREBITS | U_ORIGIN1).unwrap().cast_signed())
            .byte(u8::try_from(U_COLORMAP | 0x04).unwrap())
            .byte(model)
            .byte(2)
            .coord(64.0)
    };
    let packet = entity(
        entity(Msg::default().byte(SVC_PACKETENTITIES), 40, 2),
        41,
        3,
    )
    .short(0);
    msg.0.extend(packet.0);
    read(&mut client, 1.0, msg).unwrap();
    assert_eq!(qw(&client).stage(), Stage::Active);
    let me = &client.entities()[1];
    assert_eq!(me.msg_origins[0], [8.0, 16.0, 24.0]);
    assert!(
        (me.msg_angles[0][0] + 10.0).abs() < 0.01,
        "{:?}",
        me.msg_angles
    );
    assert!((me.msg_angles[0][1] - 90.0).abs() < 0.01);
    assert_eq!(me.model, 2, "player.mdl when the flags name none");
    assert_eq!(me.colormap, 1);
    assert_eq!(client.viewheight, 22.0);
    assert_eq!(client.mvelocity[0], [100.0, 0.0, 0.0]);
    assert_eq!(client.stats[stat::WEAPONFRAME], 5);
    let other = &client.entities()[2];
    assert_eq!(other.msg_origins[0], [-8.0, 0.0, 24.0]);
    assert_eq!(other.colormap, 2);
    assert_eq!(client.entities()[40].colormap, 2);
    assert_eq!(client.entities()[40].msg_origins[0][0], 64.0);
    assert_eq!(client.entities()[41].colormap, 0, "not a player's model");
    let removed = Msg::default()
        .byte(SVC_PACKETENTITIES)
        .short(40 | i16::try_from(U_REMOVE).unwrap())
        .short(41)
        .short(0);
    let kept = qw(&client).entities.clone();
    read(&mut client, 1.0, removed).unwrap();
    assert_eq!(qw(&client).entities.len(), 2);
    assert_eq!(qw(&client).entities, kept, "the last valid frame's");
    assert!(!qw(&client).valid);
    for (flags, height) in [(PF_DEAD, -16.0), (PF_GIB | PF_DEAD, 8.0)] {
        let mut msg = playerinfo(0, [0.0; 3], [0.0; 3], flags);
        msg.0.extend([SVC_PACKETENTITIES, 0, 0]);
        read(&mut client, 1.0, msg).unwrap();
        assert_eq!(client.viewheight, height);
    }
}

// spec QW-14.3: a player is drawn only from the packet that names it, with its own skin
// whatever its model
#[test]
fn a_player_not_in_the_packet_is_not_drawn() {
    let mut client = signed_on();
    let mut msg = playerinfo(0, [0.0; 3], [0.0; 3], 0);
    // Slot 1 on spike.mdl (3), skin 2: PF_MODEL's byte, then PF_SKINNUM's.
    msg.0.extend(
        playerinfo(1, [-8.0, 0.0, 24.0], [0.0; 3], PF_MODEL | PF_SKINNUM)
            .byte(3)
            .byte(2)
            .0,
    );
    msg.0.extend([SVC_PACKETENTITIES, 0, 0]);
    read(&mut client, 1.0, msg).unwrap();
    let other = &client.entities()[2];
    assert_eq!(other.model, 3);
    assert_eq!(other.skin, 2, "its skin on a model not player.mdl");
    let mut msg = playerinfo(0, [0.0; 3], [0.0; 3], 0);
    msg.0.extend([SVC_PACKETENTITIES, 0, 0]);
    read(&mut client, 1.0, msg).unwrap();
    assert_eq!(
        client.entities()[2].model,
        0,
        "slot 1 is not in this packet"
    );
    assert_eq!(client.entities()[1].model, 2);
}

// spec QW-14.4: a serverinfo key that starts with `*` is refused, and any other is set
#[test]
fn the_server_cannot_set_a_star_key_in_the_serverinfo() {
    let mut client = signed_on();
    let msg = Msg::default()
        .byte(SVC_SERVERINFO)
        .string("*version")
        .string("x")
        .byte(SVC_SERVERINFO)
        .string("maxfps")
        .string("72");
    read(&mut client, 0.0, msg).unwrap();
    assert_eq!(qw(&client).serverinfo(), b"\\maxfps\\72");
}

// spec QW-14.3: the client asks for no delta, so a delta packet ends the connection
#[test]
fn a_delta_packet_is_refused() {
    let mut client = signed_on();
    let delta = Msg::default()
        .byte(SVC_DELTAPACKETENTITIES)
        .byte(0)
        .short(0);
    assert!(matches!(
        read(&mut client, 0.0, delta),
        Err(ParseError::Illegible(_))
    ));
}

// spec QW-14.3: each nail is six bytes, twelve bits of two units from -4096 per axis, a pitch
// in sixteenths of a turn and a yaw in 256ths, drawn on spike.mdl for the frame it came in
#[test]
fn nails_are_unpacked_and_drawn_for_their_frame() {
    let mut client = signed_on();
    // x = 2049 steps, y = 2050, z = 2051, pitch 4 sixteenths, yaw 64 256ths.
    let (x, y, z) = (2049_u16, 2050_u16, 2051_u16);
    let bytes = [
        (x & 0xff) as u8,
        ((x >> 8) | ((y & 0x0f) << 4)) as u8,
        (y >> 4) as u8,
        (z & 0xff) as u8,
        ((z >> 8) | (4 << 4)) as u8,
        64,
    ];
    let mut msg = Msg::default().byte(SVC_NAILS).byte(1);
    msg.0.extend(bytes);
    read(&mut client, 0.0, msg).unwrap();
    let nails = &qw(&client).projectiles;
    assert_eq!(nails.len(), 1);
    assert_eq!(nails[0].origin, [2.0, 4.0, 6.0]);
    assert_eq!(nails[0].angles, [90.0, 90.0, 0.0]);
    assert!(client.visedicts.iter().any(|e| e.model.0 == 3));
    read(&mut client, 0.0, Msg::default()).unwrap();
    assert!(
        qw(&client).projectiles.is_empty(),
        "dropped with the next packet"
    );
}

// spec QW-14.6: gunshot and blood carry a count of twenty particles each, lightning blood is
// its own fifty, and an explosion adds its sprite, one frame a tenth of a second until its
// last
#[test]
fn temp_entities_read_as_quakeworld_writes_them() {
    let mut client = signed_on();
    let te = |kind: u8| Msg::default().byte(SVC_TEMP_ENTITY).byte(kind);
    read(&mut client, 0.0, te(TE_GUNSHOT).byte(2).coords([0.0; 3])).unwrap();
    assert_eq!(client.particles().active().len(), 40);
    read(&mut client, 0.0, te(TE_BLOOD).byte(1).coords([0.0; 3])).unwrap();
    assert_eq!(client.particles().active().len(), 60);
    read(&mut client, 0.0, te(TE_LIGHTNINGBLOOD).coords([0.0; 3])).unwrap();
    assert_eq!(client.particles().active().len(), 110);
    read(&mut client, 0.0, te(TE_EXPLOSION).coords([1.0, 2.0, 3.0])).unwrap();
    let sprite = client
        .model_names()
        .iter()
        .position(|n| n == "progs/s_explod.spr")
        .unwrap();
    let frames = |client: &Client| -> Vec<i32> {
        client
            .visedicts
            .iter()
            .filter(|e| e.model.0 == sprite)
            .map(|e| e.frame)
            .collect()
    };
    assert_eq!(frames(&client), [0]);
    read(&mut client, 0.25, Msg::default()).unwrap();
    assert_eq!(frames(&client), [2]);
    read(&mut client, 0.1, Msg::default()).unwrap();
    assert!(frames(&client).is_empty(), "past its three frames");
    assert!(qw(&client).explosions.iter().all(Option::is_none));
}

// spec QW-14.4: a player's userinfo names it and gives its colours, each outside 0 to 13 taken
// as 13; a setinfo changes one key, the name keeping its high bits and the team lowercased
#[test]
fn userinfo_names_and_colours_a_player() {
    let mut client = signed_on();
    let msg = Msg::default()
        .byte(SVC_UPDATEUSERINFO)
        .byte(2)
        .long(9)
        .string("\\name\\Ranger\\topcolor\\4\\bottomcolor\\14");
    read(&mut client, 0.0, msg).unwrap();
    assert_eq!(client.scores()[2].name, b"Ranger");
    assert_eq!(client.scores()[2].colors, 0x4d);
    assert_eq!(qw(&client).players[2].userid, 9);
    let setinfo = |key: &str, value: &[u8]| {
        let mut msg = Msg::default().byte(SVC_SETINFO).byte(2).string(key);
        msg.0.extend(value);
        msg.0.push(0);
        msg
    };
    read(&mut client, 0.0, setinfo("name", b"\xd2anger")).unwrap();
    assert_eq!(client.scores()[2].name, b"\xd2anger");
    read(&mut client, 0.0, setinfo("team", b"\xc2LUE")).unwrap();
    assert_eq!(
        qw(&client).players[2].userinfo.value_for_key(b"team"),
        b"blue"
    );
    read(&mut client, 0.0, setinfo("topcolor", b"-1")).unwrap();
    assert_eq!(client.scores()[2].colors, 0xdd);
    let past = Msg::default()
        .byte(SVC_UPDATEUSERINFO)
        .byte(32)
        .long(1)
        .string("");
    assert!(matches!(
        read(&mut client, 0.0, past),
        Err(ParseError::Scoreboard(32))
    ));
}

// spec QW-14.4: a new item bit of STAT_ITEMS is timed for its flash; a stat past the last ends
// the connection
#[test]
fn stats_time_new_items() {
    let mut client = signed_on();
    let stat = |i: u8, value: u8| Msg::default().byte(SVC_UPDATESTAT).byte(i).byte(value);
    read(
        &mut client,
        3.0,
        stat(u8::try_from(STAT_ITEMS).unwrap(), 0b10),
    )
    .unwrap();
    assert_eq!(client.items, 0b10);
    assert_eq!(client.item_gettime[1], 3.0);
    assert_eq!(client.item_gettime[0], 0.0);
    read(
        &mut client,
        1.0,
        stat(u8::try_from(STAT_ITEMS).unwrap(), 0b11),
    )
    .unwrap();
    assert_eq!(client.item_gettime[1], 3.0, "already held");
    assert_eq!(client.item_gettime[0], 4.0);
    assert!(matches!(
        read(&mut client, 0.0, stat(32, 1)),
        Err(ParseError::Stat(32))
    ));
}

// spec QW-14.7: `DropPunchAngle` runs before the view reads the punch, so a kick is dropped to
// 0 before it is drawn
#[test]
fn a_kick_is_dropped_before_it_is_drawn() {
    let mut client = signed_on();
    read(&mut client, 0.01, Msg::default().byte(SVC_BIGKICK)).unwrap();
    assert_eq!(client.punchangle, [0.0; 3]);
}

// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::integer_division,
    reason = "test code: a failed unwrap, index or match is a failed test, each nail byte is \
              its twelve bits' share, and the net graph's numbers are small"
)]

use crate::client::quakeworld::entities::{Entities, PlayerState};
use qc_builtins::math::anglemod;
use qs_bsp::{Bsp, ClipNode};
use qs_sim::protocol::quakeworld::{
    CLC_DELTA, CLC_MOVE, CLC_UPLOAD, PF_COMMAND, PF_DEAD, PF_GIB, PF_MODEL, PF_MSEC, PF_SKINNUM,
    PF_VELOCITY1, PF_WEAPONFRAME, PROTOCOL_VERSION, STAT_ITEMS, SVC_BIGKICK, SVC_CHOKECOUNT,
    SVC_DELTAPACKETENTITIES, SVC_DISCONNECT, SVC_INTERMISSION, SVC_MODELLIST, SVC_NAILS,
    SVC_PACKETENTITIES, SVC_PLAYERINFO, SVC_SERVERDATA, SVC_SERVERINFO, SVC_SETINFO, SVC_SMALLKICK,
    SVC_SOUNDLIST, SVC_STUFFTEXT, SVC_TEMP_ENTITY, SVC_UPDATESTAT, SVC_UPDATEUSERINFO, TE_BLOOD,
    TE_EXPLOSION, TE_GUNSHOT, TE_LIGHTNING2, TE_LIGHTNINGBLOOD, U_ANGLE1, U_ANGLE2, U_ANGLE3,
    U_COLORMAP, U_MODEL, U_MOREBITS, U_ORIGIN1, U_REMOVE,
};
use qs_sim::quakeworld_client::{Collision, Kind, MoveCmd, MoveRules, NetAdr, Show, Shown};
use qs_units::{Axis, Vec3};

use super::predict::PlayerPrediction;
use super::{Presence, QuakeWorld, QuakeWorldSettings, Role, Stage, UPDATE_BACKUP_LIMIT};
use qc_builtins::info::{InfoString, MAX_INFO_STRING};

use crate::client::{
    BarLayout, Client, DemoPace, Event, GameState, GameStateError, MissionPacks, ParseError,
    Scores, stat,
};
use crate::console::KeyDest;
use crate::hud::{Anchor, HudItem, LmpX, Placed, Sbar};
use crate::models::{ModelInfo, ModelKind, Models, Random, flags};
use crate::screen::ScreenSettings;
use crate::tests::devstats::halves;
use crate::view::{Body, Contents, Footing};

/// The map's `checksum2` the tests' clients play.
pub(super) const MAP_CHECK: u32 = 0xdead_beef;
/// The client's `cls.qport`, the first local client's (QW-21.1).
pub(super) const QPORT: u16 = 1000;
/// The serverdata's level count.
pub(super) const SERVERCOUNT: i32 = 7;

/// `svc_temp_entity`.
const TEMP_ENTITY: u8 = 23;

/// The CRC the tests' `progs/player.mdl` has.
const PLAYER_CRC: u16 = 0x1234;
/// The CRC the tests' `progs/eyes.mdl` has.
const EYES_CRC: u16 = 0x5678;

/// Models that are all there: the explosion a sprite of three frames, every other a brush;
/// player.mdl and eyes.mdl with CRCs of their own, missile.mdl leaving a rocket's trail and
/// armor.mdl rotating.
pub(super) struct AnyModel;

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
        let flags = match name {
            "progs/missile.mdl" => flags::ROCKET,
            "progs/armor.mdl" => flags::ROTATE,
            _ => 0,
        };
        Some(ModelInfo {
            kind,
            crc,
            flags,
            ..ModelInfo::brush()
        })
    }

    fn load(&mut self, _name: &str) -> Option<Vec<u8>> {
        Some(Vec::new())
    }
}

/// `rand ()` always 0.
pub(super) struct NoRand;

impl Random for NoRand {
    fn rand(&mut self) -> i32 {
        0
    }
}

/// A message as the server writes it.
#[derive(Default)]
pub(super) struct Msg(pub(super) Vec<u8>);

impl Msg {
    pub(super) fn byte(mut self, b: u8) -> Self {
        self.0.push(b);
        self
    }

    pub(super) fn short(mut self, s: i16) -> Self {
        self.0.extend(s.to_le_bytes());
        self
    }

    pub(super) fn long(mut self, l: i32) -> Self {
        self.0.extend(l.to_le_bytes());
        self
    }

    pub(super) fn float(mut self, f: f32) -> Self {
        self.0.extend(f.to_le_bytes());
        self
    }

    pub(super) fn string(mut self, s: &str) -> Self {
        self.0.extend(s.as_bytes());
        self.0.push(0);
        self
    }

    /// A coordinate in eighths of a unit.
    pub(super) fn coord(self, c: f32) -> Self {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "test code: each coordinate is a whole number of eighths in a short"
        )]
        let eighths = (c * 8.0) as i16;
        self.short(eighths)
    }

    pub(super) fn coords(self, c: [f32; 3]) -> Self {
        self.coord(c[0]).coord(c[1]).coord(c[2])
    }
}

/// `svc_serverdata` for slot `playernum`, its spectator bit as given.
pub(super) fn serverdata(playernum: u8) -> Msg {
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
pub(super) fn list(svc: u8, first: u8, names: &[&str], next: u8) -> Msg {
    let mut msg = Msg::default().byte(svc).byte(first);
    for name in names {
        msg = msg.string(name);
    }
    msg.byte(0).byte(next)
}

/// The server commands the events ask for.
pub(super) fn commands(events: &[Event]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::ServerCommand(text) => Some(String::from_utf8(text.clone()).unwrap()),
            _ => None,
        })
        .collect()
}

/// `msg` in the next packet the server sends, carried unreliable: its sequence one past the
/// last the client read, acknowledging the client's packet of that sequence, or the last the
/// client sent when it has sent fewer.
pub(super) fn packet(client: &Client, msg: Msg) -> Vec<u8> {
    let netchan = &qw(client).connection.netchan;
    let sequence = netchan.incoming().wrapping_add(1);
    let acknowledged = netchan.outgoing().saturating_sub(1).min(sequence);
    let mut bytes = sequence.to_le_bytes().to_vec();
    bytes.extend(acknowledged.to_le_bytes());
    bytes.extend(msg.0);
    bytes
}

/// Reads empty packets whose acknowledgements carry each reliable parity in turn, twice, so
/// the reliable message waiting and the one the signon's answers then make are acknowledged
/// whichever parity each had (`Netchan_Process`).
pub(super) fn acknowledge_reliable(client: &mut Client) {
    for parity in [0, 1u32 << 31, 0, 1 << 31] {
        let netchan = &qw(client).connection.netchan;
        let sequence = netchan.incoming().wrapping_add(1);
        let acknowledged = netchan.outgoing().saturating_sub(1) | parity;
        let mut bytes = sequence.to_le_bytes().to_vec();
        bytes.extend(acknowledged.to_le_bytes());
        client
            .frame(0.0, &[bytes], &mut AnyModel, &mut NoRand)
            .unwrap();
    }
}

/// Gives the player 100 health, or `Sbar_Draw` holds the scoreboard (QW-16.4).
fn alive(client: &mut Client) {
    let health = Msg::default()
        .byte(SVC_UPDATESTAT)
        .byte(u8::try_from(stat::HEALTH).unwrap())
        .byte(100);
    read(client, 0.0, health).unwrap();
}

/// Runs `frames` frames that read no packet, each sending the client's command.
pub(super) fn idle(client: &mut Client, frames: usize) {
    for _ in 0..frames {
        client.frame(0.0, &[], &mut AnyModel, &mut NoRand).unwrap();
    }
}

/// Reads `msg` as one packet in a frame of `frametime`.
pub(super) fn read(
    client: &mut Client,
    frametime: f32,
    msg: Msg,
) -> Result<Vec<Event>, ParseError> {
    let packet = packet(client, msg);
    // `Host_Frame`'s clock, with no frame held back for the rate.
    client.qw_mut().unwrap().connection.realtime += f64::from(frametime);
    client.frame(frametime, &[packet], &mut AnyModel, &mut NoRand)
}

/// A client given the serverdata for slot 0 and both lists, player.mdl and spike.mdl the
/// server's first two models.
pub(super) fn signed_on() -> Client {
    let mut client = Client::quake_world(MissionPacks::Standard, MAP_CHECK, QPORT);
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
            &[
                "maps/room.bsp",
                "progs/player.mdl",
                "progs/spike.mdl",
                "progs/missile.mdl",
                "progs/armor.mdl",
            ],
            0,
        ),
    )
    .unwrap();
    // The client's packets run ahead of the server's answers, as they do in play.
    idle(&mut client, 2);
    client
}

pub(super) fn qw(client: &Client) -> &QuakeWorld {
    client.game_state().quake_world().unwrap()
}

// spec FTEBI-30.10: the names after the 255th, whose next part is asked for by the names there are
#[test]
fn a_long_list_is_asked_for_by_the_names_there_are() {
    let names: Vec<String> = (0..256).map(|n| format!("{n}.wav")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let quake_world = Client::quake_world(MissionPacks::Standard, MAP_CHECK, QPORT);
    let mut client = quake_world.on_fteqw_server();
    read(&mut client, 0.0, serverdata(0)).unwrap();
    let events = read(&mut client, 0.0, list(SVC_SOUNDLIST, 0, &names, 255)).unwrap();
    assert_eq!(commands(&events), ["soundlist 7 256"]);
    let part = Msg::default().byte(56).byte(0).byte(1).string("last.wav");
    let events = read(&mut client, 0.0, part.byte(0).byte(1)).unwrap();
    assert_eq!(commands(&events), ["soundlist 7 257"]);
    let part = Msg::default().byte(56).byte(1).byte(1).string("end.wav");
    let events = read(&mut client, 0.0, part.byte(0).byte(0)).unwrap();
    assert_eq!(commands(&events), ["modellist 7 0"]);
    assert_eq!(qw(&client).sound_names.len(), 258);

    let part = Msg::default()
        .byte(60)
        .byte(0xff)
        .byte(0x3f)
        .string("past.mdl");
    assert!(matches!(
        read(&mut client, 0.0, part.byte(0).byte(0)),
        Err(ParseError::TooManyPrecaches)
    ));
    // Another engine's client has room for 255 names, and does not know the message.
    let mut client = Client::quake_world(MissionPacks::Standard, MAP_CHECK, QPORT);
    read(&mut client, 0.0, serverdata(0)).unwrap();
    assert!(matches!(
        read(&mut client, 0.0, list(SVC_SOUNDLIST, 0, &names, 255)),
        Err(ParseError::TooManyPrecaches)
    ));
    let part = Msg::default().byte(56).byte(0).byte(1).string("last.wav");
    assert!(matches!(
        read(&mut client, 0.0, part.byte(0).byte(0)),
        Err(ParseError::Illegible(56))
    ));
}

// spec FTENET-7.2: the numbers that a QuakeWorld game has for its temporary entities
#[test]
fn a_gunshot_has_a_count_in_quakeworld() {
    let place = [8, 0, 16, 0, 24, 0];
    for (bytes, particles) in [
        (&[2, 3][..], 60),
        (&[21], 20),
        (&[12, 2], 40),
        (&[20], 1024),
    ] {
        let mut client = signed_on().on_fteqw_server();
        let mut shown = Msg::default().byte(TEMP_ENTITY);
        for byte in bytes.iter().chain(&place) {
            shown = shown.byte(*byte);
        }
        read(&mut client, 0.0, shown).unwrap();
        assert_eq!(client.particles().active().len(), particles, "{bytes:?}");
    }
}

// spec FTEBI-27.5: Quake's own particles, for which QuakeWorld has no message
#[test]
fn quakes_particles_are_shown_in_quakeworld() {
    let mut client = signed_on().on_fteqw_server();
    let mut shown = Msg::default().byte(18);
    for byte in [8, 0, 16, 0, 24, 0, 16, 0, 0, 3, 73] {
        shown = shown.byte(byte);
    }
    read(&mut client, 0.0, shown).unwrap();
    assert_eq!(client.particles().active().len(), 3);
}

// spec FTEBI-30.9: a model added late is one that the client finds by its name, as nails are
#[test]
fn a_late_model_is_found_by_its_name() {
    let mut client = signed_on().on_fteqw_server();
    let listed = qw(&client).model_names.len();
    let late = |number: usize, name: &str| {
        let [low, high] = u16::try_from(number).unwrap().to_le_bytes();
        Msg::default().byte(77).byte(low).byte(high).string(name)
    };
    for (number, name) in [(5, "progs/far.mdl"), (1, "progs/late.mdl")] {
        let sent = packet(&client, late(listed + number, name));
        client
            .frame(0.0, &[sent], &mut AnyModel, &mut NoRand)
            .unwrap();
    }
    assert_eq!(qw(&client).model_names.len(), listed + 1);
    assert_eq!(
        qw(&client).model_names.last().map(String::as_str),
        Some("progs/late.mdl")
    );
}

// spec QW-14.2: the serverdata clears the client, takes the slot without the spectator bit,
// prints the level under the divider and asks for the first sound list; a protocol other than
// 28 ends the connection
#[test]
fn the_serverdata_starts_the_signon() {
    let mut client = Client::quake_world(MissionPacks::Standard, MAP_CHECK, QPORT);
    assert_eq!(qw(&client).stage(), Stage::Connected);
    let events = read(&mut client, 0.0, serverdata(128 | 3)).unwrap();
    let qw = qw(&client);
    assert_eq!(qw.stage(), Stage::OnServer);
    assert_eq!(qw.role(), Role::Spectator);
    assert_eq!(qw.playernum(), super::PlayerNum::new(3));
    assert_eq!(qw.map_check(), MAP_CHECK);
    assert_eq!(client.viewentity(), 4);
    assert_eq!(client.scores().len(), 32);
    assert_eq!(commands(&events), ["soundlist 7 0"]);
    let Event::Print(name) = &events[1] else {
        panic!("{events:?}")
    };
    assert_eq!(name, b"\x02The Room\n");
    read(&mut client, 0.0, serverdata(0)).unwrap();
    assert_eq!(
        client.game_state().quake_world().unwrap().role(),
        Role::Player
    );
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
    let mut client = Client::quake_world(MissionPacks::Standard, MAP_CHECK, QPORT);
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
        events.get(events.len().saturating_sub(3)..),
        Some(
            &[
                Event::StuffText(b"color 13\n".to_vec()),
                Event::StopAllSounds,
                Event::Disconnect
            ][..]
        )
    );
}

// spec QW-14.2: a stuffed `cmd` line goes to the server without its first word, a full
// serverinfo replaces the client's, `changing` waits for the next serverdata and `reconnect`
// then asks for it (QW-22.6); any other line is the host's
// spec QW-25.4: `skins` asks to begin while the client is not yet active, and not after
// spec QW-14.2: the client is signed on once it is active, `ca_active`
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
    assert!(!client.signed_on(), "on the server, not yet active");
    read(
        &mut client,
        0.0,
        Msg::default().byte(SVC_PACKETENTITIES).short(0),
    )
    .unwrap();
    assert_eq!(qw(&client).stage(), Stage::Active);
    assert!(
        client.signed_on(),
        "active is signed on, with no signon count"
    );
    let events = read(&mut client, 0.0, stuffed("skins\n")).unwrap();
    assert!(commands(&events).is_empty(), "already active");
    read(&mut client, 0.0, stuffed("changing\n")).unwrap();
    assert_eq!(qw(&client).stage(), Stage::Connected);
    let events = read(&mut client, 0.0, stuffed("reconnect\n")).unwrap();
    assert!(events.contains(&Event::Print(b"reconnecting...\n".to_vec())));
    assert!(events.contains(&Event::StopAllSounds));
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

// spec QW-14.16: each player in the frame is put in its slot at its origin, its body's pitch a
// third of its view's, and each packet entity from its baseline, keeping a colormap only for a
// player's model
// spec QW-14.12: a frame with a removal in its full update is flushed
// spec QW-14.14: the first frame after the signon makes the client active; its own player is the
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
    assert_eq!(me.msg_origins[0], Vec3::new(8.0, 16.0, 24.0));
    assert_eq!(
        me.msg_angles[0], client.player.viewangles,
        "the view's own angles"
    );
    assert_eq!(me.model, 2, "player.mdl when the flags name none");
    assert_eq!(me.colormap, 1);
    assert_eq!(client.player.viewheight, 22.0);
    assert_eq!(client.player.mvelocity[0], Vec3::new(100.0, 0.0, 0.0));
    assert_eq!(client.player.stats[stat::WEAPONFRAME], 5);
    let other = &client.entities()[2];
    assert_eq!(other.msg_origins[0], Vec3::new(-8.0, 0.0, 24.0));
    assert!(
        (other.msg_angles[0][0] - 5.0).abs() < 0.01,
        "a third of the view's pitch: {:?}",
        other.msg_angles
    );
    assert_eq!(other.colormap, 2);
    assert_eq!(client.entities()[40].colormap, 2);
    assert_eq!(client.entities()[40].msg_origins[0][Axis::X], 64.0);
    assert_eq!(client.entities()[41].colormap, 0, "not a player's model");
    let removed = Msg::default()
        .byte(SVC_PACKETENTITIES)
        .short(40 | i16::try_from(U_REMOVE).unwrap())
        .short(41)
        .short(0);
    let valid = qw(&client).packets.validsequence;
    assert_ne!(valid, 0);
    let kept = qw(&client).frame(valid).unwrap().packet_entities.clone();
    assert_eq!(kept.len(), 2);
    read(&mut client, 1.0, removed).unwrap();
    let incoming = qw(&client).connection.netchan.incoming();
    assert_eq!(qw(&client).packets.validsequence, 0, "no frame to draw");
    assert_eq!(
        qw(&client).frame(incoming).unwrap().entities,
        Entities::Flushed
    );
    assert_eq!(
        qw(&client).frame(valid).unwrap().packet_entities,
        kept,
        "the last valid frame's"
    );
    for (flags, body) in [(PF_DEAD, Body::Dead), (PF_GIB | PF_DEAD, Body::Gibbed)] {
        let mut msg = playerinfo(0, [0.0; 3], [0.0; 3], flags);
        msg.0.extend([SVC_PACKETENTITIES, 0, 0]);
        read(&mut client, 1.0, msg).unwrap();
        assert_eq!(client.quakeworld_view().unwrap().view.body, body);
    }
}

// spec QW-14.16: a player is drawn only from the packet that names it, with its own skin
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

// spec PRULE-2.27: the client moves its player by the settings that FTE's server tells it in the
// serverinfo, and one of another server by none
#[test]
fn the_serverinfo_has_the_settings_of_a_move() {
    let told = || {
        Msg::default()
            .byte(SVC_SERVERINFO)
            .string("pm_airstep")
            .string("1")
            .byte(SVC_SERVERINFO)
            .string("pm_stepheight")
            .string("24")
    };
    let on = |client: Client| {
        let mut client = client;
        read(&mut client, 0.0, serverdata(0)).unwrap();
        let before = qw(&client).prediction.movevars;
        read(&mut client, 0.0, told()).unwrap();
        let after = qw(&client).prediction.movevars;
        (before, after)
    };
    let client = || Client::quake_world(MissionPacks::Standard, MAP_CHECK, QPORT);
    let (before, after) = on(client().on_fteqw_server());
    assert_eq!(before.rules, MoveRules::Fteqw);
    assert!(!before.settings.air_step && after.settings.air_step);
    assert_eq!(after.settings.step_height.to_bits(), 24_f32.to_bits());
    assert_ne!(before.settings.step_height.to_bits(), 24_f32.to_bits());
    assert_eq!(after.gravity.to_bits(), before.gravity.to_bits());
    let (before, after) = on(client());
    assert_eq!(after.rules, MoveRules::QuakeWorld);
    assert_eq!(after.settings, before.settings);
}

/// The last packet the client sent ends `clc_delta` from `sequence`.
fn asks_delta_from(client: &mut Client, sequence: u32) -> bool {
    let sent = client.take_sent_packets();
    let last = sent.last().unwrap();
    last.ends_with(&[CLC_DELTA, u8::try_from(sequence & 0xff).unwrap()])
}

// spec QW-14.12: a full packet is the frame to delta from; an active client asks for the delta
// from it, and the delta packet copies the old entities it does not name, removes and changes
// those it does; a delta whose old frame is too old is flushed and the frame dropped
// spec QW-14.10: `clc_delta` follows the move only for an active client with a valid frame
// and `cl_nodelta 0`
#[test]
fn delta_packets_change_the_frame_they_delta_from() {
    let mut client = signed_on();
    let entity = |m: Msg, number: i16, model: u8, x: f32| {
        m.short(number | u16::try_from(U_MOREBITS | U_ORIGIN1).unwrap().cast_signed())
            .byte(u8::try_from(U_MODEL).unwrap())
            .byte(model)
            .coord(x)
    };
    let full = entity(
        entity(Msg::default().byte(SVC_PACKETENTITIES), 40, 2, 64.0),
        41,
        3,
        64.0,
    )
    .short(0);
    client.take_sent_packets();
    read(&mut client, 0.0, full).unwrap();
    let valid = qw(&client).packets.validsequence;
    assert_eq!(valid, qw(&client).connection.netchan.incoming());
    assert!(
        !asks_delta_from(&mut client, valid),
        "not active when the move was sent"
    );
    read(&mut client, 0.0, Msg::default()).unwrap();
    assert!(asks_delta_from(&mut client, valid));
    // 41 removed and 40 not named: 40 is copied over unchanged.
    let delta = Msg::default()
        .byte(SVC_DELTAPACKETENTITIES)
        .byte(u8::try_from(valid & 0xff).unwrap())
        .short(41 | i16::try_from(U_REMOVE).unwrap())
        .short(0);
    read(&mut client, 0.0, delta).unwrap();
    let incoming = qw(&client).connection.netchan.incoming();
    assert_eq!(qw(&client).packets.validsequence, incoming);
    let frame = qw(&client).frame(incoming).unwrap();
    assert_eq!(frame.entities, Entities::Read);
    assert_eq!(frame.packet_entities.len(), 1);
    assert_eq!(frame.packet_entities[0].number, 40);
    assert_eq!(frame.packet_entities[0].origin[Axis::X], 64.0);
    let drawn = |client: &Client, model: usize| {
        client
            .drawn
            .entities
            .iter()
            .filter(|e| e.model.0 == model)
            .count()
    };
    assert_eq!(drawn(&client, 3), 0, "41 is gone");
    // The next delta is from the frame just read, and moves 40.
    read(&mut client, 0.0, Msg::default()).unwrap();
    assert!(asks_delta_from(&mut client, incoming));
    let moved = Msg::default()
        .byte(SVC_DELTAPACKETENTITIES)
        .byte(u8::try_from(incoming & 0xff).unwrap())
        .short(40 | i16::try_from(U_ORIGIN1).unwrap())
        .coord(32.0)
        .short(0);
    read(&mut client, 0.0, moved).unwrap();
    let incoming = qw(&client).connection.netchan.incoming();
    let frame = qw(&client).frame(incoming).unwrap();
    assert_eq!(frame.packet_entities[0].origin[Axis::X], 32.0);
    assert_eq!(
        frame.packet_entities[0].modelindex, 2,
        "kept from the old frame"
    );
    // `cl_nodelta 1`: no delta asked.
    client.qw_mut().unwrap().settings.nodelta = 1.0;
    read(&mut client, 0.0, Msg::default()).unwrap();
    let valid = qw(&client).packets.validsequence;
    assert_ne!(valid, 0);
    assert!(!asks_delta_from(&mut client, valid));
}

// spec QW-14.12: a delta from a frame 63 or more of the client's sequences old flushes the
// packet: no frame to draw, and its entities passed over
// spec QW-14.10: a valid frame 63 sequences behind the move is forgotten, and no delta asked
#[test]
fn a_delta_from_a_frame_too_old_is_flushed() {
    let mut client = signed_on();
    read(
        &mut client,
        0.0,
        Msg::default().byte(SVC_PACKETENTITIES).short(0),
    )
    .unwrap();
    let valid = qw(&client).packets.validsequence;
    assert_ne!(valid, 0);
    // The client sends on with no answer until its valid frame is 63 behind.
    let gap = usize::try_from(UPDATE_BACKUP_LIMIT).unwrap();
    let outgoing = usize::try_from(qw(&client).connection.netchan.outgoing()).unwrap();
    let valid_at = usize::try_from(valid).unwrap();
    idle(&mut client, valid_at + gap - outgoing);
    assert_eq!(
        qw(&client).packets.validsequence,
        valid,
        "62 behind is kept"
    );
    client.take_sent_packets();
    idle(&mut client, 1);
    assert_eq!(
        qw(&client).packets.validsequence,
        0,
        "63 behind is forgotten"
    );
    let sent = client.take_sent_packets();
    assert!(!sent.last().unwrap().contains(&CLC_DELTA));
    // The server answers a move that asked for a delta from that old frame.
    let next = qw(&client).connection.netchan.incoming().wrapping_add(1);
    client
        .qw_mut()
        .unwrap()
        .frame_mut(next)
        .unwrap()
        .delta_sequence = Some(valid);
    let delta = Msg::default()
        .byte(SVC_DELTAPACKETENTITIES)
        .byte(u8::try_from(valid & 0xff).unwrap())
        .short(40 | i16::try_from(U_ORIGIN1).unwrap())
        .coord(32.0)
        .short(0)
        .byte(SVC_SERVERINFO)
        .string("after")
        .string("1");
    read(&mut client, 0.0, delta).unwrap();
    assert_eq!(qw(&client).packets.validsequence, 0);
    assert_eq!(qw(&client).frame(next).unwrap().entities, Entities::Flushed);
    assert_eq!(
        qw(&client).serverinfo(),
        b"\\after\\1",
        "read on past the entities"
    );
}

// spec QW-14.12: each nail is six bytes, twelve bits of two units from -4096 per axis, a pitch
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
    let nails = &qw(&client).placed.projectiles;
    assert_eq!(nails.len(), 1);
    assert_eq!(nails[0].origin, Vec3::new(2.0, 4.0, 6.0));
    assert_eq!(nails[0].angles, [90.0, 90.0, 0.0]);
    assert!(client.drawn.entities.iter().any(|e| e.model.0 == 3));
    read(&mut client, 0.0, Msg::default()).unwrap();
    assert!(
        qw(&client).placed.projectiles.is_empty(),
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
            .drawn
            .entities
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
    assert!(qw(&client).placed.explosions.iter().all(Option::is_none));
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
    assert_eq!(client.player.items, 0b10);
    assert_eq!(client.player.item_gettime[1], 3.0);
    assert_eq!(client.player.item_gettime[0], 0.0);
    read(
        &mut client,
        1.0,
        stat(u8::try_from(STAT_ITEMS).unwrap(), 0b11),
    )
    .unwrap();
    assert_eq!(client.player.item_gettime[1], 3.0, "already held");
    assert_eq!(client.player.item_gettime[0], 4.0);
    assert!(matches!(
        read(&mut client, 0.0, stat(32, 1)),
        Err(ParseError::Stat(32))
    ));
}

// spec QW-14.14: `DropPunchAngle` runs before the view reads the punch, so a kick is dropped to
// 0 before it is drawn
#[test]
fn a_kick_is_dropped_before_it_is_drawn() {
    let mut client = signed_on();
    read(&mut client, 0.01, Msg::default().byte(SVC_BIGKICK)).unwrap();
    assert_eq!(client.player.punchangle, [0.0; 3]);
}

/// The command sent with sequence `sequence`.
fn sent_cmd(client: &Client, sequence: u32) -> MoveCmd {
    qw(client).frame(sequence).unwrap().cmd
}

/// The client's frame at `frametime` with no packet, the move `cmd` made for it.
fn moved(client: &mut Client, frametime: f32, cmd: qs_sim::UserCmd) {
    client.set_move(cmd);
    client.qw_mut().unwrap().connection.realtime += f64::from(frametime);
    client
        .frame(frametime, &[], &mut AnyModel, &mut NoRand)
        .unwrap();
}

// spec QW-14.10: the first two moves of a level carry the view and the moves only; from the
// third, the buttons, the frame in whole milliseconds, an impulse once, and the moves and angles
// cut to what the server reads
#[test]
fn the_first_two_moves_of_a_level_carry_no_time() {
    let mut client = Client::quake_world(MissionPacks::Standard, MAP_CHECK, QPORT);
    let cmd = qs_sim::UserCmd {
        forward: 201.0,
        buttons: 1,
        impulse: 5,
        ..qs_sim::UserCmd::default()
    };
    client.set_move(cmd);
    // The serverdata's frame sends the level's first move.
    let first = qw(&client).connection.netchan.outgoing();
    read(&mut client, 0.05, serverdata(0)).unwrap();
    client.player.viewangles = [10.0, 20.001, 0.0];
    for _ in 0..3 {
        moved(&mut client, 0.05, cmd);
    }
    for sequence in [first, first + 1] {
        let sent = sent_cmd(&client, sequence);
        assert_eq!(sent.msec, 0);
        assert_eq!(sent.buttons, 0);
        assert_eq!(sent.impulse, 0);
        assert_eq!(sent.moves, [201, 0, 0], "not yet cut to MakeChar's steps");
    }
    assert_eq!(
        sent_cmd(&client, first).angles,
        [0.0; 3],
        "the serverdata cleared the view"
    );
    assert_eq!(
        sent_cmd(&client, first + 1).angles,
        [10.0, 20.001, 0.0],
        "not cut"
    );
    let third = sent_cmd(&client, first + 2);
    assert_eq!(third.msec, 50);
    assert_eq!(third.buttons, 1);
    assert_eq!(third.impulse, 5);
    assert_eq!(third.moves, [200, 0, 0]);
    assert!((third.angles[1] - 20.001).abs() < 0.01);
    assert_ne!(third.angles[1], 20.001, "kept to 16 bits");
    assert_eq!(sent_cmd(&client, first + 3).impulse, 5, "the move keeps it");
    moved(&mut client, 0.3, qs_sim::UserCmd::default());
    assert_eq!(sent_cmd(&client, first + 4).impulse, 0, "sent once");
    assert_eq!(
        sent_cmd(&client, first + 4).msec,
        100,
        "past 250 ms, \"time was unreasonable\""
    );
}

// spec QW-14.10: a frame's command is sent after `clc_move`'s check byte and the loss, the
// percent of the last 256 sequences that had no reply
#[test]
fn the_loss_counts_the_moves_with_no_reply() {
    let mut client = signed_on();
    client.take_sent_packets();
    for _ in 0..10 {
        idle(&mut client, 1);
    }
    let sent = client.take_sent_packets();
    // The header, the qport, then `clc_move`, the check byte and the loss.
    let last = sent.last().unwrap();
    assert_eq!(last[10], CLC_MOVE);
    // The signon's last move, its two idle frames' and these ten wait on a reply.
    let waiting = qw(&client)
        .connection
        .packet_latency
        .iter()
        .filter(|&&l| l == 9999)
        .count();
    assert_eq!(waiting, 13);
    // 13 of 256 is 5 percent, truncated.
    assert_eq!(last[12], 5);
}

// spec QW-14.11: the reply to a sequence sets when it was read; the latency falls to the
// quickest reply and otherwise drifts up a millisecond a reply
#[test]
fn the_latency_is_the_quickest_reply() {
    let mut client = signed_on();
    read(&mut client, 0.5, Msg::default()).unwrap();
    let first = qw(&client).connection.latency;
    assert!(first > 0.0 && first <= 1.0, "{first}");
    // Answered at once: the latency drops to 0.
    let acked = qw(&client).connection.netchan.outgoing() - 1;
    client.qw_mut().unwrap().frame_mut(acked).unwrap().senttime = qw(&client).connection.realtime;
    read(&mut client, 0.0, Msg::default()).unwrap();
    assert_eq!(qw(&client).connection.latency, 0.0);
    // A slower one drifts it up.
    read(&mut client, 0.25, Msg::default()).unwrap();
    assert!((qw(&client).connection.latency - 0.001).abs() < 1e-9);
    // A reply more than a second late is not counted.
    let before = qw(&client).connection.latency;
    read(&mut client, 2.0, Msg::default()).unwrap();
    assert_eq!(qw(&client).connection.latency, before);
}

// spec QW-14.11: `svc_chokecount` marks the frames before the one acknowledged choked
#[test]
fn a_chokecount_marks_the_frames_before() {
    let mut client = signed_on();
    idle(&mut client, 4);
    let msg = Msg::default().byte(SVC_CHOKECOUNT).byte(2);
    read(&mut client, 0.0, msg).unwrap();
    let acked = qw(&client).connection.netchan.acknowledged();
    for back in 1..=2 {
        assert_eq!(
            qw(&client).frame(acked - back).unwrap().reply,
            super::Reply::Choked
        );
    }
    assert_ne!(
        qw(&client).frame(acked - 3).unwrap().reply,
        super::Reply::Choked
    );
}

// spec QW-14.14: under `cl_nopred` the view is the last frame's own player
#[test]
fn no_prediction_puts_the_view_where_the_server_last_had_it() {
    let mut client = signed_on();
    client.qw_mut().unwrap().settings.nopred = 1.0;
    let mut msg = playerinfo(0, [8.0, 16.0, 24.0], [0.0; 3], 0);
    msg.0.extend([SVC_PACKETENTITIES, 0, 0]);
    read(&mut client, 1.0, msg).unwrap();
    assert_eq!(qw(&client).prediction.simorg, Vec3::new(8.0, 16.0, 24.0));
    assert_eq!(qw(&client).prediction.simvel, Vec3::new(100.0, 0.0, 0.0));
    assert_eq!(client.own_velocity(), Vec3::new(100.0, 0.0, 0.0));
}

// spec VIEW-5.3: the view is that of a player on the ground when its last predicted move ended
// there
#[test]
fn the_view_knows_where_the_player_stands() {
    let mut client = signed_on();
    let floor = ClipNode {
        planenum: 0,
        children: [-1, -2],
    };
    client.set_collision(Collision::new(&Bsp {
        clipnodes: vec![floor],
        ..halves()
    }));
    let mut footing = |height| {
        let from = PlayerState {
            origin: Vec3::new(0.0, 0.0, height),
            ..PlayerState::default()
        };
        let cmd = MoveCmd {
            msec: 10,
            ..MoveCmd::default()
        };
        let qw = client.qw_mut().unwrap();
        let world = qw.prediction.physents.clone();
        qw.predict_usercmd(&from, cmd, Kind::Normal, &world)
            .unwrap();
        client.quakeworld_view().unwrap().view.moved
    };
    assert_eq!(footing(100.0), Footing::InAir);
    assert_eq!(footing(0.0), Footing::OnGround);
}

// spec VIEW-5.1: QuakeWorld's eye is `cl.simorg` even when the own player has no model, as a
// Team Fortress player has before choosing a team
#[test]
fn the_eye_is_the_predicted_origin_without_a_model() {
    let mut client = signed_on();
    client.qw_mut().unwrap().settings.nopred = 1.0;
    let mut msg = playerinfo(0, [-1852.0, -484.0, 75.625], [0.0; 3], PF_MODEL).byte(0);
    msg.0.extend([SVC_PACKETENTITIES, 0, 0]);
    read(&mut client, 1.0, msg).unwrap();
    assert_eq!(client.entities()[1].model, 0, "the player has no model");
    let nudge = 1.0 / 16.0;
    let [x, y, z] = client.scene().view.origin.get();
    assert_eq!([x, y], [-1852.0 + nudge, -484.0 + nudge]);
    assert!(
        (z - (75.625 + 22.0 + nudge)).abs() < 1.0,
        "{z}, the bob aside"
    );
}

// spec VIEW-5.6: `svc_intermission` sets `cl.simorg` and `cl.simangles` and stops
// `cl.simvel`, and the intermission looks from there, turned by them
#[test]
fn the_intermission_moves_the_predicted_player() {
    let mut client = signed_on();
    let mut msg = playerinfo(0, [8.0, 16.0, 24.0], [0.0; 3], PF_MODEL).byte(0);
    msg.0.extend([SVC_PACKETENTITIES, 0, 0]);
    read(&mut client, 1.0, msg).unwrap();
    let msg = Msg::default()
        .byte(SVC_INTERMISSION)
        .coords([100.0, 200.0, 300.0])
        .byte(0)
        .byte(64)
        .byte(0);
    read(&mut client, 1.0, msg).unwrap();
    assert_eq!(
        qw(&client).prediction.simorg,
        Vec3::new(100.0, 200.0, 300.0)
    );
    assert_eq!(qw(&client).prediction.simangles, [0.0, 90.0, 0.0]);
    assert_eq!(qw(&client).prediction.simvel, Vec3::ZERO);
    let view = client.scene().view;
    assert_eq!(view.origin, Vec3::new(100.0, 200.0, 300.0));
    assert!((view.angles[1] - 90.0).abs() < 1.0, "{:?}", view.angles);
}

// spec VIEW-4.10: the leaf the host finds at this frame's eye tints the view and the scene's
// blend, QuakeWorld's solid as slime; a client not yet active renders no view, and its tint is
// left as it was
#[test]
fn the_leaf_of_this_frames_eye_tints_the_view() {
    let mut client = signed_on();
    let mut scene = client.scene();
    client.tint(&mut scene, Contents::Solid);
    assert_eq!(scene.blend[3], 0.0, "no view while signing on");
    let mut msg = playerinfo(0, [0.0, 0.0, 100.0], [0.0; 3], 0);
    msg.0.extend([SVC_PACKETENTITIES, 0, 0]);
    read(&mut client, 1.0, msg).unwrap();
    let mut scene = client.scene();
    client.tint(&mut scene, Contents::Solid);
    assert!(scene.blend[3] > 0.0, "slime's shift in solid");
    let mut scene = client.scene();
    client.tint(&mut scene, Contents::Empty);
    assert_eq!(scene.blend[3], 0.0, "empty again");
}

// spec QW-14.17: a beam of the client's own player starts at the predicted origin, even when
// its entity has no model and is never relinked
#[test]
fn the_own_beam_starts_at_the_predicted_origin() {
    let mut client = signed_on();
    client.qw_mut().unwrap().settings.nopred = 1.0;
    let mut msg = playerinfo(0, [8.0, 16.0, 24.0], [0.0; 3], PF_MODEL).byte(0);
    msg.0.extend([SVC_PACKETENTITIES, 0, 0]);
    msg.0.extend(
        Msg::default()
            .byte(SVC_TEMP_ENTITY)
            .byte(TE_LIGHTNING2)
            .short(1)
            .coords([500.0, 500.0, 500.0])
            .coords([800.0, 16.0, 24.0])
            .0,
    );
    read(&mut client, 1.0, msg).unwrap();
    let bolt = client
        .model_names()
        .iter()
        .position(|n| n == "progs/bolt2.mdl")
        .unwrap();
    let first = client
        .drawn
        .entities
        .iter()
        .find(|e| e.model.0 == bolt)
        .map(|e| e.origin);
    assert_eq!(first, Some(Vec3::new(8.0, 16.0, 24.0)));
}

// spec QW-14.9: a frame runs once a frame of the rate's has passed, `rate/80` frames a second
// within 30 and 72, or `cl_maxfps`'s; its length at most 0.2 seconds
#[test]
fn a_frame_runs_at_the_rate() {
    let mut client = Client::quake_world(MissionPacks::Standard, MAP_CHECK, QPORT);
    let rate = super::QuakeWorldSettings::default();
    // 2500/80 is 31.25 frames a second, 0.032 seconds each.
    assert_eq!(client.quakeworld_frame_due(0.02, rate), None);
    let frame = client.quakeworld_frame_due(0.02, rate).unwrap();
    assert!((frame - 0.04).abs() < 1e-6, "{frame}");
    let fast = super::QuakeWorldSettings {
        rate: 100_000.0,
        ..rate
    };
    // 72 at most.
    assert_eq!(client.quakeworld_frame_due(0.0135, fast), None);
    assert!(client.quakeworld_frame_due(0.001, fast).is_some());
    let slow = super::QuakeWorldSettings { rate: 0.0, ..rate };
    // 30 at least.
    assert!(client.quakeworld_frame_due(1.0 / 30.0, slow).is_some());
    let capped = super::QuakeWorldSettings {
        maxfps: 40.0,
        ..rate
    };
    assert_eq!(client.quakeworld_frame_due(0.02, capped), None);
    assert!(client.quakeworld_frame_due(0.0051, capped).is_some());
    let low = super::QuakeWorldSettings {
        maxfps: 10.0,
        ..rate
    };
    assert!(
        client.quakeworld_frame_due(0.034, low).is_some(),
        "30 at least"
    );
    let long = client.quakeworld_frame_due(5.0, capped).unwrap();
    assert!((long - 0.2).abs() < 1e-6, "{long}");
}

// spec QW-14.15: another player's command is predicted for half the time since its move, at
// most 255 milliseconds, and not at all with neither `cl_predict_players` setting
#[test]
fn other_players_are_predicted_half_their_time() {
    let mut client = signed_on();
    client.qw_mut().unwrap().connection.realtime = 10.0;
    client.qw_mut().unwrap().connection.latency = 0.0;
    let state = PlayerState {
        state_time: 9.98,
        ..PlayerState::default()
    };
    let playertime = qw(&client).player_time();
    assert!((playertime - 10.0).abs() < 1e-9, "no later than realtime");
    client.qw_mut().unwrap().connection.latency = 0.05;
    let playertime = qw(&client).player_time();
    // 500 * (9.97 - 9.98) is negative: not predicted.
    assert_eq!(qw(&client).half_move(&state, playertime), None);
    let state = PlayerState {
        state_time: 9.0,
        ..state
    };
    // 500 * 0.97 truncates to 485, kept to 255.
    assert_eq!(qw(&client).half_move(&state, playertime).unwrap().msec, 255);
    let state = PlayerState {
        state_time: 9.9,
        ..state
    };
    // 500 * (9.97 - 9.9) is 34.99..., truncated.
    assert_eq!(qw(&client).half_move(&state, playertime).unwrap().msec, 34);
    client.qw_mut().unwrap().settings.predict_players = 0.0;
    assert!(qw(&client).half_move(&state, playertime).is_some());
    client.qw_mut().unwrap().settings.predict_players2 = 0.0;
    assert_eq!(qw(&client).half_move(&state, playertime), None);
}

/// `svc_packetentities` with entity `number` on model `model` at `x`, its angles `angles`.
fn one_entity(number: i16, model: u8, x: f32, angles: [f32; 3]) -> Msg {
    let bits = U_MOREBITS | U_ORIGIN1 | U_ANGLE2;
    let more = U_MODEL | U_ANGLE1 | U_ANGLE3;
    Msg::default()
        .byte(SVC_PACKETENTITIES)
        .short(number | u16::try_from(bits).unwrap().cast_signed())
        .byte(u8::try_from(more).unwrap())
        .byte(model)
        .coord(x)
        .byte(angle8(angles[0]))
        .byte(angle8(angles[1]))
        .byte(angle8(angles[2]))
        .short(0)
}

/// An angle in 256ths of a turn.
fn angle8(degrees: f32) -> u8 {
    let steps = (degrees * 256.0 / 360.0) as i32;
    u8::try_from(steps & 0xff).unwrap()
}

// spec QW-14.16: a rotating model turns at `anglemod(100*cl.time)` with no pitch or roll; a
// model's trail runs from where the last frame drew it, none when it moved more than 128 units
// on an axis as a truncated `int`, and a rocket lights itself
#[test]
fn packet_entities_rotate_and_leave_trails() {
    let mut client = signed_on();
    read(&mut client, 1.0, one_entity(51, 5, 0.0, [45.0, 90.0, 45.0])).unwrap();
    let armor = &client.entities()[51];
    let expected = anglemod(100.0 * client.clock.time);
    assert_eq!(armor.msg_angles[0], [0.0, expected, 0.0]);
    read(&mut client, 1.0, one_entity(50, 4, 0.0, [0.0; 3])).unwrap();
    let before = client.particles.active().len();
    // 128.5 units: `abs()` of 128 is not past 128, so the trail is drawn.
    read(&mut client, 1.0, one_entity(50, 4, 128.5, [0.0; 3])).unwrap();
    let after = client.particles.active().len();
    assert!(after > before, "{before} then {after}");
    assert!(
        client
            .lights
            .slots
            .iter()
            .any(|d| d.key == 50 && (d.radius - 200.0).abs() < f32::EPSILON)
    );
    // 129.5 more: 129, too far, so none.
    read(&mut client, 1.0, one_entity(50, 4, 258.0, [0.0; 3])).unwrap();
    assert_eq!(client.particles.active().len(), after);
}

// spec VIEW-7.7: QuakeWorld's client draws no loading plaque, signed on or not
#[test]
fn quakeworld_draws_no_loading_plaque() {
    let mut client = signed_on();
    assert!(!client.begin_loading_plaque());
}

// spec QW-16.5: a player's name is kept to its first 15 characters
#[test]
fn a_name_keeps_fifteen_characters() {
    let mut client = signed_on();
    let msg = Msg::default()
        .byte(SVC_UPDATEUSERINFO)
        .byte(1)
        .long(3)
        .string("\\name\\abcdefghijklmnopqrstu");
    read(&mut client, 0.0, msg).unwrap();
    assert_eq!(client.scores()[1].name, b"abcdefghijklmno");
}

// spec QW-16.10: an intermission keeps realtime in an int as the completed time, and with the
// game's keys the screen draws its overlay, not the bar; with the console's the bar
#[test]
fn the_intermission_draws_quakeworlds_overlay() {
    let mut client = signed_on();
    let msg = Msg::default()
        .byte(SVC_INTERMISSION)
        .coords([0.0; 3])
        .byte(0)
        .byte(0)
        .byte(0);
    read(&mut client, 2.75, msg).unwrap();
    let realtime = qw(&client).connection.realtime;
    assert_eq!(qw(&client).completed_time, realtime as i32);
    let hud = client.hud([640, 480], KeyDest::Game);
    assert!(hud.bar.is_empty());
    assert!(hud.overlay.iter().any(|p| matches!(
        &p.item,
        HudItem::Lmp { path, x: LmpX::Around(160), y: 0 } if path == "gfx/ranking.lmp"
    )));
    assert_eq!(hud.bar_layout, BarLayout::QuakeWorld(Sbar::HeadsUp));
    let hud = client.hud([640, 480], KeyDest::Console);
    assert!(hud.overlay.is_empty());
    assert!(hud.crosshair.is_some());
}

// spec QW-16.1: the client's bar is QuakeWorld's, heads-up by default and solid with cl_sbar
// 1, the hudswap read from cl_hudswap
#[test]
fn the_client_draws_quakeworlds_bar() {
    let mut client = signed_on();
    alive(&mut client);
    let hud = client.hud([640, 480], KeyDest::Game);
    assert_eq!(hud.bar_layout, BarLayout::QuakeWorld(Sbar::HeadsUp));
    assert!(hud.bar.iter().all(|p| p.anchor == Anchor::Screen));
    let settings = QuakeWorldSettings {
        sbar: 1.0,
        ..QuakeWorldSettings::default()
    };
    let _ = client.quakeworld_frame_due(1.0, settings);
    let hud = client.hud([640, 480], KeyDest::Game);
    assert_eq!(hud.bar_layout, BarLayout::QuakeWorld(Sbar::Solid));
    assert!(hud.bar.iter().any(|p| matches!(
        &p.item,
        HudItem::Pic { name, x: 0, y: 456 } if name == "sbar"
    )));
}

// spec QW-16.7: the scores held ask the server for the pings on the next packet, every two
// seconds of realtime
#[test]
fn the_scores_ask_for_the_pings() {
    let mut client = signed_on();
    let asked = |client: &mut Client| {
        idle(client, 1);
        client
            .take_sent_packets()
            .iter()
            .any(|packet| packet.windows(6).any(|w| w == b"pings\0"))
    };
    alive(&mut client);
    acknowledge_reliable(&mut client);
    let _ = client.take_sent_packets();
    client.qw_mut().unwrap().connection.realtime = 10.0;
    drop(client.hud([640, 480], KeyDest::Game));
    assert!(!asked(&mut client));
    client.set_showscores(Scores::Shown);
    drop(client.hud([640, 480], KeyDest::Game));
    assert!(asked(&mut client));
    drop(client.hud([640, 480], KeyDest::Game));
    assert!(!asked(&mut client));
    acknowledge_reliable(&mut client);
    client.qw_mut().unwrap().connection.realtime = 12.5;
    drop(client.hud([640, 480], KeyDest::Game));
    assert!(asked(&mut client));
}

// spec QW-17.1: nothing is drawn with r_netgraph 0, as it is registered
// spec QW-17.3: with it set, the box from the layer's left 57 above the bar's rows, the loss
// 8 below and the graph 8 below that; spec QW-17.2: the newest packet's column at the right
#[test]
fn the_net_graph_sits_above_the_bar() {
    let mut client = signed_on();
    idle(&mut client, 3);
    assert!(client.hud([640, 480], KeyDest::Game).net_graph.is_empty());
    let settings = QuakeWorldSettings {
        netgraph: 1.0,
        ..QuakeWorldSettings::default()
    };
    let _ = client.quakeworld_frame_due(1.0, settings);
    let graph = client.hud([640, 480], KeyDest::Game).net_graph;
    // `y = vid.height - sb_lines - 24 - NET_GRAPHHEIGHT - 1`, 48 rows at a view size of 100.
    let y = 480 - 48 - 24 - 32 - 1;
    assert_eq!(
        graph[0],
        Placed {
            anchor: Anchor::Centered,
            item: HudItem::Lmp {
                path: "gfx/box_tl.lmp".to_owned(),
                x: LmpX::At(-160),
                y,
            },
        }
    );
    let qw = qw(&client);
    let lost = qw
        .connection
        .packet_latency
        .iter()
        .filter(|&&l| l == 9999)
        .count()
        * 100
        / 256;
    let text: String = graph
        .iter()
        .filter_map(|p| match p.item {
            HudItem::Char { y: cy, ch, .. } if cy == y + 8 => Some(char::from(ch)),
            _ => None,
        })
        .collect();
    assert_eq!(text, format!("{lost:3}% packet loss"));
    assert!(graph.iter().any(|p| matches!(
        p.item,
        HudItem::Char { x: 8, ch, .. } if ch == format!("{lost:3}").as_bytes()[0]
    )));
    let Some(HudItem::NetGraph { x, y: gy, texels }) = graph.last().map(|p| &p.item) else {
        panic!("{graph:?}");
    };
    assert_eq!((*x, *gy), (8, y + 16));
    assert_eq!(texels.len(), 256 * 32);
    let newest = qw.connection.packet_latency
        [usize::try_from(qw.connection.netchan.outgoing()).unwrap() % 256];
    let bottom_right = texels[31 * 256 + 255];
    let expected = match newest {
        10000 => 0x6f,
        9999 => 0x4f,
        9998 => 0xd0,
        h if h <= 0 => 0xff,
        _ => 0xfe,
    };
    assert_eq!(bottom_right, expected, "{newest}");
}

/// Whether a packet the client sent since the last call carries `clc_upload` with `size`,
/// `percent` and `data`.
fn sent_upload(client: &mut Client, percent: u8, data: &[u8]) -> bool {
    let mut chunk = vec![CLC_UPLOAD];
    chunk.extend_from_slice(&u16::try_from(data.len()).unwrap().to_le_bytes());
    chunk.push(percent);
    chunk.extend_from_slice(data);
    client
        .take_sent_packets()
        .iter()
        .any(|packet| packet.windows(chunk.len()).any(|w| w == chunk.as_slice()))
}

/// The text the events print.
fn printed(events: &[Event]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Print(text) => Some(String::from_utf8(text.clone()).unwrap()),
            _ => None,
        })
        .collect()
}

// spec QW-18.6: an upload goes 768 bytes at a time, each with the percent sent after it, the
// next when the server stuffs `nextul`, and "Upload completed" once all went; none before
// `ca_onserver`; `stopul` and a disconnect forget it
// spec QW-18.4: no remote screenshot while one uploads or before `ca_onserver`
#[test]
fn an_upload_goes_a_chunk_at_a_time() {
    let mut client = Client::quake_world(MissionPacks::Standard, MAP_CHECK, QPORT);
    assert!(!client.remote_screenshot_wanted(), "not on the server");
    assert!(client.start_upload(vec![1; 10]).is_empty());
    assert_eq!(qw(&client).upload, None);

    let mut client = signed_on();
    acknowledge_reliable(&mut client);
    drop(client.take_sent_packets());
    assert!(client.remote_screenshot_wanted());
    let data: Vec<u8> = (0..1000_u32).map(|n| n.to_le_bytes()[0]).collect();
    assert!(client.start_upload(data.clone()).is_empty(), "no developer");
    assert!(!client.remote_screenshot_wanted(), "uploading");
    idle(&mut client, 1);
    assert!(sent_upload(&mut client, 76, &data[..768]));

    acknowledge_reliable(&mut client);
    drop(client.take_sent_packets());
    let stuffed = Msg::default().byte(SVC_STUFFTEXT).string("nextul\n");
    let events = read(&mut client, 0.0, stuffed).unwrap();
    assert_eq!(printed(&events), ["Upload completed\n"]);
    assert!(sent_upload(&mut client, 100, &data[768..]));
    assert!(client.remote_screenshot_wanted());
    let events = read(
        &mut client,
        0.0,
        Msg::default().byte(SVC_STUFFTEXT).string("nextul\n"),
    );
    assert!(printed(&events.unwrap()).is_empty(), "nothing to send");

    client.start_upload(data.clone());
    read(
        &mut client,
        0.0,
        Msg::default().byte(SVC_STUFFTEXT).string("STOPUL\n"),
    )
    .unwrap();
    assert_eq!(qw(&client).upload, None);
    client.start_upload(data.clone());
    client.stop_upload();
    assert_eq!(qw(&client).upload, None);
    client.start_upload(data);
    read(&mut client, 0.0, Msg::default().byte(SVC_DISCONNECT)).unwrap();
    assert_eq!(qw(&client).upload, None);
}

// spec QW-18.6: `developer` prints the upload's start and each chunk; an empty upload is
// completed at once, its percent of a size taken as 1
#[test]
fn a_developer_sees_each_chunk() {
    let mut client = signed_on();
    acknowledge_reliable(&mut client);
    drop(client.take_sent_packets());
    client.set_screen_settings(ScreenSettings {
        developer: 1.0,
        ..ScreenSettings::default()
    });
    let events = client.start_upload(vec![5; 800]);
    assert_eq!(
        printed(&events),
        [
            "Upload starting of 800...\n",
            "UPLOAD:      0: 768 written\n"
        ]
    );
    acknowledge_reliable(&mut client);
    assert_eq!(
        printed(&client.next_upload()),
        ["UPLOAD:    768: 32 written\n", "Upload completed\n"]
    );
    acknowledge_reliable(&mut client);
    drop(client.take_sent_packets());
    let events = client.start_upload(Vec::new());
    assert_eq!(
        printed(&events),
        [
            "Upload starting of 0...\n",
            "UPLOAD:      0: 0 written\n",
            "Upload completed\n"
        ]
    );
    idle(&mut client, 1);
    assert!(sent_upload(&mut client, 0, &[]));
}

// spec QW-18.1: `cmd snap`, in any case, runs the client's own `snap` instead of forwarding
// it, as `snap` does; other commands are named in any case too
#[test]
fn cmd_snap_runs_the_clients_snap() {
    let mut client = signed_on();
    let stuffed = |text: &str| Msg::default().byte(SVC_STUFFTEXT).string(text);
    for text in ["cmd snap\n", "CMD Snap\n", "snap\n"] {
        let events = read(&mut client, 0.0, stuffed(text)).unwrap();
        assert!(events.contains(&Event::RemoteScreenshot), "{text}");
        assert!(commands(&events).is_empty(), "{text}");
    }
    let events = read(&mut client, 0.0, stuffed("Cmd snapshot\n")).unwrap();
    assert_eq!(commands(&events), ["snapshot"]);
    assert!(!events.contains(&Event::RemoteScreenshot));
}

// spec QW-12.9: the client's channel prints a packet it sends and reads under `showpackets`,
// and a gap in the server's sequences under `showdrop`
#[test]
fn the_clients_channel_prints_what_it_is_shown() {
    let mut client = signed_on();
    client.qw_mut().unwrap().settings.shown = Shown {
        packets: Show::On,
        drops: Show::On,
    };
    let printed = |events: &[Event]| -> String {
        events
            .iter()
            .filter_map(|event| match event {
                Event::Print(text) => Some(String::from_utf8(text.clone()).unwrap()),
                _ => None,
            })
            .collect()
    };
    let events = read(&mut client, 0.0, Msg::default()).unwrap();
    let text = printed(&events);
    assert!(text.starts_with("<-- s="), "{text}");
    assert!(text.contains("\n--> s="), "{text}");
    // A packet two past the last read: one dropped, after the packet's own line.
    let netchan = &qw(&client).connection.netchan;
    let sequence = netchan.incoming().wrapping_add(2);
    let acknowledged = netchan.outgoing().saturating_sub(1);
    let mut bytes = sequence.to_le_bytes().to_vec();
    bytes.extend(acknowledged.to_le_bytes());
    let events = client
        .frame(0.0, &[bytes], &mut AnyModel, &mut NoRand)
        .unwrap();
    let text = printed(&events);
    let (first, rest) = text.split_once('\n').unwrap();
    assert!(first.starts_with(&format!("<-- s={sequence}(0)")), "{text}");
    let dropped = rest.lines().next().unwrap();
    assert!(
        dropped.ends_with(&format!(":Dropped 1 packets at {sequence}")),
        "{text}"
    );
}

// A QuakeWorld message read by a client of another game fails, and leaves it as it was.
#[test]
fn a_quake_client_reading_a_quakeworld_message_gains_no_quakeworld_state() {
    let mut quake = Client::new(MissionPacks::Standard);
    let mut events = Vec::new();
    let read = quake.read_quakeworld(&[SVC_SMALLKICK], &mut AnyModel, &mut NoRand, &mut events);
    assert_eq!(read, Err(ParseError::NotQuakeWorld));
    assert!(events.is_empty());
    assert!(matches!(quake.game_state(), GameState::Quake));
}

// A QuakeWorld command given to a client of another game is refused, and leaves it as it was.
#[test]
fn a_quake_client_refuses_quakeworld_commands() {
    let mut quake = Client::new(MissionPacks::Standard);
    let refused = Err(GameStateError::NotQuakeWorld);
    let demo = super::QuakeWorldDemo::open(Vec::new());
    assert_eq!(
        quake.play_quakeworld_demo(demo, DemoPace::EveryFrame),
        Err(GameStateError::NotQuakeWorld)
    );
    let userinfo = InfoString::of(b"\\name\\one", MAX_INFO_STRING);
    assert_eq!(
        quake.begin_server_connect(NetAdr::SERVER, userinfo),
        refused
    );
    let words = [b"record".to_vec(), b"d1".to_vec()];
    assert_eq!(quake.record_quakeworld(&words), refused);
    assert_eq!(quake.rerecord_quakeworld(&words), refused);
    assert!(matches!(quake.game_state(), GameState::Quake));
}

// spec QW-14.15: each player of the newest packet is where its state has it
// spec QW-14.14: another player is predicted as dead as the client's own
#[test]
fn the_other_players_are_set_up() {
    let mut client = signed_on();
    let mut msg = playerinfo(0, [0.0; 3], [0.0; 3], 0);
    msg.0
        .extend(playerinfo(1, [-8.0, 0.0, 24.0], [0.0; 3], 0).0);
    msg.0.extend([SVC_PACKETENTITIES, 0, 0]);
    read(&mut client, 1.0, msg).unwrap();
    let qw = client.qw_mut().unwrap();
    for player in &mut qw.prediction.predicted {
        player.active = Presence::Absent;
    }
    qw.set_up_player_prediction(PlayerPrediction::Unmoved, Kind::Normal)
        .unwrap();
    let origins: Vec<_> = qw
        .prediction
        .predicted
        .iter()
        .filter(|player| player.active == Presence::Present)
        .map(|player| player.origin)
        .collect();
    assert_eq!(origins.len(), 2);
    assert_eq!(origins[1], Vec3::new(-8.0, 0.0, 24.0));

    for (health, kind) in [(0, Kind::Dead), (1, Kind::Normal), (100, Kind::Normal)] {
        client.player.stats[stat::HEALTH] = health;
        assert_eq!(client.others_kind(), kind);
    }
}

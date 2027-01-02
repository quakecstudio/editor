// SPDX-License-Identifier: GPL-3.0-or-later

//! What the clients of a program under FTE hear (FTEBI-26), and the sounds that the server itself
//! starts in each engine (NET-5.2).

use qc_progs::{Engine, Game, GameProfile, Progs, ReadOptions};

use super::engine::two_rooms;
use super::fte_messages::{ALL, FIRST, NONE, SECOND, Setup, calling, who};
use super::hexen2::{hexen2_ledge, hexen2_with};
use super::{P, PLAYER_SIZE, Running, entity, ledge, quake_on, running_with};
use crate::protocol::ProtocolVersion;
use crate::protocol::fteqw::SVC_UPDATE_ENTITIES;
use crate::world::quakeworld::tests::{
    REPLY_FRAMES, checked_models, first, frames, quake_world_progs_with, second, settled_on,
    sign_on,
};
use crate::{ClientId, LoadOptions};

/// What the programs call, and their two sounds.
const SOUNDS: &str = "void(entity e, float channel, string name, float volume, float fades, \
    optional float pitch, optional float flags, optional float offset) sound_ = #8;\n\
    void(vector where, string name, float volume, float fades, optional float pitch) \
    pointsound = #483;\n\
    void(vector where, float set) multicast = #82;\n\
    void(entity e, float channel) stopsound = #0;\n\
    void(entity e, string name) ex_localsound = #0;\n\
    float(string name, optional float query) soundindex = #0:getsoundindex;\n\
    .float dimension_see, dimension_seen;\n\
    void() worldspawn = { precache_sound(\"misc/a.wav\"); precache_sound(\"misc/b.wav\"); \
    ambientsound('8 16 24', \"misc/b.wav\", 0.5, 3); \
    ambientsound('8 16 24', \"misc/none.wav\", 0.5, 3); \
    ambientsound('8 16 24', \"\", 0.5, 3); };\n";

const PLACED: &str = "setsize(second, '-16 -16 -24', '16 16 32'); \
    setorigin(second, '8 16 20'); second.velocity = '1 -2 0';";

/// What is sent when a program does `calls`, and what the console says.
fn sound(calls: &str, settings: &[(&str, &str)]) -> ([Vec<u8>; 2], String) {
    let calls = format!("{PLACED}{calls}");
    let mut told = Setup {
        more: SOUNDS,
        settings,
        ..calling(&calls)
    }
    .played();
    (told.go(), told.printed())
}

/// The bytes of id's datagram.
const NETQUAKE_DATAGRAM: u16 = 1024;

const DEVELOPER: [(&str, &str); 1] = [("developer", "1")];

/// The coordinates of a message: eighths, in two bytes each.
pub(super) fn at(place: [i16; 3]) -> Vec<u8> {
    let part = |part: i16| (part * 8).to_le_bytes();
    place.into_iter().flat_map(part).collect()
}

// spec FTEBI-26.2: an entity's sound is in the middle of its box
// spec FTEBI-26.4: what a sound's message has
// spec FTEBI-26.5: `sound`'s pitch, flags and offset
// spec FTEBI-26.6: a sound at a place is the world's, and one with no number stops another
#[test]
fn a_sounds_message_has_what_is_not_ordinary() {
    for (call, message) in [
        (
            "sound_(second, 3, \"misc/a.wav\", 1, 1);",
            &[6, 0, 19, 0, 1][..],
        ),
        (
            "sound_(second, 3, \"misc/a.wav\", 0.5, 2);",
            &[6, 3, 127, 128, 19, 0, 1],
        ),
        (
            "sound_(second, 9, \"misc/b.wav\", 1, 1);",
            &[6, 8, 2, 0, 9, 2],
        ),
        (
            "sound_(second, 3, \"misc/a.wav\", 1, 1, 150);",
            &[6, 128, 150, 19, 0, 1],
        ),
        // Bits above the first eight are a number of their own: that it does not come from a side.
        (
            "sound_(second, 3, \"misc/a.wav\", 1, 1, 100, 4);",
            &[6, 4, 4, 19, 0, 1],
        ),
        // The velocity's bit is the lowest of those.
        (
            "sound_(second, 3, \"misc/a.wav\", 1, 1, 100, 512);",
            &[6, 4, 1, 8, 0, 0xf0, 0xff, 0, 0, 19, 0, 1],
        ),
        (
            "sound_(second, 3, \"misc/a.wav\", 1, 1, 100, 0, 2.7);",
            &[6, 64, 0xd0, 7, 19, 0, 1],
        ),
        (
            "pointsound('8 16 24', \"misc/a.wav\", 1, 1, 50);",
            &[6, 128, 50, 0, 0, 1],
        ),
        // No volume is one too, and a pitch before this call is none of its own.
        (
            "sound_(second, 3, \"misc/a.wav\", 0, 1);",
            &[6, 1, 0, 19, 0, 1],
        ),
        (
            "pointsound('8 16 24', \"misc/a.wav\", 0, 1);",
            &[6, 1, 0, 0, 0, 1],
        ),
        (
            "sound_(world, 3, \"misc/a.wav\", 1, 1, 100, 4); \
             sound_(second, 3, \"misc/a.wav\", 1, 1, 100);",
            &[6, 0, 19, 0, 1],
        ),
        ("stopsound(second, 3);", &[6, 3, 1, 0, 19, 0, 0]),
    ] {
        let whole = [message, &at([8, 16, 24])].concat();
        assert_eq!(who(&sound(call, &DEVELOPER).0, &whole), ALL, "{call}");
    }
}

// spec FTEBI-26.1: numbers that a sound cannot have
#[test]
fn a_sound_out_of_range_is_not_heard() {
    for (call, says) in [
        (
            "sound_(second, 300, \"misc/a.wav\", 1, 1);",
            "SV_StartSound: channel = 300",
        ),
        (
            "pointsound('0 0 0', \"misc/a.wav\", -1, 1);",
            "SV_StartSound: volume = -255",
        ),
        ("sound_(second, 0, \"\", 1, 1);", ""),
        ("sound_(second, 0, \"misc/a.wav\", -1, 1);", ""),
    ] {
        let (sent, said) = sound(call, &DEVELOPER);
        assert_eq!(said, says, "{call}");
        assert_eq!(who(&sent, &at([8, 16, 24])), NONE, "{call}");
    }
    let call = "sound_(second, 0, \"misc/a.wav\", 1, 5);";
    let (sent, said) = sound(call, &DEVELOPER);
    assert_eq!(said, "SV_StartSound: attenuation = 5.000000");
    assert_eq!(who(&sent, &at([8, 16, 24])), ALL);
    assert_eq!(sound(call, &[]).1, "");
}

/// Who hears a sound of the second player, at x = 2000, when the first is at x = -2000. Each room
/// sees itself alone.
fn heard(call: &str, maxplayers: i32, settings: &[(&str, &str)]) -> [bool; 2] {
    let calls = format!(
        "setorigin(first, '-2000 0 100'); setorigin(second, '2000 0 100'); msg_entity = second; \
         {call}"
    );
    let setup = Setup {
        more: SOUNDS,
        map: Some(two_rooms([1, 2])),
        empty_slots: maxplayers.saturating_sub(2),
        settings,
        ..calling(&calls)
    };
    let sound = [&[19, 0, 1], &at([2000, 0, 100])[..4]].concat();
    who(&setup.sent(), &sound)
}

// spec FTEBI-26.3: a sound that asks for one client is for `msg_entity`, and one that fades reaches
// those who see the dimension of its entity
#[test]
fn a_sound_reaches_those_it_is_for() {
    let call = "sound_(second, 3, \"misc/a.wav\", 1, 1, 100, 256);";
    assert_eq!(heard(call, 2, &[]), SECOND);
    let call = "first.dimension_see = 1; second.dimension_see = 2; second.dimension_seen = 1; \
                sound_(second, 3, \"misc/a.wav\", 1, 1);";
    assert_eq!(heard(call, 2, &[]), FIRST);
}

// spec FTEBI-26.3: what may be lost has no room after a full datagram, and a sound that says so, or a
// setting, or the client, is not lost
#[test]
fn a_sound_may_be_lost() {
    let heard = |sound: &str, settings: &[(&str, &str)]| {
        let calls = format!(
            "float n; for (n = 0; n < 255; n++) WriteLong(4, 7); multicast('0 0 0', 0); {sound}"
        );
        let setup = Setup {
            more: SOUNDS,
            protocol: ProtocolVersion::NetQuake,
            settings,
            ..calling(&calls)
        };
        who(&setup.sent(), &[19, 0, 1])
    };
    let plain = "sound_(second, 3, \"misc/a.wav\", 1, 1);";
    assert_eq!(heard(plain, &[]), NONE);
    assert_eq!(heard(plain, &[("sv_reliable_sound", "1")]), ALL);
    let asks = "sound_(second, 3, \"misc/a.wav\", 1, 1, 100, 1);";
    assert_eq!(heard(asks, &[]), ALL);
    let of_brush = format!("second.solid = 4; {plain}");
    assert_eq!(heard(&of_brush, &[]), ALL);
}

// spec FTEBI-26.6: the end of a sound is not lost
#[test]
fn a_sounds_end_is_not_lost() {
    let setup = Setup {
        more: SOUNDS,
        protocol: ProtocolVersion::NetQuake,
        ..calling(
            "float n; for (n = 0; n < 255; n++) WriteLong(4, 7); multicast('0 0 0', 0); \
             stopsound(second, 3);",
        )
    };
    assert_eq!(who(&setup.sent(), &[6, 3, 1, 0, 19, 0, 0]), ALL);
}

// spec FTEBI-23.1: a sound that is not in the list is added to it, and told before it is heard
#[test]
fn a_sound_named_late_is_added() {
    let call = "sound_(second, 3, \"misc/late.wav\", 1, 1); \
                print(ftos(soundindex(\"misc/late.wav\", 1)));";
    let (sent, said) = sound(call, &[]);
    assert_eq!(
        said,
        "WARNING: SV_StartSound: sound misc/late.wav not precached\n3"
    );
    let heard = [&[6, 0, 19, 0, 3][..], &at([8, 16, 24])].concat();
    assert_eq!(who(&sent, &heard), ALL);
    let place = |sent: &[u8], bytes: &[u8]| {
        let mut windows = sent.windows(bytes.len());
        windows.position(|window| window == bytes).unwrap()
    };
    for sent in &sent {
        assert!(place(sent, b"misc/late.wav\0") < place(sent, &heard));
    }
}

// spec FTEBI-26.7: a sound for one client at full volume, wherever it is
#[test]
fn a_sound_for_one_client() {
    let call = "ex_localsound(second, \"misc/a.wav\");";
    let whole = [&[6, 2 | 4, 4 | 32, 0, 16, 0, 1][..], &at([8, 16, 20])].concat();
    assert_eq!(who(&sound(call, &[]).0, &whole), SECOND);
    let (sent, said) = sound("ex_localsound(world, \"misc/a.wav\");", &[]);
    assert_eq!(said, "tried to localsound to a non-client\n");
    assert_eq!(who(&sent, &whole[..4]), NONE);
}

// spec FTEBI-26.8: a client is told of the ambient sounds as it enters
#[test]
fn an_ambient_sound_is_told_to_those_who_enter() {
    let mut told = Setup {
        more: SOUNDS,
        ..Setup::default()
    }
    .loaded();
    let said = told.printed();
    assert!(
        said.contains("no precache: misc/none.wav\nno precache: \n"),
        "{said}"
    );
    told.enter();
    let whole = [&[29][..], &at([8, 16, 24]), &[2, 127, 192]].concat();
    assert_eq!(who(&told.sent(), &whole), ALL);
}

// spec FTEBI-26.8: a volume and an attenuation are held inside a byte, and the protocol of id's
// NetQuake has no sound past number 255
#[test]
fn an_ambient_sound_far_down_the_list() {
    let sent = |protocol| {
        let setup = Setup {
            more: "void() worldspawn = { float n; \
                   for (n = 1; n <= 256; n++) precache_sound(strcat(\"s\", ftos(n))); \
                   ambientsound('8 16 24', \"s2\", 2, 5); ambientsound('8 16 24', \"s256\", 1, 1); \
                   ambientsound('8 16 24', \"s255\", 1, 1); \
                   };\n",
            protocol,
            ..Setup::default()
        };
        let mut told = setup.loaded();
        told.enter();
        told.sent()
    };
    let loud = [&[29][..], &at([8, 16, 24]), &[2, 255, 255]].concat();
    assert_eq!(who(&sent(ProtocolVersion::NetQuake), &loud), ALL);
    let last = [&[29][..], &at([8, 16, 24]), &[255, 255, 64]].concat();
    assert_eq!(who(&sent(ProtocolVersion::NetQuake), &last), ALL);
    assert_eq!(who(&sent(ProtocolVersion::FitzQuake), &last), ALL);
    let far = [&at([8, 16, 24])[..], &[0, 1, 255, 64]].concat();
    assert_eq!(who(&sent(ProtocolVersion::NetQuake), &far), NONE);
    assert_eq!(who(&sent(ProtocolVersion::FitzQuake), &far), ALL);
}

/// The program of a body that falls on the floor beside the player, whose sound `name` of landing is
/// the first of the list.
fn falling(name: &str) -> String {
    format!(
        "void() thing = {{ precache_sound(\"{name}\"); self.movetype = 4; self.solid = 3; \
         {PLAYER_SIZE} setorigin(self, self.origin); }};\n\
         void() PutClientInServer = {{ self.health = 100; self.movetype = 3; self.solid = 3; \
         {PLAYER_SIZE} setorigin(self, '-50 0 30'); }};\n"
    )
}

/// Whether the player hears the last entity of `run`, a body that falls.
fn is_heard(mut run: Running) -> bool {
    run.connect();
    run.frames(10, 0.1).unwrap();
    let [low, high] = ((run.num_edicts() - 1) * 8).to_le_bytes()[..2] else {
        return false;
    };
    let sent = run.world.take_messages(ClientId::FIRST).packets.concat();
    holds(&sent, &[6, 0, low, high, 1])
}

pub(super) fn played_by(profile: GameProfile) -> LoadOptions {
    LoadOptions {
        profile,
        ..LoadOptions::default()
    }
}

fn holds(sent: &[u8], bytes: &[u8]) -> bool {
    sent.windows(bytes.len()).any(|window| window == bytes)
}

// spec NET-5.2: the clients hear a sound that the server itself starts
#[test]
fn a_client_hears_the_servers_own_sounds() {
    let thing = entity("thing", "50 0 100", "");
    for engine in [Engine::Vanilla, Engine::QuakeSpasm, Engine::Fteqw] {
        let source = falling("demon/dland2.wav");
        let options = played_by(quake_on(engine));
        let run = running_with(&ledge(), &source, &thing, Vec::new(), options);
        assert!(is_heard(run), "{engine:?}");
    }
    for (engine, name) in [
        (Engine::Hexen2, "fx/thngland.wav"),
        (Engine::Fteqw, "demon/dland2.wav"),
    ] {
        let source = format!("string(string s) precache_sound = #19;\n{}", falling(name));
        let options = played_by(GameProfile::new(Game::Hexen2, engine).unwrap());
        let run = hexen2_with(&hexen2_ledge(), &source, &thing, Vec::new(), options);
        assert!(is_heard(run), "{engine:?}");
    }
}

// spec NET-5.2: the server's own sound is for the datagram, which has no more sounds when fewer than
// 16 bytes of it are free, as for the program's
#[test]
fn a_full_datagram_has_no_sound_of_the_servers() {
    let is_written = |bytes: u16| {
        let source = format!(
            "{}\nvoid() StartFrame = {{ local float n; n = 0; \
             while (n < {bytes}) {{ WriteByte(0, 9); n = n + 1; }} }};",
            falling("demon/dland2.wav")
        );
        let thing = entity("thing", "50 0 100", "");
        let options = LoadOptions {
            protocol: ProtocolVersion::NetQuake,
            ..played_by(quake_on(Engine::Vanilla))
        };
        let mut run = running_with(&ledge(), &source, &thing, Vec::new(), options);
        run.connect();
        (0..10).any(|_| {
            run.frames(1, 0.1).unwrap();
            run.world.server.messages.datagram.len() > usize::from(bytes)
        })
    };
    assert!(is_written(NETQUAKE_DATAGRAM - 16));
    assert!(!is_written(NETQUAKE_DATAGRAM - 15));
}

// spec FTEBI-26.4: a sound that Hexen II's message has no room for has FTE's own
#[test]
fn a_sound_of_hexen2_that_does_not_fit() {
    for (channel, more, message) in [
        (3, "", &[6, 0, 3, 0, 1][..]),
        (7, "", &[6, 0, 7, 0, 1]),
        (8, "", &[55, 8, 0, 0, 8, 1]),
        (3, ", 0", &[6, 0, 3, 0, 1]),
        (3, ", 150", &[55, 128, 150, 3, 0, 1]),
    ] {
        let source = format!(
            "string(string s) precache_sound = #19;\n\
             void(entity e, float channel, string s, float volume, float fades{}) sing = #8;\n\
             void() song = {{ sing(world, {channel}, \"a.wav\", 1, 1{more}); }};\n\
             void() thing = {{ precache_sound(\"a.wav\"); self.think = song; \
             self.nextthink = time + 1; }};\n",
            if more.is_empty() { "" } else { ", float pitch" }
        );
        let options = played_by(GameProfile::new(Game::Hexen2, Engine::Fteqw).unwrap());
        let thing = entity("thing", "0 0 0", "");
        let mut run = hexen2_with(&hexen2_ledge(), &source, &thing, Vec::new(), options);
        run.connect();
        run.frames(15, 0.1).unwrap();
        let sent = run.world.take_messages(ClientId::FIRST).packets.concat();
        assert!(holds(&sent, message), "{channel}{more}");
    }
}

// spec FTEBI-26.4: Hexen II's own message with a volume and an attenuation
// spec FTEBI-26.1: an attenuation of 0 is an ordinary one
#[test]
fn a_quiet_sound_of_hexen2() {
    let source = "string(string s) precache_sound = #19;\n\
        void(entity e, float channel, string s, float volume, float fades) sing = #8;\n\
        void() song = { sing(world, 3, \"a.wav\", 0.5, 0); };\n\
        void() thing = { precache_sound(\"a.wav\"); self.think = song; \
        self.nextthink = time + 1; };\n";
    let options = LoadOptions {
        settings: vec![("developer".to_owned(), "1".to_owned())],
        ..played_by(GameProfile::new(Game::Hexen2, Engine::Fteqw).unwrap())
    };
    let thing = entity("thing", "0 0 0", "");
    let mut run = hexen2_with(&hexen2_ledge(), source, &thing, Vec::new(), options);
    run.connect();
    run.frames(15, 0.1).unwrap();
    let sent = run.world.take_messages(ClientId::FIRST).packets.concat();
    assert!(holds(&sent, &[6, 3, 127, 0, 3, 0, 1]));
    let said = String::from_utf8_lossy(&run.world.server.console_out).into_owned();
    assert!(!said.contains("attenuation"), "{said}");
}

/// What a player of a QuakeWorld game and a spectator are sent by `call`, where the spectator
/// says `watching` first. The program has `more`.
pub(super) fn sent_in_quake_world(more: &str, call: &str, watching: &str) -> [Vec<u8>; 2] {
    packets_in_quake_world(more, call, watching).map(|packets| packets.concat())
}

/// [`sent_in_quake_world`], packet by packet.
fn packets_in_quake_world(more: &str, call: &str, watching: &str) -> [Vec<Vec<u8>>; 2] {
    let more = format!(
        "{more}string(string s) precache_sound = #19;\nentity(entity e) nextent = #47;\n\
         void() StartFrame = {{ local entity e; e = nextent(world); if (!e.frags) return; \
         e.frags = 0; msg_entity = e; {call} }};"
    );
    let bytes = quake_world_progs_with("precache_sound(\"a.wav\");", &more);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let options = played_by(GameProfile::new(Game::QuakeWorld, Engine::Fteqw).unwrap());
    let mut world = settled_on(&ledge(), &progs, 2, checked_models(), options);
    sign_on(&mut world, &progs, first(), "\\name\\a");
    sign_on(&mut world, &progs, second(), "\\name\\s\\spectator\\1");
    world.client_command(second(), watching);
    frames(&mut world, &progs, REPLY_FRAMES);
    for id in [first(), second()] {
        drop(world.take_messages(id));
    }
    world.set_float_field(P, "frags", 1.0);
    frames(&mut world, &progs, REPLY_FRAMES);
    [first(), second()].map(|id| world.take_messages(id).packets)
}

const SINGERS: &str = "void(entity e, float c, string s, float v, float a) sound = #8;\n\
    void(entity e, float c, string s, float v, float a, float p, float f) flagged = #8;\n";

/// Writes whole numbers to every client's datagram until it is full.
const FILLS: &str = ".float cnt;\nvoid(float to, float value) WriteLong = #55;\n\
    void(vector where, float set) multicast = #82;\n\
    void(entity e) fill = { e.cnt = 7; while (e.cnt) { e.cnt = e.cnt - 1; e.frags = 292; \
    while (e.frags) { WriteLong(4, 7); e.frags = e.frags - 1; } multicast('0 0 0', 0); } };\n";

// spec FTENET-6.1: what does not fit beside the players that a client sees is lost, and not they
#[test]
fn a_full_datagram_leaves_the_players() {
    let [packets, _] = packets_in_quake_world(FILLS, "fill(e);", "");
    let is_seen = |packet: &Vec<u8>| packet.first() == Some(&SVC_UPDATE_ENTITIES);
    assert!(
        packets.len() > 1 && packets.iter().all(is_seen),
        "{packets:?}"
    );
    assert!(!holds(&packets.concat(), &[7, 0, 0, 0, 7, 0, 0, 0]));
}

// spec FTEBI-26.3: a client says whether its sounds may be lost
#[test]
fn a_client_asks_for_sounds_that_are_not_lost() {
    let more = format!("{SINGERS}{FILLS}");
    // The datagram is full before the sound.
    let call = "fill(e); sound(e, 3, \"a.wav\", 1, 1);";
    for (asks, is_heard) in [
        ("", false),
        ("setinfo rsnd 0", false),
        ("setinfo rsnd 1", true),
    ] {
        let [_, sent] = sent_in_quake_world(&more, call, asks);
        // The first player's channel 3.
        assert_eq!(holds(&sent, &[6, (1 << 3) | 3, 0, 1]), is_heard, "{asks}");
    }
}

// spec FTEBI-26.4: QuakeWorld's own message, and FTE's for what that has no room for
// spec FTEBI-26.5: the bit 8 of a channel is none of its number
#[test]
fn a_sound_of_quakeworld() {
    for (call, message) in [
        ("sound(world, 3, \"a.wav\", 1, 1);", &[6, 3, 0, 1][..]),
        (
            "sound(world, 3, \"a.wav\", 0.5, 2);",
            &[6, 3, 0xc0, 127, 128, 1],
        ),
        ("sound(world, 11, \"a.wav\", 1, 1);", &[6, 3, 0, 1]),
        ("sound(world, 18, \"a.wav\", 1, 1);", &[55, 8, 0, 0, 10, 1]),
    ] {
        let sent = sent_in_quake_world(SINGERS, call, "");
        assert!(holds(&sent[0], message), "{call}");
    }
}

// spec FTEBI-26.3: a sound for one client is for the spectator that follows it too
#[test]
fn a_sound_for_one_client_is_for_who_follows_it() {
    let call = "flagged(world, 3, \"a.wav\", 1, 1, 0, 256);";
    for (watching, is_heard) in [("ptrack 0", true), ("ptrack", false)] {
        let sent = sent_in_quake_world(SINGERS, call, watching);
        let heard = sent.map(|sent| holds(&sent, &[6, 3, 0, 1]));
        assert_eq!(heard, [true, is_heard], "{watching}");
    }
}

// spec NET-5.2: a client of QuakeWorld hears it too
#[test]
fn a_client_of_quakeworld_hears_the_servers_own_sounds() {
    let bytes = quake_world_progs_with(
        "precache_sound(\"demon/dland2.wav\");",
        "void(entity e, vector o) setorigin = #2;\n\
         void(entity e, vector min, vector max) setsize = #4;\nentity() spawn = #14;\n\
         string(string s) precache_sound = #19;\nentity(entity e) nextent = #47;\n\
         void() StartFrame = { local entity e; e = nextent(world); if (!e.frags) return; \
         e.frags = 0; e = spawn(); e.movetype = 4; e.solid = 3; \
         setsize(e, '-16 -16 -24', '16 16 32'); setorigin(e, '50 0 30'); \
         e.velocity = '0 0 -200'; };",
    );
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    for engine in [Engine::QuakeWorld, Engine::Fteqw] {
        let options = played_by(GameProfile::new(Game::QuakeWorld, engine).unwrap());
        let mut world = settled_on(&ledge(), &progs, 1, checked_models(), options);
        sign_on(&mut world, &progs, first(), "\\name\\a");
        drop(world.take_messages(first()));
        world.set_float_field(P, "frags", 1.0);
        frames(&mut world, &progs, REPLY_FRAMES);
        let sent = world.take_messages(first()).packets.concat();
        // The body is the entity after the 32 that players may have: 33 * 8.
        assert!(holds(&sent, &[6, 8, 1, 1]), "{engine:?}");
    }
}

// spec QW-13.2: what `dprint` says is on the console, whatever `developer` is
#[test]
fn a_program_of_quakeworld_prints_on_the_console() {
    let calls = "void(string s) dprint = #25;\nvoid() StartFrame = { dprint(\"hello\\n\"); };";
    let bytes = quake_world_progs_with("", calls);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let options = played_by(GameProfile::new(Game::QuakeWorld, Engine::QuakeWorld).unwrap());
    let mut world = settled_on(&ledge(), &progs, 1, checked_models(), options);
    frames(&mut world, &progs, REPLY_FRAMES);
    let said = world.take_console_output().concat();
    assert!(holds(&said, b"hello"));
}

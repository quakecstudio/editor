// SPDX-License-Identifier: GPL-3.0-or-later

//! vkQuake's builtins on a played server: their bytes reach the clients, a box is traced
//! through the map, and a client's info is the server's (BUILTIN-18.47 to BUILTIN-18.51).

use qc_progs::{Engine, Progs};

use super::clients::{connect, global, global_float, holds, id, sent};
use super::{Running, ledge, player_progs, quake_on, running_from};
use crate::fixtures::{CONTENTS_EMPTY, CONTENTS_SOLID, MapSpec, node};
use crate::messages::{Message, Overflow};
use crate::protocol::{Protocol, ProtocolVersion};
use crate::{LoadOptions, MaxPlayers, QcValue};

const FRAME: f64 = 1.0 / 72.0;
const PROTOCOLS: [ProtocolVersion; 3] = [
    ProtocolVersion::NetQuake,
    ProtocolVersion::FitzQuake,
    ProtocolVersion::Rmq,
];
/// `svc_sound`, `svc_updatename`, `svc_updatecolors`, `svc_particle`, `svc_spawnstatic` and
/// `svc_spawnstaticsound` (`Quake/protocol.h`).
const SVC_SOUND: u8 = 6;
const SVC_UPDATENAME: u8 = 13;
const SVC_UPDATECOLORS: u8 = 17;
const SVC_SPAWNSTATIC: u8 = 20;
const SVC_SPAWNSTATICSOUND: u8 = 29;

const VKQUAKE_BUILTINS: &str = "\
string(entity e, string key) infokey = #80;
void(vector org, float to) multicast = #82;
void(vector v1, vector mins, vector maxs, vector v2, float nomonsters, entity ent) tracebox = #90;
string(string name) cvar_string = #448;
void(entity e, string s) clientcommand = #440;
float(string name) checkextension = #99;
void(entity e, string key, string value) forceinfokey = #213;
entity(entity e) nextent = #47;
";

/// What a test's server is made with.
struct Spec {
    protocol: ProtocolVersion,
    clients: usize,
    game_names: Vec<String>,
    /// More QuakeC, before the frame function.
    more: &'static str,
}

impl Default for Spec {
    fn default() -> Self {
        Self {
            protocol: ProtocolVersion::Rmq,
            clients: 1,
            game_names: Vec::new(),
            more: "",
        }
    }
}

/// A server on vkQuake whose `StartFrame` runs `body` once [`go`] sets `serverflags`, its clients connected.
fn server(body: &str, spec: Spec) -> Running {
    let more = format!(
        "{VKQUAKE_BUILTINS}{}void() StartFrame = {{ if (serverflags) {{ serverflags = 0; {body} }} }};\n\
         void() worldspawn = {{ precache_model(\"progs/player.mdl\"); \
         precache_sound(\"a.wav\"); }};\n",
        spec.more
    );
    let options = LoadOptions {
        maxplayers: MaxPlayers::new(4),
        profile: quake_on(Engine::VkQuake),
        protocol: spec.protocol,
        game_names: spec.game_names,
        ..LoadOptions::default()
    };
    let mut run = running_from(
        &two_rooms(),
        player_progs("", "", &more),
        "",
        Vec::new(),
        options,
    );
    for n in 0..spec.clients {
        assert_eq!(connect(&mut run), Some(id(n)));
    }
    run.frames(1, FRAME).unwrap();
    for n in 0..spec.clients {
        drop(sent(&mut run, id(n)));
    }
    run
}

/// The ledge with the pit's side leaf 10, which the floor's side, leaf 1, cannot see: the bit of
/// leaf 10 is in the second byte of a row. A row's zero is followed by how many there are.
fn two_rooms() -> MapSpec {
    let mut leafs = vec![CONTENTS_EMPTY; 11];
    leafs[0] = CONTENTS_SOLID;
    let mut visofs = vec![-1; 11];
    (visofs[1], visofs[10]) = (0, 3);
    MapSpec {
        nodes: vec![node(0, [2, 1]), node(1, [-2, -1]), node(2, [-11, -1])],
        leafs,
        visibility: vec![0b01, 0, 1, 0, 1, 0b10],
        visofs,
        ..ledge()
    }
}

/// Runs the frame whose `StartFrame` runs the body.
fn go(run: &mut Running) {
    run.set_raw_global("serverflags", 1.0_f32.to_bits().cast_signed());
    run.frames(1, FRAME).unwrap();
}

/// The text of the string global `name`.
pub(super) fn text(run: &Running, name: &str) -> String {
    match global(run, name) {
        QcValue::String(text) => String::from_utf8(text).unwrap(),
        other => panic!("{name} is {other:?}"),
    }
}

// spec BUILTIN-18.47: a sound goes in the datagram under every protocol; a channel past 7 is
// SND_LARGEENTITY with a byte of its own, and a volume past 255 is 255
#[test]
fn a_sound_reaches_the_client() {
    for protocol in PROTOCOLS {
        let mut run = server(
            "sound(nextent(world), 2, \"a.wav\", 0.5, 1);",
            Spec {
                protocol,
                ..Spec::default()
            },
        );
        go(&mut run);
        let packets = sent(&mut run, id(0));
        // SND_VOLUME, 127, entity 1 on channel 2, sound 1.
        assert!(
            holds(&packets, &[SVC_SOUND, 1, 127, (1 << 3) | 2, 0, 1]),
            "{protocol:?}"
        );
    }
    let mut run = server("sound(world, 9, \"a.wav\", 3, 1);", Spec::default());
    go(&mut run);
    assert!(
        holds(&sent(&mut run, id(0)), &[SVC_SOUND, 1 << 3, 0, 0, 9, 1]),
        "volume 255 is the default and sends no byte"
    );
}

// spec BUILTIN-18.47: an ambient sound and a static entity go in the signon buffer
#[test]
fn an_ambient_sound_and_a_static_are_kept_for_clients() {
    for protocol in PROTOCOLS {
        let mut run = server(
            "local entity e; e = spawn(); setmodel(e, \"progs/player.mdl\"); makestatic(e); \
             ambientsound('8 0 0', \"a.wav\", 1, 1);",
            Spec {
                protocol,
                ..Spec::default()
            },
        );
        let before = run.world.server.messages.signon.len();
        go(&mut run);
        let signon = run.world.server.messages.signon.bytes()[before..].to_vec();
        assert_eq!(signon[0], SVC_SPAWNSTATIC, "{protocol:?}");
        let coord = coord_bytes(protocol);
        let sound = signon.len() - (1 + 3 * coord + 3);
        assert_eq!(signon[sound], SVC_SPAWNSTATICSOUND, "{protocol:?}");
        assert_eq!(signon[signon.len() - 3..], [1, 255, 64], "{protocol:?}");
    }
}

/// The bytes of a coordinate under `protocol`.
fn coord_bytes(protocol: ProtocolVersion) -> usize {
    let mut message = Message::new(8, Overflow::Fatal)
        .with_protocol(Protocol::new(protocol, Protocol::RMQ.flags()));
    message.write_coord(0.0);
    message.len()
}

// spec BUILTIN-18.47: a mod that sends far more than the datagram holds has the rest dropped,
// and no message is cut
#[test]
fn particles_past_the_datagram_are_dropped_whole() {
    let mut run = server(
        "local float i; i = 0; while (i < 300) { particle('1 2 3', '0 0 0', 7, 9); i = i + 1; }",
        Spec {
            protocol: ProtocolVersion::NetQuake,
            clients: 0,
            ..Spec::default()
        },
    );
    go(&mut run);
    let datagram = run.world.server.messages.datagram.bytes();
    // svc_particle at 1 2 3 in eighths, no direction, 9 of colour 7.
    let whole = [18, 8, 0, 16, 0, 24, 0, 0, 0, 0, 9, 7];
    // The server's 1024 bytes less vkQuake's room of 18 leave space for 84 of 12 bytes.
    assert_eq!(datagram, whole.repeat(84));
}

// spec BUILTIN-18.47: a coordinate counts as the bytes the protocol sends, so 500 of 15's fit
// in its datagram
#[test]
fn a_coordinate_counts_as_the_protocols() {
    let mut run = server(
        "local float i; i = 0; while (i < 500) { WriteCoord(0, 1); i = i + 1; }",
        Spec {
            protocol: ProtocolVersion::NetQuake,
            clients: 0,
            ..Spec::default()
        },
    );
    go(&mut run);
    assert_eq!(run.world.server.messages.datagram.len(), 1000);
}

/// The clients of two that `multicast(org, to)` of the bytes 201 to 203 reaches: the first at
/// 0 0 40, the second, whom `msg_entity` names, at 200 0 40, which neither can see from there.
fn reached(org: &str, to: i32) -> Vec<usize> {
    let body = format!(
        "setorigin(nextent(world), '0 0 40'); msg_entity = nextent(nextent(world)); \
         setorigin(msg_entity, '200 0 40'); \
         WriteByte(4, 201); WriteByte(5, 202); WriteByte(4, 203); \
         multicast({org}, {to}); ran = 1;"
    );
    let mut run = server(
        &body,
        Spec {
            clients: 2,
            more: "float ran;\n",
            ..Spec::default()
        },
    );
    go(&mut run);
    assert_eq!(global_float(&run, "ran"), 1.0);
    assert!(
        run.world.server.messages.multicast.is_empty(),
        "every kind empties it"
    );
    // A reliable message goes with the next packet.
    run.frames(1, FRAME).unwrap();
    (0..2)
        .filter(|&n| holds(&sent(&mut run, id(n)), &[201, 202, 203]))
        .collect()
}

// spec BUILTIN-18.48: MULTICAST_ALL_U 0 to MULTICAST_INIT 8: everyone, PHS as everyone, the
// clients the origin can see, and msg_entity's; INIT on a running map reaches everyone; a
// number that is no kind reaches nobody
#[test]
fn a_multicast_reaches_the_clients_it_names() {
    let cases = [
        (0, vec![0, 1]),
        (1, vec![0, 1]),
        (2, vec![0]),
        (3, vec![0, 1]),
        (4, vec![0, 1]),
        (5, vec![0]),
        (6, vec![1]),
        (7, vec![1]),
        (8, vec![0, 1]),
        (9, vec![]),
        (-1, vec![]),
    ];
    for (to, clients) in cases {
        assert_eq!(reached("'0 0 40'", to), clients, "{to}");
    }
    for to in [2, 5] {
        assert_eq!(reached("'200 0 40'", to), [1], "{to}");
    }
}

// spec BUILTIN-18.48: what may be lost reaches a player that comes in, which FTE's server drops
// (FTEBI-25.13)
#[test]
fn a_multicast_reaches_a_player_that_comes_in() {
    let mut run = server(
        "",
        Spec {
            clients: 0,
            more: "void() ClientConnect = { WriteByte(4, 201); WriteByte(4, 202); \
                   WriteByte(4, 203); \
                   msg_entity = self; multicast('0 0 0', 6); };\n",
            ..Spec::default()
        },
    );
    assert_eq!(connect(&mut run), Some(id(0)));
    run.frames(1, FRAME).unwrap();
    assert!(holds(&sent(&mut run, id(0)), &[201, 202, 203]));
}

// spec BUILTIN-18.48: MULTICAST_INIT is kept in the signon buffer for the clients to come, and
// msg_entity that is no client sends nothing
#[test]
fn a_multicast_to_init_is_kept_for_clients() {
    let mut run = server(
        "WriteByte(4, 201); WriteByte(4, 202); multicast('0 0 0', 8);",
        Spec::default(),
    );
    go(&mut run);
    assert!(
        run.world
            .server
            .messages
            .signon
            .bytes()
            .ends_with(&[201, 202])
    );
    assert_eq!(connect(&mut run), Some(id(1)));
    let mut nobody = server(
        "WriteByte(4, 201); WriteByte(4, 202); msg_entity = world; multicast('0 0 0', 6);",
        Spec::default(),
    );
    go(&mut nobody);
    assert!(!holds(&sent(&mut nobody, id(0)), &[201, 202]));
}

// spec BUILTIN-18.48: while the map loads MULTICAST_INIT is only kept in the signon buffer, and
// the other kinds are sent as ever
#[test]
fn a_multicast_while_the_map_loads() {
    let loading = |to: i32| {
        let options = LoadOptions {
            profile: quake_on(Engine::VkQuake),
            ..LoadOptions::default()
        };
        let more = format!(
            "{VKQUAKE_BUILTINS}void() worldspawn = {{ precache_model(\"progs/player.mdl\"); \
             WriteByte(4, 201); multicast('0 0 0', {to}); }};\n"
        );
        let progs = player_progs("", "", &more);
        let run = running_from(&ledge(), progs, "", Vec::new(), options);
        let messages = &run.world.server.messages;
        (
            messages.signon.bytes().contains(&201),
            messages.reliable_datagram.bytes().contains(&201),
        )
    };
    assert_eq!(loading(8), (true, false));
    assert_eq!(loading(3), (false, true));
}

// spec BUILTIN-18.48: a client's own datagram goes in a packet that has more room than it
// takes, and holds as many bytes as the protocol's datagrams
#[test]
fn a_clients_own_datagram_fits_its_packet() {
    let packet = |bytes: usize| {
        let mut run = server(
            &format!(
                "msg_entity = nextent(world); local float i; i = 0; \
                 while (i < {bytes}) {{ WriteByte(4, 201); i = i + 1; }} multicast('0 0 0', 6);"
            ),
            Spec {
                protocol: ProtocolVersion::NetQuake,
                ..Spec::default()
            },
        );
        go(&mut run);
        sent(&mut run, id(0)).len()
    };
    let empty = packet(0);
    let room = 1024 - empty;
    assert_eq!(packet(room - 1), 1023);
    assert_eq!(packet(room), empty, "no room to spare");
    let run = server("", Spec::default());
    let slot = run.world.server.clients.get(id(0)).unwrap();
    assert_eq!(
        slot.datagram.max(),
        run.world.server.messages.datagram.max()
    );
}

// spec BUILTIN-18.48: a client's own datagram that overflows is not sent, and the next is
#[test]
fn an_overflowed_multicast_is_dropped() {
    let mut run = server(
        "msg_entity = nextent(world); local float i, sends; sends = 300; if (calm) sends = 1; \
         i = 0; while (i < sends) { WriteLong(4, 0); WriteByte(4, 201); multicast('0 0 0', 6); \
         i = i + 1; } calm = 1;",
        Spec {
            protocol: ProtocolVersion::NetQuake,
            more: "float calm;\n",
            ..Spec::default()
        },
    );
    go(&mut run);
    assert!(!holds(&sent(&mut run, id(0)), &[0, 0, 0, 0, 201]));
    go(&mut run);
    assert!(holds(&sent(&mut run, id(0)), &[0, 0, 0, 0, 201]));
}

// spec BUILTIN-18.51: tracebox traces its box through the map, and a NaN start is 0 0 0
#[test]
fn tracebox_hits_the_map() {
    let mut run = server(
        "tracebox('0 0 60', '-16 -16 -24', '16 16 32', '0 0 0', 1, world); \
         hit = trace_fraction; ended = trace_endpos; \
         tracebox('0 0 60', '0 0 0', '0 0 0', '0 0 -60', 1, world); point = trace_endpos; \
         local vector bad; bad = '0 0 0'; bad_x = zero / zero; \
         tracebox(bad, '0 0 0', '0 0 0', '0 0 50', 1, world); nan = trace_endpos;",
        Spec {
            clients: 0,
            more: "float hit, zero; vector ended, point, nan;\n",
            ..Spec::default()
        },
    );
    go(&mut run);
    let at = |name| match global(&run, name) {
        QcValue::Vector(v) => v[2],
        other => panic!("{name} is {other:?}"),
    };
    assert!(global_float(&run, "hit") < 1.0);
    // The box stands 24 above the floor and the point on it.
    assert!((at("ended") - 24.0).abs() < 0.1, "{}", at("ended"));
    assert!(at("point").abs() < 0.1, "{}", at("point"));
    assert!((at("nan") - 50.0).abs() < 0.1, "{}", at("nan"));
}

// spec BUILTIN-18.55: checkextension is 1 only for what the server does, by its protocol too
#[test]
fn an_extension_is_answered_by_what_the_server_does() {
    let ask = |name: &str, protocol| {
        let mut run = server(
            &format!("has = checkextension(\"{name}\");"),
            Spec {
                protocol,
                clients: 0,
                more: "float has;\n",
                ..Spec::default()
            },
        );
        go(&mut run);
        global_float(&run, "has") != 0.0
    };
    let [id, fitz, rmq] = PROTOCOLS;
    for name in [
        "DP_QC_TRACEBOX",
        "FTE_QC_MULTICAST",
        "DP_SV_BOTCLIENT",
        "DP_QC_WHICHPACK",
        "FRIK_FILE",
    ] {
        assert!(ask(name, id) && ask(name, rmq), "{name}");
    }
    for name in ["DP_QC_GETSURFACE", "NO_SUCH"] {
        assert!(!ask(name, rmq), "{name}");
    }
    assert_eq!(
        PROTOCOLS.map(|p| ask("DP_ENT_ALPHA", p)),
        [false, true, true]
    );
    assert_eq!(
        [id, fitz, rmq].map(|p| ask("DP_ENT_SCALE", p)),
        [false, false, true]
    );
}

// spec BUILTIN-18.50: infokey reads the player's own name and colours and the server's
// protocol, and the setting `game` the folders played
#[test]
fn a_clients_info_is_the_players() {
    let mut run = server(
        "local entity e; e = nextent(world); named = infokey(e, \"name\"); \
         top = infokey(e, \"topcolor\"); bottom = infokey(e, \"bottomcolor\"); \
         side = infokey(e, \"team\"); speaks = infokey(e, \"protocol\"); \
         late = infokey(e, \"ping\"); folders = cvar_string(\"game\");",
        Spec {
            protocol: ProtocolVersion::FitzQuake,
            game_names: vec!["hipnotic".to_owned(), "mod".to_owned()],
            more: "string named, top, bottom, side, speaks, late, folders;\n",
            ..Spec::default()
        },
    );
    run.world.client_command(id(0), "name ranger");
    run.world.client_command(id(0), "color 4 13");
    run.frames(1, FRAME).unwrap();
    run.world.server.clients.get_mut(id(0)).unwrap().ping_times = [0.25; 16];
    go(&mut run);
    let got = ["named", "top", "bottom", "side", "speaks", "folders"].map(|n| text(&run, n));
    assert_eq!(
        got,
        ["ranger", "4", "13", "t14", "fitz666", "id1;hipnotic;mod"]
    );
    let ping: f32 = text(&run, "late").parse().unwrap();
    assert!(ping > 0.2 && ping <= 0.25, "{ping}");
}

// spec BUILTIN-18.50: forceinfokey and a client's own setinfo change the name and the colours
// that everyone sees, once
#[test]
fn a_forced_name_is_everyones() {
    let mut run = server(
        "forceinfokey(nextent(world), \"name\", \"boss\"); \
         clientcommand(nextent(world), \"setinfo topcolor 3\");",
        Spec {
            clients: 2,
            ..Spec::default()
        },
    );
    go(&mut run);
    run.frames(1, FRAME).unwrap();
    for n in 0..2 {
        let packets = sent(&mut run, id(n));
        assert!(holds(
            &packets,
            &[SVC_UPDATENAME, 0, b'b', b'o', b's', b's', 0]
        ));
        assert!(holds(&packets, &[SVC_UPDATECOLORS, 0, 3 << 4]));
    }
    let slot = run.world.server.clients.get(id(0)).unwrap();
    assert_eq!((slot.name.as_slice(), slot.colors), (&b"boss"[..], 3 << 4));
    let progs = Progs::read(&run.progs).unwrap();
    assert_eq!(
        run.world.edict_field(&progs, 1, "netname"),
        Some(QcValue::String(b"boss".to_vec()))
    );
    go(&mut run);
    run.frames(1, FRAME).unwrap();
    assert!(
        !holds(&sent(&mut run, id(1)), b"boss"),
        "no change, no message"
    );
}

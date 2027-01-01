// SPDX-License-Identifier: GPL-3.0-or-later

//! QuakeWorld's client in `qs-client` signed on to QuakeWorld's server in `qs-sim` (L-93,
//! QW-14): the commands each answer asks for go back to the server, and the client ends
//! active with the players placed where the server has them.

#![expect(
    clippy::unreachable,
    reason = "test code: a field of the wrong type is a failed test"
)]

use qs_units::{Axis, DBounds, DVec3};
use std::rc::Rc;

use qc_progs::Engine;
use qs_bsp::{Bsp, BspLoader};
use qs_client::{
    Client, DemoPace, Event, MissionPacks, ModelInfo, Models, QuakeWorldDemo, QuakeWorldSettings,
    Random, Stage,
};
use qs_map::{Brush, Item, MapFile, Surface, TexDef};
use qs_nav::{Areas, MovingEntities, PredictionResult, Reachability, Scene, TravelType};
use qs_sim::quakeworld_client::Collision;
use qs_sim::{ClientId, Files, LoadOptions, MemoryFiles, NetAdr, QcValue, UserCmd, World};

use super::server::{
    TIC, checked_models, compiled, options, quake_world, read, settled, settled_on, source,
    two_players,
};
use crate::navigation::{over, room};
use crate::play_from_here::map;

/// Models that are all there, each a brush model: the test reads no install.
struct AnyModel;

impl Models for AnyModel {
    fn describe(&mut self, _name: &str) -> Option<ModelInfo> {
        Some(ModelInfo::brush())
    }

    fn load(&mut self, _name: &str) -> Option<Vec<u8>> {
        Some(Vec::new())
    }
}

/// `rand ()` always 0.
struct NoRand;

impl Random for NoRand {
    fn rand(&mut self) -> i32 {
        0
    }
}

/// One frame of the server and then, when its clock lets one run, of the client (QW-14.9):
/// the commands the server wrote for the client go on its reliable message, it reads the
/// packets it was sent out of band and on its link, and sends its own (QW-21.14); the events
/// its messages raised.
fn frame(
    world: &mut World,
    progs: &qc_progs::Progs<'_>,
    id: ClientId,
    client: &mut Client,
) -> Vec<Event> {
    world.frame(progs, TIC).unwrap();
    let Some(frametime) = client.quakeworld_frame_due(TIC, QuakeWorldSettings::default()) else {
        return Vec::new();
    };
    for text in world.take_client_text(id) {
        client.forward_to_server(&text);
    }
    let (address, _) = world.local_address(id);
    let mut events = Vec::new();
    for (from, packet) in world.take_connectionless(address) {
        events.extend(client.connectionless_packet(from, &packet));
    }
    let packets = world.take_messages(id).packets;
    events.extend(
        client
            .frame(frametime, &packets, &mut AnyModel, &mut NoRand)
            .unwrap(),
    );
    for packet in client.take_sent_packets() {
        world.send_packet(id, packet);
    }
    send_out_of_band(world, id, client);
    events
}

/// The out-of-band packets `client` sent, from slot `id`'s address.
fn send_out_of_band(world: &mut World, id: ClientId, client: &mut Client) {
    let (address, _) = world.local_address(id);
    for (to, packet) in client.take_sent_out_of_band() {
        world.send_datagram(address, to, packet);
    }
}

/// A local client of the first slot's address and qport that has begun connecting to
/// `world`, `CL_BeginServerConnect` (QW-21.11), and what it printed.
fn connecting(world: &mut World, checksum: u32) -> (ClientId, Client, Vec<Event>) {
    let id = ClientId::FIRST;
    let (_, qport) = world.local_address(id);
    let mut client = Client::quake_world(MissionPacks::Standard, checksum, qport);
    let events = client
        .begin_server_connect(NetAdr::SERVER, world.local_userinfo(id))
        .unwrap();
    send_out_of_band(world, id, &mut client);
    (id, client, events)
}

/// A local client connecting to `world`, which its frames bring in (QW-21.16).
fn connected(world: &mut World, checksum: u32) -> (ClientId, Client) {
    let (id, client, _) = connecting(world, checksum);
    (id, client)
}

// spec QW-21.16: the client asks for a challenge, connects with it and is told it is connected,
// the server reading each packet at its next frame; its `rcon` is answered with a print it reads
// spec QW-21.14: `rcon` goes to the server from the client's address
#[test]
fn a_client_connects_out_of_band_and_hears_its_rcon() {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = quake_world(&source("", "void() info_player_start = {};"));
    let progs = read(&bytes);
    let mut world = settled(&progs, &bsp);
    let (id, mut client, events) = connecting(&mut world, bsp.map_checksums().checksum2);
    let mut printed = text(&events);
    for _ in 0..20 {
        printed.push_str(&text(&frame(&mut world, &progs, id, &mut client)));
    }
    assert!(
        printed.starts_with(
            "Connecting to 127.0.0.1:27500...\n127.0.0.1:27500: challenge\n\
             127.0.0.1:27500: connection\nConnected.\n"
        ),
        "{printed}"
    );
    assert!(world.is_client_active(id));
    world.console("rcon status\n");
    let mut printed = String::new();
    for _ in 0..20 {
        printed.push_str(&text(&frame(&mut world, &progs, id, &mut client)));
    }
    assert!(
        printed.contains("127.0.0.1:27500: print\nBad rcon_password.\n"),
        "{printed}"
    );
}

/// The text of every print among `events`, run together.
fn text(events: &[Event]) -> String {
    let mut text = Vec::new();
    for event in events {
        if let Event::Print(line) = event {
            text.extend_from_slice(line);
        }
    }
    String::from_utf8_lossy(&text).into_owned()
}

// spec FTEBI-2.2, FTEBI-30.10: a client reads lists of more names than a byte counts, and a demo that
// it records has them too
#[test]
fn a_client_signs_on_to_lists_of_many_names() {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = quake_world(&source(
        "local float n; local string name; while (n < 600) { name = ftos(n);\n\
         name = strcat(\"progs/\", name); name = strcat(name, \".mdl\"); precache_model(name);\n\
         name = ftos(n); name = strcat(name, \".wav\"); precache_sound(name); n = n + 1; }",
        "string(string s) precache_sound = #19;\nstring(float n) ftos = #26;\n\
         string(string a, string b) strcat = #115;\nvoid() info_player_start = {};",
    ));
    let progs = read(&bytes);
    let mut world = settled_on(Engine::Fteqw, &progs, &bsp);
    let (id, client) = connected(&mut world, bsp.map_checksums().checksum2);
    let mut client = client.on_fteqw_server();
    let files = Rc::new(MemoryFiles::default());
    client.set_files(Files::new(files.clone()), "base");
    let is_active = |client: &Client| {
        let qw = client.game_state().quake_world().unwrap();
        qw.stage() == Stage::Active
    };
    for _ in 0..1000 {
        frame(&mut world, &progs, id, &mut client);
        if is_active(&client) {
            break;
        }
    }
    assert!(is_active(&client));
    let names = client.model_names().to_vec();
    assert_eq!(
        names.iter().position(|name| name == "progs/599.mdl"),
        Some(602)
    );

    let argv = [b"record".to_vec(), b"many".to_vec()];
    client.record_quakeworld(&argv).unwrap();
    client.stop_quakeworld_recording();
    let demo = QuakeWorldDemo::open(files.file("base/qw/many.qwd").unwrap());
    assert_eq!(demo.map().as_deref(), Some("room"));
    let mut player = client.for_same_server();
    player
        .play_quakeworld_demo(demo, DemoPace::EveryFrame)
        .unwrap();
    while player.quakeworld_demo_playing() && player.model_names().len() < names.len() {
        player.frame(0.0, &[], &mut AnyModel, &mut NoRand).unwrap();
    }
    assert_eq!(player.model_names(), names);
}

// spec QW-14.9: a local client connects with the oracle's userinfo, asks for the serverdata
// with `new`, and each answer's request goes back to the server until `begin`
// spec QW-14.14: the first frame after the signon makes the client active, and the player it
// plays is placed at its edict's origin
#[test]
fn a_client_signs_on_and_is_placed() {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = quake_world(&source(
        "",
        ".float gravity, maxspeed;\n\
         void() info_player_start = {};\n\
         void() PutClientInServer = { self.solid = 3; self.movetype = 3;\n\
         setmodel(self, \"progs/player.mdl\"); setsize(self, '-16 -16 -24', '16 16 32');\n\
         setorigin(self, '-200 0 24'); };",
    ));
    let progs = read(&bytes);
    let mut world = settled(&progs, &bsp);
    let (id, mut client) = connected(&mut world, bsp.map_checksums().checksum2);
    for _ in 0..200 {
        frame(&mut world, &progs, id, &mut client);
        if client
            .game_state()
            .quake_world()
            .is_some_and(|qw| qw.stage() == Stage::Active)
        {
            break;
        }
    }
    let qw = client.game_state().quake_world().unwrap();
    assert_eq!(qw.stage(), Stage::Active);
    assert_eq!(qw.playernum(), qs_client::PlayerNum::new(0));
    assert!(world.is_spawned(id));
    assert_eq!(client.viewentity(), 1);
    let origin = world
        .edict_fields(&progs, 1)
        .unwrap()
        .into_iter()
        .find(|f| f.name == "origin")
        .unwrap()
        .value;
    let QcValue::Vector(origin) = origin else {
        unreachable!("origin is a vector")
    };
    let placed = client.entities().get(1).unwrap().origin.get();
    for axis in 0..3 {
        assert!(
            (placed[axis] - origin[axis]).abs() < 0.125,
            "{placed:?} against {origin:?}"
        );
    }
}

/// The client's frames on `world` until it is active after printing `after`, at most `n`;
/// the text it printed.
fn until_active(
    world: &mut World,
    progs: &qc_progs::Progs<'_>,
    (id, client): (ClientId, &mut Client),
    (after, n): (&str, usize),
) -> String {
    let mut printed = Vec::new();
    for _ in 0..n {
        for event in frame(world, progs, id, client) {
            if let Event::Print(text) = event {
                printed.extend(text);
            }
        }
        let active = client
            .game_state()
            .quake_world()
            .is_some_and(|qw| qw.stage() == Stage::Active);
        if active && String::from_utf8_lossy(&printed).contains(after) {
            break;
        }
    }
    String::from_utf8_lossy(&printed).into_owned()
}

// spec QW-22.2: the server's `map` tells the client `changing`, which puts it back to
// connected
// spec QW-22.4: the next level keeps the client's slot and link, and the client is the same
// spec QW-22.6: told `reconnect`, the client asks for the serverdata again on its channel and
// signs on to the next level, ending active
#[test]
fn a_client_follows_the_server_to_the_next_level() {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = quake_world(&source(
        "",
        ".float gravity, maxspeed;\n\
         void() info_player_start = {};\n\
         void() PutClientInServer = { setorigin(self, '-200 0 24'); };",
    ));
    let progs = read(&bytes);
    let files: qs_sim::ModelFiles = Rc::new(|name: &str| {
        ["progs/player.mdl", "progs/eyes.mdl", "maps/room.bsp"]
            .contains(&name)
            .then(|| name.as_bytes().to_vec())
    });
    let mut world = World::load(&progs, "room", &bsp, Rc::clone(&files), options()).unwrap();
    world.settle(&progs).unwrap();
    let (id, mut client) = connected(&mut world, bsp.map_checksums().checksum2);
    until_active(&mut world, &progs, (id, &mut client), ("", 200));
    assert!(world.is_spawned(id));
    world.console("map room\n");
    world.frame(&progs, TIC).unwrap();
    assert_eq!(
        world.take_host_command(),
        Some(qs_sim::HostCommand::Map("room".to_owned()))
    );
    let parms = world.save_spawn_parms(&progs).unwrap();
    let mut next = World::load(
        &progs,
        "room",
        &bsp,
        files,
        LoadOptions {
            carried: Some(parms),
            host: Some(world.host_state()),
            ..options()
        },
    )
    .unwrap();
    next.settle(&progs).unwrap();
    assert!(next.is_client_active(id), "kept");
    assert!(!next.is_spawned(id), "not spawned");
    let printed = until_active(&mut next, &progs, (id, &mut client), ("reconnecting", 400));
    let changed = printed.find("\nChanging map...\n");
    let reconnected = printed.find("reconnecting...\n");
    assert!(changed.is_some() && changed < reconnected, "{printed}");
    assert!(next.is_spawned(id));
    let qw = client.game_state().quake_world().unwrap();
    assert_eq!(qw.stage(), Stage::Active);
    assert_eq!(qw.qport(), NetAdr::local_client(0).1);
}

// spec QW-14.9: a bot the host drives connects as a local client does, with its name and
// colours and the server's own model CRCs, so no one is warned of its models, and its signon
// commands bring it into the game over the next frame
#[test]
fn a_bot_signs_on_as_a_local_client() {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = quake_world(&source(
        "",
        ".float gravity, maxspeed;\n\
         void() info_player_start = {};\n\
         void() PutClientInServer = { setorigin(self, '-200 0 24'); };",
    ));
    let progs = read(&bytes);
    let mut world = two_players(&progs, &bsp);
    let (id, mut client) = connected(&mut world, bsp.map_checksums().checksum2);
    let mut printed = Vec::new();
    let mut play = |world: &mut World, frames: usize| {
        for _ in 0..frames {
            for event in frame(world, &progs, id, &mut client) {
                if let Event::Print(text) = event {
                    printed.extend(text);
                }
            }
        }
    };
    play(&mut world, 200);
    assert!(world.is_spawned(id));
    let bot = world
        .add_bot(&progs, qs_sim::Skill::from_setting(1.0), None)
        .unwrap()
        .unwrap();
    assert_eq!(world.host_bots(), [bot]);
    play(&mut world, 10);
    assert!(world.is_spawned(bot));
    assert_eq!(world.client_name(bot), Some(b"Ash".to_vec()));
    assert!(
        world.take_messages(bot).packets.is_empty(),
        "no client reads them"
    );
    let printed = String::from_utf8_lossy(&printed);
    // The local client sends the CRCs of the test's models, which are not the server's files.
    assert!(
        printed.contains("player WARNING: non standard player/eyes model detected"),
        "{printed}"
    );
    assert!(
        !printed.contains("Ash WARNING: non standard player/eyes model detected"),
        "{printed}"
    );
}

/// The origin of edict `n` in `world`.
fn edict_origin(world: &World, progs: &qc_progs::Progs<'_>, n: usize) -> [f32; 3] {
    let origin = world
        .edict_fields(progs, n)
        .unwrap()
        .into_iter()
        .find(|f| f.name == "origin")
        .unwrap()
        .value;
    let QcValue::Vector(origin) = origin else {
        unreachable!("origin is a vector")
    };
    origin
}

/// The QuakeC of a player that stands and walks, and of a solid wall entity.
const WALKER: &str = ".float gravity, maxspeed, health;\n\
     void() info_player_start = {};\n\
     void() func_wall = { self.solid = 4; self.movetype = 7; setmodel(self, self.model); };\n\
     void() PutClientInServer = { self.solid = 3; self.movetype = 3;\n\
     self.maxspeed = 320; self.gravity = 1; self.health = 100;\n\
     setmodel(self, \"progs/player.mdl\"); setsize(self, '-16 -16 -24', '16 16 32');\n\
     setorigin(self, '-200 0 40'); };";

/// The room with a wall entity across the west room at x = -104 to -88.
fn walled() -> Vec<u8> {
    let mut wall = MapFile::parse(b"{\n\"classname\" \"func_wall\"\n}\n").unwrap();
    let surface = Surface {
        texture: b"wall".to_vec(),
        texdef: TexDef::Standard {
            shift: [0.0; 2],
            rotate: 0.0,
            scale: [1.0; 2],
        },
    };
    wall.entities[0].items.push(Item::Brush(
        Brush::cuboid(
            DBounds::new(
                DVec3::new(-104.0, -128.0, 0.0),
                DVec3::new(-88.0, 128.0, 128.0),
            ),
            &surface,
        )
        .unwrap(),
    ));
    let mut text = map();
    text.push(b'\n');
    text.extend(wall.to_bytes());
    text
}

/// The x of the client's own player each frame while it walks east for `frames` frames, after
/// it signed on to `map` and settled; and the server's player's origin at the end.
fn walk_east(map: &[u8], frames: usize) -> (Vec<f32>, [f32; 3], Client, World) {
    let bsp_bytes = compiled(map);
    let bytes: &'static [u8] = Box::leak(bsp_bytes.into_boxed_slice());
    let bsp = Bsp::read(bytes, BspLoader::default()).unwrap();
    let progs_bytes: &'static [u8] = Box::leak(quake_world(&source("", WALKER)).into_boxed_slice());
    let progs = read(progs_bytes);
    let mut world = settled(&progs, &bsp);
    let (id, mut client) = connected(&mut world, bsp.map_checksums().checksum2);
    for _ in 0..200 {
        frame(&mut world, &progs, id, &mut client);
        if client
            .game_state()
            .quake_world()
            .is_some_and(|qw| qw.stage() == Stage::Active)
        {
            break;
        }
    }
    client.set_collision(Collision::new(&bsp));
    for _ in 0..72 {
        frame(&mut world, &progs, id, &mut client);
    }
    let walk = UserCmd {
        forward: 200.0,
        ..UserCmd::default()
    };
    let mut seen = vec![client.entities().get(1).unwrap().origin[Axis::X]];
    for _ in 0..frames {
        client.set_move(walk);
        frame(&mut world, &progs, id, &mut client);
        seen.push(client.entities().get(1).unwrap().origin[Axis::X]);
    }
    let server = edict_origin(&world, &progs, 1);
    (seen, server, client, world)
}

// spec QW-14.14: the client's own player is moved ahead of the server by its commands not yet
// answered, through the level's hulls, so the view moves on every frame and agrees with the
// server once it stops
// spec QW-14.10: each frame's packet carries the move the server runs
#[test]
fn the_view_is_predicted_ahead_of_the_server() {
    let (seen, server, _, _) = walk_east(&map(), 72);
    let (start, view) = (seen[0], *seen.last().unwrap());
    assert!(
        seen.windows(2).all(|w| w[1] >= w[0]),
        "the view never steps back: {seen:?}"
    );
    assert!(view > start + 64.0, "{start} to {view}");
    assert!(
        view >= server[0],
        "the view is ahead of the server: {view} {server:?}"
    );
}

// spec QW-14.13: a packet entity with a brush model is solid to the prediction, so the view
// stops at a wall entity as the server's player does, never walking into it and back
// spec QW-14.14: stopped, the prediction and the server agree
#[test]
fn the_prediction_stops_at_a_wall_entity() {
    let (seen, server, _, _) = walk_east(&walled(), 144);
    // The player's box is 16 units either side of its origin.
    let stop = -104.0 - 16.0;
    assert!(
        seen.iter().all(|&x| x <= stop + 0.125),
        "never into the wall: {seen:?}"
    );
    let view = *seen.last().unwrap();
    assert!((view - stop).abs() < 1.0, "at the wall: {view}");
    assert!(
        (view - server[0]).abs() < 0.125,
        "{view} against {server:?}"
    );
}

// spec QW-18.2: the operator's `snap` stuffs the client `cmd snap`, which runs the client's own
// `snap`; spec QW-18.6: the client's upload goes a chunk a packet as the server asks for each
// spec QW-18.3: the server writes each chunk to the file it named, and says when it is done
#[test]
fn a_snap_is_uploaded_to_the_servers_file() {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = quake_world(&source(
        "",
        "void() info_player_start = {};\n\
         void() PutClientInServer = { setorigin(self, '-200 0 24'); };",
    ));
    let progs = read(&bytes);
    let files = Rc::new(MemoryFiles::default());
    let options = LoadOptions {
        files: Files::new(files.clone()),
        ..options()
    };
    let mut world = World::load(&progs, "room", &bsp, checked_models(), options).unwrap();
    world.settle(&progs).unwrap();
    let (id, mut client) = connected(&mut world, bsp.map_checksums().checksum2);
    for _ in 0..200 {
        frame(&mut world, &progs, id, &mut client);
    }
    assert!(client.remote_screenshot_wanted());
    drop(world.take_console_output());
    world.console("snapall\n");
    world.execute_console(&progs);
    let asked = String::from_utf8(world.take_console_output().concat()).unwrap();
    let uid = asked
        .strip_prefix("Requesting snap from user ")
        .and_then(|rest| rest.strip_suffix("..."))
        .unwrap();
    let mut snapped = false;
    for _ in 0..50 {
        snapped |= frame(&mut world, &progs, id, &mut client).contains(&Event::RemoteScreenshot);
    }
    assert!(snapped, "the client was asked");
    let pcx: Vec<u8> = (0..2000_u32).map(|n| n.to_le_bytes()[0]).collect();
    drop(client.start_upload(pcx.clone()));
    let mut printed = Vec::new();
    for _ in 0..200 {
        frame(&mut world, &progs, id, &mut client);
        printed.extend(world.take_console_output());
    }
    let path = format!("qw/snap/{uid}-00.pcx");
    assert_eq!(files.file(&path).unwrap(), pcx);
    let printed: Vec<String> = printed
        .into_iter()
        .map(|line| String::from_utf8(line).unwrap())
        .collect();
    let receiving = format!("Receiving {path} from {uid}...");
    let completed = format!("{path} upload completed.");
    assert_eq!(printed, [receiving, completed]);
    assert!(client.remote_screenshot_wanted(), "the upload is done");
}

// spec QW-26.3: a client recording on the server writes its state and then each packet and
// command; spec QW-26.5: a client playing the file in the server's place signs on from it,
// becomes active and places the player where the recording client had it
#[test]
fn a_recorded_demo_plays_back_the_server() {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = quake_world(&source(
        "",
        ".float gravity, maxspeed;\n\
         void() info_player_start = {};\n\
         void() PutClientInServer = { self.solid = 3; self.movetype = 3;\n\
         setmodel(self, \"progs/player.mdl\"); setsize(self, '-16 -16 -24', '16 16 32');\n\
         setorigin(self, '-200 0 24'); };",
    ));
    let progs = read(&bytes);
    let mut world = settled(&progs, &bsp);
    let (id, mut client) = connected(&mut world, bsp.map_checksums().checksum2);
    let files = Rc::new(MemoryFiles::default());
    client.set_files(Files::new(files.clone()), "base");
    until_active(&mut world, &progs, (id, &mut client), ("", 200));
    let words = |line: &str| {
        line.split(' ')
            .map(|w| w.as_bytes().to_vec())
            .collect::<Vec<_>>()
    };
    let events = client.record_quakeworld(&words("record d1")).unwrap();
    assert_eq!(text(&events), "recording to base/qw/d1.qwd.\n");
    for _ in 0..30 {
        frame(&mut world, &progs, id, &mut client);
    }
    assert_eq!(
        text(&client.stop_quakeworld_recording()),
        "Completed demo\n"
    );
    let recorded = client.entities().get(1).unwrap().origin.get();

    let mut player = Client::quake_world(MissionPacks::Standard, 0, 0);
    player
        .play_quakeworld_demo(
            qs_client::QuakeWorldDemo::open(files.file("base/qw/d1.qwd").unwrap()),
            qs_client::DemoPace::Timed,
        )
        .unwrap();
    let mut active = false;
    for _ in 0..200 {
        if !player.quakeworld_demo_playing() {
            break;
        }
        if let Some(frametime) = player.quakeworld_frame_due(TIC, QuakeWorldSettings::default()) {
            player
                .frame(frametime, &[], &mut AnyModel, &mut NoRand)
                .unwrap();
        }
        active |= player
            .game_state()
            .quake_world()
            .is_some_and(|qw| qw.stage() == Stage::Active);
    }
    assert!(active, "the demo signs the client on");
    assert!(!player.quakeworld_demo_playing(), "the demo ends");
    assert!(
        player.take_sent_packets().is_empty(),
        "nothing is sent while playing"
    );
    let played = player.entities().get(1).unwrap().origin.get();
    for axis in 0..3 {
        assert!(
            (played[axis] - recorded[axis]).abs() < 0.125,
            "{played:?} against {recorded:?}"
        );
    }
}

// spec NAV-3.4: a QuakeWorld bot leaps over a pit too, though QuakeWorld has it in the air in the frame
// that it runs over the edge
#[test]
fn a_bot_leaps_over_a_pit() {
    let bsp_bytes = room(&[([160.0, 512.0], 0.0)]);
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = quake_world(&source(
        "",
        ".float gravity, maxspeed;\n\
         void() info_player_start = {};\n\
         void() PutClientInServer = {\n\
             self.solid = 3; self.movetype = 3; self.health = 100;\n\
             self.gravity = 1; self.maxspeed = 320;\n\
             setsize(self, '-16 -16 -24', '16 16 32');\n\
             setorigin(self, '-400 0 24');\n\
         };",
    ));
    let progs = read(&bytes);
    let mut world = two_players(&progs, &bsp);
    let bot = world
        .add_bot(&progs, qs_sim::Skill::from_setting(1.0), None)
        .unwrap()
        .unwrap();
    for _ in 0..72 {
        world.frame(&progs, TIC).unwrap();
    }
    let areas = Areas::of(&bsp).unwrap();
    let things = MovingEntities::default();
    let scene = Scene {
        areas: &areas,
        entities: &things,
        world: &world,
        progs: &progs,
        id: bot,
    };
    let mut leaps = over(&areas.reachabilities(&world.motion()), TravelType::Leap);
    leaps.retain(|leap| leap.end.z() > 0.0);
    let made =
        |leap: &Reachability| matches!(leap.predict(&scene, bot), PredictionResult::Reached(_));
    assert!(leaps.iter().any(made), "{leaps:?}");
}

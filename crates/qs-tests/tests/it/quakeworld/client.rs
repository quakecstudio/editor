// SPDX-License-Identifier: GPL-3.0-or-later

//! QuakeWorld's client in `qs-client` signed on to QuakeWorld's server in `qs-sim` (L-93,
//! QW-14): the commands each answer asks for go back to the server, and the client ends
//! active with the players placed where the server has them.

#![expect(
    clippy::unreachable,
    reason = "test code: a field of the wrong type is a failed test"
)]

use qs_bsp::{Bsp, BspLoader};
use qs_client::{Client, Event, MissionPacks, ModelInfo, Models, Random, Stage};
use qs_sim::{ClientId, QcValue, World};

use super::server::{TIC, compiled, quake_world, read, settled, source, two_players};
use crate::play_from_here::map;

/// Models that are all there, each a brush model: the test reads no install.
struct AnyModel;

impl Models for AnyModel {
    fn describe(&mut self, _name: &str) -> Option<ModelInfo> {
        Some(ModelInfo::brush())
    }
}

/// `rand ()` always 0.
struct NoRand;

impl Random for NoRand {
    fn rand(&mut self) -> i32 {
        0
    }
}

/// One frame of the server and then of the client, whose commands the next server frame runs.
fn frame(world: &mut World, progs: &qc_progs::Progs<'_>, id: ClientId, client: &mut Client) {
    world.frame(progs, TIC).unwrap();
    let packets = world.take_messages(id).packets;
    #[expect(
        clippy::cast_possible_truncation,
        reason = "test code: TIC is a float widened, so narrowing it back is exact"
    )]
    let frametime = TIC as f32;
    let events = client
        .frame(frametime, &packets, &mut AnyModel, &mut NoRand)
        .unwrap();
    for event in events {
        if let Event::ServerCommand(text) = event {
            world.client_command(id, text);
        }
    }
}

// spec QW-14.1: a local client connects with the oracle's userinfo, asks for the serverdata
// with `new`, and each answer's request goes back to the server until `begin`
// spec QW-14.7: the first frame after the signon makes the client active, and the player it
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
    let mut client = Client::quake_world(MissionPacks::Standard, bsp.map_checksums().checksum2);
    let id = world.connect(&progs).unwrap().unwrap();
    for _ in 0..200 {
        frame(&mut world, &progs, id, &mut client);
        if client
            .quake_world_state()
            .is_some_and(|qw| qw.stage() == Stage::Active)
        {
            break;
        }
    }
    let qw = client.quake_world_state().unwrap();
    assert_eq!(qw.stage(), Stage::Active);
    assert_eq!(qw.playernum(), 0);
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
    let placed = client.entities().get(1).unwrap().origin;
    for axis in 0..3 {
        assert!(
            (placed[axis] - origin[axis]).abs() < 0.125,
            "{placed:?} against {origin:?}"
        );
    }
}

// spec QW-14.1: a bot the host drives connects as a local client does, with its name and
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
    let mut client = Client::quake_world(MissionPacks::Standard, bsp.map_checksums().checksum2);
    let id = world.connect(&progs).unwrap().unwrap();
    let mut printed = Vec::new();
    let mut play = |world: &mut World, frames: usize| {
        for _ in 0..frames {
            world.frame(&progs, TIC).unwrap();
            let packets = world.take_messages(id).packets;
            for event in client
                .frame(0.0, &packets, &mut AnyModel, &mut NoRand)
                .unwrap()
            {
                match event {
                    Event::ServerCommand(text) => world.client_command(id, text),
                    Event::Print(text) => printed.extend(text),
                    _ => {}
                }
            }
        }
    };
    play(&mut world, 200);
    assert!(world.is_spawned(id));
    let bot = world
        .add_bot(&progs, qs_sim::BotSkill::from_setting(1.0), None)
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

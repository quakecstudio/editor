// SPDX-License-Identifier: GPL-3.0-or-later

//! A QuakeWorld client that FTE's server tells of the entities.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use qs_bsp::{Bsp, ClipNode};
use qs_sim::protocol::fteqw::{EntityState, SolidSize};
use qs_sim::quakeworld_client::{Collision, Shape};
use qs_units::Vec3;

use super::Pace;
use crate::client::Client;
use crate::client::fteqw::link::tests::{entity, told};
use crate::client::quakeworld::tests::{Msg, idle, qw, read, signed_on};
use crate::tests::devstats::halves;

/// `MOVETYPE_WALK`.
const WALKS: u8 = 3;
const SETVIEW: u8 = 5;

fn client() -> Client {
    let mut client = signed_on().on_fteqw_server();
    let floor = ClipNode {
        planenum: 0,
        children: [-1, -2],
    };
    client.set_collision(Collision::new(&Bsp {
        clipnodes: vec![floor],
        ..halves()
    }));
    client
}

fn see(client: &mut Client, frametime: f32, time: f32, entities: &[EntityState]) {
    read(client, frametime, Msg(told(time, entities))).unwrap();
}

// spec FTENET-9.7: the client's own player is where the message has it, moved on by what the
// client has asked for since
#[test]
fn the_own_player_is_predicted_from_its_entity() {
    let mut client = client();
    let own = EntityState {
        movetype: WALKS | 0x80,
        velocity: [64 * 8, 0, 0],
        ..entity(1, 2, [16.0, 32.0, 48.0])
    };
    see(&mut client, 0.0, 1.0, &[own]);
    let state = qw(&client);
    let frame = state.frame(state.packets.parsecount).unwrap();
    let own = frame.playerstate[0];
    assert_eq!(own.origin, Vec3::new(16.0, 32.0, 48.0));
    assert_eq!(own.velocity, Vec3::new(64.0, 0.0, 0.0));
    assert_eq!((own.modelindex, own.onground), (2, Some(0)));
    let eye = client.scene().view.origin;
    assert!(
        (eye.x() - 16.0).abs() < 8.0 && (eye.y() - 32.0).abs() < 8.0,
        "{eye:?}"
    );
}

// spec FTENET-9.7: a player that `setview` gives another's eyes sees from that entity
#[test]
fn the_view_is_from_another_entity() {
    let mut client = client();
    let own = EntityState {
        movetype: WALKS,
        ..entity(1, 2, [0.0; 3])
    };
    let camera = entity(200, 3, [512.0, 0.0, 0.0]);
    let both = [own, camera];
    see(&mut client, 0.0, 1.0, &both);
    read(&mut client, 0.0, Msg::default().byte(SETVIEW).short(200)).unwrap();
    see(&mut client, 0.0, 2.0, &both);
    idle(&mut client, 1);
    assert_eq!(client.viewentity(), 200);
    let eye = client.scene().view.origin;
    assert!((eye.x() - 512.0).abs() < 1.0, "{eye:?}");
}

// spec FTENET-9.7: the other entities that are solid stop the player, as large as the message has
// them, and one that is not solid does not
#[test]
fn the_solid_entities_stop_the_player() {
    let mut client = client();
    let solid = |number: usize, solid: SolidSize| EntityState {
        solid,
        ..entity(number, 3, [64.0, 0.0, 0.0])
    };
    let size = SolidSize::new(0x8020_1810);
    let sent = [solid(100, size), solid(101, SolidSize::NOT)];
    see(&mut client, 0.0, 1.0, &sent);
    let solids = qw(&client).prediction.sent_solids.as_ref().unwrap();
    assert_eq!(solids.len(), 1);
    assert_eq!(solids[0].origin, Vec3::new(64.0, 0.0, 0.0));
    assert!(matches!(solids[0].shape, Shape::Box(bounds) if bounds == size.bounds()));
}

// spec FTENET-9.7: a player that is dead and one that holds the key for jumping are predicted so
#[test]
fn a_player_is_as_its_way_of_moving_says() {
    let state = |movetype: u8| {
        let mut client = client();
        let own = EntityState {
            movetype,
            ..entity(1, 2, [0.0; 3])
        };
        see(&mut client, 0.0, 1.0, &[own]);
        let state = qw(&client);
        let own = state.frame(state.packets.parsecount).unwrap().playerstate[0];
        (own.flags != 0, own.oldbuttons)
    };
    assert_eq!(state(WALKS), (false, 0));
    assert_eq!(state(WALKS | 0x40), (false, 2));
    assert_eq!(state(6), (true, 0));
    assert_eq!(state(10), (true, 0));
}

// spec FTENET-11.10: the clock goes by itself when the game has room for one player
#[test]
fn the_clock_of_one_player_goes_by_itself() {
    const SERVER_INFO: u8 = 52;
    let mut client = client();
    assert_eq!(qw(&client).pace(), Pace::Between);
    for (players, pace) in [("1", Pace::Drifting), ("2", Pace::Between)] {
        let info = Msg::default().byte(SERVER_INFO);
        read(&mut client, 0.0, info.string("maxclients").string(players)).unwrap();
        assert_eq!(qw(&client).pace(), pace);
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! A QuakeWorld client that FTEQW's server tells of the entities.

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use qs_sim::client_program::SentEntity;
use qs_sim::fteqw_network::SolidSize;
use qs_units::Vec3;

use crate::client::fteqw::tests::{entity, told};
use crate::client::quakeworld::tests::{MAP_CHECK, Msg, QPORT, idle, qw, read, sign_on};
use crate::client::{Client, FteqwSettings, MissionPacks};

/// `MOVETYPE_WALK`.
const WALKS: u8 = 3;

fn client() -> Client {
    let client = Client::quake_world(MissionPacks::Standard, MAP_CHECK, QPORT);
    sign_on(client.of_fteqw(FteqwSettings::default()))
}

fn see(client: &mut Client, frametime: f32, entities: &[SentEntity]) {
    let time = client.message_time() + 1.0;
    read(client, frametime, Msg(told(time, entities))).unwrap();
}

// spec FTENET-9.7: the client's own player is where the message has it, moved on by what the
// client has asked for since
#[test]
fn the_own_player_is_predicted_from_its_entity() {
    let mut client = client();
    let own = SentEntity {
        movetype: WALKS,
        velocity: [64 * 8, 0, 0],
        ..entity(1, 2, [16.0, 32.0, 48.0])
    };
    see(&mut client, 0.0, &[own]);
    let state = qw(&client);
    let frame = state.frame(state.packets.parsecount).unwrap();
    let own = frame.playerstate.first().unwrap();
    assert_eq!(own.origin, Vec3::new(16.0, 32.0, 48.0));
    assert_eq!(own.velocity, Vec3::new(64.0, 0.0, 0.0));
    assert_eq!(own.modelindex, 2);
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
    let own = SentEntity {
        movetype: WALKS,
        ..entity(1, 2, [0.0; 3])
    };
    let camera = entity(200, 3, [512.0, 0.0, 0.0]);
    see(&mut client, 0.0, &[own.clone(), camera.clone()]);
    read(&mut client, 0.0, Msg::default().byte(5).short(200)).unwrap();
    see(&mut client, 0.0, &[own, camera]);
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
    let solid = |number, solid| SentEntity {
        solid,
        ..entity(number, 3, [64.0, 0.0, 0.0])
    };
    let size = SolidSize::new(0x8020_1810);
    see(
        &mut client,
        0.0,
        &[solid(100, size), solid(101, SolidSize::NOT)],
    );
    let solids = qw(&client).prediction.sent_solids.clone().unwrap();
    let [only] = &*solids else {
        return assert_eq!(solids.len(), 1);
    };
    assert_eq!(only.origin, Vec3::new(64.0, 0.0, 0.0));
}

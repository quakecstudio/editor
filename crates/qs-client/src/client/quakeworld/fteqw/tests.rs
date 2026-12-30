// SPDX-License-Identifier: GPL-3.0-or-later

//! A QuakeWorld client that FTEQW's server tells of the entities.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use qs_sim::UserCmd;
use qs_sim::client_program::{ClientFrame, ClothesColor, Event, Part, SentEntity};
use qs_sim::fteqw_network::SolidSize;
use qs_units::Vec3;

use crate::client::fteqw::tests::{entity, told};
use crate::client::quakeworld::tests::{MAP_CHECK, Msg, QPORT, idle, packet, qw, read, sign_on};
use crate::client::{Client, FteqwSettings, MissionPacks};
use crate::fitz_tests::NoRandom;
use crate::models::{ModelInfo, Models};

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

// spec FTENET-13.6: a program sees the moves that were sent, up to the one that is being made, and
// which of them the server has answered
#[test]
fn a_program_sees_the_moves() {
    let mut client = client();
    let asked = UserCmd {
        angles: [0.0, 90.0, 0.0],
        forward: 200.0,
        buttons: 1,
        ..UserCmd::default()
    };
    client.set_move(asked);
    for _ in 0..3 {
        see(&mut client, 0.05, &[]);
    }
    let mut frame = ClientFrame::default();
    client.show_to_program(&mut frame);
    let last = frame.sent.last().unwrap();
    assert_eq!(last.sequence + 1, frame.sequence);
    assert!(frame.answered < frame.sequence);
    assert!(last.sent_at <= frame.now);
    let [sent] = &*last.moves else {
        return assert_eq!(last.moves.len(), 1);
    };
    assert_eq!((sent.forward, sent.buttons), (200, 1));
    assert_eq!(sent.sequence, last.sequence);
    assert!(sent.milliseconds > 0.0);
}

// spec FTENET-13.2: a QuakeWorld player's name, clothes and part are those of its info string
#[test]
fn a_program_sees_the_info_of_a_player() {
    let mut client = client();
    let info = "\\name\\ranger\\topcolor\\0x102030\\bottomcolor\\4\\*spectator\\1";
    let told = Msg::default().byte(40).byte(3).long(77).string(info);
    read(&mut client, 0.05, told).unwrap();
    let mut frame = ClientFrame::default();
    client.show_to_program(&mut frame);
    let player = &frame.players[3];
    assert_eq!(&*player.name, b"ranger");
    assert_eq!((player.userid, player.part), (77, Part::Watching));
    assert_eq!(player.shirt, ClothesColor::Mixed([0x10, 0x20, 0x30]));
    assert_eq!(player.trousers, ClothesColor::Row(4));
}

// spec FTENET-13.7: the game's speed is a percentage of the server's info, and one that is hardly
// any is the usual one
#[test]
fn the_speed_of_the_game_is_a_percentage() {
    let speeds = [&b""[..], b"5", b"50", b"200"].map(super::game_speed);
    assert_eq!(
        speeds.map(f32::to_bits),
        [1.0_f32, 1.0, 0.5, 2.0].map(f32::to_bits)
    );
}

/// A program that takes nothing, and notes what else it hears.
#[derive(Default)]
struct Listening(Vec<String>);

impl Models for Listening {
    fn describe(&mut self, _name: &str) -> Option<ModelInfo> {
        Some(ModelInfo::brush())
    }

    fn load(&mut self, _name: &str) -> Option<Vec<u8>> {
        None
    }

    fn program_takes(&mut self, _client: &Client, event: Event<'_>) -> bool {
        self.0.push(match event {
            Event::Print { text, level } => format!("{level} {}", text.escape_ascii()),
            other => format!("{other:?}"),
        });
        false
    }
}

// spec FTENET-14.2: QuakeWorld's server says how loud a text is
// spec FTENET-14.5: the program hears of a word that changes, of a player or of the server
#[test]
fn a_program_hears_what_changes() {
    let mut client = client();
    let said = Msg::default()
        .byte(8)
        .byte(3)
        .string("hello\n")
        .byte(8)
        .byte(1)
        .string("low\n")
        .byte(51)
        .byte(0)
        .string("team")
        .string("red")
        .byte(52)
        .string("watervis")
        .string("1")
        .byte(9)
        .string("fullserverinfo \\a\\b\n");
    let packet = packet(&client, said);
    let mut heard = Listening::default();
    client
        .frame(0.0, &[packet], &mut heard, &mut NoRandom)
        .unwrap();
    assert_eq!(
        heard.0,
        [
            "3 \\x01hello\\n",
            "1 low\\n",
            "PlayerChanged(0)",
            "ServerChanged",
            "ServerChanged"
        ]
    );
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! Who hears a message of a QuakeWorld program under FTEQW, and what a spectator is told.

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use qc_progs::{Game, Progs, ReadOptions};
use qs_units::Vec3;

use super::{Audience, Delivery, Ears, Reach};
use crate::clients::ClientId;
use crate::fixtures::bsp;
use crate::fteqw::command::tests::{printed, program, world_for};
use crate::messages::Vis;
use crate::world::World;
use crate::world::quakeworld::tests::sign_on;
use crate::world::tests::P;
use crate::world::tests::engine::two_rooms;

// spec FTEBI-24.2, FTEBI-24.3: a player hears what is near it, and what is in a place that the map
// lets it hear
#[test]
fn a_player_hears_what_is_near_it() {
    let bytes = program("");
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = world_for(&progs, 1, &[]);
    sign_on(&mut world, &progs, ClientId::FIRST, "\\name\\a");
    // Each room sees itself alone.
    world.server.messages.vis = Vis::new(&bsp(&two_rooms([1, 2])), Game::QuakeWorld);
    let mut hears = |from: f32, at: f32, reach: fn(Vec3) -> Reach| {
        world.with_call(&progs, |call| {
            call.set_vector(P, "origin", Vec3::new(at, 0.0, 0.0));
            let audience = Audience {
                reach: reach(Vec3::new(from, 0.0, 0.0)),
                delivery: Delivery::Datagram,
                dimensions: 1,
            };
            !call.clients_of(&audience).is_empty()
        })
    };
    let heard = |from| Reach::Heard(from, Ears::Origin);
    assert!(hears(1000.0, 24.0, heard), "near, in its room");
    assert!(hears(1000.0, -24.0, heard), "1024 units, in the other");
    assert!(!hears(1000.0, -25.0, heard), "further");
    assert!(hears(5000.0, 24.0, heard), "far, in its room");
    assert!(!hears(24.0, -24.0, Reach::Seen), "near is not seen");
}

/// What client `id` was sent since the last call.
fn heard(world: &mut World, id: ClientId) -> String {
    let packets = world.take_messages(id).packets.concat();
    String::from_utf8_lossy(&packets).into_owned()
}

// spec FTEBI-25.4: a spectator is told what the player that it follows is, as `sv_specprint` and its
// own `sp` key allow
// spec FTEBI-25.1: a print below a client's level is not sent to it
#[test]
fn a_spectator_is_told_what_its_player_is() {
    let bytes = program(
        "void(entity e, float level, string s) sprint = #24;\n\
         void(entity e, string s) centerprint = #73;\n\
         void(entity e, string s) stuffcmd = #21;\n\
         float(string text) UserCmd = { sprint(self, 1, \"printed\"); \
         centerprint(self, \"centred\"); stuffcmd(self, \"stuffed\\n\"); return 1; };",
    );
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let watcher = ClientId::new(1).unwrap();
    let told = |allowed: &str, about: &str| {
        let mut world = world_for(&progs, 2, &[("sv_specprint", allowed)]);
        sign_on(&mut world, &progs, ClientId::FIRST, "\\name\\a");
        let about = format!("\\name\\s\\spectator\\1{about}");
        sign_on(&mut world, &progs, watcher, &about);
        world.client_command(watcher, "ptrack 0");
        world.frame(&progs, 0.05).unwrap();
        heard(&mut world, watcher);
        printed(&mut world);
        world.client_command(ClientId::FIRST, "tell");
        for _ in 0..3 {
            world.frame(&progs, 0.05).unwrap();
        }
        let sent = heard(&mut world, watcher);
        ["centred", "printed", "stuffed"].map(|text| sent.contains(text))
    };
    assert_eq!(told("3", ""), [true, true, false]);
    assert_eq!(told("7", ""), [true, true, true]);
    assert_eq!(told("7", "\\sp\\5"), [true, false, true]);
    assert_eq!(told("0", ""), [false, false, false]);
    assert_eq!(told("7", "\\msg\\2"), [true, false, true]);
}

// spec FTEBI-27.2: an effect goes to who may hear its place
// spec FTEBI-27.5: particles of two colours are blood in a QuakeWorld game
#[test]
fn particles_of_blood_go_to_who_hears_them() {
    let bytes = program(
        "void(vector o, vector d, float color, float count) particle = #48;\n\
         float(string text) UserCmd = { particle('8 0 0', '0 0 0', 73, 50); \
         particle('16 0 0', '0 0 0', 225, 50); particle('-5000 0 0', '0 0 0', 73, 5); \
         return 1; };",
    );
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = world_for(&progs, 1, &[]);
    sign_on(&mut world, &progs, ClientId::FIRST, "\\name\\a");
    world.server.messages.vis = Vis::new(&bsp(&two_rooms([1, 2])), Game::QuakeWorld);
    world.with_call(&progs, |call| {
        call.set_vector(P, "origin", Vec3::new(100.0, 0.0, 0.0));
    });
    world.take_messages(ClientId::FIRST);
    world.client_command(ClientId::FIRST, "bleed");
    let mut sent = Vec::new();
    for _ in 0..3 {
        world.frame(&progs, 0.05).unwrap();
        sent.extend(world.take_messages(ClientId::FIRST).packets.concat());
    }
    let has = |bytes: &[u8]| sent.windows(bytes.len()).any(|part| part == bytes);
    assert!(has(&[23, 12, 3, 64, 0, 0, 0, 0, 0]), "three drops");
    assert!(has(&[23, 13, 128, 0, 0, 0, 0, 0]), "lightning's");
    assert!(!has(&[23, 12, 1]), "too far to hear, in the other room");
}

// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use qc_progs::{Game, Progs, ReadOptions};

use super::super::tests::{
    REPLY_FRAMES, TIC, connect, connected, frames, quake_world_progs, settled, sign_on,
};
use crate::clients::ClientId;

// spec QW-9.5: a client may change its name six times within five seconds of its first
// change; the seventh drops it
#[test]
fn a_seventh_quick_rename_drops_the_client() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    for (renames, spawned) in [(6, true), (7, false)] {
        let mut world = settled(&progs, 1);
        let id = ClientId::new(0).unwrap();
        sign_on(&mut world, &progs, id, "\\name\\a");
        for n in 0..renames {
            world.client_command(id, format!("setinfo name b{n}"));
            world.frame(&progs, TIC).unwrap();
        }
        frames(&mut world, &progs, REPLY_FRAMES);
        assert_eq!(world.is_spawned(id), spawned, "{renames}");
    }
}

// spec QW-9.5: a player past `maxclients` is refused, "server is full"
// spec QW-9.7: a dropped client's slot is a zombie, counted as in use until `zombietime` has
// passed
#[test]
fn a_zombie_fills_the_server_until_its_time_is_up() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    assert!(world.set_setting(&progs, "maxclients", 1.0).unwrap());
    let (first, second) = (ClientId::new(0).unwrap(), ClientId::new(1).unwrap());
    sign_on(&mut world, &progs, first, "\\name\\a");
    connect(&mut world, &progs, second, "\\name\\b");
    assert!(!connected(&world, second), "full");
    world.drop_quakeworld(&progs, first).unwrap();
    connect(&mut world, &progs, second, "\\name\\b");
    assert!(!connected(&world, second), "the zombie holds the slot");
    // `zombietime` 2 is 144 frames of 1/72 second: the connect 135 frames after the drop is
    // refused, the one 146 after taken.
    frames(&mut world, &progs, 133);
    connect(&mut world, &progs, second, "\\name\\b");
    assert!(!connected(&world, second), "1.875 seconds");
    frames(&mut world, &progs, 10);
    connect(&mut world, &progs, second, "\\name\\b");
    // QW-21.6: the client takes the first free slot, the one the zombie held.
    assert!(connected(&world, first), "the slot is free again");
    assert_eq!(world.client_name(first), Some(b"b".to_vec()));
}

// spec QW-9.7: a paused server with no player connected is unpaused; one with a player stays
// paused
#[test]
fn a_paused_server_without_players_unpauses() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 1);
    world.builtins.paused = true;
    frames(&mut world, &progs, 1);
    assert!(!world.builtins.paused);
    let id = ClientId::new(0).unwrap();
    sign_on(&mut world, &progs, id, "\\name\\a");
    world.builtins.paused = true;
    frames(&mut world, &progs, 1);
    assert!(world.builtins.paused);
}

// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use qc_progs::{Game, Progs, ReadOptions};

use super::super::tests::{TIC, console_lines, quake_world_progs, settled};
use crate::World;
use crate::clients::connection::{Datagram, NetAdr};

const MASTER_A: NetAdr = NetAdr::new([10, 0, 0, 9], 27000);
const MASTER_B: NetAdr = NetAdr::new([10, 0, 0, 10], 28000);

/// The packets the server sent outside its links since the last call, as sent.
fn sent(world: &mut World) -> Vec<Datagram> {
    core::mem::take(&mut world.builtins.quakeworld.out_of_band)
}

fn datagram(to: NetAdr, data: &[u8]) -> Datagram {
    Datagram {
        from: NetAdr::SERVER,
        to,
        data: data.to_vec(),
    }
}

/// The lines the world printed since the last call.
fn printed(world: &mut World) -> Vec<String> {
    world
        .take_console_output()
        .into_iter()
        .map(|line| String::from_utf8_lossy(&line).into_owned())
        .collect()
}

// spec QW-23.2: `setmaster` forgets the masters, then names each argument's address, port
// 27000 when it has none, prints it and sends it a ping, `A2A_PING` and a 0; the next frame
// sends each a heartbeat, `a`, the count and the clients connected, and prints it
#[test]
fn setmaster_pings_each_master_and_a_heartbeat_follows() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    drop(sent(&mut world));
    assert_eq!(
        console_lines(&mut world, &progs, "setmaster 10.0.0.9 10.0.0.10:28000"),
        [
            "Master server at 10.0.0.9:27000",
            "Sending a ping.",
            "Master server at 10.0.0.10:28000",
            "Sending a ping.",
        ]
    );
    assert_eq!(
        sent(&mut world),
        [datagram(MASTER_A, b"k\0"), datagram(MASTER_B, b"k\0")]
    );
    world.frame(&progs, TIC).unwrap();
    assert_eq!(
        printed(&mut world),
        [
            "Sending heartbeat to 10.0.0.9:27000",
            "Sending heartbeat to 10.0.0.10:28000"
        ]
    );
    assert_eq!(
        sent(&mut world),
        [
            datagram(MASTER_A, b"a\n1\n0\n"),
            datagram(MASTER_B, b"a\n1\n0\n")
        ]
    );
    // Not again until five minutes have passed.
    world.frame(&progs, TIC).unwrap();
    assert!(sent(&mut world).is_empty());
    // `heartbeat` makes the next frame send one, the count going on.
    assert!(console_lines(&mut world, &progs, "heartbeat").is_empty());
    world.frame(&progs, TIC).unwrap();
    assert_eq!(
        sent(&mut world),
        [
            datagram(MASTER_A, b"a\n2\n0\n"),
            datagram(MASTER_B, b"a\n2\n0\n")
        ]
    );
}

// spec QW-23.2: `none`, or an address that cannot be read, prints `Setting nomaster mode.` and
// stops, the masters named before it kept
#[test]
fn none_stops_setmaster() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    assert_eq!(
        console_lines(&mut world, &progs, "setmaster 10.0.0.9 none 10.0.0.10"),
        [
            "Master server at 10.0.0.9:27000",
            "Sending a ping.",
            "Setting nomaster mode."
        ]
    );
    assert_eq!(
        world
            .builtins
            .quakeworld
            .masters
            .named()
            .collect::<Vec<_>>(),
        [MASTER_A]
    );
    assert_eq!(
        console_lines(&mut world, &progs, "setmaster quake.example"),
        ["Setting nomaster mode."]
    );
    assert_eq!(world.builtins.quakeworld.masters.named().count(), 0);
}

// spec QW-23.2: a heartbeat is due five minutes after the last, the first five minutes after
// the server starts, and counts the clients connected or spawned; with no master the count
// still goes on and nothing is sent
#[test]
fn a_heartbeat_waits_five_minutes() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    drop(console_lines(&mut world, &progs, "setmaster 10.0.0.9"));
    world.builtins.quakeworld.masters.last_heartbeat = 0.0;
    drop(sent(&mut world));
    world.builtins.quakeworld.realtime = 299.9;
    world.master_heartbeat(&progs).unwrap();
    assert!(sent(&mut world).is_empty());
    world.builtins.quakeworld.realtime = 300.0;
    world.master_heartbeat(&progs).unwrap();
    assert_eq!(sent(&mut world), [datagram(MASTER_A, b"a\n1\n0\n")]);
    assert_eq!(world.builtins.quakeworld.masters.last_heartbeat, 300.0);
    drop(console_lines(&mut world, &progs, "setmaster none"));
    world.builtins.quakeworld.realtime = 600.0;
    world.master_heartbeat(&progs).unwrap();
    assert!(sent(&mut world).is_empty());
    assert_eq!(world.builtins.quakeworld.masters.heartbeat_sequence, 2);
}

// spec QW-23.2: `Master_Shutdown` sends each master `C` and a new line, printed as a heartbeat
#[test]
fn shutdown_tells_the_masters() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    drop(console_lines(&mut world, &progs, "setmaster 10.0.0.9"));
    drop(sent(&mut world));
    world.master_shutdown(&progs).unwrap();
    assert_eq!(sent(&mut world), [datagram(MASTER_A, b"C\n")]);
    assert_eq!(printed(&mut world), ["Sending heartbeat to 10.0.0.9:27000"]);
}

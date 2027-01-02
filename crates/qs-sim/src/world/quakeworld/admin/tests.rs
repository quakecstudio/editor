// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use std::time::Duration;

use qc_progs::{Game, Progs, ReadOptions};
use qc_vm::convert::float_to_int;

use super::super::tests::{
    connect, connected, console_lines, first, link, quake_world_progs, second, settled, sign_on,
};
use super::{Cheats, FP_MSG_TEXT, StatusRow};
use crate::World;
use crate::clients::connection::NetAdr;
use crate::clients::{ClientId, Phase, Role};
use crate::physics::MoveType;
use crate::user_commands::FL_GODMODE;
use crate::world::LoadOptions;

use super::super::tests::{checked_models, settled_with};

/// Whether client `id`'s reliable message holds `text`.
fn told(world: &World, id: ClientId, text: &[u8]) -> bool {
    link(world, id)
        .netchan
        .message
        .data()
        .windows(text.len())
        .any(|window| window == text)
}

fn float(world: &mut World, progs: &Progs<'_>, id: ClientId, name: &str) -> f32 {
    world.call(progs).float(id.edict(), name)
}

// spec QW-23.5: `kick` finds the client in use by its userid, tells everyone it was kicked,
// tells it, and drops it; an unknown userid prints `Couldn't find user number %i`
#[test]
fn kick_drops_the_client_with_the_userid() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    sign_on(&mut world, &progs, first(), "\\name\\a");
    sign_on(&mut world, &progs, second(), "\\name\\b");
    assert_eq!(
        console_lines(&mut world, &progs, "kick 9"),
        ["Couldn't find user number 9"]
    );
    world.link_mut(second()).unwrap().netchan.message.clear();
    assert_eq!(
        console_lines(&mut world, &progs, "kick 1"),
        ["a was kicked", "Client a removed"]
    );
    assert!(told(&world, second(), b"a was kicked\n"));
    assert!(!connected(&world, first()), "a zombie now");
}

// spec QW-23.6: `status` prints the address, the load and the engine strings, then a row of
// each slot in use, the console's wide, a client connected `CONNECTING`
#[test]
fn status_prints_a_row_of_each_client() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    sign_on(&mut world, &progs, first(), "\\name\\a");
    connect(&mut world, &progs, second(), "\\name\\bob\\spectator\\1");
    let strings = world.server.builtins.engine().strings.num_prstr();
    let lines = console_lines(&mut world, &progs, "status");
    // The load is the host's wall clock: only its form is fixed.
    let line = |n: usize| lines[n].as_str();
    assert_eq!(line(0), "net address      : 127.0.0.1:27500");
    assert!(line(1).starts_with("cpu utilization  : ") && line(1).ends_with('%'));
    assert!(line(2).starts_with("avg response time: ") && line(2).ends_with(" ms"));
    assert!(line(3).starts_with("packets/frame    : "));
    assert!(line(3).ends_with(&format!(" ({strings})")));
    assert_eq!(
        line(4),
        "frags userid address         name            rate ping drop  qport"
    );
    assert_eq!(
        line(5),
        "----- ------ --------------- --------------- ---- ---- ----- -----"
    );
    let row = &lines[6];
    assert!(
        row.starts_with("    0      1 127.0.0.1       a               "),
        "{row}"
    );
    assert!(row.ends_with(" 1000"), "the first qport, a player: {row}");
    assert_eq!(
        lines[7],
        "    0      2 127.0.0.1       bob             CONNECTING"
    );
    assert_eq!(lines[8], "");
    assert_eq!(lines.len(), 9);
}

// spec QW-23.6: the load is the share of the last hundred frames that the server worked, how long
// each took and the packets of each; a client's row has its frame rate and the share it lost
#[test]
fn status_measures_the_load() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    sign_on(&mut world, &progs, first(), "\\name\\a");
    let stats = &mut world.server.quakeworld.stats;
    stats.latched_active = Duration::from_secs(3);
    stats.latched_idle = Duration::from_secs(1);
    stats.latched_packets = 250;
    let chan = &mut world.link_mut(first()).unwrap().netchan;
    chan.frame_rate = 0.05;
    chan.drop_count = 3;
    chan.incoming_sequence = 12;
    let lines = console_lines(&mut world, &progs, "status");
    assert_eq!(lines[1], "cpu utilization  :  75%");
    assert_eq!(lines[2], "avg response time: 30 ms");
    assert!(
        lines[3].starts_with("packets/frame    :  2.50 ("),
        "{}",
        lines[3]
    );
    let row: Vec<&str> = lines[6].split_whitespace().collect();
    assert_eq!((row[4], row[6]), ("50", "25.0"), "{}", lines[6]);
}

// spec FTEBI-39.4: `status` for a program that reads the console is as narrow as for `rcon`
#[test]
fn a_program_reads_a_narrow_status() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    world.server.fte.reader = Some(first());
    let lines = console_lines(&mut world, &progs, "status");
    assert_eq!(lines[4], "name               userid frags");
}

// spec QW-23.6: redirected, as for `rcon`, `status` prints forty columns: the name cut to 16,
// the userid, the frags and ` (s)` of a spectator, then the address and the rest
#[test]
fn a_redirected_status_is_narrow() {
    let row = StatusRow {
        name: b"a_very_long_player_name".to_vec(),
        userid: 3,
        frags: -2,
        role: Role::Spectator,
        address: "10.0.0.7".to_owned(),
        phase: Phase::Spawned,
        rate: 13,
        ping: 25,
        drop: 12.5,
        qport: 1001,
    };
    assert_eq!(
        String::from_utf8(row.narrow()).unwrap(),
        "a_very_long_play       3    -2 (s)\n  10.0.0.7          13   25 12.50\n"
    );
    assert_eq!(
        String::from_utf8(row.wide()).unwrap(),
        "   -2      3 10.0.0.7        a_very_long_player_name  13   25 12.5 1001 (s)\n"
    );
    let waiting = StatusRow {
        phase: Phase::Connected,
        role: Role::Player,
        ..row
    };
    assert_eq!(
        String::from_utf8(waiting.narrow()).unwrap(),
        "a_very_long_play       3    -2\n  10.0.0.7        CONNECTING\n"
    );
}

// spec QW-23.7: the console's `say` sends `console: ` and its words, the quotes around them
// taken off, to each spawned client
#[test]
fn say_reaches_the_spawned_clients() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 2);
    sign_on(&mut world, &progs, first(), "\\name\\a");
    connect(&mut world, &progs, second(), "\\name\\b");
    world.link_mut(first()).unwrap().netchan.message.clear();
    world.link_mut(second()).unwrap().netchan.message.clear();
    drop(console_lines(&mut world, &progs, "say \"hello there\""));
    assert!(told(&world, first(), b"console: hello there\n"));
    assert!(!told(&world, second(), b"console: "));
    drop(console_lines(&mut world, &progs, "say"));
    assert!(!told(&world, first(), b"console: \n"));
}

// spec QW-23.7: `quit` sends each spawned client a print and a disconnect, prints `Shutting
// down.`, tells the masters and closes the logs
#[test]
fn quit_says_goodbye() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 1);
    sign_on(&mut world, &progs, first(), "\\name\\a");
    drop(console_lines(&mut world, &progs, "setmaster 10.0.0.9"));
    drop(core::mem::take(&mut world.server.quakeworld.out_of_band));
    let before = link(&world, first()).netchan.outgoing_sequence;
    drop(world.take_console_output());
    world.quit_quake_world(&progs).unwrap();
    let printed: Vec<String> = world
        .take_console_output()
        .into_iter()
        .map(|line| String::from_utf8_lossy(&line).into_owned())
        .collect();
    assert_eq!(
        printed,
        ["Shutting down.", "Sending heartbeat to 10.0.0.9:27000"]
    );
    assert_eq!(
        link(&world, first()).netchan.outgoing_sequence,
        before.wrapping_add(1),
        "one packet sent"
    );
    let shutdown = world.server.quakeworld.out_of_band.first().unwrap();
    assert_eq!(
        (shutdown.to, shutdown.data.as_slice()),
        (NetAdr::new([10, 0, 0, 9], 27000), &b"C\n"[..])
    );
}

// spec QW-23.4: `god`, `noclip` and `give` print that `-cheats` is wanted without it, and
// with it toggle the player's godmode and noclip, telling it, and give as Quake's `give`
#[test]
fn cheats_want_cheats() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 1);
    sign_on(&mut world, &progs, first(), "\\name\\a");
    let refused = ["You must run the server with -cheats to enable this command."];
    assert_eq!(console_lines(&mut world, &progs, "god 1"), refused);
    assert_eq!(console_lines(&mut world, &progs, "noclip 1"), refused);
    assert_eq!(console_lines(&mut world, &progs, "give 1 h 50"), refused);
    world.server.quakeworld.cheats = Cheats::Allowed;
    assert_eq!(
        console_lines(&mut world, &progs, "god 4"),
        ["Userid 4 is not on the server"]
    );
    world.link_mut(first()).unwrap().netchan.message.clear();
    assert!(console_lines(&mut world, &progs, "god 1").is_empty());
    assert!(told(&world, first(), b"godmode ON\n"));
    let flags = float_to_int(float(&mut world, &progs, first(), "flags"));
    assert_eq!(flags & FL_GODMODE, FL_GODMODE);
    drop(console_lines(&mut world, &progs, "noclip 1"));
    assert!(told(&world, first(), b"noclip ON\n"));
    assert_eq!(
        float(&mut world, &progs, first(), "movetype"),
        MoveType::Noclip.to_float()
    );
    drop(console_lines(&mut world, &progs, "give 1 h 77"));
    assert_eq!(float(&mut world, &progs, first(), "health"), 77.0);
}

// spec QW-23.4: a server started with cheats sets the serverinfo's `*cheats` to `ON`
#[test]
fn a_cheating_server_says_so() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let options = LoadOptions {
        cheats: Cheats::Allowed,
        ..LoadOptions::default()
    };
    let mut world = settled_with(&progs, 1, checked_models(), options);
    let cheats = |world: &mut World| {
        console_lines(world, &progs, "serverinfo")
            .into_iter()
            .find(|line| line.starts_with("*cheats"))
    };
    assert!(cheats(&mut world).is_some_and(|line| line.ends_with(" ON")));
    let mut world = settled(&progs, 1);
    assert_eq!(cheats(&mut world), None);
}

// spec QW-23.8: `floodprot` alone prints the settings, or `No floodprots enabled.` and the
// usage; three positive numbers, the first at most 10, set them
#[test]
fn floodprot_prints_and_sets() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 1);
    assert_eq!(
        console_lines(&mut world, &progs, "floodprot"),
        [
            "Current floodprot settings: ",
            "After 4 msgs per 4 seconds, silence for 10 seconds"
        ]
    );
    let usage = [
        "Usage: floodprot <# of messages> <per # of seconds> <seconds to silence>",
        "Use floodprotmsg to set a custom message to say to the flooder.",
    ];
    assert_eq!(console_lines(&mut world, &progs, "floodprot 1 2"), usage);
    assert_eq!(
        console_lines(&mut world, &progs, "floodprot 1 0 2"),
        ["All values must be positive numbers"]
    );
    assert_eq!(
        console_lines(&mut world, &progs, "floodprot 11 1 1"),
        ["Can only track up to 10 messages."]
    );
    assert!(console_lines(&mut world, &progs, "floodprot 10 3 5").is_empty());
    let fp = &world.server.quakeworld.floodprot;
    assert_eq!((fp.messages, fp.per_second, fp.seconds_dead), (10, 3, 5));
    world.server.quakeworld.floodprot.messages = 0;
    let mut expected = vec!["No floodprots enabled."];
    expected.extend(usage);
    assert_eq!(console_lines(&mut world, &progs, "floodprot"), expected);
}

// spec QW-23.8: `floodprotmsg` alone prints the message; one argument sets it, cut to 254
// bytes; more prints the usage
#[test]
fn floodprotmsg_prints_and_sets() {
    let bytes = quake_world_progs();
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, 1);
    assert_eq!(
        console_lines(&mut world, &progs, "floodprotmsg"),
        ["Current msg: "]
    );
    assert!(console_lines(&mut world, &progs, "floodprotmsg \"be quiet\"").is_empty());
    assert_eq!(
        console_lines(&mut world, &progs, "floodprotmsg"),
        ["Current msg: be quiet"]
    );
    assert_eq!(
        console_lines(&mut world, &progs, "floodprotmsg a b"),
        ["Usage: floodprotmsg \"<message>\""]
    );
    let long = "x".repeat(300);
    drop(console_lines(
        &mut world,
        &progs,
        &format!("floodprotmsg {long}"),
    ));
    assert_eq!(world.server.quakeworld.floodprot.message.len(), FP_MSG_TEXT);
}

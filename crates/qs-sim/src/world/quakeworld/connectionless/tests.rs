// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use qc_builtins::info::InfoTable;
use qc_progs::{Game, Progs, ReadOptions};

use super::super::tests::{TIC, first, quake_world_progs, second, settled, sign_on};
use super::{Challenge, ChallengeRefusal, Challenges, MAX_CHALLENGES, NO_TIME};
use crate::World;
use crate::clients::connection::{Driver, NetAdr};
use crate::clients::{ClientSlot, Phase};
use crate::messages::{Redirect, RedirectTo};
use crate::physics::quakeworld::QuakeWorldServer;

/// An outside client's address: another machine's.
const OUTSIDE: NetAdr = NetAdr::new([10, 0, 0, 7], 27001);

/// `text` as an out-of-band packet.
fn oob(text: &str) -> Vec<u8> {
    let mut packet = vec![0xff; 4];
    packet.extend_from_slice(text.as_bytes());
    packet
}

/// The packets `text` sent out of band from `from` brings back to it, after a frame.
fn ask(world: &mut World, progs: &Progs<'_>, from: NetAdr, text: &str) -> Vec<Vec<u8>> {
    world.send_connectionless(from, oob(text));
    world.frame(progs, TIC).unwrap();
    world
        .take_connectionless(from)
        .into_iter()
        .map(|(sender, packet)| {
            assert_eq!(sender, NetAdr::SERVER);
            packet
        })
        .collect()
}

/// The lines the world printed on the host's console since the last call.
fn printed(world: &mut World) -> Vec<String> {
    world
        .take_console_output()
        .into_iter()
        .map(|line| String::from_utf8_lossy(&line).into_owned())
        .collect()
}

/// An out-of-band print of `text`, `A2C_PRINT` and its 0.
fn print_packet(text: &str) -> Vec<u8> {
    let mut packet = oob("n");
    packet.extend_from_slice(text.as_bytes());
    packet.push(0);
    packet
}

/// The challenge `from` is given, read from the server's answer.
fn challenge(world: &mut World, progs: &Progs<'_>, from: NetAdr) -> i32 {
    let replies = ask(world, progs, from, "getchallenge\n");
    assert_eq!(replies.len(), 1, "{replies:?}");
    let reply = &replies[0];
    let text = core::str::from_utf8(reply.strip_prefix(&oob("c")[..]).unwrap()).unwrap();
    text.parse().unwrap()
}

fn world(players: i32) -> (Vec<u8>, i32) {
    (quake_world_progs(), players)
}

// spec QW-21.2: `ping`, or `A2A_PING` alone or before a new line, is answered with `A2A_ACK`
// alone, with no header; `A2A_ACK` is printed; anything else is a bad packet, printed with its
// first line
#[test]
fn ping_ack_and_bad_packets() {
    let (bytes, players) = world(2);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, players);
    drop(printed(&mut world));
    for text in ["ping", "k", "k\n", "ping extra\nmore"] {
        assert_eq!(
            ask(&mut world, &progs, OUTSIDE, text),
            [vec![b'l']],
            "{text:?}"
        );
    }
    assert!(ask(&mut world, &progs, OUTSIDE, "l\n").is_empty());
    assert_eq!(printed(&mut world), ["A2A_ACK from 10.0.0.7:27001"]);
    assert!(ask(&mut world, &progs, OUTSIDE, "kk\nsecond").is_empty());
    assert_eq!(
        printed(&mut world),
        ["bad connectionless packet from 10.0.0.7:27001:", "kk"]
    );
}

// spec QW-21.2: a packet that is not out of band from no client the server knows is passed
// over, and the packets of a frame are read in the order they came
#[test]
fn a_sequenced_packet_from_nowhere_is_passed_over() {
    let (bytes, players) = world(2);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, players);
    drop(printed(&mut world));
    world.send_connectionless(OUTSIDE, vec![1, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    world.send_connectionless(OUTSIDE, oob("ping"));
    world.send_connectionless(OUTSIDE, oob("k"));
    world.frame(&progs, TIC).unwrap();
    assert_eq!(
        world.take_connectionless(OUTSIDE),
        [(NetAdr::SERVER, vec![b'l']), (NetAdr::SERVER, vec![b'l'])]
    );
    assert!(printed(&mut world).is_empty());
}

// spec QW-21.2: `MSG_ReadStringLine` stops at a 0, a new line or 2047 bytes
#[test]
fn the_string_line_stops_where_id_stops() {
    assert_eq!(super::read_string_line(&oob("ab\0cd")), b"ab");
    assert_eq!(super::read_string_line(&oob("ab\ncd")), b"ab");
    assert_eq!(super::read_string_line(&oob("")), b"");
    let long = "x".repeat(3000);
    assert_eq!(super::read_string_line(&oob(&long)).len(), 2047);
    assert_eq!(super::read_string_line(&[0xff, 0xff]), b"");
}

// spec QW-21.5: `getchallenge` is answered `S2C_CHALLENGE` and the number, the same for every
// port of one IP; another IP is given its own
#[test]
fn getchallenge_answers_one_challenge_per_ip() {
    let (bytes, players) = world(2);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, players);
    let mut rng = world.builtins.mock.engine().rng;
    // Each frame draws one first, "keep the random time dependent" (QW-5.1).
    let _frame = rng.next_rand();
    let high = rng.next_rand();
    let low = rng.next_rand();
    let expected = i32::try_from((high << 16) ^ low).unwrap();
    assert_eq!(challenge(&mut world, &progs, OUTSIDE), expected);
    assert_eq!(
        challenge(&mut world, &progs, OUTSIDE.with_port(9)),
        expected
    );
    let other = challenge(&mut world, &progs, NetAdr::new([10, 0, 0, 8], 1));
    let _frames = (rng.next_rand(), rng.next_rand());
    let high = rng.next_rand();
    let low = rng.next_rand();
    assert_eq!(other, i32::try_from((high << 16) ^ low).unwrap());
}

// spec QW-21.5: with no challenge for the IP, the oldest is replaced, the first of least time,
// and its time is `realtime` as an int
#[test]
fn the_oldest_challenge_is_replaced() {
    let mut challenges = Challenges::default();
    assert_eq!(challenges.0.len(), MAX_CHALLENGES);
    for (i, c) in challenges.0.iter_mut().enumerate() {
        *c = Challenge {
            adr: NetAdr::new([1, 2, 3, 4], 0),
            challenge: 7,
            time: i32::try_from(i).unwrap() + 10,
        };
    }
    challenges.0[600].time = 3;
    challenges.0[700].time = 3;
    assert_eq!(challenges.get(OUTSIDE, 12.9, || 99), 99);
    assert_eq!(
        challenges.0[600],
        Challenge {
            adr: OUTSIDE,
            challenge: 99,
            time: 12
        }
    );
    assert_eq!(challenges.0[700].adr, NetAdr::new([1, 2, 3, 4], 0));
    // The first of the IP is kept, whatever is made.
    assert_eq!(challenges.get(OUTSIDE.with_port(1), 50.0, || 5), 99);
    assert_eq!(challenges.check(OUTSIDE, 99), Ok(()));
    assert_eq!(challenges.check(OUTSIDE, 98), Err(ChallengeRefusal::Bad));
    let other = NetAdr::new([9, 9, 9, 9], 0);
    assert_eq!(challenges.check(other, 99), Err(ChallengeRefusal::Missing));
    // A time at `0x7fffffff` is never the oldest; with all of them there, the first is.
    let mut full = Challenges::default();
    for c in &mut full.0 {
        c.adr = NetAdr::new([1, 1, 1, 1], 0);
        c.time = NO_TIME;
    }
    assert_eq!(full.get(OUTSIDE, 1.0, || 4), 4);
    assert_eq!(full.0[0].adr, OUTSIDE);
}

/// `connect` from `from` with `qport`, the right challenge and `userinfo`.
fn connect_packet(
    world: &mut World,
    progs: &Progs<'_>,
    (from, qport): (NetAdr, u16),
    userinfo: &str,
) -> Vec<Vec<u8>> {
    let challenge = challenge(world, progs, from);
    ask(
        world,
        progs,
        from,
        &format!("connect 28 {qport} {challenge} \"{userinfo}\"\n"),
    )
}

// spec QW-21.6: a connect of another protocol is refused, printed on the console; one with no
// challenge or another challenge for the IP is refused
#[test]
fn connect_checks_the_version_and_the_challenge() {
    let (bytes, players) = world(2);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, players);
    drop(printed(&mut world));
    assert_eq!(
        ask(&mut world, &progs, OUTSIDE, "connect 27 5 0 \"\\name\\x\""),
        [oob("n\nServer is version 2.40.\n")]
    );
    assert_eq!(printed(&mut world), ["* rejected connect from version 27"]);
    assert_eq!(
        ask(&mut world, &progs, OUTSIDE, "connect 28 5 0 \"\\name\\x\""),
        [oob("n\nNo challenge for address.\n")]
    );
    let right = challenge(&mut world, &progs, OUTSIDE);
    let wrong = right.wrapping_add(1);
    assert_eq!(
        ask(
            &mut world,
            &progs,
            OUTSIDE,
            &format!("connect 28 5 {wrong} \"\\name\\x\"")
        ),
        [oob("n\nBad challenge.\n")]
    );
    assert!(
        !world
            .builtins
            .messages
            .clients
            .get(first())
            .unwrap()
            .is_in_use()
    );
}

// spec QW-21.6: a client let in is told `S2C_CONNECTION` and takes the first free slot, linked
// to its address and qport; a player's connect is printed with `developer` only, a
// spectator's always
#[test]
fn connect_takes_the_first_free_slot() {
    let (bytes, players) = world(3);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, players);
    drop(printed(&mut world));
    assert_eq!(
        connect_packet(&mut world, &progs, (OUTSIDE, 77), "\\name\\x"),
        [oob("j")]
    );
    let slot = world.builtins.messages.clients.get(first()).unwrap();
    let link = slot.quake_world().unwrap().connection.link().unwrap();
    assert_eq!((link.netchan.remote_address, link.qport), (OUTSIDE, 77));
    assert!(printed(&mut world).is_empty());
    let _ = world.builtins.mock.engine_mut().cvars.set("developer", "1");
    let other = NetAdr::new([10, 0, 0, 9], 1);
    assert_eq!(
        connect_packet(&mut world, &progs, (other, 1), "\\name\\y"),
        [oob("j")]
    );
    assert!(printed(&mut world).contains(&"Client y connected".to_owned()));
    let third = NetAdr::new([10, 0, 0, 10], 1);
    connect_packet(&mut world, &progs, (third, 1), "\\name\\z\\spectator\\1");
    assert!(printed(&mut world).contains(&"Spectator z connected".to_owned()));
}

// spec QW-21.6: a wrong password or spectator password is printed with the address and sent
// back; a full server prints `full connect` and sends `server is full`
#[test]
fn connect_refusals_are_printed_and_sent_back() {
    let (bytes, players) = world(2);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, players);
    let cvars = &mut world.builtins.mock.engine_mut().cvars;
    let _ = cvars.set("password", "pw");
    let _ = cvars.set("spectator_password", "sp");
    drop(printed(&mut world));
    assert_eq!(
        connect_packet(&mut world, &progs, (OUTSIDE, 1), "\\name\\x"),
        [oob("n\nserver requires a password\n\n")]
    );
    assert_eq!(printed(&mut world), ["10.0.0.7:27001:password failed"]);
    assert_eq!(
        connect_packet(&mut world, &progs, (OUTSIDE, 1), "\\name\\x\\spectator\\1"),
        [oob("n\nrequires a spectator password\n\n")]
    );
    assert_eq!(
        printed(&mut world),
        ["10.0.0.7:27001:spectator password failed"]
    );
    let _ = world
        .builtins
        .mock
        .engine_mut()
        .cvars
        .set("maxclients", "1");
    connect_packet(&mut world, &progs, (OUTSIDE, 1), "\\name\\x\\password\\pw");
    drop(printed(&mut world));
    let other = NetAdr::new([10, 0, 0, 9], 1);
    assert_eq!(
        connect_packet(&mut world, &progs, (other, 1), "\\name\\y\\password\\pw"),
        [oob("n\nserver is full\n\n")]
    );
    assert_eq!(printed(&mut world), ["10.0.0.9:1:full connect"]);
}

// spec QW-21.6: a client of the same IP and qport, or port, still connected is a dup connect,
// printed and not counted as a userid; once spawned it reconnects, the old slot dropped
#[test]
fn a_second_connect_is_a_dup_or_a_reconnect() {
    let (bytes, players) = world(2);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, players);
    connect_packet(&mut world, &progs, (OUTSIDE, 5), "\\name\\x");
    let userid = world.builtins.quakeworld.userid;
    drop(printed(&mut world));
    assert!(connect_packet(&mut world, &progs, (OUTSIDE.with_port(1), 5), "\\name\\x").is_empty());
    assert_eq!(printed(&mut world), ["10.0.0.7:1:dup connect"]);
    assert_eq!(world.builtins.quakeworld.userid, userid);
    world
        .builtins
        .messages
        .clients
        .get_mut(first())
        .and_then(ClientSlot::quake_world_mut)
        .unwrap()
        .connection
        .begin();
    assert_eq!(
        connect_packet(&mut world, &progs, (OUTSIDE, 6), "\\name\\x"),
        [oob("j")]
    );
    assert!(printed(&mut world).contains(&"10.0.0.7:27001:reconnect".to_owned()));
    let phase = |world: &World, id| {
        world
            .builtins
            .messages
            .clients
            .get(id)
            .and_then(ClientSlot::quake_world)
            .and_then(|state| state.connection.phase())
    };
    assert!(matches!(phase(&world, first()), Some(Phase::Zombie { .. })));
    assert_eq!(phase(&world, second()), Some(Phase::Connected));
}

// spec QW-21.4: `status` prints the serverinfo, then for each player connected or spawned its
// userid, frags, minutes, ping, name, skin and colours held to 0 to 13, back to the asker
#[test]
fn status_lists_the_players() {
    let (bytes, players) = world(2);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, players);
    sign_on(
        &mut world,
        &progs,
        first(),
        "\\name\\a\\skin\\base\\topcolor\\20\\bottomcolor\\-3",
    );
    sign_on(&mut world, &progs, second(), "\\name\\b\\spectator\\1");
    let replies = ask(&mut world, &progs, OUTSIDE, "status");
    assert_eq!(replies.len(), 1, "{replies:?}");
    let reply = &replies[0];
    let text = String::from_utf8_lossy(reply.strip_prefix(&oob("n")[..]).unwrap()).into_owned();
    let info = world
        .builtins
        .mock
        .engine()
        .cvars
        .info()
        .table(InfoTable::Server)
        .as_bytes()
        .to_vec();
    let lines: Vec<&str> = text.trim_end_matches('\0').lines().collect();
    assert_eq!(lines[0].as_bytes(), info);
    let userid = world
        .builtins
        .messages
        .clients
        .get(first())
        .and_then(ClientSlot::quake_world)
        .unwrap()
        .userid;
    let ping = world
        .builtins
        .messages
        .clients
        .get(first())
        .and_then(ClientSlot::quake_world)
        .and_then(|s| s.connection.link())
        .unwrap()
        .ping();
    assert_eq!(
        lines[1..],
        [format!("{userid} 0 0 {ping} \"a\" \"base\" 13 0")]
    );
}

// spec QW-21.7: `log` is `A2A_NACK` alone with no frag log file, or for the sequence the asker
// has; else `stdlog`, the last full buffer's sequence and text and its 0, with no header
#[test]
fn log_sends_the_last_full_buffer() {
    let (bytes, players) = world(2);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, players);
    assert_eq!(ask(&mut world, &progs, OUTSIDE, "log"), [vec![b'm']]);
    world.console("fraglogfile\n");
    world.execute_console(&progs);
    drop(printed(&mut world));
    assert_eq!(ask(&mut world, &progs, OUTSIDE, "log 0"), [vec![b'm']]);
    assert_eq!(
        ask(&mut world, &progs, OUTSIDE, "log"),
        [b"stdlog 0\n\0".to_vec()]
    );
    assert!(printed(&mut world).is_empty());
    let _ = world.builtins.mock.engine_mut().cvars.set("developer", "1");
    assert_eq!(ask(&mut world, &progs, OUTSIDE, "log 7").len(), 1);
    assert_eq!(printed(&mut world), ["sending log 0 to 10.0.0.7:27001"]);
}

// spec QW-21.9: `rcon` with no password set or the wrong one prints `Bad rcon from` and the
// packet, and sends back `Bad rcon_password.`; with it, the words after run on the server's
// console, printed back
#[test]
fn rcon_runs_a_command_with_the_password() {
    let (bytes, players) = world(2);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, players);
    drop(printed(&mut world));
    assert_eq!(
        ask(&mut world, &progs, OUTSIDE, "rcon x localinfo\n"),
        [print_packet("Bad rcon_password.\n")]
    );
    assert_eq!(
        printed(&mut world),
        ["Bad rcon from 10.0.0.7:27001:", "rcon x localinfo", ""]
    );
    let _ = world
        .builtins
        .mock
        .engine_mut()
        .cvars
        .set("rcon_password", "pw");
    assert_eq!(
        ask(&mut world, &progs, OUTSIDE, "rcon wrong localinfo"),
        [print_packet("Bad rcon_password.\n")]
    );
    drop(printed(&mut world));
    assert_eq!(
        ask(&mut world, &progs, OUTSIDE, "rcon pw localinfo k v"),
        [print_packet("")]
    );
    assert_eq!(
        printed(&mut world),
        ["Rcon from 10.0.0.7:27001:", "rcon pw localinfo k v"]
    );
    let replies = ask(&mut world, &progs, OUTSIDE, "rcon pw localinfo");
    assert_eq!(replies.len(), 1, "{replies:?}");
    let reply = &replies[0];
    let text = String::from_utf8_lossy(reply);
    assert!(text.contains("Local info settings:\n"), "{text}");
    assert!(text.contains('k'), "{text}");
}

// spec QW-21.3: under `RD_PACKET` the prints are gathered and sent as one `A2C_PRINT` with its
// 0, first when the next would pass 7999 bytes, and an empty one at the end when nothing was
// printed
#[test]
fn a_packet_redirect_sends_what_fits() {
    let mut server = QuakeWorldServer {
        redirect: Some(Redirect::begin(RedirectTo::Packet(OUTSIDE))),
        ..QuakeWorldServer::default()
    };
    let big = vec![b'a'; 7990];
    assert!(server.print_to_packet(&big));
    assert!(server.print_to_packet(b"123456789"));
    assert!(server.out_of_band.is_empty());
    assert!(server.print_to_packet(b"x\0ignored"));
    assert_eq!(server.out_of_band.len(), 1);
    let sent = &server.out_of_band[0];
    assert_eq!((sent.from, sent.to), (NetAdr::SERVER, OUTSIDE));
    assert_eq!(sent.data.len(), 4 + 1 + 7999 + 1);
    server.end_packet_redirect();
    assert_eq!(server.out_of_band[1].data, print_packet("x"));
    assert!(server.redirect.is_none());
    assert!(!server.print_to_packet(b"y"));
    server.redirect = Some(Redirect::begin(RedirectTo::Packet(OUTSIDE)));
    server.end_packet_redirect();
    assert_eq!(server.out_of_band[2].data, print_packet(""));
}

// spec QW-21.17: the world's own client of slot n connects from `127.0.0.1:27001 + n` with
// qport `1000 + n`, asking for a challenge first, and keeps the challenge; told to by a route's
// schedule it writes no `new`, which the schedule sends, and connected by the host it does
// spec QW-21.6: the server puts it in the first free slot, whichever client it is
#[test]
fn the_worlds_own_client_connects_through_the_handshake() {
    let (bytes, players) = world(2);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, players);
    world.client_command(second(), "connect \"\\name\\x\"");
    world.frame(&progs, TIC).unwrap();
    let asked = world.builtins.messages.clients.get(second()).unwrap();
    assert!(asked.challenge.is_some());
    assert!(!asked.is_in_use());
    let slot = world.builtins.messages.clients.get(first()).unwrap();
    let link = slot.quake_world().unwrap().connection.link().unwrap();
    assert_eq!(
        (link.netchan.remote_address, link.qport),
        NetAdr::local_client(1)
    );
    assert!(slot.commands.is_empty(), "the schedule sends its own new");
    assert!(
        world
            .take_connectionless(NetAdr::local_client(1).0)
            .is_empty()
    );
    let mut world = settled(&progs, players);
    let id = world.connect(&progs).unwrap().unwrap();
    let slot = world.builtins.messages.clients.get(id).unwrap();
    assert_eq!(
        slot.commands,
        [b"new".to_vec()],
        "the host's client writes new"
    );
}

/// Sets the server's or the clients' setting `name` to `value`.
fn set(world: &mut World, name: &str, value: &str) {
    let _ = world.builtins.mock.engine_mut().cvars.set(name, value);
}

/// The packets sent to local client `n`'s address since the last call, with their senders.
fn to_local(world: &mut World, n: u16) -> Vec<(NetAdr, Vec<u8>)> {
    world.take_connectionless(NetAdr::local_client(n).0)
}

// spec QW-21.14: `rcon` sends the header, `rcon `, the password, a space and each word and a
// space, with its 0, to the server while its client is connected, which answers its address
// spec QW-21.14: an empty password is sent
#[test]
fn rcon_goes_to_the_server_from_the_client() {
    let (bytes, players) = world(2);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, players);
    world.connect(&progs).unwrap();
    drop(to_local(&mut world, 0));
    world.console("rcon localinfo k\n");
    world.frame(&progs, TIC).unwrap();
    world.frame(&progs, TIC).unwrap();
    assert!(
        printed(&mut world).contains(&"Bad rcon from 127.0.0.1:27001:".to_owned()),
        "the server read it"
    );
    assert_eq!(
        to_local(&mut world, 0),
        [(NetAdr::SERVER, print_packet("Bad rcon_password.\n"))]
    );
    set(&mut world, "rcon_password", "pw");
    world.console("rcon localinfo k v\n");
    world.frame(&progs, TIC).unwrap();
    world.frame(&progs, TIC).unwrap();
    assert!(printed(&mut world).contains(&"rcon pw localinfo k v ".to_owned()));
    assert_eq!(
        to_local(&mut world, 0),
        [(NetAdr::SERVER, print_packet(""))]
    );
}

// spec QW-21.14, NET-7.12: `rcon` from a local player's own console sends the password that console
// set, over the host's
#[test]
fn rcon_sends_the_consoles_own_password() {
    let (bytes, players) = world(2);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, players);
    world.connect(&progs).unwrap();
    set(&mut world, "rcon_password", "hosts");
    drop(printed(&mut world));
    world.execute_console_as(&progs, first(), "rcon_password own; rcon status");
    world.frame(&progs, TIC).unwrap();
    world.frame(&progs, TIC).unwrap();
    let lines = printed(&mut world);
    assert!(lines.contains(&"rcon own status ".to_owned()), "{lines:?}");
}

// spec QW-21.14: a client not connected sends `rcon` to `rcon_address`, and with none set says
// so; a host name it cannot read sends nothing
#[test]
fn rcon_without_a_connection_needs_an_address() {
    let (bytes, players) = world(2);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, players);
    drop(printed(&mut world));
    world.console("rcon status\n");
    world.frame(&progs, TIC).unwrap();
    assert_eq!(
        printed(&mut world),
        [
            "You must either be connected,",
            "or set the 'rcon_address' cvar",
            "to issue rcon commands"
        ]
    );
    set(&mut world, "rcon_address", "server.example");
    world.console("rcon status\n");
    world.frame(&progs, TIC).unwrap();
    world.frame(&progs, TIC).unwrap();
    assert!(printed(&mut world).is_empty());
    set(&mut world, "rcon_address", "127.0.0.1:27500");
    world.console("rcon status\n");
    world.frame(&progs, TIC).unwrap();
    world.frame(&progs, TIC).unwrap();
    assert_eq!(
        printed(&mut world),
        ["Bad rcon from 127.0.0.1:27001:", "rcon  status "]
    );
}

// spec QW-21.14: `packet` needs exactly a destination and contents, an address it can read, and
// sends the contents with each backslash-n a new line and no 0
#[test]
fn packet_sends_its_contents_out_of_band() {
    let (bytes, players) = world(2);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, players);
    drop(printed(&mut world));
    world.console("packet 127.0.0.1:27500\n");
    world.console("packet nowhere ping\n");
    world.frame(&progs, TIC).unwrap();
    assert_eq!(
        printed(&mut world),
        ["packet <destination> <contents>", "Bad address"]
    );
    world.console("packet 127.0.0.1:27500 \"kk\\nx\"\n");
    world.frame(&progs, TIC).unwrap();
    world.frame(&progs, TIC).unwrap();
    assert_eq!(
        printed(&mut world),
        ["bad connectionless packet from 127.0.0.1:27001:", "kk"]
    );
    world.console("packet 127.0.0.1:27500 ping\n");
    world.frame(&progs, TIC).unwrap();
    world.frame(&progs, TIC).unwrap();
    assert_eq!(to_local(&mut world, 0), [(NetAdr::SERVER, vec![b'l'])]);
}

// spec QW-21.14: a packet to a local client's address reaches it with the sender's address; one
// to any other address reaches no one
#[test]
fn datagrams_reach_the_server_and_local_clients_only() {
    let (bytes, players) = world(2);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, players);
    let (from, _) = NetAdr::local_client(0);
    let (to, _) = NetAdr::local_client(1);
    world.send_datagram(from, to, oob("n"));
    world.send_datagram(from, OUTSIDE, oob("n"));
    world.send_datagram(from, NetAdr::local_client(2).0, oob("n"));
    assert_eq!(to_local(&mut world, 1), [(from, oob("n"))]);
    assert!(world.builtins.quakeworld.out_of_band.is_empty());
    world.send_datagram(from, NetAdr::SERVER, oob("ping"));
    world.read_out_of_band(&progs).unwrap();
    assert_eq!(to_local(&mut world, 0), [(NetAdr::SERVER, vec![b'l'])]);
}

// spec QW-21.16: a client that connected with a `connect` packet drives its own link, and the
// server's `new` is its to send
#[test]
fn a_packet_connect_drives_its_own_link() {
    let (bytes, players) = world(2);
    let progs = Progs::read_with(&bytes, ReadOptions::of(Game::QuakeWorld)).unwrap();
    let mut world = settled(&progs, players);
    let (from, qport) = NetAdr::local_client(0);
    let number = challenge(&mut world, &progs, from);
    let connect = format!("connect 28 {qport} {number} \"\\name\\x\"\n");
    assert_eq!(
        ask(&mut world, &progs, from, &connect),
        [oob("j")],
        "S2C_CONNECTION"
    );
    let link = world
        .builtins
        .messages
        .clients
        .get(first())
        .unwrap()
        .quake_world()
        .unwrap()
        .connection
        .link()
        .unwrap();
    assert!(matches!(link.driver, Driver::Outside { .. }));
}

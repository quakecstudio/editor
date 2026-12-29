// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use qc_builtins::info::{InfoString, MAX_INFO_STRING};
use qs_sim::protocol::quakeworld::{
    A2A_ACK, A2A_PING, A2C_CLIENT_COMMAND, A2C_PRINT, CLC_STRINGCMD, OUT_OF_BAND, S2C_CHALLENGE,
    S2C_CONNECTION,
};
use qs_sim::quakeworld_client::NetAdr;

use super::super::Stage;
use crate::client::{Client, Event, MissionPacks};
use crate::models::{ModelInfo, Models, Random};

/// Another machine's address.
const REMOTE: NetAdr = NetAdr::new([10, 0, 0, 7], 27500);

/// No model loads; the tests read none.
struct NoModels;

impl Models for NoModels {
    fn describe(&mut self, _: &str) -> Option<ModelInfo> {
        None
    }

    fn load(&mut self, _name: &str) -> Option<Vec<u8>> {
        None
    }
}

/// `rand ()` always 0.
struct NoRand;

impl Random for NoRand {
    fn rand(&mut self) -> i32 {
        0
    }
}

/// `data` after the out-of-band header.
fn oob(data: &[u8]) -> Vec<u8> {
    let mut packet = OUT_OF_BAND.to_vec();
    packet.extend_from_slice(data);
    packet
}

/// The text of every print among `events`, run together.
fn printed(events: &[Event]) -> String {
    let mut text = Vec::new();
    for event in events {
        if let Event::Print(line) = event {
            text.extend_from_slice(line);
        }
    }
    String::from_utf8_lossy(&text).into_owned()
}

/// A client that has connected to nothing yet, disconnected.
fn disconnected() -> Client {
    let mut client = Client::quake_world(MissionPacks::Standard, 0, 1000);
    client.qw_mut().unwrap().connection.stage = Stage::Disconnected;
    client
}

/// A client that began connecting to the server with the name `one`, and what it printed.
fn connecting() -> (Client, Vec<Event>) {
    let mut client = Client::quake_world(MissionPacks::Standard, 0, 1000);
    let userinfo = InfoString::of(b"\\name\\one", MAX_INFO_STRING);
    let events = client
        .begin_server_connect(NetAdr::SERVER, userinfo)
        .unwrap();
    (client, events)
}

/// A client connected to the server.
fn connected() -> Client {
    let (mut client, _) = connecting();
    drop(client.connectionless_packet(NetAdr::SERVER, &oob(&[S2C_CONNECTION])));
    drop(client.take_sent_out_of_band());
    client
}

/// One frame of `seconds` on the client's clock reading `packets`.
fn frame(client: &mut Client, seconds: f64, packets: &[Vec<u8>]) -> Vec<Event> {
    client.qw_mut().unwrap().connection.realtime += seconds;
    client
        .frame(0.0, packets, &mut NoModels, &mut NoRand)
        .unwrap()
}

// spec QW-21.11: `CL_BeginServerConnect` asks for a challenge at once, printing `Connecting to
// %s...`; while disconnected each frame asks again only once five seconds have passed
#[test]
fn connecting_asks_for_a_challenge_every_five_seconds() {
    let (mut client, events) = connecting();
    assert_eq!(printed(&events), "Connecting to 127.0.0.1:27500...\n");
    assert_eq!(
        client.take_sent_out_of_band(),
        [(NetAdr::SERVER, oob(b"getchallenge\n"))]
    );
    let events = frame(&mut client, 4.9, &[]);
    assert_eq!(printed(&events), "");
    assert!(client.take_sent_out_of_band().is_empty());
    assert!(client.take_sent_packets().is_empty(), "no CL_SendCmd");
    let events = frame(&mut client, 0.2, &[]);
    assert_eq!(printed(&events), "Connecting to 127.0.0.1:27500...\n");
    assert_eq!(client.take_sent_out_of_band().len(), 1);
}

// spec QW-21.11: a client not connecting, `connect_time` -1, asks for nothing
#[test]
fn a_client_not_connecting_asks_for_nothing() {
    let mut client = disconnected();
    assert_eq!(printed(&frame(&mut client, 10.0, &[])), "");
    assert!(client.take_sent_out_of_band().is_empty());
}

// spec QW-21.10: a challenge is printed and kept, and answered with the connect packet
// spec QW-21.11: the connect packet carries the protocol, the qport, the challenge and the
// userinfo with `*ip` the server's address, and starts the five seconds again
#[test]
fn a_challenge_is_answered_with_the_connect_packet() {
    let (mut client, _) = connecting();
    drop(client.take_sent_out_of_band());
    let mut challenge = vec![S2C_CHALLENGE];
    challenge.extend_from_slice(b"-42\0");
    let events = client.connectionless_packet(NetAdr::SERVER, &oob(&challenge));
    assert_eq!(printed(&events), "127.0.0.1:27500: challenge\n");
    assert_eq!(
        client.take_sent_out_of_band(),
        [(
            NetAdr::SERVER,
            oob(b"connect 28 1000 -42 \"\\name\\one\\*ip\\127.0.0.1:27500\"\n")
        )]
    );
    assert_eq!(printed(&frame(&mut client, 4.9, &[])), "");
}

// spec QW-21.10: `S2C_CONNECTION` sets the link up, writes `new` on it and connects the client;
// a second is a dup and ignored
// spec QW-21.11: a connected client neither asks again nor sends a connect packet
#[test]
fn a_connection_writes_new_on_the_link() {
    let (mut client, _) = connecting();
    drop(client.take_sent_out_of_band());
    let events = client.connectionless_packet(NetAdr::SERVER, &oob(&[S2C_CONNECTION]));
    assert_eq!(
        printed(&events),
        "127.0.0.1:27500: connection\nConnected.\n"
    );
    assert_eq!(client.qw_mut().unwrap().connection.stage, Stage::Connected);
    drop(frame(&mut client, 10.0, &[]));
    assert!(client.take_sent_out_of_band().is_empty());
    let sent = client.take_sent_packets();
    let mut new = vec![CLC_STRINGCMD];
    new.extend_from_slice(b"new\0");
    assert!(sent[0].windows(new.len()).any(|w| w == new), "{sent:?}");
    let events = client.connectionless_packet(NetAdr::SERVER, &oob(&[S2C_CONNECTION]));
    assert_eq!(
        printed(&events),
        "127.0.0.1:27500: connection\nDup connect received.  Ignored.\n"
    );
    let events = client.connectionless_packet(NetAdr::SERVER, &oob(b"c7\0"));
    assert_eq!(printed(&events), "127.0.0.1:27500: challenge\n");
    assert!(client.take_sent_out_of_band().is_empty());
}

// spec QW-21.10: a print is printed after its sender; a ping is answered with the header,
// `A2A_ACK` and a 0; any other byte, or none, is unknown
#[test]
fn prints_pings_and_the_unknown() {
    let mut client = disconnected();
    let mut print = vec![A2C_PRINT];
    print.extend_from_slice(b"hello\n\0");
    let events = client.connectionless_packet(REMOTE, &oob(&print));
    assert_eq!(printed(&events), "10.0.0.7:27500: print\nhello\n");
    let events = client.connectionless_packet(REMOTE, &oob(&[A2A_PING]));
    assert_eq!(printed(&events), "10.0.0.7:27500: ping\n");
    assert_eq!(
        client.take_sent_out_of_band(),
        [(REMOTE, oob(&[A2A_ACK, 0]))]
    );
    let events = client.connectionless_packet(REMOTE, &oob(b"z"));
    assert_eq!(printed(&events), "10.0.0.7:27500: unknown:  z\n");
    let events = client.connectionless_packet(REMOTE, &oob(b""));
    assert_eq!(events[1], Event::Print(b"unknown:  \xff\n".to_vec()));
}

/// A client command packet of `command` and `localid`.
fn command(command: &str, localid: &str) -> Vec<u8> {
    let mut data = vec![A2C_CLIENT_COMMAND];
    data.extend_from_slice(command.as_bytes());
    data.push(0);
    data.extend_from_slice(localid.as_bytes());
    data.push(0);
    oob(&data)
}

// spec QW-21.10: a client command from another machine is ignored; from this one it runs
// before the client connects, and once a command runs the next needs the `localid`
#[test]
fn a_client_command_from_this_machine_runs_once_without_a_localid() {
    let mut client = disconnected();
    let events = client.connectionless_packet(REMOTE, &command("say hi\n", ""));
    assert_eq!(
        printed(&events),
        "10.0.0.7:27500: client command\nCommand packet from remote host.  Ignored.\n"
    );
    let events = client.connectionless_packet(NetAdr::SERVER, &command("say hi\n", ""));
    assert!(events.contains(&Event::StuffText(b"say hi\n".to_vec())));
    let events = client.connectionless_packet(NetAdr::SERVER, &command("say again\n", ""));
    assert!(printed(&events).contains("but no localid has been set.  You may need to upgrade"));
    assert!(!events.iter().any(|e| matches!(e, Event::StuffText(_))));
}

// spec QW-21.10: once connected a client command needs the `localid`, its id trimmed of C white
// space; a wrong one is refused and clears the `localid`
#[test]
fn a_connected_client_needs_its_localid() {
    let mut client = connected();
    let events = client.connectionless_packet(NetAdr::SERVER, &command("echo x\n", "7"));
    assert_eq!(
        printed(&events),
        "127.0.0.1:27500: client command\n===========================\nCommand packet \
         received from local host, but no localid has been set.  You may need to upgrade your \
         server browser.\n===========================\n"
    );
    client.set_local_id(b"7");
    let events = client.connectionless_packet(NetAdr::SERVER, &command("echo x\n", "8"));
    assert_eq!(
        printed(&events),
        "127.0.0.1:27500: client command\n===========================\nInvalid localid on \
         command packet received from local host. \n|8| != |7|\nYou may need to reload your \
         server browser and QuakeWorld.\n===========================\n"
    );
    assert!(events.contains(&Event::StuffText(b"localid \"\"\n".to_vec())));
    let events = client.connectionless_packet(NetAdr::SERVER, &command("echo x\n", " \t7\x0b\n"));
    assert!(events.contains(&Event::StuffText(b"echo x\n".to_vec())));
}

// spec QW-21.10: a client command's text is cut at 2047 bytes
#[test]
fn a_client_command_is_at_most_2047_bytes() {
    let mut client = disconnected();
    let long = "x".repeat(3000);
    let events = client.connectionless_packet(NetAdr::SERVER, &command(&long, ""));
    let ran = events.iter().find_map(|e| match e {
        Event::StuffText(text) => Some(text.len()),
        _ => None,
    });
    assert_eq!(ran, Some(2047));
}

// spec QW-21.12: a packet shorter than 8 bytes is a runt, printed and passed over; a packet out
// of band on the link is read as one
#[test]
fn runts_are_passed_over() {
    let mut client = connected();
    let events = frame(&mut client, 0.0, &[vec![1, 0, 0, 0, 0, 0, 0]]);
    assert_eq!(printed(&events), "127.0.0.1:27500: Runt packet\n");
    let mut print = vec![A2C_PRINT];
    print.extend_from_slice(b"x\0");
    let events = frame(&mut client, 0.0, &[oob(&print)]);
    assert_eq!(printed(&events), "127.0.0.1:27500: print\nx");
}

// spec QW-21.12: a client that accepts nothing for longer than `cl_timeout` times out and
// disconnects; a packet its link accepts starts the time again
// spec QW-21.13: `CL_Disconnect` sends `drop` three times and stops every sound
#[test]
fn a_silent_server_times_the_client_out() {
    let mut client = connected();
    assert_eq!(printed(&frame(&mut client, 59.0, &[])), "");
    drop(client.take_sent_packets());
    let mut packet = 1_u32.to_le_bytes().to_vec();
    packet.extend_from_slice(&0_u32.to_le_bytes());
    assert_eq!(printed(&frame(&mut client, 0.0, &[packet])), "");
    assert_eq!(printed(&frame(&mut client, 60.0, &[])), "");
    drop(client.take_sent_packets());
    let events = frame(&mut client, 0.5, &[]);
    assert_eq!(printed(&events), "\nServer connection timed out.\n");
    assert!(events.contains(&Event::StopAllSounds));
    assert_eq!(
        client.qw_mut().unwrap().connection.stage,
        Stage::Disconnected
    );
    let mut drop_cmd = vec![CLC_STRINGCMD];
    drop_cmd.extend_from_slice(b"drop\0");
    let sent = client.take_sent_packets();
    assert_eq!(sent.len(), 3);
    assert!(sent.iter().all(|p| p.ends_with(&drop_cmd)), "{sent:?}");
    // Disconnected, it neither times out again nor asks to connect.
    assert_eq!(printed(&frame(&mut client, 100.0, &[])), "");
    assert!(client.take_sent_out_of_band().is_empty());
}

// spec QW-21.12: `cl_timeout` is a setting
#[test]
fn the_timeout_is_cl_timeout() {
    let mut client = connected();
    let settings = crate::QuakeWorldSettings {
        timeout: 5.0,
        ..crate::QuakeWorldSettings::default()
    };
    let _due = client.quakeworld_frame_due(0.0, settings);
    let events = frame(&mut client, 5.5, &[]);
    assert_eq!(printed(&events), "\nServer connection timed out.\n");
}

// spec QW-22.6: `reconnect` stops every sound; connected, it prints `reconnecting...` and writes
// `new`; in any other state it disconnects and connects to its server again
#[test]
fn reconnect_connects_again_unless_connected() {
    let mut client = connected();
    client.qw_mut().unwrap().connection.stage = Stage::Connected;
    let mut events = Vec::new();
    client.reconnect_quake_world(&mut events);
    assert_eq!(events[0], Event::StopAllSounds);
    assert_eq!(printed(&events), "reconnecting...\n");
    assert!(client.take_sent_out_of_band().is_empty());
    client.qw_mut().unwrap().connection.stage = Stage::Active;
    drop(client.take_sent_packets());
    let mut events = Vec::new();
    client.reconnect_quake_world(&mut events);
    assert_eq!(printed(&events), "Connecting to 127.0.0.1:27500...\n");
    assert_eq!(
        client.qw_mut().unwrap().connection.stage,
        Stage::Disconnected
    );
    assert_eq!(client.take_sent_packets().len(), 3, "drop, three times");
    assert_eq!(
        client.take_sent_out_of_band(),
        [(NetAdr::SERVER, oob(b"getchallenge\n"))]
    );
}

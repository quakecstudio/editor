// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use super::{MAX_MSGLEN, Msg, Netchan, OnOverflow, Show, Shown, Side, SizeBuf, SizeError};
use crate::clients::connection::NetAdr;

const CLIENT: Side = Side::Client { qport: 0x1234 };

/// The header's first word, the sequence and the reliable flag.
fn sequence(packet: &[u8]) -> (u32, bool) {
    let word = u32::from_le_bytes(packet[..4].try_into().unwrap());
    (word & !(1 << 31), word & (1 << 31) != 0)
}

/// One side's packet with `data` after any reliable message, and what the other reads of it.
fn send(from: &mut Netchan, to: &mut Netchan, data: &[u8]) -> (Vec<u8>, Option<Vec<u8>>) {
    let packet = from.transmit(data, 0.0, Shown::default()).unwrap();
    let read = to
        .process(&packet, 0.0, Shown::default())
        .map(<[u8]>::to_vec);
    (packet, read)
}

/// The server's answer, its sequence the client's last as `SV_ExecuteClientMessage` sets it.
fn reply(server: &mut Netchan, client: &mut Netchan, data: &[u8]) -> (Vec<u8>, Option<Vec<u8>>) {
    server.outgoing_sequence = server.incoming_sequence;
    send(server, client, data)
}

fn pair() -> (Netchan, Netchan) {
    (
        Netchan::setup(CLIENT, NetAdr::SERVER, 0.0),
        Netchan::setup(Side::Server, NetAdr::default(), 0.0),
    )
}

// spec QW-12.2: a packet whose sequence is not past the last one read is discarded, so a new
// channel's first packet, sequence 0, is never read
#[test]
fn the_first_packet_is_dropped() {
    let (mut client, mut server) = pair();
    client.message.write(b"\x04new\0").unwrap();
    let (first, read) = send(&mut client, &mut server, b"m");
    assert_eq!(sequence(&first), (0, true));
    assert_eq!(read, None);
    let (second, read) = send(&mut client, &mut server, b"m");
    assert_eq!(sequence(&second), (1, false), "not yet known to be lost");
    assert_eq!(read.unwrap(), b"m");
}

// spec QW-12.3: a client's packet carries its qport after the header, which the server reads
// past; the server's has none
#[test]
fn a_clients_header_carries_its_qport() {
    let (mut client, mut server) = pair();
    let (packet, _) = send(&mut client, &mut server, b"x");
    assert_eq!(packet[8..10], 0x1234_u16.to_le_bytes());
    assert_eq!(packet.len(), 8 + 2 + 1);
    let (_, read) = send(&mut client, &mut server, b"y");
    assert_eq!(read.unwrap(), b"y");
    let (packet, read) = reply(&mut server, &mut client, b"z");
    assert_eq!(packet.len(), 8 + 1);
    assert_eq!(read.unwrap(), b"z");
}

// spec QW-12.2: `net_drop` counts the packets missed before the one read
#[test]
fn net_drop_counts_the_packets_missed() {
    let (mut client, mut server) = pair();
    let _ = send(&mut client, &mut server, b"");
    let _ = send(&mut client, &mut server, b"");
    assert_eq!(server.drop, 0);
    let _lost = client.transmit(b"", 0.0, Shown::default()).unwrap();
    let _lost = client.transmit(b"", 0.0, Shown::default()).unwrap();
    let (_, read) = send(&mut client, &mut server, b"");
    assert!(read.is_some());
    assert_eq!(server.drop, 2);
}

// spec QW-12.2: a packet shorter than its header is not read
#[test]
fn a_short_packet_is_not_read() {
    let mut server = Netchan::setup(Side::Server, NetAdr::default(), 0.0);
    assert_eq!(
        server.process(&[1, 0, 0, 0, 0, 0, 0, 0, 0], 0.0, Shown::default()),
        None
    );
    assert_eq!(server.process(&[1, 0, 0], 0.0, Shown::default()), None);
}

// spec QW-12.3: a reliable message the other side has not acknowledged by the time it
// acknowledges a later packet is sent again
#[test]
fn a_lost_reliable_message_is_resent() {
    let (mut client, mut server) = pair();
    client.message.write(b"\x04new\0").unwrap();
    // Sequence 0 carries `new` and is dropped; 1 is read.
    let _ = send(&mut client, &mut server, b"");
    let _ = send(&mut client, &mut server, b"");
    // The server answers twice; the client learns of its own 1 only from the second answer.
    let (_, read) = reply(&mut server, &mut client, b"");
    assert!(read.is_some());
    let (third, _) = send(&mut client, &mut server, b"");
    assert_eq!(
        sequence(&third),
        (2, false),
        "1 was sent after the reliable message"
    );
    let _ = reply(&mut server, &mut client, b"");
    let (fourth, read) = send(&mut client, &mut server, b"m");
    assert_eq!(sequence(&fourth), (3, true));
    assert_eq!(read.unwrap(), b"\x04new\0m");
}

// spec QW-12.2: an acknowledged reliable message frees the buffer, and the message written
// since goes out with the next packet
// spec QW-12.3: a packet is its 8-byte header, the reliable message, then the unreliable part
#[test]
fn an_acknowledged_message_makes_way_for_the_next() {
    let (mut client, mut server) = pair();
    // The client's sequence 0 is dropped; 1 is read.
    let _ = send(&mut client, &mut server, b"");
    let _ = send(&mut client, &mut server, b"");
    server.message.write(&[7; 100]).unwrap();
    let (packet, read) = reply(&mut server, &mut client, &[9; 20]);
    assert_eq!(packet.len(), 8 + 100 + 20);
    assert_eq!(read.unwrap()[..100], [7; 100]);
    server.message.write(&[8; 30]).unwrap();
    let (packet, _) = reply(&mut server, &mut client, b"");
    assert!(
        !sequence(&packet).1,
        "the first waits for its acknowledgement"
    );
    assert!(!server.can_reliable(0.0));
    let _ = send(&mut client, &mut server, b"");
    assert!(server.cleartime > 0.0);
    server.cleartime = 0.0;
    assert!(server.can_reliable(0.0));
    let (packet, read) = reply(&mut server, &mut client, b"");
    assert!(sequence(&packet).1);
    assert_eq!(read.unwrap(), [8; 30]);
}

// spec QW-12.3: the unreliable part goes only when it fits after the reliable message
#[test]
fn the_unreliable_part_goes_when_it_fits() {
    let mut chan = Netchan::setup(Side::Server, NetAdr::default(), 0.0);
    chan.message.write(&[0; MAX_MSGLEN - 10]).unwrap();
    let packet = chan.transmit(&[1; 10], 0.0, Shown::default()).unwrap();
    assert_eq!(packet.len(), 8 + MAX_MSGLEN - 10 + 10);
    let mut chan = Netchan::setup(Side::Server, NetAdr::default(), 0.0);
    chan.message.write(&[0; MAX_MSGLEN - 10]).unwrap();
    let packet = chan.transmit(&[1; 11], 0.0, Shown::default()).unwrap();
    assert_eq!(packet.len(), 8 + MAX_MSGLEN - 10);
}

// spec QW-12.3: an overflowed message sends nothing
#[test]
fn an_overflowed_message_sends_nothing() {
    let mut chan = Netchan::setup(Side::Server, NetAdr::default(), 0.0);
    chan.message.write(&[0; MAX_MSGLEN]).unwrap();
    chan.message.write(&[0]).unwrap();
    assert!(chan.message.overflowed());
    assert_eq!(chan.transmit(b"", 0.0, Shown::default()), None);
}

// spec QW-12.3: each packet takes its size times the rate from the clock, from the time it is
// sent when the choke is clear and after the last packet's otherwise
// spec QW-12.4: a packet may go while what is sent ends less than 200 bytes' time ahead
#[test]
fn the_choke_counts_each_packets_size() {
    let mut chan = Netchan::setup(Side::Server, NetAdr::default(), 0.0);
    chan.rate = 0.5;
    let _ = chan.transmit(&[0, 0], 10.0, Shown::default()).unwrap();
    assert_eq!(chan.cleartime, 15.0);
    let _ = chan.transmit(&[0, 0], 12.0, Shown::default()).unwrap();
    assert_eq!(chan.cleartime, 20.0);
    chan.rate = 0.01;
    assert!(chan.can_packet(18.01));
    assert!(!chan.can_packet(18.0));
}

// spec QW-12.5: a write past a buffer that may overflow empties it and marks it, and one
// longer than the buffer fails; a buffer that may not overflow fails when full; clearing
// empties it and lifts the mark
#[test]
fn a_size_buffer_writes_as_sz_getspace() {
    let mut buf = SizeBuf::new(10, OnOverflow::Clear);
    buf.write(&[1; 8]).unwrap();
    buf.write(Msg::default().string(b"a").bytes()).unwrap();
    assert_eq!(buf.data(), [1, 1, 1, 1, 1, 1, 1, 1, b'a', 0]);
    buf.write(&[2; 3]).unwrap();
    assert_eq!((buf.data(), buf.overflowed()), (&[2, 2, 2][..], true));
    assert_eq!(buf.write(&[0; 11]), Err(SizeError::Larger));
    buf.clear();
    assert_eq!((buf.len(), buf.overflowed()), (0, false));
    let mut strict = SizeBuf::new(10, OnOverflow::Fail);
    strict.write(&[0; 10]).unwrap();
    assert_eq!(strict.write(&[0]), Err(SizeError::Full));
    assert_eq!(strict.len(), 10);
    assert_eq!(strict.max(), 10);
}

// spec QW-12.8: `MSG_Write*` writes little-endian: a char, byte, short and long truncated to
// their size, a float's bits, a string with its NUL, a coordinate as eighths in a short and
// an angle as 256ths of a turn in a byte, `(int)(f*256/360) & 255`
#[test]
fn msg_writes_as_quakeworlds_msg_write() {
    let msg = Msg::of(9)
        .byte(0x1ff)
        .short(-2)
        .long(0x0102_0304)
        .float(1.5)
        .string(b"hi")
        .coord(-1.0)
        .coord(10.06)
        .angle(90.0)
        .angle(-90.0);
    let mut expected = vec![9, 0xff, 0xfe, 0xff, 4, 3, 2, 1];
    expected.extend_from_slice(&1.5_f32.to_le_bytes());
    expected.extend_from_slice(b"hi\0");
    expected.extend_from_slice(&(-8_i16).to_le_bytes());
    expected.extend_from_slice(&80_i16.to_le_bytes());
    expected.extend_from_slice(&[64, 192]);
    assert_eq!(msg.bytes(), expected);
    assert_eq!(msg.len(), expected.len());
    assert_eq!(Msg::default().raw(b"ab").into_bytes(), b"ab");
}

const SHOW_ALL: Shown = Shown {
    packets: Show::On,
    drops: Show::On,
};

/// A client and a server whose channels name each other's address.
fn addressed() -> (Netchan, Netchan) {
    let client_at = NetAdr::local_client(0).0;
    (
        Netchan::setup(CLIENT, NetAdr::SERVER, 1.0),
        Netchan::setup(Side::Server, client_at, 1.0),
    )
}

// spec QW-12.9: `Netchan_Setup` sets `last_received` to the time, and each packet read moves
// it on, counts it and rolls the time between packets into `frame_rate`
#[test]
fn a_packet_read_moves_the_statistics_on() {
    let (mut client, mut server) = addressed();
    assert_eq!(server.last_received(), 1.0);
    let _first = client.transmit(b"", 1.0, Shown::default()).unwrap();
    let packet = client.transmit(b"x", 1.0, Shown::default()).unwrap();
    assert!(server.process(&packet, 3.0, Shown::default()).is_some());
    assert_eq!(server.last_received(), 3.0);
    assert_eq!(server.good_count, 1);
    // `frame_rate*0.99 + (3 - 1)*0.01`.
    assert!((server.frame_rate - 0.02).abs() < 1e-6);
    // One sent and none acknowledged: `(1 - 0)*0.01`.
    assert!((server.frame_latency - 0.0).abs() < 1e-6);
    assert_eq!(
        server.drop_count, 0,
        "the first packet, sequence 0, is no gap"
    );
    let packet = client.transmit(b"y", 4.0, Shown::default()).unwrap();
    assert!(server.process(&packet, 4.0, Shown::default()).is_some());
    assert_eq!(server.good_count, 2);
    let _lost = client.transmit(b"", 4.0, Shown::default()).unwrap();
    let packet = client.transmit(b"z", 4.0, Shown::default()).unwrap();
    assert!(server.process(&packet, 4.0, Shown::default()).is_some());
    assert_eq!(server.drop_count, 1, "a packet missed");
    // A stale packet is counted nowhere.
    assert!(server.process(&packet, 5.0, Shown::default()).is_none());
    assert_eq!((server.good_count, server.last_received()), (3, 4.0));
}

// spec QW-12.9: `frame_latency` rolls in the packets sent and not yet acknowledged
#[test]
fn latency_rolls_in_the_unacknowledged_packets() {
    let (mut client, mut server) = addressed();
    for _ in 0..3 {
        let _ = server.transmit(b"", 0.0, Shown::default()).unwrap();
    }
    let _first = client.transmit(b"", 0.0, Shown::default()).unwrap();
    let packet = client.transmit(b"", 0.0, Shown::default()).unwrap();
    assert!(server.process(&packet, 0.0, Shown::default()).is_some());
    // Three sent, the client's acknowledgement 0: `3*0.01`.
    assert!((server.frame_latency - 0.03).abs() < 1e-6);
}

// spec QW-12.9: `showpackets` prints each packet sent and read, `showdrop` each discarded or
// read after a gap, each with the channel's remote address
#[test]
fn the_show_settings_print_the_packets() {
    let (mut client, mut server) = addressed();
    let lost = client.transmit(b"", 0.0, SHOW_ALL).unwrap();
    assert_eq!(client.take_printed(), b"--> s=1(0) a=0(0) 10\n");
    let packet = client.transmit(b"ab", 0.0, SHOW_ALL).unwrap();
    assert!(server.process(&packet, 0.0, SHOW_ALL).is_some());
    assert_eq!(
        String::from_utf8(server.take_printed()).unwrap(),
        "<-- s=1(0) a=0(0) 12\n"
    );
    assert!(server.process(&lost, 0.0, SHOW_ALL).is_none());
    assert_eq!(
        String::from_utf8(server.take_printed()).unwrap(),
        "<-- s=0(0) a=0(0) 10\n127.0.0.1:27001:Out of order packet 0 at 1\n"
    );
    let _skipped = client.transmit(b"", 0.0, Shown::default()).unwrap();
    let packet = client.transmit(b"", 0.0, Shown::default()).unwrap();
    assert!(server.process(&packet, 0.0, SHOW_ALL).is_some());
    assert_eq!(
        String::from_utf8(server.take_printed()).unwrap(),
        "<-- s=3(0) a=0(0) 10\n127.0.0.1:27001:Dropped 1 packets at 3\n"
    );
    // Off, nothing is printed.
    let packet = client.transmit(b"", 0.0, Shown::default()).unwrap();
    assert!(server.process(&packet, 0.0, Shown::default()).is_some());
    assert!(server.take_printed().is_empty());
}

// spec QW-12.9: an overflowed message prints `"%s:Outgoing message overflow\n"` whatever the
// settings
#[test]
fn an_overflow_is_printed() {
    let (_, mut server) = addressed();
    server.message.write(&[0; MAX_MSGLEN]).unwrap();
    server.message.write(&[0]).unwrap();
    assert_eq!(server.transmit(b"", 0.0, Shown::default()), None);
    assert_eq!(
        server.take_printed(),
        b"127.0.0.1:27001:Outgoing message overflow\n"
    );
}

// spec QW-12.9: a setting other than 0 shows
#[test]
fn the_settings_show_when_not_zero() {
    let shown = Shown::read(&|name| (name == "showdrop").then_some(-1.0));
    assert_eq!(
        shown,
        Shown {
            packets: Show::Off,
            drops: Show::On
        }
    );
}

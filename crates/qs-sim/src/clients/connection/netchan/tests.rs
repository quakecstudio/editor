// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use super::{MAX_MSGLEN, Netchan, OnOverflow, Packet, SizeBuf, SizeError};

/// One side's packet of `unreliable` bytes read by the other.
fn send(from: &mut Netchan, to: &mut Netchan, unreliable: usize) -> (Packet, bool) {
    let packet = from.transmit(unreliable, 0.0).unwrap();
    let read = to.process(&packet);
    (packet, read)
}

/// The server's answer of `unreliable` bytes, its sequence the client's last as
/// `SV_ExecuteClientMessage` sets it.
fn reply(server: &mut Netchan, client: &mut Netchan, unreliable: usize) -> (Packet, bool) {
    server.outgoing_sequence = server.incoming_sequence;
    send(server, client, unreliable)
}

// spec QW-12.2: a packet whose sequence is not past the last one read is discarded, so a new
// channel's first packet, sequence 0, is never read
#[test]
fn the_first_packet_is_dropped() {
    let (mut client, mut server) = (Netchan::setup(), Netchan::setup());
    client.write_command(b"new").unwrap();
    let (first, read) = send(&mut client, &mut server, 10);
    assert_eq!(first.sequence, 0);
    assert!(first.reliable.is_some());
    assert!(!read);
    let (second, read) = send(&mut client, &mut server, 10);
    assert_eq!(second.sequence, 1);
    assert!(read);
    assert!(second.reliable.is_none(), "not yet known to be lost");
}

// spec QW-12.3: a reliable message the other side has not acknowledged by the time it
// acknowledges a later packet is sent again
#[test]
fn a_lost_reliable_message_is_resent() {
    let (mut client, mut server) = (Netchan::setup(), Netchan::setup());
    client.write_command(b"new").unwrap();
    // Sequence 0 carries `new` and is dropped; 1 is read.
    let _ = send(&mut client, &mut server, 0);
    let _ = send(&mut client, &mut server, 0);
    // The server answers twice; the client learns of its own 1 only from the second answer.
    let (_, read) = reply(&mut server, &mut client, 0);
    assert!(read);
    let (third, _) = send(&mut client, &mut server, 0);
    assert!(
        third.reliable.is_none(),
        "1 was sent after the reliable message"
    );
    let _ = reply(&mut server, &mut client, 0);
    let (fourth, read) = send(&mut client, &mut server, 0);
    assert!(read);
    let reliable = fourth.reliable.unwrap();
    assert_eq!(reliable.commands, [b"new".to_vec()]);
    assert_eq!(reliable.size, 5);
}

// spec QW-12.2: an acknowledged reliable message frees the buffer, and the message written
// since goes out with the next packet
// spec QW-12.3: a packet is its 8-byte header, the reliable message, then the unreliable part
#[test]
fn an_acknowledged_message_makes_way_for_the_next() {
    let (mut client, mut server) = (Netchan::setup(), Netchan::setup());
    // The client's sequence 0 is dropped; 1 is read.
    let _ = send(&mut client, &mut server, 0);
    let _ = send(&mut client, &mut server, 0);
    server.message.write(100).unwrap();
    let (packet, _) = reply(&mut server, &mut client, 20);
    assert_eq!(packet.len(), 8 + 100 + 20);
    server.message.write(30).unwrap();
    let (packet, _) = reply(&mut server, &mut client, 0);
    assert!(
        packet.reliable.is_none(),
        "the first waits for its acknowledgement"
    );
    assert!(!server.can_reliable(0.0));
    let _ = send(&mut client, &mut server, 0);
    assert!(server.cleartime > 0.0);
    server.cleartime = 0.0;
    assert!(server.can_reliable(0.0));
    let (packet, _) = reply(&mut server, &mut client, 0);
    assert_eq!(packet.reliable.unwrap().size, 30);
}

// spec QW-12.3: the unreliable part goes only when it fits after the reliable message
#[test]
fn the_unreliable_part_goes_when_it_fits() {
    let mut chan = Netchan::setup();
    chan.message.write(MAX_MSGLEN - 10).unwrap();
    let packet = chan.transmit(10, 0.0).unwrap();
    assert_eq!(packet.unreliable, 10);
    let mut chan = Netchan::setup();
    chan.message.write(MAX_MSGLEN - 10).unwrap();
    let packet = chan.transmit(11, 0.0).unwrap();
    assert_eq!(packet.unreliable, 0);
}

// spec QW-12.3: an overflowed message sends nothing
#[test]
fn an_overflowed_message_sends_nothing() {
    let mut chan = Netchan::setup();
    chan.message.write(MAX_MSGLEN).unwrap();
    chan.message.write(1).unwrap();
    assert!(chan.message.overflowed());
    assert_eq!(chan.transmit(0, 0.0), None);
}

// spec QW-12.3: each packet takes its size times the rate from the clock, from the time it is
// sent when the choke is clear and after the last packet's otherwise
// spec QW-12.4: a packet may go while what is sent ends less than 200 bytes' time ahead
#[test]
fn the_choke_counts_each_packets_size() {
    let mut chan = Netchan::setup();
    chan.rate = 0.5;
    let _ = chan.transmit(2, 10.0).unwrap();
    assert_eq!(chan.cleartime, 15.0);
    let _ = chan.transmit(2, 12.0).unwrap();
    assert_eq!(chan.cleartime, 20.0);
    chan.rate = 0.01;
    assert!(chan.can_packet(18.01));
    assert!(!chan.can_packet(18.0));
}

// spec QW-12.5: a write past a buffer that may overflow empties it and marks it, and one
// longer than the buffer fails; a buffer that may not overflow fails when full; clearing
// empties it and lifts the mark
#[test]
fn a_size_buffer_counts_as_sz_getspace() {
    let mut buf = SizeBuf::new(10, OnOverflow::Clear);
    buf.write(8).unwrap();
    buf.write_string(b"a").unwrap();
    assert_eq!(buf.len(), 10);
    buf.write(3).unwrap();
    assert_eq!((buf.len(), buf.overflowed()), (3, true));
    assert_eq!(buf.write(11), Err(SizeError::Larger));
    buf.clear();
    assert_eq!((buf.len(), buf.overflowed()), (0, false));
    let mut strict = SizeBuf::new(10, OnOverflow::Fail);
    strict.write(10).unwrap();
    assert_eq!(strict.write(1), Err(SizeError::Full));
    assert_eq!(strict.max(), 10);
}

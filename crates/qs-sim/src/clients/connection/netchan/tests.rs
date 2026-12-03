// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use super::{MAX_MSGLEN, Msg, Netchan, OnOverflow, Side, SizeBuf, SizeError};

const CLIENT: Side = Side::Client { qport: 0x1234 };

/// The header's first word, the sequence and the reliable flag.
fn sequence(packet: &[u8]) -> (u32, bool) {
    let word = u32::from_le_bytes(packet[..4].try_into().unwrap());
    (word & !(1 << 31), word & (1 << 31) != 0)
}

/// One side's packet with `data` after any reliable message, and what the other reads of it.
fn send(from: &mut Netchan, to: &mut Netchan, data: &[u8]) -> (Vec<u8>, Option<Vec<u8>>) {
    let packet = from.transmit(data, 0.0).unwrap();
    let read = to.process(&packet).map(<[u8]>::to_vec);
    (packet, read)
}

/// The server's answer, its sequence the client's last as `SV_ExecuteClientMessage` sets it.
fn reply(server: &mut Netchan, client: &mut Netchan, data: &[u8]) -> (Vec<u8>, Option<Vec<u8>>) {
    server.outgoing_sequence = server.incoming_sequence;
    send(server, client, data)
}

fn pair() -> (Netchan, Netchan) {
    (Netchan::setup(CLIENT), Netchan::setup(Side::Server))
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
    let _lost = client.transmit(b"", 0.0).unwrap();
    let _lost = client.transmit(b"", 0.0).unwrap();
    let (_, read) = send(&mut client, &mut server, b"");
    assert!(read.is_some());
    assert_eq!(server.drop, 2);
}

// spec QW-12.2: a packet shorter than its header is not read
#[test]
fn a_short_packet_is_not_read() {
    let mut server = Netchan::setup(Side::Server);
    assert_eq!(server.process(&[1, 0, 0, 0, 0, 0, 0, 0, 0]), None);
    assert_eq!(server.process(&[1, 0, 0]), None);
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
    let mut chan = Netchan::setup(Side::Server);
    chan.message.write(&[0; MAX_MSGLEN - 10]).unwrap();
    let packet = chan.transmit(&[1; 10], 0.0).unwrap();
    assert_eq!(packet.len(), 8 + MAX_MSGLEN - 10 + 10);
    let mut chan = Netchan::setup(Side::Server);
    chan.message.write(&[0; MAX_MSGLEN - 10]).unwrap();
    let packet = chan.transmit(&[1; 11], 0.0).unwrap();
    assert_eq!(packet.len(), 8 + MAX_MSGLEN - 10);
}

// spec QW-12.3: an overflowed message sends nothing
#[test]
fn an_overflowed_message_sends_nothing() {
    let mut chan = Netchan::setup(Side::Server);
    chan.message.write(&[0; MAX_MSGLEN]).unwrap();
    chan.message.write(&[0]).unwrap();
    assert!(chan.message.overflowed());
    assert_eq!(chan.transmit(b"", 0.0), None);
}

// spec QW-12.3: each packet takes its size times the rate from the clock, from the time it is
// sent when the choke is clear and after the last packet's otherwise
// spec QW-12.4: a packet may go while what is sent ends less than 200 bytes' time ahead
#[test]
fn the_choke_counts_each_packets_size() {
    let mut chan = Netchan::setup(Side::Server);
    chan.rate = 0.5;
    let _ = chan.transmit(&[0, 0], 10.0).unwrap();
    assert_eq!(chan.cleartime, 15.0);
    let _ = chan.transmit(&[0, 0], 12.0).unwrap();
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

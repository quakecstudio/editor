// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use super::{
    Connection, LOOPBACK_BACK_BUFFERS, LOOPBACK_MTU, Link, MAX_MSGLEN, NO_PING, NetAdr, Phase,
    Shown,
};
use crate::messages::EntityState;
use crate::pmove::MoveCmd;

fn link() -> Link {
    Link::setup(NetAdr::default(), 0, 0.0)
}

// spec QW-12.1: a connection is connected, then spawned; a drop makes a zombie, which is free
// once more than `zombietime` has passed
#[test]
fn a_connection_moves_through_its_states() {
    let mut connection = Connection::connect(NetAdr::default(), 0, 0.0);
    assert!(connection.is_active() && !connection.is_spawned());
    connection.begin();
    assert!(connection.is_spawned());
    connection.drop_at(10.0);
    assert_eq!(connection.phase(), Some(Phase::Zombie { since: 10.0 }));
    assert!(!connection.is_active() && connection.is_in_use());
    connection.free_zombie(12.0, 2.0);
    assert!(connection.is_in_use(), "exactly zombietime is not past it");
    connection.free_zombie(12.5, 2.0);
    assert_eq!(connection, Connection::Free);
    assert!(connection.link().is_none());
}

// spec QW-12.1: a zombie does not begin, and a free slot neither begins nor drops
#[test]
fn only_a_connected_slot_begins() {
    let mut connection = Connection::connect(NetAdr::default(), 0, 0.0);
    connection.drop_at(1.0);
    connection.begin();
    assert_eq!(connection.phase(), Some(Phase::Zombie { since: 1.0 }));
    let mut free = Connection::Free;
    free.begin();
    free.drop_at(1.0);
    assert_eq!(free, Connection::Free);
}

// spec QW-12.6: a write that might not fit in the message goes to a backbuffer, and every
// write after it too until the backbuffers are moved into the message
#[test]
fn a_write_that_might_not_fit_waits_in_a_backbuffer() {
    let mut link = link();
    link.block(1000, &[0; 1000]).unwrap();
    assert_eq!(link.netchan.message.len(), 1000);
    // 1000 + 450 + 1 > 1450: to a backbuffer.
    link.block(450, &[0; 10]).unwrap();
    assert_eq!(link.netchan.message.len(), 1000);
    assert_eq!(link.backbufs.len(), 1);
    link.block(1, &[0; 1]).unwrap();
    assert_eq!(link.backbufs[0].len(), 11);
    // 1000 + 11 < 1450: moved.
    link.move_backbuf();
    assert_eq!(link.netchan.message.len(), 1011);
    assert!(link.backbufs.is_empty());
    // 1000 + 449 + 1 is not past 1450: to the message.
    let mut link = self::link();
    link.block(1000, &[0; 1000]).unwrap();
    link.block(449, &[0; 449]).unwrap();
    assert_eq!(link.netchan.message.len(), 1449);
}

// spec QW-12.6: a backbuffer moves only when it fits with room to spare, and the one left to
// write to may no longer overflow
#[test]
fn a_backbuffer_moves_when_it_fits() {
    let mut link = link();
    link.block(1000, &[0; 1000]).unwrap();
    link.block(500, &[0; 400]).unwrap();
    link.block(1100, &[0; 1000]).unwrap();
    assert_eq!(link.backbufs.len(), 2);
    link.move_backbuf();
    assert_eq!(link.netchan.message.len(), 1400);
    assert_eq!(link.backbufs.len(), 1);
    // 1400 + 1000 is not below 1450.
    link.move_backbuf();
    assert_eq!(link.backbufs.len(), 1);
    // The one left was made by memset: a write past it fails.
    assert!(link.write(&[0; 451]).is_err());
    // A message and backbuffer that make exactly 1450 do not move.
    let mut link = self::link();
    link.block(1000, &[0; 1000]).unwrap();
    link.block(500, &[0; 450]).unwrap();
    link.move_backbuf();
    assert_eq!(link.backbufs.len(), 1);
}

// spec QW-12.6: past the fourth backbuffer the message is marked overflowed and the last is
// emptied; an overflowing backbuffer marks the message too
#[test]
fn too_many_backbuffers_overflow_the_message() {
    let mut link = link();
    for _ in 0..5 {
        link.block(1000, &[0; 1000]).unwrap();
    }
    assert_eq!(link.backbufs.len(), 4);
    assert!(!link.netchan.message.overflowed());
    link.block(1000, &[0; 10]).unwrap();
    assert_eq!(link.backbufs.len(), 4);
    assert_eq!(link.backbufs[3].len(), 10, "emptied, then written");
    assert!(link.netchan.message.overflowed());
    let mut link = self::link();
    link.block(1000, &[0; 1000]).unwrap();
    link.block(1000, &[0; 1000]).unwrap();
    link.write(&[0; 1000]).unwrap();
    assert!(link.netchan.message.overflowed());
}

// spec QW-12.6: a signon reply drops the backbuffers and empties the message
#[test]
fn a_signon_reply_drops_the_backbuffers() {
    let mut link = link();
    link.block(10, &[0; 10]).unwrap();
    link.drop_backbufs();
    assert_eq!(
        link.netchan.message.len(),
        10,
        "no backbuffer, nothing dropped"
    );
    link.block(MAX_MSGLEN, &[0; 10]).unwrap();
    link.drop_backbufs();
    assert_eq!(link.netchan.message.len(), 0);
    assert!(link.backbufs.is_empty());
}

// spec QW-12.7: a ping is the time from a frame's packet to its acknowledgement; the client's
// ping is their mean in milliseconds, truncated, or 9999 with none
#[test]
fn the_ping_is_the_mean_of_the_acknowledged_frames() {
    let mut link = link();
    assert_eq!(link.ping(), NO_PING);
    // The first packet read acknowledges sequence 0, whose zeroed frame was "sent" at time 0;
    // its answer, sequence 1, is stamped 1.0 and waits.
    link.netchan.incoming_sequence = 1;
    link.read_packet(1.0, 1.0);
    assert_eq!(link.netchan.outgoing_sequence, 1);
    assert_eq!(link.ping(), 1000);
    // The acknowledgement of 1 is read 0.05 later: (1.0 + 0.05) / 2 in floats.
    link.netchan.incoming_sequence = 2;
    link.netchan.incoming_acknowledged = 1;
    link.read_packet(1.05, 1.5);
    assert_eq!(link.ping(), 525);
    assert_eq!(link.localtime, 1.5);
}

// spec QW-12.7: a client whose sequence is behind the server's gets no reply
#[test]
fn slipped_sequences_send_nothing() {
    let mut link = link();
    link.send_message = true;
    link.netchan.outgoing_sequence = 5;
    link.netchan.incoming_sequence = 4;
    link.read_packet(1.0, 1.0);
    assert!(!link.send_message);
    assert_eq!(link.netchan.outgoing_sequence, 5);
}

// spec QW-11.5: the client keeps each command at its sequence and sends it with those of the
// two sequences before, the first commands of a link from the zeroed frames, and keeps
// UPDATE_BACKUP of them
#[test]
fn a_move_sends_the_two_commands_before_it() {
    let mut link = link();
    let cmd = |msec| MoveCmd {
        msec,
        ..MoveCmd::default()
    };
    assert_eq!(
        link.send_cmd(cmd(1)),
        ([MoveCmd::default(), MoveCmd::default(), cmd(1)], 0)
    );
    link.client.outgoing_sequence = 1;
    assert_eq!(
        link.send_cmd(cmd(2)),
        ([MoveCmd::default(), cmd(1), cmd(2)], 1)
    );
    link.client.outgoing_sequence = 2;
    assert_eq!(link.send_cmd(cmd(3)), ([cmd(1), cmd(2), cmd(3)], 2));
    // Sequence 65 is kept where sequence 1 was, and 64 reads sequence 0's.
    link.client.outgoing_sequence = 65;
    assert_eq!(
        link.send_cmd(cmd(4)),
        ([MoveCmd::default(), cmd(1), cmd(4)], 65)
    );
    link.client.outgoing_sequence = 66;
    assert_eq!(link.send_cmd(cmd(5)), ([cmd(1), cmd(4), cmd(5)], 66));
}

// spec QW-13.14: each frame keeps the entities its packet carried, indexed by sequence `&
// UPDATE_MASK`, and a packet read asks for no delta until its `clc_delta` does
#[test]
fn a_frame_keeps_the_entities_it_sent() {
    let mut link = link();
    let entity = EntityState {
        number: 40,
        ..EntityState::default()
    };
    link.set_frame_entities(3, vec![entity]);
    assert_eq!(link.frame_entities(3), [entity]);
    assert_eq!(
        link.frame_entities(67),
        [entity],
        "64 sequences later, the same frame"
    );
    assert!(link.frame_entities(4).is_empty());
    link.delta_sequence = Some(3);
    link.netchan.incoming_sequence = 1;
    link.read_packet(1.0, 1.0);
    assert_eq!(link.delta_sequence, None);
    assert_eq!(
        link.frame_entities(3),
        [entity],
        "stamping a frame keeps its entities"
    );
}

// spec FTENET-6.1: a link on one computer holds nothing back, whatever the client's rate
#[test]
fn a_loopback_link_takes_any_packet() {
    let mut slow = link();
    let mut looped = link();
    looped.loop_back();
    let datagram = vec![7; 2 * MAX_MSGLEN];
    let reaches = |link: &mut Link| {
        let packet = link.netchan.transmit(&datagram, 0.0, Shown::default());
        let whole = packet.is_some_and(|packet| packet.ends_with(&datagram));
        (whole, link.netchan.can_packet(0.0))
    };
    assert!(!reaches(&mut slow).0);
    // Enough packets to choke a link of any length.
    for _ in 0..100 {
        slow.netchan.transmit(&[7; 1000], 0.0, Shown::default());
        assert_eq!(reaches(&mut looped), (true, true));
    }
    assert!(!slow.netchan.can_packet(0.0));
    let longest = LOOPBACK_MTU;
    looped.netchan.write_reliable(&vec![1; longest]);
    assert_eq!(looped.netchan.message.len(), longest);
    assert!(!looped.netchan.message.overflowed());
    assert!(looped.datagram.max() > slow.datagram.max());
    for waiting in 1..=LOOPBACK_BACK_BUFFERS {
        looped.block(MAX_MSGLEN - 1, &[1; 1000]).unwrap();
        assert_eq!(looped.backbufs.len(), waiting);
        assert!(!looped.netchan.message.overflowed());
    }
    looped.block(MAX_MSGLEN - 1, &[1; 1000]).unwrap();
    assert!(looped.netchan.message.overflowed());
}

// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed read fails the test"
)]

use std::rc::Rc;

use proptest::prelude::*;
use qc_edict::EdictNumber;
use qs_units::Vec3;

use super::{Gone, SentEntities, ToldEntities, UpdateError, Viewer};
use crate::fteqw::sent::{SentEntity, SolidSize};
use crate::messages::{Message, NET_MAX_MSGLEN, Overflow};
use crate::protocol::{Protocol, ProtocolFlags, ProtocolVersion};
use crate::reading::Reader;

fn floats() -> Protocol {
    let flags = ProtocolFlags::FLOAT_COORD.with(ProtocolFlags::FLOAT_ANGLE);
    Protocol::new(ProtocolVersion::Rmq, flags)
}

fn message() -> Message {
    Message::new(NET_MAX_MSGLEN, Overflow::Fatal).with_protocol(floats())
}

/// A server that tells a client, and what the client knows.
#[derive(Default)]
struct Line {
    told: ToldEntities,
    known: SentEntities,
    viewer: Viewer,
}

impl Line {
    /// Tells of the entities `now`, and gives how many bytes that took.
    fn tell(&mut self, now: &[SentEntity]) -> usize {
        self.tell_but(now, |_| false)
    }

    fn tell_but(&mut self, now: &[SentEntity], stays: impl Fn(EdictNumber) -> bool) -> usize {
        let mut message = message();
        let told = &mut self.told;
        told.tell(&mut message, self.viewer, 1.5, now.to_vec(), stays);
        let bytes = message.take();
        let mut reader = Reader::new(&bytes).with_protocol(floats());
        assert_eq!(reader.byte(), 86);
        self.known.read(&mut reader).unwrap();
        assert!(reader.done());
        bytes.len()
    }

    fn known(&self) -> Vec<SentEntity> {
        self.known.entities.values().cloned().collect()
    }
}

fn entity(number: usize) -> SentEntity {
    SentEntity {
        entity: EdictNumber::new(number),
        model: 3,
        origin: Vec3::new(1.0, 2.0, 3.0),
        ..SentEntity::default()
    }
}

/// `sent` as a client knows it that is not told where a player looks: the angles say it.
fn with_aim_of_angles(mut sent: SentEntity) -> SentEntity {
    sent.aim = [0; 3];
    sent
}

prop_compose! {
    fn any_looks()(
        (model, second_model, frame, trail_effect, steady_effect) in
            (any::<u16>(), any::<u16>(), any::<u16>(), 0..0x4000_u16, 0..0x4000_u16),
        (effects, solid) in (any::<u32>(), any::<u32>()),
        skin in prop_oneof![0..0x8000_u32, (0..100_u32).prop_map(|n| n.wrapping_neg())],
        (colormap, render_flags, scale, opacity) in
            (any::<u8>(), any::<u8>(), any::<u8>(), any::<u8>()),
        (draw_flags, light_of_its_own, fatness) in (any::<u8>(), any::<u8>(), any::<i8>()),
        (tint, glow, glow_size, glow_color) in
            (any::<[u8; 3]>(), any::<[u8; 3]>(), any::<u8>(), any::<u8>()),
        (light, light_style, light_flags) in (any::<[u16; 4]>(), any::<u8>(), any::<u8>()),
        (tag_entity, tag, gravity) in (0..0x7f_ffff_u32, 0..255_u16, any::<[u8; 2]>()),
        bones in prop::collection::vec(any::<[i16; 7]>(), 0..4),
        (base_bone, base_frame) in (any::<u8>(), any::<u16>()),
    ) -> SentEntity {
        SentEntity {
            model, second_model, frame, trail_effect, steady_effect, effects,
            solid: SolidSize::new(solid),
            skin, colormap: colormap.into(), render_flags, scale, opacity, draw_flags, fatness,
            // The light is only sent with the flags that use it.
            own_light: if draw_flags & 7 >= 6 { light_of_its_own } else { 0 },
            tint, glow, glow_size, glow_color, light, light_style, light_flags,
            tag_entity, tag, gravity, bones: Rc::from(bones), base_bone, base_frame,
            ..SentEntity::default()
        }
    }
}

prop_compose! {
    fn any_entity()(
        looks in any_looks(),
        number in 1..0x3f_ffff_usize,
        origin in any::<[i16; 3]>(),
        angles in any::<[i16; 3]>(),
        movetype in any::<u8>(),
        movement in any::<[i16; 3]>(),
        velocity in any::<[i16; 3]>(),
        age in any::<u8>(),
    ) -> SentEntity {
        SentEntity {
            entity: EdictNumber::new(number),
            origin: Vec3::from(origin.map(f32::from)),
            angles: angles.map(f32::from),
            movetype,
            // Nothing but a player has the rest.
            movement: if movetype == 0 { [0; 3] } else { movement },
            velocity: if movetype == 0 { [0; 3] } else { velocity },
            age: if movetype == 0 { 0 } else { age },
            ..looks
        }
    }
}

proptest! {
    // spec FTENET-1.2: a client knows an entity as the server has it, after its first message and
    // after one that changes it
    #[test]
    fn a_client_knows_what_the_server_tells(first in any_entity(), then in any_entity()) {
        let then = SentEntity { entity: first.entity, ..then };
        let mut line = Line::default();
        for sent in [first, then] {
            line.tell(core::slice::from_ref(&sent));
            let known: Vec<_> = line.known().into_iter().map(with_aim_of_angles).collect();
            prop_assert_eq!(known, [sent]);
        }
    }

    // spec FTENET-1.7: any bytes are read without a fault
    #[test]
    fn any_message_is_read(bytes in prop::collection::vec(any::<u8>(), 0..200)) {
        let _may_fail = SentEntities::default().read(&mut Reader::new(&bytes));
    }
}

// spec FTENET-1.1: the first message says to forget all, and one that changes nothing has only the
// time and the end
#[test]
fn a_message_has_what_has_changed() {
    let mut line = Line::default();
    line.known.entities.insert(EdictNumber::new(9), entity(9));
    line.tell(&[entity(1), entity(2)]);
    assert_eq!(line.known(), [entity(1), entity(2)]);
    assert_eq!(line.known.time.to_bits(), 1.5_f32.to_bits());
    // The kind, the time and the end.
    assert_eq!(line.tell(&[entity(1), entity(2)]), 7);
    line.told = ToldEntities::default();
    line.known = SentEntities::default();
    line.tell(&[entity(1), entity(2)]);
    assert_eq!(line.known(), [entity(1), entity(2)]);
}

// spec FTENET-1.3: an entity that is not there any more is told to be gone, unless it is to stay
#[test]
fn an_entity_goes_unless_it_stays() {
    let mut line = Line::default();
    line.tell(&[entity(1), entity(2), entity(0x4001)]);
    line.tell_but(&[entity(1)], |entity| entity.index() == 2);
    assert_eq!(line.known(), [entity(1), entity(2)]);
    line.tell(&[entity(1)]);
    assert_eq!(line.known(), [entity(1)]);
}

// spec FTENET-1.4: an entity's number has two bytes, or three from number 16384 up
#[test]
fn a_number_has_two_bytes_or_three() {
    for (number, gone, bytes) in [
        (1, Gone::No, vec![1, 0]),
        (0, Gone::Yes, vec![0, 0x80]),
        (0x3fff, Gone::Yes, vec![0xff, 0xbf]),
        (0x4000, Gone::No, vec![0, 0x40, 1]),
        (0x3f_ffff, Gone::Yes, vec![0xff, 0xff, 0xff]),
    ] {
        let mut message = message();
        message.write_delta_entity(EdictNumber::new(number), gone);
        assert_eq!(message.bytes(), bytes, "{number:#x}");
        let read = Reader::new(&bytes).delta_entity();
        assert_eq!(read, Some((EdictNumber::new(number), gone)));
    }
}

// spec FTENET-1.5: a solid's size takes one byte, three or five, whichever loses nothing
#[test]
fn a_size_takes_the_bytes_it_needs() {
    let size = |solid| {
        let mut message = message();
        message.write_solid(SolidSize::new(solid));
        message.len()
    };
    assert_eq!([0, 31, 0x8020_1810, 0x8040_1820].map(size), [1; 4]);
    // 8 to a side, 16 down, 24 up.
    assert_eq!(size(0x8018_1008), 3);
    // 24 below its origin.
    assert_eq!(size(0x7fe8_1008), 3);
    // A side of 9, and a top too far up or down for the short form.
    assert_eq!([0x8018_1009, 0x8200_1008, 0x7f00_1008].map(size), [5; 3]);
}

// spec FTENET-1.6: a player that the client follows is told of with the way that it looks, and any
// other looks the way that its model leans
#[test]
fn a_followed_player_looks_as_it_does() {
    let looking = |yaw: i16| SentEntity {
        movetype: 3,
        angles: [-10.0, 90.0, 0.0],
        aim: [100, yaw, 7],
        ..entity(1)
    };
    let mut line = Line {
        viewer: Viewer {
            followed: Some(EdictNumber::new(1)),
            ..Viewer::default()
        },
        ..Line::default()
    };
    let aim = |line: &Line| line.known().first().map(|sent| sent.aim);
    let [quarter, leaned] = [0x4000, 0x1555];
    line.tell(&[looking(1)]);
    assert_eq!(aim(&line), Some([leaned, quarter, 0]));
    line.tell(&[looking(2)]);
    assert_eq!(aim(&line), Some([leaned, 2, 0]));
    let turned = SentEntity {
        aim: [101, 2, 7],
        ..looking(2)
    };
    line.tell(&[turned]);
    assert_eq!(aim(&line), Some([101, 2, 7]));
}

// spec FTENET-1.2: the place of a player that moved in the last message is sent though it is the
// same, and so are the angles of one that is not the client's own
#[test]
fn a_moving_player_is_told_of_in_full() {
    let moving = SentEntity {
        movetype: 3,
        velocity: [8, 0, 0],
        ..entity(1)
    };
    let mut others = Line::default();
    let mut own = Line {
        viewer: Viewer {
            own: Some(EdictNumber::new(1)),
            ..Viewer::default()
        },
        ..Line::default()
    };
    let twice = |line: &mut Line| {
        line.tell(core::slice::from_ref(&moving));
        line.tell(core::slice::from_ref(&moving))
    };
    // The kind, the time, the number and the end, then the parts, the place and the speed.
    let own_size = twice(&mut own);
    assert_eq!(own_size, 9 + 1 + 12 + 5);
    assert_eq!(twice(&mut others), own_size + 12);
}

// spec FTENET-1.7: a message that no server writes is an error
#[test]
fn a_bad_message_is_an_error() {
    let read = |update: &[u8]| {
        let mut bytes = vec![0, 0, 0, 0, 1, 0];
        bytes.extend(update);
        SentEntities::default().read(&mut Reader::new(&bytes))
    };
    let extended = 0x80;
    assert_eq!(
        read(&[extended, extended, extended, 0x40]),
        Err(UpdateError::UnknownParts(0x4000_0000))
    );
    assert_eq!(read(&[extended, 0x20, 4]), Err(UpdateError::SolidSize(4)));
    assert_eq!(
        read(&[extended, extended, 4, 1]),
        Err(UpdateError::Bones(1))
    );
    assert_eq!(read(&[1]), Err(UpdateError::PastTheEnd));
    for (error, text) in [
        (
            UpdateError::UnknownParts(0x4000_0000),
            "ent update bit 0x40000000",
        ),
        (UpdateError::SolidSize(4), "Solid+Size encoding not known"),
        (UpdateError::Bones(1), "unsupported entity delta info"),
        (UpdateError::PastTheEnd, "msg_badread in packetentities"),
    ] {
        assert_eq!(error.to_string(), text);
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use qs_sim::protocol::Protocol;
use qs_sound::{Playing, SoundEntity, SoundFlags};
use qs_units::Vec3;

use crate::fitz_tests::{NoRandom, TestModels, serverinfo};
use crate::message::Reader;
use crate::{Client, Event, MissionPacks, ParseError, SoundRef, SoundStart};

const SOUND: u8 = 6;
const EXTENDED_SOUND: u8 = 55;
const STATIC_SOUND: u8 = 94;
/// The place 1, 2, 3 in eighths.
const PLACE: [u8; 6] = [8, 0, 16, 0, 24, 0];

/// What a client in a level is told by `message`, whose server is FTE's or id's.
fn told(mut client: Client, message: &[u8]) -> Result<Vec<Event>, ParseError> {
    let mut frame = |packet: Vec<u8>| client.frame(0.0, &[packet], &mut TestModels, &mut NoRandom);
    frame(serverinfo(Protocol::NETQUAKE))?;
    frame(message.to_vec())
}

fn on_fte() -> Client {
    Client::new(MissionPacks::Standard).on_fteqw_server()
}

fn plain(entity: i32, channel: i32, sound: usize) -> SoundStart {
    SoundStart {
        entity: SoundEntity::new(entity),
        channel,
        sound: SoundRef::Index(sound),
        origin: Vec3::new(1.0, 2.0, 3.0),
        volume: 1.0,
        attenuation: 1.0,
        playing: Playing::default(),
    }
}

// spec FTEBI-26.4: what a message leaves out has its usual value
#[test]
fn a_plain_sound() {
    for message in [SOUND, EXTENDED_SOUND] {
        let bytes = [&[message, 0, 42, 0, 7][..], &PLACE].concat();
        assert_eq!(
            told(on_fte(), &bytes).unwrap(),
            [Event::Sound(plain(5, 2, 7))]
        );
    }
}

// spec FTEBI-26.4: each part that a message may have, in its order
#[test]
fn a_sound_with_every_part() {
    // Volume, attenuation, more flags, a large entity, a large number, a time and a pitch; then a
    // speed and the flags 2, 4 and 128, and 1, which is for the server alone.
    let head = [SOUND, 0b1101_1111, 0x80, 0b1000_0111, 51, 128, 150];
    let time = (-1500_i16).to_le_bytes();
    let speed = [80_i16, -16, 4].map(i16::to_le_bytes).concat();
    let entity = [0x01, 0x80, 0x02, 200];
    let bytes = [&head[..], &time, &speed, &entity, &[0x2c, 1], &PLACE].concat();
    let flags = SoundFlags::LOOPED
        .with(SoundFlags::BOTH_EARS)
        .with(SoundFlags::KEEPS_OTHERS);
    let start = SoundStart {
        volume: 0.2,
        attenuation: 2.0,
        playing: Playing {
            velocity: Vec3::new(10.0, -2.0, 0.5),
            rate: 1.5,
            offset: -1.5,
            flags,
        },
        ..plain(0x102, 200, 300)
    };
    assert_eq!(told(on_fte(), &bytes).unwrap(), [Event::Sound(start)]);
}

// spec FTEBI-26.4: id's client knows none of FTE's parts
#[test]
fn another_server_has_the_parts_of_id_s() {
    let bytes = [&[SOUND, 0b1100_0100, 42, 0, 7][..], &PLACE].concat();
    let client = Client::new(MissionPacks::Standard);
    assert_eq!(
        told(client, &bytes).unwrap(),
        [Event::Sound(plain(5, 2, 7))]
    );
}

// spec FTEBI-26.6: the sound without a number stops what plays, under FTE alone
#[test]
fn a_sound_without_a_number_stops_another() {
    let bytes = [&[SOUND, 0, 42, 0, 0][..], &PLACE].concat();
    let stop = Event::StopSound {
        entity: SoundEntity::new(5),
        channel: 2,
    };
    assert_eq!(told(on_fte(), &bytes).unwrap(), [stop]);
    let client = Client::new(MissionPacks::Standard);
    assert_eq!(
        told(client, &bytes).unwrap(),
        [Event::Sound(plain(5, 2, 0))]
    );
}

// spec FTEBI-26.4: an entity or a sound past the client's room ends the game
#[test]
fn a_sound_past_the_lists_is_refused() {
    let most = on_fte().limits.edicts;
    let entity = |number: usize| {
        let [low, middle, high, ..] = number.to_le_bytes();
        [&[SOUND, 0b1000, middle, high | 0x80, low, 1, 7][..], &PLACE].concat()
    };
    assert!(told(on_fte(), &entity(most)).is_ok());
    let past = i32::try_from(most.saturating_add(1)).unwrap();
    assert_eq!(
        told(on_fte(), &entity(most.saturating_add(1))),
        Err(ParseError::SoundEntity(past))
    );
    let sound = |[low, high]: [u8; 2]| [&[SOUND, 0b1_0000, 42, 0, low, high][..], &PLACE].concat();
    assert!(told(on_fte(), &sound([0xff, 0x0f])).is_ok());
    assert_eq!(
        told(on_fte(), &sound([0, 0x10])),
        Err(ParseError::SoundNumber(4096))
    );
}

// spec FTEBI-26.8: a sound of the map has a number of any length
#[test]
fn a_static_sound() {
    let sound_of = |flags: u8, number: &[u8]| {
        let bytes = [&[STATIC_SOUND, flags][..], &PLACE, number, &[200, 64]].concat();
        told(on_fte(), &bytes)
    };
    let event = |sound| Event::StaticSound {
        origin: Vec3::new(1.0, 2.0, 3.0),
        sound,
        volume: 200,
        attenuation: 64,
    };
    assert_eq!(sound_of(0, &[200]).unwrap(), [event(200)]);
    assert_eq!(sound_of(1, &[0xac, 0x02]).unwrap(), [event(300)]);
    assert_eq!(
        sound_of(3, &[1]),
        Err(ParseError::StaticSoundFlags(3)),
        "a flag that is not known"
    );
}

// spec FTEBI-26.4: the first byte of a long number says how many follow it
#[test]
fn long_numbers() {
    let long = |bytes: &[u8]| Reader::new(bytes).uint64();
    assert_eq!(long(&[0x7f]), 0x7f);
    assert_eq!(long(&[0x81, 0x02]), 0x102);
    assert_eq!(long(&[0xc1, 0x02, 0x03]), 0x1_0203);
    let most = [0xff; 9];
    assert_eq!(long(&most), u64::MAX);
    let short = |bytes: &[u8]| Reader::new(bytes).uleb128();
    assert_eq!(short(&[0x7f]), 0x7f);
    assert_eq!(short(&[0x80, 0x01]), 0x80);
    assert_eq!(short(&[0xff, 0xff, 0x03]), 0xffff);
}

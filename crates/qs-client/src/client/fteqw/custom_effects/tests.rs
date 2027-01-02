// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use qs_sim::Message;
use qs_sim::protocol::fteqw::EffectStyle;
use qs_units::Vec3;

use super::{Looks, Showing, draw};
use crate::client::fteqw::effects::tests::{EffectModels, PLACE, at_one, play, write_place};
use crate::client::fteqw::tests::{QUAKE, late_name};
use crate::fitz_tests::{NoRandom, serverinfo};
use crate::models::Random;
use crate::particles::classic::Classic;
use crate::scene::EntitySlot;
use crate::{Client, Event, ParseError};

const CUSTOM: i32 = 67;
const LOOKS: i32 = 255;
const END: Vec3 = Vec3::new(8.0, 16.0, 54.0);

const COUNT: i32 = 1;
const DIRECTION: i32 = 2;
const STAINS: i32 = 4;
const GLOWS: i32 = 8;
const FADES: i32 = 16;
const VELOCITY: i32 = 32;
const PERSISTS: i32 = 64;
const BEAM: i32 = 128;

/// Gives effect `number` the style `style`, the name `name` and the other looks `looks`.
fn write_looks(message: &mut Message, number: i32, style: i32, name: &str, looks: &[u8]) {
    for byte in [CUSTOM, LOOKS, number, style] {
        message.write_byte(byte);
    }
    message.write_string(name.as_bytes());
    message.write_bytes(looks);
}

fn write_showing(message: &mut Message, number: i32, places: &[Vec3], more: &[u8]) {
    message.write_byte(CUSTOM);
    message.write_byte(number);
    for place in places {
        write_place(message, *place);
    }
    message.write_bytes(more);
}

fn particles(client: &Client) -> usize {
    client.particles().active().len()
}

// spec FTENET-8.1: each showing has the parts that the style of its effect names
// spec FTENET-8.2: a beam is a trail, or as many bursts as its count when it has a direction
#[test]
fn an_effect_is_shown_as_it_looks() {
    for (style, name, places, more, shown) in [
        (0, "te_qwblood", &[PLACE][..], &[][..], 20),
        (COUNT, "te_qwblood", &[PLACE], &[3], 60),
        (DIRECTION, "te_qwblood", &[PLACE], &[5], 20),
        (
            COUNT | VELOCITY,
            "te_qwblood",
            &[PLACE],
            &[2, 0, 0, 0, 0, 0, 0],
            40,
        ),
        (BEAM, "tr_rocket", &[PLACE, END], &[], 10),
        (BEAM | COUNT, "tr_rocket", &[PLACE, END], &[4], 10),
        (
            BEAM | COUNT | DIRECTION,
            "te_qwblood",
            &[PLACE, END],
            &[4, 5],
            80,
        ),
        // A trail shows nothing at one place, and neither does a name that the client lacks.
        (0, "tr_rocket", &[PLACE], &[], 0),
        (
            BEAM | COUNT | DIRECTION,
            "tr_rocket",
            &[PLACE, END],
            &[4, 5],
            0,
        ),
        (0, "smoke", &[PLACE], &[], 0),
    ] {
        let mut client = at_one();
        let events = play(&mut client, 1.0, |message| {
            write_looks(message, 7, style, name, &[]);
            write_showing(message, 7, places, more);
            message.write_bytes(&late_name(6, "progs/t.mdl"));
        });
        assert_eq!(events, Ok(vec![Event::PrecacheModel]), "{style} {name}");
        assert_eq!(particles(&client), shown, "{style} {name}");
    }
}

// spec FTENET-8.1: the light of an effect, which loses the size of its mark in its time
#[test]
fn an_effect_has_a_light() {
    let mut client = at_one();
    play(&mut client, 1.0, |message| {
        let looks = [1, 2, 3, 40, 255, 51, 0, 50, 32, 64, 0, 0];
        write_looks(message, 7, STAINS | GLOWS | FADES, "smoke", &looks);
        write_showing(message, 7, &[PLACE], &[]);
    })
    .unwrap();
    let lights = client.scene().lights;
    let light = lights.first().unwrap();
    assert_eq!((light.origin, light.radius), (PLACE, 200.0));
    assert_eq!(light.color, [1.0, 0.2, 0.0]);
    play(&mut client, 1.5, |_| {}).unwrap();
    let lights = client.scene().lights;
    let light = lights.first().unwrap();
    assert_eq!((light.radius, light.color), (190.0, [0.5, 0.2, 0.0]));
    play(&mut client, 3.5, |_| {}).unwrap();
    assert_eq!(client.scene().lights, []);
}

// spec FTENET-8.1: the number that says how an effect looks is no effect
#[test]
fn an_effect_numbered_255_ends_the_game() {
    let error = play(&mut at_one(), 1.0, |message| {
        write_looks(message, LOOKS, 0, "smoke", &[]);
    });
    let error = error.unwrap_err();
    assert_eq!(error, ParseError::CustomEffect);
    assert_eq!(error.to_string(), "Custom temp type 255 isn't valid");
}

/// An effect that stays at entities 5 and 6.
fn with_two_that_stay() -> Client {
    let mut client = at_one();
    play(&mut client, 1.0, |message| {
        write_looks(message, 7, PERSISTS, "te_qwblood", &[]);
        for entity in [5, 6] {
            write_showing(message, 7, &[], &[entity, 0]);
            write_place(message, PLACE);
        }
    })
    .unwrap();
    client
}

/// How many particles there are more at each of `times`.
fn added(client: &mut Client, times: &[f32]) -> Vec<usize> {
    let added = times.iter().map(|time| {
        client.particles.clear();
        play(client, *time, |_| {}).unwrap();
        particles(client)
    });
    added.collect()
}

// spec FTENET-8.3: an effect that stays is shown up to 60 times in a second, until it goes away
#[test]
fn an_effect_stays_until_it_is_taken_away() {
    let mut client = with_two_that_stay();
    assert_eq!(added(&mut client, &[2.0, 2.01, 2.02, 3.0]), [40, 0, 40, 40]);
    play(&mut client, 3.0, |message| {
        write_showing(message, 7, &[], &[5, 128]);
    })
    .unwrap();
    assert_eq!(added(&mut client, &[4.0]), [20]);
    // One that has no place left to go away from is no fault.
    play(&mut client, 4.0, |message| {
        write_showing(message, 7, &[], &[5, 128]);
        write_showing(message, 7, &[], &[6, 128]);
    })
    .unwrap();
    assert_eq!(added(&mut client, &[5.0]), [0]);
}

// spec FTENET-8.3: a demo that is recorded later begins with the effects that stay
#[test]
fn a_demo_has_the_effects_that_stay() {
    let mut client = with_two_that_stay();
    // Entity 5 has a second one.
    play(&mut client, 1.0, |message| {
        write_showing(message, 7, &[], &[5, 0]);
        write_place(message, END);
    })
    .unwrap();
    let demo = |client: &Client| {
        let mut player = client.for_same_server();
        for packet in [serverinfo(QUAKE), client.demo_state()] {
            player
                .frame(0.0, &[packet], &mut EffectModels, &mut NoRandom)
                .unwrap();
        }
        added(&mut player, &[2.0])
    };
    assert_eq!(demo(&client), [60]);
    // And a third.
    play(&mut client, 1.0, |message| {
        write_showing(message, 7, &[], &[5, 0]);
        write_place(message, END);
    })
    .unwrap();
    assert_eq!(demo(&client), [80]);
    play(&mut client, 1.0, |message| {
        write_showing(message, 7, &[], &[5, 128]);
    })
    .unwrap();
    assert_eq!(demo(&client), [20]);
    assert_eq!(added(&mut client, &[2.0]), [20]);
}

/// `rand ()` that is always this.
struct Always(i32);

impl Random for Always {
    fn rand(&mut self) -> i32 {
        self.0
    }
}

// spec FTENET-8.2: each burst of a beam with a direction is in the box between its places
#[test]
fn the_bursts_of_a_beam_are_between_its_places() {
    for (number, along) in [(0, 0.0), (0x1_3fff, 16383.0 / 32767.0), (0x7fff, 1.0)] {
        let drawn = draw(&mut Always(number));
        assert_eq!(drawn.to_bits(), f32::to_bits(along), "{number}");
    }
    let mut client = at_one();
    let looks = Looks {
        style: EffectStyle::from_bits(BEAM | DIRECTION),
        effect: Classic::named(b"te_qwblood"),
        light: None,
    };
    let showing = Showing {
        kind: 7,
        entity: EntitySlot::NONE,
        place: PLACE,
        end: END,
        direction: Vec3::ZERO,
        count: 1,
    };
    client.show_custom(looks, showing, &mut Always(0x7fff));
    // Each particle is 7 units from the middle of its burst too.
    for particle in client.particles().active() {
        assert_eq!(particle.origin, END + Vec3::splat(7.0));
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! What a client reads of each message that FTEQW's server adds. The tests of the server's builtins
//! (`world/tests/fte_effects.rs`, `fte_lists.rs`, `fte_brushes.rs`) pin the same bytes.

#![expect(
    clippy::panic,
    clippy::panic_in_result_fn,
    reason = "test code: a message that is read as another fails its test"
)]

use qc_edict::EdictNumber;
use qc_progs::Game;
use qs_units::Vec3;

use super::{
    EffectSettings, MessageContext, MessageError, MessageReader, PictureChange, ProgramRead,
    ServerMessage, Spot, StatValue,
};
use crate::fteqw::brushes::BrushChange;
use crate::fteqw::client_program::{
    BeamKind, Burst, ClientSound, Cube, Effect, Fall, LightStyle, ModelEffect, Packet,
    PlainParticles, PlainTrail, Scatter, Spread, Trail, WeatherKind,
};
use crate::fteqw::surfaces::ModelIndex;
use crate::reading::{Reader, StringEnd};

const PLACE: Vec3 = Vec3::new(8.0, 16.0, 24.0);
const END: Vec3 = Vec3::new(32.0, 40.0, 48.0);
const SPEED: Vec3 = Vec3::new(1.0, 2.0, 3.0);

/// The coordinates of a message: eighths, in two bytes each.
fn at(place: Vec3) -> Vec<u8> {
    let part = |part: f32| {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "test code: a place of a few units"
        )]
        let eighths = (part * 8.0) as i16;
        eighths.to_le_bytes()
    };
    place.get().into_iter().flat_map(part).collect()
}

/// A client that reads messages, in one game.
struct Client {
    reader: MessageReader,
    game: Game,
    settings: EffectSettings,
    ears: Option<Vec3>,
    /// What the client's program makes of the parts that are its to read, and those it was asked.
    program: ProgramRead,
    asked: Vec<Packet>,
}

impl Client {
    fn of(game: Game) -> Self {
        Self {
            reader: MessageReader::default(),
            game,
            settings: EffectSettings::default(),
            ears: Some(PLACE),
            program: ProgramRead::NoProgram,
            asked: Vec::new(),
        }
    }

    /// What the message made of `parts` says, all of which must be read.
    fn read(&mut self, parts: &[&[u8]]) -> Result<Vec<ServerMessage>, MessageError> {
        let bytes = parts.concat();
        let mut message = Reader::new(&bytes).with_string_end(StringEnd::NulFarAway);
        let command = message.byte_u8();
        let models = ["", "maps/a.bsp", "progs/a.spr"].map(str::to_owned);
        let sounds = ["", "misc/a.wav", "misc/b.wav"].map(str::to_owned);
        let (answer, asked) = (self.program, &mut self.asked);
        let mut context = MessageContext {
            game: self.game,
            models: &models,
            sounds: &sounds,
            settings: &self.settings,
            ears: self.ears,
            coarseness: 6.0,
            rand: &mut || 0,
            program: &mut |message, packet| {
                asked.push(packet);
                if answer == ProgramRead::Taken {
                    message.byte();
                }
                answer
            },
        };
        let told = self.reader.read(command, &mut message, &mut context);
        let told = told.unwrap_or_else(|| Ok(vec![ServerMessage::Print(b"not FTE's".to_vec())]));
        if told.is_ok() {
            assert!(message.done(), "bytes are left of {bytes:?}");
        }
        told
    }

    /// The effects of a message that says nothing else.
    fn effects(&mut self, parts: &[&[u8]]) -> Vec<Effect> {
        let told = self.read(parts).unwrap_or_default();
        let effects = told.into_iter().filter_map(|told| match told {
            ServerMessage::Effect(effect) => Some(effect),
            _ => None,
        });
        effects.collect()
    }
}

fn quake() -> Client {
    Client::of(Game::Quake)
}

fn burst_of(effects: &[Effect]) -> Option<&Burst> {
    effects.iter().find_map(|effect| match effect {
        Effect::Burst(burst) => Some(burst),
        _ => None,
    })
}

// spec FTENET-7.1: each temporary entity is the effects that FTEQW's client shows for it
// spec FTENET-7.2: the numbers of Quake's and of QuakeWorld's temporary entities
#[test]
fn a_temporary_entity_is_its_effects() {
    let (place, end, speed) = (at(PLACE), at(END), at(SPEED));
    let shots = |game, parts: &[&[u8]]| {
        let effects = Client::of(game).effects(parts);
        burst_of(&effects).map(|burst| (burst.choices.clone(), burst.place, burst.plain))
    };
    let gunshot = |count: i32, particles: f32| {
        let plain = PlainParticles { color: 0, count };
        Some((
            vec![(b"TE_GUNSHOT".to_vec(), particles)],
            PLACE,
            Some(plain),
        ))
    };
    // Number 2 has a count in QuakeWorld alone, whose 21 is Quake's 2.
    assert_eq!(shots(Game::Quake, &[&[23, 2], &place]), gunshot(20, 1.0));
    assert_eq!(
        shots(Game::Quake, &[&[23, 21, 5], &place]),
        gunshot(100, 5.0)
    );
    assert_eq!(
        shots(Game::QuakeWorld, &[&[23, 2, 5], &place]),
        gunshot(100, 5.0)
    );
    assert_eq!(
        shots(Game::QuakeWorld, &[&[23, 21], &place]),
        gunshot(20, 1.0)
    );
    let effects = quake().effects(&[&[23, 5, 2, 0], &place, &end]);
    let [Effect::Beam(beam)] = effects.as_slice() else {
        panic!("{effects:?}");
    };
    assert_eq!(beam.kind, BeamKind::Lightning1);
    assert_eq!(
        (beam.entity, beam.start, beam.end),
        (EdictNumber::new(2), PLACE, END)
    );
    assert_eq!(
        quake().effects(&[&[23, 54], &place, &end, &speed, &[44, 1, 9, 1, 16, 0]]),
        [Effect::Cube(Cube {
            effect: None,
            corners: [PLACE, END],
            velocities: [SPEED; 2],
            count: 300.0,
            color: 9,
            fall: Fall::Falls,
            jitter: 2.0,
        })]
    );
    let effects = quake().effects(&[&[23, 56], &place, &end, &speed, &[2, 0, 9]]);
    let [Effect::Weather(snow)] = effects.as_slice() else {
        panic!("{effects:?}");
    };
    assert_eq!((snow.kind, snow.color), (WeatherKind::Snow, 9));
}

// spec FTENET-7.1: every temporary entity that the server's builtins send is read to its end
#[test]
fn every_temporary_entity_is_read_to_its_end() {
    let (place, end, speed) = (at(PLACE), at(END), at(SPEED));
    let places = |kinds: &[u8]| -> Vec<Vec<u8>> {
        let one = |kind: &u8| [&[23, *kind], place.as_slice()].concat();
        kinds.iter().map(one).collect()
    };
    let mut messages = places(&[0, 1, 2, 3, 4, 7, 8, 10, 11, 57, 58, 59, 70, 72, 75, 78]);
    for parts in [
        [&[23, 12], place.as_slice(), &[250, 5]].concat(),
        [&[23, 74], place.as_slice(), &speed, &[255]].concat(),
        [&[23, 77], place.as_slice(), &speed, &[255]].concat(),
        [&[23, 79], place.as_slice(), &speed, &[255]].concat(),
        [&[23, 6, 2, 0], place.as_slice(), &end].concat(),
        [&[23, 9, 2, 0], place.as_slice(), &end].concat(),
        [&[23, 13, 2, 0], place.as_slice(), &end].concat(),
        [&[23, 15], place.as_slice(), &end].concat(),
        [&[23, 50], place.as_slice(), &[1, 254, 127, 7]].concat(),
        [&[23, 51], place.as_slice(), &[1, 254, 127, 7]].concat(),
        [&[23, 52], place.as_slice(), &end, &[16, 0, 9, 0]].concat(),
        [&[23, 53], place.as_slice(), &[255, 0, 127]].concat(),
        [&[23, 55], place.as_slice(), &end, &speed, &[255, 255, 9]].concat(),
        [&[23, 73], place.as_slice(), &[9, 127, 255, 127, 0]].concat(),
        [&[23, 76], place.as_slice(), &end, &speed].concat(),
    ] {
        messages.push(parts);
    }
    for message in messages {
        assert!(!quake().effects(&[&message]).is_empty(), "{message:?}");
    }
    assert_eq!(
        quake().read(&[&[23, 200]]),
        Err(MessageError::TempEntity(200))
    );
}

// spec FTENET-7.3: the settings say how an explosion lights what is near
#[test]
fn an_explosion_is_lit_as_the_settings_say() {
    let light = |client: &mut Client| {
        let effects = client.effects(&[&[23, 3], &at(PLACE)]);
        effects.iter().find_map(|effect| match effect {
            Effect::Flash(flash) => Some((flash.radius, flash.color)),
            _ => None,
        })
    };
    let mut client = quake();
    let bright = light(&mut client).map(|(radius, _)| radius);
    client.settings.explosion_light = 0.5;
    client.settings.explosion_color = SPEED;
    let dim = light(&mut client);
    assert_eq!(dim.map(|(_, color)| color), Some(SPEED));
    assert!(dim.map(|(radius, _)| radius) < bright, "{dim:?}");
    client.settings.explosion_light = 0.0;
    assert_eq!(light(&mut client), None);
}

// spec FTENET-7.4: a temporary entity with its length says whose form it has, and may be several
#[test]
fn a_sized_temporary_entity() {
    let place = at(PLACE);
    let shot = [&[2], place.as_slice()].concat();
    let shots = |client: &mut Client, parts: &[&[u8]]| {
        let told = client.read(parts).unwrap_or_default();
        let is_burst =
            |told: &&ServerMessage| matches!(told, ServerMessage::Effect(Effect::Burst(_)));
        let texts = told.iter().filter_map(|told| match told {
            ServerMessage::Print(text) => Some(String::from_utf8_lossy(text).into_owned()),
            _ => None,
        });
        (
            told.iter().filter(is_burst).count(),
            texts.collect::<String>(),
        )
    };
    let mut world = Client::of(Game::QuakeWorld);
    assert_eq!(
        shots(&mut world, &[&[91, 7, 128], &shot]),
        (1, String::new()),
        "the high bit has Quake's form"
    );
    assert_eq!(
        shots(&mut quake(), &[&[91, 15, 0], &shot, &[23], &shot]),
        (2, String::new())
    );
    let (count, said) = shots(&mut quake(), &[&[91, 9, 0], &shot, &[1, 9]]);
    assert_eq!(count, 1);
    assert_eq!(
        said,
        "Sized temp_entity data too large (next byte 1, 1 bytes unread)\n"
    );
}

// spec FTENET-7.5: a client program is asked first, and has the message when it takes it
#[test]
fn a_program_reads_what_is_its_own() {
    let place = at(PLACE);
    let mut client = quake();
    client.program = ProgramRead::Taken;
    assert_eq!(client.read(&[&[23, 9]]), Ok(Vec::new()));
    assert_eq!(client.read(&[&[83, 9]]), Ok(Vec::new()));
    assert_eq!(client.read(&[&[76, 9]]), Ok(Vec::new()));
    assert_eq!(client.asked.len(), 3);
    client.program = ProgramRead::Declined;
    assert!(!client.effects(&[&[23, 3], &place]).is_empty());
    let skipped = client.read(&[&[90, 2, 0, 7, 7]]);
    let told = b"Unable to parse gamecode packet\n".to_vec();
    assert_eq!(skipped, Ok(vec![ServerMessage::Print(told)]));
    assert_eq!(client.read(&[&[83, 9]]), Err(MessageError::NoEvents(9)));
    client.program = ProgramRead::NoProgram;
    assert_eq!(client.read(&[&[83, 9]]), Err(MessageError::NoProgram));
    assert_eq!(client.read(&[&[92, 9]]), Err(MessageError::NoProgram));
}

// spec FTENET-7.6: a sound has what its first byte says, and is heard when it has a name
#[test]
fn a_sound_is_read() {
    let place = at(PLACE);
    let plain = ClientSound {
        entity: EdictNumber::new(2),
        channel: 1,
        name: b"misc/b.wav".to_vec(),
        place: Some(PLACE),
        velocity: Vec3::ZERO,
        volume: 1.0,
        attenuation: 1.0,
        rate: 1.0,
        flags: 0,
        offset: 0.0,
    };
    let heard = |sound: &ClientSound| Ok(vec![ServerMessage::Sound(sound.clone())]);
    assert_eq!(quake().read(&[&[6, 0, 17, 0, 2], &place]), heard(&plain));
    // The pitch, the time, the speed and two flags of its own, of an entity past 8191.
    let all = [
        6, 0xcf, 0x05, 51, 32, 150, 0xf4, 1, 8, 0, 16, 0, 24, 0, 0, 0x40, 9, 1,
    ];
    let rich = ClientSound {
        entity: EdictNumber::new(0x4000),
        channel: 9,
        name: b"misc/a.wav".to_vec(),
        velocity: SPEED,
        volume: 0.2,
        attenuation: 0.5,
        rate: 1.5,
        flags: 4,
        offset: 0.5,
        ..plain
    };
    assert_eq!(quake().read(&[&all, &place]), heard(&rich));
    let mut world = Client::of(Game::QuakeWorld);
    assert_eq!(world.read(&[&[55, 0, 17, 0, 2], &place]), heard(&plain));
    let silence = ClientSound {
        name: Vec::new(),
        ..plain
    };
    assert_eq!(quake().read(&[&[6, 0, 17, 0, 0], &place]), heard(&silence));
    assert_eq!(quake().read(&[&[6, 0, 17, 0, 9], &place]), Ok(Vec::new()));
    assert_eq!(
        quake().read(&[&[6, 16, 17, 0, 0, 16], &place]),
        Err(MessageError::SoundNumber(4096))
    );
}

// spec FTENET-7.6: a sound that never ends is as loud as `cl_staticsounds` says
#[test]
fn a_static_sound_is_read() {
    let place = at(PLACE);
    let mut client = Client::of(Game::QuakeWorld);
    client.settings.static_sounds = 0.5;
    assert_eq!(
        client.effects(&[&[94, 1], &place, &[2, 255, 192]]),
        [Effect::StaticSound {
            place: PLACE,
            name: b"misc/b.wav".to_vec(),
            volume: 0.5,
            attenuation: 3.0,
        }]
    );
    assert_eq!(client.read(&[&[94, 3]]), Err(MessageError::StaticSound(2)));
}

// spec FTENET-7.7: particles, sprites and the effects that a program calls by number
#[test]
fn particles_are_read() {
    let (place, end) = (at(PLACE), at(END));
    let scatter = |spread| {
        [Effect::Scatter(Scatter {
            place: PLACE,
            spread,
            color: 256,
            kind: 3,
            count: 9,
        })]
    };
    let speeds = [[0, 0, 0x80, 0x3f].repeat(3), [0, 0, 0, 0x40].repeat(3)].concat();
    assert_eq!(
        quake().effects(&[&[63], &place, &speeds, &[0, 1, 9, 3]]),
        scatter(Spread::Between([Vec3::splat(1.0), Vec3::splat(2.0)]))
    );
    assert_eq!(
        quake().effects(&[&[64], &place, &[1, 2, 3, 0, 1, 9, 3]]),
        scatter(Spread::Box(SPEED))
    );
    assert_eq!(
        quake().effects(&[&[65], &place, &[255, 0, 1, 9, 3]]),
        scatter(Spread::Radius(255.0))
    );
    let burst = |bytes: &[u8]| burst_of(&quake().effects(&[&[18], &place, bytes])).cloned();
    let ordinary = burst(&[16, 240, 127, 9, 73]);
    assert_eq!(
        ordinary.as_ref().and_then(|burst| burst.plain),
        Some(PlainParticles {
            color: 73,
            count: 9
        })
    );
    assert_eq!(
        ordinary.and_then(|burst| burst.direction),
        Some(Vec3::new(1.0, -1.0, 7.9375))
    );
    let explosion = burst(&[0, 0, 0, 255, 73]);
    assert_eq!(
        explosion.map(|burst| burst.choices),
        Some(vec![(b"TE_EXPLOSION".to_vec(), 1.0)])
    );
    let sprite = |first_frame| {
        [Effect::Model(ModelEffect {
            name: b"progs/a.spr".to_vec(),
            place: PLACE,
            first_frame,
            frames: 6,
            rate: 10.0,
        })]
    };
    assert_eq!(quake().effects(&[&[74], &place, &[2, 1, 6, 10]]), sprite(1));
    assert_eq!(
        quake().effects(&[&[75], &place, &[2, 0, 0, 1, 6, 10]]),
        sprite(256)
    );
    let mut client = quake();
    let named = client.read(&[&[77, 5, 0x40], b"smoke\0"]);
    let smoke = ServerMessage::EffectName {
        number: 5,
        name: b"smoke".to_vec(),
    };
    assert_eq!(named, Ok(vec![smoke]));
    assert_eq!(
        client.effects(&[&[80, 2, 0, 5, 0], &place, &end]),
        [Effect::Trail(Trail {
            effect: b"smoke".to_vec(),
            start: PLACE,
            end: END,
            seconds: 1.0,
            entity: EdictNumber::new(2),
            plain: PlainTrail::Blood,
        })]
    );
    let count = |client: &mut Client| {
        let effects = client.effects(&[&[81, 5, 0], &place, &end, &[3, 0]]);
        burst_of(&effects).map(|burst| burst.choices.clone())
    };
    let some = |count: f32| Some(vec![(b"smoke".to_vec(), count)]);
    assert_eq!(count(&mut client), some(3.0));
    // 2048 units is one length of the fade past where it begins, and 5120 more than all three.
    client.ears = Some(PLACE + Vec3::new(2048.0, 0.0, 0.0));
    assert_eq!(count(&mut client), some(2.0));
    client.ears = Some(PLACE + Vec3::new(5120.0, 0.0, 0.0));
    assert_eq!(count(&mut client), None);
    client.settings.density_fade = 0.0;
    assert_eq!(count(&mut client), some(3.0));
}

// spec FTENET-7.8: what a server precaches in the middle of a game
#[test]
fn a_late_precache_is_read() {
    let name = || b"a\0".as_slice();
    assert_eq!(
        quake().read(&[&[77, 9, 0], name()]),
        Ok(vec![ServerMessage::Model {
            model: ModelIndex::new(9),
            name: b"a".to_vec()
        }])
    );
    assert_eq!(
        quake().read(&[&[77, 9, 0x80], name()]),
        Ok(vec![ServerMessage::SoundName {
            number: 9,
            name: b"a".to_vec()
        }])
    );
    for (code, told) in [
        ([0, 0], "model index 0 outside range 1...16384"),
        ([0, 0x90], "sound index 4096 outside range 1...4096"),
        ([0, 0x44], "particle index 1024 outside range 1...1024"),
    ] {
        let told = format!("svc_precache: {told}\n").into_bytes();
        assert_eq!(
            quake().read(&[&[77], &code, name()]),
            Ok(vec![ServerMessage::Print(told)])
        );
    }
}

// spec FTENET-7.9: stats, light styles, pictures, portals and brushes
#[test]
fn the_rest_is_read() {
    let stat = |value| Ok(vec![ServerMessage::Stat { stat: 200, value }]);
    let whole = quake().read(&[&[3, 200, 255, 255, 255, 255]]);
    assert_eq!(whole, stat(StatValue::Whole(-1)));
    let number = quake().read(&[&[79, 200, 0, 0, 0, 0x40]]);
    assert_eq!(number, stat(StatValue::Number(2.0)));
    let text = quake().read(&[&[78, 200], b"a b\0"]);
    assert_eq!(text, stat(StatValue::Text(b"a b".to_vec())));

    let style = |bytes: &[u8]| quake().effects(&[&[57], bytes, b"abc\0"]);
    let lit = |number, color: [f32; 3]| {
        [Effect::LightStyle(LightStyle {
            number,
            pattern: b"abc".to_vec(),
            color: color.into(),
        })]
    };
    assert_eq!(style(&[3, 5]), lit(3, [1.0, 0.0, 1.0]));
    assert_eq!(style(&[44, 0x47, 1]), lit(300, [1.0; 3]));
    assert_eq!(style(&[3, 0x82, 0, 2]), lit(3, [0.0, 0.5, 0.0]));

    let picture = |bytes: &[u8]| quake().read(&[bytes]);
    let changed = |change| Ok(vec![ServerMessage::Picture(change)]);
    let (slot, spot) = (b"a".to_vec(), |zone| Spot { zone, x: 1, y: 2 });
    assert_eq!(
        picture(b"\x45\0a\0gfx/b\0\x01\0\x02\0"),
        changed(PictureChange::Show {
            slot: slot.clone(),
            name: b"gfx/b".to_vec(),
            spot: spot(0),
        })
    );
    assert_eq!(
        picture(b"\x46a\0"),
        changed(PictureChange::Hide(slot.clone()))
    );
    assert_eq!(
        picture(b"\x47a\0\x03\x01\0\x02\0"),
        changed(PictureChange::Move {
            slot: slot.clone(),
            spot: spot(3),
        })
    );
    assert_eq!(
        picture(b"\x48a\0gfx/c\0"),
        changed(PictureChange::Change {
            slot,
            name: b"gfx/c".to_vec(),
        })
    );
    for portal in [&[62, 0xe1, 9, 0, 0][..], &[62, 0xe3, 9, 1, 0, 0, 0, 0]] {
        assert_eq!(quake().read(&[portal]), Ok(Vec::new()));
    }
    let starting = ServerMessage::Brushes {
        model: ModelIndex::new(1),
        change: BrushChange::Starting,
    };
    assert_eq!(quake().read(&[&[87, 1, 0, 2]]), Ok(vec![starting]));
    assert_eq!(
        quake().read(&[&[87, 1, 0, 9]]),
        Err(MessageError::BrushCommand(9))
    );
}

// spec FTENET-7.10: a message that ends too early, and one that is not FTEQW's
#[test]
fn a_message_that_is_cut_short() {
    for bytes in [&[74, 1][..], &[79, 1], &[45], &[57, 3, 5]] {
        let read = quake().read(&[bytes]);
        let expected = if bytes == [45] {
            Ok(vec![ServerMessage::Print(b"not FTE's".to_vec())])
        } else {
            Err(MessageError::PastTheEnd)
        };
        assert_eq!(read, expected, "{bytes:?}");
    }
}

/// The registration of effect 1, of style `style` with `looks`.
fn define(client: &mut Client, style: u8, looks: &[u8]) {
    let told = client.read(&[&[67, 255, 1, style], b"glow\0", looks]);
    assert_eq!(told, Ok(Vec::new()));
}

// spec FTENET-8.1: how an effect looks is told once, and each showing has the parts of its style
#[test]
fn an_effect_of_the_program_is_shown() {
    let place = at(PLACE);
    let mut client = quake();
    // A direction, a mark, and a light that fades.
    define(
        &mut client,
        2 | 4 | 8 | 16,
        &[1, 254, 3, 4, 255, 0, 51, 20, 32, 64, 32, 0],
    );
    let effects = client.effects(&[&[67, 1], &place, &[5]]);
    let [
        Effect::Burst(burst),
        Effect::Stain(stain),
        Effect::Flash(flash),
    ] = effects.as_slice()
    else {
        panic!("{effects:?}");
    };
    assert_eq!(burst.choices, [(b"glow".to_vec(), 1.0)]);
    assert_eq!(burst.direction, Some(Vec3::new(0.0, 0.0, 1.0)));
    assert_eq!((stain.place, stain.color), (PLACE, [1, -2, 3]));
    assert_eq!(flash.color, Vec3::new(1.0, 0.0, 0.2));
    assert_eq!(flash.fade, Vec3::new(1.0, 0.5, 0.0));
    // The light's reach is sent in quarters. FTEQW has the mark's size shrink it.
    assert_eq!((flash.radius, flash.seconds, flash.decay), (80.0, 2.0, 2.0));
    assert_eq!(
        client.read(&[&[67, 255, 255]]),
        Err(MessageError::CustomEffect)
    );
}

// spec FTENET-8.2: a beam is a trail, or its count of bursts along the line when it has a way
#[test]
fn an_effect_of_the_program_is_a_beam() {
    let (place, end) = (at(PLACE), at(END));
    let mut client = quake();
    define(&mut client, 128, &[]);
    let effects = client.effects(&[&[67, 1], &place, &end]);
    let [Effect::Trail(trail)] = effects.as_slice() else {
        panic!("{effects:?}");
    };
    assert_eq!((trail.start, trail.end), (PLACE, END));
    define(&mut client, 128 | 32 | 1, &[]);
    let effects = client.effects(&[&[67, 1], &place, &end, &[7], &at(SPEED)]);
    assert_eq!(effects.len(), 7);
    let Some(Effect::Burst(burst)) = effects.first() else {
        panic!("{effects:?}");
    };
    assert_eq!((burst.place, burst.direction), (PLACE, Some(SPEED)));
}

// spec FTENET-8.3: one that stays is shown again and again until its entity's is taken away
#[test]
fn an_effect_that_stays() {
    let place = at(PLACE);
    let mut client = quake();
    define(&mut client, 64, &[]);
    assert_eq!(client.effects(&[&[67, 1, 2, 0], &place]), []);
    let shown = |client: &mut Client, now| {
        let effects = client.reader.staying_effects(now, &mut || 0);
        effects.len()
    };
    assert_eq!(shown(&mut client, 1.0), 1);
    assert_eq!(shown(&mut client, 1.01), 0, "it is too soon");
    assert_eq!(shown(&mut client, 1.02), 1);
    assert_eq!(shown(&mut client, 0.5), 1, "the clock went back");
    assert_eq!(client.effects(&[&[67, 1, 3, 128]]), []);
    assert_eq!(shown(&mut client, 2.0), 1, "another entity's");
    assert_eq!(client.effects(&[&[67, 1, 2, 128]]), []);
    assert_eq!(shown(&mut client, 3.0), 0);
}

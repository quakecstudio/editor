// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap is a failed test"
)]

use qs_sim::Message;
use qs_units::{Bounds, Vec3};

use super::EffectSettings;
use crate::Random;
use crate::client::fteqw::FteqwSettings;
use crate::client::fteqw::tests::{QUAKE, in_a_level, late_name};
use crate::client::{CLIENT_BEAM_MODELS, CLIENT_MAX_BEAMS};
use crate::fitz_tests::{NoRandom, TestModels, msg, serverinfo};
use crate::models::{FrameInfo, ModelInfo, ModelKind, Models};
use crate::particles::classic::Classic;
use crate::scene::SceneEntity;
use crate::{Client, Event, ExplosionSprite, MissionPacks, ParseError, SoundRef};

const TIME: i32 = 7;
const PARTICLES: i32 = 18;
const TEMP_ENTITY: i32 = 23;
const SET_VIEW: i32 = 5;
const SIZED: i32 = 91;
const EFFECT: i32 = 74;
const TRAIL: i32 = 80;
const POINT: i32 = 81;
const PLAIN_POINT: i32 = 82;
pub(in crate::client::fteqw) const PLACE: Vec3 = Vec3::new(8.0, 16.0, 24.0);
const SPRITE: &str = "progs/s_explod.spr";

/// The test's models, and the ones of FTE's effects.
pub(in crate::client::fteqw) struct EffectModels;

impl Models for EffectModels {
    fn describe(&mut self, name: &str) -> Option<ModelInfo> {
        if name == SPRITE {
            return Some(ModelInfo {
                kind: ModelKind::Sprite { frames: 3 },
                ..ModelInfo::brush()
            });
        }
        if CLIENT_BEAM_MODELS.contains(&name) {
            let frame = FrameInfo {
                first_pose: 0,
                poses: 1,
                interval: 0.0,
            };
            return Some(ModelInfo {
                kind: ModelKind::Alias {
                    frames: vec![frame],
                },
                bounds: Bounds::at(Vec3::ZERO),
                ..ModelInfo::brush()
            });
        }
        TestModels.describe(name)
    }

    fn load(&mut self, _name: &str) -> Option<Vec<u8>> {
        None
    }
}

/// Plays a client to the server's time `time`, with the message that `write` writes.
pub(in crate::client::fteqw) fn play(
    client: &mut Client,
    time: f32,
    write: impl FnOnce(&mut Message),
) -> Result<Vec<Event>, ParseError> {
    let mut clock = msg(QUAKE);
    clock.write_byte(TIME);
    clock.write_float(time);
    client.frame(10.0, &[clock.take()], &mut EffectModels, &mut NoRandom)?;
    let mut message = msg(QUAKE);
    write(&mut message);
    client.frame(0.0, &[message.take()], &mut EffectModels, &mut NoRandom)
}

/// A client at the time 1 that has the effects' models.
pub(in crate::client::fteqw) fn at_one() -> Client {
    let mut client = Client::new(MissionPacks::Standard).on_fteqw_server();
    let start = serverinfo(QUAKE);
    client
        .frame(0.0, &[start], &mut EffectModels, &mut NoRandom)
        .unwrap();
    play(&mut client, 1.0, |_| {}).unwrap();
    client
}

pub(in crate::client::fteqw) fn write_place(message: &mut Message, place: Vec3) {
    for part in place.get() {
        message.write_coord(part);
    }
}

/// Shows temporary entity `kind` at [`PLACE`] with the bytes `more`.
fn show(client: &mut Client, kind: i32, more: &[u8]) -> Vec<Event> {
    play(client, 1.0, |message| {
        message.write_byte(TEMP_ENTITY);
        message.write_byte(kind);
        write_place(message, PLACE);
        message.write_bytes(more);
    })
    .unwrap()
}

/// The models of the name `name` that are drawn.
fn drawn(client: &mut Client, name: &str) -> Vec<SceneEntity> {
    let at = client.model_names().iter().position(|other| other == name);
    let at = at.unwrap();
    let scene = client.scene();
    let entities = scene.entities.into_iter();
    entities.filter(|entity| entity.model.get() == at).collect()
}

fn heard(events: &[Event]) -> Vec<&'static str> {
    let names = events.iter().filter_map(|event| match event {
        Event::Sound(start) => match start.sound {
            SoundRef::Name(name) => Some(name),
            SoundRef::Index(_) => None,
        },
        _ => None,
    });
    names.collect()
}

// spec FTENET-7.1: a temporary entity shows particles and is heard
// spec FTENET-7.2: Quake's numbers
#[test]
fn a_temporary_entity_is_shown() {
    for (kind, before, particles, sound) in [
        (0, &[][..], 10, &["weapons/tink1.wav"][..]),
        (1, &[], 20, &["weapons/tink1.wav"]),
        (2, &[], 20, &[]),
        (4, &[], 1024, &["weapons/r_exp3.wav"]),
        (7, &[], 30, &["wizard/hit.wav"]),
        (8, &[], 20, &["hknight/hit.wav"]),
        (3, &[], 1024, &["weapons/r_exp3.wav"]),
        (20, &[], 1024, &["weapons/r_exp3.wav"]),
        (12, &[250, 5], 512, &["weapons/r_exp3.wav"]),
        (10, &[], 1024, &[]),
        (11, &[], 896, &[]),
        (74, &[0, 0, 0, 0, 0, 0, 7], 7, &[]),
        (75, &[], 50, &[]),
    ] {
        let mut client = at_one();
        let events = show(&mut client, kind, before);
        assert_eq!(client.particles().active().len(), particles, "{kind}");
        let sound: Vec<&str> = sound
            .iter()
            .map(|name| {
                // `NoRandom` draws 0, which is a ricochet.
                if *name == "weapons/tink1.wav" {
                    "weapons/ric3.wav"
                } else {
                    name
                }
            })
            .collect();
        assert_eq!(heard(&events), sound, "{kind}");
    }
    let mut client = at_one();
    play(&mut client, 1.0, |message| {
        message.write_bytes(&[23, 21, 3]);
        write_place(message, PLACE);
    })
    .unwrap();
    assert_eq!(client.particles().active().len(), 60);
}

// spec FTENET-7.1: a kind that there is none of ends the game
#[test]
fn an_unknown_temporary_entity_ends_the_game() {
    let error = play(&mut at_one(), 1.0, |message| {
        message.write_bytes(&[23, 99]);
    });
    assert_eq!(error, Err(ParseError::TempEntity(99)));
}

// spec FTENET-11.6: what shows nothing is read whole
#[test]
fn an_effect_that_shows_nothing_is_read() {
    for (kind, length) in [
        (15, 12),
        (76, 18),
        (50, 10),
        (51, 10),
        (52, 16),
        (54, 24),
        (55, 21),
        (56, 21),
    ] {
        let mut client = at_one();
        let events = play(&mut client, 1.0, |message| {
            message.write_bytes(&[23, kind]);
            message.write_bytes(&vec![0; length]);
            message.write_bytes(&late_name(6, "progs/t.mdl"));
        });
        assert_eq!(events, Ok(vec![Event::PrecacheModel]), "{kind}");
        assert_eq!(client.particles().active().len(), 0, "{kind}");
    }
}

/// Has the client show effects as `effects` say.
fn show_as(client: &mut Client, effects: EffectSettings) {
    client.set_fteqw_settings(FteqwSettings {
        effects,
        ..FteqwSettings::default()
    });
}

// spec FTENET-7.3: the light of an explosion and its sprite follow the settings
#[test]
fn an_explosion_has_a_light_and_a_sprite() {
    let light = |kind: i32, more: &[u8], settings: EffectSettings| {
        let mut client = at_one();
        show_as(&mut client, settings);
        show(&mut client, kind, more);
        let lights = client.scene().lights;
        let lights: Vec<_> = lights
            .iter()
            .map(|light| (light.origin, light.radius, light.color))
            .collect();
        (lights, drawn(&mut client, SPRITE).len())
    };
    let usual = EffectSettings::default();
    let small = EffectSettings {
        explosion_light: 0.5,
        explosion_color: Vec3::splat(3.0),
        explosion_sprite: ExplosionSprite::Hidden,
        ..usual
    };
    for (kind, more, settings, radius, color, sprites) in [
        (3, &[][..], usual, 350.0, [4.0, 2.0, 0.5], 0),
        (20, &[], usual, 350.0, [4.0, 2.0, 0.5], 1),
        (20, &[], small, 250.0, [3.0; 3], 0),
        (70, &[], small, 250.0, [4.0, 2.0, 0.5], 0),
        (70, &[], usual, 350.0, [4.0, 2.0, 0.5], 1),
        (12, &[1, 2], small, 350.0, [1.0; 3], 0),
        (53, &[255, 0, 255], usual, 350.0, [0.4, 0.0, 0.4], 0),
        (78, &[], small, 250.0, [2.0, 1.5, 0.75], 0),
        (72, &[], small, 200.0, [2.0; 3], 0),
        (73, &[9, 127, 127, 255, 0], usual, 72.0, [1.0, 2.0, 0.0], 0),
    ] {
        let wanted = (vec![(PLACE, radius, color)], sprites);
        assert_eq!(light(kind, more, settings), wanted, "{kind}");
    }
    let dark = EffectSettings {
        explosion_light: 0.0,
        ..usual
    };
    for kind in [3, 20, 70, 78] {
        assert_eq!(light(kind, &[], dark).0, [], "{kind}");
    }
}

// spec FTENET-7.3: an explosion's light gets smaller, and loses its colours
// spec FTENET-11.4: by what it loses in a second
#[test]
fn the_light_of_an_explosion_gets_smaller() {
    for (kind, more, radius, color) in [
        (3, &[][..], 280.0, EffectSettings::default().explosion_fade),
        (12, &[1, 2], 320.0, Vec3::ZERO),
        (53, &[255, 0, 255], 320.0, Vec3::ZERO),
        (70, &[], 320.0, Vec3::new(0.196, 0.23, 0.12)),
        (72, &[], 100.0, Vec3::ZERO),
        (73, &[9, 127, 127, 127, 127], 57.6, Vec3::ZERO),
        (78, &[], 450.0, Vec3::ZERO),
    ]
    .map(|(kind, more, radius, fade)| (kind, more, radius, fade * 0.1))
    {
        let mut client = at_one();
        show(&mut client, kind, more);
        let before = Vec3::from(client.scene().lights[0].color);
        play(&mut client, 1.1, |_| {}).unwrap();
        let light = client.scene().lights[0];
        assert!(
            (light.radius - radius).abs() < 0.01,
            "{kind} {}",
            light.radius
        );
        let lost = before - Vec3::from(light.color) - color;
        assert!(lost.dot(lost) < 1e-6, "{kind} {lost:?}");
    }
}

// spec FTENET-7.1: an explosion of a tarbaby has no light, and one of Nehahra's has any colour
#[test]
fn the_lights_of_other_explosions() {
    let mut client = at_one();
    show(&mut client, 4, &[]);
    assert_eq!(client.scene().lights, []);
    let mut client = at_one();
    play(&mut client, 1.0, |message| {
        message.write_bytes(&[23, 16]);
        write_place(message, PLACE);
        write_place(message, Vec3::new(10.0, 0.0, 5.0));
    })
    .unwrap();
    assert_eq!(client.scene().lights[0].color, [4.0, 0.0, 2.0]);
}

// spec FTENET-7.3, FTENET-7.7: the settings by their names, FTE's own where there is none
#[test]
fn the_settings_of_effects() {
    let usual = EffectSettings::default();
    assert_eq!(EffectSettings::read(|_| None, |_| None), usual);
    let number = |name: &str| match name {
        "r_explosionlight" => Some(3.0),
        "cl_expsprite" => Some(0.0),
        "cl_part_density_fade_start" => Some(5.0),
        "cl_part_density_fade" => Some(6.0),
        _ => None,
    };
    let text = |name: &str| match name {
        "r_explosionlight_colour" => Some("1 2"),
        "r_explosionlight_fade" => Some(" 0.5 0.25 4 9"),
        _ => None,
    };
    let wanted = EffectSettings {
        explosion_light: 1.0,
        explosion_color: Vec3::new(1.0, 2.0, 0.0),
        explosion_fade: Vec3::new(0.5, 0.25, 4.0),
        explosion_sprite: ExplosionSprite::Hidden,
        density_fade_start: 5.0,
        density_fade: 6.0,
    };
    assert_eq!(EffectSettings::read(number, text), wanted);
}

// spec FTENET-7.4: temporary entities with their length, of one form or the other
#[test]
fn a_temporary_entity_with_its_length() {
    let explosion = |message: &mut Message| {
        message.write_byte(3);
        write_place(message, PLACE);
    };
    for (bits, sprites) in [(0, 2), (0x8000, 0)] {
        let mut client = at_one();
        let events = play(&mut client, 1.0, |message| {
            message.write_byte(SIZED);
            message.write_short(15 | bits);
            explosion(message);
            message.write_byte(TEMP_ENTITY);
            explosion(message);
            message.write_bytes(&late_name(6, "progs/t.mdl"));
        })
        .unwrap();
        assert_eq!(heard(&events).len(), 2);
        assert_eq!(events.last(), Some(&Event::PrecacheModel));
        assert_eq!(drawn(&mut client, SPRITE).len(), sprites, "{bits}");
    }
    for (length, rest, said) in [
        (
            9,
            &[5, 6][..],
            "Sized temp_entity data too large (next byte 5, 1 bytes unread)\n",
        ),
        (
            4,
            &[],
            "Tempentity size did not match parsed size misread a gamecode packet\n",
        ),
    ] {
        let events = play(&mut at_one(), 1.0, |message| {
            let mut own = msg(QUAKE);
            explosion(&mut own);
            own.write_bytes(rest);
            message.write_byte(SIZED);
            message.write_short(length);
            let mut own = own.take();
            own.truncate(usize::try_from(length).unwrap());
            message.write_bytes(&own);
            message.write_bytes(&late_name(6, "progs/t.mdl"));
        })
        .unwrap();
        assert!(events.contains(&Event::Print(said.into())), "{events:?}");
        assert_eq!(events.last(), Some(&Event::PrecacheModel));
    }
}

/// Shows effect `name` at a place, `count` of it.
fn burst(client: &mut Client, name: &str, place: Vec3, count: i32) {
    play(client, 1.0, |message| {
        message.write_bytes(&late_name(0x4005, name));
        message.write_byte(POINT);
        message.write_short(5);
        write_place(message, place);
        write_place(message, Vec3::ZERO);
        message.write_short(count);
    })
    .unwrap();
}

// spec FTENET-7.7: an effect by its number, with fewer particles far away
// spec FTENET-7.8: the server gives an effect its number
// spec FTENET-11.1: an effect without a name that the client has is plain particles
#[test]
fn an_effect_by_its_number() {
    let shown = |name: &str, x: f32, count: i32, settings: EffectSettings| {
        let mut client = at_one();
        show_as(&mut client, settings);
        burst(&mut client, name, Vec3::new(x, 0.0, 0.0), count);
        client.particles().active().len()
    };
    let usual = EffectSettings::default();
    let whole = EffectSettings {
        density_fade: 0.0,
        ..usual
    };
    let near = EffectSettings {
        density_fade_start: 100.0,
        density_fade: 100.0,
        ..usual
    };
    for (name, x, count, settings, particles) in [
        ("TE_QWGUNSHOT", 0.0, 3, usual, 60),
        ("te_lightningblood", 0.0, 2, usual, 100),
        ("smoke", 0.0, 3, usual, 15),
        ("tr_rocket", 0.0, 3, usual, 15),
        ("te_qwblood", 300.0, 3, usual, 60),
        ("te_qwblood", 300.0, 3, near, 20),
        ("te_qwblood", 300.0, 1, near, 0),
        ("te_qwblood", 3000.0, 1, whole, 20),
        ("smoke", 300.0, 1, near, 0),
    ] {
        assert_eq!(shown(name, x, count, settings), particles, "{name} {x}");
    }
    let mut client = at_one();
    play(&mut client, 1.0, |message| {
        message.write_bytes(&late_name(0x4005, "te_qwblood"));
        message.write_byte(PLAIN_POINT);
        message.write_short(5);
        write_place(message, PLACE);
    })
    .unwrap();
    assert_eq!(client.particles().active().len(), 20);
    // A name that the client does not have takes the place of one that it has.
    burst(&mut client, "smoke", PLACE, 1);
    assert_eq!(client.particles().active().len(), 35);
}

// spec FTENET-7.8: an effect's number out of range is said
#[test]
fn an_effects_number_out_of_range() {
    let events = play(&mut at_one(), 1.0, |message| {
        message.write_bytes(&late_name(0x4000 + 1024, "te_qwblood"));
    });
    let said = "svc_precache: particle index 1024 outside range 1...1024\n";
    assert_eq!(events, Ok(vec![Event::Print(said.into())]));
}

// spec FTENET-11.1: the names, in any case of letters
#[test]
fn the_names_of_effects() {
    for (name, effect) in [
        ("TE_Explosion", Some(Classic::Explosion)),
        ("tr_vorespike", Some(Classic::Voor)),
        (
            "TE_EXPLOSION2_250_5",
            Some(Classic::Explosion2 {
                first: 250,
                colors: 5,
            }),
        ),
        ("te_explosion2_256_5", None),
        ("te_explosion2_25", None),
        ("te_explosion2_", None),
        ("te_explosion3", None),
        ("", None),
    ] {
        assert_eq!(Classic::named(name.as_bytes()), effect, "{name}");
    }
}

/// Shows the effect `name` from `start` to `end` along the x axis, as `entity`'s.
fn trail(client: &mut Client, name: &str, entity: i32, (start, end): (f32, f32)) {
    play(client, 1.0, |message| {
        message.write_bytes(&late_name(0x4005, name));
        message.write_byte(TRAIL);
        message.write_short(entity);
        message.write_short(5);
        write_place(message, Vec3::new(start, 0.0, 0.0));
        write_place(message, Vec3::new(end, 0.0, 0.0));
    })
    .unwrap();
}

// spec FTENET-11.2: a trail has a particle for each step, and goes on from the last
#[test]
fn a_trail_goes_on_from_the_last() {
    for (name, entity, particles) in [
        ("tr_grenade", 2, [3, 7]),
        // What the world leaves is not kept.
        ("tr_grenade", 0, [3, 6]),
        ("tr_altrocket", 2, [7, 14]),
        ("tr_slightblood", 2, [1, 3]),
        ("tr_knightspike", 2, [3, 7]),
        ("smoke", 2, [3, 7]),
        // An effect that is no trail.
        ("te_qwblood", 2, [20, 40]),
    ] {
        let mut client = at_one();
        let counts = [(0.0, 11.0), (11.0, 22.0)].map(|way| {
            trail(&mut client, name, entity, way);
            client.particles().active().len()
        });
        assert_eq!(counts, particles, "{name} {entity}");
    }
    let mut client = at_one();
    trail(&mut client, "tr_wizspike", 2, (5.0, 5.0));
    assert_eq!(client.particles().active().len(), 0);
}

// spec FTENET-11.2: each particle is a step from the last, and a burst is at the trail's end
#[test]
fn the_places_of_a_trail() {
    let places = |name: &str| -> Vec<f32> {
        let mut client = at_one();
        trail(&mut client, name, 2, (0.0, 10.0));
        trail(&mut client, name, 2, (10.0, 20.0));
        let active = client.particles().active();
        let mut places: Vec<f32> = active.iter().map(|one| one.origin.x()).collect();
        places.sort_by(f32::total_cmp);
        places
    };
    assert_eq!(places("tr_knightspike"), [0.0, 3.0, 6.0, 9.0, 12.0, 15.0]);
    let (least, most) = (-18.0 + 10.0, 18.0 + 20.0);
    assert!(
        places("te_qwblood")
            .iter()
            .all(|x| (least..most).contains(x))
    );
}

/// A beam of `entity` along the x axis.
fn beam(client: &mut Client, entity: i32, y: f32) {
    play(client, 1.0, |message| {
        message.write_bytes(&[23, 5]);
        message.write_short(entity);
        write_place(message, Vec3::new(0.0, y, 0.0));
        write_place(message, Vec3::new(60.0, y, 0.0));
    })
    .unwrap();
}

// spec FTENET-11.3: a beam is a row of models, and a new one of an entity takes the last one's place
#[test]
fn an_entity_has_one_beam() {
    let mut client = at_one();
    let bolts = |client: &mut Client| drawn(client, "progs/bolt.mdl").len();
    beam(&mut client, 5, 0.0);
    assert_eq!(bolts(&mut client), 2);
    beam(&mut client, 5, 8.0);
    assert_eq!(bolts(&mut client), 2);
    beam(&mut client, 6, 0.0);
    assert_eq!(bolts(&mut client), 4);
    beam(&mut client, 0, 0.0);
    beam(&mut client, 0, 8.0);
    assert_eq!(bolts(&mut client), 8);
    play(&mut client, 1.3, |_| {}).unwrap();
    assert_eq!(bolts(&mut client), 0);
    // A beam that names a model of its own is the lightning of the second kind.
    let mut client = at_one();
    play(&mut client, 1.0, |message| {
        message.write_bytes(b"\x17\x11progs/other.mdl\0\x05\0");
        write_place(message, Vec3::ZERO);
        write_place(message, Vec3::new(60.0, 0.0, 0.0));
    })
    .unwrap();
    assert_eq!(drawn(&mut client, "progs/bolt2.mdl").len(), 2);
    // There is room for more than id's client has.
    let mut client = at_one();
    let most = i32::try_from(CLIENT_MAX_BEAMS).unwrap();
    for entity in 10..=10_i32.saturating_add(most) {
        beam(&mut client, entity, 0.0);
    }
    let shown = bolts(&mut client);
    assert_eq!(shown, CLIENT_MAX_BEAMS.saturating_add(1).saturating_mul(2));
}

// spec FTENET-11.3: a beam of the client's own player starts where the player is
#[test]
fn a_players_own_beam_starts_at_the_player() {
    let mut client = at_one();
    beam(&mut client, 5, 100.0);
    let starts = |client: &mut Client| drawn(client, "progs/bolt.mdl")[0].origin;
    assert_eq!(starts(&mut client), Vec3::new(0.0, 100.0, 0.0));
    play(&mut client, 1.0, |message| {
        message.write_byte(SET_VIEW);
        message.write_short(5);
    })
    .unwrap();
    assert_eq!(starts(&mut client), Vec3::ZERO);
}

// spec FTENET-11.4: a light loses its colours
#[test]
fn a_light_loses_its_colors() {
    let mut client = at_one();
    show_as(
        &mut client,
        EffectSettings {
            explosion_fade: Vec3::new(1.0, 30.0, 0.0),
            ..EffectSettings::default()
        },
    );
    show(&mut client, 3, &[]);
    play(&mut client, 1.1, |_| {}).unwrap();
    let lights = client.scene().lights;
    let [red, green, blue] = lights.first().unwrap().color;
    assert!((red - 3.9).abs() < 1e-3, "{red}");
    assert_eq!([green, blue], [0.0, 0.5]);

    // A color that does not fade stays, even one that darkens.
    let mut client = at_one();
    show_as(
        &mut client,
        EffectSettings {
            explosion_color: Vec3::splat(-1.0),
            explosion_fade: Vec3::new(1.0, 0.0, 0.0),
            ..EffectSettings::default()
        },
    );
    show(&mut client, 3, &[]);
    play(&mut client, 1.1, |_| {}).unwrap();
    let lights = client.scene().lights;
    assert_eq!(lights.first().unwrap().color, [0.0, -1.0, -1.0]);
}

// spec FTEBI-27.5: Quake's own particles, by their place, direction, count and color
#[test]
fn the_particles_of_quake_are_shown() {
    for (count, shown) in [(3, 3), (255, 1024)] {
        let mut client = at_one();
        play(&mut client, 1.0, |message| {
            message.write_byte(PARTICLES);
            write_place(message, PLACE);
            message.write_bytes(&[16, 32, 0, count, 73]);
        })
        .unwrap();
        let scene = client.scene().particles;
        assert_eq!(scene.len(), shown, "{count}");
        let active = client.particles().active();
        for (particle, seen) in active.iter().zip(&scene) {
            assert_eq!(particle.origin, seen.origin);
            assert_eq!(particle.color, i32::from(seen.color));
        }
        if count < 255 {
            assert_eq!(active[0].velocity, Vec3::new(15.0, 30.0, 0.0));
            assert_eq!(active[0].color, 72);
        }
    }
}

// spec FTENET-11.1: a muzzle flash is a light ahead of its place
#[test]
fn a_muzzle_flash_is_a_light() {
    let mut client = at_one();
    play(&mut client, 1.0, |message| {
        message.write_bytes(&late_name(0x4005, "te_muzzleflash"));
        message.write_byte(POINT);
        message.write_short(5);
        write_place(message, PLACE);
        write_place(message, Vec3::new(0.0, 0.0, 1.0));
        message.write_short(1);
    })
    .unwrap();
    assert_eq!(client.particles().active().len(), 0);
    let lights = client.scene().lights;
    let light = lights.first().unwrap();
    assert_eq!(light.origin, PLACE + Vec3::new(0.0, 0.0, 15.0));
    assert_eq!((light.radius, light.minlight), (200.0, 32.0));

    play(&mut client, 1.05, |_| {}).unwrap();
    let lights = client.scene().lights;
    let light = lights.first().unwrap();
    assert!((light.radius - 150.0).abs() < 0.1, "{}", light.radius);
    for (color, wanted) in light.color.into_iter().zip([1.425, 1.2625, 0.98125]) {
        assert!((color - wanted).abs() < 1e-3, "{color} {wanted}");
    }
}

/// `rand ()` that is always 33.
struct Draws33;

impl Random for Draws33 {
    fn rand(&mut self) -> i32 {
        33
    }
}

// spec FTENET-11.1: a muzzle flash is up to 31 units larger, whatever its count
#[test]
fn a_muzzle_flash_differs_in_size() {
    let mut client = at_one();
    burst(&mut client, "te_muzzleflash", PLACE, 0);
    assert_eq!(client.scene().lights.len(), 1);

    let mut client = at_one();
    let places = (PLACE, Vec3::ZERO);
    client.show_burst(Classic::MuzzleFlash, places, 1.0, &mut Draws33);
    play(&mut client, 1.0, |_| {}).unwrap();
    let lights = client.scene().lights;
    assert_eq!(
        lights.first().unwrap().radius.to_bits(),
        f32::to_bits(201.0)
    );
}

// spec FTENET-7.7: how far an effect is counts from the eyes
#[test]
fn particles_fade_by_their_distance_from_the_eyes() {
    let mut client = at_one();
    show_as(
        &mut client,
        EffectSettings {
            density_fade_start: 100.0,
            density_fade: 100.0,
            ..EffectSettings::default()
        },
    );
    play(&mut client, 1.0, |message| {
        message.write_bytes(&late_name(0x4005, "te_qwblood"));
    })
    .unwrap();
    client.drawn.view.origin = Vec3::new(300.0, 0.0, 0.0);
    let mut message = msg(QUAKE);
    message.write_byte(POINT);
    message.write_short(5);
    write_place(&mut message, Vec3::new(300.0, 0.0, 0.0));
    write_place(&mut message, Vec3::ZERO);
    message.write_short(1);
    let sent = [message.take()];
    client
        .frame(0.0, &sent, &mut EffectModels, &mut NoRandom)
        .unwrap();
    assert_eq!(client.particles().active().len(), 20);
}

/// Shows `frames` frames of model `name` from `first` on, 10 in a second.
fn run_model(client: &mut Client, name: &str, wide: bool, (first, frames): (i32, i32)) {
    play(client, 1.0, |message| {
        message.write_bytes(&late_name(6, name));
        message.write_byte(if wide {
            EFFECT.saturating_add(1)
        } else {
            EFFECT
        });
        write_place(message, PLACE);
        for number in [6, first] {
            if wide {
                message.write_short(number);
            } else {
                message.write_byte(number);
            }
        }
        message.write_byte(frames);
        message.write_byte(10);
    })
    .unwrap();
}

// spec FTENET-11.5: a sprite runs through its frames once, and then gets smaller
#[test]
fn a_sprite_runs_through_its_frames() {
    for (wide, first, frames) in [(false, 1, 2), (true, 1, 2), (false, 1, 0)] {
        let mut client = at_one();
        run_model(&mut client, SPRITE, wide, (first, frames));
        let mut seen = Vec::new();
        for time in [1.05, 1.15, 1.25, 1.35] {
            play(&mut client, time, |_| {}).unwrap();
            let shown = drawn(&mut client, SPRITE);
            seen.push(shown.first().map(|shown| {
                assert_eq!(shown.origin, PLACE);
                (shown.frame, shown.scale.decode())
            }));
        }
        let wanted = [Some((1, 1.0)), Some((1, 1.0)), Some((2, 0.5)), None];
        assert_eq!(seen, wanted, "{wide} {frames}");
    }
}

// spec FTENET-11.5: any other model fades out
#[test]
fn a_model_fades_out() {
    let mut client = at_one();
    run_model(&mut client, "progs/t.mdl", false, (0, 2));
    for (time, alpha, poses) in [(1.05, 0.75, [0, 0]), (1.15, 0.25, [0, 1])] {
        play(&mut client, time, |_| {}).unwrap();
        let shown = drawn(&mut client, "progs/t.mdl");
        let shown = shown.first().unwrap();
        assert!((shown.alpha.decode() - alpha).abs() < 0.01, "{time}");
        let blend = shown.poses.unwrap();
        assert_eq!([blend.previous, blend.current], poses, "{time}");
        assert!((blend.blend - 0.5).abs() < 0.01, "{time}");
    }
    play(&mut client, 1.25, |_| {}).unwrap();
    assert!(drawn(&mut client, "progs/t.mdl").is_empty());
}

// spec FTENET-11.5: models are drawn up to the client's limit of entities
#[test]
fn no_more_models_than_the_limit_are_drawn() {
    let mut client = at_one();
    for _ in 0..3 {
        run_model(&mut client, SPRITE, false, (0, 2));
    }
    client.limits.visedicts = 2;
    play(&mut client, 1.05, |_| {}).unwrap();
    assert_eq!(drawn(&mut client, SPRITE).len(), 2);
}

// spec FTENET-7.9: Hexen II's particles are read, and the classic particles show none
#[test]
fn particles_of_hexen2_are_read() {
    for (cmd, length) in [(63, 34), (64, 13), (65, 11)] {
        let mut client = in_a_level();
        let events = play(&mut client, 1.0, |message| {
            message.write_byte(cmd);
            message.write_bytes(&vec![200; length]);
            message.write_bytes(&late_name(6, "progs/t.mdl"));
        });
        assert_eq!(events, Ok(vec![Event::PrecacheModel]), "{cmd}");
        assert_eq!(client.particles().active().len(), 0);
    }
}

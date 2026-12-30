// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: an entity that is not drawn fails the test"
)]

use qc_edict::EdictNumber;
use qs_mdl::animated::{BoneMatrix, FrameState};
use qs_units::Vec3;

use super::{Flicker, Leaning, LinkContext, LinkSettings, Linked, LinkedModel, LinkedModels};
use crate::fteqw::client_program::{ClothesColor, DrawnAs};
use crate::fteqw::deltas::SentEntities;
use crate::fteqw::sent::SentEntity;
use crate::fteqw::surfaces::ModelIndex;
use crate::fteqw::tracks::{TrackSettings, Tracks};

const NUMBER: EdictNumber = EdictNumber::new(3);
const HOLDER: EdictNumber = EdictNumber::new(9);
/// Model 4 turns, 5 is a rocket, 6 has an effect and 7 a tag 10 units up.
const TURNING: u16 = 4;
const ROCKET: u16 = 5;
const SMOKING: u16 = 6;
const TAGGED: u16 = 7;

struct Models;

impl LinkedModels for Models {
    fn model(&self, number: ModelIndex) -> Option<LinkedModel> {
        let number = u16::try_from(number.index()).ok()?;
        (number < 10).then(|| LinkedModel {
            name: format!("progs/{number}.mdl"),
            leaning: Leaning::AsMeshes,
            flags: match number {
                TURNING => 8,
                ROCKET => 1,
                _ => 0,
            },
            trail: None,
            steady_effect: (number == SMOKING).then(|| b"smoke".to_vec()),
        })
    }

    fn tag(&self, number: ModelIndex, tag: u16, _: &FrameState<'_>) -> Option<BoneMatrix> {
        let is_known = number.index() == usize::from(TAGGED) && tag == 1;
        let [x, y, z] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let axes = [x.into(), y.into(), z.into()];
        is_known.then(|| BoneMatrix::from_columns(axes, Vec3::new(0.0, 0.0, 10.0)))
    }
}

fn entity() -> SentEntity {
    SentEntity {
        entity: NUMBER,
        model: 2,
        ..SentEntity::default()
    }
}

struct Frames {
    viewer: EdictNumber,
    without: Vec<EdictNumber>,
    settings: LinkSettings,
}

impl Default for Frames {
    fn default() -> Self {
        Self {
            viewer: EdictNumber::new(1),
            without: Vec::new(),
            settings: LinkSettings {
                flicker: 0.0,
                ..LinkSettings::default()
            },
        }
    }
}

impl Frames {
    fn context(&self, run: impl FnOnce(&LinkContext<'_>) -> Linked) -> Linked {
        let row = |row: u8| ClothesColor::Row(row);
        run(&LinkContext {
            time: 2.0,
            server_time: 1.1,
            viewer: self.viewer,
            without: &self.without,
            clothes: &[[row(3), row(4)]],
            player_model: Some(8),
            models: &Models,
            settings: &self.settings,
            effects: &[Vec::new(), b"sparks".to_vec()],
        })
    }

    /// What is drawn when the entities have been there for 0.1 s and are told of again.
    fn of(&self, first: &[SentEntity], next: &[SentEntity]) -> Linked {
        let before = SentEntities::default().then(1.0, first);
        let latest = before.then(1.1, next);
        let mut tracks = Tracks::default();
        tracks.advance([&before, &before], 1.0, TrackSettings::default());
        let flicker = Flicker::default();
        self.context(|context| context.link(&before, &mut tracks, flicker));
        tracks.advance([&before, &latest], 1.1, TrackSettings::default());
        self.context(|context| context.link(&latest, &mut tracks, flicker))
    }

    fn one(&self, sent: &SentEntity) -> Linked {
        let all = core::slice::from_ref(sent);
        self.of(all, all)
    }
}

fn one(sent: &SentEntity) -> Linked {
    Frames::default().one(sent)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

// spec FTENET-10.1: an entity is drawn with the size, the tint, the alpha and the skin that it has
#[test]
fn an_entity_has_its_look() {
    let linked = one(&SentEntity {
        skin: 2,
        scale: 32,
        fatness: 8,
        tint: [64, 32, 0],
        glow: [32, 32, 16],
        opacity: 127,
        draw_flags: 1,
        own_light: 9,
        ..entity()
    });
    let [drawn] = linked.entities.try_into().unwrap();
    assert_eq!((drawn.key, drawn.model, drawn.skin), (3, 2, 2));
    assert_eq!(drawn.model_name, "progs/2.mdl");
    assert!(near(drawn.scale, 2.0) && near(drawn.fatness, 0.5));
    assert_eq!(drawn.tint, Some(Vec3::new(2.0, 1.0, 0.0)));
    assert_eq!(drawn.glow, Vec3::new(1.0, 1.0, 0.5));
    assert!(near(drawn.alpha, 0.5));
    assert_eq!((drawn.draw_flags, drawn.own_light), (1, 9));
    let plain = one(&entity()).entities.pop().unwrap();
    assert_eq!(plain.tint, None);
    assert!(near(plain.alpha, 1.0) && near(plain.scale, 1.0));
}

// spec FTENET-10.1: the pitch of a model goes the other way
#[test]
fn a_model_leans() {
    let linked = one(&SentEntity {
        angles: [30.0, 0.0, 0.0],
        ..entity()
    });
    let [forward, ..] = linked.entities.first().unwrap().axes;
    assert!(near(forward.z(), 0.5), "{forward:?}");
}

// spec FTENET-10.1: an entity without a model, one with the effect 16, one without a file and one
// that the client's program draws are not drawn
#[test]
fn some_entities_are_not_drawn() {
    for sent in [
        SentEntity {
            model: 0,
            ..entity()
        },
        SentEntity {
            effects: 16,
            ..entity()
        },
        SentEntity {
            model: 20,
            ..entity()
        },
    ] {
        assert!(one(&sent).entities.is_empty(), "{sent:?}");
    }
    let frames = Frames {
        without: vec![NUMBER],
        ..Frames::default()
    };
    assert!(frames.one(&entity()).entities.is_empty());
}

// spec FTENET-10.2: flags say that an entity is seen by others only, or is in the player's hand
#[test]
fn an_entity_is_drawn_in_its_way() {
    let ways = |render_flags: u8, effects: u32| {
        let linked = one(&SentEntity {
            render_flags,
            effects,
            ..entity()
        });
        linked.entities.first().unwrap().drawn_as
    };
    assert_eq!(ways(0, 0), DrawnAs::default());
    assert!(ways(8, 0).has(DrawnAs::EXTERNAL));
    let weapon = ways(4, 1 << 8);
    for way in [DrawnAs::WEAPON, DrawnAs::NEAR, DrawnAs::STEADY] {
        assert!(weapon.has(way));
    }
    assert!(!ways(0, 1 << 8).has(DrawnAs::STEADY));
    for (effect, way) in [
        (1 << 5, DrawnAs::ADDED),
        (1 << 9, DrawnAs::FULL_BRIGHT),
        (1 << 12, DrawnAs::NO_SHADOW),
        (1 << 13, DrawnAs::THROUGH_WALLS),
    ] {
        assert!(ways(0, effect).has(way));
    }
    let frames = Frames {
        viewer: NUMBER,
        ..Frames::default()
    };
    let own = frames.one(&entity());
    let own = own.entities.first().unwrap();
    assert!(own.drawn_as.has(DrawnAs::EXTERNAL));
}

// spec FTENET-10.2: a colormap is a player's number, or two rows of the palette
#[test]
fn an_entity_wears_colours() {
    let clothes = |colormap: u16, render_flags: u8| {
        let linked = one(&SentEntity {
            colormap,
            render_flags,
            ..entity()
        });
        let drawn = linked.entities.first().unwrap();
        (drawn.player, drawn.shirt, drawn.trousers)
    };
    let row = |row: u8| ClothesColor::Row(row);
    assert_eq!(clothes(1, 0), (Some(0), row(3), row(4)));
    assert_eq!(clothes(0x5c, 32), (None, row(5), row(12)));
    let plain = (None, ClothesColor::SHIRT, ClothesColor::TROUSERS);
    assert_eq!(clothes(0, 0), plain);
    assert_eq!(clothes(2, 0), plain);
}

// spec FTENET-10.3: the lights of `effects`: a colour takes the place of the plain light's own, and
// the light reaches as far as the farthest
#[test]
fn an_entity_glows() {
    let light = |effects: u32| {
        let lights = one(&SentEntity {
            effects,
            ..entity()
        })
        .lights;
        let [light] = lights.try_into().unwrap();
        light
    };
    let dim = light(1 << 3);
    assert!(near(dim.radius, 200.0));
    assert_eq!(dim.color, Vec3::new(2.0, 1.0, 0.5));
    let bright = light(1 << 2 | 1 << 7);
    assert!(near(bright.radius, 400.0) && near(bright.place.z(), 16.0));
    assert_eq!(bright.color, Vec3::new(3.0, 0.5, 0.5));
    let both = light(1 << 6 | 1 << 18);
    assert_eq!(both.color, Vec3::new(1.0, 3.5, 3.5));
    assert!(one(&entity()).lights.is_empty());
}

// spec FTENET-10.3: `r_powerupglow` 0 is for players that do not glow
#[test]
fn a_player_need_not_glow() {
    let lights = |model: u16| {
        let mut frames = Frames::default();
        frames.settings.player_glow = 0.0;
        let sent = SentEntity {
            model,
            effects: 1 << 3,
            ..entity()
        };
        frames.one(&sent).lights.len()
    };
    assert_eq!((lights(8), lights(2)), (0, 1));
}

// spec FTENET-10.3: a light flickers by up to 31 units, 20 times in a second
#[test]
fn a_light_flickers() {
    let mut flicker = Flicker::default();
    let settings = LinkSettings::default();
    flicker.at(1.0, &mut || 60);
    assert!(near(flicker.of(NUMBER, &settings), 31.0));
    flicker.at(1.01, &mut || 0);
    assert!(near(flicker.of(NUMBER, &settings), 31.0));
    flicker.at(1.06, &mut || 0);
    assert!(near(flicker.of(NUMBER, &settings), 3.0));
}

// spec FTENET-10.4: an entity's own light has its colour, radius and style
#[test]
fn an_entity_has_its_own_light() {
    let light = |light_flags: u8, light: [u16; 4]| {
        one(&SentEntity {
            light_flags,
            light,
            light_style: 5,
            ..entity()
        })
        .lights
        .pop()
    };
    let own = light(128, [1024, 512, 0, 100]).unwrap();
    assert_eq!(own.color, Vec3::new(1.0, 0.5, 0.0));
    assert!(near(own.radius, 100.0));
    assert_eq!(own.style, 5);
    let plain = light(128, [0; 4]).unwrap();
    assert_eq!(plain.color, Vec3::splat(1.0));
    assert!(near(plain.radius, 350.0));
    assert_eq!(light(2, [1024; 4]), None);
}

// spec FTENET-10.5: an entity that another holds is where the tag is, and turns with it
#[test]
fn an_entity_is_held_at_a_tag() {
    let held = SentEntity {
        origin: Vec3::new(1.0, 0.0, 0.0),
        tag_entity: 9,
        tag: 1,
        ..entity()
    };
    let holder = SentEntity {
        entity: HOLDER,
        model: TAGGED,
        origin: Vec3::new(100.0, 0.0, 0.0),
        angles: [0.0, 90.0, 0.0],
        render_flags: 4,
        colormap: 1,
        ..SentEntity::default()
    };
    let entities = [held, holder];
    let linked = Frames::default().of(&entities, &entities);
    let drawn = linked.entities.first().unwrap();
    let place = drawn.origin;
    assert!(near(place.x(), 100.0) && near(place.y(), 1.0) && near(place.z(), 10.0));
    assert_eq!(drawn.key, 9);
    assert!(drawn.drawn_as.has(DrawnAs::WEAPON));
    assert_eq!(drawn.player, Some(0));
}

fn moving(sent: &SentEntity, x: f32) -> Linked {
    let next = SentEntity {
        origin: Vec3::new(x, 0.0, 0.0),
        movetype: 3,
        ..sent.clone()
    };
    let first = SentEntity {
        movetype: 3,
        ..sent.clone()
    };
    Frames::default().of(&[first], &[next])
}

// spec FTENET-10.6: a rocket leaves a trail behind it and has a light
#[test]
fn a_rocket_leaves_a_trail() {
    let rocket = SentEntity {
        model: ROCKET,
        ..entity()
    };
    let linked = moving(&rocket, 50.0);
    let [trail] = linked.trails.try_into().unwrap();
    assert_eq!(trail.look.effect, b"TR_ROCKET");
    assert_eq!(trail.look.color, Some(109));
    assert!(near(trail.start.x(), 0.0) && near(trail.end.x(), 50.0));
    let [light] = linked.lights.try_into().unwrap();
    assert!(near(light.radius, 200.0) && near(light.place.z(), 1.0));
    let [far] = moving(&rocket, 150.0).trails.try_into().unwrap();
    assert_eq!(far.start, far.end);
}

// spec FTENET-10.6: the flags in `effects` add to those of the model, or take their place
#[test]
fn an_entity_chooses_its_trail() {
    let trail = |sent: SentEntity| {
        let trail = moving(&sent, 50.0).trails.pop();
        trail.map(|trail| String::from_utf8(trail.look.effect).unwrap())
    };
    let of = |model: u16, effects: u32| {
        trail(SentEntity {
            model,
            effects,
            ..entity()
        })
    };
    assert_eq!(of(2, 0), None);
    assert_eq!(of(2, 2 << 24).as_deref(), Some("TR_GRENADE"));
    assert_eq!(of(ROCKET, 1 << 23 | 4 << 24).as_deref(), Some("TR_BLOOD"));
    assert_eq!(of(ROCKET, 1).as_deref(), Some("EF_BRIGHTFIELD"));
    let named = SentEntity {
        trail_effect: 1,
        ..entity()
    };
    assert_eq!(trail(named).as_deref(), Some("sparks"));
}

// spec FTENET-10.7: a model with the flag 8 turns by itself, whatever its angles are
#[test]
fn an_item_turns() {
    let linked = one(&SentEntity {
        model: TURNING,
        angles: [10.0, 20.0, 30.0],
        ..entity()
    });
    let [pitch, yaw, roll] = linked.entities.first().unwrap().angles;
    assert!(near(yaw, 110.0), "{yaw}");
    assert!(near(pitch, 0.0) && near(roll, 0.0));
    let mut frames = Frames::default();
    frames.settings.bobbing = 1.0;
    let bobbing = frames.one(&SentEntity {
        model: TURNING,
        ..entity()
    });
    let height = bobbing.entities.first().unwrap().origin.z();
    assert!((-0.5..=10.5).contains(&height) && height != 0.0);
}

// spec FTENET-10.7: the second model is at the same place, with the same frame
#[test]
fn a_player_holds_a_weapon() {
    let linked = one(&SentEntity {
        second_model: 6,
        frame: 4,
        ..entity()
    });
    let names: Vec<_> = linked
        .entities
        .iter()
        .map(|drawn| &drawn.model_name)
        .collect();
    assert_eq!(names, ["progs/6.mdl", "progs/2.mdl"]);
    let [weapon, player] = linked.entities.try_into().unwrap();
    assert_eq!(weapon.shown, player.shown);
}

// spec FTENET-10.6: an entity's steady effect is its own, else its model's
#[test]
fn an_entity_gives_off_particles() {
    let effect = |sent: SentEntity| one(&sent).steady.pop().map(|steady| steady.effect);
    let of = |model: u16, steady_effect: u16| {
        effect(SentEntity {
            model,
            steady_effect,
            ..entity()
        })
    };
    assert_eq!(of(2, 0), None);
    assert_eq!(of(SMOKING, 0).as_deref(), Some(&b"smoke"[..]));
    assert_eq!(of(SMOKING, 1).as_deref(), Some(&b"sparks"[..]));
}

// spec FTENET-10.8: a static entity has the look that it came with, and gives no light
#[test]
fn a_static_entity_stays() {
    let sent = SentEntity {
        model: SMOKING,
        frame: 5,
        effects: 1 << 3,
        origin: Vec3::new(7.0, 0.0, 0.0),
        ..entity()
    };
    let linked = Frames::default().context(|context| context.link_static(&sent));
    assert!(linked.lights.is_empty());
    assert_eq!(linked.steady.len(), 1);
    let [drawn] = linked.entities.try_into().unwrap();
    assert_eq!(drawn.key, 0);
    assert!(near(drawn.origin.x(), 7.0));
    let shown = drawn.shown.state();
    let [frame, ..] = shown.regular.blends;
    assert_eq!(frame.animation, 5);
    assert!(near(frame.time, 2.0) && near(frame.weight, 1.0));
}

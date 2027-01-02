// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: an entity that is not drawn fails the test"
)]

use std::collections::BTreeMap;

use qc_edict::EdictNumber;
use qc_progs::Game;
use qs_mdl::animated::AnimatedModel;
use qs_sim::protocol::fteqw::EntityState;
use qs_units::{Axis, Vec3};

use super::{EntityTrail, Flicker, Leaning, LinkContext, Linked};
use crate::client::fteqw::entities::SentEntities;
use crate::client::fteqw::settings::LinkSettings;
use crate::client::fteqw::tracks::{TrackSettings, Tracks};
use crate::client::level::Level;
use crate::client::{ModelIndex, Score};
use crate::entity::LerpSettings;
use crate::models::{ModelInfo, ModelKind};
use crate::particles::classic::Classic;
use crate::scene::{EntitySlot, Glare, Mixing, SceneEntity};

const NUMBER: EdictNumber = EdictNumber::new(3);
const HOLDER: EdictNumber = EdictNumber::new(9);
const VIEWER: usize = 1;
/// Model 1 is a part of the map, 4 turns, 5 is a rocket, 7 has bones and 8 is a player's.
const PART: u16 = 1;
const PLAIN: u16 = 2;
const TURNING: u16 = 4;
const ROCKET: u16 = 5;
const BONES: u16 = 7;
const PLAYER: u16 = 8;
const MODELS: u16 = 10;
/// The number of an effect, and of one that the client does not have.
const SPARKS: u16 = 1;
const UNKNOWN: u16 = 2;

fn bones() -> AnimatedModel {
    const FILE: &[u8] =
        include_bytes!("../../../../../../docs/spec/vectors/fte-server/models/bones.iqm");
    AnimatedModel::read("bones.iqm", FILE, &|_| None)
        .unwrap()
        .model
}

fn model(number: u16) -> Option<ModelInfo> {
    let kind = match number {
        0 => return None,
        PART => ModelKind::Brush,
        BONES => return Some(ModelInfo::animated(bones())),
        _ => ModelKind::Alias { frames: Vec::new() },
    };
    Some(ModelInfo {
        kind,
        flags: match number {
            TURNING => 8,
            ROCKET => 1,
            _ => 0,
        },
        ..ModelInfo::brush()
    })
}

fn level() -> Level {
    let name = |number: u16| match number {
        PLAYER => "progs/player.mdl".to_owned(),
        _ => format!("progs/{number}.mdl"),
    };
    let mut lightstyles = vec![b"a".to_vec(); 7];
    lightstyles[6] = b"=0.5".to_vec();
    Level {
        models: (0..MODELS).map(model).collect(),
        model_names: (0..MODELS).map(name).collect(),
        viewentity: VIEWER,
        scores: vec![Score {
            colors: 0x34,
            ..Score::default()
        }],
        lightstyles,
        ..Level::default()
    }
}

fn entity() -> EntityState {
    EntityState {
        entity: NUMBER,
        model: PLAIN,
        ..EntityState::default()
    }
}

struct Frames {
    game: Game,
    level: Level,
    settings: LinkSettings,
}

impl Default for Frames {
    fn default() -> Self {
        Self {
            game: Game::Quake,
            level: level(),
            settings: LinkSettings {
                flicker: 0.0,
                ..LinkSettings::default()
            },
        }
    }
}

impl Frames {
    fn context<T>(&self, run: impl FnOnce(&LinkContext<'_>) -> T) -> T {
        run(&LinkContext {
            time: 2.0,
            server_time: 1.1,
            level: &self.level,
            game: self.game,
            settings: &self.settings,
            lerp: LerpSettings::default(),
            flicker: Flicker::default(),
            effects: &BTreeMap::from([(usize::from(SPARKS), Classic::Explosion)]),
        })
    }

    /// What is drawn when the entities have been there for 0.1 s and are told of again.
    fn of(&self, first: &[EntityState], next: &[EntityState]) -> Linked {
        let before = SentEntities::default().then(1.0, first);
        let latest = before.then(1.1, next);
        let mut tracks = Tracks::default();
        tracks.advance([&before, &before], 1.0, TrackSettings::default());
        self.context(|context| context.link(&before, &mut tracks));
        tracks.advance([&before, &latest], 1.1, TrackSettings::default());
        self.context(|context| context.link(&latest, &mut tracks))
    }

    fn one(&self, sent: &EntityState) -> Linked {
        let all = core::slice::from_ref(sent);
        self.of(all, all)
    }

    fn drawn(&self, sent: &EntityState) -> SceneEntity {
        let linked = self.one(sent);
        assert_eq!(linked.entities.len(), 1, "{sent:?}");
        linked.entities[0].clone()
    }
}

fn one(sent: &EntityState) -> Linked {
    Frames::default().one(sent)
}

fn drawn(sent: &EntityState) -> SceneEntity {
    Frames::default().drawn(sent)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn is_at(place: Vec3, wanted: Vec3) -> bool {
    Axis::ALL
        .iter()
        .all(|axis| near(place[*axis], wanted[*axis]))
}

// spec FTENET-10.1: an entity is drawn with the size, the tint, the alpha and the skin that it has
#[test]
fn an_entity_has_its_look() {
    let sent = EntityState {
        skin: 2,
        scale: 32,
        tint: [64, 32, 0],
        opacity: 127,
        draw_flags: 1,
        own_light: 9,
        ..entity()
    };
    let seen = drawn(&sent);
    assert_eq!((seen.entity.get(), seen.model.get(), seen.skin), (3, 2, 2));
    assert!(near(seen.scale.decode(), 2.0) && near(seen.alpha.decode(), 0.5));
    assert_eq!(seen.paint.tint, [2.0, 1.0, 0.0]);
    assert_eq!(seen.looks, None);
    let plain = drawn(&entity());
    assert_eq!(plain.paint.tint, [1.0; 3]);
    assert!(near(plain.alpha.decode(), 1.0) && near(plain.scale.decode(), 1.0));
    let hexen2 = Frames {
        game: Game::Hexen2,
        ..Frames::default()
    };
    let seen = hexen2.drawn(&sent);
    let looks = seen.looks.unwrap();
    assert_eq!((looks.scale, looks.drawflags, looks.abslight), (200, 1, 9));
    assert!(near(seen.scale.decode(), 1.0));
}

// spec FTENET-10.1: flags say that an entity is as bright as its skin, or adds its light; one that is
// seen through is mixed by its alpha
#[test]
fn an_entity_is_mixed_in_its_way() {
    let paint = |effects: u32, opacity: u8| {
        drawn(&EntityState {
            effects,
            opacity,
            ..entity()
        })
        .paint
    };
    assert_eq!(
        (paint(0, 255).glare, paint(0, 255).mixing),
        (Glare::Lit, Mixing::Over)
    );
    assert_eq!(paint(1 << 9, 255).glare, Glare::Full);
    assert_eq!(paint(1 << 5, 255).mixing, Mixing::Added);
    assert_eq!(paint(1 << 5, 100).mixing, Mixing::Added);
    assert_eq!(paint(0, 100).mixing, Mixing::Through);
    assert_eq!(paint(0, 254).mixing, Mixing::Over);
}

// spec FTENET-10.1: `r_meshpitch` and `r_meshroll` say which way a model leans, and not a part of the
// map
#[test]
fn a_model_leans() {
    let leaning = |model: u16| {
        let angles = [30.0, 40.0, 20.0];
        drawn(&EntityState {
            model,
            angles,
            ..entity()
        })
        .angles
    };
    // The renderer turns a mesh's pitch round, so the same angles have it lean the other way.
    for model in [PART, PLAIN] {
        let angles = leaning(model).map(|axis| axis.rem_euclid(360.0));
        for (axis, wanted) in angles.iter().zip([30.0, 40.0, 20.0]) {
            assert!(near(*axis, wanted), "{model}: {angles:?}");
        }
    }
}

// spec FTENET-10.1: an entity without a model, one with the effect 16, one without a file and a portal
// are not drawn
#[test]
fn some_entities_are_not_drawn() {
    for sent in [
        EntityState {
            model: 0,
            ..entity()
        },
        EntityState {
            effects: 16,
            ..entity()
        },
        EntityState {
            model: 20,
            ..entity()
        },
        EntityState {
            tag: 0xffff,
            ..entity()
        },
    ] {
        let linked = one(&sent);
        assert!(
            linked.entities.is_empty() && linked.held.is_empty(),
            "{sent:?}"
        );
    }
}

// spec FTENET-10.2: one that the player looks out of, or that is for others, is not drawn, and one
// for the player's hand is there
#[test]
fn an_entity_is_drawn_for_who_sees_it() {
    let counts = |render_flags: u8, entity_number: usize| {
        let linked = one(&EntityState {
            render_flags,
            entity: EdictNumber::new(entity_number),
            ..entity()
        });
        (linked.entities.len(), linked.held.len())
    };
    assert_eq!(counts(0, 3), (1, 0));
    assert_eq!(counts(0, VIEWER), (0, 0));
    assert_eq!(counts(8, 3), (0, 0));
    assert_eq!(counts(4, 3), (0, 1));
    let linked = one(&EntityState {
        render_flags: 4,
        origin: Vec3::new(10.0, 0.0, 0.0),
        ..entity()
    });
    let hand = Vec3::new(100.0, 0.0, 0.0);
    let (entity, leaning) = linked.held[0].in_hand(hand, [0.0, 90.0, 0.0]);
    assert_eq!(leaning, Leaning::AsMeshes);
    assert!(is_at(entity.origin, Vec3::new(100.0, 10.0, 0.0)));
    assert!(near(entity.angles[1], 90.0));
}

// spec FTENET-10.2: a colormap is a player's number, or two rows of the palette
#[test]
fn an_entity_wears_colours() {
    let worn = |game: Game, model: u16, colormap: u16, render_flags: u8| {
        let frames = Frames {
            game,
            ..Frames::default()
        };
        let seen = frames.drawn(&EntityState {
            model,
            colormap,
            render_flags,
            ..entity()
        });
        (seen.colormap, seen.paint.colors)
    };
    for game in [Game::Quake, Game::QuakeWorld, Game::Hexen2] {
        assert_eq!(worn(game, PLAIN, 0, 0), (0, None), "{game:?}");
        assert_eq!(worn(game, PLAIN, 2, 0), (0, None), "no such player");
        assert_eq!(worn(game, PLAIN, 0x5c, 32), (0, Some(0x5c)));
    }
    assert_eq!(worn(Game::Quake, PLAIN, 1, 0), (0, Some(0x34)));
    assert_eq!(worn(Game::QuakeWorld, PLAIN, 1, 0), (0, Some(0x34)));
    // QuakeWorld's players have skins of their own, and Hexen II's classes their own colours.
    assert_eq!(worn(Game::QuakeWorld, PLAYER, 1, 0), (1, None));
    assert_eq!(worn(Game::Hexen2, PLAIN, 1, 0), (1, None));
}

// spec FTENET-10.3: the lights of `effects`: a colour takes the place of the plain light's own, and
// the light reaches as far as the farthest
#[test]
fn an_entity_glows() {
    let light = |effects: u32| {
        let lights = one(&EntityState {
            effects,
            ..entity()
        })
        .lights;
        assert_eq!(lights.len(), 1);
        (lights[0].color, lights[0].radius, lights[0].place.z())
    };
    let (color, radius, _) = light(1 << 3);
    assert!(near(radius, 200.0) && is_at(color, Vec3::new(2.0, 1.0, 0.5)));
    let (color, radius, height) = light(1 << 2 | 1 << 7);
    assert!(near(radius, 400.0) && near(height, 16.0));
    assert!(is_at(color, Vec3::new(3.0, 0.5, 0.5)));
    let (color, ..) = light(1 << 6 | 1 << 18);
    assert!(is_at(color, Vec3::new(1.0, 3.5, 3.5)));
    assert!(one(&entity()).lights.is_empty());
}

// spec FTENET-10.3: with `r_powerupglow` 0 no player glows
#[test]
fn a_player_need_not_glow() {
    let lights = |model: u16| {
        let mut frames = Frames::default();
        frames.settings.player_glow = 0.0;
        let sent = EntityState {
            model,
            effects: 1 << 3,
            ..entity()
        };
        frames.one(&sent).lights.len()
    };
    assert_eq!((lights(PLAYER), lights(PLAIN)), (0, 1));
}

// spec FTENET-10.3: a light flickers by up to 31 units, 20 times in a second, unless
// `r_lightflicker` is 0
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
    let steady = LinkSettings {
        flicker: 0.0,
        ..settings
    };
    assert!(near(flicker.of(NUMBER, &steady), 0.0));
}

// spec FTENET-10.4: an entity's own light has its colour, radius and style, and one that only glows
// lights nothing
#[test]
fn an_entity_has_its_own_light() {
    let light = |light_flags: u8, light: [u16; 4], light_style: u8| {
        let lights = one(&EntityState {
            light_flags,
            light,
            light_style,
            ..entity()
        })
        .lights;
        lights.first().map(|light| (light.color, light.radius))
    };
    let (color, radius) = light(128, [1024, 512, 0, 100], 0).unwrap();
    assert!(is_at(color, Vec3::new(1.0, 0.5, 0.0)) && near(radius, 100.0));
    let (color, radius) = light(128, [0; 4], 0).unwrap();
    assert!(is_at(color, Vec3::splat(1.0)) && near(radius, 350.0));
    // Style 5 is dark, and style 6 says its brightness itself.
    let (dark, _) = light(128, [1024; 4], 5).unwrap();
    assert!(is_at(dark, Vec3::ZERO));
    let (half, _) = light(128, [1024; 4], 6).unwrap();
    assert!(is_at(half, Vec3::splat(0.5)));
    assert_eq!(light(2, [1024; 4], 0), None);
}

// spec FTENET-10.5: an entity that another holds is where the tag is, or where that one is when it
// has no such tag, and turns with it
// spec FTENET-10.5: what is held by something in the player's hand is in the hand too
#[test]
fn an_entity_is_held_at_a_tag() {
    let held = EntityState {
        origin: Vec3::new(1.0, 0.0, 0.0),
        tag_entity: 9,
        tag: 2,
        ..entity()
    };
    let holder = EntityState {
        entity: HOLDER,
        model: BONES,
        origin: Vec3::new(100.0, 0.0, 0.0),
        angles: [0.0, 90.0, 0.0],
        ..EntityState::default()
    };
    let frames = Frames::default();
    let at = |tag: u16| {
        let held = EntityState {
            tag,
            ..held.clone()
        };
        let entities = [held, holder.clone()];
        let linked = frames.of(&entities, &entities);
        assert_eq!(linked.entities.len(), 2);
        (linked.entities[0].origin, linked.entities[0].angles)
    };
    // It is one unit ahead of the holder, which looks along y.
    let (place, angles) = at(0);
    assert!(is_at(place, Vec3::new(100.0, 1.0, 0.0)) && near(angles[1], 90.0));
    assert_eq!(at(100), (place, angles), "no such tag");
    let before = SentEntities::default().then(1.0, core::slice::from_ref(&holder));
    let mut tracks = Tracks::default();
    tracks.advance([&before, &before], 1.0, TrackSettings::default());
    let shown = tracks.get(HOLDER).unwrap();
    let shown = shown.animation(1.1, LerpSettings::default());
    let tag = bones().tag_place(1, &shown.state()).unwrap();
    let [forward, ..] = tag.columns();
    let from_holder = tag.place() + forward;
    let wanted = Vec3::new(100.0 - from_holder.y(), from_holder.x(), from_holder.z());
    assert!(is_at(at(2).0, wanted), "{:?} {wanted:?}", at(2));
    assert!(!is_at(wanted, place));

    let in_hand = EntityState {
        render_flags: 4,
        colormap: 1,
        ..holder
    };
    let entities = [held, in_hand];
    let linked = frames.of(&entities, &entities);
    assert!(linked.entities.is_empty());
    assert_eq!(linked.held.len(), 2);
    assert_eq!(linked.held[0].entity.paint.colors, Some(0x34));
}

// spec FTENET-10.5: a chain of entities that hold each other ends
#[test]
fn entities_that_hold_each_other_are_drawn() {
    let holds = |number: usize, holder: u32| EntityState {
        entity: EdictNumber::new(number),
        tag_entity: holder,
        ..entity()
    };
    let entities = [holds(3, 4), holds(4, 3)];
    assert_eq!(Frames::default().of(&entities, &entities).entities.len(), 2);
}

fn moving(sent: &EntityState, x: f32) -> Linked {
    let first = EntityState {
        movetype: 3,
        ..sent.clone()
    };
    let next = EntityState {
        origin: Vec3::new(x, 0.0, 0.0),
        ..first.clone()
    };
    Frames::default().of(&[first], &[next])
}

// spec FTENET-10.6: a rocket leaves a trail behind it and has a light, unless it has gone too far
#[test]
fn a_rocket_leaves_a_trail() {
    let rocket = EntityState {
        model: ROCKET,
        ..entity()
    };
    let linked = moving(&rocket, 50.0);
    let trail = EntityTrail {
        entity: EntitySlot::new(3),
        start: Vec3::ZERO,
        end: Vec3::new(50.0, 0.0, 0.0),
        effect: Classic::Rocket,
    };
    assert_eq!(linked.trails, [trail]);
    assert_eq!(linked.lights.len(), 1);
    assert!(near(linked.lights[0].radius, 200.0) && near(linked.lights[0].place.z(), 1.0));
    let far = moving(&rocket, 150.0).trails;
    assert_eq!(far[0].start, far[0].end);
    let lit = EntityState {
        light_flags: 128,
        ..rocket.clone()
    };
    assert_eq!(moving(&lit, 50.0).lights.len(), 1, "its own light alone");
    // One that has only come leaves none.
    let latest = SentEntities::default().then(1.0, &[rocket]);
    let mut tracks = Tracks::default();
    tracks.advance([&latest, &latest], 1.0, TrackSettings::default());
    let linked = Frames::default().context(|context| context.link(&latest, &mut tracks));
    assert!(linked.trails.is_empty() && linked.lights.is_empty());
}

// spec FTENET-10.6: the flags in `effects` add to those of the model, or take their place, and an
// effect of its own comes before both
#[test]
fn an_entity_chooses_its_trail() {
    let trail = |model: u16, effects: u32, trail_effect: u16| {
        let sent = EntityState {
            model,
            effects,
            trail_effect,
            ..entity()
        };
        moving(&sent, 50.0).trails.pop().map(|trail| trail.effect)
    };
    assert_eq!(trail(PLAIN, 0, 0), None);
    assert_eq!(trail(PLAIN, 2 << 24, 0), Some(Classic::Grenade));
    assert_eq!(trail(ROCKET, 1 << 23 | 4 << 24, 0), Some(Classic::Blood));
    assert_eq!(trail(ROCKET, 1, 0), Some(Classic::BrightField));
    assert_eq!(trail(ROCKET, 1 << 21, 0), Some(Classic::Rocket));
    assert_eq!(trail(ROCKET, 0, SPARKS), Some(Classic::Explosion));
    assert_eq!(trail(ROCKET, 0, UNKNOWN), None);
}

// spec FTENET-10.7: a model with the flag 8 turns by itself, whatever its angles are, and bobs with
// `cl_model_bobbing`
#[test]
fn an_item_turns() {
    let item = EntityState {
        model: TURNING,
        angles: [10.0, 20.0, 30.0],
        ..entity()
    };
    let [pitch, yaw, roll] = drawn(&item).angles;
    assert!(near(yaw, 110.0), "{yaw}");
    assert!(near(pitch, 0.0) && near(roll, 0.0));
    let mut frames = Frames::default();
    frames.settings.bobbing = 1.0;
    let height = frames.drawn(&item).origin.z();
    assert!((-0.5..=10.5).contains(&height) && height != 0.0);
    let still = EntityState {
        model: PLAIN,
        ..item
    };
    assert!(near(frames.drawn(&still).origin.z(), 0.0));
}

// spec FTENET-10.7: the second model is at the same place, with the same frame
#[test]
fn a_player_holds_a_weapon() {
    let linked = one(&EntityState {
        second_model: 6,
        frame: 4,
        origin: Vec3::new(5.0, 6.0, 7.0),
        ..entity()
    });
    let seen = linked
        .entities
        .iter()
        .map(|seen| (seen.model.get(), seen.origin, seen.frame, seen.poses));
    let seen: Vec<_> = seen.collect();
    assert_eq!(seen.len(), 2);
    assert_eq!((seen[0].0, seen[1].0), (6, usize::from(PLAIN)));
    assert_eq!(
        (seen[0].1, seen[0].2, seen[0].3),
        (seen[1].1, seen[1].2, seen[1].3)
    );
}

// spec FTENET-10.6: an entity gives off an effect of its own all the time
#[test]
fn an_entity_gives_off_particles() {
    let steady = |steady_effect: u16| {
        let sent = EntityState {
            steady_effect,
            origin: Vec3::new(5.0, 0.0, 0.0),
            ..entity()
        };
        one(&sent).steady.pop()
    };
    assert_eq!((steady(0), steady(UNKNOWN)), (None, None));
    let sparks = steady(SPARKS).unwrap();
    assert_eq!(sparks.effect, Classic::Explosion);
    assert!(is_at(sparks.place, Vec3::new(5.0, 0.0, 0.0)));
    assert!(is_at(sparks.direction, Vec3::new(0.0, 0.0, -1.0)));
}

// spec FTENET-10.8: a static entity has the look that it came with, by the client's own clock
#[test]
fn a_static_entity_stays() {
    let sent = EntityState {
        model: BONES,
        frame: 1,
        effects: 1 << 3,
        origin: Vec3::new(7.0, 0.0, 0.0),
        steady_effect: SPARKS,
        ..entity()
    };
    let linked = Frames::default().context(|context| context.link_static(&sent));
    let (seen, steady) = linked.unwrap();
    assert!(steady.is_some());
    assert_eq!(seen.entity, EntitySlot::NONE);
    assert_eq!(seen.model, ModelIndex::new(usize::from(BONES)));
    assert!(near(seen.origin.x(), 7.0));
    let [frame, ..] = seen.animation.unwrap().regular.blends;
    assert_eq!(frame.animation, 1);
    assert!(near(frame.time, 2.0) && near(frame.weight, 1.0));
    let nothing = EntityState {
        model: 0,
        ..entity()
    };
    let linked = Frames::default().context(|context| context.link_static(&nothing));
    assert_eq!(linked, None);
}

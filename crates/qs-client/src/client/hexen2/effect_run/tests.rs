// SPDX-License-Identifier: GPL-3.0-or-later

//! Hexen II's client effects as they run (H2-21), each started as uHexen2's server writes it.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "test code: a failed unwrap or index is a failed test; the numbers are exact"
)]

use qs_sim::collision::LeafTree;
use qs_sim::protocol::hexen2::{SVC_END_EFFECT, SVC_START_EFFECT};
use qs_sim::{Message, Overflow};
use qs_units::{Axis, Vec3};
use qs_vfs::{Hexen2Edition, MissionPack};

use super::super::Hexen2;
use super::{EffectRun, FlashWay, H2_CLIENT_MODELS, H2_MAX_EFFECT_ENTITIES};
use crate::client::{Client, ModelIndex, ParseError};
use crate::message::{SVC_SERVERINFO, SVC_TIME};
use crate::models::{ModelInfo, ModelKind, Models, Random};
use crate::particles::hexen2::sin_cos;
use crate::tests::devstats::halves;
use core::f32::consts::FRAC_PI_4;

/// Every model is there: a sprite of [`SPRITE_FRAMES`] frames, the rest brush models.
struct Sprites;

/// The frames of each sprite [`Sprites`] gives.
const SPRITE_FRAMES: usize = 3;

impl Models for Sprites {
    fn describe(&mut self, name: &str) -> Option<ModelInfo> {
        Some(if name.ends_with(".spr") {
            ModelInfo {
                kind: ModelKind::Sprite {
                    frames: SPRITE_FRAMES,
                },
                ..ModelInfo::brush()
            }
        } else {
            ModelInfo::brush()
        })
    }

    fn load(&mut self, _name: &str) -> Option<Vec<u8>> {
        Some(Vec::new())
    }
}

/// Only the server's models are there.
struct ServerOnly;

impl Models for ServerOnly {
    fn describe(&mut self, name: &str) -> Option<ModelInfo> {
        SERVER_MODELS.contains(&name).then(ModelInfo::brush)
    }

    fn load(&mut self, _name: &str) -> Option<Vec<u8>> {
        Some(Vec::new())
    }
}

/// `rand ()` always 0.
struct NoRand;

impl Random for NoRand {
    fn rand(&mut self) -> i32 {
        0
    }
}

/// The serverinfo's models, one of which the effects load too.
const SERVER_MODELS: [&str; 2] = ["maps/demo1.bsp", "models/whtsmk1.spr"];

/// The `CE_*` types the tests start.
const CE_QUAKE: i32 = 3;
const CE_WHITE_SMOKE: i32 = 4;
const CE_BG_CIRCLE_EXP: i32 = 8;
const CE_WHITE_FLASH: i32 = 10;
const CE_SM_EXPLOSION: i32 = 15;
const CE_RIDER_DEATH: i32 = 18;
const CE_TELEPORTERPUFFS: i32 = 38;
const CE_SNOW: i32 = 43;
const CE_GRAVITYWELL: i32 = 44;
const CE_CHUNK: i32 = 55;
const CE_LSHOCK: i32 = 58;
const CE_BONESHARD: i32 = 40;
/// `THINGTYPE_GLASS` and `THINGTYPE_WEBS`.
const GLASS: i32 = 17;
const WEBS: i32 = 16;
/// `DRF_TRANSLUCENT`.
const TRANSLUCENT: i32 = 128;

fn one(build: impl FnOnce(&mut Message)) -> Vec<u8> {
    let mut m = Message::new(65536, Overflow::Fatal);
    build(&mut m);
    m.take()
}

/// A client that has read a serverinfo of [`SERVER_MODELS`] with `models`.
fn connected(models: &mut dyn Models) -> Client {
    let mut c = Client::hexen2(Hexen2Edition::Registered, MissionPack::Absent);
    let info = one(|m| {
        m.write_byte(SVC_SERVERINFO);
        m.write_long(19);
        m.write_byte(1);
        m.write_byte(0);
        m.write_string(b"Blackmarsh");
        for model in SERVER_MODELS {
            m.write_string(model.as_bytes());
        }
        m.write_byte(0);
        m.write_byte(0);
    });
    c.frame(0.0, &[info], models, &mut NoRand).unwrap();
    c
}

/// A frame of `dt` whose message moves the server's clock to `time` after `build`'s.
fn tick(c: &mut Client, dt: f32, time: f32, build: impl FnOnce(&mut Message)) {
    let bytes = one(|m| {
        m.write_byte(SVC_TIME);
        m.write_float(time);
        build(m);
    });
    c.frame(dt, &[bytes], &mut Sprites, &mut NoRand).unwrap();
}

/// `svc_start_effect` of `kind` in `slot`, its fields from `fields`.
fn start(slot: i32, kind: i32, fields: impl FnOnce(&mut Message)) -> impl FnOnce(&mut Message) {
    move |m| {
        m.write_byte(SVC_START_EFFECT);
        m.write_byte(slot);
        m.write_byte(kind);
        fields(m);
    }
}

fn coords(m: &mut Message, v: [f32; 3]) {
    for c in v {
        m.write_coord(c);
    }
}

fn floats(m: &mut Message, v: [f32; 3]) {
    for f in v {
        m.write_float(f);
    }
}

fn h2(c: &Client) -> &Hexen2 {
    c.game_state().hexen2().unwrap()
}

/// The effect entities in use.
fn used(c: &Client) -> usize {
    h2(c).effects.entities.iter().flatten().count()
}

/// The visible entities drawing model `name`.
fn drawn(c: &Client, name: &str) -> usize {
    let index = c.level.model_names.iter().position(|n| n == name).unwrap();
    c.drawn
        .entities
        .iter()
        .filter(|e| e.model == ModelIndex::new(index))
        .count()
}

/// A smoke of `kind` in `slot` at `origin`, going `velocity`, a frame each `framelength`.
fn smoke(slot: i32, kind: i32, velocity: [f32; 3], framelength: f32) -> impl FnOnce(&mut Message) {
    start(slot, kind, move |m| {
        coords(m, [1.0, 2.0, 3.0]);
        floats(m, velocity);
        m.write_float(framelength);
        m.write_float(0.0);
    })
}

// spec H2-21.1: the models the effects load join the model list after the server's, each
// once, only those there are
#[test]
fn hexen2_effects_load_their_models_after_the_servers() {
    let c = connected(&mut Sprites);
    assert_eq!(&c.level.model_names[1..=SERVER_MODELS.len()], SERVER_MODELS);
    assert_eq!(
        c.level.model_names.len(),
        1 + SERVER_MODELS.len() + H2_CLIENT_MODELS.len() - 1
    );
    assert_eq!(
        c.level
            .model_names
            .iter()
            .filter(|n| n.as_str() == "models/whtsmk1.spr")
            .count(),
        1
    );
    assert_eq!(c.level.models.len(), c.level.model_names.len());
    let mut c = connected(&mut ServerOnly);
    assert_eq!(c.level.model_names.len(), 1 + SERVER_MODELS.len());
    let bytes = one(|m| start(0, CE_BG_CIRCLE_EXP, |m| coords(m, [0.0; 3]))(m));
    assert_eq!(
        c.frame(0.0, &[bytes], &mut ServerOnly, &mut NoRand),
        Err(ParseError::ModelNotFound("models/xplod29.spr".to_owned()))
    );
}

// spec H2-21.3: a smoke takes one entity at its origin with its sprite, translucent
// spec H2-21.5: it moves by frametime / framelength of its velocity and steps a frame each
// framelength, and is freed past its last frame
#[test]
fn hexen2_smoke_drifts_and_animates() {
    let mut c = connected(&mut Sprites);
    tick(
        &mut c,
        0.0,
        0.0,
        smoke(0, CE_WHITE_SMOKE, [8.0, 0.0, 0.0], 0.25),
    );
    assert_eq!(used(&c), 1);
    let EffectRun::Smoke { entity, .. } = h2(&c).effect(0).unwrap().run else {
        panic!("not a smoke");
    };
    let ent = *h2(&c).effect_entity(entity).unwrap();
    assert_eq!(ent.origin, Vec3::new(1.0, 2.0, 3.0));
    assert_eq!(ent.drawflags, TRANSLUCENT);
    assert_eq!(ent.numframes, 3);
    tick(&mut c, 0.125, 0.125, |_| {});
    let ent = *h2(&c).effect_entity(entity).unwrap();
    assert_eq!(ent.origin, Vec3::new(5.0, 2.0, 3.0));
    assert_eq!(ent.frame, 0);
    assert_eq!(drawn(&c, "models/whtsmk1.spr"), 1);
    tick(&mut c, 0.125, 0.25, |_| {});
    assert_eq!(h2(&c).effect_entity(entity).unwrap().frame, 1);
    tick(&mut c, 0.5, 0.75, |_| {});
    assert_eq!(h2(&c).effect(0).unwrap().kind, 0);
    assert_eq!(used(&c), 0);
    assert_eq!(drawn(&c, "models/whtsmk1.spr"), 0);
}

// spec H2-21.5: a smoke of framelength 0 steps at HX_FRAME_TIME
#[test]
fn hexen2_smoke_of_no_framelength_steps_at_the_frame_time() {
    let mut c = connected(&mut Sprites);
    tick(&mut c, 0.0, 0.0, smoke(0, CE_WHITE_SMOKE, [0.0; 3], 0.0));
    tick(&mut c, 0.0625, 0.0625, |_| {});
    let EffectRun::Smoke { entity, .. } = h2(&c).effect(0).unwrap().run else {
        panic!("not a smoke");
    };
    assert_eq!(h2(&c).effect_entity(entity).unwrap().frame, 1);
}

// spec H2-21.4: a frame of no time runs no effect
#[test]
fn hexen2_effects_wait_for_time() {
    let mut c = connected(&mut Sprites);
    tick(
        &mut c,
        0.0,
        0.0,
        smoke(0, CE_WHITE_SMOKE, [8.0, 0.0, 0.0], 0.25),
    );
    tick(&mut c, 0.0, 0.0, |_| {});
    let EffectRun::Smoke { entity, .. } = h2(&c).effect(0).unwrap().run else {
        panic!("not a smoke");
    };
    assert_eq!(
        h2(&c).effect_entity(entity).unwrap().origin,
        Vec3::new(1.0, 2.0, 3.0)
    );
    assert_eq!(drawn(&c, "models/whtsmk1.spr"), 0);
}

// spec H2-21.5: an explosion steps a frame each HX_FRAME_TIME, the big circle each twice that,
// the time left kept in a float
#[test]
fn hexen2_explosions_step_at_their_rates() {
    let frames = |kind: i32| {
        let mut c = connected(&mut Sprites);
        tick(&mut c, 0.0, 0.0, start(0, kind, |m| coords(m, [0.0; 3])));
        tick(&mut c, 0.125, 0.125, |_| {});
        let effect = h2(&c).effect(0).unwrap();
        let EffectRun::Burst { entity, .. } = effect.run else {
            return None;
        };
        Some(h2(&c).effect_entity(entity).unwrap().frame)
    };
    assert_eq!(frames(CE_SM_EXPLOSION), Some(2));
    assert_eq!(frames(CE_BG_CIRCLE_EXP), Some(1));
}

// spec H2-21.5: the vorpal shock flickers between skins 0 and 1 and loses 10 of its scale a
// frame, freed at 10
#[test]
fn hexen2_shock_flickers_and_shrinks() {
    let mut c = connected(&mut Sprites);
    tick(
        &mut c,
        0.0,
        0.0,
        start(0, CE_LSHOCK, |m| coords(m, [0.0; 3])),
    );
    let EffectRun::Shock { entity } = h2(&c).effect(0).unwrap().run else {
        panic!("not a shock");
    };
    let ent = *h2(&c).effect_entity(entity).unwrap();
    assert_eq!((ent.scale, ent.angles[2], ent.drawflags), (255, 90.0, 3));
    tick(&mut c, 0.125, 0.125, |_| {});
    let ent = *h2(&c).effect_entity(entity).unwrap();
    assert_eq!((ent.skin, ent.scale), (1, 245));
    tick(&mut c, 0.125, 0.25, |_| {});
    assert_eq!(h2(&c).effect_entity(entity).unwrap().skin, 0);
    let mut time = 0.25;
    for _ in 0..22 {
        time += 0.125;
        tick(&mut c, 0.125, time, |_| {});
    }
    assert_eq!(h2(&c).effect_entity(entity).unwrap().scale, 15);
    tick(&mut c, 0.125, time + 0.125, |_| {});
    assert_eq!(h2(&c).effect(0).unwrap().kind, 0);
}

// spec H2-21.5: a flash runs forward to its last frame, then back, and is freed at frame 0
#[test]
fn hexen2_flash_runs_forward_then_back() {
    let mut c = connected(&mut Sprites);
    tick(
        &mut c,
        0.0,
        0.0,
        start(0, CE_WHITE_FLASH, |m| coords(m, [0.0; 3])),
    );
    let mut seen = Vec::new();
    let mut time = 0.0;
    for _ in 0..4 {
        time += 0.0625;
        tick(&mut c, 0.0625, time, |_| {});
        let effect = h2(&c).effect(0).unwrap();
        if let EffectRun::Flash { entity, way, .. } = effect.run {
            seen.push((h2(&c).effect_entity(entity).unwrap().frame, way));
        } else {
            seen.push((effect.kind.into(), FlashWay::Forward));
        }
    }
    assert_eq!(
        seen,
        [
            (1, FlashWay::Forward),
            (2, FlashWay::Forward),
            (1, FlashWay::Back),
            (0, FlashWay::Forward)
        ]
    );
}

// spec H2-21.3: the teleporter's puffs are eight entities sent off at 10 units, 45 degrees
// apart
// spec H2-21.5: they move together by frametime / .05 of their velocity, each on the first's
// frame
#[test]
fn hexen2_teleporter_puffs_spread() {
    let mut c = connected(&mut Sprites);
    tick(
        &mut c,
        0.0,
        0.0,
        start(0, CE_TELEPORTERPUFFS, |m| coords(m, [0.0; 3])),
    );
    assert_eq!(used(&c), 8);
    let EffectRun::Puffs {
        entities, velocity, ..
    } = h2(&c).effect(0).unwrap().run
    else {
        panic!("not puffs");
    };
    assert_eq!(velocity[0], Vec3::new(10.0, 0.0, 0.0));
    let (sin, cos) = sin_cos(FRAC_PI_4);
    assert_eq!(velocity[1], Vec3::new(10.0 * cos, 10.0 * sin, 0.0));
    assert_eq!(velocity[2][Axis::Y], 10.0);
    tick(&mut c, 0.0625, 0.0625, |_| {});
    let ent = *h2(&c).effect_entity(entities[2]).unwrap();
    assert_eq!(ent.frame, 1);
    assert_eq!(ent.origin.y(), (0.0625 / 0.05_f32) * 10.0);
    assert_eq!(drawn(&c, "models/telesmk2.spr"), 8);
}

// spec H2-21.3: a chunk effect takes at most 16 entities, each sent off at the source's
// velocity times .8 plus up to .3, plus -70 to 69 on each axis, its model by `final`
// spec H2-21.5: a chunk that leaves the empty stops; gravity takes 500 a second; it shrinks
// by .7 in its last three frames and the effect ends after 4 seconds
#[test]
fn hexen2_chunks_fly_fall_and_shrink() {
    let mut c = connected(&mut Sprites);
    let chunks = |kind: i32, count: i32| {
        start(1, CE_CHUNK, move |m| {
            coords(m, [0.0; 3]);
            m.write_byte(kind);
            coords(m, [100.0, 0.0, 0.0]);
            m.write_byte(count);
        })
    };
    tick(&mut c, 0.0, 0.0, chunks(GLASS, 40));
    assert_eq!(used(&c), 16);
    let EffectRun::Chunk(run) = h2(&c).effect(1).unwrap().run else {
        panic!("not chunks");
    };
    assert_eq!(run.count, 16);
    assert_eq!(run.velocity[0], Vec3::new(10.0, -70.0, -70.0));
    assert_eq!(run.avel[2], [-425.0; 3]);
    let ent = *h2(&c).effect_entity(run.entities[0]).unwrap();
    // 30 + 100 * (40 / 40.0)
    assert_eq!(ent.scale, 130);
    assert_eq!((ent.skin, ent.drawflags), (0, 0));
    assert_eq!(c.level.model_names[ent.model.get()], "models/shard1.mdl");
    tick(&mut c, 0.0, 0.0, chunks(WEBS, 1));
    let EffectRun::Chunk(webs) = h2(&c).effect(1).unwrap().run else {
        panic!("not chunks");
    };
    assert_eq!(used(&c), 1);
    let ent = *h2(&c).effect_entity(webs.entities[0]).unwrap();
    assert_eq!((ent.skin, ent.drawflags, ent.scale), (3, TRANSLUCENT, 32));
    let mut time = 0.0;
    let mut scales = Vec::new();
    for _ in 0..4 {
        time += 1.0;
        tick(&mut c, 1.0, time, |_| {});
        let ent = *h2(&c).effect_entity(webs.entities[0]).unwrap();
        // No world: every point is solid, so the chunk never moves.
        assert_eq!(ent.origin, Vec3::ZERO);
        scales.push(ent.scale);
    }
    assert_eq!(scales, [32, 22, 15, 10]);
    let EffectRun::Chunk(after) = h2(&c).effect(1).unwrap().run else {
        panic!("not chunks");
    };
    assert_eq!(after.velocity[0], Vec3::new(0.0, 0.0, -500.0));
    tick(&mut c, 1.0, time + 1.0, |_| {});
    assert_eq!(h2(&c).effect(1).unwrap().kind, 0);
    assert_eq!(used(&c), 0);
}

// spec H2-21.2: the effects share 256 entities; an effect that cannot have all it needs is
// freed at once, the ones it took given back
#[test]
fn hexen2_effect_entities_run_out() {
    let mut c = connected(&mut Sprites);
    let per = 16;
    for slot in 0..i32::try_from(H2_MAX_EFFECT_ENTITIES.checked_div(per).unwrap()).unwrap() {
        tick(
            &mut c,
            0.0,
            0.0,
            start(slot, CE_CHUNK, |m| {
                coords(m, [0.0; 3]);
                m.write_byte(GLASS);
                coords(m, [0.0; 3]);
                m.write_byte(16);
            }),
        );
    }
    assert_eq!(used(&c), H2_MAX_EFFECT_ENTITIES);
    tick(
        &mut c,
        0.0,
        0.0,
        start(20, CE_TELEPORTERPUFFS, |m| coords(m, [0.0; 3])),
    );
    assert_eq!(h2(&c).effect(20).unwrap().run, EffectRun::Idle);
    assert_eq!(used(&c), H2_MAX_EFFECT_ENTITIES);
    tick(&mut c, 0.0, 0.0, |m| {
        m.write_byte(SVC_END_EFFECT);
        m.write_byte(0);
    });
    assert_eq!(used(&c), H2_MAX_EFFECT_ENTITIES - per);
    tick(
        &mut c,
        0.0,
        0.0,
        start(20, CE_TELEPORTERPUFFS, |m| coords(m, [0.0; 3])),
    );
    assert_eq!(used(&c), H2_MAX_EFFECT_ENTITIES - per + 8);
}

// spec H2-21.6: an effect started in a slot in use frees the one there first
#[test]
fn hexen2_effect_slot_reused_frees_the_old() {
    let mut c = connected(&mut Sprites);
    tick(
        &mut c,
        0.0,
        0.0,
        start(0, CE_TELEPORTERPUFFS, |m| coords(m, [0.0; 3])),
    );
    assert_eq!(used(&c), 8);
    tick(&mut c, 0.0, 0.0, smoke(0, CE_WHITE_SMOKE, [0.0; 3], 0.25));
    assert_eq!(used(&c), 1);
    tick(
        &mut c,
        0.0,
        0.0,
        start(0, CE_QUAKE, |m| {
            coords(m, [0.0; 3]);
            m.write_float(100.0);
        }),
    );
    assert_eq!(used(&c), 0);
}

// spec H2-21.4: the rider's death turns its particles round a circle of 30, a stage a second,
// the screen white at stage 7 and the effect freed after 13
#[test]
fn hexen2_rider_death_runs_its_stages() {
    let mut c = connected(&mut Sprites);
    tick(
        &mut c,
        0.0,
        0.0,
        start(0, CE_RIDER_DEATH, |m| coords(m, [0.0; 3])),
    );
    let mut time = 0.0;
    for _ in 0..6 {
        time += 1.0;
        tick(&mut c, 1.0, time, |_| {});
    }
    assert!(matches!(
        h2(&c).effect(0).unwrap().run,
        EffectRun::Rider { stage: 6, .. }
    ));
    assert!(!h2(&c).particles.active().is_empty());
    assert_ne!(c.view.shifts[2].color, [255; 3]);
    time += 1.0;
    tick(&mut c, 1.0, time, |_| {});
    assert_eq!(c.view.shifts[2].color, [255; 3]);
    // 256, less the bonus's decay of 100 a second in the same frame's palette update.
    assert_eq!(c.view.shifts[2].percent, 156);
    for _ in 0..6 {
        time += 1.0;
        tick(&mut c, 1.0, time, |_| {});
    }
    assert_eq!(
        h2(&c).effect(0).unwrap().kind,
        u8::try_from(CE_RIDER_DEATH).unwrap()
    );
    tick(&mut c, 1.0, time + 1.0, |_| {});
    assert_eq!(h2(&c).effect(0).unwrap().kind, 0);
}

// spec H2-21.4: the gravity well runs until its lifetime is past
#[test]
fn hexen2_gravity_well_ends_with_its_lifetime() {
    let mut c = connected(&mut Sprites);
    tick(
        &mut c,
        0.0,
        0.0,
        start(0, CE_GRAVITYWELL, |m| {
            coords(m, [0.0; 3]);
            m.write_short(10);
            m.write_float(1.5);
        }),
    );
    tick(&mut c, 1.0, 1.0, |_| {});
    // Twice the frame's time, less 1 once.
    assert_eq!(
        h2(&c).effect(0).unwrap().run,
        EffectRun::Well { time_amount: 1.0 }
    );
    tick(&mut c, 1.0, 2.0, |_| {});
    assert_eq!(h2(&c).effect(0).unwrap().kind, 0);
}

// spec H2-21.5: a bone shard turns by its angular velocity and moves by its velocity, each
// times the frame's time
#[test]
fn hexen2_bone_shard_flies() {
    let mut c = connected(&mut Sprites);
    tick(
        &mut c,
        0.0,
        0.0,
        start(0, CE_BONESHARD, |m| {
            coords(m, [0.0; 3]);
            floats(m, [100.0, 0.0, 0.0]);
            floats(m, [0.0; 3]);
            floats(m, [0.0, 360.0, 0.0]);
        }),
    );
    tick(&mut c, 0.25, 0.25, |_| {});
    let EffectRun::Missile { entity, .. } = h2(&c).effect(0).unwrap().run else {
        panic!("not a missile");
    };
    let ent = *h2(&c).effect_entity(entity).unwrap();
    assert_eq!(ent.origin, Vec3::new(25.0, 0.0, 0.0));
    assert_eq!(ent.angles, [0.0, 90.0, 0.0]);
    assert_eq!(c.level.model_names[ent.model.get()], "models/boneshot.mdl");
}

/// The map of [`halves`], open above z = 0.
struct OpenMap;

impl Models for OpenMap {
    fn describe(&mut self, name: &str) -> Option<ModelInfo> {
        Sprites.describe(name)
    }

    fn load(&mut self, name: &str) -> Option<Vec<u8>> {
        Sprites.load(name)
    }

    fn leafs(&mut self, world: &str) -> Option<LeafTree> {
        assert_eq!(world, SERVER_MODELS[0]);
        Some(LeafTree::new(&halves()))
    }
}

// spec H2-19.6: the client knows the world from the serverinfo on, so snow that starts before
// the host has loaded anything falls, and snow whose top is in the floor stops the client
#[test]
fn snow_falls_as_soon_as_the_serverinfo_is_read() {
    let snowed = |top: f32| {
        let mut c = connected(&mut OpenMap);
        let bytes = one(|m| {
            m.write_byte(SVC_TIME);
            m.write_float(1.0);
            start(0, CE_SNOW, |m| {
                coords(m, [-8.0, -8.0, -64.0]);
                coords(m, [8.0, 8.0, top]);
                m.write_byte(0);
                coords(m, [0.0, 0.0, -10.0]);
                m.write_byte(5);
            })(m);
        });
        c.frame(1.0, &[bytes], &mut OpenMap, &mut NoRand)
            .map(|_| h2(&c).scene_particles().len())
    };
    assert_eq!(snowed(32.0), Ok(5));
    assert!(matches!(snowed(-32.0), Err(ParseError::Particle(_))));
}

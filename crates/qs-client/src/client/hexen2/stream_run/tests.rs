// SPDX-License-Identifier: GPL-3.0-or-later

//! Hexen II's streams as they are drawn (H2-21.7), each sent as uHexen2's server writes it.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::float_cmp,
    reason = "test code: a failed unwrap or index is a failed test; the numbers are exact"
)]

use qs_sim::{Message, Overflow};
use qs_units::{Axis, Vec3};
use qs_vfs::{Hexen2Edition, MissionPack};

use super::MAX_STREAM_ENTITIES;
use crate::client::{Client, ModelIndex, ParseError};
use crate::entity::Entity;
use crate::message::{SVC_SERVERINFO, SVC_TEMP_ENTITY, SVC_TIME};
use crate::models::{ModelInfo, Models, Random};
use crate::particles::hexen2::normalize_fast;
use crate::scene::{DrawLooks, SceneEntity};

/// Every model is there.
struct All;

impl Models for All {
    fn describe(&mut self, _name: &str) -> Option<ModelInfo> {
        Some(ModelInfo::brush())
    }

    fn load(&mut self, _name: &str) -> Option<Vec<u8>> {
        Some(Vec::new())
    }
}

/// Only the world is there.
struct WorldOnly;

impl Models for WorldOnly {
    fn describe(&mut self, name: &str) -> Option<ModelInfo> {
        (name == "maps/demo1.bsp").then(ModelInfo::brush)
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

/// The `TE_STREAM_*` types the tests send.
const CHAIN: i32 = 25;
const SUNSTAFF1: i32 = 26;
const LIGHTNING: i32 = 28;
const COLORBEAM: i32 = 29;
const ICECHUNKS: i32 = 30;
/// `STREAM_ATTACHED`.
const ATTACHED: i32 = 16;
/// `MLS_ABSLIGHT` and `DRF_TRANSLUCENT`.
const ABSLIGHT: i32 = 7;
const TRANSLUCENT: i32 = 128;

fn one(build: impl FnOnce(&mut Message)) -> Vec<u8> {
    let mut m = Message::new(65536, Overflow::Fatal);
    build(&mut m);
    m.take()
}

fn connected(models: &mut dyn Models) -> Client {
    let mut c = Client::hexen2(Hexen2Edition::Registered, MissionPack::Absent);
    let info = one(|m| {
        m.write_byte(SVC_SERVERINFO);
        m.write_long(19);
        m.write_byte(1);
        m.write_byte(0);
        m.write_string(b"Blackmarsh");
        m.write_string(b"maps/demo1.bsp");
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
    c.frame(dt, &[bytes], &mut All, &mut NoRand).unwrap();
}

/// A stream of `kind` for `entity` with `flags`, lasting `twentieths`, from `source` to `dest`.
fn stream(
    kind: i32,
    (entity, flags, twentieths): (i32, i32, i32),
    source: [f32; 3],
    dest: [f32; 3],
) -> impl FnOnce(&mut Message) {
    move |m| {
        m.write_byte(SVC_TEMP_ENTITY);
        m.write_byte(kind);
        m.write_short(entity);
        m.write_byte(flags);
        m.write_byte(twentieths);
        if kind == COLORBEAM {
            m.write_byte(4);
        }
        for c in source.into_iter().chain(dest) {
            m.write_coord(c);
        }
    }
}

/// The visible entities drawing `name`.
fn drawn<'c>(c: &'c Client, name: &str) -> Vec<&'c SceneEntity> {
    let index = c.level.model_names.iter().position(|n| n == name).unwrap();
    c.drawn
        .entities
        .iter()
        .filter(|e| e.model == ModelIndex::new(index))
        .collect()
}

/// The looks of a stream's entity lit at 128.
const LIT: DrawLooks = DrawLooks {
    scale: 0,
    drawflags: ABSLIGHT,
    abslight: 128,
    colorshade: 0,
};

// spec H2-21.7: a stream draws an entity every 30 units of the fast length from its source,
// at the beam's pitch and yaw, lit at 128
#[test]
fn hexen2_stream_draws_its_beam() {
    let mut c = connected(&mut All);
    tick(
        &mut c,
        0.0,
        0.0,
        stream(CHAIN, (1, 0, 20), [0.0; 3], [100.0, 0.0, 0.0]),
    );
    let chain = drawn(&c, "models/stchain.mdl");
    assert_eq!(chain.len(), 4);
    let origins: Vec<f32> = chain.iter().map(|e| e.origin.x()).collect();
    // VectorNormalizeFast's unit is a little short of 1.
    let (unit, _) = normalize_fast(Vec3::new(100.0, 0.0, 0.0));
    assert_eq!(origins[..2], [0.0, unit.x() * 30.0]);
    assert!(
        chain
            .iter()
            .all(|e| e.angles == [0.0; 3] && e.looks == Some(LIT))
    );
    let pitch = |dest: [f32; 3]| {
        let mut c = connected(&mut All);
        tick(&mut c, 0.0, 0.0, stream(CHAIN, (1, 0, 20), [0.0; 3], dest));
        drawn(&c, "models/stchain.mdl")[0].angles
    };
    assert_eq!(pitch([0.0, 0.0, 50.0]), [90.0, 0.0, 0.0]);
    assert_eq!(pitch([0.0, 0.0, -50.0]), [270.0, 0.0, 0.0]);
    assert_eq!(pitch([0.0, -50.0, 0.0]), [0.0, 270.0, 0.0]);
    let mut c = connected(&mut All);
    tick(
        &mut c,
        0.0,
        0.0,
        stream(COLORBEAM, (1, 0, 20), [0.0; 3], [10.0, 0.0, 0.0]),
    );
    assert_eq!(drawn(&c, "models/stclrbm.mdl")[0].skin, 4);
}

// spec H2-21.7: a stream past its end draws nothing, but the lightning, which fades,
// translucent, for 0.25
#[test]
fn hexen2_lightning_fades_after_its_end() {
    let mut c = connected(&mut All);
    tick(
        &mut c,
        0.0,
        0.0,
        stream(LIGHTNING, (1, 0, 2), [0.0; 3], [10.0, 0.0, 0.0]),
    );
    tick(
        &mut c,
        0.0,
        0.0,
        stream(CHAIN, (2, 0, 2), [0.0; 3], [10.0, 0.0, 0.0]),
    );
    tick(&mut c, 0.125, 0.125, |_| {});
    let faded = drawn(&c, "models/stlghtng.mdl");
    assert_eq!(faded.len(), 1);
    let looks = faded[0].looks.unwrap();
    assert_eq!(looks.drawflags, ABSLIGHT | TRANSLUCENT);
    // 128 + (0.1 - 0.125) * 192
    assert_eq!(looks.abslight, 123);
    assert!(drawn(&c, "models/stchain.mdl").is_empty());
    tick(&mut c, 0.25, 0.375, |_| {});
    assert!(drawn(&c, "models/stlghtng.mdl").is_empty());
}

// spec H2-21.7: an attached stream's source follows its entity while it lasts
#[test]
fn hexen2_attached_stream_follows_its_entity() {
    let mut c = connected(&mut All);
    c.entities.resize_with(2, Entity::new);
    c.entities[1].origin = Vec3::new(5.0, 0.0, 0.0);
    tick(
        &mut c,
        0.0,
        0.0,
        stream(CHAIN, (1, ATTACHED, 20), [6.0, 0.0, 0.0], [100.0, 0.0, 0.0]),
    );
    c.entities[1].origin = Vec3::new(50.0, 0.0, 0.0);
    tick(&mut c, 0.0, 0.0, |_| {});
    let chain = drawn(&c, "models/stchain.mdl");
    assert_eq!(chain[0].origin, Vec3::new(51.0, 0.0, 0.0));
}

// spec H2-21.7: the first sunstaff draws its second beam beside each entity, then its trail
// and its two ends at the destination, scaled 80 and 150 plus up to 15
#[test]
fn hexen2_sunstaff_draws_beams_trail_and_ends() {
    let mut c = connected(&mut All);
    tick(
        &mut c,
        0.0,
        0.0,
        stream(SUNSTAFF1, (1, 0, 20), [0.0; 3], [40.0, 0.0, 0.0]),
    );
    tick(&mut c, 0.25, 0.25, |_| {});
    assert_eq!(drawn(&c, "models/stsunsf1.mdl").len(), 2);
    let second = drawn(&c, "models/stsunsf2.mdl");
    assert_eq!(second.len(), 2);
    assert_eq!(second[0].angles[2], 12.0);
    assert_eq!(second[0].looks.unwrap().drawflags, ABSLIGHT | TRANSLUCENT);
    assert_eq!(drawn(&c, "models/stsunsf1.mdl")[0].angles[2], 2.0);
    let end = drawn(&c, "models/stsunsf3.mdl");
    assert_eq!(
        (end[0].origin, end[0].looks.unwrap().scale),
        (Vec3::new(40.0, 0.0, 0.0), 80)
    );
    assert_eq!(
        drawn(&c, "models/stsunsf4.mdl")[0].looks.unwrap().scale,
        150
    );
    assert!(
        !c.game_state()
            .hexen2()
            .unwrap()
            .particles
            .active()
            .is_empty()
    );
}

// spec H2-21.7: the ice chunks start "(int)(cl.time*40)%30" units along
#[test]
fn hexen2_ice_chunks_start_along_the_beam() {
    let mut c = connected(&mut All);
    tick(
        &mut c,
        0.0,
        0.0,
        stream(ICECHUNKS, (1, 0, 40), [0.0; 3], [100.0, 0.0, 0.0]),
    );
    tick(&mut c, 0.25, 0.25, |_| {});
    let (unit, _) = normalize_fast(Vec3::new(100.0, 0.0, 0.0));
    assert_eq!(
        drawn(&c, "models/stice.mdl")[0].origin[Axis::X],
        unit.x() * 10.0
    );
}

// spec H2-21.7: the streams draw at most 128 entities a frame
#[test]
fn hexen2_streams_draw_at_most_128() {
    let mut c = connected(&mut All);
    tick(
        &mut c,
        0.0,
        0.0,
        stream(CHAIN, (1, 0, 20), [0.0; 3], [4000.0, 0.0, 0.0]),
    );
    assert_eq!(drawn(&c, "models/stchain.mdl").len(), MAX_STREAM_ENTITIES);
}

// spec H2-21.1: a stream whose model the game has not fails the frame
#[test]
fn hexen2_stream_needs_its_models() {
    let mut c = connected(&mut WorldOnly);
    let bytes = one(stream(CHAIN, (1, 0, 20), [0.0; 3], [10.0, 0.0, 0.0]));
    assert_eq!(
        c.frame(0.0, &[bytes], &mut WorldOnly, &mut NoRand),
        Err(ParseError::ModelNotFound("models/stchain.mdl".to_owned()))
    );
}

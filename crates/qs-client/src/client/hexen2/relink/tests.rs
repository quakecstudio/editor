// SPDX-License-Identifier: GPL-3.0-or-later

//! Hexen II's relink (H2-20).

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::float_cmp_const,
    clippy::cast_possible_truncation,
    reason = "test code: a failed unwrap or index is a failed test; the numbers are exact"
)]

use crate::client::lights::DLight;
use qc_builtins::math::anglemod;
use qs_units::Vec3;
use qs_vfs::{Hexen2Edition, MissionPack};

use super::{
    DynamicLightSettings, EF_BRIGHTLIGHT, EF_DARKFIELD, EF_DARKLIGHT, EF_DIMLIGHT, EF_FIREBALL,
    EF_GIB, EF_ICE, EF_LIGHT, EF_MAGICMISSILE, EF_MUZZLEFLASH, EF_SCARAB, EF_SPIT, ExtraLights,
    H2_EF_NODRAW, LightColors,
};
use crate::client::Client;
use crate::client::hexen2::BE_ON;
use crate::models::{ModelInfo, Random};
use crate::scene::{LightKind, WHITE_LIGHT};

/// `rand ()` always this.
struct Always(i32);

impl Random for Always {
    fn rand(&mut self) -> i32 {
        self.0
    }
}

/// The time the relinks run at.
const TIME: f32 = 2.0;

/// A Hexen II client at [`TIME`] whose slot 1 has `effects` and model 1, of `flags`, at
/// `[10, 20, 30]` facing along +y, under `lights`.
fn client(effects: i32, flags: i32, lights: DynamicLightSettings) -> Client {
    let mut c = Client::hexen2(Hexen2Edition::Registered, MissionPack::Absent);
    c.clock.time = TIME;
    c.settings.view.lights = lights;
    c.level.models = vec![
        None,
        Some(ModelInfo {
            flags,
            ..ModelInfo::brush()
        }),
    ];
    c.entity_num(1).unwrap();
    let ent = &mut c.entities[1];
    ent.model = 1;
    ent.effects = effects;
    ent.origin = Vec3::new(10.0, 20.0, 30.0);
    ent.angles = [0.0, 90.0, 0.0];
    c
}

/// Slot 1's light after its effects with `rand` always `draw`, if it has one.
fn light(c: &mut Client, draw: i32) -> Option<DLight> {
    let flags = c.level.models[1].as_ref()?.flags;
    let origin = c.entities[1].origin;
    c.relink_effects_hexen2(&mut Always(draw), 1, (origin, origin), flags);
    c.lights.slots.iter().find(|dl| dl.key == 1).copied()
}

fn particles(c: &Client) -> usize {
    c.game_state().hexen2().unwrap().particles().active().len()
}

const WHITE: DynamicLightSettings = DynamicLightSettings {
    colors: LightColors::White,
    extra: ExtraLights::Off,
};
const COLORED: DynamicLightSettings = DynamicLightSettings {
    colors: LightColors::Colored,
    extra: ExtraLights::On,
};

// spec H2-20.6: the muzzle flash lights 16 up and 18 ahead, of 200 + (rand & 31), minlight
// 32, for 0.1; the bright light 16 up of 400 + (rand & 31); the dim and dark lights of 200 +
// (rand & 31), the plain light of 200, each for 0.001; only the dark light takes its light away
#[test]
fn hexen2_effects_light() {
    let lit = |effects: i32| light(&mut client(effects, 0, WHITE), 37).unwrap();
    let flash = lit(EF_MUZZLEFLASH);
    assert!((flash.origin.x() - 10.0).abs() < 1e-5, "{:?}", flash.origin);
    assert_eq!((flash.origin.y(), flash.origin.z()), (38.0, 46.0));
    assert_eq!((flash.radius, flash.minlight), (205.0, 32.0));
    assert_eq!(flash.die, (f64::from(TIME) + 0.1) as f32);
    let bright = lit(EF_BRIGHTLIGHT);
    assert_eq!(
        (bright.origin, bright.radius),
        (Vec3::new(10.0, 20.0, 46.0), 405.0)
    );
    assert_eq!(bright.die, (f64::from(TIME) + 0.001) as f32);
    for (effect, kind) in [
        (EF_DIMLIGHT, LightKind::Bright),
        (EF_DARKLIGHT, LightKind::Dark),
    ] {
        let dim = lit(effect);
        assert_eq!(
            (dim.origin, dim.radius, dim.minlight, dim.kind),
            (Vec3::new(10.0, 20.0, 30.0), 205.0, 0.0, kind)
        );
    }
    assert_eq!(flash.kind, LightKind::Bright);
    assert_eq!(lit(EF_LIGHT).radius, 200.0);
    assert!(light(&mut client(0, 0, WHITE), 0).is_none());
    assert!(lit(EF_DIMLIGHT).color == WHITE_LIGHT);
}

// spec H2-20.6: the dark field's particles, and no brightfield: Hexen II's bit 1 is not one
#[test]
fn hexen2_dark_field() {
    let mut c = client(EF_DARKFIELD, 0, WHITE);
    assert!(light(&mut c, 0).is_none());
    assert_eq!(particles(&c), 4 * 4 * 4, "R_DarkFieldParticles");
    let mut c = client(1, 0, WHITE);
    light(&mut c, 0);
    assert_eq!(particles(&c), 0);
}

// spec H2-20.4: under gl_colored_dynamic_lights each light takes its colour, the dark light
// none
#[test]
fn hexen2_colored_lights() {
    let color = |effects: i32, flags: i32| {
        light(&mut client(effects, flags, COLORED), 0)
            .unwrap()
            .color
    };
    assert_eq!(color(EF_MUZZLEFLASH, 0), [1.0, 1.0, 0.5]);
    assert_eq!(color(EF_BRIGHTLIGHT, 0), [0.8, 0.8, 1.0]);
    assert_eq!(color(EF_DIMLIGHT, 0), [0.8, 0.6, 0.2]);
    assert_eq!(color(EF_DARKLIGHT, 0), WHITE_LIGHT);
    assert_eq!(color(EF_LIGHT, 0), [0.8, 0.4, 0.2]);
    assert_eq!(color(0, EF_FIREBALL), [0.8, 0.2, 0.2]);
    assert_eq!(color(0, EF_SPIT), [0.2, 0.6, 0.2]);
    assert_eq!(color(0, EF_SCARAB), [0.9, 0.6, 0.1]);
    assert_eq!(color(0, EF_MAGICMISSILE), [0.1, 0.1, 0.8]);
}

// spec H2-20.3: the first trail flag in CL_RelinkEntities' order leaves its trail; a fireball
// lights 120 - (rand % 20) for 0.01, a spit -120 - (rand % 20) for 0.05; the extra lights only
// under gl_extra_dynamic_lights, of 240 - (rand % 20); a magic missile trails one frame in four
#[test]
fn hexen2_missiles_trail_and_light() {
    let mut c = client(0, EF_FIREBALL, WHITE);
    let fire = light(&mut c, 25).unwrap();
    assert_eq!(
        (fire.radius, fire.die),
        (115.0, (f64::from(TIME) + 0.01) as f32)
    );
    let spit = light(&mut client(0, EF_SPIT, WHITE), 25).unwrap();
    assert_eq!(
        (spit.radius, spit.die),
        (-125.0, (f64::from(TIME) + 0.05) as f32)
    );
    assert!(light(&mut client(0, EF_ICE, WHITE), 0).is_none());
    assert!(
        light(&mut client(0, EF_GIB | EF_FIREBALL, WHITE), 0).is_none(),
        "the gib's first"
    );
    assert!(light(&mut client(0, EF_SCARAB, WHITE), 0).is_none());
    assert_eq!(
        light(&mut client(0, EF_SCARAB, COLORED), 25)
            .unwrap()
            .radius,
        235.0
    );
    let moved = |flags: i32, draw: i32| {
        let mut c = client(0, flags, WHITE);
        c.relink_effects_hexen2(
            &mut Always(draw),
            1,
            (Vec3::ZERO, Vec3::new(64.0, 0.0, 0.0)),
            flags,
        );
        particles(&c)
    };
    assert!(moved(EF_FIREBALL, 0) > 0);
    assert_eq!(moved(EF_MAGICMISSILE, 1), 0, "(1 & 3) < 1 fails");
    assert!(moved(EF_MAGICMISSILE, 4) > 0);
    assert_eq!(moved(0, 0), 0);
}

// spec H2-20.4: the two settings are their cvars' integers, so a value below 1 is off
#[test]
fn hexen2_light_settings_read_integers() {
    assert_eq!(DynamicLightSettings::read(0.9, -0.5), WHITE);
    assert_eq!(DynamicLightSettings::read(-1.0, 2.0), COLORED);
    assert_eq!(DynamicLightSettings::read(f32::NAN, 0.0), WHITE);
}

// spec H2-20.1: an entity the latest message left out stays while it is `BE_ON`, moved to its
// last origin; without `BE_ON` it goes
#[test]
fn hexen2_kept_entities_snap() {
    let relink = |kept: bool| {
        let mut c = client(0, 0, WHITE);
        c.clock.messages = [1.0, 0.9];
        c.clock.time = 1.0;
        let ent = &mut c.entities[1];
        ent.msgtime = 0.9;
        ent.msg_origins = [Vec3::new(1.0, 2.0, 3.0), Vec3::ZERO];
        ent.msg_angles = [[0.0, 45.0, 0.0], [0.0; 3]];
        if kept {
            c.hexen2_state_mut().unwrap().slot_mut(1).unwrap().flags = BE_ON;
        }
        c.relink_entities(&mut Always(0));
        (
            c.entities[1].model,
            c.entities[1].origin,
            c.entities[1].angles,
            c.drawn.entities.len(),
        )
    };
    assert_eq!(
        relink(true),
        (1, Vec3::new(1.0, 2.0, 3.0), [0.0, 45.0, 0.0], 1)
    );
    assert_eq!(relink(false).0, 0);
}

// spec H2-20.5: a rotating model's yaw is (origin x + y) * 0.8 + 108 * time; an entity with
// EF_NODRAW is relinked but not drawn
#[test]
fn hexen2_rotates_and_hides() {
    let relink = |effects: i32| {
        let mut c = client(effects, 1 << 3, WHITE);
        c.clock.messages = [1.0, 0.9];
        c.clock.time = 1.0;
        let ent = &mut c.entities[1];
        ent.msgtime = 1.0;
        ent.forcelink = true;
        ent.msg_origins = [Vec3::new(100.0, 50.0, 0.0); 2];
        c.relink_entities(&mut Always(0));
        (c.entities[1].angles[1], c.drawn.entities.len())
    };
    assert_eq!(relink(0), (anglemod(150.0 * 0.8 + 108.0), 1));
    assert_eq!(relink(H2_EF_NODRAW).1, 0);
}

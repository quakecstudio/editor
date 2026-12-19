// SPDX-License-Identifier: GPL-3.0-or-later

//! Hexen II's particles (H2-19).

#![expect(
    clippy::float_cmp,
    clippy::indexing_slicing,
    clippy::unwrap_used,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "test code: the values are exact and the lists known"
)]

use super::{
    H2_FLAKE, H2_HAPPY_SNOW, H2_MAX_PARTICLES, Hexen2Particle, Hexen2ParticleError,
    Hexen2ParticleType, Hexen2Particles, Hexen2Trail, SnowFlags, normalize_fast, q_rsqrt, q_sqrt,
};
use crate::models::{CLIENT_RAND_MAX, Random};
use crate::particles::PART_ABSOLUTE_MIN_PARTICLES;
use qs_units::{Axis, Vec3};

/// `rand ()` drawing `values` in turn, again from the first after the last.
struct Draws {
    values: Vec<i32>,
    at: usize,
}

impl Draws {
    fn new(values: &[i32]) -> Self {
        Self {
            values: values.to_vec(),
            at: 0,
        }
    }
}

impl Random for Draws {
    fn rand(&mut self) -> i32 {
        let value = self.values[self.at % self.values.len()];
        self.at += 1;
        value
    }
}

fn zero() -> Draws {
    Draws::new(&[0])
}

/// Every point is in the open.
fn open(_: Vec3) -> i32 {
    -1
}

/// One particle of `kind` at rest, alive until 10.
fn particle(kind: Hexen2ParticleType) -> Hexen2Particle {
    Hexen2Particle {
        kind,
        die: 10.0,
        ..Hexen2Particle::ZERO
    }
}

/// A pool holding `p` alone.
fn holding(p: Hexen2Particle) -> Hexen2Particles {
    let mut pool = Hexen2Particles::default();
    pool.active.push(p);
    pool
}

/// `p` after one update of `frametime` at time 1 with gravity 800.
fn stepped(p: Hexen2Particle, frametime: f32) -> Hexen2Particle {
    let mut pool = holding(p);
    pool.update(&mut zero(), (1.0, frametime, 800.0), &open);
    pool.active[0]
}

fn close(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4)
}

// spec H2-19.1: 7000 particles by default, at least 512; an effect stops when none is free,
// drawing nothing more; the clear keeps tracercount and rider_origin
#[test]
fn hexen2_pool_holds_7000() {
    assert_eq!(Hexen2Particles::default().capacity, H2_MAX_PARTICLES);
    assert_eq!(
        Hexen2Particles::new(3).capacity,
        PART_ABSOLUTE_MIN_PARTICLES
    );
    let mut pool = Hexen2Particles::new(PART_ABSOLUTE_MIN_PARTICLES);
    let mut rand = zero();
    pool.run_effect(&mut rand, 0.0, Vec3::ZERO, Vec3::ZERO, 600);
    assert_eq!(pool.active().len(), 512);
    assert_eq!(rand.at, 512 * 5, "no draw for a particle not allocated");
    let mut pool = Hexen2Particles::default();
    pool.rocket_trail(
        &mut zero(),
        0.0,
        (Vec3::ZERO, Vec3::new(6.0, 0.0, 0.0)),
        Hexen2Trail::Tracer,
    );
    pool.rider(&mut zero(), 0.0, 1, Vec3::new(1.0, 2.0, 3.0));
    assert_eq!(
        pool.active().last().unwrap().kind,
        Hexen2ParticleType::RiderDeath,
        "the newest last here, first in id's list"
    );
    let (_, length) = normalize_fast(Vec3::new(6.0, 0.0, 0.0));
    let tracers = (length / 3.0).ceil() as i32;
    pool.clear();
    assert!(pool.active().is_empty());
    assert_eq!(pool.tracercount, tracers);
    assert_eq!(pool.rider_origin(), Vec3::new(1.0, 2.0, 3.0));
}

// spec H2-19.2: R_RunParticleEffect ignores the colour: 284 to 287, slow gravity, offset
// (rand & 15) - 8, at 15 times the direction, dying within 0.4 by tenths
#[test]
fn hexen2_run_effect() {
    let mut pool = Hexen2Particles::default();
    let mut rand = Draws::new(&[13, 6, 15, 0, 9]);
    pool.run_effect(
        &mut rand,
        1.0,
        Vec3::new(10.0, 20.0, 30.0),
        Vec3::new(1.0, 0.0, -1.0),
        1,
    );
    let p = pool.active()[0];
    assert!((p.die - 1.3).abs() < 1e-6, "13 % 5 is 3: {}", p.die);
    assert_eq!(p.color, 286.0);
    assert_eq!(p.kind, Hexen2ParticleType::SlowGrav);
    assert_eq!(p.origin, Vec3::new(17.0, 12.0, 31.0));
    assert_eq!(p.velocity, Vec3::new(15.0, 0.0, -15.0));
}

// spec H2-19.2: a count of 1024 is a rocket explosion's particles
// spec H2-19.4: R_ParticleExplosion's particles: ramp1[0], ramp rand & 3, life 5, offset
// (rand & 31) - 16 and speed (rand & 511) - 256 interleaved by axis, even then odd
#[test]
fn hexen2_explosions() {
    let draws = [2, 31, 511, 0, 0, 16, 256];
    let mut pool = Hexen2Particles::default();
    pool.explosion(&mut Draws::new(&draws), 1.0, Vec3::new(100.0, 0.0, 0.0));
    assert_eq!(pool.active().len(), 1024);
    let first = pool.active()[0];
    assert_eq!(first.kind, Hexen2ParticleType::Explode2, "index 0 is even");
    assert_eq!(pool.active()[1].kind, Hexen2ParticleType::Explode);
    assert_eq!((first.color, first.ramp, first.die), (416.0, 2.0, 6.0));
    assert_eq!(first.origin, Vec3::new(115.0, -16.0, 0.0));
    assert_eq!(first.velocity, Vec3::new(255.0, -256.0, 0.0));
    let mut effect = Hexen2Particles::default();
    effect.run_effect(
        &mut Draws::new(&draws),
        1.0,
        Vec3::new(100.0, 0.0, 0.0),
        Vec3::ZERO,
        1024,
    );
    assert_eq!(effect, pool);
}

// spec H2-19.4: the coloured explosion: the colour, life 3, odd c_explode and even
// c_explode2, offset (rand % (radius * 2)) - radius; a radius of 0 is an error
#[test]
fn hexen2_colored_explosion() {
    let mut pool = Hexen2Particles::default();
    let mut rand = Draws::new(&[1, 25, 300, 0, 0, 0, 0]);
    pool.colored_explosion(&mut rand, (1.0, Vec3::ZERO), 40, 10, 2)
        .unwrap();
    let [even, odd] = [pool.active()[0], pool.active()[1]];
    assert_eq!(even.kind, Hexen2ParticleType::ColoredExplode2);
    assert_eq!(odd.kind, Hexen2ParticleType::ColoredExplode);
    assert_eq!((even.color, even.ramp, even.die), (40.0, 1.0, 4.0));
    assert_eq!(even.origin, Vec3::new(-5.0, -10.0, -10.0), "25 % 20 - 10");
    assert_eq!(even.velocity, Vec3::new(44.0, -256.0, -256.0));
    let mut pool = Hexen2Particles::default();
    assert_eq!(
        pool.colored_explosion(&mut zero(), (1.0, Vec3::ZERO), 40, 0, 2),
        Err(Hexen2ParticleError::ZeroRadius)
    );
    assert_eq!(
        pool.colored_explosion(&mut zero(), (1.0, Vec3::ZERO), 40, 0, 0),
        Ok(()),
        "no particle, no division"
    );
}

// spec H2-19.3: the server's colour and type, life 2, ramp 0; num drawn before the offset;
// the second's offset (rand & 8) - 4 and speed dmin + (dmax - dmin) * num, the third's and
// fourth's (rand & 15) - 8 and box or radius times (num * 2) less itself; a type past the
// last is static
#[test]
fn hexen2_requested_effects() {
    let half = CLIENT_RAND_MAX / 2 + 1;
    let full = CLIENT_RAND_MAX;
    let mut pool = Hexen2Particles::default();
    let mut rand = Draws::new(&[half, 8, 0, 15, full, 0]);
    pool.run_effect2(
        &mut rand,
        (1.0, Vec3::ZERO),
        (Vec3::new(0.0, 0.0, -10.0), Vec3::new(10.0, 20.0, 10.0)),
        (300, 13, 1),
    );
    let p = pool.active()[0];
    assert_eq!(
        (p.color, p.kind, p.ramp, p.die),
        (300.0, Hexen2ParticleType::Fireball, 0.0, 3.0)
    );
    assert_eq!(p.origin, Vec3::new(4.0, 4.0, -4.0));
    assert_eq!(p.velocity, Vec3::new(5.0, 0.0, 10.0));
    let mut pool = Hexen2Particles::default();
    let mut rand = Draws::new(&[half, 15, 0, 0, full, 8]);
    pool.run_effect3(
        &mut rand,
        (1.0, Vec3::ZERO),
        Vec3::new(8.0, 8.0, 8.0),
        (1, 200, 1),
    );
    let p = pool.active()[0];
    assert_eq!(p.kind, Hexen2ParticleType::Static);
    assert_eq!(p.origin, Vec3::new(7.0, -8.0, 0.0));
    assert_eq!(p.velocity, Vec3::new(0.0, -8.0, 8.0));
    let mut pool = Hexen2Particles::default();
    let mut rand = Draws::new(&[0, 15]);
    pool.run_effect4(&mut rand, (1.0, Vec3::ZERO), 4.0, (1, 1, 2));
    assert_eq!(pool.active().len(), 2);
    assert_eq!(pool.active()[0].velocity, Vec3::new(-4.0, -4.0, -4.0));
    assert_eq!(pool.active()[0].origin, Vec3::new(7.0, 7.0, 7.0));
    assert_eq!(Hexen2ParticleType::of(28), Hexen2ParticleType::RedFire);
    assert_eq!(Hexen2ParticleType::of(29), Hexen2ParticleType::Static);
    assert_eq!(Hexen2ParticleType::of(-1), Hexen2ParticleType::Static);
}

// spec H2-19.5: the lava splash: 32 by 32, life 2 + (rand & 31) * 0.02, colour 224 +
// (rand & 7), up 256, at 50 + (rand & 63) along the fast direction
#[test]
fn hexen2_lava_splash() {
    let mut pool = Hexen2Particles::default();
    let mut rand = Draws::new(&[31, 7, 7, 7, 63, 63]);
    pool.lava_splash(&mut rand, 1.0, Vec3::ZERO);
    assert_eq!(pool.active().len(), 1024);
    let p = pool.active()[0];
    assert!((p.die - 3.62).abs() < 1e-6, "{}", p.die);
    assert_eq!(p.color, 231.0);
    assert_eq!(p.origin, Vec3::new(-121.0, -121.0, 63.0));
    let (unit_vec, _) = normalize_fast(Vec3::new(-121.0, -121.0, 256.0));
    let [x, y, z] = unit_vec.get();
    assert!(close(p.velocity.get(), [x * 113.0, y * 113.0, z * 113.0]));
}

// spec H2-19.5: the teleport splash: 8 by 8 by 14, life 0.2 + (rand & 7) * 0.02, colour 7 +
// (rand & 7), at org + i + (rand & 3); the dark field: 4 by 4 by 4 from the origin up,
// colour 150 + (rand % 6)
#[test]
fn hexen2_teleport_and_dark_field() {
    let mut pool = Hexen2Particles::default();
    let mut rand = Draws::new(&[7, 7, 3, 3, 3, 0]);
    pool.teleport_splash(&mut rand, 1.0, Vec3::new(0.5, 0.0, 0.0));
    assert_eq!(pool.active().len(), 8 * 8 * 14);
    let p = pool.active()[0];
    assert!((p.die - 1.34).abs() < 1e-6, "{}", p.die);
    assert_eq!(p.color, 14.0);
    assert_eq!(p.origin, Vec3::new(-12.5, -13.0, -21.0));
    let (unit_vec, _) = normalize_fast(Vec3::new(-128.0, -128.0, -192.0));
    let [x, y, z] = unit_vec.get();
    assert!(close(p.velocity.get(), [x * 50.0, y * 50.0, z * 50.0]));
    let mut pool = Hexen2Particles::default();
    let mut rand = Draws::new(&[0, 11, 0, 0, 0, 0]);
    pool.dark_field(&mut rand, 1.0, Vec3::ZERO);
    assert_eq!(pool.active().len(), 4 * 4 * 4);
    let p = pool.active()[0];
    assert_eq!((p.color, p.kind), (155.0, Hexen2ParticleType::SlowGrav));
    assert_eq!(p.origin, Vec3::new(-16.0, -16.0, 0.0));
    let last = pool.active()[63];
    assert_eq!(last.origin, Vec3::new(8.0, 8.0, 24.0));
}

// spec H2-19.6: a drop falls rand % 956, at least 256, for the box's height, from the top's
// point org + rand % size; a box under a unit across is an error
#[test]
fn hexen2_rain() {
    let mut pool = Hexen2Particles::default();
    let mut rand = Draws::new(&[956 + 100, 3, 70, 5]);
    pool.rain(
        &mut rand,
        (1.0, Vec3::new(0.0, 0.0, 64.0), Vec3::new(64.0, 8.0, 32.0)),
        (5, -5),
        40,
        1,
    )
    .unwrap();
    let p = pool.active()[0];
    assert_eq!(
        p.velocity,
        Vec3::new(5.0, -5.0, -356.0),
        "-100 is above -256"
    );
    assert!((p.die - (1.0 + 32.0 / 356.0)).abs() < 1e-6);
    assert_eq!(
        (p.color, p.ramp, p.kind),
        (40.0, 3.0, Hexen2ParticleType::Rain)
    );
    assert_eq!(p.origin, Vec3::new(6.0, 5.0, 64.0));
    let mut rand = Draws::new(&[300]);
    pool.rain(
        &mut rand,
        (1.0, Vec3::ZERO, Vec3::new(64.0, 8.0, 32.0)),
        (0, 0),
        40,
        1,
    )
    .unwrap();
    assert_eq!(pool.active()[1].velocity[Axis::Z], -300.0);
    assert_eq!(
        pool.rain(
            &mut zero(),
            (1.0, Vec3::ZERO, Vec3::new(64.0, 0.9, 32.0)),
            (0, 0),
            40,
            1
        ),
        Err(Hexen2ParticleError::EmptyBox)
    );
}

// spec H2-19.6: a flake's fall, size, colour and place; placed again while its leaf is not
// empty, an error after 50 more tries; a box under a unit across is an error
#[test]
fn hexen2_snow() {
    let snow = |draws: &[i32], flags: SnowFlags, contents: &dyn Fn(Vec3) -> i32| {
        let mut pool = Hexen2Particles::default();
        let mut rand = Draws::new(draws);
        let made = pool.snow(
            &mut rand,
            (1.0, Vec3::new(0.0, 0.0, 0.0), Vec3::new(100.0, 50.0, 80.0)),
            (flags, Vec3::new(1.0, 2.0, -10.0)),
            1,
            contents,
        );
        made.map(|()| pool.active()[0])
    };
    // fall 15 + 7, not happy (5 & 0x7f), bright colour 18 + 11, ramp 2, x 30, y 20.
    let p = snow(&[15, 5, 11, 2, 30, 20], SnowFlags::default(), &open).unwrap();
    assert_eq!(p.velocity, Vec3::new(1.0, 2.0, -22.0));
    assert_eq!(p.count, H2_FLAKE);
    assert_eq!(p.color, 256.0 + 29.0);
    assert_eq!(
        (p.die, p.ramp, p.kind),
        (8.0, 2.0, Hexen2ParticleType::Snow)
    );
    assert_eq!(p.origin, Vec3::new(30.0, 20.0, 80.0));
    assert_eq!(
        (p.min_org, p.max_org),
        (Vec3::ZERO, Vec3::new(100.0, 50.0, 80.0))
    );
    let happy = snow(&[0, 1, 0, 0, 0, 0], SnowFlags::default(), &open).unwrap();
    assert_eq!(happy.count, H2_HAPPY_SNOW);
    let fluffy = snow(&[0, 2, 31, 0, 0, 0, 0], SnowFlags::FLUFFY, &open).unwrap();
    assert_eq!(fluffy.count, 41);
    let mixed = snow(&[0, 2, 1, 5, 0, 0, 0, 0], SnowFlags::MIXED, &open).unwrap();
    assert_eq!(mixed.count, 15, "rand & 3 then the size");
    let plain = snow(&[0, 2, 4, 0, 0, 0, 0], SnowFlags::MIXED, &open).unwrap();
    assert_eq!(plain.count, H2_FLAKE);
    let dark = snow(
        &[0, 2, 9, 0, 0, 0],
        SnowFlags::new(SnowFlags::HALF_BRIGHT.0 | SnowFlags::NO_TRANS.0),
        &open,
    )
    .unwrap();
    assert_eq!(dark.color, 30.0);
    // The first place is in a wall, the second open.
    let wall = |p: Vec3| if p[Axis::X] < 50.0 { 0 } else { -1 };
    let moved = snow(&[0, 2, 0, 0, 10, 0, 60, 7], SnowFlags::default(), &wall).unwrap();
    assert_eq!(moved.origin, Vec3::new(60.0, 7.0, 80.0));
    assert_eq!(
        snow(&[0], SnowFlags::default(), &|_| 0),
        Err(Hexen2ParticleError::SnowTop)
    );
    let mut pool = Hexen2Particles::default();
    assert_eq!(
        pool.snow(
            &mut zero(),
            (1.0, Vec3::ZERO, Vec3::new(0.5, 50.0, 80.0)),
            (SnowFlags::default(), Vec3::ZERO),
            1,
            &open
        ),
        Err(Hexen2ParticleError::EmptyBox)
    );
}

// spec H2-19.7: the quake effect: 100 particles, colour (rand & 3) + (rand % 3) * 16 + 475,
// on a circle of distance * num at org's height, a draw dropped, then the speeds
#[test]
fn hexen2_quake_effect() {
    let full = CLIENT_RAND_MAX;
    let mut pool = Hexen2Particles::default();
    let mut rand = Draws::new(&[4, 3, 5, full, 0, 9, full, 0, full]);
    pool.quake_effect(&mut rand, 1.0, Vec3::new(10.0, 20.0, 30.0), 50.0);
    assert_eq!(pool.active().len(), 100);
    let p = pool.active()[0];
    assert!((p.die - 2.2).abs() < 1e-6, "{}", p.die);
    assert_eq!(p.color, 3.0 + 32.0 + 475.0);
    assert_eq!((p.kind, p.ramp), (Hexen2ParticleType::Quake, 0.0));
    assert_eq!(p.origin, Vec3::new(60.0, 20.0, 30.0));
    assert_eq!(p.velocity, Vec3::new(20.0, -20.0, 145.0));
}

// spec H2-19.7: the sunstaff's trail: a spit particle every 10 of the fast length, the
// stream's source stepping a unit each
#[test]
fn hexen2_sunstaff_trail() {
    let mut pool = Hexen2Particles::default();
    let mut source = Vec3::ZERO;
    let mut rand = Draws::new(&[3, 0, 0, 0, 19, 19, 19]);
    pool.sunstaff_trail(&mut rand, 1.0, &mut source, Vec3::new(25.0, 0.0, 0.0));
    let (unit_vec, length) = normalize_fast(Vec3::new(25.0, 0.0, 0.0));
    let [unit, _, _] = unit_vec.get();
    let count = (length / 10.0).ceil();
    assert_eq!(pool.active().len() as f32, count);
    assert!(close(source.get(), [count * unit, 0.0, 0.0]));
    let p = pool.active()[0];
    assert_eq!(
        (p.ramp, p.color, p.kind, p.die),
        (3.0, 259.0, Hexen2ParticleType::Spit, 3.0)
    );
    assert_eq!(p.origin, Vec3::new(-2.0, -2.0, -2.0));
    assert_eq!(p.velocity, Vec3::new(4.0, 4.0, 9.0));
    let mut source = Vec3::splat(1.0);
    pool.sunstaff_trail(&mut zero(), 1.0, &mut source, Vec3::new(1.0, 1.0, 1.0));
    assert_eq!(source, Vec3::splat(1.0), "no length, no particle");
}

// spec H2-19.7: the rider's and the well's particles: rider_origin set, life 4, on a circle
// 300 + (rand & 255) out at the angle (rand % 360) / (2 * M_PI), (rand & 255) - 30 up
#[test]
fn hexen2_rider_and_gravity_well() {
    let mut pool = Hexen2Particles::default();
    let mut rand = Draws::new(&[0, 255, 30, 127, 127, 127]);
    pool.rider(&mut rand, 1.0, 1, Vec3::new(5.0, 6.0, 7.0));
    let p = pool.active()[0];
    assert_eq!(pool.rider_origin(), Vec3::new(5.0, 6.0, 7.0));
    assert_eq!(
        (p.color, p.kind, p.die),
        (287.0, Hexen2ParticleType::RiderDeath, 5.0)
    );
    assert_eq!(p.origin, Vec3::new(5.0, 6.0 + 555.0, 7.0));
    assert_eq!(p.velocity, Vec3::ZERO);
    let mut pool = Hexen2Particles::default();
    let mut rand = Draws::new(&[15, 90, 0, 0, 0, 0, 0]);
    pool.gravity_well(&mut rand, (1.0, Vec3::ZERO), 1, 100);
    let p = pool.active()[0];
    assert_eq!((p.color, p.kind), (115.0, Hexen2ParticleType::GravityWell));
    let angle = (90.0_f64 / (2.0 * core::f64::consts::PI)) as f32;
    let (sin, cos) = (f64::from(angle).sin() as f32, f64::from(angle).cos() as f32);
    assert_eq!(p.origin, Vec3::new(sin * 300.0, cos * 300.0, -30.0));
    assert_eq!(p.velocity, Vec3::new(-127.0, -127.0, -127.0));
}

/// The particles of one trail from the origin to `end`, oldest first.
fn trail(kind: Hexen2Trail, end: [f32; 3], draws: &[i32]) -> Vec<Hexen2Particle> {
    let mut pool = Hexen2Particles::default();
    pool.rocket_trail(
        &mut Draws::new(draws),
        1.0,
        (Vec3::ZERO, Vec3::from(end)),
        kind,
    );
    pool.active().to_vec()
}

// spec H2-19.8: the trails' spacing: spit 1, ice 15, acid ball 5 stepping 1 with life 0.8
// (its particles 0.5), any other 3; slight blood and bloodshot step twice
#[test]
fn hexen2_trail_spacing() {
    let end = [30.0, 0.0, 0.0];
    let (unit_vec, length) = normalize_fast(Vec3::from(end));
    let [step, _, _] = unit_vec.get();
    let count = |size: f32| (length / size).ceil() as usize;
    assert_eq!(trail(Hexen2Trail::Spit, end, &[0]).len(), count(1.0));
    assert_eq!(trail(Hexen2Trail::Ice, end, &[0]).len(), count(15.0));
    assert_eq!(trail(Hexen2Trail::Smoke, end, &[0]).len(), count(3.0));
    assert_eq!(trail(Hexen2Trail::SlightBlood, end, &[0]).len(), count(6.0));
    assert_eq!(trail(Hexen2Trail::Bloodshot, end, &[0]).len(), count(6.0));
    let acid = trail(Hexen2Trail::AcidBall, end, &[0]);
    assert_eq!(acid.len(), count(5.0));
    assert!(
        (acid[1].origin[Axis::X] - (step - 2.0)).abs() < 1e-5,
        "{:?}",
        acid[1].origin
    );
    assert_eq!(acid[0].die, 1.5);
    let ice = trail(Hexen2Trail::Ice, end, &[0]);
    assert!((ice[1].origin[Axis::X] - (15.0 * step - 2.0)).abs() < 1e-4);
    assert_eq!(ice[0].die, 3.0);
    let smoke = trail(Hexen2Trail::Smoke, end, &[0]);
    assert!((smoke[1].origin[Axis::X] - (3.0 * step - 3.0)).abs() < 1e-4);
    assert!(trail(Hexen2Trail::Smoke, [0.0; 3], &[0]).is_empty());
}

// spec H2-19.8: each trail's particle: colour, ramp, type, place and speed
#[test]
fn hexen2_trail_particles() {
    let end = [3.0, 0.0, 0.0];
    let one = |kind, draws: &[i32]| trail(kind, end, draws)[0];
    let p = one(Hexen2Trail::RocketTrail, &[1, 5, 0, 3]);
    assert_eq!(
        (p.ramp, p.color, p.kind),
        (1.0, 107.0, Hexen2ParticleType::Fire)
    );
    assert_eq!(p.origin, Vec3::new(2.0, -3.0, 0.0));
    let p = one(Hexen2Trail::Smoke, &[1, 0, 0, 0]);
    assert_eq!((p.ramp, p.color), (3.0, 5.0));
    let p = one(Hexen2Trail::Blood, &[7, 0, 0, 0]);
    assert_eq!((p.color, p.kind), (141.0, Hexen2ParticleType::SlowGrav));
    let p = one(Hexen2Trail::Tracer, &[6]);
    assert_eq!(
        (p.color, p.kind, p.die),
        (136.0, Hexen2ParticleType::Static, 1.5)
    );
    assert_eq!(p.origin, Vec3::ZERO);
    let (unit_vec, _) = normalize_fast(Vec3::from(end));
    let [x, y, _] = unit_vec.get();
    assert_eq!(
        p.velocity,
        Vec3::new(30.0 * y, 30.0 * -x, 0.0),
        "odd tracercount"
    );
    let mut pool = Hexen2Particles {
        tracercount: 3,
        ..Hexen2Particles::default()
    };
    pool.rocket_trail(
        &mut zero(),
        1.0,
        (Vec3::ZERO, Vec3::from(end)),
        Hexen2Trail::Tracer2,
    );
    let p = pool.active()[0];
    assert_eq!(p.color, 230.0);
    assert_eq!(
        p.velocity,
        Vec3::new(30.0 * -y, 30.0 * x, 0.0),
        "even tracercount"
    );
    let mut pool = Hexen2Particles {
        tracercount: 4,
        ..Hexen2Particles::default()
    };
    pool.rocket_trail(
        &mut zero(),
        1.0,
        (Vec3::ZERO, Vec3::from(end)),
        Hexen2Trail::Tracer2,
    );
    assert_eq!(pool.active()[0].color, 238.0);
    assert_eq!(pool.tracercount, 4 + pool.active().len() as i32);
    let p = one(Hexen2Trail::Bloodshot, &[5, 3, 0, 1]);
    assert_eq!((p.color, p.kind), (141.0, Hexen2ParticleType::Darken));
    assert_eq!(p.origin, Vec3::new(1.0, -2.0, -1.0));
    let p = one(Hexen2Trail::VoorTrail, &[3, 15, 0, 8]);
    assert_eq!(
        (p.color, p.kind, p.die),
        (155.0, Hexen2ParticleType::Static, 1.3)
    );
    assert_eq!(p.origin, Vec3::new(7.0, -8.0, 0.0));
    let p = one(Hexen2Trail::Fireball, &[2, 3, 3, 3, 199, 0, 100]);
    assert_eq!(
        (p.ramp, p.color, p.kind),
        (2.0, 418.0, Hexen2ParticleType::Fireball)
    );
    assert_eq!(p.origin, Vec3::new(1.0, 1.0, 3.0));
    assert_eq!(p.velocity, Vec3::new(99.0, -100.0, 0.0));
    let p = one(Hexen2Trail::AcidBall, &[1, 0, 0, 0, 39, 0, 20]);
    assert_eq!(
        (p.color, p.kind, p.die),
        (433.0, Hexen2ParticleType::AcidBall, 1.5)
    );
    assert_eq!(p.velocity, Vec3::new(19.0, -20.0, 0.0));
    let p = one(Hexen2Trail::Ice, &[3, 0, 0, 0, 15, 0, 19]);
    assert_eq!((p.color, p.kind), (403.0, Hexen2ParticleType::Ice));
    assert_eq!(p.velocity, Vec3::new(7.0, -8.0, -21.0));
    let p = one(Hexen2Trail::Spit, &[0, 0, 0, 0, 9, 0, 9]);
    assert_eq!((p.color, p.kind), (256.0, Hexen2ParticleType::Spit));
    assert_eq!(p.velocity, Vec3::new(4.0, -5.0, 9.0));
    let p = one(Hexen2Trail::Spell, &[1, 0, 0, 0, 9, 9, 9]);
    assert_eq!((p.color, p.kind), (257.0, Hexen2ParticleType::Spell));
    assert!(close(p.velocity.get(), [x * -10.0, 0.0, 0.0]));
    let p = one(Hexen2Trail::Vorpal, &[3, 47, 0, 15]);
    assert_eq!((p.color, p.kind), (303.0, Hexen2ParticleType::Vorpal));
    assert_eq!(p.origin, Vec3::new(23.0, -24.0, 7.0));
    let p = one(Hexen2Trail::SetStaff, &[2, 5, 0, 9, 7, 0]);
    assert_eq!(
        (p.color, p.ramp, p.kind),
        (416.0, 2.0, Hexen2ParticleType::SetStaff)
    );
    assert_eq!(p.origin, Vec3::new(2.0, -3.0, 4.0));
    assert_eq!(p.velocity, Vec3::new(3.0, -4.0, 0.0));
    let p = one(Hexen2Trail::MagicMissile, &[11, 3, 47, 0, 24, 15]);
    assert_eq!(
        (p.color, p.ramp, p.kind),
        (159.0, 3.0, Hexen2ParticleType::MagicMissile)
    );
    assert_eq!(p.origin, Vec3::new(23.0, -24.0, 0.0));
    assert_eq!(p.velocity, Vec3::new(0.0, 0.0, -23.0));
    let p = one(Hexen2Trail::BoneShard, &[16, 0, 0, 0, 0]);
    assert_eq!((p.color, p.kind), (384.0, Hexen2ParticleType::BoneShard));
    assert_eq!(p.velocity, Vec3::new(0.0, 0.0, -8.0));
    let p = one(Hexen2Trail::Scarab, &[3, 7, 0, 1, 7]);
    assert_eq!((p.color, p.kind), (253.0, Hexen2ParticleType::Scarab));
    assert_eq!(p.origin, Vec3::new(7.0, 0.0, 1.0));
    assert_eq!(p.velocity, Vec3::new(0.0, 0.0, -7.0));
}

// spec H2-19.11: Q_sqrt and Q_rsqrt from the float's bits; a zero vector stays zero with a
// negative length
#[test]
fn hexen2_fast_normalize() {
    assert_eq!(q_sqrt(4.0), 2.0);
    assert_eq!(q_sqrt(2.0).to_bits(), 0x3fc0_0000, "1.5 for 2");
    let y = f32::from_bits(0x5f37_59df - (4.0_f32.to_bits() >> 1));
    assert_eq!(q_rsqrt(4.0), y * (1.5 - 4.0 * 0.5 * y * y));
    assert!((q_rsqrt(4.0) - 0.5).abs() < 1e-2);
    let (v, length) = normalize_fast(Vec3::new(3.0, 4.0, 0.0));
    assert_eq!(length, q_sqrt(25.0));
    assert_eq!(v, Vec3::new(3.0 * q_rsqrt(25.0), 4.0 * q_rsqrt(25.0), 0.0));
    let (v, length) = normalize_fast(Vec3::ZERO);
    assert_eq!(v, Vec3::ZERO);
    assert!(length < 0.0);
}

// spec H2-19.9: the dead are freed before the walk; an ordinary particle moves by its
// velocity; rain moves four thousandths and then the frame less 0.004
#[test]
fn hexen2_update_moves() {
    let mut pool = holding(Hexen2Particle {
        die: 0.5,
        ..particle(Hexen2ParticleType::Static)
    });
    pool.active.push(particle(Hexen2ParticleType::Static));
    pool.update(&mut zero(), (1.0, 0.1, 800.0), &open);
    assert_eq!(pool.active().len(), 1);
    let kept = holding(Hexen2Particle {
        die: 1.0,
        ..particle(Hexen2ParticleType::Static)
    });
    let mut pool = kept;
    pool.update(&mut zero(), (1.0, 0.1, 800.0), &open);
    assert_eq!(pool.active().len(), 1, "dying at the time is not dead yet");
    let p = stepped(
        Hexen2Particle {
            velocity: Vec3::new(10.0, 0.0, 0.0),
            ..particle(Hexen2ParticleType::Static)
        },
        0.1,
    );
    assert_eq!(p.origin, Vec3::new(1.0, 0.0, 0.0));
    let rain = stepped(
        Hexen2Particle {
            velocity: Vec3::new(0.0, 0.0, -1000.0),
            ..particle(Hexen2ParticleType::Rain)
        },
        0.1,
    );
    let z = (-4.0 + -1000.0 * (f64::from(0.1_f32) - 0.004)) as f32;
    assert_eq!(rain.origin, Vec3::new(0.0, 0.0, z));
}

// spec H2-19.9: a still flake fades every 7 frames and goes at 256 + 31; a moving one with
// no flurry draw moves, dies outside its box with SFL_IN_BOUNDS, dies in a wall with
// SFL_NO_MELT, else backs out by 0.2 of its step and stops
#[test]
fn hexen2_snow_falls() {
    let still = Hexen2Particle {
        color: 280.0,
        ramp: 6.0,
        ..particle(Hexen2ParticleType::Snow)
    };
    let p = stepped(still, 0.1);
    assert_eq!((p.color, p.ramp), (281.0, 0.0));
    let p = stepped(Hexen2Particle { ramp: 2.0, ..still }, 0.1);
    assert_eq!((p.color, p.ramp), (280.0, 3.0));
    let gone = stepped(
        Hexen2Particle {
            color: 287.0,
            ..still
        },
        0.1,
    );
    assert_eq!(gone.die, -1.0);
    let moving = Hexen2Particle {
        velocity: Vec3::new(0.0, 0.0, -100.0),
        origin: Vec3::new(0.0, 0.0, 50.0),
        min_org: Vec3::new(-10.0, -10.0, 45.0),
        max_org: Vec3::new(10.0, 10.0, 60.0),
        ..particle(Hexen2ParticleType::Snow)
    };
    let p = stepped(moving, 0.1);
    assert_eq!((p.origin, p.die), (Vec3::new(0.0, 0.0, 40.0), 10.0));
    let bounded = Hexen2Particle {
        flags: SnowFlags::IN_BOUNDS,
        ..moving
    };
    assert_eq!(stepped(bounded, 0.1).die, -1.0);
    assert_eq!(stepped(bounded, 0.01).die, 10.0);
    let floor = |p: Vec3| if p[Axis::Z] < 42.0 { 0 } else { -1 };
    let mut pool = holding(Hexen2Particle {
        flags: SnowFlags::NO_MELT,
        ..moving
    });
    pool.update(&mut zero(), (1.0, 0.1, 800.0), &floor);
    assert_eq!(pool.active()[0].die, -1.0);
    let mut pool = holding(moving);
    pool.update(&mut zero(), (1.0, 0.1, 800.0), &floor);
    let p = pool.active()[0];
    assert_eq!(p.origin, Vec3::new(0.0, 0.0, 42.0), "backed out by 2 a try");
    assert_eq!((p.velocity, p.ramp, p.die), (Vec3::ZERO, 0.0, 10.0));
    let mut pool = holding(moving);
    pool.update(&mut zero(), (1.0, 0.1, 800.0), &|_| 0);
    assert_eq!(pool.active()[0].die, -1.0, "the sixth try ends it");
}

// spec H2-19.9: with rand & 31 the flake turns by ((rand * 2 / RAND_MAX) - 1) * 30 on x and
// y, and z when rand & 7 or it rises faster than 10, keeping its Q_sqrt speed
#[test]
fn hexen2_snow_flurry() {
    let flake = Hexen2Particle {
        velocity: Vec3::new(0.0, 0.0, -100.0),
        ..particle(Hexen2ParticleType::Snow)
    };
    let full = CLIENT_RAND_MAX;
    let turned = |x: f32, y: f32, z: f32| {
        let (dir, _) = normalize_fast(Vec3::new(x, y, z));
        dir.map(|d| d * q_sqrt(10_000.0))
    };
    let mut pool = holding(flake);
    pool.update(&mut Draws::new(&[1, full, 0, 0]), (1.0, 0.0, 800.0), &open);
    let v = pool.active()[0].velocity;
    assert!(close(v.get(), (turned(30.0, -30.0, -100.0)).get()), "{v:?}");
    let mut pool = holding(flake);
    pool.update(
        &mut Draws::new(&[1, full, full, 1, 0]),
        (1.0, 0.0, 800.0),
        &open,
    );
    let v = pool.active()[0].velocity;
    assert!(close(v.get(), (turned(30.0, 30.0, -130.0)).get()), "{v:?}");
    let rising = Hexen2Particle {
        velocity: Vec3::new(0.0, 0.0, 20.0),
        ..flake
    };
    let mut pool = holding(rising);
    pool.update(
        &mut Draws::new(&[1, full, full, 0, 0]),
        (1.0, 0.0, 800.0),
        &open,
    );
    let v = pool.active()[0].velocity;
    let rise = |x: f32, y: f32, z: f32| {
        let (dir, _) = normalize_fast(Vec3::new(x, y, z));
        dir.map(|d| d * q_sqrt(400.0))
    };
    assert!(close(v.get(), (rise(30.0, 30.0, -10.0)).get()), "{v:?}");
    let mut pool = holding(flake);
    pool.update(&mut Draws::new(&[32]), (1.0, 0.0, 800.0), &open);
    assert_eq!(
        pool.active()[0].velocity,
        Vec3::new(0.0, 0.0, -100.0),
        "rand & 31 is 0: no turn"
    );
}

// spec H2-19.10: the ramps of fire, the explosions and the coloured explosions
#[test]
fn hexen2_update_explosions() {
    let at = |kind, ramp: f32| Hexen2Particle {
        ramp,
        color: 50.0,
        velocity: Vec3::new(10.0, 0.0, 0.0),
        ..particle(kind)
    };
    let p = stepped(at(Hexen2ParticleType::Fire, 0.0), 0.2);
    assert_eq!((p.ramp, p.color), (1.0, 107.0));
    assert_eq!(p.velocity[Axis::Z], 8.0);
    assert_eq!(stepped(at(Hexen2ParticleType::Fire, 5.5), 0.2).die, -1.0);
    let p = stepped(at(Hexen2ParticleType::Explode, 0.0), 0.1);
    assert_eq!((p.ramp, p.color), (1.0, 418.0));
    assert_eq!(p.velocity, Vec3::new(14.0, 0.0, -4.0));
    assert_eq!(stepped(at(Hexen2ParticleType::Explode, 7.5), 0.1).die, -1.0);
    let p = stepped(at(Hexen2ParticleType::Explode2, 0.0), 0.1);
    assert_eq!((p.ramp, p.color), (1.5, 390.0));
    assert_eq!(p.velocity, Vec3::new(9.0, 0.0, -4.0));
    assert_eq!(
        stepped(at(Hexen2ParticleType::Explode2, 7.0), 0.1).die,
        -1.0
    );
    let p = stepped(at(Hexen2ParticleType::ColoredExplode, 0.0), 0.1);
    assert_eq!((p.ramp, p.color), (1.0, 49.0));
    assert_eq!(p.velocity, Vec3::new(14.0, 0.0, -4.0));
    let still = stepped(at(Hexen2ParticleType::ColoredExplode, 0.0), 0.0);
    assert_eq!(still.color, 50.0);
    let late = stepped(at(Hexen2ParticleType::ColoredExplode, 7.5), 0.1);
    assert_eq!(late.die, -1.0);
    let p = stepped(at(Hexen2ParticleType::ColoredExplode2, 0.0), 0.1);
    assert_eq!((p.ramp, p.color), (1.5, 48.0));
    assert_eq!(p.velocity, Vec3::new(9.0, 0.0, -4.0));
    let still = stepped(at(Hexen2ParticleType::ColoredExplode2, 0.0), 0.0);
    assert_eq!(still.color, 50.0);
    let late = stepped(at(Hexen2ParticleType::ColoredExplode2, 7.0), 0.1);
    assert_eq!(late.die, -1.0);
}

// spec H2-19.10: gravity, the long ramps and their ends
#[test]
fn hexen2_update_ramps() {
    let at = |kind, ramp: f32| Hexen2Particle {
        ramp,
        ..particle(kind)
    };
    assert_eq!(
        stepped(at(Hexen2ParticleType::Grav, 0.0), 0.1).velocity[Axis::Z],
        -4.0
    );
    assert_eq!(
        stepped(at(Hexen2ParticleType::SlowGrav, 0.0), 0.1).velocity[Axis::Z],
        -4.0
    );
    assert_eq!(
        stepped(at(Hexen2ParticleType::FastGrav, 0.0), 0.1).velocity[Axis::Z],
        -16.0
    );
    for kind in [
        Hexen2ParticleType::Static,
        Hexen2ParticleType::Blob,
        Hexen2ParticleType::Blob2,
    ] {
        assert_eq!(stepped(at(kind, 0.0), 0.1), at(kind, 0.0));
    }
    let p = stepped(at(Hexen2ParticleType::Fireball, 0.0), 0.1);
    assert_eq!((p.ramp, p.color), (1.5, 417.0));
    assert_eq!(
        stepped(at(Hexen2ParticleType::Fireball, 15.0), 0.1).die,
        -1.0
    );
    assert_eq!(stepped(at(Hexen2ParticleType::Spit, 0.0), 0.1).color, 257.0);
    assert_eq!(stepped(at(Hexen2ParticleType::Spit, 15.0), 0.1).die, -1.0);
    let p = stepped(at(Hexen2ParticleType::Ice, 0.0), 0.1);
    assert_eq!((p.ramp, p.color, p.velocity[Axis::Z]), (2.0, 402.0, -4.0));
    assert_eq!(stepped(at(Hexen2ParticleType::Ice, 14.0), 0.1).die, -1.0);
    let p = stepped(at(Hexen2ParticleType::Spell, 0.0), 0.1);
    assert_eq!((p.ramp, p.color), (1.0, 385.0));
    assert_eq!(stepped(at(Hexen2ParticleType::Spell, 15.0), 0.1).die, -1.0);
    let p = stepped(at(Hexen2ParticleType::AcidBall, 0.0), 0.1);
    assert!((p.ramp - 2.8).abs() < 1e-6, "{}", p.ramp);
    assert_eq!((p.color, p.velocity[Axis::Z]), (434.0, -4.0));
    let p = stepped(at(Hexen2ParticleType::AcidBall, 13.0), 0.1);
    assert_eq!(p.color, 424.0, "ramp 15.8 is ramp11's first");
    assert_eq!(
        stepped(at(Hexen2ParticleType::AcidBall, 21.0), 0.1).die,
        -1.0
    );
    let p = stepped(at(Hexen2ParticleType::SetStaff, 0.0), 0.2);
    assert_eq!((p.ramp, p.color), (1.0, 417.0));
    assert_eq!(
        stepped(at(Hexen2ParticleType::SetStaff, 15.5), 0.1).die,
        -1.0
    );
    let p = stepped(at(Hexen2ParticleType::RedFire, 0.0), 0.5);
    assert_eq!((p.ramp, p.color, p.velocity[Axis::Z]), (1.5, 393.0, 10.0));
    assert_eq!(stepped(at(Hexen2ParticleType::RedFire, 7.0), 0.5).die, -1.0);
}

// spec H2-19.10: pt_test rises 1.3, runs ramp8, and dies at 13 or past 10 when slow; pt_quake
// spreads 1.05 and falls four times; the set staff spreads 1.08 * percent and the red fire
// slows to 0.9
#[test]
fn hexen2_update_speeds() {
    let p = stepped(particle(Hexen2ParticleType::Test), 0.1);
    assert_eq!((p.ramp, p.color), (1.5, 174.0));
    assert_eq!(p.velocity[Axis::Z], 1.3_f64 as f32);
    let slow = Hexen2Particle {
        ramp: 10.0,
        ..particle(Hexen2ParticleType::Test)
    };
    assert_eq!(stepped(slow, 0.1).die, -1.0, "ramp 11 rising 1.3");
    let fast = Hexen2Particle {
        velocity: Vec3::new(0.0, 0.0, 30.0),
        ..slow
    };
    assert_eq!(stepped(fast, 0.1).die, 10.0);
    assert_eq!(
        stepped(Hexen2Particle { ramp: 12.0, ..fast }, 0.1).die,
        -1.0
    );
    let moving = |kind| Hexen2Particle {
        velocity: Vec3::new(100.0, 100.0, 0.0),
        ..particle(kind)
    };
    let p = stepped(moving(Hexen2ParticleType::Quake), 0.1);
    assert_eq!(p.velocity, Vec3::new(105.0, 105.0, -16.0));
    let p = stepped(moving(Hexen2ParticleType::SetStaff), 0.1);
    let spread = (100.0 * (1.08 * 2.0_f64)) as f32;
    assert_eq!(p.velocity, Vec3::new(spread, spread, -2.0));
    let p = stepped(moving(Hexen2ParticleType::RedFire), 0.1);
    assert_eq!(p.velocity, Vec3::new(90.0, 90.0, 2.0));
}

// spec H2-19.10: the rider's and the well's particles step by percent toward rider_origin,
// dying past 50 and 35, the rider's colour from its ramp; nothing with no frame time
#[test]
fn hexen2_update_swirls() {
    let mut pool = holding(Hexen2Particle {
        origin: Vec3::new(100.0, 0.0, 0.0),
        ..particle(Hexen2ParticleType::RiderDeath)
    });
    pool.update(&mut zero(), (1.0, 0.1, 800.0), &open);
    let p = pool.active()[0];
    assert_eq!(p.ramp, 2.0);
    assert_eq!(p.color, 288.0 - 2.0 / 3.0);
    assert!(close(p.origin.get(), [100.0 - 100.0 / 49.0, 0.0, 0.0]));
    let mut pool = holding(Hexen2Particle {
        origin: Vec3::new(100.0, 0.0, 0.0),
        ramp: 50.0,
        ..particle(Hexen2ParticleType::RiderDeath)
    });
    pool.update(&mut zero(), (1.0, 0.1, 800.0), &open);
    let p = pool.active()[0];
    assert_eq!((p.ramp, p.die), (50.0, -1.0));
    assert!(close(p.origin.get(), [0.0; 3]), "a whole step at the end");
    let mut pool = holding(Hexen2Particle {
        origin: Vec3::new(100.0, 0.0, 0.0),
        ramp: 34.5,
        color: 5.0,
        ..particle(Hexen2ParticleType::GravityWell)
    });
    pool.update(&mut zero(), (1.0, 0.1, 800.0), &open);
    let p = pool.active()[0];
    assert_eq!((p.ramp, p.die, p.color), (35.0, -1.0, 5.0));
    let well = Hexen2Particle {
        origin: Vec3::new(100.0, 0.0, 0.0),
        ..particle(Hexen2ParticleType::GravityWell)
    };
    let p = stepped(well, 0.1);
    assert!(close(p.origin.get(), [100.0 - 100.0 / 34.0, 0.0, 0.0]));
    let rest = particle(Hexen2ParticleType::RiderDeath);
    assert_eq!(stepped(rest, 0.0), rest, "no frame time");
    let rest = particle(Hexen2ParticleType::GravityWell);
    assert_eq!(stepped(rest, 0.0), rest);
}

// spec H2-19.10: the colour-counting types: vorpal, magic missile, bone shard, scarab and
// darken
#[test]
fn hexen2_update_colors() {
    let colored = |kind, color: f32| Hexen2Particle {
        color,
        ..particle(kind)
    };
    let p = stepped(colored(Hexen2ParticleType::Vorpal, 300.0), 0.1);
    assert_eq!((p.color, p.die), (299.0, 10.0));
    assert_eq!(
        stepped(colored(Hexen2ParticleType::Vorpal, 294.0), 0.1).die,
        -1.0
    );
    assert_eq!(
        stepped(colored(Hexen2ParticleType::Vorpal, 295.0), 0.1).die,
        10.0
    );
    let p = stepped(colored(Hexen2ParticleType::MagicMissile, 149.0), 0.1);
    assert_eq!((p.color, p.ramp), (149.0, 0.5));
    let p = stepped(colored(Hexen2ParticleType::MagicMissile, 151.0), 0.1);
    assert_eq!(p.color, 150.0);
    let late = Hexen2Particle {
        ramp: 16.6,
        ..colored(Hexen2ParticleType::MagicMissile, 160.0)
    };
    assert_eq!(stepped(late, 0.1).die, -1.0);
    assert_eq!(
        stepped(Hexen2Particle { ramp: 16.4, ..late }, 0.1).die,
        10.0
    );
    assert_eq!(
        stepped(colored(Hexen2ParticleType::BoneShard, 368.0), 0.1).die,
        -1.0
    );
    assert_eq!(
        stepped(colored(Hexen2ParticleType::BoneShard, 369.0), 0.1).die,
        10.0
    );
    assert_eq!(
        stepped(colored(Hexen2ParticleType::Scarab, 250.0), 0.1).die,
        -1.0
    );
    assert_eq!(
        stepped(colored(Hexen2ParticleType::Scarab, 251.0), 0.1).die,
        10.0
    );
    for (from, dies) in [
        (17.0, true),
        (193.0, true),
        (201.0, true),
        (209.0, true),
        (225.0, true),
        (185.0, false),
        (241.0, false),
        (1.0, false),
    ] {
        let p = stepped(colored(Hexen2ParticleType::Darken, from), 0.1);
        assert_eq!(p.die == -1.0, dies, "from {from}");
        assert_eq!(p.velocity[Axis::Z], -4.0);
    }
}

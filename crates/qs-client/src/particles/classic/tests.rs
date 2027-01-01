// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    reason = "test code: a failed unwrap is a failed test"
)]

use qs_units::Vec3;

use super::Classic;
use crate::models::Random;
use crate::particles::{Particle, ParticleType, Particles};

const ROOM: usize = 4096;
const TIME: f32 = 1.0;
const PLACE: Vec3 = Vec3::new(8.0, 16.0, 24.0);

/// `rand ()`, each number one more than the last.
struct Counting(i32);

impl Random for Counting {
    fn rand(&mut self) -> i32 {
        self.0 += 1;
        self.0
    }
}

/// The particles of a trail of `effect` from [`PLACE`] over `way`, in their order, with the
/// numbers from 7 on drawn for them.
fn trail(effect: Classic, way: Vec3) -> Vec<Particle> {
    let mut particles = Particles::new(ROOM);
    let places = (PLACE, PLACE + way);
    particles.classic_trail(&mut Counting(6), TIME, (effect, 3.0), places, 0.0);
    particles.active().iter().rev().cloned().collect()
}

// spec FTENET-11.2: a trail has a particle every 3 units, each with the looks of its trail
#[test]
fn a_particle_of_each_trail() {
    let near = Vec3::new(-1.0, 0.0, 1.0);
    for (effect, kind, (color, ramp), die, aside) in [
        (Classic::Blood, ParticleType::SlowGrav, (70, 0.0), 3.0, near),
        (
            Classic::SlightBlood,
            ParticleType::SlowGrav,
            (70, 0.0),
            3.0,
            near,
        ),
        (Classic::Rocket, ParticleType::Fire, (5, 3.0), 3.0, near),
        (Classic::AltRocket, ParticleType::Fire, (5, 3.0), 3.0, near),
        (Classic::Grenade, ParticleType::Fire, (3, 5.0), 3.0, near),
        (
            Classic::Voor,
            ParticleType::Static,
            (155, 0.0),
            1.3,
            Vec3::new(0.0, 1.0, 2.0),
        ),
    ] {
        let particles = trail(effect, Vec3::new(3.0, 0.0, 0.0));
        let expected = Particle {
            ramp,
            ..Particle::at(PLACE + aside, color, die, kind)
        };
        assert_eq!(particles, [expected], "{effect:?}");
    }
}

// spec FTENET-11.2: the particles of a tracer go to each side in turn, and change color after four
#[test]
fn the_particles_of_a_tracer() {
    let step = Vec3::new(1.5, 2.0, 0.0);
    let way = step * 6.1;
    // 2.5 units are a step of this way.
    for (effect, color) in [(Classic::Tracer, 52), (Classic::Tracer2, 230)] {
        let mut particles = Particles::new(ROOM);
        let places = (PLACE, PLACE + way);
        particles.classic_trail(&mut Counting(6), TIME, (effect, 2.5), places, 0.0);
        let particles: Vec<Particle> = particles.active().iter().rev().cloned().collect();
        let colors: Vec<i32> = particles.iter().map(|particle| particle.color).collect();
        assert_eq!(colors, [0, 0, 0, 0, 8, 8].map(|more| color + more));
        for (n, particle) in (0_u8..).zip(&particles) {
            let side = if n & 1 == 0 { 1.0 } else { -1.0 };
            let speed = Vec3::new(24.0, -18.0, 0.0) * side;
            let off = particle.velocity - speed;
            assert!(off.dot(off) < 0.001, "{n}");
            let place = PLACE + step * f32::from(n);
            assert!((particle.origin.y() - place.y()).abs() < 0.001, "{n}");
            assert_eq!(particle.die.to_bits(), 1.5_f32.to_bits());
        }
    }
}

// spec FTENET-11.1: QuakeWorld's own bursts, which are wider the more particles they have
#[test]
fn a_burst_of_quakeworld() {
    for (count, most, spread) in [
        (1.0, 20, 1.0),
        (1.25, 25, 2.0),
        (6.5, 130, 2.0),
        (7.0, 140, 3.0),
    ] {
        let mut particles = Particles::new(ROOM);
        let way = Vec3::new(1.0, 2.0, 3.0);
        let shown = (PLACE, way, count);
        particles.classic_burst(&mut Counting(11), TIME, Classic::Hits, shown);
        assert_eq!(particles.active().len(), most, "{count}");
        // The numbers 12 to 16 are drawn for the first one.
        let first = particles.active().last().unwrap();
        let expected = Particle {
            velocity: way * 15.0,
            ..Particle::at(
                PLACE + Vec3::new(6.0, 7.0, -8.0) * spread,
                77,
                1.2,
                ParticleType::Grav,
            )
        };
        assert_eq!(*first, expected, "{count}");
    }
}

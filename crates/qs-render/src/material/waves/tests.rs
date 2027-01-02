// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn wave(shape: Shape) -> Wave {
    Wave {
        shape,
        base: 1.0,
        size: 2.0,
        phase: 0.0,
        rate: 1.0,
    }
}

// spec FTEMAT-9.1: the height of each wave through a turn, by its size and above its base
#[test]
fn waves_have_their_shapes() {
    let heights = |shape| {
        [0.0, 0.125, 0.25, 0.375, 0.5, 0.75, 0.875]
            .map(|time| wave(shape).value(time, 0.0, &Noise::at(0.0)))
    };
    assert_eq!(
        heights(Shape::Triangle),
        [1.0, 2.0, 3.0, 2.0, 1.0, -1.0, 0.0]
    );
    assert_eq!(
        heights(Shape::Square),
        [3.0, 3.0, 3.0, 3.0, -1.0, -1.0, -1.0]
    );
    assert_eq!(
        heights(Shape::Sawtooth),
        [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 2.75]
    );
    assert_eq!(
        heights(Shape::InverseSawtooth),
        [3.0, 2.75, 2.5, 2.25, 2.0, 1.5, 1.25]
    );
    for (height, wanted) in heights(Shape::Sine)
        .into_iter()
        .zip([1.0, 2.414, 3.0, 2.414, 1.0, -1.0, -0.414])
    {
        assert!((height - wanted).abs() < 0.001, "{height} {wanted}");
    }
}

// spec FTEMAT-9.1: a wave starts by its phase and turns by its rate
#[test]
fn a_wave_has_a_phase_and_a_rate() {
    let value = |phase, rate, time, ahead| {
        let wave = Wave {
            phase,
            rate,
            ..wave(Shape::Sawtooth)
        };
        wave.value(time, ahead, &Noise::at(0.0))
    };
    assert_eq!(value(0.25, 1.0, 0.0, 0.0), 1.5);
    assert_eq!(value(0.25, 2.0, 0.125, 0.0), 2.0);
    assert_eq!(value(0.25, 2.0, 0.125, 0.25), 2.5);
    assert_eq!(value(0.0, 1.0, 3.25, 0.0), 1.5);
    assert_eq!(value(-0.25, 1.0, 0.0, 0.0), 2.5);
}

// spec FTEMAT-9.1: noise is another number each time, and a frame drawn again is the same
#[test]
fn noise_is_the_frames_own() {
    let drawn = |time| {
        let noise = Noise::at(time);
        [0.5; 4].map(|at| Shape::Noise.height(at, &noise))
    };
    let first = drawn(1.0);
    assert_eq!(first, drawn(1.0));
    assert_ne!(first, drawn(2.0));
    assert!(first.iter().all(|height| (0.0..=0.5).contains(height)));
    for pair in first.windows(2) {
        assert_ne!(pair.first(), pair.last());
    }
}

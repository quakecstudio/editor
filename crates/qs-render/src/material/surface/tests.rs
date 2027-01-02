// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::indexing_slicing,
    reason = "test code: a corner that is not there fails the test"
)]

use super::*;
use crate::material::{Shape, Wave};

/// How far apart two numbers may be that are measured another way.
const CLOSE: f32 = 0.001;

/// A square with sides of 2 that faces up, its image once on it.
fn square() -> Surface {
    Surface {
        places: vec![
            Vec3::new(-1.0, -1.0, 0.0),
            Vec3::new(1.0, -1.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(-1.0, 1.0, 0.0),
        ],
        textures: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        normals: vec![Vec3::new(0.0, 0.0, 1.0); 4],
        light: vec![[0.25, 0.5, 0.75]; 4],
        indices: vec![0, 1, 2, 0, 2, 3],
    }
}

fn sight(eye: Vec3, time: f32) -> Sight {
    let (right, up) = (Vec3::new(0.0, -1.0, 0.0), Vec3::new(1.0, 0.0, 0.0));
    Sight::new([eye, right, up], time)
}

fn above(time: f32) -> Sight {
    sight(Vec3::new(0.0, 0.0, 10.0), time)
}

const WEARER: Wearer = Wearer {
    mixing: Mixing::Over,
    color: [0.5, 0.25, 1.0],
    alpha: 0.5,
    shirt: [1.0, 0.0, 0.0],
    trousers: [0.0, 1.0, 0.0],
};

/// The height of a wave that is `base` all the time.
const fn steady(base: f32) -> Wave {
    Wave {
        shape: Shape::Sawtooth,
        base,
        size: 0.0,
        phase: 0.0,
        rate: 0.0,
    }
}

fn assert_near<const N: usize>(found: [f32; N], wanted: [f32; N], about: &str) {
    let pairs = found.iter().zip(wanted);
    let is_near = pairs.into_iter().all(|(a, b)| (a - b).abs() < CLOSE);
    assert!(is_near, "{about}: {found:?} for {wanted:?}");
}

// spec FTEMAT-9.3: what `tcmod` does to a place on an image
#[test]
fn places_on_an_image_move() {
    let moved = |moved: Moved, time| {
        let pass = Pass {
            moves: vec![moved],
            ..Pass::default()
        };
        square().textures_of(&pass, &above(time))[1]
    };
    for (by, time, wanted) in [
        (Moved::Scrolled([0.5, 0.25]), 2.0, [2.0, 0.5]),
        (Moved::Scaled([2.0, 3.0]), 2.0, [2.0, 0.0]),
        (
            Moved::Transformed([2.0, 3.0, 4.0, 5.0, 6.0, 7.0]),
            0.0,
            [8.0, 10.0],
        ),
        (Moved::Stretched(steady(2.0)), 0.0, [0.75, 0.25]),
        (Moved::Stretched(steady(0.0)), 0.0, [1.0, 0.0]),
        // A quarter of a turn round the middle.
        (Moved::Turned(0.25), 1.0, [1.0, 1.0]),
        (Moved::Turned(-0.25), 1.0, [0.0, 0.0]),
        // 1 is a quarter of a wave on, and 0 at its start.
        (Moved::Stirred([0.0, 0.25, 0.0, 1.0]), 1.0, [1.25, 0.0]),
        (Moved::Stirred([0.0, 0.25, 0.25, 0.0]), 1.0, [1.0, 0.25]),
        // The sixth of 4 by 2 pages, each shown for half a second.
        (Moved::Paged([4.0, 2.0, 0.5]), 2.5, [1.25, 0.5]),
        (Moved::Paged([4.0, 2.0, 0.5]), 4.0, [1.0, 0.0]),
    ] {
        assert_near(moved(by, time), wanted, &format!("{by:?}"));
    }
}

// spec FTEMAT-9.2: where the corners are on an image
#[test]
fn corners_have_places_on_an_image() {
    let of = |place, eye| {
        let pass = Pass {
            place,
            ..Pass::default()
        };
        square().textures_of(&pass, &sight(eye, 0.0))[1]
    };
    let eye = Vec3::new(1.0, -1.0, 10.0);
    assert_eq!(of(PlaceFrom::Texture, eye), [1.0, 0.0]);
    let ways = [Vec3::new(2.0, 0.0, 0.0), Vec3::new(0.0, 3.0, 0.0)];
    assert_eq!(of(PlaceFrom::Vectors(ways), eye), [2.0, -3.0]);
    assert_eq!(of(PlaceFrom::Normal, eye), [0.0, 0.0]);
    assert_eq!(of(PlaceFrom::View, Vec3::new(0.0, 4.0, 0.0)), [1.0, -5.0]);
    // Seen down the normal it is the normal, and from the side it is the other side.
    assert_near(of(PlaceFrom::Environment, eye), [0.5, 0.0], "above");
    let beside = Vec3::new(1.0, 9.0, 10.0);
    let half = core::f32::consts::FRAC_1_SQRT_2 * 0.5;
    let wanted = [0.5 - half, 0.5 - half];
    assert_near(of(PlaceFrom::Environment, beside), wanted, "beside");
}

// spec FTEMAT-9.4: the colour of the corners
#[test]
fn corners_have_a_color() {
    let of = |color| {
        let pass = Pass {
            color,
            ..Pass::default()
        };
        let colors = square().colors_of(&pass, &WEARER, (&above(0.0), 100.0));
        let [red, green, blue, alpha] = colors[2];
        assert_eq!(alpha.to_bits(), WEARER.alpha.to_bits());
        [red, green, blue]
    };
    for (color, wanted) in [
        (ColorFrom::White, [1.0; 3]),
        (ColorFrom::Wave(steady(0.25)), [0.25; 3]),
        (ColorFrom::Wave(steady(3.0)), [1.0; 3]),
        (ColorFrom::Wave(steady(-3.0)), [0.0; 3]),
        (ColorFrom::Entity, [0.5, 0.25, 1.0]),
        (ColorFrom::EntityInverted, [0.5, 0.75, 0.0]),
        (ColorFrom::Vertex, [0.25, 0.5, 0.75]),
        (ColorFrom::Lighting, [0.25, 0.5, 0.75]),
        (ColorFrom::EntityLighting, [0.25, 0.5, 0.75]),
        (ColorFrom::VertexInverted, [0.75, 0.5, 0.25]),
        (ColorFrom::Constant([0.1, 0.2, 0.3]), [0.1, 0.2, 0.3]),
        (ColorFrom::Shirt, [1.0, 0.0, 0.0]),
        (ColorFrom::Trousers, [0.0, 1.0, 0.0]),
    ] {
        assert_eq!(of(color), wanted, "{color:?}");
    }
}

// spec FTEMAT-9.5: how solid the corners are
#[test]
fn corners_have_an_alpha() {
    let of = |alpha, surface: &Surface| {
        let pass = Pass {
            alpha,
            ..Pass::default()
        };
        let sight = sight(Vec3::new(-1.0, -1.0, 10.0), 0.0);
        let colors = surface.colors_of(&pass, &WEARER, (&sight, 40.0));
        [colors[0][3], colors[1][3]]
    };
    let bare = Surface {
        normals: Vec::new(),
        ..square()
    };
    for (alpha, wanted) in [
        (AlphaFrom::Opaque, 0.5),
        (AlphaFrom::Vertex, 0.5),
        (AlphaFrom::Entity, 0.5),
        (AlphaFrom::Constant(0.25), 0.25),
        (AlphaFrom::Wave(steady(0.75)), 0.75),
        (AlphaFrom::Wave(steady(1.75)), 1.0),
        // The eye is a quarter of 40 away.
        (AlphaFrom::Portal, 0.25),
    ] {
        assert_eq!(of(alpha, &square()), [wanted; 2], "{alpha:?}");
    }
    // The fifth power of how much a corner faces the eye.
    let sideways = (10.0 / 104.0_f32.sqrt()).powi(5);
    let shine = of(AlphaFrom::Specular, &square());
    assert_near(shine, [1.0, sideways], "shine");
    assert_eq!(of(AlphaFrom::Specular, &bare), [0.2; 2]);
}

// spec FTEMAT-9.6: waves move the corners
#[test]
fn corners_move_with_a_wave() {
    let deformed = |deform, time| {
        let mut surface = square();
        surface.deform(&deform, &above(time));
        surface.places.iter().map(|at| at.get()).collect::<Vec<_>>()
    };
    let way = Vec3::new(1.0, 2.0, 3.0);
    let moved = deformed(
        Deform::Move {
            way,
            wave: steady(2.0),
        },
        0.0,
    );
    assert_eq!((moved[0], moved[2]), ([1.0, 3.0, 6.0], [3.0, 5.0, 6.0]));
    let wave = Wave {
        size: 1.0,
        ..steady(0.0)
    };
    let waved = deformed(Deform::Wave { spread: 0.25, wave }, 0.0);
    // Ahead by a quarter of the sum of the place's numbers, which are -2, 0, 2 and 0.
    let heights: Vec<f32> = waved.iter().map(|place| place[2]).collect();
    assert_eq!(heights, [0.5, 0.0, 0.5, 0.0]);
    // A quarter of a turn ahead across the image, and then one in time.
    let quarter = core::f32::consts::FRAC_PI_2;
    let bulged = deformed(Deform::Bulge(Vec3::new(quarter, 3.0, 0.0)), 0.0);
    assert_near([bulged[0][2], bulged[1][2]], [0.0, 3.0], "across");
    let later = deformed(Deform::Bulge(Vec3::new(0.0, 3.0, quarter)), 1.0);
    assert_near([later[0][2], later[1][2]], [3.0; 2], "later");
}

// spec FTEMAT-9.7: a sprite faces the eye, its image upright
#[test]
fn a_sprite_faces_the_eye() {
    let mut surface = square();
    surface.deform(&Deform::Sprite, &above(0.0));
    // Right of the eye is -y and up is x, and 0.707 of the diagonal's half is the side's.
    let side = 2.0_f32.sqrt() * 0.707;
    let wanted = [[side, side], [side, -side], [-side, -side], [-side, side]];
    for (place, [x, y]) in surface.places.iter().zip(wanted) {
        assert_near(place.get(), [x, y, 0.0], "sprite");
    }
    let mut single = square();
    single.indices.truncate(3);
    single.deform(&Deform::Sprite, &above(0.0));
    single.deform(&Deform::Beam, &above(0.0));
    assert_eq!(single.places, square().places);
}

// spec FTEMAT-9.7: a beam keeps its long side, and turns round it to the eye
#[test]
fn a_beam_turns_round_its_long_side() {
    let beam = Surface {
        places: vec![
            Vec3::new(-5.0, -1.0, 0.0),
            Vec3::new(5.0, -1.0, 0.0),
            Vec3::new(5.0, 1.0, 0.0),
            Vec3::new(-5.0, 1.0, 0.0),
        ],
        ..square()
    };
    // From the side, the beam stands up.
    let mut turned = beam.clone();
    turned.deform(&Deform::Beam, &sight(Vec3::new(3.0, 20.0, 0.0), 0.0));
    for (place, was) in turned.places.iter().zip(&beam.places) {
        assert!((place.x() - was.x()).abs() < CLOSE, "{place:?}");
        assert!(place.y().abs() < CLOSE, "{place:?}");
        assert!((place.z().abs() - 1.0).abs() < CLOSE, "{place:?}");
    }
    let [a, b, c, d] = [0, 1, 2, 3].map(|n: usize| turned.places[n].z());
    assert!((a - b).abs() < CLOSE && (c - d).abs() < CLOSE && (a + c).abs() < CLOSE);
    // From above it is as it was, or turned over.
    let mut kept = beam.clone();
    kept.deform(&Deform::Beam, &above(0.0));
    for (place, was) in kept.places.iter().zip(&beam.places) {
        let [x, y, z] = place.get();
        let [was_x, was_y, _] = was.get();
        assert_near([x, y.abs(), z], [was_x, was_y.abs(), 0.0], "beam");
    }
}

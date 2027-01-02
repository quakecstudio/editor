// SPDX-License-Identifier: GPL-3.0-or-later

//! The passes of materials as the GPU mixes them, each on a page that is there already.

use super::*;
use crate::material::{
    AlphaTest, Blend, Channels, DepthTest, DepthWrite, Factor, Hidden, Nearer, PassState,
};

/// What is there, and what the pass draws over it: its colour and its alpha.
const THERE: [f32; 3] = [0.5, 1.0, 0.25];
const DRAWN: [f32; 4] = [0.25, 0.5, 1.0, 0.25];

/// One triangle over the whole image.
struct Layer {
    state: PassState,
    color: [f32; 4],
    /// How far above the map's face it is, which the eye is 40 above.
    height: f32,
    turned: bool,
}

impl Default for Layer {
    fn default() -> Self {
        Self {
            state: PassState::default(),
            color: DRAWN,
            height: 20.0,
            turned: false,
        }
    }
}

/// The page that is there.
fn page() -> Layer {
    let [red, green, blue] = THERE;
    Layer {
        state: PassState {
            write: DepthWrite::Writes,
            ..PassState::default()
        },
        color: [red, green, blue, 1.0],
        height: 10.0,
        turned: false,
    }
}

/// The middle of the image with `layers` drawn in their order, in the fog that is so dense.
fn drawn_in(density: f32, layers: &[Layer]) -> [u8; 4] {
    let skin = [Image {
        width: 1,
        height: 1,
        rgba: vec![255; 4],
    }];
    let assets = Assets {
        skins: &skin,
        skin_splits: &[],
        skin_readings: &[],
        conchars: None,
        ..Assets::default()
    };
    let (state, renderer, _) = renderer_of(&seen_from_above(), &[255], &assets);
    let mut callback = frame();
    callback.view.fog = Fog {
        color: [1.0, 0.0, 0.0],
        density,
    };
    for (n, layer) in layers.iter().enumerate() {
        let [red, green, blue, alpha] = layer.color;
        let corner = |x: f32, y: f32| AliasVertex {
            position: [x, y, layer.height],
            texture: [0.5, 0.5],
            shade: [red, green, blue],
            alpha,
        };
        let mut corners = [
            corner(-50.0, -50.0),
            corner(-50.0, 200.0),
            corner(200.0, -50.0),
        ];
        if layer.turned {
            corners.reverse();
        }
        callback.models.vertices.extend(corners);
        callback.models.draws.push(AliasDraw {
            skin: 0,
            first: u32::try_from(n * 3).unwrap(),
            count: 3,
            pass: EntityPass::Opaque,
            blend: SkinBlend::Pass(layer.state),
            sort: Sort::Opaque,
        });
    }
    pixel(&render(&state, renderer, &callback, BLACK), 32, 32)
}

fn drawn(layers: &[Layer]) -> [u8; 4] {
    drawn_in(0.0, layers)
}

fn bytes([red, green, blue]: [f32; 3]) -> [u8; 4] {
    [
        byte(red * 255.0),
        byte(green * 255.0),
        byte(blue * 255.0),
        255,
    ]
}

fn assert_drawn(found: [u8; 4], wanted: [f32; 3], about: &str) {
    let wanted = bytes(wanted);
    assert!(near(found, wanted, 1), "{about}: {found:?} for {wanted:?}");
}

// spec FTEMAT-8.1: what each way of mixing makes of a pass and what is there
#[test]
fn a_pass_is_mixed_with_what_is_there() {
    let each = |mix: fn(f32, f32, f32) -> f32| {
        let [red, green, blue, alpha] = DRAWN;
        let mixed = [red, green, blue].into_iter().zip(THERE);
        let mixed: Vec<f32> = mixed.map(|(s, d)| mix(s, d, alpha).min(1.0)).collect();
        <[f32; 3]>::try_from(mixed).unwrap()
    };
    let factors = |source, target| Some(Blend::of(source, target));
    for (blend, wanted) in [
        (None, each(|s, _, _| s)),
        (Some(Blend::OPAQUE), each(|s, _, _| s)),
        (Some(Blend::ALPHA), each(|s, d, a| s * a + d * (1.0 - a))),
        (Some(Blend::MULTIPLIED), each(|s, d, a| s + d * (1.0 - a))),
        (Some(Blend::ADD), each(|s, d, _| s + d)),
        (Some(Blend::FILTER), each(|s, d, _| s * d)),
        (Some(Blend::FILTER_OF_SOURCE), each(|s, d, _| s * d)),
        (
            factors(Factor::LessTargetColor, Factor::LessSourceColor),
            each(|s, d, _| s * (1.0 - d) + d * (1.0 - s)),
        ),
        (
            factors(Factor::Zero, Factor::SourceAlpha),
            each(|_, d, a| d * a),
        ),
        // What is on the screen is solid.
        (
            factors(Factor::TargetAlpha, Factor::LessTargetAlpha),
            each(|s, _, _| s),
        ),
        (
            factors(Factor::LessTargetAlpha, Factor::TargetAlpha),
            each(|_, d, _| d),
        ),
    ] {
        let pass = Layer {
            state: PassState {
                blend,
                ..PassState::default()
            },
            ..Layer::default()
        };
        assert_drawn(drawn(&[page(), pass]), wanted, &format!("{blend:?}"));
    }
}

// spec FTEMAT-8.2: which texels each test leaves out
#[test]
fn a_test_leaves_texels_out() {
    let shown = |test, alpha| {
        let [red, green, blue, _] = DRAWN;
        let pass = Layer {
            state: PassState {
                test,
                ..PassState::default()
            },
            color: [red, green, blue, alpha],
            ..Layer::default()
        };
        let found = drawn(&[page(), pass]);
        let is_there = near(found, bytes(THERE), 1);
        assert!(is_there || near(found, bytes([red, green, blue]), 1));
        !is_there
    };
    let at = |test| [0.0, 0.25, 0.5, 1.0].map(|alpha| shown(test, alpha));
    assert_eq!(at(AlphaTest::All), [true; 4]);
    assert_eq!(at(AlphaTest::Above0), [false, true, true, true]);
    assert_eq!(at(AlphaTest::Below128), [true, true, false, false]);
    assert_eq!(at(AlphaTest::From128), [false, false, true, true]);
}

/// Whether a pass of `state` is seen at `height`, where the page that is there is at 10.
fn is_seen(state: PassState, height: f32, turned: bool) -> bool {
    let pass = Layer {
        state,
        height,
        turned,
        ..Layer::default()
    };
    !near(drawn(&[page(), pass]), bytes(THERE), 1)
}

// spec FTEMAT-8.1: what a pass is drawn before and behind of
#[test]
fn a_pass_is_tested_by_its_depth() {
    let at = |depth| {
        let state = PassState {
            depth,
            ..PassState::default()
        };
        [0.0, 10.0, 20.0].map(|height| is_seen(state, height, false))
    };
    assert_eq!(at(DepthTest::AsCloseOrCloser), [false, true, true]);
    assert_eq!(at(DepthTest::Equal), [false, true, false]);
    assert_eq!(at(DepthTest::Closer), [false, false, true]);
    assert_eq!(at(DepthTest::Further), [true, false, false]);
    assert_eq!(at(DepthTest::Always), [true, true, true]);
}

// spec FTEMAT-8.1: a pass hides what is behind it only when it writes its depth
#[test]
fn a_pass_writes_its_depth() {
    let hides = |write| {
        let pass = Layer {
            state: PassState {
                write,
                ..PassState::default()
            },
            ..Layer::default()
        };
        // The page comes after what is over it.
        near(drawn(&[pass, page()]), bytes([0.25, 0.5, 1.0]), 1)
    };
    assert!(hides(DepthWrite::Writes));
    assert!(!hides(DepthWrite::Leaves));
}

// spec FTEMAT-8.1: `polygonoffset` draws something in front of what it lies on
#[test]
fn a_decal_is_nearer_than_its_place() {
    let seen = |nearer| {
        let state = PassState {
            nearer,
            ..PassState::default()
        };
        is_seen(state, 9.9999, false)
    };
    assert!(!seen(Nearer::NotAtAll));
    assert!(seen(Nearer::By(25)));
}

// spec FTEMAT-8.1: `cull` says which side of a triangle is not drawn
#[test]
fn a_side_of_a_triangle_is_hidden() {
    let sides = |hidden| {
        let state = PassState {
            hidden,
            ..PassState::default()
        };
        [false, true].map(|turned| is_seen(state, 20.0, turned))
    };
    assert_eq!(sides(Hidden::Back), [true, false]);
    assert_eq!(sides(Hidden::Front), [false, true]);
    assert_eq!(sides(Hidden::Neither), [true, true]);
}

// spec FTEMAT-8.1: a pass changes only the channels of its `maskcolor`
#[test]
fn a_pass_changes_its_channels() {
    for (channels, wanted) in [
        ([true, false, false, true], [0.25, 1.0, 0.25]),
        ([false, true, false, true], [0.5, 0.5, 0.25]),
        ([false, false, true, false], [0.5, 1.0, 1.0]),
    ] {
        let pass = Layer {
            state: PassState {
                channels: Channels(channels),
                ..PassState::default()
            },
            ..Layer::default()
        };
        let about = format!("{channels:?}");
        assert_drawn(drawn(&[page(), pass]), wanted, &about);
    }
}

// spec FTEMAT-8.4: in fog, what a pass adds or multiplies by goes away, and what it covers goes to
// the colour of the fog
#[test]
fn fog_leaves_no_trace_of_a_pass() {
    const FOG: [f32; 3] = [1.0, 0.0, 0.0];
    for blend in [
        None,
        Some(Blend::ALPHA),
        Some(Blend::ADD),
        Some(Blend::FILTER),
        Some(Blend::FILTER_OF_SOURCE),
        Some(Blend::MULTIPLIED),
        Some(Blend::DOUBLED),
        Some(Blend::of(Factor::Zero, Factor::LessSourceColor)),
        Some(Blend::of(Factor::LessTargetColor, Factor::LessSourceColor)),
    ] {
        let pass = Layer {
            state: PassState {
                blend,
                ..PassState::default()
            },
            ..Layer::default()
        };
        let found = drawn_in(640.0, &[page(), pass]);
        assert_drawn(found, FOG, &format!("{blend:?}"));
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

#![expect(
    clippy::unwrap_used,
    clippy::float_cmp_const,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test; the values are computed as \
              the port does"
)]

use qs_client::DrawLooks;

use super::{ClassColors, Looks, Rotates, Stretch, Turn, narrow};
use crate::mesh::Palette;

const SCALE_TYPE_XYONLY: i32 = 8;
const SCALE_TYPE_ZONLY: i32 = 16;
const SCALE_TYPE_UNKNOWN: i32 = 24;
const SCALE_ORIGIN_BOTTOM: i32 = 32;
const SCALE_ORIGIN_TOP: i32 = 64;
const SCALE_ORIGIN_UNKNOWN: i32 = 96;
const DRF_TRANSLUCENT: i32 = 128;
const MLS_TORCH: i32 = 3;
const MLS_ABSLIGHT: i32 = 7;
/// `(200 / 100 - 1) * 127.95`.
const DOUBLE_SHIFT: f32 = 127.95;

fn looks(spec: DrawLooks) -> Looks {
    Looks(spec)
}

fn doubled(drawflags: i32) -> Looks {
    looks(DrawLooks {
        scale: 200,
        drawflags,
        ..DrawLooks::default()
    })
}

const STILL: ([f32; 3], f32) = ([0.0; 3], 0.0);

// spec H2-22.1: an EF_ROTATE model's light is "60 + 34 + sin(origin[0] + origin[1] +
// cl.time*3.8) * 34", whatever its model light style.
#[test]
fn a_rotating_model_swings_its_light() {
    let looks = looks(DrawLooks {
        drawflags: MLS_ABSLIGHT,
        abslight: 5,
        ..DrawLooks::default()
    });
    let light = looks.light(Rotates::Yes, ([1.0, 2.0, 0.0], 0.5), |_| 0);
    let expected = narrow(94.0 + (3.0_f64 + 0.5 * 3.8).sin() * 34.0);
    assert_eq!(light, Some(expected));
}

// spec H2-22.1: MLS_NONE leaves the light found at the entity.
#[test]
fn no_model_light_style_finds_the_light() {
    assert_eq!(
        looks(DrawLooks::default()).light(Rotates::No, STILL, |_| 200),
        None
    );
}

// spec H2-22.1: MLS_ABSLIGHT lights the model at its abslight, uncapped.
#[test]
fn abslight_lights_at_its_value() {
    let looks = looks(DrawLooks {
        drawflags: MLS_ABSLIGHT,
        abslight: 250,
        ..DrawLooks::default()
    });
    assert_eq!(looks.light(Rotates::No, STILL, |_| 0), Some(250.0));
}

// spec H2-22.1: another model light style lights at "d_lightstylevalue[24+mls]/2", an
// integer half.
#[test]
fn a_model_light_style_lights_at_half_its_style() {
    let looks = looks(DrawLooks {
        drawflags: MLS_TORCH,
        ..DrawLooks::default()
    });
    let light = looks.light(Rotates::No, STILL, |s| if s == 27 { 263 } else { 0 });
    assert_eq!(light, Some(131.0));
}

// spec H2-22.3: a scale of 0 or 100, with no EF_ROTATE, keeps the model as it is.
#[test]
fn full_and_unset_scales_keep_the_model() {
    for scale in [0, 100] {
        let looks = looks(DrawLooks {
            scale,
            ..DrawLooks::default()
        });
        assert_eq!(looks.stretch(Rotates::No, STILL), Stretch::NONE);
    }
}

// spec H2-22.3: SCALE_TYPE_UNIFORM about SCALE_ORIGIN_CENTER scales every axis and shifts
// each by "(entScale-1.0)*127.95" of the model's scale.
#[test]
fn a_uniform_scale_about_the_centre_stretches_every_axis() {
    let stretch = doubled(0).stretch(Rotates::No, STILL);
    assert_eq!(stretch.factor, [2.0; 3]);
    assert_eq!(stretch.shift, [DOUBLE_SHIFT; 3]);
    assert_eq!(stretch.lift, 0.0);
}

// spec H2-22.3: SCALE_TYPE_XYONLY keeps z, whose zfact is 1.0, and SCALE_TYPE_ZONLY keeps x
// and y, whose xyfact is 1.0.
#[test]
fn one_axis_types_keep_the_other_axes() {
    let xy = doubled(SCALE_TYPE_XYONLY).stretch(Rotates::No, STILL);
    assert_eq!(xy.factor, [2.0, 2.0, 1.0]);
    assert_eq!(xy.shift, [DOUBLE_SHIFT, DOUBLE_SHIFT, 1.0]);
    let z = doubled(SCALE_TYPE_ZONLY).stretch(Rotates::No, STILL);
    assert_eq!(z.factor, [1.0, 1.0, 2.0]);
    assert_eq!(z.shift, [1.0, 1.0, DOUBLE_SHIFT]);
}

// spec H2-22.3: SCALE_ORIGIN_BOTTOM keeps z's origin; SCALE_ORIGIN_TOP shifts it twice.
#[test]
fn the_bottom_and_top_origins_move_z() {
    let bottom = doubled(SCALE_ORIGIN_BOTTOM).stretch(Rotates::No, STILL);
    assert_eq!(bottom.shift, [DOUBLE_SHIFT, DOUBLE_SHIFT, 0.0]);
    let top = doubled(SCALE_ORIGIN_TOP).stretch(Rotates::No, STILL);
    assert_eq!(
        top.shift,
        [
            DOUBLE_SHIFT,
            DOUBLE_SHIFT,
            narrow(f64::from(DOUBLE_SHIFT) * 2.0)
        ]
    );
}

// spec H2-22.3: a scale type or origin of none of the three leaves the model as it is.
#[test]
fn an_unknown_type_or_origin_keeps_the_model() {
    for flags in [SCALE_TYPE_UNKNOWN, SCALE_ORIGIN_UNKNOWN] {
        assert_eq!(doubled(flags).stretch(Rotates::No, STILL), Stretch::NONE);
    }
}

// spec H2-22.3: an EF_ROTATE model floats "sin(origin[0] + origin[1] + cl.time*3) * 5.5".
#[test]
fn a_rotating_model_floats() {
    let stretch = looks(DrawLooks::default()).stretch(Rotates::Yes, ([1.0, 2.0, 9.0], 0.5));
    assert_eq!(stretch.lift, narrow((3.0_f64 + 1.5).sin() * 5.5));
    assert_eq!(stretch.factor, [1.0; 3]);
}

// spec H2-22.3: the stretch is tmatrix: each vertex times scale*entScale, plus scale_origin
// less scale times the shift, plus the float on z.
#[test]
fn a_stretch_moves_a_vertex_as_tmatrix_does() {
    let stretch = Stretch {
        factor: [2.0, 1.0, 3.0],
        shift: [4.0, 0.0, 1.0],
        lift: 0.5,
    };
    let scale = [0.5, 1.0, 2.0];
    let origin = [-8.0, 2.0, 10.0];
    // Vertex 10 of each axis: 10 * scale + origin.
    let position = [-3.0, 12.0, 30.0];
    let moved = stretch.apply(position, scale, origin);
    assert_eq!(
        moved,
        [
            10.0 * 0.5 * 2.0 - 8.0 - 0.5 * 4.0,
            12.0,
            60.0 + 10.0 - 2.0 + 0.5
        ]
    );
    assert_eq!(Stretch::NONE.apply(position, scale, origin), position);
}

// spec H2-22.4: DRF_TRANSLUCENT draws at r_wateralpha; any other entity at 1.
#[test]
fn translucency_takes_the_water_alpha() {
    let translucent = looks(DrawLooks {
        drawflags: DRF_TRANSLUCENT,
        ..DrawLooks::default()
    });
    assert_eq!(translucent.alpha(0.33), 0.33);
    let plain = looks(DrawLooks::default());
    assert_eq!(plain.alpha(0.33), 1.0);
}

// spec H2-22.2: colorshade 0 is white; another is its row's colour over its alpha,
// "RTint[i*16 + p] = ((float)r) / ((float)ColorPercent[15-p])".
#[test]
fn a_colour_shade_tints_by_its_row_over_its_alpha() {
    let bytes: Vec<u8> = (0..=255_u8).flat_map(|i| [i, 50, 0]).collect();
    let palette = Palette::read(&bytes).unwrap();
    assert_eq!(palette.tint(0), [1.0; 3]);
    // Row 1 is ColorIndex[1], 31; step 15 is ColorPercent[0], 25.
    assert_eq!(palette.tint(31), [31.0 / 25.0, 50.0 / 25.0, 0.0]);
    // Row 2 is ColorIndex[2], 47; step 0 is ColorPercent[15], 247.
    assert_eq!(palette.tint(32), [47.0 / 247.0, 50.0 / 247.0, 0.0]);
}

// spec H2-22.6: a brush entity's MLS_ABSLIGHT lights it at abslight / 255 with no lightmap, a
// DRF_TRANSLUCENT one at 1 and r_wateralpha, any other by its lightmaps with no alpha of its own
#[test]
fn a_brush_entitys_looks_give_its_light_and_alpha() {
    let absolute = looks(DrawLooks {
        drawflags: MLS_ABSLIGHT | DRF_TRANSLUCENT,
        abslight: 51,
        ..DrawLooks::default()
    });
    assert_eq!(absolute.brush_light(), Some(0.2));
    assert_eq!(absolute.brush_alpha(0.33), Some(0.33));
    let translucent = looks(DrawLooks {
        drawflags: DRF_TRANSLUCENT,
        abslight: 51,
        ..DrawLooks::default()
    });
    assert_eq!(translucent.brush_light(), Some(1.0));
    let torch = looks(DrawLooks {
        drawflags: MLS_TORCH,
        ..DrawLooks::default()
    });
    assert_eq!(torch.brush_light(), None);
    assert_eq!(torch.brush_alpha(0.33), None);
}

// spec H2-22.8: R_RotateForEntity2 rolls "-e->angles[2]", Quake's R_RotateForEntity
// "e->angles[2]"; pitch and yaw turn the same
#[test]
fn hexen2_rolls_the_other_way() {
    let up = [0.0, 0.0, 1.0];
    let rolled = |turn: Turn| turn.place([0.0; 3], [0.0, 0.0, 90.0], up).map(f32::round);
    assert_eq!(rolled(Turn::Quake), [0.0, -1.0, 0.0]);
    assert_eq!(rolled(Turn::Hexen2), [0.0, 1.0, 0.0]);
    let forward = [1.0, 0.0, 0.0];
    let turned = |turn: Turn| turn.place([1.0, 2.0, 3.0], [30.0, 45.0, 0.0], forward);
    assert_eq!(turned(Turn::Quake), turned(Turn::Hexen2));
}

// spec H2-22.8: EF_FACE_VIEW's yaw and pitch toward the eye are whole degrees, each below 0
// taken round once; an eye straight above is pitch 90, straight below 270, yaw 0
#[test]
fn a_model_facing_the_view_turns_toward_the_eye() {
    let facing = |eye| Turn::facing(eye, [0.0; 3]);
    assert_eq!(
        facing([0.0, 0.0, 5.0]),
        Turn::FacingView {
            pitch: 90.0,
            yaw: 0.0
        }
    );
    assert_eq!(
        facing([0.0, 0.0, -5.0]),
        Turn::FacingView {
            pitch: 270.0,
            yaw: 0.0
        }
    );
    // Behind, right and below: atan2 gives -135 degrees, and -31.01 truncates to -31.
    assert_eq!(
        facing([-1.0, -1.0, -0.85]),
        Turn::FacingView {
            pitch: 329.0,
            yaw: 225.0
        }
    );
    // 26.56 degrees truncates to 26.
    assert_eq!(
        facing([2.0, 1.0, 0.0]),
        Turn::FacingView {
            pitch: 0.0,
            yaw: 26.0
        }
    );
}

// spec H2-22.8: the facing model is turned by the roll first, then the yaw, then the pitch:
// "glRotatef_fp (-angles[0], 0, 1, 0); glRotatef_fp (angles[1], 0, 0, 1)"
#[test]
fn a_facing_model_pitches_after_it_turns() {
    let turn = Turn::FacingView {
        pitch: 90.0,
        yaw: 90.0,
    };
    // x turned by the yaw to y, which the pitch about y leaves; Quake's order would pitch x
    // up to z first.
    let moved = turn.place([0.0; 3], [0.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
    assert_eq!(moved.map(f32::round), [0.0, 1.0, 0.0]);
    // y turned by the yaw to -x, which "-angles[0]" about y, -90 degrees, takes to -z.
    let moved = turn.place([0.0; 3], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
    assert_eq!(moved.map(f32::round).map(|c| c + 0.0), [0.0, 0.0, -1.0]);
}

/// `gfx/player.lmp`'s rows: the first, then 14 for each of classes 2, 3 and the rest.
const LMP_ROWS: usize = 1 + 3 * 14;
/// The first byte of class 2's rows after the first, whose `color_offsets` entry is 0.
const CRUSADER: usize = 256;

/// A `gfx/player.lmp` of all 255, with `marks` set: (byte, value).
fn lmp(marks: &[(usize, u8)]) -> ClassColors {
    let mut bytes = vec![255; LMP_ROWS * 256];
    for &(at, value) in marks {
        bytes[at] = value;
    }
    ClassColors::new(bytes)
}

// spec H2-22.9: R_TranslatePlayerSkin's table moves each index its class's shirt row marks
// (not 255) to the chosen colour's row, 1 to 10, then each its trousers row marks, which wins;
// a colour of 0 or over 10 moves none
#[test]
fn a_class_translates_its_marked_indices() {
    // Crusader: index 5 is marked in both rows, index 6 in the shirt's only.
    let colors = lmp(&[
        (CRUSADER + 5, 0),
        (CRUSADER + 6, 0),
        (CRUSADER + 256 + 5, 0),
        // Colour 4's row, the shirt's choice, and colour 2's, the trousers'.
        (CRUSADER + 512 + 3 * 256 + 5, 40),
        (CRUSADER + 512 + 3 * 256 + 6, 41),
        (CRUSADER + 512 + 256 + 5, 20),
    ]);
    let table = colors.table(2, 0x42).unwrap();
    assert_eq!((table[5], table[6], table[7]), (20, 41, 7));
    // No trousers: the shirt keeps index 5.
    assert_eq!(colors.table(2, 0x40).unwrap()[5], 40);
    let identity: Vec<u8> = (0..=255).collect();
    for none in [0x00, 0xb0, 0xbb, 0xff] {
        assert_eq!(
            colors.table(2, none).unwrap().to_vec(),
            identity,
            "{none:#x}"
        );
    }
    // Paladin's rows start 28 rows on.
    let paladin = lmp(&[
        (CRUSADER + 28 * 256 + 9, 0),
        (CRUSADER + 28 * 256 + 512 + 9, 33),
    ]);
    assert_eq!(paladin.table(1, 0x10).unwrap()[9], 33);
    assert_eq!(paladin.table(2, 0x10).unwrap()[9], 9);
}

// spec H2-22.9: a class outside color_offsets, or a row past the file's end, which C reads
// past, gives no table; colours that read no row need none
#[test]
fn a_class_or_row_out_of_range_gives_no_table() {
    let colors = lmp(&[]);
    assert!(colors.table(0, 0x11).is_none());
    assert!(colors.table(6, 0x11).is_none());
    assert!(colors.table(5, 0x11).is_some());
    let short = ClassColors::new(vec![255; 3 * 256]);
    assert!(short.table(2, 0x11).is_none());
    assert_eq!(short.table(2, 0).unwrap()[200], 200);
    assert!(ClassColors::new(Vec::new()).table(2, 0).is_some());
}

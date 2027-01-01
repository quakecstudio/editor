// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code: a failed unwrap, index or overflow is a failed test"
)]

use qs_bsp::{
    BSP_HEADER_LUMPS, BSP_HEADNODE_SLOTS, Bsp, BspVersion, Face, Lit, Lump, Model, Node, Plane,
    SURF_DRAWTILED, Texinfo,
};

use super::{LightColor, UNSET_STYLE_SCALE, light_point};
use qs_units::Vec3;

/// Every style as the map was lit.
pub(crate) const UNSET: &dyn Fn(u8) -> u32 = &|_| UNSET_STYLE_SCALE;
const UNCOLORED: &dyn Fn(u8) -> [u32; 3] = &|_| [UNSET_STYLE_SCALE; 3];

/// One face of a test map: a 64 by 32 rectangle in the z = 0 plane.
pub(crate) struct MapSpec {
    /// The face's flags.
    flags: u32,
    /// The face's styles.
    styles: [u8; 4],
    /// Where its samples start in the lighting lump; -1 for none.
    lightofs: i32,
}

impl Default for MapSpec {
    fn default() -> Self {
        Self {
            flags: 0,
            styles: [0, 255, 255, 255],
            lightofs: 0,
        }
    }
}

/// The face's lightmap: `(64>>4)+1` by `(32>>4)+1` samples.
const LIGHTMAP: [usize; 2] = [5, 3];

/// The test map: its one face lies in the z = 0 plane of node 0, whose sides are leaves.
pub(crate) fn bsp<'a>(spec: &MapSpec, lighting: &'a [u8]) -> Bsp<'a> {
    Bsp {
        version: BspVersion::Bsp29,
        format: qs_bsp::BspFormat::Quake,
        lumps: [Lump::default(); BSP_HEADER_LUMPS],
        bytes: &[],
        entity_lump: b"",
        planes: vec![Plane {
            normal: [0.0, 0.0, 1.0],
            dist: 0.0,
            plane_type: 2,
            signbits: 0,
        }],
        textures: vec![None],
        vertexes: Vec::new(),
        visibility: b"",
        nodes: vec![Node {
            planenum: 0,
            children: [-1, -2],
            mins: [0.0; 3],
            maxs: [64.0, 32.0, 0.0],
            firstface: 0,
            numfaces: 1,
        }],
        texinfo: vec![Texinfo {
            vecs: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0]],
            miptex: 0,
            texture: None,
            flags: 0,
            mipadjust: 1,
        }],
        faces: vec![Face {
            planenum: 0,
            side: 0,
            firstedge: 0,
            numedges: 0,
            texinfo: 0,
            styles: spec.styles,
            lightofs: spec.lightofs,
            texturemins: [0, 0],
            extents: [64, 32],
            flags: spec.flags,
            lightmap_size: LIGHTMAP,
        }],
        lighting,
        clipnodes: Vec::new(),
        leafs: Vec::new(),
        marksurfaces: Vec::new(),
        edges: Vec::new(),
        surfedges: Vec::new(),
        models: vec![Model {
            mins: [0.0; 3],
            maxs: [64.0, 32.0, 0.0],
            origin: [0.0; 3],
            headnode: [0; BSP_HEADNODE_SLOTS],
            visleafs: 0,
            firstface: 0,
            numfaces: 1,
            radius: 0.0,
        }],
    }
}

/// Fifteen samples of each of `values`, one style after another.
pub(crate) fn samples(values: &[u8]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|&v| [v; LIGHTMAP[0] * LIGHTMAP[1]])
        .collect()
}

/// Fifteen samples numbered 0, 10, 20, ... row by row.
fn numbered() -> Vec<u8> {
    (0..LIGHTMAP[0] * LIGHTMAP[1])
        .map(|i| u8::try_from(i * 10).unwrap())
        .collect()
}

// spec REND-4.10: the light is the face's sample below the point, at (dt>>4) rows of
// (extents>>4)+1 and ds>>4 columns, times the style value, >> 8
#[test]
fn the_light_is_the_sample_below_the_point() {
    let lighting = numbered();
    let map = bsp(&MapSpec::default(), &lighting);
    // ds 40 >> 4 = 2, dt 20 >> 4 = 1: sample 1*5 + 2 = 7.
    assert_eq!(light_point(&map, UNSET, Vec3::new(40.0, 20.0, 10.0)), 70);
    assert_eq!(light_point(&map, UNSET, Vec3::new(0.0, 0.0, 2000.0)), 0);
}

// spec REND-4.10: the styles' samples are summed, each at the unset style's value
#[test]
fn every_style_adds_its_sample() {
    let lighting = samples(&[10, 20]);
    let spec = MapSpec {
        styles: [0, 1, 255, 255],
        ..MapSpec::default()
    };
    assert_eq!(
        light_point(&bsp(&spec, &lighting), UNSET, Vec3::new(8.0, 8.0, 1.0)),
        30
    );
}

// spec REND-4.10: a map with no lighting lump is 255; a line that crosses no face, or ends
// above it, or a face outside its extents, is 0
#[test]
fn unlit_maps_and_misses() {
    let lighting = samples(&[64]);
    assert_eq!(
        light_point(
            &bsp(&MapSpec::default(), &[]),
            UNSET,
            Vec3::new(8.0, 8.0, 1.0)
        ),
        255
    );
    let map = bsp(&MapSpec::default(), &lighting);
    assert_eq!(light_point(&map, UNSET, Vec3::new(8.0, 8.0, 3000.0)), 0);
    assert_eq!(light_point(&map, UNSET, Vec3::new(8.0, 8.0, -1.0)), 0);
    assert_eq!(light_point(&map, UNSET, Vec3::new(100.0, 8.0, 1.0)), 0);
    assert_eq!(light_point(&map, UNSET, Vec3::new(-1.0, 8.0, 1.0)), 0);
    assert_eq!(light_point(&map, UNSET, Vec3::new(8.0, 8.0, 1.0)), 64);
}

// spec REND-4.10: a face hit with no samples is 0, and a tiled face is passed over
#[test]
fn faces_with_no_samples_or_drawn_tiled() {
    let lighting = samples(&[64]);
    let dark = MapSpec {
        lightofs: -1,
        ..MapSpec::default()
    };
    assert_eq!(
        light_point(&bsp(&dark, &lighting), UNSET, Vec3::new(8.0, 8.0, 1.0)),
        0
    );
    let tiled = MapSpec {
        flags: SURF_DRAWTILED,
        ..MapSpec::default()
    };
    assert_eq!(
        light_point(&bsp(&tiled, &lighting), UNSET, Vec3::new(8.0, 8.0, 1.0)),
        0
    );
}

#[test]
fn a_node_that_is_its_own_child_ends() {
    let lighting = samples(&[64]);
    let mut map = bsp(&MapSpec::default(), &lighting);
    map.nodes[0].children = [0, 0];
    // The walk stops at the node count instead of recursing for ever, then finds the face.
    assert_eq!(light_point(&map, UNSET, Vec3::new(8.0, 8.0, 1.0)), 64);
}

/// Three nodes: node 0's plane is z = 4 with node 1 in front and node 2 behind; node 1's is
/// z = 8 and holds both faces, node 2's is z = -8 and holds face 0.
/// Face 0 starts at texel 16 and spans 64 by 32, its samples 10 + i; face 1 starts at 0 and
/// spans 128 by 128, its samples 100 + i. The texture axes slope: `s = x + z + 2`,
/// `t = y + 4`.
fn tree(lighting: &[u8]) -> qs_bsp::Bsp<'_> {
    let mut map = bsp(&MapSpec::default(), lighting);
    let plane = map.planes[0];
    map.planes = vec![
        qs_bsp::Plane { dist: 4.0, ..plane },
        qs_bsp::Plane { dist: 8.0, ..plane },
        qs_bsp::Plane {
            dist: -8.0,
            ..plane
        },
    ];
    let node = map.nodes[0];
    map.nodes = vec![
        qs_bsp::Node {
            planenum: 0,
            children: [1, 2],
            numfaces: 0,
            ..node
        },
        qs_bsp::Node {
            planenum: 1,
            numfaces: 2,
            ..node
        },
        qs_bsp::Node {
            planenum: 2,
            numfaces: 1,
            ..node
        },
    ];
    map.texinfo[0].vecs = [[1.0, 0.0, 1.0, 2.0], [0.0, 1.0, 0.0, 4.0]];
    let first = map.faces[0];
    map.faces[0].texturemins = [16, 16];
    map.faces.push(qs_bsp::Face {
        texturemins: [0, 0],
        extents: [128, 128],
        lightmap_size: [9, 9],
        lightofs: 15,
        ..first
    });
    map
}

fn tree_lighting() -> Vec<u8> {
    (0..15_u8)
        .map(|i| 10 + i)
        .chain((0..81_u8).map(|i| 100 + i))
        .collect()
}

// spec REND-4.10: the walk takes the near side first, crossing each plane at front/(front-back)
// of the way, and the face's s and t include the texinfo's offsets
#[test]
fn the_walk_crosses_each_plane_where_the_line_does() {
    let lighting = tree_lighting();
    let map = tree(&lighting);
    let light = |x: f32, y: f32, z: f32| light_point(&map, UNSET, Vec3::new(x, y, z));
    // At z = 8: s = x + 10, t = y + 4; face 0's sample ((t-16)>>4)*5 + ((s-16)>>4).
    assert_eq!(light(21.0, 12.0, 10.0), 10);
    assert_eq!(light(22.0, 12.0, 10.0), 11);
    assert_eq!(light(22.0, 12.0, 300.0), 11);
    // Starting on node 1's plane: front is 0, which is not behind it.
    assert_eq!(light(22.0, 12.0, 8.0), 11);
    // Ending on it: back is 0, the same side as the start, so nothing is crossed.
    assert_eq!(light(22.0, 12.0, 2056.0), 0);
    // Below node 0's plane both ends are behind it: node 2, crossed at z = -8, s = x - 6.
    assert_eq!(light(22.0, 12.0, 2.0), 10);
    assert_eq!(light(38.0, 12.0, 2.0), 11);
    // On node 0's plane: front is 0, so node 1 is the near side, where the line from the
    // plane to itself crosses nothing; the far side, node 2, is hit.
    assert_eq!(light(38.0, 12.0, 4.0), 11);
}

// spec REND-4.10: a face is hit when s - texturemins and t - texturemins are each from 0 to its
// extents; otherwise the next face is tried
#[test]
fn a_face_is_hit_within_its_extents_inclusive() {
    let lighting = tree_lighting();
    let map = tree(&lighting);
    let light = |x: f32, y: f32| light_point(&map, UNSET, Vec3::new(x, y, 10.0));
    // s = 16 and t = 16, face 0's first texel.
    assert_eq!(light(6.0, 12.0), 10);
    // s = 15: before face 0, so face 1's sample (15>>4) + (16>>4)*9.
    assert_eq!(light(5.0, 12.0), 109);
    // t = 15: before face 0, so face 1's (16>>4) + (15>>4)*9.
    assert_eq!(light(6.0, 11.0), 101);
    // s = 80, face 0's last: ds 64.
    assert_eq!(light(70.0, 12.0), 14);
    // s = 81: past face 0, face 1's (81>>4) + 9.
    assert_eq!(light(71.0, 12.0), 114);
    // t = 48, face 0's last row: dt 32.
    assert_eq!(light(6.0, 44.0), 20);
    // t = 49: past face 0, face 1's (16>>4) + (49>>4)*9.
    assert_eq!(light(6.0, 45.0), 128);
}

// spec REND-5.6: the light point sums its samples at the styles' values, each product
// wrapping into id's int before the shift by 8
#[test]
fn the_light_point_reads_the_styles() {
    let lighting = samples(&[10, 20]);
    let spec = MapSpec {
        styles: [0, 1, 255, 255],
        ..MapSpec::default()
    };
    let map = bsp(&spec, &lighting);
    // Style 1 switched off, as the letter `a` leaves it.
    let off = |style: u8| if style == 1 { 0 } else { UNSET_STYLE_SCALE };
    assert_eq!(light_point(&map, &off, Vec3::new(8.0, 8.0, 1.0)), 10);
    // Style 0 at -1078, as the letter `0` leaves it, an `unsigned` to the product.
    let negative = |style: u8| {
        if style == 0 {
            (-1078_i32).cast_unsigned()
        } else {
            UNSET_STYLE_SCALE
        }
    };
    // 10 * -1078 + 20 * 256 = -5660, >> 8 = -23: no light, as below 0 is 0.
    assert_eq!(light_point(&map, &negative, Vec3::new(8.0, 8.0, 1.0)), 0);
}

/// QuakeSpasm's light point's colour at `point`.
fn color(map: &Bsp<'_>, point: [f32; 3]) -> [f32; 3] {
    LightColor::at(map, &map.light_data(None), UNCOLORED, Vec3::from(point)).rgb()
}

// spec REND-13.20: a map with no light data is 255 in each channel; otherwise the line goes
// 8192 units down, where GLQuake's goes 2048
#[test]
fn the_color_looks_8192_down() {
    let lighting = samples(&[64]);
    let unlit = LightColor::at(
        &bsp(&MapSpec::default(), &[]),
        &[],
        UNCOLORED,
        Vec3::new(8.0, 8.0, 1.0),
    );
    assert_eq!((unlit.rgb(), unlit.level()), ([255.0; 3], 255));
    let map = bsp(&MapSpec::default(), &lighting);
    assert_eq!(color(&map, [8.0, 8.0, 3000.0]), [64.0; 3]);
    assert_eq!(light_point(&map, UNSET, Vec3::new(8.0, 8.0, 3000.0)), 0);
    assert_eq!(color(&map, [8.0, 8.0, 8191.0]), [64.0; 3]);
    assert_eq!(color(&map, [8.0, 8.0, 8193.0]), [0.0; 3]);
    assert_eq!(color(&map, [8.0, 8.0, -1.0]), [0.0; 3]);
    assert_eq!(color(&map, [100.0, 8.0, 1.0]), [0.0; 3]);
}

// spec REND-13.20: the four samples about the texel are blended by ds & 15 and dt & 15, each an
// int, shifted by 4
#[test]
fn the_color_blends_the_four_nearest_samples() {
    let lighting = numbered();
    let map = bsp(&MapSpec::default(), &lighting);
    // ds 40: column 2, frac 8; dt 20: row 1, frac 4. Samples 70, 80, 120, 130.
    // Top: ((80-70)*8 >> 4) + 70 = 75; bottom: ((130-120)*8 >> 4) + 120 = 125;
    // ((125-75)*4 >> 4) + 75 = 87.
    assert_eq!(color(&map, [40.0, 20.0, 10.0]), [87.0; 3]);
    // On a sample's corner: the sample.
    assert_eq!(color(&map, [32.0, 16.0, 10.0]), [70.0; 3]);
    // ds 47: frac 15, (10*15) >> 4 = 9.
    assert_eq!(color(&map, [47.0, 16.0, 10.0]), [79.0; 3]);
    // The last column and row: their neighbours past the face weigh 0.
    assert_eq!(color(&map, [64.0, 32.0, 10.0]), [140.0; 3]);
    // A falling blend shifts the negative difference down, as C's >> does.
    let falling: Vec<u8> = numbered().into_iter().rev().collect();
    let map = bsp(&MapSpec::default(), &falling);
    // Samples 70 and 60 (from 140 down): ((60-70)*8 >> 4) + 70 = 65; row below 20 and 10:
    // 15; ((15-65)*4 >> 4) + 65 = 52 (-200 >> 4 = -13).
    assert_eq!(color(&map, [40.0, 20.0, 10.0]), [52.0; 3]);
}

// spec REND-13.20: each style's samples are scaled by its value over 256 into an int, a
// style's next lightmap a whole face on, and the level is the channels' sum times a third
#[test]
fn the_color_scales_each_style() {
    let lighting = samples(&[10, 21]);
    let spec = MapSpec {
        styles: [0, 1, 255, 255],
        ..MapSpec::default()
    };
    let map = bsp(&spec, &lighting);
    let half = |style: u8| [if style == 1 { 128 } else { UNSET_STYLE_SCALE }; 3];
    // 10 + int(10 + 21 * 0.5) = 20: the int keeps no half.
    let lit = LightColor::at(&map, &map.light_data(None), &half, Vec3::new(8.0, 8.0, 1.0));
    assert_eq!(lit.rgb(), [20.0; 3]);
    assert_eq!(lit.level(), 20);
    assert_eq!(LightColor::new([1.0, 1.0, 0.5]).level(), 0);
    assert_eq!(LightColor::new([1.0, 1.0, 1.5]).level(), 1);
}

// spec REND-13.20: a lit face with no samples is passed over, and a face more than 8 past it
// ends the walk unlit; a tiled face is passed over
#[test]
fn a_face_with_no_samples_bounds_the_search() {
    let lighting = tree_lighting();
    let mut map = tree(&lighting);
    // Node 1's faces at z = 8: face 0 has no samples, so face 1 is the hit, s = 16, t = 16.
    map.faces[0].lightofs = -1;
    assert_eq!(color(&map, [6.0, 12.0, 10.0]), [110.0; 3]);
    // Node 1 holds only the unlit face, 2 below the start; node 2 holds face 1. A face's
    // distance is measured to its own plane.
    map.nodes[1].numfaces = 1;
    map.nodes[2].firstface = 1;
    map.faces[0].planenum = 1;
    map.faces[1].planenum = 2;
    // At z = -8, 18 below: past the unlit face's 2 and 8, a hit with no light.
    assert_eq!(color(&map, [6.0, 12.0, 10.0]), [0.0; 3]);
    // At z = 1, 9 below, within 10: lit, s = 9, t = 16: samples 109 and 110 at frac 9.
    map.planes[2].dist = 1.0;
    assert_eq!(color(&map, [6.0, 12.0, 10.0]), [109.0; 3]);
    let tiled = MapSpec {
        flags: SURF_DRAWTILED,
        ..MapSpec::default()
    };
    let samples = samples(&[64]);
    assert_eq!(color(&bsp(&tiled, &samples), [8.0, 8.0, 1.0]), [0.0; 3]);
}

// spec REND-13.21: a model's light point is at its origin, or when that is black at half its
// highest vertex above it
#[test]
fn a_black_model_looks_again_from_above() {
    let lighting = samples(&[64]);
    let map = bsp(&MapSpec::default(), &lighting);
    let light = map.light_data(None);
    let at = |z: f32, top: f32| {
        LightColor::for_model((&map, &light), UNCOLORED, Vec3::new(8.0, 8.0, z), top).rgb()
    };
    assert_eq!(at(1.0, 40.0), [64.0; 3]);
    // Below the face: black, then from 20 above, z = 10, lit.
    assert_eq!(at(-10.0, 40.0), [64.0; 3]);
    assert_eq!(at(-10.0, 10.0), [0.0; 3]);
}

// spec REND-13.20: with a .lit the samples are its triples at lightofs * 3, each channel
// blended on its own
#[test]
fn the_color_reads_the_lit_file() {
    let lighting = numbered();
    let map = bsp(&MapSpec::default(), &lighting);
    let rgb: Vec<u8> = numbered()
        .into_iter()
        .flat_map(|v| [v, v >> 1, 7])
        .collect();
    let light = map.light_data(Some(&Lit { rgb: &rgb }));
    let at = |point| LightColor::at(&map, &light, UNCOLORED, point).rgb();
    assert_eq!(at(Vec3::new(32.0, 16.0, 10.0)), [70.0, 35.0, 7.0]);
    // Between samples 70, 80, 120 and 130 as the_color_blends_the_four_nearest_samples, the
    // greens 35, 40, 60, 65: ((40-35)*8 >> 4) + 35 = 37, ((65-60)*8 >> 4) + 60 = 62,
    // ((62-37)*4 >> 4) + 37 = 43.
    assert_eq!(at(Vec3::new(40.0, 20.0, 10.0)), [87.0, 43.0, 7.0]);
    let short = map.light_data(Some(&Lit { rgb: &rgb[..3] }));
    assert_eq!(
        LightColor::at(&map, &short, UNCOLORED, Vec3::new(32.0, 16.0, 10.0)).rgb(),
        [0.0; 3],
        "past the samples is 0"
    );
}

/// uHexen2's light point's colour at `point`.
fn uhexen2_color(map: &Bsp<'_>, point: [f32; 3]) -> [f32; 3] {
    LightColor::uhexen2_at(map, &map.light_data(None), UNCOLORED, Vec3::from(point)).rgb()
}

// spec H2-28.6: uHexen2's R_LightPointColor is 255 in each channel with no light data, and
// looks 2048 units down, not QuakeSpasm's 8192
#[test]
fn uhexen2s_color_looks_2048_down() {
    let unlit = LightColor::uhexen2_at(
        &bsp(&MapSpec::default(), &[]),
        &[],
        UNCOLORED,
        Vec3::new(8.0, 8.0, 8.0),
    );
    assert_eq!(unlit.rgb(), [255.0; 3]);
    let lighting = samples(&[64]);
    let map = bsp(&MapSpec::default(), &lighting);
    assert_eq!(uhexen2_color(&map, [8.0, 8.0, 2047.0]), [64.0; 3]);
    assert_eq!(uhexen2_color(&map, [8.0, 8.0, 2049.0]), [0.0; 3]);
    assert_eq!(color(&map, [8.0, 8.0, 2049.0]), [64.0; 3]);
}

// spec H2-28.6: uHexen2's samples are blended and scaled as QuakeSpasm's are
#[test]
fn uhexen2s_color_blends_and_scales_as_quakespasms() {
    let lighting = numbered();
    let map = bsp(&MapSpec::default(), &lighting);
    for point in [[40.0, 20.0, 10.0], [32.0, 16.0, 10.0], [47.0, 16.0, 10.0]] {
        assert_eq!(uhexen2_color(&map, point), color(&map, point), "{point:?}");
    }
    let lighting = samples(&[10, 21]);
    let spec = MapSpec {
        styles: [0, 1, 255, 255],
        ..MapSpec::default()
    };
    let map = bsp(&spec, &lighting);
    let half = |style: u8| [if style == 1 { 128 } else { UNSET_STYLE_SCALE }; 3];
    let lit = LightColor::uhexen2_at(&map, &map.light_data(None), &half, Vec3::new(8.0, 8.0, 1.0));
    assert_eq!(lit.rgb(), [20.0; 3]);
    let red = |_| [UNSET_STYLE_SCALE, 128, 0];
    let lit = LightColor::uhexen2_at(&map, &map.light_data(None), &red, Vec3::new(8.0, 8.0, 1.0));
    assert_eq!(lit.rgb(), [31.0, 15.0, 0.0]);
}

// spec FTEBI-32.8: a model is lit in the colours of the styles of the face below it
#[test]
fn a_model_takes_the_color_of_a_style() {
    let lighting = samples(&[10, 21]);
    let spec = MapSpec {
        styles: [0, 1, 255, 255],
        ..MapSpec::default()
    };
    let map = bsp(&spec, &lighting);
    let colored = |style: u8| match style {
        1 => [UNSET_STYLE_SCALE, 0, 2 * UNSET_STYLE_SCALE],
        _ => [UNSET_STYLE_SCALE; 3],
    };
    let light = map.light_data(None);
    let lit = LightColor::for_model((&map, &light), &colored, Vec3::new(8.0, 8.0, 1.0), 0.0);
    assert_eq!(lit.rgb(), [31.0, 10.0, 52.0]);
}

// spec H2-28.6: a lit face with no samples ends uHexen2's search with no light, where
// QuakeSpasm's passes over it; a tiled face is passed over
#[test]
fn a_face_with_no_samples_ends_uhexen2s_search() {
    let lighting = tree_lighting();
    let mut map = tree(&lighting);
    // Node 1's first face at z = 8, s = 16, t = 16: its first sample.
    assert_eq!(uhexen2_color(&map, [6.0, 12.0, 10.0]), [10.0; 3]);
    map.faces[0].lightofs = -1;
    assert_eq!(uhexen2_color(&map, [6.0, 12.0, 10.0]), [0.0; 3]);
    assert_eq!(color(&map, [6.0, 12.0, 10.0]), [110.0; 3]);
    let tiled = MapSpec {
        flags: SURF_DRAWTILED,
        ..MapSpec::default()
    };
    let samples = samples(&[64]);
    assert_eq!(
        uhexen2_color(&bsp(&tiled, &samples), [8.0, 8.0, 1.0]),
        [0.0; 3]
    );
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! Rooms compiled and lit in the extended dialect: what each of ericw-tools' lighting
//! features does to a map (LIGHT-8 to LIGHT-20).

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::modulo_arithmetic,
    clippy::integer_division,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "test code: a failed unwrap or index is a failed test, and the numbers are small \
              and exact"
)]

use core::fmt::Write as _;

use qs_bsp::{Bsp, BspLoader, Face};
use qs_map_bsp::Compiler;
use qs_wad::write::WadBuilder;

use super::bounce::{Emitter, Stage};
use super::dirt::Dirt;
use super::keys::{DEFAULT_LUXEL, Dict, Source, World};
use super::lights::Lights;
use super::math::Plane;
use super::options::{EmissiveQuality, LightOptions};
use super::phong::Smoothing;
use super::points::{Extents, Patch, Sample};
use super::rays::{Passed, Rays, Texels as _};
use super::scene::{Given, Map, MapFault};
use super::shade::{Answers, Shader};
use crate::face::FaceId;
use crate::lump;
use crate::tests::{cuboid, light_at, miptex};
use crate::{
    Axis, DebugFileKind, Dialect, Extras, Jitter, LeafKind, Light, LightError, LightWarning,
    Lighted, Notice, OptionError, RadFile, RadFiles, Sampling, SidecarFile, SurfaceFlags, Vec3,
};

/// The textures the rooms are built of.
const TEXTURES: [&str; 7] = ["wall", "sky1", "sky4", "*water", "{fence", "glow", "trim"];

/// A room 256 by 256 by 128 inside, its ceiling of `ceiling`, with these keys on the world,
/// these other brushes in it and these other entities.
fn room(world_keys: &str, ceiling: &str, brushes: &str, entities: &str) -> Vec<u8> {
    let mut map = format!("{{\n\"classname\" \"worldspawn\"\n\"wad\" \"test.wad\"\n{world_keys}");
    map.push_str(&cuboid([-16, -16, -16], [272, 272, 0], "wall"));
    map.push_str(&cuboid([-16, -16, 128], [272, 272, 144], ceiling));
    for (min, max) in [
        ([-16, -16, 0], [0, 272, 128]),
        ([256, -16, 0], [272, 272, 128]),
        ([0, -16, 0], [256, 0, 128]),
        ([0, 256, 0], [256, 272, 128]),
    ] {
        map.push_str(&cuboid(min, max, "wall"));
    }
    map.push_str(brushes);
    map.push_str("}\n{\n\"classname\" \"info_player_start\"\n\"origin\" \"32 32 32\"\n}\n");
    map.push_str(entities);
    let mut wad = WadBuilder::new();
    for name in TEXTURES {
        wad.add(name.as_bytes(), qs_wad::WAD_TYP_MIPTEX, miptex(name))
            .unwrap();
    }
    Compiler::default()
        .compile(map.as_bytes(), Some(&wad.to_bytes().unwrap()))
        .unwrap()
        .bsp
}

/// A brush entity of `classname` with these keys and one brush.
fn brush_entity(
    classname: &str,
    keys: &str,
    min: [i32; 3],
    max: [i32; 3],
    texture: &str,
) -> String {
    format!(
        "{{\n\"classname\" \"{classname}\"\n{keys}{}}}\n",
        cuboid(min, max, texture)
    )
}

fn lit(bsp: &[u8]) -> Lighted {
    Light::default().run(bsp).unwrap()
}

/// The way a face faces.
fn normal_of(bsp: &Bsp<'_>, face: &Face) -> Vec3 {
    let normal = bsp.planes[face.planenum].normal;
    if face.side == 0 {
        Vec3::from(normal)
    } else {
        Vec3::from(normal.map(|c| -c))
    }
}

/// The first lightmap of each lit face of the world that faces along `normal`.
fn lightmaps(bytes: &[u8], normal: Vec3) -> Vec<Vec<u8>> {
    let bsp = Bsp::read(bytes, BspLoader::FitzQuake).unwrap();
    let world = &bsp.models[0];
    bsp.faces[world.firstface..world.firstface + world.numfaces]
        .iter()
        .filter(|face| normal_of(&bsp, face) == normal)
        .filter_map(|face| {
            let at = usize::try_from(face.lightofs).ok()?;
            let size = face.lightmap_size[0] * face.lightmap_size[1];
            Some(bsp.lighting[at..at + size].to_vec())
        })
        .collect()
}

const UP: Vec3 = Vec3::new(0.0, 0.0, 1.0);
const DOWN: Vec3 = Vec3::new(0.0, 0.0, -1.0);

/// The floor's lightmap: the room's one face that faces up.
fn floor(bytes: &[u8]) -> Vec<u8> {
    lightmaps(bytes, UP).into_iter().flatten().collect()
}

/// The luxel of the world's face facing up that holds the floor point `x`, `y`; none when
/// the face there is unlit.
fn floor_at(bytes: &[u8], x: f32, y: f32) -> Option<u8> {
    let bsp = Bsp::read(bytes, BspLoader::FitzQuake).unwrap();
    Some(bsp.lighting[floor_luxel(&bsp, x, y)?])
}

/// Where in the lighting the luxel of the world's face facing up that holds the floor point
/// `x`, `y` is; none when the face there is unlit.
fn floor_luxel(bsp: &Bsp<'_>, x: f32, y: f32) -> Option<usize> {
    let world = &bsp.models[0];
    for face in &bsp.faces[world.firstface..world.firstface + world.numfaces] {
        if normal_of(bsp, face) != UP {
            continue;
        }
        let vecs = bsp.texinfo[face.texinfo].vecs;
        let luxel = |axis: usize| {
            let texel = vecs[axis][0] * x + vecs[axis][1] * y + vecs[axis][3];
            (texel - f32::from(face.texturemins[axis])) / 16.0
        };
        let (s, t) = (luxel(0), luxel(1));
        let [width, height] = face.lightmap_size;
        let inside = |c: f32, size: usize| c >= 0.0 && c.fract() == 0.0 && (c as usize) < size;
        if !inside(s, width) || !inside(t, height) {
            continue;
        }
        let start = usize::try_from(face.lightofs).ok()?;
        return Some(start + (t as usize) * width + s as usize);
    }
    None
}

/// What lighting a compiled room is made of, for looking inside it.
struct Parts<'a> {
    map: Map<'a>,
    lights: Lights,
    rays: Rays,
}

fn parts<'a>(read: &'a Bsp<'a>, extras: Extras<'a>) -> Parts<'a> {
    let mut lights = Lights::read(read.entity_lump, &LightOptions::default(), extras.rad).unwrap();
    let map = Map::new(
        read,
        lights.world.clone(),
        lights.map_dicts(),
        extras.surfaces.to_vec(),
        &Given {
            switches: lights.shadow_switches(),
            leaves: extras.leaves,
            palette: extras.palette,
        },
    )
    .unwrap();
    let rays = Rays::new(map.casters());
    lights.set_up(&map, &rays, Jitter::Bsd);
    Parts { map, lights, rays }
}

/// The number of the world's face that faces along `normal`.
fn face_facing(read: &Bsp<'_>, normal: Vec3) -> usize {
    read.faces
        .iter()
        .position(|face| normal_of(read, face) == normal)
        .unwrap()
}

// spec LIGHT-8.1: the extended dialect lights a BSP as ericw-tools does, from the map's keys.
// spec LIGHT-11.2: a face whose texture's name starts with sky is sky, which sunlight comes
// from.
// spec LIGHT-14.7: a sample gets a sun's brightness when the ray along it reaches sky first.
#[test]
fn sunlight_reaches_what_sees_the_sky() {
    let sunny = lit(&room("\"_sunlight\" \"200\"\n", "sky1", "", ""));
    // Straight down on a floor: 200 whole, by the range of a half.
    assert!(floor(&sunny.bsp).iter().all(|&luxel| luxel == 100));
    assert!(sunny.lit.is_none(), "white light writes no .lit");
    let roofed = lit(&room("\"_sunlight\" \"200\"\n", "wall", "", ""));
    assert!(floor(&roofed.bsp).is_empty(), "no sky, no sunlight");
    // A sun from the side lights the wall it faces, and the floor by half its brightness
    // at a grazing angle, less the part of the floor the far wall shadows.
    let low = lit(&room(
        "\"_sunlight\" \"200\"\n\"_sun_mangle\" \"0 -45 0\"\n",
        "sky1",
        "",
        "",
    ));
    let floor = floor(&low.bsp);
    assert_eq!(
        *floor.iter().max().unwrap(),
        85,
        "200 * (0.5 + 0.5 * cos 45) / 2"
    );
    assert!(
        floor.contains(&0),
        "the wall toward the sun shadows the floor by it"
    );
}

// spec LIGHT-15.1: the dome lights from every way above the horizon.
#[test]
fn the_dome_lights_from_all_above() {
    let domed = lit(&room("\"_sunlight2\" \"130\"\n", "sky1", "", ""));
    let middle = floor_at(&domed.bsp, 112.0, 112.0).unwrap();
    assert!(
        middle > 20,
        "the middle of the floor sees most of the sky: {middle}"
    );
    assert!(
        floor_at(&domed.bsp, 16.0, 112.0).unwrap() < middle,
        "by a wall half the dome is hidden"
    );
    assert!(
        !lightmaps(&domed.bsp, Vec3::new(1.0, 0.0, 0.0)).is_empty(),
        "the walls see the dome too"
    );
}

// spec LIGHT-17.1: every sample of a face is raised to the minimum light, in its colour.
// spec LIGHT-18.1: a sample is scaled by _range, bent by _gamma and held to _maxlight.
// spec LIGHT-18.12: a .lit is written only when a sample has a colour.
#[test]
fn minimum_light_raises_every_sample() {
    let grey = lit(&room("\"light\" \"50\"\n", "wall", "", ""));
    assert!(floor(&grey.bsp).iter().all(|&luxel| luxel == 25));
    assert!(grey.lit.is_none());
    let ranged = lit(&room(
        "\"light\" \"50\"\n\"_range\" \"1\"\n",
        "wall",
        "",
        "",
    ));
    assert!(floor(&ranged.bsp).iter().all(|&luxel| luxel == 50));
    let capped = lit(&room(
        "\"light\" \"200\"\n\"_maxlight\" \"40\"\n",
        "wall",
        "",
        "",
    ));
    assert!(
        floor(&capped.bsp).iter().all(|&luxel| luxel == 40),
        "twice the maximum, by the range"
    );
    let bent = lit(&room(
        "\"light\" \"128\"\n\"_gamma\" \"2\"\n",
        "wall",
        "",
        "",
    ));
    // 64 over 255, to the half power, times 255.
    assert!(floor(&bent.bsp).iter().all(|&luxel| luxel == 127));
    let red = lit(&room(
        "\"light\" \"50\"\n\"_minlight_color\" \"1 0 0\"\n",
        "wall",
        "",
        "",
    ));
    let colours = red.lit.unwrap();
    assert_eq!(&colours[8..11], [25, 0, 0]);
    assert!(floor(&red.bsp).iter().all(|&luxel| luxel == 25));
}

// spec LIGHT-10.9: a sample gets a light's brightness at its distance, by the angle it meets
// the sample at.
// spec LIGHT-12.3: a sample lies a unit in front of its face.
// spec LIGHT-17.2: with _addmin the minimum light is added to a sample's light.
#[test]
fn a_light_falls_with_distance_and_angle() {
    let one = lit(&room("", "wall", "", &light_at("128 128 64", "")));
    let below = floor_at(&one.bsp, 128.0, 128.0).unwrap();
    // 300 less the 63 units to the sample a unit above the floor, whole, by a half.
    assert_eq!(below, 118);
    assert!(floor_at(&one.bsp, 32.0, 112.0).unwrap() < below);
    let raised = lit(&room(
        "\"light\" \"100\"\n",
        "wall",
        "",
        &light_at("128 128 64", ""),
    ));
    assert_eq!(
        floor_at(&raised.bsp, 128.0, 128.0),
        Some(118),
        "the light is over the minimum"
    );
    let added = lit(&room(
        "\"light\" \"100\"\n\"_addmin\" \"1\"\n",
        "wall",
        "",
        &light_at("128 128 64", ""),
    ));
    assert_eq!(floor_at(&added.bsp, 128.0, 128.0), Some(168));
    let inverse = lit(&room(
        "",
        "wall",
        "",
        &light_at("128 128 64", "\"delay\" \"2\"\n\"light\" \"50\"\n"),
    ));
    // 50 over (63 / 128) squared, by a half.
    assert_eq!(floor_at(&inverse.bsp, 128.0, 128.0), Some(103));
}

// spec LIGHT-8.4: lights under 0 take light away after the minimum light is given.
// spec LIGHT-17.3: a local minimum light raises the samples it sees to its brightness.
#[test]
fn passes_run_in_order() {
    let dimmed = lit(&room(
        "\"light\" \"100\"\n",
        "wall",
        "",
        &light_at("128 128 64", "\"light\" \"-80\"\n"),
    ));
    assert!(
        floor_at(&dimmed.bsp, 128.0, 128.0).unwrap() < 50,
        "the minimum is not put back after the light is taken"
    );
    assert_eq!(floor(&dimmed.bsp).iter().max(), Some(&50));
    let local = lit(&room(
        "",
        "wall",
        &cuboid([120, 0, 0], [136, 256, 64], "wall"),
        &light_at("64 128 96", "\"delay\" \"4\"\n\"light\" \"80\"\n"),
    ));
    let floor_light = floor(&local.bsp);
    assert!(
        floor_light.contains(&40),
        "what the light sees is raised to 80"
    );
    assert!(
        floor_light.iter().all(|&luxel| luxel == 40),
        "and no face it does not see has a lightmap"
    );
}

// spec LIGHT-8.2: the full mode takes four samples a luxel and writes a lightmap of the same
// size.
// spec LIGHT-12.2: in the fast mode a sample is at its luxel's own coordinates.
// spec LIGHT-12.1: a face's lightmap spans its texture coordinates in luxels of 16.
#[test]
fn the_full_mode_averages_four_samples() {
    let bsp = room("", "wall", "", &light_at("128 128 64", ""));
    let fast = Light::new(Sampling::Fast).run(&bsp).unwrap();
    let full = Light::new(Sampling::Extra).run(&bsp).unwrap();
    let (fast_floor, full_floor) = (floor(&fast.bsp), floor(&full.bsp));
    assert_eq!(full_floor.len(), fast_floor.len());
    for (a, b) in fast_floor.iter().zip(&full_floor) {
        assert!(a.abs_diff(*b) <= 6, "{a} against {b}");
    }
    let read = Bsp::read(&bsp, BspLoader::FitzQuake).unwrap();
    let made = parts(&read, Extras::default());
    let smoothing = Smoothing::new(&made.map);
    let floor_face = face_facing(&read, UP);
    let patch = Patch::new(
        &made.map,
        &smoothing,
        FaceId::new(floor_face),
        Sampling::Fast,
        DEFAULT_LUXEL,
    )
    .unwrap();
    let face = &read.faces[floor_face];
    assert_eq!([patch.width, patch.height], face.lightmap_size);
    // A sample well inside the face lies on the 16 unit grid, a unit above the floor.
    let inner = patch.samples[patch.width + 1];
    assert_eq!(inner.point.z(), 1.0);
    assert!(inner.point.x() % 16.0 == 0.0 && inner.point.y() % 16.0 == 0.0);
    assert_eq!(inner.normal, UP);
    let finer = Patch::new(
        &made.map,
        &smoothing,
        FaceId::new(floor_face),
        Sampling::Extra,
        DEFAULT_LUXEL,
    )
    .unwrap();
    assert_eq!(
        [finer.width, finer.height],
        face.lightmap_size.map(|n| n * 2)
    );
    // The four samples of that luxel are a quarter of a luxel from it each way.
    let first = finer.samples[(2 * finer.width) + 2].point;
    assert_eq!(first.z(), 1.0);
    assert_eq!((first.x() - inner.point.x()).abs(), 4.0);
    assert_eq!((first.y() - inner.point.y()).abs(), 4.0);
}

// spec LIGHT-12.6: a sample off its face snaps to the face's edge within a luxel, and is
// hidden farther.
// spec LIGHT-12.7: a sample in solid is moved half a unit on each axis to open space.
#[test]
fn samples_at_the_edges_are_moved_out_of_solid() {
    let bsp = room("", "wall", "", &light_at("128 128 64", ""));
    let read = Bsp::read(&bsp, BspLoader::FitzQuake).unwrap();
    let made = parts(&read, Extras::default());
    let smoothing = Smoothing::new(&made.map);
    let patch = Patch::new(
        &made.map,
        &smoothing,
        FaceId::new(face_facing(&read, UP)),
        Sampling::Fast,
        DEFAULT_LUXEL,
    )
    .unwrap();
    // The samples along the walls are wanted on the walls' planes, which is in solid: each
    // is moved half a unit on every axis.
    assert!(patch.samples.iter().all(|sample| !sample.occluded));
    assert!(
        patch
            .samples
            .iter()
            .all(|sample| !made.map.in_any_solid(0, sample.point))
    );
    let moved = patch
        .samples
        .iter()
        .filter(|sample| sample.point.z() != 1.0)
        .count();
    assert!(moved > 0 && moved < patch.samples.len());
    assert!(
        patch
            .samples
            .iter()
            .all(|sample| (sample.point.z() - 1.0).abs() <= 0.5)
    );
    assert!(
        made.map.in_any_solid(0, Vec3::new(0.0, 0.0, 1.0)),
        "on the walls' planes"
    );
    assert!(
        made.map.in_any_solid(0, Vec3::new(-8.0, 64.0, 64.0)),
        "inside a wall"
    );
    assert!(!made.map.in_any_solid(0, Vec3::new(64.0, 64.0, 64.0)));
    // A wall's lightmap runs 16 units past its top and bottom: those rows snap to its edge.
    let wall = face_facing(&read, Vec3::new(1.0, 0.0, 0.0));
    let wall_patch = Patch::new(
        &made.map,
        &smoothing,
        FaceId::new(wall),
        Sampling::Fast,
        DEFAULT_LUXEL,
    )
    .unwrap();
    assert!(wall_patch.samples.iter().all(|sample| !sample.occluded));
    assert!(
        wall_patch
            .samples
            .iter()
            .all(|sample| (0.0..=128.0).contains(&sample.point.z()))
    );
}

// spec LIGHT-18.13: a face keeps at most four styles, the brightest first, and none whose
// brightest sample is under 1.
#[test]
fn the_brightest_four_styles_are_kept() {
    let lights: String = (1..=5)
        .map(|style| {
            light_at(
                "128 128 64",
                &format!(
                    "\"style\" \"{style}\"\n\"light\" \"{}\"\n",
                    100 + style * 20
                ),
            )
        })
        .collect();
    let five = lit(&room("", "wall", "", &lights));
    let read = Bsp::read(&five.bsp, BspLoader::FitzQuake).unwrap();
    let floor_face = &read.faces[face_facing(&read, UP)];
    assert_eq!(floor_face.styles, [5, 4, 3, 2]);
    let dim = lit(&room(
        "",
        "wall",
        "",
        &light_at("128 128 64", "\"light\" \"1\"\n"),
    ));
    assert!(floor(&dim.bsp).is_empty(), "nothing as bright as 1");
}

/// The BSP `plain` with an `LMSHIFT` of `shift` for every face.
fn with_shifts(plain: &[u8], shift: u8) -> Vec<u8> {
    let faces = Bsp::read(plain, BspLoader::FitzQuake).unwrap().faces.len();
    let mut shifted = plain.to_vec();
    let mut lumps = qs_bsp::Bspx::default();
    lumps.set(b"LMSHIFT", vec![shift; faces]);
    lumps.append_to(&mut shifted).unwrap();
    shifted
}

/// The bytes of a face's entry in the second `.lit`: its place, four styles, its size and
/// its shift.
const LIT2_ENTRY: usize = 4 + 4 * 2 + 2 * 2 + 1;

/// The four-byte numbers of a BSPX lump.
fn words(lump: &[u8]) -> Vec<i32> {
    lump.as_chunks::<4>()
        .0
        .iter()
        .map(|word| i32::from_le_bytes(*word))
        .collect()
}

// spec LIGHT-18.8: an LMSHIFT lump gives each face its scale: a face finer than the world is
// lit at its own scale for its BSPX entry, and written again at 16 texels a luxel for the
// BSP's face; LMOFFSET gives the entries' places, and LMSHIFT is kept.
// spec LIGHT-18.10: the BSP's face points at its own lightmap, not the entry's.
#[test]
fn a_face_scale_lump_gives_each_face_its_scale() {
    let plain_bsp = room("", "wall", "", &light_at("128 128 64", ""));
    let shifted = lit(&with_shifts(&plain_bsp, 3));
    let plain = lit(&plain_bsp);
    let read = Bsp::read(&shifted.bsp, BspLoader::FitzQuake).unwrap();
    let floor_index = face_facing(&read, UP);
    let face = &read.faces[floor_index];
    let bspx = qs_bsp::Bspx::read(&shifted.bsp);
    assert_eq!(bspx.get(b"LMSHIFT"), Some(&vec![3; read.faces.len()][..]));
    let offsets = words(bspx.get(b"LMOFFSET").unwrap());
    assert_eq!(offsets.len(), read.faces.len());
    let entry = usize::try_from(offsets[floor_index]).unwrap();
    let own = usize::try_from(face.lightofs).unwrap();
    assert_ne!(entry, own);
    let [width, height] = face.lightmap_size;
    // The entry's size, from the second .lit of the same lighting.
    let second = lit_with(&with_shifts(&plain_bsp, 3), "-lit2 start.bsp")
        .lit
        .unwrap();
    let at = 16 + floor_index * LIT2_ENTRY + 12;
    let extent = |at: usize| usize::from(u16::from_le_bytes([second[at], second[at + 1]]));
    assert!(extent(at) > width && extent(at + 2) > height);
    assert_eq!(second[at + 4], 3, "the shift of the entry's scale");
    // Each luxel of the BSP's face is one of the entry's.
    let fine = &read.lighting[entry..entry + extent(at) * extent(at + 2)];
    for luxel in &read.lighting[own..own + width * height] {
        assert!(fine.contains(luxel));
    }
    assert_ne!(floor(&shifted.bsp), floor(&plain.bsp));
    assert!(bspx.get(b"LMSTYLE").is_none(), "the styles are the faces'");
}

// spec LIGHT-18.8: -lmshift writes an LMSHIFT for every face; at the world's scale the BSP's
// faces share the entries' lightmaps, so no LMOFFSET is written. -lightmap_scale takes the
// BSP's LMSHIFT out.
#[test]
fn lmshift_and_lightmap_scale_set_the_scale_lump() {
    let bsp = room("", "wall", "", &light_at("128 128 64", ""));
    let faces = Bsp::read(&bsp, BspLoader::FitzQuake).unwrap().faces.len();
    let plain = lit(&bsp);
    let shared = lit_with(&bsp, "-lmshift 4 start.bsp");
    let bspx = qs_bsp::Bspx::read(&shared.bsp);
    assert_eq!(bspx.get(b"LMSHIFT"), Some(&vec![4; faces][..]));
    assert!(bspx.get(b"LMOFFSET").is_none());
    assert_eq!(floor(&shared.bsp), floor(&plain.bsp));
    let forced = lit_with(&with_shifts(&bsp, 3), "-lightmap_scale 16 start.bsp");
    assert!(qs_bsp::Bspx::read(&forced.bsp).get(b"LMSHIFT").is_none());
    assert_eq!(floor(&forced.bsp), floor(&plain.bsp));
}

// spec LIGHT-18.8: with -novanilla a face at its own scale is written only in its entry, the
// BSP's face left with no lightmap.
#[test]
fn novanilla_writes_a_finer_face_only_in_its_entry() {
    let bsp = with_shifts(&room("", "wall", "", &light_at("128 128 64", "")), 3);
    let lighted = lit_with(&bsp, "-novanilla start.bsp");
    let read = Bsp::read(&lighted.bsp, BspLoader::FitzQuake).unwrap();
    let floor_index = face_facing(&read, UP);
    assert_eq!(read.faces[floor_index].lightofs, -1);
    assert_ne!(read.faces[floor_index].styles, [255; 4]);
    let offsets = words(qs_bsp::Bspx::read(&lighted.bsp).get(b"LMOFFSET").unwrap());
    assert!(offsets[floor_index] >= 0);
    assert!(
        !read.lighting.is_empty(),
        "no RGBLIGHTING, so the grey lump stays"
    );
}

/// A face's record in `DECOUPLED_LM`: its size, its place and its matrix.
fn decoupled_record(lump: &[u8], face: usize) -> ([usize; 2], i32, [[f32; 4]; 2]) {
    let record = &lump[face * 40..face * 40 + 40];
    let half = |at: usize| usize::from(u16::from_le_bytes([record[at], record[at + 1]]));
    let word = |at: usize| record[at..at + 4].try_into().unwrap();
    let float = |at: usize| f32::from_le_bytes(word(at));
    let row = |at: usize| [float(at), float(at + 4), float(at + 8), float(at + 12)];
    (
        [half(0), half(2)],
        i32::from_le_bytes(word(4)),
        [row(8), row(24)],
    )
}

// spec LIGHT-18.18: -world_units_per_luxel lights each face over the world and writes its
// lightmap's size, place and world-to-lightmap matrix in DECOUPLED_LM, 40 bytes a face; the
// BSP's face takes a lightmap at 16 texels a luxel read from it, whose grey bytes are 0 and
// whose colours are the decoupled lightmap's; -novanilla leaves the BSP's face unlit.
#[test]
fn decoupled_lightmaps_are_written_over_the_world() {
    let bsp = room("", "wall", "", &light_at("128 128 64", ""));
    let decoupled = lit_with(&bsp, "-world_units_per_luxel 8 -lit start.bsp");
    let read = Bsp::read(&decoupled.bsp, BspLoader::FitzQuake).unwrap();
    let lump = qs_bsp::Bspx::read(&decoupled.bsp)
        .get(b"DECOUPLED_LM")
        .unwrap()
        .to_vec();
    assert_eq!(lump.len(), read.faces.len() * 40);
    // The floor's face under the light.
    let floor_index = (0..read.faces.len())
        .find(|&index| {
            let face = &read.faces[index];
            let vecs = read.texinfo[face.texinfo].vecs;
            normal_of(&read, face) == UP
                && (0..2).all(|axis| {
                    let texel = vecs[axis][0] * 128.0 + vecs[axis][1] * 128.0 + vecs[axis][3];
                    let luxel = (texel - f32::from(face.texturemins[axis])) / 16.0;
                    (0.0..=f32::from(u16::try_from(face.lightmap_size[axis]).unwrap()))
                        .contains(&luxel)
                })
        })
        .unwrap();
    let ([width, height], offset, matrix) = decoupled_record(&lump, floor_index);
    assert!(width > 0 && height > 0);
    let own = usize::try_from(offset).unwrap();
    assert!(
        read.lighting[own..own + width * height]
            .iter()
            .any(|&b| b > 0)
    );
    // The floor point under the light falls in the lightmap.
    let point = [128.0, 128.0, 0.0, 1.0];
    for (row, size) in matrix.iter().zip([width, height]) {
        let at: f32 = row.iter().zip(point).map(|(m, p)| m * p).sum();
        assert!(
            (0.0..=f32::from(u16::try_from(size).unwrap())).contains(&at),
            "{at} in 0..{size}"
        );
    }
    let face = &read.faces[floor_index];
    let vanilla = usize::try_from(face.lightofs).unwrap();
    assert_ne!(vanilla, own);
    let size = face.lightmap_size[0] * face.lightmap_size[1];
    assert!(
        read.lighting[vanilla..vanilla + size]
            .iter()
            .all(|&b| b == 0)
    );
    let lit = decoupled.lit.unwrap();
    assert!(
        lit[8 + vanilla * 3..8 + (vanilla + size) * 3]
            .iter()
            .any(|&b| b > 0)
    );
    let without = lit_with(&bsp, "-world_units_per_luxel 8 -novanilla start.bsp");
    let read = Bsp::read(&without.bsp, BspLoader::FitzQuake).unwrap();
    assert_eq!(read.faces[floor_index].lightofs, -1);
    let lump = qs_bsp::Bspx::read(&without.bsp)
        .get(b"DECOUPLED_LM")
        .unwrap()
        .to_vec();
    assert!(decoupled_record(&lump, floor_index).1 >= 0);
}

/// The `.lit` colour of the floor at `x`, `y`.
fn floor_colour(lighted: &Lighted, x: f32, y: f32) -> [u8; 3] {
    let bsp = Bsp::read(&lighted.bsp, BspLoader::FitzQuake).unwrap();
    let at = 8 + 3 * floor_luxel(&bsp, x, y).unwrap();
    let lit = lighted.lit.as_ref().unwrap();
    [lit[at], lit[at + 1], lit[at + 2]]
}

/// The file of `kind` a lighting wrote, as text.
fn debug_text(lighted: &Lighted, kind: DebugFileKind) -> String {
    let file = lighted
        .debug_files
        .iter()
        .find(|file| file.kind == kind)
        .unwrap();
    String::from_utf8(file.bytes.clone()).unwrap()
}

// spec LIGHT-22.1: -dirtdebug writes each sample's dirt as its light, and no light is cast.
#[test]
fn dirtdebug_writes_the_dirt() {
    let bsp = room(
        "",
        "wall",
        "",
        &light_at("128 128 64", "\"light\" \"1000\"\n"),
    );
    let debug = lit_with(&bsp, "-dirtdebug start.bsp");
    let middle = floor_at(&debug.bsp, 128.0, 128.0).unwrap();
    let corner = floor_at(&debug.bsp, 0.0, 0.0).unwrap();
    assert!(corner < middle, "{corner} {middle}");
    assert!(middle < 255, "the light gives none");
}

// spec LIGHT-22.1: -phongdebug writes each sample's normal, each channel made positive, times
// 255; -debugoccluded green for a seen sample; -debugmottle 20 and the mottle; each written, as
// every sample is, at -range 0.5.
#[test]
fn the_debug_modes_write_normals_sight_and_mottle() {
    let bsp = room("", "wall", "", &light_at("128 128 64", ""));
    let phong = lit_with(&bsp, "-phongdebug -lit start.bsp");
    assert_eq!(floor_colour(&phong, 128.0, 128.0), [0, 0, 127]);
    let occluded = lit_with(&bsp, "-debugoccluded -lit start.bsp");
    assert_eq!(floor_colour(&occluded, 128.0, 128.0), [0, 127, 0]);
    let mottled = lit_with(&bsp, "-debugmottle start.bsp");
    let value = floor_at(&mottled.bsp, 128.0, 128.0).unwrap();
    assert!((10..34).contains(&value), "{value}");
    assert_ne!(
        floor(&mottled.bsp),
        vec![value; floor(&mottled.bsp).len()],
        "it varies"
    );
}

// spec LIGHT-22.1: -bouncedebug and -bouncelightsdebug turn bounce on but light nothing, so
// nothing bounces.
#[test]
fn bouncedebug_lights_nothing() {
    let bsp = room("", "wall", "", &light_at("128 128 64", ""));
    for mode in ["-bouncedebug", "-bouncelightsdebug"] {
        let debug = lit_with(&bsp, &format!("{mode} start.bsp"));
        assert!(floor(&debug.bsp).iter().all(|&luxel| luxel == 0), "{mode}");
    }
}

// spec LIGHT-22.2: -debugface names the face whose corners' centroid is nearest, -debugvert
// the vertex nearest; -debugneighbours colours that face's samples red.
// spec LIGHT-22.3: the face's samples are written to calcpoints.map, one light each, and its
// texture, axes and corners noted.
#[test]
fn debugface_dumps_the_nearest_face() {
    let bsp = room("", "wall", "", &light_at("128 128 64", ""));
    let debug = lit_with(
        &bsp,
        "-debugface 128 128 0 -debugvert 1 1 1 -debugneighbours -lit start.bsp",
    );
    let read = Bsp::read(&bsp, BspLoader::FitzQuake).unwrap();
    let notes: Vec<String> = debug.warnings.iter().map(ToString::to_string).collect();
    let floor_face: usize = notes[0]
        .strip_prefix("FindDebugFace: dumping face ")
        .and_then(|rest| rest.strip_suffix(" (texture 'wall' model 0)"))
        .unwrap()
        .parse()
        .unwrap();
    assert!(
        notes[1].starts_with("FindDebugVert: dumping vert "),
        "{notes:?}"
    );
    let face = read.faces[floor_face];
    let [w, h] = face.lightmap_size;
    assert!(
        notes
            .iter()
            .any(|n| n.starts_with(&format!("wrote face {floor_face}'s sample points (")))
    );
    assert!(notes.iter().any(|n| n.starts_with(&format!(
        "face {floor_face}, texture wall, {} edges; vectors:\n[ ",
        face.numedges
    )) && n.contains("    verts ")));
    let points = debug_text(&debug, DebugFileKind::CalcPoints);
    assert_eq!(points.matches("\"classname\" \"light\"").count(), w * h);
    assert!(points.contains(&format!("\"face\" \"{floor_face}\"")));
    assert!(points.contains("\"mangle\" \"0 90 0\""));
    assert_eq!(
        floor_colour(&debug, 128.0, 128.0),
        [127, 0, 0],
        "red at -range 0.5"
    );
}

// spec LIGHT-22.2: -debugneighbours without -debugface stops light.
// spec LIGHT-22.5: -exportobj with -onlyents stops on the normals it never worked out.
#[test]
fn the_debug_options_stop_where_light_does() {
    let bsp = room("", "wall", "", &light_at("128 128 64", ""));
    let args: Vec<String> = ["-onlyents", "-exportobj", "start.bsp"]
        .map(str::to_owned)
        .to_vec();
    let (options, _) = LightOptions::parse(&args).unwrap();
    assert_eq!(
        Light::default().with_options(options).run(&bsp).err(),
        Some(LightError::NoVertexNormals)
    );
    assert_eq!(
        LightError::NoVertexNormals.to_string(),
        "light/phong.cc:277: Q_assert(s_builtPhongCaches) failed."
    );
    assert_eq!(
        LightError::NoDebugFace.to_string(),
        "FindDebugFace: f == NULL"
    );
}

// spec LIGHT-22.5: -exportobj writes the world's faces with their corners' points and normals,
// the corners reversed; not with -lit2, which returns first; -phongdebug_obj writes it alone
// and lights nothing.
#[test]
fn exportobj_writes_the_world() {
    let bsp = room("", "wall", "", &light_at("128 128 64", ""));
    let exported = lit_with(&bsp, "-exportobj start.bsp");
    assert_eq!(exported.bsp, lit(&bsp).bsp, "the lighting is the same");
    let obj = debug_text(&exported, DebugFileKind::Obj);
    let read = Bsp::read(&bsp, BspLoader::FitzQuake).unwrap();
    let world = &read.models[0];
    let faces = &read.faces[world.firstface..world.firstface + world.numfaces];
    let corners: usize = faces.iter().map(|face| face.numedges).sum();
    assert_eq!(
        obj.lines().filter(|l| l.starts_with("f ")).count(),
        faces.len()
    );
    assert_eq!(obj.lines().filter(|l| l.starts_with("v ")).count(), corners);
    assert_eq!(
        obj.lines().filter(|l| l.starts_with("vn ")).count(),
        corners
    );
    let first = faces[0].numedges;
    let mut reversed = String::new();
    for n in (1..=first).rev() {
        _ = write!(reversed, " {n}//{n}");
    }
    assert!(obj.contains(&format!("f{reversed}\n")), "{obj}");
    assert!(
        lit_with(&bsp, "-exportobj -lit2 start.bsp")
            .debug_files
            .is_empty()
    );
    let alone = lit_with(&bsp, "-phongdebug_obj start.bsp");
    assert_eq!(alone.bsp, bsp, "nothing is lit");
    assert_eq!(debug_text(&alone, DebugFileKind::Obj), obj);
}

// spec LIGHT-22.4: -surflight_dump writes each light put over a surface light's face as an
// entity, the template's keys but _surface, at its origin; -onlyents writes it too.
#[test]
fn surflight_dump_writes_the_surface_lights() {
    let panel = cuboid([96, 96, 0], [160, 160, 8], "glow");
    let bsp = room(
        "",
        "wall",
        &panel,
        &light_at("0 0 0", "\"_surface\" \"GLOW\"\n\"light\" \"150\"\n"),
    );
    let dumped = lit_with(&bsp, "-surflight_dump start.bsp");
    let text = debug_text(&dumped, DebugFileKind::SurfaceLights);
    let read = Bsp::read(&bsp, BspLoader::FitzQuake).unwrap();
    let copies = parts(&read, Extras::default()).lights.lamps.len() - 1;
    assert_eq!(text.matches("{\n").count(), copies);
    assert!(!text.contains("_surface"));
    assert!(
        text.starts_with("{\n\"classname\" \"light\"\n\"origin\" \""),
        "{text}"
    );
    assert!(text.contains("\"light\" \"150\"\n}\n"));
    assert!(text.contains(" 10\"\n"), "a light over the top: {text}");
    let onlyents = lit_with(&bsp, "-surflight_dump -onlyents start.bsp");
    assert_eq!(debug_text(&onlyents, DebugFileKind::SurfaceLights), text);
    assert!(
        lit_with(&room("", "wall", "", ""), "-surflight_dump start.bsp")
            .debug_files
            .is_empty(),
        "no surface light, no file"
    );
}

/// A style's number and its light taken whole, as a grid sample holds them.
type StyleLight = (u8, [u8; 3]);

/// A `LIGHTGRID_OCTREE` lump read: its spacing, size, first point and most styles, and every
/// leaf's samples, none for a point in solid, else each style and its light.
struct ReadGrid {
    dist: [f32; 3],
    size: [i32; 3],
    mins: [f32; 3],
    styles: u8,
    samples: Vec<Option<Vec<StyleLight>>>,
}

/// A reader of a lump's little-endian fields.
struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> &'a [u8] {
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        head
    }

    fn word(&mut self) -> [u8; 4] {
        self.take(4).try_into().unwrap()
    }

    fn floats(&mut self) -> [f32; 3] {
        [0; 3].map(|_| f32::from_le_bytes(self.word()))
    }

    fn ints(&mut self) -> [i32; 3] {
        [0; 3].map(|_| i32::from_le_bytes(self.word()))
    }
}

fn read_grid(lump: &[u8]) -> ReadGrid {
    let mut cursor = Cursor(lump);
    let dist = cursor.floats();
    let size = cursor.ints();
    let mins = cursor.floats();
    let styles = cursor.take(1)[0];
    let _root = cursor.word();
    let nodes = u32::from_le_bytes(cursor.word());
    cursor.take(nodes as usize * 44);
    let leaves = u32::from_le_bytes(cursor.word());
    let mut take = |n: usize| cursor.take(n);
    let mut samples = Vec::new();
    for _ in 0..leaves {
        take(12);
        let size: Vec<i32> = (0..3)
            .map(|_| i32::from_le_bytes(take(4).try_into().unwrap()))
            .collect();
        for _ in 0..size.iter().product::<i32>() {
            let count = take(1)[0];
            if count == 255 {
                samples.push(None);
                continue;
            }
            let mut sample = Vec::new();
            for _ in 0..count {
                let style = take(1)[0];
                let colour = take(3);
                sample.push((style, [colour[0], colour[1], colour[2]]));
            }
            samples.push(Some(sample));
        }
    }
    ReadGrid {
        dist,
        size,
        mins,
        styles,
        samples,
    }
}

// spec LIGHT-21.1: -lightgrid's points span the box of the world's faces' corners, 32 units
// apart by default, as many on each axis as the box's size over the spacing rounded up.
// spec LIGHT-21.2: each point not in solid takes the light of each style there, a point in
// solid none.
// spec LIGHT-21.3: the grid is written as LIGHTGRID_OCTREE, or with -lightgrid_format
// lightgrids as LIGHTGRIDS; the lightmaps are as they are without it.
#[test]
fn the_light_grid_samples_the_world() {
    let bsp = room("", "wall", "", &light_at("128 128 64", ""));
    let plain = lit(&bsp);
    let gridded = lit_with(&bsp, "-lightgrid start.bsp");
    let read = Bsp::read(&gridded.bsp, BspLoader::FitzQuake).unwrap();
    let before = Bsp::read(&plain.bsp, BspLoader::FitzQuake).unwrap();
    assert_eq!(read.lighting, before.lighting);
    let bspx = qs_bsp::Bspx::read(&gridded.bsp);
    let grid = read_grid(bspx.get(b"LIGHTGRID_OCTREE").unwrap());
    assert_eq!(grid.dist, [32.0; 3]);
    let world = &read.models[0];
    let mut mins = [f32::INFINITY; 3];
    let mut maxs = [f32::NEG_INFINITY; 3];
    for face in &read.faces[world.firstface..world.firstface + world.numfaces] {
        for at in 0..face.numedges {
            let edge = read.surfedges[face.firstedge + at];
            let [a, b] = read.edges[edge.unsigned_abs() as usize];
            let vertex = if edge >= 0 { a } else { b };
            for (axis, c) in read.vertexes[vertex as usize].iter().enumerate() {
                mins[axis] = mins[axis].min(*c);
                maxs[axis] = maxs[axis].max(*c);
            }
        }
    }
    assert_eq!(grid.mins, mins);
    for axis in 0..3 {
        assert_eq!(
            grid.size[axis],
            ((maxs[axis] - mins[axis]) / 32.0).ceil() as i32
        );
    }
    assert_eq!(grid.styles, 1);
    assert!(grid.samples.iter().any(Option::is_none), "points in solid");
    assert!(
        grid.samples
            .iter()
            .flatten()
            .any(|sample| sample.iter().any(|(style, c)| *style == 0 && c[0] > 0)),
        "points the light reaches"
    );
    assert!(gridded.debug_files.is_empty());
    let cubes = lit_with(&bsp, "-lightgrid -lightgrid_format lightgrids start.bsp");
    let bspx = qs_bsp::Bspx::read(&cubes.bsp);
    assert!(bspx.get(b"LIGHTGRID_OCTREE").is_none());
    let lump = bspx.get(b"LIGHTGRIDS").unwrap();
    assert_eq!(
        u32::from_le_bytes(lump[..4].try_into().unwrap()) as usize,
        lump.len() - 4
    );
}

/// The upward faces' emitters of a glowing panel's radiosity surface light, at `quality`
/// with `_surflightsubdivision` 16.
fn panel_emitters(quality: EmissiveQuality) -> Vec<Emitter> {
    let panel = cuboid([96, 96, 0], [160, 160, 8], "glow");
    let template = light_at(
        "0 0 0",
        "\"_surface\" \"GLOW\"\n\"light\" \"150\"\n\"_surface_radiosity\" \"1\"\n",
    );
    let bsp = room(
        "\"_surflightsubdivision\" \"16\"\n",
        "wall",
        &panel,
        &template,
    );
    let read = Bsp::read(&bsp, BspLoader::FitzQuake).unwrap();
    let mut made = parts(&read, Extras::default());
    made.map
        .world
        .light
        .emissivequality
        .set(quality, Source::Map);
    let (emitters, _) = made.lights.radiosity(&made.map, &made.rays).unwrap();
    emitters
        .into_iter()
        .flatten()
        .filter(|emitter| emitter.normal == UP)
        .collect()
}

// spec LIGHT-20.9: a surface light gives its light from its middle at LOW; at MEDIUM also
// from each corner a unit out and a unit toward the middle; at HIGH from the middle of each
// piece of the face diced by _surflightsubdivision, a unit out; its brightness is shared
// among the points placed.
#[test]
fn a_surface_lights_points_follow_the_emissive_quality() {
    for emitter in panel_emitters(EmissiveQuality::Low) {
        assert_eq!(
            (emitter.points.clone(), emitter.shared_by),
            (vec![emitter.pos], 1)
        );
    }
    let medium = panel_emitters(EmissiveQuality::Medium);
    assert!(!medium.is_empty());
    for emitter in medium {
        assert_eq!(emitter.points.first(), Some(&emitter.pos));
        assert_eq!(emitter.shared_by, emitter.points.len());
        assert!(emitter.points.len() >= 4, "{:?}", emitter.points);
        for point in emitter.points.iter().skip(1) {
            let toward = emitter.pos - *point;
            // Out a unit then in a unit along the way to the middle: under a unit and a half
            // from z 9 and nearer the middle than its corner.
            assert!(point.z() > 9.0 && point.z() < 10.0, "{point:?}");
            assert!(toward.length() > 0.0);
        }
    }
    let high = panel_emitters(EmissiveQuality::High);
    let points: usize = high.iter().map(|emitter| emitter.points.len()).sum();
    // The top, 64 a side, diced by 16: sixteen pieces however the BSP split it.
    assert_eq!(points, 16);
    for emitter in high {
        assert_eq!(emitter.shared_by, emitter.points.len());
        assert!(emitter.points.iter().all(|point| point.z() == 9.0));
    }
}

// spec LIGHT-21.2: a radiosity surface light's faces light the grid's points, as a bounce does.
#[test]
fn surface_lights_light_the_grid() {
    let panel = cuboid([96, 96, 0], [160, 160, 8], "glow");
    let template = light_at(
        "0 0 0",
        "\"_surface\" \"GLOW\"\n\"light\" \"150\"\n\"_surface_radiosity\" \"1\"\n",
    );
    let lighted = lit_with(&room("", "wall", &panel, &template), "-lightgrid start.bsp");
    let grid = read_grid(
        qs_bsp::Bspx::read(&lighted.bsp)
            .get(b"LIGHTGRID_OCTREE")
            .unwrap(),
    );
    assert!(
        grid.samples
            .iter()
            .flatten()
            .any(|sample| sample.iter().any(|(_, c)| c[0] > 0))
    );
}

// spec LIGHT-21.1: entities with a _lightgrid_hint that is not 0 bound the grid when their box
// has some size on every axis.
// spec LIGHT-21.4: -debug_lightgrid_octree writes the octree's leaves as a portal file beside
// the BSP, named .octree.prt.
#[test]
fn hints_bound_the_grid_and_the_octree_can_be_drawn() {
    let hint = |origin: &str, value: &str| {
        format!(
            "{{\n\"classname\" \"info_null\"\n\"origin\" \"{origin}\"\n\"_lightgrid_hint\" \"{value}\"\n}}\n"
        )
    };
    let entities = format!(
        "{}{}{}{}",
        light_at("128 128 64", ""),
        hint("32 32 16", "1"),
        hint("96 160 80", "1"),
        hint("200 200 100", "0"),
    );
    let bsp = room("", "wall", "", &entities);
    let lighted = lit_with(&bsp, "-lightgrid -debug_lightgrid_octree start.bsp");
    let grid = read_grid(
        qs_bsp::Bspx::read(&lighted.bsp)
            .get(b"LIGHTGRID_OCTREE")
            .unwrap(),
    );
    assert_eq!(grid.mins, [32.0, 32.0, 16.0]);
    assert_eq!(grid.size, [2, 4, 2]);
    assert_eq!(lighted.debug_files.len(), 1);
    let file = &lighted.debug_files[0];
    assert_eq!(file.kind, crate::DebugFileKind::OctreePortals);
    assert_eq!(
        file.kind
            .path_beside(std::path::Path::new("maps/start.bsp")),
        std::path::Path::new("maps/start.octree.prt")
    );
    assert!(file.bytes.starts_with(b"PRT1\n0\n"));
    // A flat box of hints is not used: the world's faces bound the grid.
    let flat = format!(
        "{}{}{}",
        light_at("128 128 64", ""),
        hint("32 32 16", "1"),
        hint("96 160 16", "1"),
    );
    let lighted = lit_with(&room("", "wall", "", &flat), "-lightgrid start.bsp");
    let grid = read_grid(
        qs_bsp::Bspx::read(&lighted.bsp)
            .get(b"LIGHTGRID_OCTREE")
            .unwrap(),
    );
    assert_ne!(grid.mins, [32.0, 32.0, 16.0]);
}

// spec LIGHT-9.7: a brush model takes its entity's settings; a model with no entity stops
// the run.
// spec LIGHT-11.1: a model casts shadow only with _shadow; the world always does.
#[test]
fn brush_models_take_their_entitys_keys() {
    let pillar = |keys: &str| {
        room(
            "",
            "wall",
            "",
            &format!(
                "{}{}",
                light_at("32 128 32", ""),
                brush_entity("func_wall", keys, [120, 96, 0], [136, 160, 128], "trim")
            ),
        )
    };
    // Behind the pillar from the light, on the floor.
    let behind = |lighted: &Lighted| floor_at(&lighted.bsp, 208.0, 112.0).unwrap_or(0);
    let plain = lit(&pillar(""));
    let shadowing = lit(&pillar("\"_shadow\" \"1\"\n"));
    assert!(behind(&plain) > 0, "a model without _shadow stops no light");
    assert_eq!(behind(&shadowing), 0);
    let world_pillar = lit(&room(
        "",
        "wall",
        &cuboid([120, 96, 0], [136, 160, 128], "trim"),
        &light_at("32 128 32", ""),
    ));
    let mut behind_world = lightmaps(&world_pillar.bsp, UP).into_iter().flatten();
    assert!(
        behind_world.any(|luxel| luxel == 0),
        "a brush of the world shadows the floor"
    );

    let bright = lit(&pillar("\"_minlight\" \"90\"\n"));
    let read = Bsp::read(&bright.bsp, BspLoader::FitzQuake).unwrap();
    let model = &read.models[1];
    for face in &read.faces[model.firstface..model.firstface + model.numfaces] {
        let start = usize::try_from(face.lightofs).unwrap();
        let size = face.lightmap_size[0] * face.lightmap_size[1];
        assert!(read.lighting[start..start + size].iter().all(|&l| l >= 45));
    }
    let bsp = pillar("");
    let read = Bsp::read(&bsp, BspLoader::FitzQuake).unwrap();
    let orphan = Map::new(
        &read,
        World::default(),
        &[Dict::default()],
        Vec::new(),
        &Given {
            switches: Vec::new(),
            leaves: &[],
            palette: None,
        },
    );
    assert_eq!(orphan.err(), Some(MapFault::NoEntityForModel(1)));
    assert_eq!(
        LightError::NoEntityForModel { model: 1 }.to_string(),
        "Couldn't find entity for model *1."
    );
}

// spec LIGHT-9.8: a texinfo's flags reach light beside the BSP: its minimum light, and
// whether it takes any.
// spec LIGHT-9.14: a world key whose value does not read is warned of with its value.
#[test]
fn texinfo_flags_set_a_faces_light() {
    let bsp = room("\"_sunlight\" \"bright\"\n", "wall", "", "");
    let read = Bsp::read(&bsp, BspLoader::FitzQuake).unwrap();
    let flags = |flag: SurfaceFlags| vec![flag; read.texinfo.len()];
    let run = |surfaces: &[SurfaceFlags]| {
        Light::default()
            .run_with(
                &bsp,
                Extras {
                    surfaces,
                    ..Extras::default()
                },
            )
            .unwrap()
    };
    let raised = run(&flags(SurfaceFlags {
        minlight: Some(60.0),
        minlight_color: [255, 0, 0],
        ..SurfaceFlags::default()
    }));
    assert!(floor(&raised.bsp).iter().all(|&luxel| luxel == 30));
    assert_eq!(&raised.lit.unwrap()[8..11], [30, 0, 0]);
    assert_eq!(
        raised.warnings,
        [LightWarning::InvalidWorldKey {
            key: "_sunlight".to_owned(),
            value: "bright".to_owned(),
        }]
    );
    assert_eq!(
        raised.warnings[0].to_string(),
        "WARNING: worldspawn key _sunlight has invalid value of \"bright\""
    );
    let excluded = run(&flags(SurfaceFlags {
        minlight: Some(60.0),
        no_minlight: true,
        ..SurfaceFlags::default()
    }));
    assert!(floor(&excluded.bsp).is_empty());
}

// spec LIGHT-9.9: a leaf's own contents, given beside the BSP, say whether a sample may lie
// in it, whatever the BSP's contents.
#[test]
fn leaf_kinds_say_where_samples_may_lie() {
    let bsp = room("", "wall", "", &light_at("128 128 64", ""));
    let read = Bsp::read(&bsp, BspLoader::FitzQuake).unwrap();
    let with = |kind: LeafKind| {
        let leaves = vec![kind; read.leafs.len()];
        let extras = Extras {
            leaves: &leaves,
            ..Extras::default()
        };
        let made = parts(&read, extras);
        (
            made.map.in_solid(0, Vec3::new(-8.0, 64.0, 64.0)),
            made.map.in_solid(0, Vec3::new(64.0, 64.0, 64.0)),
        )
    };
    assert_eq!(with(LeafKind::Native), (true, false));
    assert_eq!(with(LeafKind::Open), (false, false));
    assert_eq!(with(LeafKind::Closed), (true, true));
}

// spec LIGHT-10.16: lights are scattered before their targets are matched, so each copy is
// aimed.
// spec LIGHT-10.7: a light in solid is moved 2 units to open space.
// spec LIGHT-10.13: without visibility what a light sees is the box its rays reach, grown by
// a quarter.
#[test]
fn lights_are_set_up_in_order() {
    let bsp = room(
        "",
        "wall",
        "",
        &format!(
            "{}{}{}",
            light_at(
                "128 128 96",
                "\"target\" \"t\"\n\"_deviance\" \"4\"\n\"_samples\" \"3\"\n\"delay\" \"1\"\n"
            ),
            "{\n\"classname\" \"info_null\"\n\"targetname\" \"t\"\n\"origin\" \"128 128 0\"\n}\n",
            light_at("-1 128 64", ""),
        ),
    );
    let read = Bsp::read(&bsp, BspLoader::FitzQuake).unwrap();
    let made = parts(&read, Extras::default());
    assert_eq!(made.lights.lamps.len(), 4);
    let aimed = made
        .lights
        .lamps
        .iter()
        .filter(|lamp| lamp.spot.is_some())
        .count();
    assert_eq!(aimed, 3, "the scattered copies are spotlights too");
    let in_wall = &made.lights.lamps[1];
    assert_eq!(
        in_wall.origin(),
        Vec3::new(1.0, 128.0, 64.0),
        "moved 2 units out of the wall"
    );
    let sees = made
        .rays
        .visible_bounds(&made.map, Vec3::new(128.0, 128.0, 64.0), &mut Vec::new());
    // The room is 256 by 256 by 128: the box of it, grown by a quarter of its size.
    let near = |a: Vec3, b: Vec3| {
        a.get()
            .iter()
            .zip(b.get())
            .all(|(x, y)| (x - y).abs() < 0.001)
    };
    assert!(
        near(sees.mins(), Vec3::new(-64.0, -64.0, -32.0)),
        "{:?}",
        sees.mins()
    );
    assert!(
        near(sees.maxs(), Vec3::new(320.0, 320.0, 160.0)),
        "{:?}",
        sees.maxs()
    );
    assert!(made.lights.lamps.iter().all(|lamp| lamp.bounds.is_some()));
}

// spec LIGHT-11.2: a liquid face of the world casts no shadow.
#[test]
fn the_worlds_liquids_cast_no_shadow() {
    let pool = lit(&room(
        "",
        "wall",
        &cuboid([0, 0, 0], [256, 256, 32], "*water"),
        &light_at("128 128 96", ""),
    ));
    assert!(
        floor(&pool.bsp).iter().any(|&luxel| luxel > 0),
        "the light reaches the floor through the water"
    );
}

// spec LIGHT-13.2: a face is smoothed within its phong angle.
// spec LIGHT-13.3: faces that share a vertex and turn less than the angle are smoothed.
// spec LIGHT-13.4: a corner's normal is the faces' normals summed by area and angle.
// spec LIGHT-13.6: a face with a phong angle is curved.
#[test]
fn phong_smooths_the_corners_of_a_model() {
    let bsp = room(
        "",
        "wall",
        "",
        &format!(
            "{}{}",
            light_at("32 128 64", ""),
            brush_entity(
                "func_wall",
                "\"_phong\" \"1\"\n\"_phong_angle\" \"100\"\n",
                [112, 112, 0],
                [144, 144, 64],
                "trim"
            )
        ),
    );
    let read = Bsp::read(&bsp, BspLoader::FitzQuake).unwrap();
    let made = parts(&read, Extras::default());
    let smoothing = Smoothing::new(&made.map);
    let model = &read.models[1];
    let side = (model.firstface..model.firstface + model.numfaces)
        .find(|&face| normal_of(&read, &read.faces[face]) == Vec3::new(-1.0, 0.0, 0.0))
        .unwrap();
    let texinfo = read.faces[side].texinfo;
    assert_eq!(made.map.flags[texinfo].phong_angle, 100.0);
    let shape = &smoothing.shapes[side];
    // Each corner of the side is shared with a neighbouring side and the top or the bottom,
    // all at right angles: within 100 degrees, so its normal leans toward them.
    for normal in &shape.normals {
        assert!(normal.x() < -0.3 && normal.x() > -0.95, "{normal:?}");
        assert!(normal.y().abs() > 0.3);
    }
    // spec LIGHT-13.7: its corners' tangents are smoothed the same way: units, and leaning
    // from the side's own texture axes toward its neighbours'.
    let own = made
        .map
        .plane(&read.faces[side])
        .texture_tangents(read.texinfo[texinfo].vecs)
        .unwrap();
    assert_eq!(shape.tangents.len(), shape.normals.len());
    for pair in &shape.tangents {
        for tangent in pair {
            assert!((tangent.length() - 1.0).abs() < 1e-5, "{tangent:?}");
        }
    }
    assert!(shape.tangents.iter().any(|pair| *pair != own), "{own:?}");
    let patch = Patch::new(
        &made.map,
        &smoothing,
        FaceId::new(side),
        Sampling::Fast,
        DEFAULT_LUXEL,
    )
    .unwrap();
    assert!(patch.curved);
    let world_floor = Patch::new(
        &made.map,
        &smoothing,
        FaceId::new(face_facing(&read, UP)),
        Sampling::Fast,
        DEFAULT_LUXEL,
    );
    assert!(!world_floor.unwrap().curved);
    // With an angle under a right angle nothing is smoothed.
    let sharp = room(
        "",
        "wall",
        "",
        &brush_entity(
            "func_wall",
            "\"_phong\" \"1\"\n\"_phong_angle\" \"45\"\n",
            [112, 112, 0],
            [144, 144, 64],
            "trim",
        ),
    );
    let read = Bsp::read(&sharp, BspLoader::FitzQuake).unwrap();
    let made = parts(&read, Extras::default());
    let smoothing = Smoothing::new(&made.map);
    let model = &read.models[1];
    for face in model.firstface..model.firstface + model.numfaces {
        let normal = normal_of(&read, &read.faces[face]);
        assert!(smoothing.shapes[face].normals.iter().all(|n| *n == normal));
        // spec LIGHT-13.7: unsmoothed, a corner's tangents are its face's own, made units.
        let own = made
            .map
            .plane(&read.faces[face])
            .texture_tangents(read.texinfo[read.faces[face].texinfo].vecs)
            .unwrap()
            .map(super::math::normalize);
        for pair in &smoothing.shapes[face].tangents {
            for (tangent, own) in pair.iter().zip(own) {
                assert!((*tangent - own).length() < 1e-6, "{tangent:?} {own:?}");
            }
        }
    }
}

// spec LIGHT-16.1: a light with _surface gives its light to every face of that texture, in
// any case, and none itself.
// spec LIGHT-16.3: a copy is put 2 units above the middle of each part of the face, or
// _surface_offset.
#[test]
fn surface_lights_are_put_over_their_faces() {
    let panel = cuboid([96, 96, 0], [160, 160, 8], "glow");
    let bsp = room(
        "",
        "wall",
        &panel,
        &light_at("0 0 0", "\"_surface\" \"GLOW\"\n\"light\" \"150\"\n"),
    );
    let read = Bsp::read(&bsp, BspLoader::FitzQuake).unwrap();
    let made = parts(&read, Extras::default());
    let template = &made.lights.lamps[0];
    assert_eq!(template.keys.light.get(), 0.0);
    let copies: Vec<Vec3> = made.lights.lamps[1..]
        .iter()
        .map(super::lights::Lamp::origin)
        .collect();
    // The panel's top and its four sides, in as many parts as the BSP cut them into: each
    // copy is 2 units off the panel, over one of its faces.
    assert!(copies.len() >= 5);
    let over_top = copies.iter().filter(|copy| copy.z() == 10.0).count();
    assert!(over_top >= 1);
    assert!(copies.iter().all(|copy| {
        let off = |c: f32| c == 94.0 || c == 162.0;
        copy.z() == 10.0 || off(copy.x()) || off(copy.y())
    }));
    let lighted = lit(&bsp);
    assert!(
        lightmaps(&lighted.bsp, DOWN)
            .iter()
            .flatten()
            .any(|&luxel| luxel > 0),
        "the ceiling is lit from the panel"
    );
    let raised = room(
        "",
        "wall",
        &panel,
        &light_at(
            "0 0 0",
            "\"_surface\" \"glow\"\n\"_surface_offset\" \"16\"\n\"_surface_spotlight\" \"1\"\n",
        ),
    );
    let read = Bsp::read(&raised, BspLoader::FitzQuake).unwrap();
    let made = parts(&read, Extras::default());
    let top = made
        .lights
        .lamps
        .iter()
        .find(|lamp| lamp.origin()[Axis::Z] == 24.0)
        .unwrap();
    assert_eq!(top.spot.unwrap().vec, UP);
}

// spec LIGHT-17.4: a brush model's hidden samples are raised to the light at its middle.
// spec LIGHT-17.7: the light at a point is LIGHT-21.2's, each light taken at the side of the
// cube it lights most, mix(1, c, anglescale), scaled as a sample's is.
#[test]
fn a_models_hidden_samples_take_the_light_at_its_middle() {
    // A wall sunk half into the room's own wall: the samples of its end in the wall are
    // hidden.
    let bsp = room(
        "",
        "wall",
        "",
        &format!(
            "{}{}",
            light_at("128 64 64", ""),
            brush_entity("func_wall", "", [-8, 96, 0], [64, 160, 64], "trim")
        ),
    );
    let read = Bsp::read(&bsp, BspLoader::FitzQuake).unwrap();
    let made = parts(&read, Extras::default());
    let smoothing = Smoothing::new(&made.map);
    let shader = Shader {
        map: &made.map,
        rays: &made.rays,
        lights: &made.lights,
        dirt: None,
        surface_lit: &[],
        debug_face: None,
    };
    let model = &read.models[1];
    let top = (model.firstface..model.firstface + model.numfaces)
        .find(|&face| normal_of(&read, &read.faces[face]) == UP)
        .unwrap();
    let mut patch = Patch::new(
        &made.map,
        &smoothing,
        FaceId::new(top),
        Sampling::Fast,
        DEFAULT_LUXEL,
    )
    .unwrap();
    assert!(patch.samples.iter().any(|sample| sample.occluded));
    let hidden: Vec<usize> = (0..patch.samples.len())
        .filter(|&i| patch.samples[i].occluded)
        .collect();
    let mut stack = Vec::new();
    let mut lightmaps = shader.direct(&mut patch, &[], &mut stack);
    let emitters: Vec<Option<Emitter>> = Vec::new();
    shader.post(&mut patch, &mut lightmaps, &emitters, &mut stack);
    assert!(patch.samples.iter().all(|sample| !sample.occluded));
    let filled = lightmaps.all[0].samples[hidden[0]];
    // The model's middle is at 28 128 32 and the light 100, -64, 32 from it: 300 less that
    // distance, counted by the side of a cube it lights most, the one along x, by the range.
    let away = (100.0_f32 * 100.0 + 64.0 * 64.0 + 32.0 * 32.0).sqrt();
    let expected = (300.0 - away) * (1.0 * (1.0 - 0.5) + 100.0 / away * 0.5) * 0.5;
    assert!(
        (filled.x() - expected).abs() < 0.01,
        "{filled:?} against {expected}"
    );
    assert_eq!(filled.x(), filled.y());
}

// spec LIGHT-19.3: dirt darkens a sample by how much of the space about it is closed off.
#[test]
fn dirt_darkens_corners() {
    let clean = lit(&room("\"light\" \"100\"\n", "wall", "", ""));
    let dirty = lit(&room(
        "\"light\" \"100\"\n\"_dirt\" \"1\"\n",
        "wall",
        "",
        "",
    ));
    let (clean, dirty) = (floor(&clean.bsp), floor(&dirty.bsp));
    assert!(clean.iter().all(|&luxel| luxel == 50));
    assert!(dirty.iter().all(|&luxel| luxel <= 50));
    let (clean_bsp, dirty_bsp) = (
        room("\"light\" \"100\"\n", "wall", "", ""),
        room("\"light\" \"100\"\n\"_dirt\" \"1\"\n", "wall", "", ""),
    );
    let dirty_at = |x: f32, y: f32| floor_at(&lit(&dirty_bsp).bsp, x, y).unwrap();
    assert_eq!(floor_at(&lit(&clean_bsp).bsp, 16.0, 16.0), Some(50));
    let (corner, by_wall, open) = (
        dirty_at(16.0, 16.0),
        dirty_at(16.0, 112.0),
        dirty_at(112.0, 112.0),
    );
    assert!(
        corner < by_wall,
        "the corner is closed in more: {corner} {by_wall}"
    );
    assert!(by_wall < open, "{by_wall} {open}");
    let bsp = room("\"light\" \"100\"\n\"_dirt\" \"1\"\n", "wall", "", "");
    let read = Bsp::read(&bsp, BspLoader::FitzQuake).unwrap();
    let made = parts(&read, Extras::default());
    assert!(Dirt::new(&made.map.world, &made.lights.lamps, Jitter::Bsd).is_some());
}

// spec LIGHT-20.1: light bounces off the faces that cast shadow, _bounce times.
// spec LIGHT-20.5: bounced light reaches the samples nothing hides from the bouncing face.
#[test]
fn light_bounces_off_the_floor() {
    let spot = "{\n\"classname\" \"light\"\n\"origin\" \"128 128 120\"\n\"mangle\" \"0 -90 0\"\n\
                \"angle\" \"60\"\n\"light\" \"400\"\n}\n";
    let direct = lit(&room("", "wall", "", spot));
    let bounced = lit(&room("\"_bounce\" \"1\"\n", "wall", "", spot));
    let ceiling = |lighted: &Lighted| -> Vec<u8> {
        lightmaps(&lighted.bsp, DOWN)
            .into_iter()
            .flatten()
            .collect()
    };
    assert!(
        ceiling(&direct).is_empty(),
        "the spotlight shines only down"
    );
    let lit_ceiling = ceiling(&bounced);
    assert!(lit_ceiling.iter().any(|&luxel| luxel > 0));
    assert!(
        floor(&direct.bsp)
            .iter()
            .zip(floor(&bounced.bsp))
            .all(|(direct, bounced)| bounced >= *direct),
        "a bounce only adds light"
    );
    let twice = lit(&room("\"_bounce\" \"2\"\n", "wall", "", spot));
    let brighter: u32 = ceiling(&twice).iter().map(|&l| u32::from(l)).sum();
    let once: u32 = lit_ceiling.iter().map(|&l| u32::from(l)).sum();
    assert!(brighter >= once);
}

// spec LIGHT-20.6: a texture's colour is grey turned toward its own mean colour by
// _bouncecolorscale; grey with no palette.
#[test]
fn a_textures_colour_tints_what_it_bounces() {
    let bsp = room("\"_bouncecolorscale\" \"1\"\n", "wall", "", "");
    let read = Bsp::read(&bsp, BspLoader::FitzQuake).unwrap();
    let floor_face = face_facing(&read, UP);
    let unpaletted = parts(&read, Extras::default());
    assert_eq!(
        unpaletted.map.bounce_colours()[floor_face],
        Vec3::splat(127.0 / 255.0)
    );
    // The room's textures are all of index 1: a palette whose colour 1 is orange.
    let mut palette = vec![0_u8; 768];
    palette[3..6].copy_from_slice(&[255, 128, 0]);
    let paletted = parts(
        &read,
        Extras {
            palette: Some(&palette),
            ..Extras::default()
        },
    );
    let colour = paletted.map.bounce_colours()[floor_face];
    assert_eq!(colour, Vec3::new(1.0, 128.0 / 255.0, 0.0));
    // spec LIGHT-11.6: a texel's colour is the palette's, and white with no palette.
    let on_floor = Vec3::new(128.0, 128.0, 0.0);
    assert_eq!(
        paletted.map.sample(floor_face, on_floor),
        [255, 128, 0, 255]
    );
    assert_eq!(
        unpaletted.map.sample(floor_face, on_floor),
        [255, 255, 255, 255]
    );
    let grey = room("", "wall", "", "");
    let read = Bsp::read(&grey, BspLoader::FitzQuake).unwrap();
    let made = parts(&read, Extras::default());
    assert_eq!(
        made.map.bounce_colours()[floor_face],
        Vec3::splat(127.0 / 255.0)
    );
}

// spec LIGHT-8.8: the quick light does everything but dirt and bounce.
#[test]
fn the_quick_light_skips_dirt_and_bounce() {
    let spot = "{\n\"classname\" \"light\"\n\"origin\" \"128 128 120\"\n\"mangle\" \"0 -90 0\"\n\
                \"angle\" \"60\"\n\"light\" \"400\"\n}\n";
    let keys = "\"_bounce\" \"1\"\n\"_dirt\" \"1\"\n\"light\" \"40\"\n";
    let bsp = room(keys, "wall", "", spot);
    let quick = Light::default()
        .with_finish(crate::Finish::Quick)
        .run(&bsp)
        .unwrap();
    let plain = lit(&room("\"light\" \"40\"\n", "wall", "", spot));
    assert_eq!(floor(&quick.bsp), floor(&plain.bsp));
    assert_eq!(
        lightmaps(&quick.bsp, DOWN),
        lightmaps(&plain.bsp, DOWN),
        "the ceiling has only the minimum light, with no dirt in its corners"
    );
    let full = lit(&bsp);
    assert_ne!(lightmaps(&full.bsp, DOWN), lightmaps(&plain.bsp, DOWN));
}

// spec LIGHT-10.14: with visibility in the BSP a light lights only the faces whose leaves
// see its leaf; a light in solid is never culled.
#[test]
fn a_light_is_culled_by_what_a_faces_leaves_see() {
    use super::vis::{is_unseen, leaf_at};
    let bsp = room("", "wall", "", &light_at("128 128 64", ""));
    let read = Bsp::read(&bsp, BspLoader::FitzQuake).unwrap();
    let inside = leaf_at(&read, Vec3::new(128.0, 128.0, 64.0));
    let in_wall = leaf_at(&read, Vec3::new(-8.0, 128.0, 64.0));
    assert!(inside.is_some_and(|leaf| leaf > 0));
    assert_eq!(in_wall, Some(0), "the solid leaf");
    let nothing = vec![0_u8; 8];
    let everything = vec![0xff_u8; 8];
    assert!(is_unseen(&read, &nothing, inside));
    assert!(!is_unseen(&read, &everything, inside));
    assert!(!is_unseen(&read, &nothing, in_wall));
    assert!(
        !is_unseen(&read, &[], inside),
        "a BSP with no visibility culls nothing"
    );
    assert!(!is_unseen(&read, &nothing, None));
    // The room has not been through vis: no face has leaves or anything seen.
    let made = parts(&read, Extras::default());
    assert!(made.map.visibility.is_none());
    assert!(made.lights.lamps.iter().all(|lamp| lamp.leaf.is_none()));
}

// spec LIGHT-12.8: a face whose lightmap would be 4096 luxels or more on an axis, or whose
// texture coordinates are not numbers, has no lightmap; one just under has.
#[test]
fn a_lightmap_past_any_a_map_has_is_not_made() {
    let plane = Plane {
        normal: UP,
        dist: 0.0,
    };
    let vecs = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0]];
    let square = |side: f32| {
        vec![
            Vec3::ZERO,
            Vec3::new(side, 0.0, 0.0),
            Vec3::new(side, side, 0.0),
            Vec3::new(0.0, side, 0.0),
        ]
    };
    let just_under = Extents::new(&square(4095.0 * 16.0), plane, vecs, 16.0).unwrap();
    assert_eq!((just_under.width(), just_under.height()), (4096, 4096));
    assert!(Extents::new(&square(4096.0 * 16.0), plane, vecs, 16.0).is_none());
    assert!(Extents::new(&square(f32::INFINITY), plane, vecs, 16.0).is_none());
    assert!(Extents::new(&square(f32::NAN), plane, vecs, 16.0).is_none());
    let huge = [[1e30, 0.0, 0.0, 0.0], [0.0, 1e30, 0.0, 0.0]];
    assert!(Extents::new(&square(64.0), plane, huge, 16.0).is_none());
}

// spec LIGHT-17.6: a mottled minimum light raises each sample to the minimum light plus the
// mottle at its point, from the model's key or else the world's.
#[test]
fn a_minimum_light_is_mottled() {
    let plain = lit(&room("\"light\" \"100\"\n", "wall", "", ""));
    let mottled = lit(&room(
        "\"light\" \"100\"\n\"_minlight_mottle\" \"1\"\n",
        "wall",
        "",
        "",
    ));
    let (plain, mottled) = (floor(&plain.bsp), floor(&mottled.bsp));
    assert!(plain.iter().all(|&luxel| luxel == 50));
    // 100 to under 148, halved as a lightmap holds it.
    assert!(mottled.iter().all(|&luxel| (50..74).contains(&luxel)));
    let (least, most) = (mottled.iter().min().unwrap(), mottled.iter().max().unwrap());
    assert!(most > least, "the mottle is uneven: {least} {most}");
    let other = lit(&room(
        "\"light\" \"100\"\n\"_minlightMottle\" \"1\"\n",
        "wall",
        "",
        "",
    ));
    assert_eq!(floor(&other.bsp), mottled);
    // Added minimum light takes no mottle (LIGHT-17.2).
    let added = lit(&room(
        "\"light\" \"100\"\n\"_minlight_mottle\" \"1\"\n\"_addmin\" \"1\"\n",
        "wall",
        "",
        "",
    ));
    assert!(floor(&added.bsp).iter().all(|&luxel| luxel == 50));
}

// spec LIGHT-19.4: with _dirtmode 1 the rays are drawn at random within the dirt angle, the
// same each time, and a corner is still closed in more than the open floor.
#[test]
fn dirt_mode_one_draws_its_rays_at_random() {
    let keys = "\"light\" \"100\"\n\"_dirt\" \"1\"\n\"_dirtmode\" \"1\"\n";
    let bsp = room(keys, "wall", "", "");
    let (first, again) = (lit(&bsp), lit(&bsp));
    assert_eq!(first.bsp, again.bsp);
    let dome = lit(&room(
        "\"light\" \"100\"\n\"_dirt\" \"1\"\n",
        "wall",
        "",
        "",
    ));
    assert_ne!(floor(&first.bsp), floor(&dome.bsp));
    let at = |x: f32, y: f32| floor_at(&first.bsp, x, y).unwrap();
    assert!(at(16.0, 16.0) < at(112.0, 112.0));
    assert!(floor(&first.bsp).iter().all(|&luxel| luxel <= 50));
}

// spec LIGHT-14.8: a sun light with _suntexture comes only through sky of that texture, named
// in any case; a name no texture has leaves it to every sky.
#[test]
fn a_sun_with_a_texture_comes_through_that_sky_alone() {
    // The ceiling is sky1; a block of sky4 hangs in one corner, so the map has both.
    let other_sky = cuboid([192, 192, 96], [256, 256, 128], "sky4");
    let sun = |texture: &str| {
        format!(
            "{{\n\"classname\" \"light\"\n\"_sun\" \"1\"\n\"mangle\" \"0 -90 0\"\n\
             \"light\" \"200\"\n{texture}}}\n"
        )
    };
    let at = |texture: &str, x: f32, y: f32| {
        floor_at(&lit(&room("", "sky1", &other_sky, &sun(texture))).bsp, x, y)
    };
    // Under the ceiling's sky, and under the block's.
    let (open, under_block) = ((64.0, 64.0), (224.0, 224.0));
    assert_eq!(at("", open.0, open.1), Some(100));
    assert_eq!(at("", under_block.0, under_block.1), Some(100));
    assert_eq!(at("\"_suntexture\" \"SKY1\"\n", open.0, open.1), Some(100));
    assert_eq!(
        at("\"_suntexture\" \"sky1\"\n", under_block.0, under_block.1),
        Some(0)
    );
    assert_eq!(at("\"_suntexture\" \"sky4\"\n", open.0, open.1), Some(0));
    assert_eq!(
        at("\"_suntexture\" \"sky4\"\n", under_block.0, under_block.1),
        Some(100)
    );
    assert_eq!(
        at("\"_suntexture\" \"nosuch\"\n", open.0, open.1),
        Some(100)
    );
}

// spec LIGHT-14.9: with four samples a luxel, a luxel well inside a sun's light or its shadow
// is answered once, and one on the shadow's edge at each sample, so the edge is a step
// between the two and not one or the other
#[test]
fn a_suns_shadow_has_a_soft_edge() {
    // A slab hangs under the sky ceiling over the middle of the floor; the sun is overhead.
    let slab = cuboid([96, 96, 96], [160, 160, 128], "wall");
    let sun = "{\n\"classname\" \"light\"\n\"_sun\" \"1\"\n\"mangle\" \"0 -90 0\"\n\
               \"light\" \"200\"\n}\n";
    let bsp = room("", "sky1", &slab, sun);
    let full = Light::new(Sampling::Extra).run(&bsp).unwrap().bsp;
    let at = |x: f32, y: f32| floor_at(&full, x, y).unwrap();
    let (open, under) = (at(32.0, 32.0), at(128.0, 128.0));
    assert_eq!((open, under), (100, 0));
    // Luxels well inside either are all of one value.
    for (x, y) in [(48.0, 48.0), (64.0, 128.0), (208.0, 208.0)] {
        assert_eq!(at(x, y), open, "{x} {y}");
    }
    for (x, y) in [(112.0, 128.0), (128.0, 144.0)] {
        assert_eq!(at(x, y), under, "{x} {y}");
    }
    // The luxel at the slab's side has samples on both sides of the shadow's edge.
    let edge = at(96.0, 128.0);
    assert!(edge > under && edge < open, "{edge}");
    // One sample a luxel has no such step: the luxel is lit or it is not.
    let fast = Light::new(Sampling::Fast).run(&bsp).unwrap().bsp;
    let hard = floor_at(&fast, 96.0, 128.0).unwrap();
    assert!(hard == open || hard == under, "{hard}");
}

// spec LIGHT-20.7: with four samples a luxel, the ray from a bouncing face is asked once for
// a luxel, to where its samples that are not hidden are taken together
#[test]
fn a_bounces_ray_is_asked_once_for_a_luxel() {
    let spot = "{\n\"classname\" \"light\"\n\"origin\" \"128 128 120\"\n\"mangle\" \"0 -90 0\"\n\
                \"angle\" \"60\"\n\"light\" \"400\"\n}\n";
    let bsp = room("\"_bounce\" \"1\"\n", "wall", "", spot);
    let read = Bsp::read(&bsp, BspLoader::FitzQuake).unwrap();
    let made = parts(&read, Extras::default());
    let smoothing = Smoothing::new(&made.map);
    let ceiling = FaceId::new(face_facing(&read, DOWN));
    let one = Patch::new(
        &made.map,
        &smoothing,
        ceiling,
        Sampling::Fast,
        DEFAULT_LUXEL,
    )
    .unwrap();
    assert!(one.middles.is_empty(), "one sample a luxel is its own");
    let four = Patch::new(
        &made.map,
        &smoothing,
        ceiling,
        Sampling::Extra,
        DEFAULT_LUXEL,
    )
    .unwrap();
    assert_eq!(four.per_luxel, 2);
    assert_eq!(four.middles.len() * 4, four.samples.len());
    for (luxel, middle) in four.middles.iter().enumerate() {
        let own: Vec<&Sample> = four
            .samples_of(luxel)
            .map(|index| &four.samples[index])
            .filter(|sample| !sample.occluded)
            .collect();
        assert_eq!(middle.occluded, own.is_empty(), "luxel {luxel}");
        if own.is_empty() {
            continue;
        }
        for axis in Axis::ALL {
            let seen = f32::from(u8::try_from(own.len()).unwrap());
            let mean = own.iter().map(|s| s.point[axis]).sum::<f32>() / seen;
            assert!((middle.point[axis] - mean).abs() < 1e-3, "luxel {luxel}");
        }
        assert_eq!(middle.normal, DOWN);
    }
    // The ceiling is lit by the bounce alone, the spotlight shining down: gathered where a
    // luxel's four samples meet, it is what one sample at the luxel's own place gathers.
    let ceiling_of = |sampling: Sampling| -> Vec<u8> {
        let lighted = Light::new(sampling).run(&bsp).unwrap();
        lightmaps(&lighted.bsp, DOWN)
            .into_iter()
            .flatten()
            .collect()
    };
    let (fast, full) = (ceiling_of(Sampling::Fast), ceiling_of(Sampling::Extra));
    assert_eq!(fast.len(), full.len());
    assert!(full.iter().any(|&luxel| luxel > 0));
    let apart = fast
        .iter()
        .zip(&full)
        .filter(|(a, b)| a.abs_diff(**b) > 1)
        .count();
    // But for the luxels along the walls, whose samples are not all on the ceiling.
    assert!(apart * 4 <= fast.len(), "{apart} of {}", fast.len());
}

// spec LIGHT-20.7: a luxel, or a block of them, is on the edge of a bounce's shadow when one
// of the eight around it was answered otherwise; one that asked nothing is on no edge and
// makes none.
#[test]
fn an_answer_is_on_an_edge_beside_another_answer() {
    let (lit, dark, unasked) = (Some(Some(Passed::default())), Some(None), None);
    // Three rows of three: lit but for the last of the top row, and one that asked nothing.
    let all = [lit, lit, dark, lit, lit, lit, lit, unasked, lit];
    let grid = Answers {
        all: &all,
        across: 3,
    };
    let on_edge: Vec<bool> = (0..all.len()).map(|at| grid.is_on_edge(at)).collect();
    assert_eq!(
        on_edge,
        [false, true, true, false, true, true, false, false, false]
    );
    // Past the end there is nothing to be on the edge of.
    assert!(!grid.is_on_edge(all.len()));
}

// spec LIGHT-11.10: a brush model with _shadow and no faces, all its brushes of a texture
// that is not drawn, casts the shadow of its brushes; without _shadow it casts none.
#[test]
fn a_model_with_no_faces_casts_its_brushes_shadow() {
    let light = light_at("128 128 120", "\"light\" \"300\"\n");
    let slab = |keys: &str| brush_entity("func_wall", keys, [112, 112, 64], [144, 144, 72], "skip");
    let shadowed = room(
        "",
        "wall",
        "",
        &format!("{light}{}", slab("\"_shadow\" \"1\"\n")),
    );
    let read = Bsp::read(&shadowed, BspLoader::FitzQuake).unwrap();
    assert_eq!(read.models[1].numfaces, 0, "a skip brush has no faces");
    let open = room("", "wall", "", &format!("{light}{}", slab("")));
    let (under_slab, beside) = ((128.0, 128.0), (16.0, 16.0));
    let lit_open = lit(&open).bsp;
    let lit_shadowed = lit(&shadowed).bsp;
    assert!(floor_at(&lit_open, under_slab.0, under_slab.1).unwrap() > 0);
    // Dark, or with no lightmap at all where no light reaches its face.
    assert_eq!(
        floor_at(&lit_shadowed, under_slab.0, under_slab.1).unwrap_or(0),
        0
    );
    assert_eq!(
        floor_at(&lit_shadowed, beside.0, beside.1),
        floor_at(&lit_open, beside.0, beside.1)
    );
}

// spec LIGHT-10.11: a light with _project_texture lights only what falls in its picture, in
// the texture's colour by its own; a texture the map has not is a warning and the light is a
// plain one; a field of view outside 1 to 179 stops the run.
#[test]
fn a_light_projects_a_texture() {
    let projector = |keys: &str| {
        light_at(
            "128 128 120",
            &format!("\"light\" \"300\"\n\"mangle\" \"0 -90 0\"\n\"angle\" \"120\"\n{keys}"),
        )
    };
    // The room's textures are all of index 1: a palette whose colour 1 is orange.
    let mut palette = vec![0_u8; 768];
    palette[3..6].copy_from_slice(&[255, 128, 0]);
    let run = |keys: &str| {
        let bsp = room("", "wall", "", &projector(keys));
        Light::default().run_with(
            &bsp,
            Extras {
                palette: Some(&palette),
                ..Extras::default()
            },
        )
    };
    let plain = run("").unwrap();
    let projected = run("\"_project_texture\" \"WALL\"\n\"_project_fov\" \"60\"\n").unwrap();
    // Straight under the light both light the floor; out by the corner, inside the
    // spotlight's cone and outside the picture's 60 degrees, only the plain light does.
    let (under, corner) = ((128.0, 128.0), (16.0, 16.0));
    assert!(floor_at(&plain.bsp, under.0, under.1).unwrap() > 0);
    assert!(floor_at(&plain.bsp, corner.0, corner.1).unwrap() > 0);
    assert!(floor_at(&projected.bsp, under.0, under.1).unwrap() > 0);
    assert_eq!(floor_at(&projected.bsp, corner.0, corner.1).unwrap_or(0), 0);
    assert!(plain.lit.is_none(), "a white light");
    // Orange: every lit luxel has red twice its green and no blue.
    let colours = projected.lit.unwrap();
    let lit: Vec<&[u8]> = colours[8..]
        .chunks(3)
        .filter(|rgb| rgb.iter().any(|&c| c > 0))
        .collect();
    assert!(!lit.is_empty());
    for rgb in lit {
        assert_eq!(rgb[2], 0, "{rgb:?}");
        assert!(
            rgb[0] > rgb[1] && rgb[0].abs_diff(rgb[1].saturating_mul(2)) <= 2,
            "{rgb:?}"
        );
    }
    assert!(projected.warnings.is_empty());
    let missing = run("\"_project_texture\" \"nosuch\"\n").unwrap();
    assert_eq!(
        missing.warnings,
        [LightWarning::ProjectTextureMissing {
            texture: "nosuch".to_owned()
        }]
    );
    assert_eq!(
        missing.warnings[0].to_string(),
        "WARNING: light has \"_project_texture\" \"nosuch\", but this texture was not found"
    );
    assert_eq!(floor(&missing.bsp), floor(&plain.bsp));
    let error = run("\"_project_texture\" \"wall\"\n\"_project_fov\" \"180\"\n").unwrap_err();
    assert!(matches!(error, LightError::ProjectFov { .. }), "{error}");
    assert!(error.to_string().starts_with("Unsupported fov"));
}

// spec LIGHT-16.4: a _surface light with _surface_radiosity 1, or with the world's
// _surflight_radiosity 1, puts no lights over its faces: each face gives light from a unit
// above its middle, its brightness its colour's brightest channel times the light times its
// area, its colour the light's or its texture's mean.
// spec LIGHT-16.5: and the face itself is raised to the light's brightness.
#[test]
fn a_radiosity_surface_light_lights_from_its_faces() {
    let panel = cuboid([96, 96, 0], [160, 160, 8], "glow");
    let template = |keys: &str| {
        light_at(
            "0 0 0",
            &format!("\"_surface\" \"GLOW\"\n\"light\" \"150\"\n{keys}"),
        )
    };
    let bsp = room(
        "",
        "wall",
        &panel,
        &template("\"_surface_radiosity\" \"1\"\n"),
    );
    let read = Bsp::read(&bsp, BspLoader::FitzQuake).unwrap();
    let mut made = parts(&read, Extras::default());
    assert_eq!(
        made.lights.lamps.len(),
        1,
        "no lights are put over the faces"
    );
    let (emitters, surface_lit) = made.lights.radiosity(&made.map, &made.rays).unwrap();
    let top: Vec<usize> = (0..read.faces.len())
        .filter(|&face| {
            emitters[face]
                .as_ref()
                .is_some_and(|emitter| emitter.normal == UP)
        })
        .collect();
    assert!(!top.is_empty());
    let mut area = 0.0;
    for &face in &top {
        let emitter = emitters[face].as_ref().unwrap();
        assert_eq!(emitter.pos.z(), 9.0, "a unit above the panel's top");
        assert_eq!(emitter.emissions.len(), 1);
        let emission = emitter.emissions[0];
        // No palette: the texture's mean is grey, 127 of 255, times 150, and the colour is
        // made to have its brightest channel 1.
        assert_eq!(emission.stage, Stage::Direct);
        assert_eq!(emission.colour, Vec3::splat(1.0));
        assert!(!emission.omnidirectional && emission.rescale);
        assert_eq!((emission.style, emission.atten), (0, 1.0));
        area += emission.intensity / (127.0 / 255.0 * 150.0);
        let lit = surface_lit[face].unwrap();
        assert_eq!((lit.light, lit.style, lit.minlight_scale), (150.0, 0, 1.0));
        assert_eq!(lit.colour, Vec3::splat(127.0));
    }
    assert!((area - 64.0 * 64.0).abs() < 0.5, "{area}");
    let lighted = lit(&bsp);
    assert!(
        lightmaps(&lighted.bsp, DOWN)
            .iter()
            .flatten()
            .any(|&luxel| luxel > 0),
        "the ceiling is lit from the panel"
    );
    // The panel's top is lit by its own emitter, a unit above its middle, as every face is.
    assert!(floor_at(&lighted.bsp, 128.0, 128.0).unwrap() > 37);
    // The world's key says the same of a light with none; a light's own 0 puts lights.
    let by_world = room(
        "\"_surflight_radiosity\" \"1\"\n",
        "wall",
        &panel,
        &template(""),
    );
    assert_eq!(floor(&lit(&by_world).bsp), floor(&lighted.bsp));
    let by_lights = room(
        "\"_surflight_radiosity\" \"1\"\n",
        "wall",
        &panel,
        &template("\"_surface_radiosity\" \"0\"\n"),
    );
    let read = Bsp::read(&by_lights, BspLoader::FitzQuake).unwrap();
    let mut made = parts(&read, Extras::default());
    assert!(made.lights.lamps.len() > 1);
    let (emitters, surface_lit) = made.lights.radiosity(&made.map, &made.rays).unwrap();
    assert!(emitters.iter().all(Option::is_none) && surface_lit.iter().all(Option::is_none));
    // A dim light whose face is raised 64 times over: 10 * 64 by grey, 127 of 255, halved;
    // with a scale of 0 the face has only what its emitter gives it.
    let dim = |scale: &str| {
        let keys =
            format!("\"_surface_radiosity\" \"1\"\n\"_surflight_minlight_scale\" \"{scale}\"\n");
        let template = light_at(
            "0 0 0",
            &format!("\"_surface\" \"GLOW\"\n\"light\" \"10\"\n{keys}"),
        );
        lit(&room("", "wall", &panel, &template)).bsp
    };
    assert_eq!(floor_at(&dim("64"), 128.0, 128.0), Some(159));
    assert!(floor_at(&dim("0"), 128.0, 128.0).unwrap_or(0) < 40);
}

// spec LIGHT-12.9: the world's _lightmap_scale, or lightmap_scale, is the size of a luxel in
// texels for every face: half of 16 makes each lightmap about four times as large; 16 and
// none are the same, and a negative scale stops the run.
#[test]
fn the_worlds_lightmap_scale_sizes_the_luxels() {
    let lighting = |keys: &str| {
        let bsp = room(&format!("\"light\" \"100\"\n{keys}"), "wall", "", "");
        let lit = lit(&bsp).bsp;
        // The lighting lump's length, from the directory: a loader that takes every
        // lightmap for 16 texels to the luxel does not read a BSP lit at another scale.
        let entry = 4 + 8 * 8 + 4;
        usize::try_from(u32::from_le_bytes(
            lit[entry..entry + 4].try_into().unwrap(),
        ))
        .unwrap()
    };
    let plain = lighting("");
    assert_eq!(lighting("\"_lightmap_scale\" \"16\"\n"), plain);
    assert_eq!(lighting("\"_lightmap_scale\" \"0\"\n"), plain);
    let fine = lighting("\"_lightmap_scale\" \"8\"\n");
    assert!(fine > plain * 3 && fine < plain * 4, "{fine} of {plain}");
    assert_eq!(lighting("\"lightmap_scale\" \"8\"\n"), fine);
    let coarse = lighting("\"_lightmap_scale\" \"32\"\n");
    assert!(coarse < plain, "{coarse} of {plain}");
    let bsp = room("\"_lightmap_scale\" \"-8\"\n", "wall", "", "");
    let error = Light::default().run(&bsp).unwrap_err();
    assert_eq!(error, LightError::LightmapScale);
    assert_eq!(error.to_string(), "lightmap scale is 0 or negative");
}

// spec LIGHT-9.15: the light warns of an empty value, lightmap_scale, a falloff on a light
// that is not linear, an unknown delay, a sun with no target, a light left in solid and a
// _surface texture no face has, and lights the map all the same.
#[test]
fn the_light_warns_of_what_it_puts_right() {
    let entities = [
        light_at("128 128 64", "\"note\" \"\"\n\"lightmap_scale\" \"16\"\n"),
        light_at("64 64 64", "\"_falloff\" \"64\"\n\"delay\" \"2\"\n"),
        light_at("64 128 64", "\"delay\" \"9\"\n"),
        light_at("192 64 64", "\"_sun\" \"1\"\n"),
        light_at("128 128 -8", ""),
        light_at("192 192 64", "\"_surface\" \"nosuch\"\n"),
    ]
    .concat();
    let lighted = lit(&room("", "wall", "", &entities));
    let has = |wanted: &dyn Fn(&LightWarning) -> bool| lighted.warnings.iter().any(wanted);
    assert!(has(&|w| matches!(
        w,
        LightWarning::EmptyKeyValue { classname, key, value }
            if classname == "light" && key == "note" && value.is_empty()
    )));
    assert!(has(&|w| *w == LightWarning::LightmapScaleKey));
    assert!(has(&|w| matches!(
        w,
        LightWarning::FalloffNotLinear { classname, at } if classname == "light" && at == "64 64 64"
    )));
    assert!(has(&|w| matches!(
        w,
        LightWarning::UnknownDelay { at, .. } if at == "64 128 64"
    )));
    assert!(has(&|w| *w == LightWarning::SunMissingTarget));
    assert!(has(&|w| matches!(
        w,
        LightWarning::LightInSolid { at } if at == "128 128 -8"
    )));
    assert!(has(&|w| matches!(
        w,
        LightWarning::SurfaceTextureMissing { texture } if texture == "nosuch"
    )));
    for warning in &lighted.warnings {
        assert!(warning.to_string().starts_with("WARNING: "), "{warning}");
    }
    // A map with none of these has no warning.
    let plain = lit(&room("", "wall", "", &light_at("128 128 64", "")));
    assert_eq!(plain.warnings, []);
}

/// A room lit by five named lights, each its own style.
fn five_styles() -> Vec<u8> {
    let mut entities = String::new();
    for (name, x) in [("a", 48), ("b", 88), ("c", 128), ("d", 168), ("e", 208)] {
        entities.push_str(&light_at(
            &format!("{x} 128 64"),
            &format!("\"targetname\" \"{name}\"\n"),
        ));
    }
    room("", "wall", "", &entities)
}

// spec LIGHT-18.13: a face lit in more styles than it holds is warned of once, however many
// faces it is true of; with BSPX entries the warning is a note.
#[test]
fn the_light_warns_once_of_styles_a_face_cannot_hold() {
    let bsp = five_styles();
    let many = lit(&bsp);
    let count = |lighted: &Lighted, wanted: &LightWarning| {
        lighted.warnings.iter().filter(|w| *w == wanted).count()
    };
    let warned = LightWarning::StylesOverflow {
        max: 4,
        notice: Notice::Warning,
    };
    assert_eq!(count(&many, &warned), 1);
    assert_eq!(
        warned.to_string(),
        "WARNING: a face has exceeded max light styles (4). Use -verbose to find which faces."
    );
    let noted = lit_with(&bsp, "-lit2 start.bsp");
    let info = LightWarning::StylesOverflow {
        max: 4,
        notice: Notice::Info,
    };
    assert_eq!(count(&noted, &info), 1);
    assert!(info.to_string().starts_with(
        "INFO: a face has exceeded max light styles (4);\n LMSTYLE/LMSTYLE16 will be output"
    ));
}

// spec LIGHT-18.9: -facestyles past 4 keeps more styles in each face's entry; LMSTYLE holds
// them, as many a face as the most any face has, and the BSP's face keeps the first four. As
// many as -facestyles is warned of.
#[test]
fn facestyles_keeps_more_styles_in_lmstyle() {
    let bsp = five_styles();
    let lighted = lit_with(&bsp, "-facestyles 8 start.bsp");
    assert!(
        !lighted
            .warnings
            .iter()
            .any(|w| matches!(w, LightWarning::StylesOverflow { .. }))
    );
    let read = Bsp::read(&lighted.bsp, BspLoader::FitzQuake).unwrap();
    let floor_index = face_facing(&read, UP);
    let bspx = qs_bsp::Bspx::read(&lighted.bsp);
    let styles = bspx.get(b"LMSTYLE").unwrap();
    let per_face = styles.len() / read.faces.len();
    assert_eq!(per_face, 5);
    let floor_styles = &styles[floor_index * per_face..(floor_index + 1) * per_face];
    let mut sorted = floor_styles.to_vec();
    sorted.sort_unstable();
    assert_eq!(sorted, [32, 33, 34, 35, 36]);
    assert_eq!(read.faces[floor_index].styles, floor_styles[..4]);
    assert!(bspx.get(b"LMOFFSET").is_none());
    assert!(bspx.get(b"LMSTYLE16").is_none());
    let at_most = lit_with(&bsp, "-facestyles 5 start.bsp");
    assert!(
        at_most
            .warnings
            .contains(&LightWarning::StylesPerFace { used: 5, max: 5 })
    );
    assert_eq!(
        LightWarning::StylesPerFace { used: 5, max: 5 }.to_string(),
        "WARNING: styles per face 5 exceeds compiler-set max styles 5; use `-facestyles` if \
         you need more."
    );
}

// spec LIGHT-18.13: a style past 255 is not kept, with or without BSPX entries, and is warned
// of once.
// spec LIGHT-9.13: a light's style is held to 0 to 65534.
#[test]
fn a_style_past_255_is_not_kept() {
    let bsp = room(
        "",
        "wall",
        "",
        &light_at("128 128 64", "\"style\" \"300\"\n"),
    );
    let lighted = lit(&bsp);
    assert!(floor(&lighted.bsp).is_empty());
    assert!(lighted.warnings.contains(&LightWarning::StyleIdOverflow {
        max: 255,
        notice: Notice::Warning,
    }));
    let noted = lit_with(&bsp, "-facestyles 8 start.bsp");
    assert!(noted.warnings.contains(&LightWarning::StyleIdOverflow {
        max: 65535,
        notice: Notice::Info,
    }));
    assert_eq!(
        LightWarning::StyleIdOverflow {
            max: 255,
            notice: Notice::Warning
        }
        .to_string(),
        "WARNING: a face has exceeded max light style id (255). Use -verbose to find which \
         faces."
    );
}

// spec LIGHT-18.12: -lit writes a .lit for white light; -bspxlit writes RGBLIGHTING and no
// .lit even for colour; -bspxonly also leaves the grey lump empty.
#[test]
fn the_lit_outputs_are_what_is_asked() {
    let white = room("", "wall", "", &light_at("128 128 64", ""));
    assert!(lit(&white).lit.is_none());
    let forced = lit_with(&white, "-lit start.bsp");
    let file = forced.lit.unwrap();
    assert_eq!(&file[..8], b"QLIT\x01\0\0\0");
    let read = Bsp::read(&forced.bsp, BspLoader::FitzQuake).unwrap();
    assert_eq!(file.len(), 8 + read.lighting.len() * 3);
    let red = room(
        "",
        "wall",
        "",
        &light_at("128 128 64", "\"_color\" \"1 0 0\"\n"),
    );
    let lighted = lit_with(&red, "-bspxlit start.bsp");
    assert!(lighted.lit.is_none());
    let read = Bsp::read(&lighted.bsp, BspLoader::FitzQuake).unwrap();
    let rgb = qs_bsp::Bspx::read(&lighted.bsp)
        .get(b"RGBLIGHTING")
        .unwrap()
        .to_vec();
    assert_eq!(rgb.len(), read.lighting.len() * 3);
    let only = lit_with(&red, "-bspxonly start.bsp");
    // The lighting lump's length in the directory: the faces point past it, so the BSP is not
    // read whole.
    let entry = 4 + qs_bsp::LumpId::Lighting.index() * 8 + 4;
    assert_eq!(words(&only.bsp[entry..entry + 4]), [0]);
    assert_eq!(
        qs_bsp::Bspx::read(&only.bsp).get(b"RGBLIGHTING"),
        Some(&rgb[..])
    );
    let coloured = lit_with(&red, "-novanilla start.bsp");
    assert!(
        coloured.lit.is_none(),
        "-novanilla makes colour RGBLIGHTING"
    );
    assert!(
        qs_bsp::Bspx::read(&coloured.bsp)
            .get(b"RGBLIGHTING")
            .is_some()
    );
}

// spec LIGHT-18.11: -hdr writes a .lit of E5BGR9 samples and -bspxhdr LIGHTING_E5BGR9, a
// .lit of colours written after it over it; with HDR a dim lightmap is kept.
// spec LIGHT-18.13: dim lightmaps are kept when HDR is written.
#[test]
fn hdr_outputs_hold_e5bgr9_samples() {
    let bsp = room("", "wall", "", &light_at("128 128 64", ""));
    let hdr = lit_with(&bsp, "-hdr start.bsp");
    let file = hdr.lit.unwrap();
    assert_eq!(&file[..8], b"QLIT\x01\0\x01\0");
    let read = Bsp::read(&hdr.bsp, BspLoader::FitzQuake).unwrap();
    assert_eq!(file.len(), 8 + read.lighting.len() * 4);
    let both = lit_with(&bsp, "-hdr -lit start.bsp");
    assert_eq!(&both.lit.unwrap()[..8], b"QLIT\x01\0\0\0");
    let bspx = lit_with(&bsp, "-bspxhdr start.bsp");
    assert!(bspx.lit.is_none());
    let lump = qs_bsp::Bspx::read(&bspx.bsp)
        .get(b"LIGHTING_E5BGR9")
        .unwrap()
        .to_vec();
    assert_eq!(lump, file[8..]);
    // A light of 1 that does not fall off: 0.5 at range 0.5, under the 1 a kept lightmap
    // needs.
    let dim = room(
        "",
        "wall",
        "",
        &light_at("128 128 64", "\"light\" \"1\"\n\"delay\" \"3\"\n"),
    );
    assert!(floor(&lit(&dim).bsp).is_empty());
    assert!(!floor(&lit_with(&dim, "-bspxhdr start.bsp").bsp).is_empty());
}

// spec LIGHT-18.12: -lit2 writes the second .lit alone: the counts, each face's entry, the
// colours and the directions, and leaves the BSP as it was.
#[test]
fn lit2_writes_its_lit_alone() {
    let bsp = room("", "wall", "", &light_at("128 128 64", ""));
    let lighted = lit_with(&bsp, "-lit2 start.bsp");
    assert_eq!(lighted.bsp, bsp);
    let file = lighted.lit.unwrap();
    assert_eq!(&file[..8], b"QLIT\x02\0\0\0");
    let faces = Bsp::read(&bsp, BspLoader::FitzQuake).unwrap().faces.len();
    let head = words(&file[8..16]);
    assert_eq!(head[0], i32::try_from(faces).unwrap());
    let samples = usize::try_from(head[1]).unwrap();
    assert!(samples > 0);
    assert_eq!(file.len(), 16 + faces * LIT2_ENTRY + samples * 6);
    // spec LIGHT-18.14: with -lux the second .lit's directions are the .lux's, and no .lux
    // is written: -lit2 stops before any file but its own.
    let with_lux = lit_with(&bsp, "-lit2 -lux start.bsp");
    assert!(with_lux.lux.is_none());
    let file = with_lux.lit.unwrap();
    assert!(
        file[file.len() - samples * 3..]
            .iter()
            .any(|&byte| byte != 0)
    );
}

/// The direction bytes in `lux`, the directions after a `.lux`'s header or a `LIGHTINGDIR`
/// lump, of the floor's luxel that holds `x`, `y` in the BSP `bytes`; none when it is unlit.
fn floor_direction(bytes: &[u8], lux: &[u8], x: f32, y: f32) -> Option<[u8; 3]> {
    let bsp = Bsp::read(bytes, BspLoader::FitzQuake).unwrap();
    let at = floor_luxel(&bsp, x, y)? * 3;
    lux[at..at + 3].try_into().ok()
}

// spec LIGHT-18.14: -lux writes a .lux of version 1, three bytes a sample, each luxel's
// direction to its light along the face's s and t and out of it; -bspxlux writes the same
// directions as LIGHTINGDIR, and -bspxonly writes them with no .lux.
#[test]
fn lux_outputs_hold_each_luxels_direction() {
    let bsp = room("", "wall", "", &light_at("128 128 64", ""));
    assert!(lit(&bsp).lux.is_none());
    let lighted = lit_with(&bsp, "-lux start.bsp");
    let file = lighted.lux.unwrap();
    assert_eq!(&file[..8], b"QLIT\x01\0\0\0");
    let read = Bsp::read(&lighted.bsp, BspLoader::FitzQuake).unwrap();
    assert_eq!(file.len(), 8 + read.lighting.len() * 3);
    let directions = &file[8..];
    // Under the light, the light is straight out of the floor.
    let [s, t, out] = floor_direction(&lighted.bsp, directions, 128.0, 128.0).unwrap();
    assert!(out > 250, "{s} {t} {out}");
    assert!(s.abs_diff(128) < 16 && t.abs_diff(128) < 16, "{s} {t}");
    // Beside it, the light leans along s, the floor's x, toward the light.
    let [west, _, _] = floor_direction(&lighted.bsp, directions, 64.0, 128.0).unwrap();
    let [east, _, _] = floor_direction(&lighted.bsp, directions, 192.0, 128.0).unwrap();
    assert!(west > 160 && east < 96, "{west} {east}");
    let bspx = lit_with(&bsp, "-bspxlux start.bsp");
    assert!(bspx.lux.is_none());
    assert_eq!(
        qs_bsp::Bspx::read(&bspx.bsp).get(b"LIGHTINGDIR"),
        Some(directions)
    );
    let only = lit_with(&bsp, "-bspxonly start.bsp");
    assert!(only.lux.is_none());
    assert_eq!(
        qs_bsp::Bspx::read(&only.bsp)
            .get(b"LIGHTINGDIR")
            .map(<[u8]>::len),
        Some(directions.len())
    );
}

// spec LIGHT-18.14: the sun's direction is written too: a sun shining down at 45 degrees
// toward +x comes from -x and out of the floor alike.
#[test]
fn the_sun_gives_its_direction() {
    let bsp = room(
        "\"_sunlight\" \"300\"\n\"_sun_mangle\" \"0 -45 0\"\n",
        "sky1",
        "",
        "",
    );
    let lighted = lit_with(&bsp, "-lux start.bsp");
    let file = lighted.lux.unwrap();
    // (1 - 0.7071) * 128 is 37 along s, (1 + 0.7071) * 128 is 218 out of the floor.
    let [s, t, out] = floor_direction(&lighted.bsp, &file[8..], 192.0, 128.0).unwrap();
    assert!(s.abs_diff(37) < 4, "{s} {t} {out}");
    assert!(
        t.abs_diff(128) < 4 && out.abs_diff(218) < 4,
        "{s} {t} {out}"
    );
}

// spec LIGHT-18.12: the second .lit is written only when it is the one output asked for; with
// another, that one is written, and the BSP is left as it was either way.
#[test]
fn lit2_with_another_output_writes_the_other() {
    let bsp = room("", "wall", "", &light_at("128 128 64", ""));
    let lighted = lit_with(&bsp, "-lit -lit2 -lux start.bsp");
    assert_eq!(lighted.bsp, bsp);
    assert_eq!(&lighted.lit.unwrap()[..8], b"QLIT\x01\0\0\0");
    assert!(lighted.lux.is_some());
}

// spec LIGHT-18.15: -litonly lights the map and writes its .lit, and .lux, to the places and
// styles of the BSP's own lighting, leaving the BSP as it was; on a BSP with no lighting it
// stops.
#[test]
fn litonly_writes_a_lit_for_the_bsps_own_lighting() {
    let unlit = room("", "wall", "", &light_at("128 128 64", ""));
    let options = |line: &str| {
        let args: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
        LightOptions::parse(&args).unwrap().0
    };
    let stopped = Light::default()
        .with_options(options("-litonly start.bsp"))
        .run(&unlit)
        .unwrap_err();
    assert_eq!(stopped, LightError::LitOnlyUnlit);
    assert_eq!(
        stopped.to_string(),
        "no light data, but litonly was specified"
    );
    let bsp = lit(&unlit).bsp;
    let only = lit_with(&bsp, "-litonly -lux start.bsp");
    assert_eq!(only.bsp, bsp);
    let relit = lit_with(&bsp, "-lit -lux start.bsp");
    assert_eq!(only.lit, relit.lit);
    assert_eq!(only.lux, relit.lux);
    // A face's style the new lighting has no lightmap for is left as nothing: here the
    // BSP's faces are given style 5, which no light has.
    let mut restyled = bsp.clone();
    let read = Bsp::read(&bsp, BspLoader::FitzQuake).unwrap();
    let faces = 4 + qs_bsp::LumpId::Faces.index() * 8;
    let start = usize::try_from(words(&bsp[faces..faces + 4])[0]).unwrap();
    for face in 0..read.faces.len() {
        restyled[start + face * 20 + 12] = 5;
    }
    let file = lit_with(&restyled, "-litonly start.bsp").lit.unwrap();
    assert!(file[8..].iter().all(|&byte| byte == 0));
}

// spec LIGHT-9.11: texinfo flags for more texinfos than the BSP has, or leaf contents in
// another number than its leaves, are another BSP's: neither is taken, and each is warned of.
#[test]
fn files_beside_another_bsp_are_not_taken() {
    let bsp = room("", "wall", "", &light_at("128 128 64", ""));
    let read = Bsp::read(&bsp, BspLoader::FitzQuake).unwrap();
    let alone = lit(&bsp);
    // Flags that would put every face out, and leaves that would hide every sample.
    let dark = SurfaceFlags {
        light_ignore: true,
        ..SurfaceFlags::default()
    };
    let surfaces = vec![dark; read.texinfo.len() + 1];
    let leaves = vec![LeafKind::Closed; read.leafs.len() + 1];
    let extras = Extras {
        surfaces: &surfaces,
        leaves: &leaves,
        palette: None,
        rad: RadFiles::default(),
    };
    let lighted = Light::default().run_with(&bsp, extras).unwrap();
    assert_eq!(lighted.bsp, alone.bsp);
    assert_eq!(
        lighted.warnings,
        [
            LightWarning::SidecarMismatch(SidecarFile::Texinfo),
            LightWarning::SidecarMismatch(SidecarFile::Content),
        ]
    );
    // The BSP's own number of each is taken.
    let own = Extras {
        surfaces: &surfaces[..read.texinfo.len()],
        leaves: &[],
        palette: None,
        rad: RadFiles::default(),
    };
    let ignored = Light::default().run_with(&bsp, own).unwrap();
    assert_eq!(ignored.warnings, []);
    assert_ne!(ignored.bsp, alone.bsp);
}

// spec LIGHT-18.7: the BSP's BSPX lumps are written back after its own, but the lumps of an
// earlier lighting.
#[test]
fn bspx_lumps_are_kept_but_an_earlier_lightings() {
    let mut bsp = room("\"light\" \"100\"\n", "wall", "", "");
    let mut lumps = qs_bsp::Bspx::default();
    lumps.set(b"BRUSHLIST", vec![1, 2, 3, 4, 5]);
    for stale in [
        &b"LMOFFSET"[..],
        b"LMSTYLE",
        b"LMSTYLE16",
        b"DECOUPLED_LM",
        b"RGBLIGHTING",
        b"LIGHTINGDIR",
        b"LIGHTING_E5BGR9",
        b"FACENORMALS",
    ] {
        lumps.set(stale, vec![9; 8]);
    }
    lumps.append_to(&mut bsp).unwrap();
    let kept = qs_bsp::Bspx::read(&lit(&bsp).bsp);
    assert_eq!(kept.names().collect::<Vec<_>>(), [&b"BRUSHLIST"[..]]);
    assert_eq!(kept.get(b"BRUSHLIST"), Some(&[1, 2, 3, 4, 5][..]));
    // A BSP with none has none written.
    let plain = lit(&room("\"light\" \"100\"\n", "wall", "", "")).bsp;
    assert!(qs_bsp::Bspx::read(&plain).is_empty());
}

// spec LIGHT-18.16: -onlyents rewrites the entities, a switchable light given its style, and
// leaves the faces, the lighting and every BSPX lump as they were; no .lit is written.
#[test]
fn onlyents_rewrites_only_the_entities() {
    let named = light_at(
        "128 128 64",
        "\"targetname\" \"lamp\"\n\"_color\" \"1 0 0\"\n",
    );
    let mut bsp = lit(&room("", "wall", "", &light_at("128 128 64", ""))).bsp;
    let mut lumps = qs_bsp::Bspx::default();
    lumps.set(b"RGBLIGHTING", vec![9; 8]);
    lumps.append_to(&mut bsp).unwrap();
    // The same BSP with the switchable light in place of the plain one.
    let renamed = room("", "wall", "", &named);
    let text = Bsp::read(&renamed, BspLoader::FitzQuake)
        .unwrap()
        .entity_lump
        .to_vec();
    let before = Bsp::read(&bsp, BspLoader::FitzQuake).unwrap();
    let mut input = lump::with_lighting(
        &bsp,
        &before,
        &lump::old_lighting(&bsp).unwrap().0,
        before.lighting,
        &text,
    )
    .unwrap();
    lumps.append_to(&mut input).unwrap();
    let only = lit_with(&input, "-onlyents start.bsp");
    assert!(only.lit.is_none() && only.lux.is_none());
    assert_eq!(only.switchable, 1);
    let read = Bsp::read(&only.bsp, BspLoader::FitzQuake).unwrap();
    let given = Bsp::read(&input, BspLoader::FitzQuake).unwrap();
    assert_eq!(read.lighting, given.lighting);
    assert_eq!(read.faces, given.faces);
    let entities = String::from_utf8_lossy(read.entity_lump);
    assert!(entities.contains("\"style\" \"32\""), "{entities}");
    assert_eq!(
        qs_bsp::Bspx::read(&only.bsp).get(b"RGBLIGHTING"),
        Some(&[9; 8][..])
    );
}

// spec LIGHT-18.17: -wrnormals writes FACENORMALS, every corner of every face three places in
// a table of the distinct vectors: the floor's normal is up, its tangent the texture's s
// along x and its bitangent the texture's t, down y; without it there is none.
// spec LIGHT-13.7: a face's corner tangents are its texture's axes in the world, the t axis
// made a unit.
#[test]
fn wrnormals_writes_each_corners_normal_and_tangents() {
    let bsp = room("", "wall", "", &light_at("128 128 64", ""));
    assert!(
        qs_bsp::Bspx::read(&lit(&bsp).bsp)
            .get(b"FACENORMALS")
            .is_none()
    );
    let lighted = lit_with(&bsp, "-wrnormals start.bsp");
    let lump = qs_bsp::Bspx::read(&lighted.bsp)
        .get(b"FACENORMALS")
        .unwrap()
        .to_vec();
    let words = words(&lump);
    let count = usize::try_from(words[0]).unwrap();
    let table: Vec<[f32; 3]> = words[1..1 + count * 3]
        .chunks(3)
        .map(|v| [0, 1, 2].map(|i| f32::from_bits(v[i].cast_unsigned())))
        .collect();
    let read = Bsp::read(&lighted.bsp, BspLoader::FitzQuake).unwrap();
    let corners: usize = read.faces.iter().map(|face| face.numedges).sum();
    assert_eq!(words.len(), 1 + count * 3 + corners * 3);
    let places = &words[1 + count * 3..];
    let mut at = 0;
    let mut floors = 0;
    for face in &read.faces {
        for _ in 0..face.numedges {
            let [n, t, b] = [0, 1, 2].map(|i| table[usize::try_from(places[at + i]).unwrap()]);
            if normal_of(&read, face) == UP {
                assert_eq!((n, t, b), (UP.get(), [1.0, 0.0, 0.0], [0.0, -1.0, 0.0]));
                floors += 1;
            }
            at += 3;
        }
    }
    assert!(floors > 0);
}

// spec LIGHT-9.16: -threads caps the threads, 0 or less is the machine's own, and the light
// written is the same on one thread as on many.
#[test]
fn threads_cap_the_workers_and_change_nothing_written() {
    assert_eq!(super::Workers::new(3), super::Workers { most: 3 });
    let all = std::thread::available_parallelism().map_or(1, usize::from);
    assert_eq!(super::Workers::new(0).most, all);
    assert_eq!(super::Workers::new(-2).most, all);
    let bsp = room("", "wall", "", &light_at("128 128 64", ""));
    assert_eq!(lit_with(&bsp, "-threads 1 start.bsp").bsp, lit(&bsp).bsp);
}

// spec LIGHT-10.15: -visapprox auto culls by visibility when the BSP has some and by rays
// when it has none; vis culls by visibility only, rays by rays on any BSP, none by neither.
// spec LIGHT-10.16: with rays each light's box is found, with vis its leaf.
#[test]
fn visapprox_chooses_how_lights_are_culled() {
    let bsp = room("", "wall", "", &light_at("128 128 64", ""));
    let plain = Bsp::read(&bsp, BspLoader::FitzQuake).unwrap();
    let mut seen = plain.clone();
    let rows = [0xff_u8; 64];
    seen.visibility = &rows;
    let culling = |read: &Bsp<'_>, line: &str| {
        let args: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
        let (options, _) = LightOptions::parse(&args).unwrap();
        let mut lights = Lights::read(read.entity_lump, &options, RadFiles::default()).unwrap();
        let map = Map::new(
            read,
            lights.world.clone(),
            lights.map_dicts(),
            Vec::new(),
            &Given {
                switches: lights.shadow_switches(),
                leaves: &[],
                palette: None,
            },
        )
        .unwrap();
        let rays = Rays::new(map.casters());
        lights.set_up(&map, &rays, Jitter::Bsd);
        let lamp = &lights.lamps[0];
        (
            map.approx,
            map.visibility.is_some(),
            lamp.bounds.is_some(),
            lamp.leaf.is_some(),
        )
    };
    use super::options::VisApprox;
    assert_eq!(
        culling(&plain, "start.bsp"),
        (VisApprox::Rays, false, true, false)
    );
    assert_eq!(
        culling(&seen, "start.bsp"),
        (VisApprox::Vis, true, false, true)
    );
    assert_eq!(
        culling(&seen, "-visapprox rays start.bsp"),
        (VisApprox::Rays, false, true, false)
    );
    assert_eq!(
        culling(&plain, "-visapprox vis start.bsp"),
        (VisApprox::Vis, false, false, false)
    );
    for read in [&plain, &seen] {
        assert_eq!(
            culling(read, "-visapprox none start.bsp"),
            (VisApprox::None, false, false, false)
        );
    }
}

/// The room `bsp` lit with the command line `line`.
fn lit_with(bsp: &[u8], line: &str) -> Lighted {
    let args: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
    let (options, _) = LightOptions::parse(&args).unwrap();
    Light::default().with_options(options).run(bsp).unwrap()
}

// spec LIGHT-9.12: -gate is the brightness at or under which a light is not traced; -extra4
// takes sixteen samples a luxel and writes luxels the size the default does.
#[test]
fn gate_and_extra4_reach_the_lightmaps() {
    let bsp = room("", "wall", "", &light_at("128 128 64", ""));
    let plain = lit(&bsp);
    assert!(!floor(&plain.bsp).is_empty());
    let gated = lit_with(&bsp, "-gate 1000 start.bsp");
    assert!(
        floor(&gated.bsp).is_empty(),
        "no light is brighter than the gate"
    );
    let sixteen = lit_with(&bsp, "-extra4 start.bsp");
    assert_eq!(floor(&sixteen.bsp).len(), floor(&plain.bsp).len());
    assert_ne!(floor(&sixteen.bsp), floor(&plain.bsp));
    let id = Light::new(Sampling::Extra4)
        .with_dialect(Dialect::Id)
        .run(&bsp);
    assert_eq!(id.err(), Some(LightError::IdExtra4));
    assert_eq!(
        LightError::IdExtra4.to_string(),
        "id's light has no -extra4"
    );
}

// spec LIGHT-10.12: -nolights reads no light; -nolighting only those a style can switch.
#[test]
fn nolights_and_nolighting_leave_lights_out() {
    let plain = room("", "wall", "", &light_at("128 128 64", ""));
    assert!(floor(&lit_with(&plain, "-nolights start.bsp").bsp).is_empty());
    assert!(floor(&lit_with(&plain, "-nolighting start.bsp").bsp).is_empty());
    let named = room(
        "",
        "wall",
        "",
        &light_at("128 128 64", "\"targetname\" \"lamp\"\n"),
    );
    let switched = lit_with(&named, "-nolighting start.bsp");
    let read = Bsp::read(&switched.bsp, BspLoader::FitzQuake).unwrap();
    assert_eq!(read.faces[face_facing(&read, UP)].styles[0], 32);
}

// spec LIGHT-9.12: -lightmap_scale is written into the worldspawn as _lightmap_scale, which
// the lightmaps follow (LIGHT-12.9).
#[test]
fn lightmap_scale_is_forced_into_the_worldspawn() {
    let bsp = room("", "wall", "", &light_at("128 128 64", ""));
    let forced = lit_with(&bsp, "-lightmap_scale 8 start.bsp");
    let read = Bsp::read(&forced.bsp, BspLoader::FitzQuake).unwrap();
    let text = String::from_utf8_lossy(read.entity_lump);
    assert!(text.contains("\"_lightmap_scale\" \"8\""), "{text}");
    let plain = lit(&bsp);
    let lighting = |bytes: &[u8]| {
        Bsp::read(bytes, BspLoader::FitzQuake)
            .unwrap()
            .lighting
            .len()
    };
    assert!(
        lighting(&forced.bsp) > lighting(&plain.bsp) * 3,
        "a luxel of 8 texels is a quarter of one of 16"
    );
}

// spec LIGHT-9.12: a debug mode in the worldspawn after one on the command line stops light.
#[test]
fn a_second_debug_mode_from_the_map_stops_light() {
    let bsp = room("\"_dirtdebug\" \"1\"\n", "wall", "", "");
    let args = ["-phongdebug".to_owned(), "start.bsp".to_owned()];
    let (options, _) = LightOptions::parse(&args).unwrap();
    assert_eq!(
        Light::default().with_options(options).run(&bsp).err(),
        Some(LightError::Option(OptionError::TwoDebugModes))
    );
}

// spec LIGHT-16.6: a surface lights file's line is a template as the same keys in a .ent
// file are, before the map's own; with its keys unchecked its _anglescale stays -1, so it
// lights more than the same light as an entity; it is not written back, and -nolights does
// not reach it.
#[test]
fn a_rad_files_templates_light_their_faces() {
    let panel = cuboid([96, 96, 0], [160, 160, 8], "glow");
    let entity = room(
        "",
        "wall",
        &panel,
        &light_at(
            "0 0 0",
            "\"_surface\" \"GLOW\"\n\"_color\" \"1 1 1\"\n\"light\" \"150\"\n",
        ),
    );
    let bare = room("", "wall", &panel, "");
    let with = |options: LightOptions, rad: RadFiles<'_>| {
        Light::default()
            .with_options(options)
            .run_with(
                &bare,
                Extras {
                    rad,
                    ..Extras::default()
                },
            )
            .unwrap()
    };
    let from_file = |options: LightOptions, text: &[u8]| {
        with(
            options,
            RadFiles {
                map: Some(text),
                ..RadFiles::default()
            },
        )
    };
    let by_file = from_file(LightOptions::default(), b"GLOW 1 1 1 150\n");
    let as_entities = with(
        LightOptions::default(),
        RadFiles {
            named: Some(RadFile {
                name: "glow.ent",
                text: Some(b"{ \"_surface\" \"GLOW\" \"_color\" \"1 1 1\" \"light\" \"150\" }"),
            }),
            ..RadFiles::default()
        },
    );
    assert_eq!(
        lightmaps(&by_file.bsp, DOWN),
        lightmaps(&as_entities.bsp, DOWN)
    );
    let total = |lighted: &Lighted| -> u32 {
        lightmaps(&lighted.bsp, DOWN)
            .iter()
            .flatten()
            .map(|&luxel| u32::from(luxel))
            .sum()
    };
    assert!(total(&by_file) > total(&lit(&entity)));
    assert_eq!(total(&lit(&bare)), 0);
    let entities = |bsp: &[u8]| {
        Bsp::read(bsp, BspLoader::FitzQuake)
            .unwrap()
            .entity_lump
            .to_vec()
    };
    assert_eq!(entities(&by_file.bsp), entities(&lit(&bare).bsp));
    let args: Vec<String> = ["-nolights", "start.bsp"].map(str::to_owned).to_vec();
    let (nolights, _) = LightOptions::parse(&args).unwrap();
    let still = from_file(nolights, b"GLOW 1 1 1 150\n");
    assert_eq!(lightmaps(&still.bsp, DOWN), lightmaps(&by_file.bsp, DOWN));
    // The parts take the file's template first.
    let read = Bsp::read(&entity, BspLoader::FitzQuake).unwrap();
    let made = parts(
        &read,
        Extras {
            rad: RadFiles {
                lights: Some(b"trim 1 0 0 10"),
                ..RadFiles::default()
            },
            ..Extras::default()
        },
    );
    let textures: Vec<&[u8]> = made
        .lights
        .templates
        .iter()
        .map(|(_, texture)| texture.as_slice())
        .collect();
    assert_eq!(textures, [&b"trim"[..], b"GLOW"]);
}

// spec LIGHT-16.6: the named file is the first of -radlights' names and the worldspawn's
// _radlights; the id dialect has none.
#[test]
fn radlights_names_the_file_to_read() {
    let named = room("\"_radlights\" \"map.rad\"\n", "wall", "", "");
    assert_eq!(
        Light::default().radlights(&named).unwrap(),
        Some("map.rad".to_owned())
    );
    let bare = room("", "wall", "", "");
    assert_eq!(Light::default().radlights(&bare).unwrap(), None);
    let args: Vec<String> = ["-radlights", "a.ent", "start.bsp"]
        .map(str::to_owned)
        .to_vec();
    let (options, _) = LightOptions::parse(&args).unwrap();
    assert_eq!(
        Light::default()
            .with_options(options)
            .radlights(&named)
            .unwrap(),
        Some("a.ent".to_owned())
    );
    assert_eq!(
        Light::default()
            .with_dialect(Dialect::Id)
            .radlights(&named)
            .unwrap(),
        None
    );
    let unread = Light::default()
        .run_with(
            &bare,
            Extras {
                rad: RadFiles {
                    named: Some(RadFile {
                        name: "gone.rad",
                        text: None,
                    }),
                    ..RadFiles::default()
                },
                ..Extras::default()
            },
        )
        .unwrap();
    assert!(
        unread
            .warnings
            .contains(&LightWarning::RadlightsUnreadable {
                name: "gone.rad".to_owned()
            })
    );
}

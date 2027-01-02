// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the drawing of IQM and Half-Life models. The files are of
//! `docs/spec/vectors/fte-server/models/`, which `make.py` writes.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code: a failed unwrap or index is a failed test; the files are small"
)]

use std::fs;
use std::path::PathBuf;

use qs_mdl::animated::{Skin as ModelSkin, SkinFrame};

use super::*;
use crate::mesh::tests::palette;
use crate::picture::tests::solid;

/// Where the flags of `life.mdl`'s texture are after its name.
const FLAGS_AT: usize = 64;
const CHROME: i32 = 0x2;
const FULLBRIGHT: i32 = 0x4;
const MASKED: i32 = 0x40;
const ALPHA_SOLID: i32 = 0x800;
/// How far apart two numbers may be that are measured another way.
const CLOSE: f32 = 0.001;

fn file(name: &str) -> Vec<u8> {
    let folder =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/spec/vectors/fte-server/models");
    fs::read(folder.join(name)).unwrap()
}

fn model(name: &str, bytes: &[u8]) -> AnimatedModel {
    AnimatedModel::read(name, bytes, &|_| None).unwrap().model
}

fn nothing(_: &str) -> Option<Vec<u8>> {
    None
}

fn alias(change: impl FnOnce(&mut AliasModel)) -> AnimatedModel {
    let AnimatedModel::Alias(mut alias) = model("bones.iqm", &file("bones.iqm")) else {
        panic!("an IQM model is an alias model");
    };
    change(&mut alias);
    AnimatedModel::Alias(alias)
}

/// `bones.iqm`, its surface made the first choice of its set.
fn bones() -> AnimatedMesh {
    let model = alias(|model| model.surfaces[0].choice = 0);
    AnimatedMesh::new(model, &nothing, &palette())
}

/// `life.mdl` with the flags `flags` on its texture, whose first dot has the last colour.
fn life(flags: i32) -> AnimatedMesh {
    let mut bytes = file("life.mdl");
    let name = b"skin.bmp";
    let at = bytes.windows(name.len()).position(|part| part == name);
    let at = at.unwrap() + FLAGS_AT;
    bytes[at..at + 4].copy_from_slice(&flags.to_le_bytes());
    let mut model = model("life.mdl", &bytes);
    let AnimatedModel::HalfLife(life) = &mut model else {
        panic!("a Half-Life model");
    };
    life.textures[0].pixels[0] = CLEAR;
    AnimatedMesh::new(model, &nothing, &palette())
}

fn entity() -> AliasEntity {
    AliasEntity::new(Vec3::ZERO, [0.0; 3], 0, 0, 100.0)
}

const EYE: Vec3 = Vec3::new(0.0, 0.0, 100.0);

fn draw(mesh: &AnimatedMesh, entity: &AliasEntity, time: f32) -> (Vec<AliasVertex>, Vec<Run>) {
    let mut out = Vec::new();
    let runs = mesh.draw(entity, None, (time, EYE), &mut out);
    (out, runs)
}

fn is_near(a: Vec3, b: Vec3) -> bool {
    (a - b).length() < CLOSE
}

// spec FTEMDL-16.3: a model is drawn where its bones put it, turned and sized as an `.mdl` is
#[test]
fn a_model_is_where_its_bones_are() {
    let mesh = bones();
    let (out, runs) = draw(&mesh, &entity(), 0.0);
    assert_eq!(
        runs.iter().map(|run| run.vertices).sum::<usize>(),
        out.len()
    );
    assert!(!out.is_empty());
    let moved = AliasEntity {
        origin: Vec3::new(10.0, 20.0, 30.0),
        angles: [90.0, 0.0, 0.0],
        scale: 2.0,
        ..entity()
    };
    let (turned, _) = draw(&mesh, &moved, 0.0);
    for (still, turned) in out.iter().zip(&turned) {
        // A pitch of 90 turns the nose of an `.mdl` up.
        let [x, y, z] = still.position;
        let wanted = Vec3::new(10.0 - 2.0 * z, 20.0 + 2.0 * y, 30.0 + 2.0 * x);
        assert!(
            is_near(turned.position.into(), wanted),
            "{:?} {wanted:?}",
            turned.position
        );
    }
    // The blend of the entity is shown, and not its frame.
    let mut shown = Region::default();
    shown.blends[0] = Blend {
        animation: 0,
        time: 0.1,
        weight: 1.0,
    };
    let mut blended = Vec::new();
    mesh.draw(&entity(), Some(shown), (0.0, EYE), &mut blended);
    assert_eq!(blended, draw(&mesh, &entity(), 0.1).0);
    assert_ne!(blended, out);
}

// spec FTEMDL-16.3: the light is found by the highest vertex and the middle of the model
#[test]
fn a_model_has_a_top_and_a_middle() {
    let solid = model("solid.iqm", &file("solid.iqm"));
    let mesh = AnimatedMesh::new(solid, &nothing, &palette());
    assert_eq!((mesh.top(), mesh.middle()), (16.0, 8.0));
}

// spec FTEMDL-16.4: of a set of surfaces the first is drawn, and one for far away is not
#[test]
fn surfaces_that_are_drawn() {
    let count = |set, choice, nearest| {
        let model = alias(|model| {
            let surface = &mut model.surfaces[0];
            (surface.set, surface.choice) = (set, choice);
            surface.distances = [nearest, 0.0];
        });
        let mesh = AnimatedMesh::new(model, &nothing, &palette());
        draw(&mesh, &entity(), 0.0).1.len()
    };
    assert_eq!(count(None, 1, 0.0), 1);
    assert_eq!(count(Some(0), 0, 0.0), 1);
    assert_eq!(count(Some(0), 1, 0.0), 0);
    assert_eq!(count(None, 0, 64.0), 0);
}

// spec FTEMDL-16.5: the entity's skin is shown, the first without it, and the pictures of a skin
// follow each other
#[test]
fn skins_are_lists_of_pictures() {
    let skin = |names: &[&[u8]], speed| ModelSkin {
        name: Vec::new(),
        frames: names
            .iter()
            .map(|name| SkinFrame {
                shader: name.to_vec(),
                script: Vec::new(),
            })
            .collect(),
        speed,
    };
    let model = alias(|model| {
        model.surfaces[0].choice = 0;
        model.surfaces[0].skins = vec![skin(&[b"a"], 0.0), skin(&[b"b.tga", b"a", b"c"], 10.0)];
    });
    let read = |name: &str| match name {
        "a.tga" => Some(solid([2, 1], [1; 4])),
        "b.tga" => Some(solid([3, 1], [1; 4])),
        _ => None,
    };
    let mesh = AnimatedMesh::new(model, &read, &palette());
    let width = |skin, time| {
        let runs = draw(&mesh, &AliasEntity { skin, ..entity() }, time).1;
        mesh.images()[runs[0].image].width
    };
    assert_eq!([width(0, 0.0), width(0, 0.15)], [2, 2]);
    assert_eq!(width(7, 0.0), 2);
    assert_eq!(
        [
            width(1, 0.0),
            width(1, 0.15),
            width(1, 0.25),
            width(1, 0.35)
        ],
        [3, 2, 1, 3]
    );
    // spec FTEMDL-16.6: a picture is read once, and one that is missing is white
    assert_eq!(mesh.images().len(), 3);
    assert_eq!(mesh.images()[2].rgba, [255; 4]);
}

// spec FTEMDL-16.5: a surface without skins is not drawn
#[test]
fn a_surface_without_skins() {
    let model = alias(|model| {
        model.surfaces[0].choice = 0;
        model.surfaces[0].skins.clear();
    });
    let mesh = AnimatedMesh::new(model, &nothing, &palette());
    assert_eq!(draw(&mesh, &entity(), 0.0), (Vec::new(), Vec::new()));
}

// spec FTEMDL-16.7: a texture's flags say how it is drawn
#[test]
fn flags_of_a_half_life_texture() {
    let shown = |flags| {
        let mesh = life(flags);
        let (out, runs) = draw(&mesh, &entity(), 0.0);
        let alpha = mesh.images()[0].rgba[3];
        (runs[0].blend, out, alpha)
    };
    let (blend, plain, alpha) = shown(0);
    assert_eq!((blend, alpha), (SkinBlend::Entity, 255));
    let (blend, masked, alpha) = shown(MASKED);
    assert_eq!((blend, alpha), (SkinBlend::Masked, 0));
    assert_eq!(masked, plain);
    let (blend, _, alpha) = shown(ALPHA_SOLID);
    assert_eq!((blend, alpha), (SkinBlend::Masked, 255));
    let (blend, full, _) = shown(FULLBRIGHT);
    assert_eq!(blend, SkinBlend::Entity);
    let darkest = |vertices: &[AliasVertex]| {
        let shades = vertices.iter().flat_map(|vertex| vertex.shade);
        shades.fold(f32::MAX, f32::min)
    };
    assert_eq!(darkest(&full), 1.0);
    assert!(darkest(&plain) < 1.0);
    let (blend, chrome, _) = shown(CHROME);
    assert_eq!(blend, SkinBlend::Entity);
    assert_eq!(chrome[0].shade, plain[0].shade);
    assert_ne!(chrome[0].texture, plain[0].texture);
    // Chrome with holes is no reflection, and keeps its last colour.
    let (blend, both, alpha) = shown(CHROME | MASKED);
    assert_eq!((blend, alpha), (SkinBlend::Masked, 255));
    assert_eq!(both, plain);
    let (blend, all, _) = shown(CHROME | MASKED | FULLBRIGHT);
    assert_eq!(blend, SkinBlend::Entity);
    assert_eq!(all[0].texture, chrome[0].texture);
    assert_eq!(all[0].shade, [1.0; 3]);
}

// spec FTEMDL-16.7: a place on the picture is the file's number by the picture's size
#[test]
fn places_on_a_half_life_texture() {
    let (out, _) = draw(&life(0), &entity(), 0.0);
    let places = out.iter().flat_map(|vertex| vertex.texture);
    // The file's numbers are whole, and the picture is 8 by 8.
    assert!(places.clone().all(|place| (place * 8.0).fract() == 0.0));
    assert!(places.clone().all(|place| (0.0..=1.0).contains(&place)));
    assert!(places.clone().any(|place| place > 0.5));
}

// spec FTEMDL-16.8: a reflection is found from the eye, in the model's own space
#[test]
fn a_reflection_goes_with_the_eye() {
    let mesh = life(CHROME);
    let place = |entity: &AliasEntity, eye| {
        let mut out = Vec::new();
        mesh.draw(entity, None, (0.0, eye), &mut out);
        (Vec3::from(out[0].position), out[0].texture)
    };
    let (at, _) = place(&entity(), EYE);
    let normal = match &mesh.model {
        AnimatedModel::HalfLife(model) => {
            let bones = model.bones_shown(&FrameState::default(), &BoneMatrix::IDENTITY);
            let (vertex, bone) = model.meshes[0].vertices[model.meshes[0].triangles[0][0]];
            vertex.moved(&bones[bone]).normal
        }
        AnimatedModel::Alias(_) => panic!("a Half-Life model"),
    };
    // Seen straight down the normal, the reflection is the normal.
    let (_, straight) = place(&entity(), at + normal * 50.0);
    let wanted = [0.5 + normal.y() * 0.5, 0.5 - normal.z() * 0.5];
    for (seen, wanted) in straight.iter().zip(wanted) {
        assert!((seen - wanted).abs() < CLOSE, "{straight:?} {wanted:?}");
    }
    // The entity and the eye turned together show the same.
    let turned = AliasEntity {
        angles: [0.0, 90.0, 0.0],
        ..entity()
    };
    let eye = Vec3::new(30.0, -20.0, 40.0);
    let (_, before) = place(&entity(), eye);
    let (_, after) = place(&turned, Vec3::new(20.0, 30.0, 40.0));
    for (before, after) in before.iter().zip(after) {
        assert!((before - after).abs() < CLOSE, "{before:?} {after:?}");
    }
}

// spec FTEMDL-16.4: the first choice of each part of a Half-Life model is drawn
#[test]
fn the_first_choice_of_a_part_is_drawn() {
    let mut model = model("life.mdl", &file("life.mdl"));
    let AnimatedModel::HalfLife(life) = &mut model else {
        panic!("a Half-Life model");
    };
    life.meshes[0].choice = 1;
    let mesh = AnimatedMesh::new(model, &nothing, &palette());
    assert_eq!(draw(&mesh, &entity(), 0.0), (Vec::new(), Vec::new()));
}

// spec FTEMDL-16.3: a model with bones is measured as its first animation starts
#[test]
fn a_model_with_bones_is_measured_in_its_first_pose() {
    let mesh = bones();
    let (shown, _) = draw(&mesh, &entity(), 0.0);
    let heights = shown.iter().map(|vertex| vertex.position[2]);
    let top = heights.fold(f32::MIN, f32::max);
    assert!((mesh.top() - top).abs() < CLOSE, "{} {top}", mesh.top());
}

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

use qs_mdl::animated::{Blend as AnimationBlend, Skin as ModelSkin, SkinFrame};

use super::*;
use crate::alias::PlayerRows;
use crate::material::{AlphaTest, Blend, Dialect};
use crate::mesh::tests::palette;
use crate::picture::tests::solid;

/// Where the flags of `life.mdl`'s texture are after its name.
const FLAGS_AT: usize = 64;
const CHROME: i32 = 0x2;
const FULLBRIGHT: i32 = 0x4;
const MASKED: i32 = 0x40;
const ADDITIVE: i32 = 0x20;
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

/// `model` with the scripts `scripts` and the files that `read` gives, and its images.
fn mesh_with(
    model: AnimatedModel,
    scripts: &MaterialFiles,
    read: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> (AnimatedMesh, Vec<SkinImage>) {
    let palette = palette();
    let files = ImageFiles {
        read,
        rank: &|name| read(name).map(|_| 0),
        palette: &palette,
    };
    AnimatedMesh::new("models/a.iqm", model, scripts, files)
}

fn mesh_of(model: AnimatedModel) -> AnimatedMesh {
    mesh_with(model, &MaterialFiles::default(), &nothing).0
}

/// `bones.iqm`, its surface made the first choice of its set.
fn bones() -> AnimatedMesh {
    let model = alias(|model| model.surfaces[0].choice = 0);
    mesh_of(model)
}

/// `life.mdl` with the flags `flags` on its texture, whose first dot has the last colour, and its
/// images.
fn life(flags: i32) -> (AnimatedMesh, Vec<SkinImage>) {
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
    mesh_with(model, &MaterialFiles::default(), &nothing)
}

fn entity() -> AliasEntity {
    AliasEntity::new(Vec3::ZERO, [0.0; 3], 0, 0, 100.0)
}

/// An eye that looks straight down.
const fn eye(origin: Vec3) -> Eye {
    Eye {
        origin,
        forward: Vec3::new(0.0, 0.0, -1.0),
        right: Vec3::new(0.0, -1.0, 0.0),
        up: Vec3::new(1.0, 0.0, 0.0),
    }
}

const EYE: Eye = eye(Vec3::new(0.0, 0.0, 100.0));

fn draw(mesh: &AnimatedMesh, entity: &AliasEntity, time: f32) -> (Vec<AliasVertex>, Vec<Run>) {
    let mut out = Vec::new();
    let runs = mesh.draw(entity, None, (time, &EYE), &palette(), &mut out);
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
    let mut shown = Animation::default();
    shown.regular.blends[0] = AnimationBlend {
        animation: 0,
        time: 0.1,
        weight: 1.0,
    };
    let mut blended = Vec::new();
    mesh.draw(
        &entity(),
        Some(&shown),
        (0.0, &EYE),
        &palette(),
        &mut blended,
    );
    assert_eq!(blended, draw(&mesh, &entity(), 0.1).0);
    assert_ne!(blended, out);
}

// spec FTEMDL-16.3: the light is found by the highest vertex and the middle of the model
#[test]
fn a_model_has_a_top_and_a_middle() {
    let solid = model("solid.iqm", &file("solid.iqm"));
    let mesh = mesh_of(solid);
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
        let mesh = mesh_of(model);
        draw(&mesh, &entity(), 0.0).1.len()
    };
    assert_eq!(count(None, 1, 0.0), 1);
    assert_eq!(count(Some(0), 0, 0.0), 1);
    assert_eq!(count(Some(0), 1, 0.0), 0);
    assert_eq!(count(None, 0, 64.0), 0);
}

// spec FTEMDL-16.6: a skin is the material that the file names
// spec FTEMDL-16.5: the entity's skin is shown, the first without it, and the pictures of a skin
// follow each other; one that is not there is a checker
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
        "models/a.tga" => Some(solid([2, 1], [1; 4])),
        "textures/models/b.tga" => Some(solid([3, 1], [1; 4])),
        _ => None,
    };
    let (mesh, images) = mesh_with(model, &MaterialFiles::default(), &read);
    let width = |skin, time| {
        let runs = draw(&mesh, &AliasEntity { skin, ..entity() }, time).1;
        images[runs[0].image].image.width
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
        [3, 2, 32, 3]
    );
    // spec FTEMAT-7.1: an image is read once for each material that is drawn with it
    assert_eq!(images.len(), 3);
}

// spec FTEMDL-16.5: a surface without skins is not drawn
#[test]
fn a_surface_without_skins() {
    let model = alias(|model| {
        model.surfaces[0].choice = 0;
        model.surfaces[0].skins.clear();
    });
    let mesh = mesh_of(model);
    assert_eq!(draw(&mesh, &entity(), 0.0), (Vec::new(), Vec::new()));
}

// spec FTEMDL-16.7: a texture's flags say how it is drawn
#[test]
fn flags_of_a_half_life_texture() {
    let shown = |flags| {
        let (mesh, images) = life(flags);
        let (out, runs) = draw(&mesh, &entity(), 0.0);
        assert_eq!(runs.len(), 1);
        let alpha = images[runs[0].image].image.rgba[3];
        (runs[0].state.test, out, alpha)
    };
    let (test, plain, alpha) = shown(0);
    assert_eq!((test, alpha), (AlphaTest::All, 255));
    let (test, masked, alpha) = shown(MASKED);
    assert_eq!((test, alpha), (AlphaTest::From128, 0));
    assert_eq!(masked, plain);
    let (test, _, alpha) = shown(ALPHA_SOLID);
    assert_eq!((test, alpha), (AlphaTest::From128, 255));
    let (test, full, _) = shown(FULLBRIGHT);
    assert_eq!(test, AlphaTest::All);
    let darkest = |vertices: &[AliasVertex]| {
        let shades = vertices.iter().flat_map(|vertex| vertex.shade);
        shades.fold(f32::MAX, f32::min)
    };
    assert_eq!(darkest(&full), 1.0);
    assert!(darkest(&plain) < 1.0);
    let (test, chrome, _) = shown(CHROME);
    assert_eq!(test, AlphaTest::All);
    assert_eq!(chrome[0].shade, plain[0].shade);
    assert_ne!(chrome[0].texture, plain[0].texture);
    // Chrome with holes is no reflection, and keeps its last colour.
    let (test, both, alpha) = shown(CHROME | MASKED);
    assert_eq!((test, alpha), (AlphaTest::From128, 255));
    assert_eq!(both, plain);
    let (test, all, _) = shown(CHROME | MASKED | FULLBRIGHT);
    assert_eq!(test, AlphaTest::All);
    assert_eq!(all[0].texture, chrome[0].texture);
    assert_eq!(all[0].shade, [1.0; 3]);
    // Any other flag has a material of its own, which is the image in the light.
    let (test, other, _) = shown(ADDITIVE);
    assert_eq!((test, other), (AlphaTest::All, plain));
}

// spec FTEMDL-16.7: a game has its own materials for the flags
#[test]
fn a_game_draws_a_half_life_texture_its_own_way() {
    let mut scripts = MaterialFiles::default();
    let script = b"common/hlmodel { { map $diffuse\nblendfunc add\n } }";
    scripts.add(script.to_vec(), Dialect::Quake3);
    let model = model("life.mdl", &file("life.mdl"));
    let (mesh, _) = mesh_with(model, &scripts, &nothing);
    let (_, runs) = draw(&mesh, &entity(), 0.0);
    assert_eq!(runs[0].state.blend, Some(Blend::ADD));
    assert_eq!(runs[0].sort, Sort::Additive);
}

// spec FTEMAT-8.5: the player's colours are on the texels of `DM_Base` that are of their rows
#[test]
fn a_half_life_player_wears_its_colors() {
    let mut model = model("life.mdl", &file("life.mdl"));
    let AnimatedModel::HalfLife(life) = &mut model else {
        panic!("a Half-Life model");
    };
    life.textures[0].name = b"dm_base.bmp".to_vec();
    life.textures[0].pixels[..8].copy_from_slice(&[159, 160, 191, 192, 223, 224, 0, 255]);
    let own = [159, 224].map(|index| life.textures[0].color(index));
    let (mesh, images) = mesh_with(model, &MaterialFiles::default(), &nothing);
    let worn = AliasEntity {
        rows: PlayerRows::of(0x4d),
        ..entity()
    };
    let (out, runs) = draw(&mesh, &worn, 0.0);
    assert_eq!(runs.len(), 3);
    let texels = |run: usize| {
        let bytes = images[runs[run].image].image.rgba.as_chunks::<4>().0;
        bytes[..6].to_vec()
    };
    const BLACK: [u8; 4] = [0, 0, 0, 255];
    let gray = |bright| [bright, bright, bright, 255];
    assert_eq!(texels(0), [own[0], BLACK, BLACK, BLACK, BLACK, own[1]]);
    // The trousers, then the shirt.
    let trousers = [BLACK, BLACK, BLACK, gray(248), gray(0), BLACK];
    assert_eq!(texels(1), trousers);
    let shirt = [BLACK, gray(248), gray(0), BLACK, BLACK, BLACK];
    assert_eq!(texels(2), shirt);
    let wanted = worn.rows.colors(&palette());
    let shade = |run: usize| out[runs[..run].iter().map(|run| run.vertices).sum::<usize>()].shade;
    assert_eq!([shade(2), shade(1)], wanted);
    assert_ne!(wanted[0], wanted[1]);
}

// spec FTEMAT-8.6: an entity that is seen through has each of its passes seen through
#[test]
fn a_translucent_model_is_blended() {
    let (_, runs) = draw(&bones(), &entity(), 0.0);
    assert_eq!((runs[0].state.blend, runs[0].sort), (None, Sort::Opaque));
    let clear = AliasEntity {
        alpha: 0.5,
        ..entity()
    };
    let (out, runs) = draw(&bones(), &clear, 0.0);
    assert_eq!(runs[0].state.blend, Some(Blend::ALPHA));
    assert_eq!(runs[0].sort, Sort::Blend);
    let alphas: Vec<f32> = out.iter().map(|vertex| vertex.alpha).collect();
    assert_eq!(alphas, vec![0.5; out.len()]);
}

// spec FTEMDL-16.7: a place on the picture is the file's number by the picture's size
#[test]
fn places_on_a_half_life_texture() {
    let (out, _) = draw(&life(0).0, &entity(), 0.0);
    let places = out.iter().flat_map(|vertex| vertex.texture);
    // The file's numbers are whole, and the picture is 8 by 8.
    assert!(places.clone().all(|place| (place * 8.0).fract() == 0.0));
    assert!(places.clone().all(|place| (0.0..=1.0).contains(&place)));
    assert!(places.clone().any(|place| place > 0.5));
}

// spec FTEMDL-16.8: a reflection is found from the eye, in the model's own space
#[test]
fn a_reflection_goes_with_the_eye() {
    let (mesh, _) = life(CHROME);
    let place = |entity: &AliasEntity, at| {
        let mut out = Vec::new();
        mesh.draw(entity, None, (0.0, &eye(at)), &palette(), &mut out);
        (Vec3::from(out[0].position), out[0].texture)
    };
    let (at, _) = place(&entity(), EYE.origin);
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
    let (_, before) = place(&entity(), Vec3::new(30.0, -20.0, 40.0));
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
    let mesh = mesh_of(model);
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

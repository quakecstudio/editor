// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/com_mesh.c, Mod_LoadZymoticModel

//! Zymotic's models (FTEMDL-9), whose numbers have their highest byte first.

use qs_units::{Bounds, Vec3};

use super::messages::ModelError;
use super::reading::{Loader, bytes_at, record};
use super::{
    AliasModel, Animation, Bone, BoneMatrix, BoneSpace, Pose, Pull, Repeats, Skeleton, Skin,
    Surface, Vertex, Vertices,
};

/// Where the header is after `id`.
const TYPE_AT: usize = 12;
/// The only kind that is read: bones with poses.
const POSES: i32 = 1;
/// `ZYMSCENEFLAG_NOLOOP`.
const NO_LOOP: i32 = 1;
/// The sizes of a `zymvertex_t`, a `zymbone_t`, a `zymscene_t` and an `int`.
const PULL: usize = 16;
const BONE: usize = 40;
const SCENE: usize = 76;
const WORD: usize = 4;
/// `char name[32]`.
const NAME: usize = 32;
/// `mins`, `maxs` and `radius` of a scene.
const SCENE_BOX: usize = 28;
/// Pictures in a second of a skin.
const SKIN_SPEED: f32 = 10.0;

/// `zymlump_t`: a part of the file.
#[derive(Clone, Copy)]
struct Lump {
    start: usize,
    length: usize,
}

impl Loader<'_> {
    pub(super) fn read_zymotic(&mut self, bytes: &[u8]) -> Result<AliasModel, ModelError> {
        let mut file = bytes_at(bytes, TYPE_AT);
        if file.big_int()? != POSES {
            return Err(ModelError::plain(
                "Mod_LoadZymoticModel: {}, only type 1 is supported",
            ));
        }
        let _size = file.big_int()?;
        let bounds = Bounds::new(file.big_vector()?, file.big_vector()?);
        let _radius = file.big_float()?;
        let (vertices, _triangles) = (file.big_size()?, file.big_size()?);
        let (surfaces, bones, scenes) = (file.big_size()?, file.big_size()?, file.big_size()?);
        if vertices == 0 {
            return Err(ModelError::plain("Mod_LoadZymoticModel: {}, no vertexes"));
        }
        if surfaces == 0 {
            return Err(ModelError::plain("Mod_LoadZymoticModel: {}, no surfaces"));
        }
        let mut lump = || {
            Ok(Lump {
                start: file.big_size()?,
                length: file.big_size()?,
            })
        };
        let (scenes_at, poses_at, bones_at) = (lump()?, lump()?, lump()?);
        let (counts_at, pulls_at, texture_at) = (lump()?, lump()?, lump()?);
        let (triangles_at, names_at) = (lump()?, lump()?);

        let mut model = AliasModel {
            skeleton: read_bones(bytes, bones_at, bones)?,
            poses: read_poses(bytes, poses_at, bones)?,
            animations: Vec::new(),
            bounds,
            ..AliasModel::default()
        };
        model.animations = read_scenes(bytes, scenes_at, scenes, model.poses.len())?;
        let (count, pulls) = read_pulls(bytes, counts_at, pulls_at, vertices)?;
        let base = model.first_pose();
        model.skeleton.set_base(&base);
        let vertices = Vertices::on_bones(&base, count, pulls);
        let texture_places = (0..texture_at.length.div_euclid(2 * WORD))
            .map(|n| {
                let mut file = bytes_at(bytes, record(texture_at.start, n, 2 * WORD));
                Ok([file.big_float()?, 1.0 - file.big_float()?])
            })
            .collect::<Result<Vec<_>, _>>()?;

        let mut triangles = bytes_at(bytes, triangles_at.start);
        for index in 0..surfaces {
            let name = bytes_at(bytes, record(names_at.start, index, NAME)).name(NAME)?;
            let mut surface = Surface {
                vertices: vertices.clone(),
                texture_places: texture_places.clone(),
                skins: vec![Skin::of_shader(&name, SKIN_SPEED)],
                ..Surface::new(&name, index)
            };
            for _ in 0..triangles.big_size()? {
                let [a, b, c] = [
                    triangles.big_size()?,
                    triangles.big_size()?,
                    triangles.big_size()?,
                ];
                surface.triangles.push([c, b, a]);
            }
            model.surfaces.push(surface);
        }
        if triangles.pos() != triangles_at.start.saturating_add(triangles_at.length) {
            return Err(ModelError::error("{}, render list appears corrupt."));
        }
        Surface::smooth(&mut model.surfaces);
        model.flags = self.replaced_flags();
        self.read_events(&mut model);
        Ok(model)
    }
}

fn read_bones(bytes: &[u8], lump: Lump, count: usize) -> Result<Skeleton, ModelError> {
    let bones = (0..count).map(|n| {
        let mut file = bytes_at(bytes, record(lump.start, n, BONE));
        let name = file.name(NAME)?;
        let _flags = file.big_int()?;
        Ok(Bone::new(&name, file.big_int()?, n))
    });
    bones.collect::<Result<_, _>>().map(Skeleton)
}

/// The poses, each of twelve numbers for every bone.
fn read_poses(bytes: &[u8], lump: Lump, bones: usize) -> Result<Vec<Pose>, ModelError> {
    let size = bones.saturating_mul(BoneMatrix::LENGTH * WORD);
    let mut file = bytes_at(bytes, lump.start);
    (0..lump.length.checked_div(size).unwrap_or_default())
        .map(|_| (0..bones).map(|_| file.big_matrix()).collect())
        .collect()
}

fn read_scenes(
    bytes: &[u8],
    lump: Lump,
    count: usize,
    poses: usize,
) -> Result<Vec<Animation>, ModelError> {
    let scenes = (0..count).map(|n| {
        let mut file = bytes_at(bytes, record(lump.start, n, SCENE));
        let name = file.name(NAME)?;
        file.take(SCENE_BOX)?;
        let rate = file.big_float()?;
        let flags = file.big_int()?;
        let (start, length) = (file.big_size()?, file.big_size()?);
        Ok(Animation {
            name,
            space: BoneSpace::Relative,
            poses: super::poses(start, length, poses),
            repeats: Repeats::from(flags & NO_LOOP == 0),
            rate,
            ..Animation::default()
        })
    });
    let scenes = scenes.collect::<Result<Vec<_>, ModelError>>()?;
    if count.checked_mul(SCENE) == Some(lump.length) {
        Ok(scenes)
    } else {
        Err(ModelError::error("{}, scene list appears corrupt."))
    }
}

/// What pulls each vertex: as many bones as the vertex's count says, each as strong. With it, how
/// many vertices there are up to the last that is pulled.
fn read_pulls(
    bytes: &[u8],
    counts: Lump,
    pulls: Lump,
    vertices: usize,
) -> Result<(usize, Vec<Pull>), ModelError> {
    let all = pulls.length.div_euclid(PULL);
    let mut file = bytes_at(bytes, pulls.start);
    let mut found = Vec::new();
    let mut last = 0;
    for vertex in 0..vertices {
        if found.len() == all {
            break;
        }
        last = vertex;
        let count = bytes_at(bytes, record(counts.start, vertex, WORD)).big_int()?;
        let weight = 1.0 / super::int_as_float(count);
        for _ in 0..usize::try_from(count).unwrap_or_default() {
            if found.len() == all {
                break;
            }
            let bone = file.big_size()?;
            found.push(Pull {
                vertex,
                bone,
                vertex_from_bone: Vertex {
                    place: file.big_vector()? * weight,
                    normal: Vec3::default(),
                },
                weight,
            });
        }
    }
    if found.len() == all {
        Ok((last.saturating_add(1), found))
    } else {
        Err(ModelError::plain(
            "Mod_LoadZymoticModel: {}, too many transformations",
        ))
    }
}

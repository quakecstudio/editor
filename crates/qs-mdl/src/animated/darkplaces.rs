// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/com_mesh.c, Mod_LoadDarkPlacesModel

//! DarkPlaces' models (FTEMDL-9), whose numbers have their highest byte first.

use qs_units::Bounds;

use super::messages::ModelError;
use super::reading::{Loader, bytes_at, record};
use super::{AliasModel, Animation, Bone, Pose, Pull, Skeleton, Skin, Surface, Vertex, Vertices};

/// Where the header is after `id`.
const TYPE_AT: usize = 16;
/// The only kind that is read: bones told from their parents.
const RELATIVE_POSES: i32 = 2;
/// The sizes of a `dpmbone_t`, a `dpmmesh_t`, a `dpmframe_t`, and of the numbers of a place on a
/// picture and of a triangle.
const BONE: usize = 40;
const MESH: usize = 56;
const FRAME: usize = 68;
const TEXTURE_PLACE: usize = 8;
const TRIANGLE: usize = 12;
/// `char name[32]`.
const NAME: usize = 32;
/// `mins`, `maxs`, `yawradius` and `allradius` of a frame.
const FRAME_BOX: usize = 32;
/// Poses in a second of a frame, and pictures in a second of a skin.
const RATE: f32 = 10.0;

impl Loader<'_> {
    pub(super) fn read_darkplaces(&mut self, bytes: &[u8]) -> Result<AliasModel, ModelError> {
        let mut file = bytes_at(bytes, TYPE_AT);
        if file.big_int()? != RELATIVE_POSES {
            return Err(ModelError::error(
                "Mod_LoadDarkPlacesModel: {}, only type 2 is supported",
            ));
        }
        let _size = file.big_int()?;
        let bounds = Bounds::new(file.big_vector()?, file.big_vector()?);
        let (_yaw_radius, _radius) = (file.big_float()?, file.big_float()?);
        let (bones, meshes, frames) = (file.big_size()?, file.big_size()?, file.big_size()?);
        for (count, missing) in [
            (bones, "Mod_LoadDarkPlacesModel: {}, no bones"),
            (frames, "Mod_LoadDarkPlacesModel: {}, no frames"),
            (meshes, "Mod_LoadDarkPlacesModel: {}, no surfaces"),
        ] {
            if count == 0 {
                return Err(ModelError::error(missing));
            }
        }
        let (bones_at, meshes_at, frames_at) =
            (file.big_size()?, file.big_size()?, file.big_size()?);

        let mut model = AliasModel {
            skeleton: read_bones(bytes, bones_at, bones)?,
            bounds,
            ..AliasModel::default()
        };
        for n in 0..frames {
            let (name, pose) = read_frame(bytes, record(frames_at, n, FRAME), bones)?;
            model.poses.push(pose);
            model.animations.push(Animation {
                name,
                poses: vec![n],
                rate: RATE,
                ..Animation::default()
            });
        }
        let groups = self.framegroups().groups;
        if !groups.is_empty() {
            model.animations.clear();
        }
        for group in groups {
            if group.is_listed() {
                self.warn("Mod_LoadDarkPlacesModel({}): No support for explicit pose lists");
            }
            let poses = group.run_within(frames).collect();
            model.animations.push(group.into_animation(poses));
        }
        let base = model.first_pose();
        model.skeleton.set_base(&base);
        for index in 0..meshes {
            let mesh =
                Surface::read_darkplaces(bytes, record(meshes_at, index, MESH), index, &base)?;
            model.surfaces.push(mesh);
        }
        model.flags = self.replaced_flags();
        self.read_events(&mut model);
        Ok(model)
    }
}

fn read_bones(bytes: &[u8], at: usize, count: usize) -> Result<Skeleton, ModelError> {
    let mut bones = Vec::new();
    for n in 0..count {
        let mut file = bytes_at(bytes, record(at, n, BONE));
        let name = file.name(NAME)?;
        let parent = file.big_int()?;
        let bone = Bone::new(&name, parent, n);
        if parent != -1 && bone.parent.is_none() {
            return Err(ModelError::error(
                "Mod_LoadDarkPlacesModel: bad bone index in {}",
            ));
        }
        bones.push(bone);
    }
    Ok(Skeleton(bones))
}

fn read_frame(bytes: &[u8], at: usize, bones: usize) -> Result<(Vec<u8>, Pose), ModelError> {
    let mut file = bytes_at(bytes, at);
    let name = file.name(NAME)?;
    file.take(FRAME_BOX)?;
    let mut file = bytes_at(bytes, file.big_size()?);
    let pose = (0..bones).map(|_| file.big_matrix());
    Ok((name, pose.collect::<Result<_, _>>()?))
}

impl Surface {
    fn read_darkplaces(
        bytes: &[u8],
        at: usize,
        index: usize,
        base: &Pose,
    ) -> Result<Self, ModelError> {
        let mut file = bytes_at(bytes, at);
        let name = file.name(NAME)?;
        let (vertices, triangles) = (file.big_size()?, file.big_size()?);
        let (vertices_at, texture_at) = (file.big_size()?, file.big_size()?);
        let triangles_at = file.big_size()?;
        let mut surface = Self::new(&name, index);
        for n in 0..triangles {
            let mut file = bytes_at(bytes, record(triangles_at, n, TRIANGLE));
            let [a, b, c] = [file.big_size()?, file.big_size()?, file.big_size()?];
            surface.triangles.push([c, b, a]);
        }
        for n in 0..vertices {
            let mut file = bytes_at(bytes, record(texture_at, n, TEXTURE_PLACE));
            let place = [file.big_float()?, file.big_float()?];
            surface.texture_places.push(place);
        }
        let mut pulls = Vec::new();
        let mut file = bytes_at(bytes, vertices_at);
        for vertex in 0..vertices {
            for _ in 0..file.big_size()? {
                let place = file.big_vector()?;
                let weight = file.big_float()?;
                let normal = file.big_vector()?;
                pulls.push(Pull {
                    vertex,
                    bone: file.big_size()?,
                    vertex_from_bone: Vertex { place, normal },
                    weight,
                });
            }
        }
        surface.vertices = Vertices::on_bones(base, vertices, pulls);
        let mut skin = Skin::of_shader(&name, RATE);
        skin.name = name;
        surface.skins.push(skin);
        Ok(surface)
    }
}

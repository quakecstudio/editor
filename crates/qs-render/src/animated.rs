// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2001 James 'Ender' Brown [ender@quakesrc.org]
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_hlmdl.c, Mod_LoadHLModel, R_HalfLife_GenerateBatches, R_HL_BuildFrame
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_alias.c, R_GAlias_GenerateBatches, GL_ChooseSkin
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_backend.c, tcgen_environment

//! IQM and Half-Life models, drawn where their bones put them (FTEMDL-16). They are lit as the
//! look lights an alias model.

use qs_mdl::animated::{
    AliasModel, AnimatedModel, Blend, BoneMatrix, FrameState, HalfLifeMesh, HalfLifeModel,
    HalfLifeTexture, Region, TextureFlags, Vertex,
};
use qs_units::Vec3;

use crate::alias::{
    AliasEntity, AliasVertex, Shading, normal_dot, rotate_for_entity, shade_vector, uhexen2_middle,
    whole,
};
use crate::hexen2::SkinBlend;
use crate::mesh::{HALF, Image, Palette};
use crate::{AXES, CHANNEL_MAX, RGBA_BYTES};

/// The palette index that a `HLMDLFL_MASKED` texture does not show.
const CLEAR: u8 = 255;
/// The bytes of a colour in a texture's palette.
const RGB_BYTES: usize = 3;

/// What a surface shows with one skin: its pictures, by their places in the model's images.
#[derive(Clone, Debug, PartialEq)]
struct Skin {
    pictures: Vec<usize>,
    /// Pictures in a second.
    speed: f32,
}

/// Where the texture is on a surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wrap {
    /// Where the file says.
    Placed,
    /// `tcgen environment`: as if the surface reflected it.
    Reflected,
}

/// How a surface is lit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lit {
    /// By the light where the entity is.
    Entity,
    /// Not at all: in its own colours.
    Full,
}

/// How a picture is put on a surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Finish {
    wrap: Wrap,
    lit: Lit,
    blend: SkinBlend,
}

impl Finish {
    /// That of a texture with no flags, and of every surface of an IQM model.
    const PLAIN: Self = Self {
        wrap: Wrap::Placed,
        lit: Lit::Entity,
        blend: SkinBlend::Entity,
    };
}

impl From<TextureFlags> for Finish {
    fn from(flags: TextureFlags) -> Self {
        let is_full = flags.has(TextureFlags::FULLBRIGHT);
        let is_chrome = flags.has(TextureFlags::CHROME);
        let has_holes = flags.has(TextureFlags::MASKED) || flags.has(TextureFlags::ALPHA_SOLID);
        let is_masked = has_holes && !is_full;
        Self {
            wrap: if is_chrome && !is_masked {
                Wrap::Reflected
            } else {
                Wrap::Placed
            },
            lit: if is_full { Lit::Full } else { Lit::Entity },
            blend: if is_masked {
                SkinBlend::Masked
            } else {
                SkinBlend::Entity
            },
        }
    }
}

/// A surface of the model that is drawn, by its place in the model.
#[derive(Clone, Debug, PartialEq)]
struct Part {
    surface: usize,
    /// What it shows with each skin. Without any it is not drawn.
    skins: Vec<(Skin, Finish)>,
    texture_places: Vec<[f32; 2]>,
}

/// The triangles of a surface and how they are drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Run {
    /// How many vertices.
    pub vertices: usize,
    /// The picture, one of [`AnimatedMesh::images`].
    pub image: usize,
    pub blend: SkinBlend,
}

/// One animation alone, `time` seconds after its start.
fn still(animation: i32, time: f32) -> Region {
    let mut still = Region::default();
    let [first, ..] = &mut still.blends;
    *first = Blend {
        animation,
        time,
        weight: 1.0,
    };
    still
}

/// An IQM or a Half-Life model ready to draw.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AnimatedMesh {
    model: AnimatedModel,
    parts: Vec<Part>,
    images: Vec<Image>,
    /// The highest of its vertices as its first animation starts (REND-13.21).
    top: f32,
    /// The middle of them, as uHexen2 takes an alias model's (H2-28.6).
    middle: f32,
}

impl AnimatedMesh {
    /// Finds the pictures of `model` through `read`.
    #[must_use]
    pub(crate) fn new(
        model: AnimatedModel,
        read: &dyn Fn(&str) -> Option<Vec<u8>>,
        palette: &Palette,
    ) -> Self {
        let mut images = Images {
            found: Vec::new(),
            names: Vec::new(),
        };
        let parts = match &model {
            AnimatedModel::Alias(alias) => images.alias_parts(alias, read, palette),
            AnimatedModel::HalfLife(model) => images.half_life_parts(model),
        };
        let mut mesh = Self {
            model,
            parts,
            images: images.found,
            top: 0.0,
            middle: 0.0,
        };
        let still = FrameState {
            regular: still(0, 0.0),
            ..FrameState::default()
        };
        let heights: Vec<f32> = mesh
            .parts
            .iter()
            .filter_map(|part| mesh.surface(part.surface, &still))
            .flat_map(|(_, vertices)| vertices.into_iter().map(|vertex| vertex.place.z()))
            .collect();
        mesh.top = heights.iter().copied().fold(f32::MIN, f32::max);
        mesh.middle = uhexen2_middle(heights.into_iter());
        mesh
    }

    /// Its pictures, each a texture to upload as an alias model's skin is.
    #[must_use]
    pub(crate) fn images(&self) -> &[Image] {
        &self.images
    }

    /// The highest of its vertices (REND-13.21).
    #[must_use]
    pub(crate) const fn top(&self) -> f32 {
        self.top
    }

    /// The middle of its vertices, where uHexen2 finds its light (H2-28.6).
    #[must_use]
    pub(crate) const fn middle(&self) -> f32 {
        self.middle
    }

    /// The triangles of a surface and its vertices, where an entity shows them.
    fn surface(
        &self,
        index: usize,
        state: &FrameState<'_>,
    ) -> Option<(&[[usize; AXES]], Vec<Vertex>)> {
        match &self.model {
            AnimatedModel::Alias(model) => {
                let surface = model.surfaces.get(index)?;
                let vertices = model.vertices_shown(surface, Some(state))?;
                Some((&surface.triangles, vertices))
            }
            AnimatedModel::HalfLife(model) => {
                let mesh: &HalfLifeMesh = model.meshes.get(index)?;
                let bones = model.bones_shown(state, &BoneMatrix::IDENTITY);
                let vertices = mesh.vertices.iter().map(|(vertex, bone)| {
                    vertex.moved(&bones.get(*bone).copied().unwrap_or_default())
                });
                Some((&mesh.triangles, vertices.collect()))
            }
        }
    }

    /// Adds the triangles of `entity` at `time` seconds to `out`, seen from `eye`, and returns how
    /// each surface's are drawn (FTEMDL-16). `shown` is what the entity blends, its `frame` at
    /// `time` without it.
    pub(crate) fn draw(
        &self,
        entity: &AliasEntity,
        shown: Option<Region>,
        (time, eye): (f32, Vec3),
        out: &mut Vec<AliasVertex>,
    ) -> Vec<Run> {
        let state = FrameState {
            regular: shown.unwrap_or_else(|| still(i32::try_from(entity.frame).unwrap_or(0), time)),
            ..FrameState::default()
        };
        let light = shade_vector(entity.angles[1]);
        let [pitch, yaw, roll] = entity.angles;
        let turn = [-pitch, yaw, roll];
        let turned = |direction: Vec3| rotate_for_entity(Vec3::ZERO, turn, direction);
        let (left, up) = (
            turned(Vec3::new(0.0, 1.0, 0.0)),
            turned(Vec3::new(0.0, 0.0, 1.0)),
        );
        let mut runs = Vec::new();
        for part in &self.parts {
            let skin = part.skins.get(entity.skin).or_else(|| part.skins.first());
            let Some((skin, finish)) = skin else {
                continue;
            };
            let Some((triangles, vertices)) = self.surface(part.surface, &state) else {
                continue;
            };
            let start = out.len();
            out.extend(triangles.iter().flatten().filter_map(|corner| {
                let vertex = vertices.get(*corner)?;
                let place = rotate_for_entity(entity.origin, turn, vertex.place * entity.scale);
                let texture = match finish.wrap {
                    Wrap::Placed => part.texture_places.get(*corner).copied()?,
                    Wrap::Reflected => {
                        let normal = turned(vertex.normal);
                        let (viewer, _) = (eye - place).normalize();
                        let reflected = normal * (2.0 * normal.dot(viewer)) - viewer;
                        [
                            HALF + HALF * reflected.dot(left),
                            HALF - HALF * reflected.dot(up),
                        ]
                    }
                };
                let shade = match finish.lit {
                    Lit::Entity => {
                        let dot = normal_dot(vertex.normal, light);
                        entity.light.shade(Shading::Lit, dot, entity.tint)
                    }
                    Lit::Full => [1.0; AXES],
                };
                Some(AliasVertex {
                    position: place.get(),
                    texture,
                    shade,
                    alpha: entity.alpha,
                })
            }));
            let picture = whole(f64::from(time * skin.speed));
            let picture = picture.checked_rem(skin.pictures.len()).unwrap_or(0);
            runs.push(Run {
                vertices: out.len().saturating_sub(start),
                image: skin.pictures.get(picture).copied().unwrap_or(0),
                blend: finish.blend,
            });
        }
        runs
    }
}

/// The pictures of a model as they are found.
struct Images {
    found: Vec<Image>,
    /// The name of each picture that is a file.
    names: Vec<Vec<u8>>,
}

impl Images {
    /// The surfaces of a model that are seen from nearby: those with no least distance, and the
    /// first of each set.
    fn alias_parts(
        &mut self,
        model: &AliasModel,
        read: &dyn Fn(&str) -> Option<Vec<u8>>,
        palette: &Palette,
    ) -> Vec<Part> {
        let surfaces = model.surfaces.iter().enumerate().filter(|(_, surface)| {
            let [nearest, _] = surface.distances;
            nearest <= 0.0 && (surface.set.is_none() || surface.choice == 0)
        });
        surfaces
            .map(|(index, surface)| {
                let skins = surface
                    .skins
                    .iter()
                    .map(|skin| {
                        let frames = skin.frames.iter();
                        let pictures = frames.map(|frame| self.named(&frame.shader, read, palette));
                        Skin {
                            pictures: pictures.collect(),
                            speed: skin.speed,
                        }
                    })
                    .filter(|skin| !skin.pictures.is_empty())
                    .map(|skin| (skin, Finish::PLAIN))
                    .collect();
                Part {
                    surface: index,
                    skins,
                    texture_places: surface.texture_places.clone(),
                }
            })
            .collect()
    }

    /// The picture with the name of a material. One that has no file is white.
    fn named(
        &mut self,
        name: &[u8],
        read: &dyn Fn(&str) -> Option<Vec<u8>>,
        palette: &Palette,
    ) -> usize {
        if let Some(known) = self.names.iter().position(|known| known == name) {
            return known;
        }
        let file = String::from_utf8_lossy(name);
        let stem = file.rsplit_once('.').map_or(&*file, |(stem, _)| stem);
        let image = palette.load_image(stem, read).unwrap_or_else(|| Image {
            width: 1,
            height: 1,
            rgba: vec![CHANNEL_MAX; RGBA_BYTES],
        });
        self.names.push(name.to_vec());
        self.found.push(image);
        self.found.len().saturating_sub(1)
    }

    /// The first choice of each part of a Half-Life model.
    fn half_life_parts(&mut self, model: &HalfLifeModel) -> Vec<Part> {
        self.found = model.textures.iter().map(image_of).collect();
        let meshes = model.meshes.iter().enumerate();
        meshes
            .filter(|(_, mesh)| mesh.choice == 0)
            .map(|(index, mesh)| {
                let textures = model.skins.iter().filter_map(|skin| {
                    let number = *skin.get(mesh.skin_place)?;
                    Some((number, model.textures.get(number)?))
                });
                let textures: Vec<_> = textures.collect();
                let size = textures.first().map(|(_, texture)| texture);
                let size = size.map_or([1.0; 2], |texture| {
                    [texture.width, texture.height].map(float_of)
                });
                let [width, height] = size;
                Part {
                    surface: index,
                    texture_places: mesh
                        .texture_places
                        .iter()
                        .map(|[s, t]| [f32::from(*s) / width, f32::from(*t) / height])
                        .collect(),
                    skins: textures
                        .into_iter()
                        .map(|(number, texture)| {
                            let skin = Skin {
                                pictures: vec![number],
                                speed: 0.0,
                            };
                            (skin, Finish::from(texture.flags))
                        })
                        .collect(),
                }
            })
            .collect()
    }
}

/// A size of a texture as a float. None is as big as a `u16` holds.
fn float_of(size: usize) -> f32 {
    u16::try_from(size).map_or(f32::MAX, f32::from).max(1.0)
}

/// A texture of a Half-Life model in its own colours.
fn image_of(texture: &HalfLifeTexture) -> Image {
    let is_masked =
        texture.flags.has(TextureFlags::MASKED) && !texture.flags.has(TextureFlags::CHROME);
    let color = |index: &u8| {
        if is_masked && *index == CLEAR {
            return [0; RGBA_BYTES];
        }
        let at = usize::from(*index).saturating_mul(RGB_BYTES);
        let color = texture.palette.get(at..);
        let color = color.and_then(|rest| rest.first_chunk::<RGB_BYTES>());
        let [red, green, blue] = color.copied().unwrap_or_default();
        [red, green, blue, CHANNEL_MAX]
    };
    Image {
        width: u32::try_from(texture.width).unwrap_or(0),
        height: u32::try_from(texture.height).unwrap_or(0),
        rgba: texture.pixels.iter().flat_map(color).collect(),
    }
}

#[cfg(test)]
mod tests;

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2001 James 'Ender' Brown [ender@quakesrc.org]
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_hlmdl.c, Mod_LoadHLModel, R_HalfLife_GenerateBatches, R_HL_BuildFrame
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_alias.c, R_GAlias_GenerateBatches, GL_ChooseSkin
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_backend.c, R_FetchPlayerColour

//! IQM and Half-Life models, drawn where their bones put them (FTEMDL-16). They are lit as the
//! look lights an alias model.

use qs_client::Animation;
use qs_mdl::animated::{
    AliasModel, AnimatedModel, Blend, BoneMatrix, FrameState, HalfLifeMesh, HalfLifeModel,
    HalfLifeTexture, Region, TextureFlags, Vertex,
};
use qs_units::Vec3;

use crate::alias::{
    AliasEntity, AliasVertex, Shading, normal_dot, rotate_for_entity, shade_vector, uhexen2_middle,
    whole,
};
use crate::gpu::EntityPass;
use crate::images::{ImageFiles, ModelImages, Reading, SkinImage, SkinImages};
use crate::material::{MaterialFiles, PassState, Sight, Sort, Surface, Usual, Wearer, Worn};
use crate::mesh::{Image, Palette};
use crate::sprite::Eye;
use crate::{AXES, CHANNEL_MAX, RGBA_BYTES};

/// The palette index that a `HLMDLFL_MASKED` texture does not show.
const CLEAR: u8 = 255;
/// The bytes of a colour in a texture's palette.
const RGB_BYTES: usize = 3;

/// What a surface shows with one skin: its materials, by their places in the model's.
#[derive(Clone, Debug, PartialEq)]
struct Skin {
    materials: Vec<usize>,
    /// Materials in a second.
    speed: f32,
}

/// A surface of the model that is drawn, by its place in the model.
#[derive(Clone, Debug, PartialEq)]
struct Part {
    surface: usize,
    /// What it shows with each skin. Without any it is not drawn.
    skins: Vec<Skin>,
    texture_places: Vec<[f32; 2]>,
}

/// The triangles of a pass of a surface and how they are drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Run {
    /// How many vertices.
    pub vertices: usize,
    /// The picture, one of [`AnimatedMesh::take_images`].
    pub image: usize,
    pub state: PassState,
    pub sort: Sort,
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
    materials: Vec<Worn>,
    /// The highest of its vertices as its first animation starts (REND-13.21).
    top: f32,
    /// The middle of them, as uHexen2 takes an alias model's (H2-28.6).
    middle: f32,
}

impl AnimatedMesh {
    /// Finds the materials of the model `name` among `scripts` and their images among `files`. The
    /// images are each a texture to upload as an alias model's skin is.
    #[must_use]
    pub(crate) fn new(
        name: &str,
        model: AnimatedModel,
        scripts: &MaterialFiles,
        files: ImageFiles<'_>,
    ) -> (Self, Vec<SkinImage>) {
        let mut wardrobe = Wardrobe {
            scripts,
            files,
            images: ModelImages::new(files, name),
            materials: Vec::new(),
            names: Vec::new(),
        };
        let parts = match &model {
            AnimatedModel::Alias(alias) => wardrobe.alias_parts(alias),
            AnimatedModel::HalfLife(model) => wardrobe.half_life_parts(model),
        };
        let mut mesh = Self {
            model,
            parts,
            materials: wardrobe.materials,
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
        (mesh, wardrobe.images.into_images())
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
    /// each pass of each surface is drawn (FTEMDL-16). `shown` is what the entity blends, its
    /// `frame` at `time` without it.
    pub(crate) fn draw(
        &self,
        entity: &AliasEntity,
        shown: Option<&Animation>,
        (time, eye): (f32, &Eye),
        palette: &Palette,
        out: &mut Vec<AliasVertex>,
    ) -> Vec<Run> {
        let state = match shown {
            Some(shown) => shown.state(),
            None => FrameState {
                regular: still(i32::try_from(entity.frame).unwrap_or(0), time),
                ..FrameState::default()
            },
        };
        let light = shade_vector(entity.angles[1]);
        let [pitch, yaw, roll] = entity.angles;
        let turn = [-pitch, yaw, roll];
        let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
            .map(|axis| rotate_for_entity(Vec3::ZERO, turn, Vec3::from(axis)));
        let told = |way: Vec3| Vec3::from(axes.map(|axis| axis.dot(way)));
        let from_entity = told(eye.origin - entity.origin);
        let size = if entity.scale == 0.0 {
            1.0
        } else {
            entity.scale
        };
        let sight = Sight::new(
            [from_entity * size.recip(), told(eye.right), told(eye.up)],
            time,
        );
        let [shirt, trousers] = entity.rows.colors(palette);
        let wearer = Wearer {
            color: entity.tint,
            alpha: entity.alpha,
            mixing: entity.mixing,
            shirt,
            trousers,
        };
        let mut runs = Vec::new();
        for part in &self.parts {
            let skin = part.skins.get(entity.skin).or_else(|| part.skins.first());
            let material = skin.and_then(|skin| {
                let frame = whole(f64::from(time * skin.speed));
                let frame = frame.checked_rem(skin.materials.len())?;
                self.materials.get(*skin.materials.get(frame)?)
            });
            let Some(material) = material else {
                continue;
            };
            let Some((triangles, vertices)) = self.surface(part.surface, &state) else {
                continue;
            };
            let lit = |vertex: &Vertex| {
                let dot = normal_dot(vertex.normal, light);
                entity.light.shade(Shading::Lit, dot, entity.tint)
            };
            let mut surface = Surface {
                places: vertices.iter().map(|vertex| vertex.place).collect(),
                normals: vertices.iter().map(|vertex| vertex.normal).collect(),
                light: vertices.iter().map(lit).collect(),
                textures: part.texture_places.clone(),
                indices: triangles.iter().flatten().copied().collect(),
            };
            let entity_pass = EntityPass::of(entity.alpha);
            for pass in material.draw(&mut surface, (&wearer, entity_pass), &sight) {
                let start = out.len();
                out.extend(surface.indices.iter().filter_map(|corner| {
                    let place = *surface.places.get(*corner)? * entity.scale;
                    let [red, green, blue, alpha] = *pass.colors.get(*corner)?;
                    Some(AliasVertex {
                        position: rotate_for_entity(entity.origin, turn, place).get(),
                        texture: *pass.textures.get(*corner)?,
                        shade: [red, green, blue],
                        alpha,
                    })
                }));
                runs.push(Run {
                    vertices: out.len().saturating_sub(start),
                    image: pass.image,
                    state: pass.state,
                    sort: pass.sort,
                });
            }
        }
        runs
    }
}

/// The materials of a model as they are found.
struct Wardrobe<'a> {
    scripts: &'a MaterialFiles,
    files: ImageFiles<'a>,
    images: ModelImages<'a>,
    materials: Vec<Worn>,
    /// The name of each material that a surface names.
    names: Vec<Vec<u8>>,
}

impl Wardrobe<'_> {
    /// The surfaces of a model that are seen from nearby: those with no least distance, and the
    /// first of each set.
    fn alias_parts(&mut self, model: &AliasModel) -> Vec<Part> {
        let surfaces = model.surfaces.iter().enumerate().filter(|(_, surface)| {
            let [nearest, _] = surface.distances;
            nearest <= 0.0 && (surface.set.is_none() || surface.choice == 0)
        });
        surfaces
            .map(|(index, surface)| {
                let skins = surface.skins.iter().filter(|skin| !skin.frames.is_empty());
                let skins = skins.map(|skin| {
                    let frames = skin.frames.iter();
                    let materials = frames.map(|frame| self.named(&frame.shader, &frame.script));
                    Skin {
                        materials: materials.collect(),
                        speed: skin.speed,
                    }
                });
                Part {
                    surface: index,
                    skins: skins.collect(),
                    texture_places: surface.texture_places.clone(),
                }
            })
            .collect()
    }

    /// The material `name`, which `script` says when no file does.
    fn named(&mut self, name: &[u8], script: &[u8]) -> usize {
        if let Some(known) = self.names.iter().position(|known| known == name) {
            return known;
        }
        let script = String::from_utf8_lossy(script);
        let usual = if script.is_empty() {
            Usual::Skin
        } else {
            Usual::Script(&script)
        };
        self.names.push(name.to_vec());
        self.wear(&String::from_utf8_lossy(name), usual, SkinImages::default())
    }

    /// Adds the material `name` with the images of `skin`.
    fn wear(&mut self, name: &str, usual: Usual<'_>, skin: SkinImages) -> usize {
        let material = self.scripts.material(name, usual, self.files.read);
        let worn = Worn::new(material, skin, &mut self.images);
        self.materials.push(worn);
        self.materials.len().saturating_sub(1)
    }

    /// The first choice of each part of a Half-Life model.
    fn half_life_parts(&mut self, model: &HalfLifeModel) -> Vec<Part> {
        let textures = model.textures.iter();
        let first = self.materials.len();
        for texture in textures {
            self.half_life(texture);
        }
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
                let skins = textures.into_iter().map(|(number, _)| Skin {
                    materials: vec![first.saturating_add(number)],
                    speed: 0.0,
                });
                Part {
                    surface: index,
                    texture_places: mesh
                        .texture_places
                        .iter()
                        .map(|[s, t]| [f32::from(*s) / width, f32::from(*t) / height])
                        .collect(),
                    skins: skins.collect(),
                }
            })
            .collect()
    }

    /// Adds the material of `texture`, which its flags say, with the pictures of `texture`.
    fn half_life(&mut self, texture: &HalfLifeTexture) {
        let mut add = |image| self.images.add(image, Reading::default());
        let skin = if has_player_colors(texture) {
            let [diffuse, shirt, trousers] = player_images(texture);
            SkinImages {
                diffuse: Some(add(diffuse)),
                shirt: Some(add(shirt)),
                trousers: Some(add(trousers)),
            }
        } else {
            SkinImages {
                diffuse: Some(add(image_of(texture))),
                ..SkinImages::default()
            }
        };
        let (name, usual) = material_of(texture.flags);
        self.wear(name, usual, skin);
    }
}

/// The name of the material that a texture with `flags` is drawn with, and what it is when no
/// script says it: `HLSHADER_FULLBRIGHT` and the like.
const fn material_of(flags: TextureFlags) -> (&'static str, Usual<'static>) {
    const FULL_CHROME: &str = "{ { map $diffuse\n tcgen environment\n } }";
    const FULL: &str = "{ { map $diffuse\n } }";
    const MASKED: &str = "{ { map $diffuse\n rgbgen lightingdiffuse\n alphafunc ge128\n } }";
    const CHROME: &str = "{ { map $diffuse\n tcgen environment\n rgbgen lightingdiffuse\n } }";
    let is_chrome = flags.has(TextureFlags::CHROME);
    if flags.has(TextureFlags::FULLBRIGHT) {
        if is_chrome {
            (
                "common/hlmodel_fullbrightchrome",
                Usual::Script(FULL_CHROME),
            )
        } else {
            ("common/hlmodel_fullbright", Usual::Script(FULL))
        }
    } else if flags.has(TextureFlags::MASKED) || flags.has(TextureFlags::ALPHA_SOLID) {
        ("common/hlmodel_masked", Usual::Script(MASKED))
    } else if is_chrome {
        ("common/hlmodel_chrome", Usual::Script(CHROME))
    } else if flags.are_none() {
        ("common/hlmodel", Usual::Skin)
    } else {
        ("common/hlmodel_other", Usual::Script(""))
    }
}

/// Whether `texture` has the colours that the player chose.
fn has_player_colors(texture: &HalfLifeTexture) -> bool {
    const START: &[u8] = b"DM_Base";
    let start = texture.name.get(..START.len());
    start.is_some_and(|start| start.eq_ignore_ascii_case(START))
}

/// `Mod_LoadHLModel`: `texture` without the texels in the player's colours, and how bright each
/// texel of the shirt's colour and of the trousers' is.
fn player_images(texture: &HalfLifeTexture) -> [Image; AXES] {
    const SHIRT: u8 = 160;
    const TROUSERS: u8 = 192;
    const END: u8 = 224;
    const DARKEST: u8 = 7;
    const STEP: u8 = 8;
    let brightness = |index: u8, range: core::ops::Range<u8>| {
        let step = index.saturating_sub(range.start).saturating_mul(STEP);
        let bright = CHANNEL_MAX.saturating_sub(step.saturating_add(DARKEST));
        if range.contains(&index) { bright } else { 0 }
    };
    let gray = |range: core::ops::Range<u8>| {
        texture.image(|index| {
            let bright = brightness(index, range.clone());
            [bright, bright, bright, CHANNEL_MAX]
        })
    };
    let own = texture.image(|index| {
        if (SHIRT..END).contains(&index) {
            [0, 0, 0, CHANNEL_MAX]
        } else {
            texture.color(index)
        }
    });
    [own, gray(SHIRT..TROUSERS), gray(TROUSERS..END)]
}

/// A size of a texture as a float. None is as big as a `u16` holds.
fn float_of(size: usize) -> f32 {
    u16::try_from(size).map_or(f32::MAX, f32::from).max(1.0)
}

/// A texture of a Half-Life model in its own colours.
fn image_of(texture: &HalfLifeTexture) -> Image {
    let is_masked =
        texture.flags.has(TextureFlags::MASKED) && !texture.flags.has(TextureFlags::CHROME);
    texture.image(|index| {
        if is_masked && index == CLEAR {
            [0; RGBA_BYTES]
        } else {
            texture.color(index)
        }
    })
}

/// The pixels of a texture as colours.
trait Colored {
    /// Its picture, each pixel in the colour that `color` gives its index.
    fn image(&self, color: impl Fn(u8) -> [u8; RGBA_BYTES]) -> Image;

    /// The colour `index` of its palette.
    fn color(&self, index: u8) -> [u8; RGBA_BYTES];
}

impl Colored for HalfLifeTexture {
    fn image(&self, color: impl Fn(u8) -> [u8; RGBA_BYTES]) -> Image {
        Image {
            width: u32::try_from(self.width).unwrap_or(0),
            height: u32::try_from(self.height).unwrap_or(0),
            rgba: self.pixels.iter().flat_map(|index| color(*index)).collect(),
        }
    }

    fn color(&self, index: u8) -> [u8; RGBA_BYTES] {
        let colors = self.palette.as_chunks::<RGB_BYTES>().0;
        let color = colors.get(usize::from(index)).copied();
        let [red, green, blue] = color.unwrap_or_default();
        [red, green, blue, CHANNEL_MAX]
    }
}

#[cfg(test)]
mod tests;

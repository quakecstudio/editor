// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_backend.c, Shader_BindTextureForPass, DrawPass
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_shader.c, R_BuildDefaultTexnums

//! A material with its images, as the surface of a model wears it (FTEMAT-7, FTEMAT-8).

use qc_vm::convert::float_to_int;

use super::{
    ImageUse, Images, Kind, Material, Pass, PassState, Sight, Sort, Source, Surface, Wearer,
    without_extension,
};
use crate::RGBA_BYTES;
use crate::gpu::EntityPass;
use crate::images::{Asked, Home, ModelImages, Opacity, SkinImages};
use qs_client::Mixing;

/// A pass that is drawn, and its images by their places among the model's.
#[derive(Clone, Debug, PartialEq)]
struct Layer {
    pass: Pass,
    images: Vec<usize>,
    /// Images in a second.
    rate: f32,
}

/// A material whose images are found.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Worn {
    material: Material,
    layers: Vec<Layer>,
}

/// One pass of a surface as it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Drawn {
    /// The place on the image and the colour of each corner of the surface.
    pub(crate) textures: Vec<[f32; 2]>,
    pub(crate) colors: Vec<[f32; RGBA_BYTES]>,
    /// The image, by its place among the model's.
    pub(crate) image: usize,
    pub(crate) state: PassState,
    pub(crate) sort: Sort,
}

impl Worn {
    /// Finds the images of `material` and adds them to `images`. Those of `skin` go before those
    /// that the material names.
    pub(crate) fn new(material: Material, skin: SkinImages, images: &mut ModelImages<'_>) -> Self {
        let mut finder = Finder {
            material: &material,
            skin,
            images,
        };
        let passes = match material.kind {
            Kind::Nothing => &[][..],
            Kind::Surface | Kind::Sky | Kind::Fog => &material.passes[..],
        };
        let layers = passes
            .iter()
            .filter_map(|pass| finder.layer(pass))
            .collect();
        Self { material, layers }
    }

    /// `GLBE_SubmitBatch`: moves `surface` as the material says, and gives its passes as `wearer`,
    /// an entity of the pass `entity`, shows them.
    pub(crate) fn draw(
        &self,
        surface: &mut Surface,
        (wearer, entity): (&Wearer, EntityPass),
        sight: &Sight,
    ) -> Vec<Drawn> {
        for deform in &self.material.deforms {
            surface.deform(deform, sight);
        }
        let layers = self.layers.iter();
        layers
            .filter_map(|layer| {
                let count = i32::try_from(layer.images.len()).ok()?;
                let frame = float_to_int(layer.rate * sight.time()).checked_rem(count)?;
                let seen = (sight, self.material.portal_distance);
                Some(Drawn {
                    textures: surface.textures_of(&layer.pass, sight),
                    colors: surface.colors_of(&layer.pass, wearer, seen),
                    image: *layer.images.get(usize::try_from(frame).unwrap_or(0))?,
                    state: PassState::of(&layer.pass, &self.material, entity).mixed(wearer.mixing),
                    sort: self.sort(entity, wearer.mixing),
                })
            })
            .collect()
    }

    /// `R_GAlias_GenerateBatches`: when it is drawn on an entity of the pass `entity`.
    fn sort(&self, entity: EntityPass, mixing: Mixing) -> Sort {
        let own = self.material.sort;
        match (mixing, entity) {
            (Mixing::Added, _) => own.max(Sort::Additive),
            (Mixing::Over | Mixing::Through, EntityPass::Alpha) if own > Sort::Portal => {
                own.max(Sort::Blend)
            }
            (Mixing::Over | Mixing::Through, EntityPass::Alpha | EntityPass::Opaque) => own,
        }
    }
}

/// Finds the images of the passes of a material.
struct Finder<'a, 'f> {
    material: &'a Material,
    skin: SkinImages,
    images: &'a mut ModelImages<'f>,
}

impl Finder<'_, '_> {
    /// `pass` with its images, `None` for one that draws nothing.
    fn layer(&mut self, pass: &Pass) -> Option<Layer> {
        let named = &self.material.images;
        let skin = self.skin;
        let (images, rate) = match &pass.source {
            Source::Missing | Source::Screen | Source::ViewImage => return None,
            Source::Image(asked) => (vec![self.named(asked)], 0.0),
            Source::Frames { rate, images } => (
                images.iter().map(|asked| self.named(asked)).collect(),
                *rate,
            ),
            Source::Diffuse => (vec![self.diffuse()], 0.0),
            Source::Fullbright => {
                let beside = named.fullbright.as_ref();
                (vec![self.beside(None, beside, &["_luma", "_glow"])?], 0.0)
            }
            Source::Shirt => {
                let beside = named.shirt.as_ref();
                (vec![self.beside(skin.shirt, beside, &["_shirt"])?], 0.0)
            }
            Source::Trousers => {
                let beside = named.trousers.as_ref();
                (vec![self.beside(skin.trousers, beside, &["_pants"])?], 0.0)
            }
            Source::Lightmap => (vec![self.named(&ImageUse::new(ImageUse::WHITE))], 0.0),
        };
        Some(Layer {
            pass: pass.clone(),
            images,
            rate,
        })
    }

    /// The image that `asked` names. Nothing is bound for one that is not there, and that is black.
    fn named(&mut self, asked: &ImageUse) -> usize {
        self.find(asked)
            .or_else(|| self.find(&ImageUse::new(ImageUse::BLACK)))
            .unwrap_or(0)
    }

    fn find(&mut self, asked: &ImageUse) -> Option<usize> {
        self.images.find(Asked {
            image: asked.clone(),
            opacity: Opacity::Kept,
            home: Home::Said,
        })
    }

    /// `image`, which has the material's own name and may be beside the model.
    fn of_material(&mut self, image: ImageUse, opacity: Opacity) -> Option<usize> {
        self.images.find(Asked {
            image,
            opacity,
            home: Home::of(&self.material.name),
        })
    }

    /// `T_GEN_DIFFUSE`: the image of the skin, of the material's `diffusemap` or of the material's
    /// name, which is solid unless the name starts with `{`.
    fn diffuse(&mut self) -> usize {
        let Images { diffuse, named, .. } = &self.material.images;
        let said = diffuse.as_ref();
        let named = named.as_deref().map(ImageUse::new);
        let own = self.skin.diffuse.or_else(|| self.find(said?));
        if let Some(own) = own.or_else(|| self.find(&named?)) {
            return own;
        }
        let asked = ImageUse {
            name: self.material.clean_name().to_owned(),
            ..said.cloned().unwrap_or_default()
        };
        let opacity = if asked.name.starts_with('{') {
            Opacity::Kept
        } else {
            Opacity::Solid
        };
        self.of_material(asked, opacity)
            .or_else(|| self.find(&ImageUse::new(ImageUse::MISSING)))
            .unwrap_or(0)
    }

    /// An image that lies over the skin: the skin's own, the one that the material names, or a file
    /// with the name of the material's image and one of `ends`.
    fn beside(
        &mut self,
        own: Option<usize>,
        said: Option<&ImageUse>,
        ends: &[&str],
    ) -> Option<usize> {
        if let Some(found) = own.or_else(|| self.find(said?)) {
            return Some(found);
        }
        let ended = |name: &str| {
            let stem = without_extension(name);
            let all: Vec<String> = ends.iter().map(|end| format!("{stem}{end}")).collect();
            ImageUse::new(&all.join(":"))
        };
        let named = self.material.images.named.as_deref();
        let named = named.filter(|name| !name.is_empty()).map(ended);
        let own = ended(self.material.clean_name());
        named
            .and_then(|named| self.find(&named))
            .or_else(|| self.of_material(own, Opacity::Kept))
    }
}

#[cfg(test)]
mod tests;

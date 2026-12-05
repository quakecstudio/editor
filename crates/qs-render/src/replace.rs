// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-2001 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/gl_model.c, Mod_LoadTextures
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/common.c, COM_StripExtension

//! The images QuakeSpasm's `Mod_LoadTextures` loads in place of a brush model's textures,
//! "`external textures -- first look in "textures/mapname/" then look in "textures/"`"
//! (REND-13.28).

use core::fmt;

use crate::mesh::Image;
use crate::picture::quakespasm_image;
use crate::{CHANNEL_MAX, RGBA_BYTES};

/// The bytes `Mod_LoadTextures` skips of a model's name before it strips the extension,
/// "`loadmodel->name + 5`", the `maps/` of a map's.
const MODEL_PREFIX: usize = 5;

/// Where QuakeSpasm's look finds the replacement images of one brush model's textures
/// (REND-13.28): the model's name, and the files of the search path.
#[derive(Clone, Copy)]
pub struct TextureFiles<'a> {
    model: &'a str,
    read: &'a dyn Fn(&str) -> Option<Vec<u8>>,
}

impl fmt::Debug for TextureFiles<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextureFiles")
            .field("model", &self.model)
            .finish_non_exhaustive()
    }
}

/// A texture's replacement, by the kind of texture it replaces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Replacement {
    /// A warping texture's, `*` or `!`, drawn as it is.
    Warp(Image),
    /// A regular texture's, and its glow when one is found beside it.
    Regular {
        /// The image.
        image: Image,
        /// `<file>_glow`, else `<file>_luma`.
        glow: Option<Image>,
    },
}

impl<'a> TextureFiles<'a> {
    /// The replacements of the textures of the model `model`, such as `maps/e1m1.bsp`, read
    /// through `read`.
    #[must_use]
    pub fn new(model: &'a str, read: &'a dyn Fn(&str) -> Option<Vec<u8>>) -> Self {
        Self { model, read }
    }

    /// `COM_StripExtension (loadmodel->name + 5, mapname, ...)`: the model's name past its
    /// first 5 bytes, cut at its last `.` unless a `/` or `\` comes after it.
    fn map_name(&self) -> &'a str {
        let name = self.model.get(MODEL_PREFIX..).unwrap_or_default();
        let bytes = name.as_bytes();
        let mut length = bytes.len().saturating_sub(1);
        while length > 0 && bytes.get(length) != Some(&b'.') {
            length = length.saturating_sub(1);
            if matches!(bytes.get(length), Some(b'/' | b'\\')) {
                return name;
            }
        }
        match length {
            0 => name,
            _ => name.get(..length).unwrap_or(name),
        }
    }

    /// The image `textures/<map>/<file>`, else `textures/<file>`, through `Image_LoadImage`,
    /// with the path it was found at, less its extension.
    fn find(&self, file: &str) -> Option<(Image, String)> {
        [
            format!("textures/{}/{file}", self.map_name()),
            format!("textures/{file}"),
        ]
        .into_iter()
        .find_map(|path| quakespasm_image(&path, self.read).map(|image| (image, path)))
    }

    /// The replacement of `texture` (REND-13.28): none for the sky;
    /// for a warping texture, `*` or `!`, `#` and the rest of its name; for any other, its name,
    /// with `<file>_glow`, else `<file>_luma`, beside it as its glow. An image replacing a
    /// texture that is not a fence, `{`, is opaque, as QuakeSpasm loads it without
    /// `TEXPREF_ALPHA`.
    pub(crate) fn replacement(&self, texture: &qs_bsp::Texture<'_>) -> Option<Replacement> {
        if texture.sky {
            return None;
        }
        let name = String::from_utf8_lossy(&texture.name);
        if let Some(rest) = name.strip_prefix(['*', '!']) {
            let (image, _) = self.find(&format!("#{rest}"))?;
            return Some(Replacement::Warp(image.opaque()));
        }
        let (image, path) = self.find(&name)?;
        let glow = quakespasm_image(&format!("{path}_glow"), self.read)
            .or_else(|| quakespasm_image(&format!("{path}_luma"), self.read));
        let image = if name.starts_with('{') {
            image
        } else {
            image.opaque()
        };
        Some(Replacement::Regular { image, glow })
    }
}

impl Image {
    /// The image with every texel's alpha full, as one uploaded in `gl_solid_format`.
    fn opaque(mut self) -> Self {
        for texel in self.rgba.as_chunks_mut::<RGBA_BYTES>().0 {
            if let Some(alpha) = texel.last_mut() {
                *alpha = CHANNEL_MAX;
            }
        }
        self
    }
}

#[cfg(test)]
mod tests;

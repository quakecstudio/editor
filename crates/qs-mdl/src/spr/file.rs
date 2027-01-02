// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_model.c, Mod_LoadSpriteModel, Mod_LoadSpriteFrame

//! Sprites as the engine that plays reads them: Quake's alone, or also Half-Life's and the ones
//! with 32 bits to a pixel, which FTE reads (FTEMDL-15).

use qc_progs::ModelFormats;

use super::{
    SPR_VERSION, SPR_VP_PARALLEL, SPR_VP_PARALLEL_ORIENTED, SPR_VP_PARALLEL_UPRIGHT, SprError,
    Sprite, SpriteFrame, SpriteHeader, TYPE_OFFSET, WORD,
};
use crate::cursor::{Cursor, le_i32};

/// `SPRITEHL_VERSION`: Half-Life's sprites.
const HALF_LIFE_VERSION: i32 = 2;
/// `SPRITE32_VERSION`: sprites of red, green, blue and alpha.
const RGBA_VERSION: i32 = 32;
/// `SPRHL_INDEXALPHA`.
const INDEX_ALPHA: i32 = 2;
/// `SPRHL_ALPHATEST`.
const ALPHA_TEST: i32 = 3;
/// How many colours a palette must have.
const PALETTE_COLORS: u16 = 256;
/// The bytes of a palette.
const PALETTE_BYTES: usize = 768;
/// The bytes of a colour in a palette, and of one with its alpha.
const RGB: usize = 3;
const RGBA: usize = 4;
/// The palette index that an `SPRHL_ALPHATEST` sprite does not show.
const CLEAR: u8 = 255;

/// What the pixels of a sprite are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpriteColors<'a> {
    /// Indices into the game's palette.
    Game,
    /// Indices into the sprite's own palette, of three bytes to a colour.
    Own {
        palette: &'a [u8],
        /// The file's render type, which says how solid each colour is.
        render_type: i32,
    },
    /// Red, green, blue and alpha.
    Rgba,
}

/// A sprite, and what its pixels are.
#[derive(Clone, Debug, PartialEq)]
pub struct SpriteFile<'a> {
    pub sprite: Sprite<'a>,
    pub colors: SpriteColors<'a>,
}

impl<'a> SpriteFile<'a> {
    /// Reads a sprite as an engine that reads `formats` does.
    ///
    /// # Errors
    ///
    /// Any [`SprError`].
    pub fn read(bytes: &'a [u8], formats: ModelFormats) -> Result<Self, SprError> {
        let version = le_i32(bytes, WORD);
        let mut file = match (formats, version) {
            (ModelFormats::Fte, Some(HALF_LIFE_VERSION | RGBA_VERSION))
                if bytes.starts_with(&super::SPR_MAGIC) =>
            {
                Self::read_other(bytes, version.unwrap_or(SPR_VERSION))?
            }
            _ => Self {
                sprite: Sprite::read(bytes)?,
                colors: SpriteColors::Game,
            },
        };
        match formats {
            ModelFormats::Id => {}
            ModelFormats::Fte => {
                let kind = &mut file.sprite.header.sprite_type;
                if !(SPR_VP_PARALLEL_UPRIGHT..=SPR_VP_PARALLEL_ORIENTED).contains(kind) {
                    *kind = SPR_VP_PARALLEL;
                }
            }
        }
        Ok(file)
    }

    /// A sprite of one of the versions that only FTE reads.
    fn read_other(bytes: &'a [u8], version: i32) -> Result<Self, SprError> {
        let mut cursor = Cursor::new(bytes, TYPE_OFFSET, |offset| SprError::Truncated { offset });
        let sprite_type = cursor.int()?;
        if version == RGBA_VERSION {
            let header = SpriteHeader::read(&mut cursor, sprite_type)?;
            return Ok(Self {
                sprite: Sprite::read_frames(&mut cursor, header, RGBA)?,
                colors: SpriteColors::Rgba,
            });
        }
        let render_type = cursor.int()?;
        let header = SpriteHeader::read(&mut cursor, sprite_type)?;
        if cursor.ushort()? != PALETTE_COLORS {
            return Err(SprError::PaletteSize);
        }
        let palette = cursor.take(PALETTE_BYTES)?;
        Ok(Self {
            sprite: Sprite::read_frames(&mut cursor, header, 1)?,
            colors: SpriteColors::Own {
                palette,
                render_type,
            },
        })
    }

    /// The pixels of a frame as red, green, blue and alpha. `game` is the game's palette.
    #[must_use]
    pub fn rgba(&self, frame: &SpriteFrame<'_>, game: impl Fn(u8) -> [u8; RGBA]) -> Vec<u8> {
        let pixels = frame.pixels.iter();
        match self.colors {
            SpriteColors::Game => pixels.flat_map(|index| game(*index)).collect(),
            SpriteColors::Rgba => frame.pixels.to_vec(),
            SpriteColors::Own {
                palette,
                render_type,
            } => {
                let color = |index: &u8| {
                    let at = usize::from(*index).saturating_mul(RGB);
                    let [red, green, blue] = palette
                        .get(at..)
                        .and_then(|rest| rest.first_chunk::<RGB>())
                        .copied()
                        .unwrap_or_default();
                    match (render_type, *index) {
                        (ALPHA_TEST, CLEAR) => [0; RGBA],
                        (INDEX_ALPHA, index) => [red, green, blue, index],
                        _ => [red, green, blue, u8::MAX],
                    }
                };
                pixels.flat_map(color).collect()
            }
        }
    }
}

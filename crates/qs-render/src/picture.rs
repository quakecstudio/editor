// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-2001 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/image.c, Image_LoadImage, Image_LoadPCX

//! Picture files outside the WAD: the TGA and PCX faces of a skybox (REND-8.2) and the
//! images of an MD5 model's skins (REND-12.4).

use qs_wad::QPic;

use crate::mesh::{Image, Palette};
use crate::{CHANNEL_MAX, RGB, RGBA_BYTES};

/// A picture file's format, as QuakeSpasm-Spiked's `Image_LoadImage` tries them (REND-8.2,
/// REND-12.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureFormat {
    /// Truevision TGA, read by `Image_LoadTGA`.
    Tga,
    /// PNG.
    Png,
    /// JPEG, as `.jpeg` or `.jpg`.
    Jpeg,
    /// ZSoft PCX, read by `Image_LoadPCX`.
    Pcx,
}

impl PictureFormat {
    /// The extensions `Image_LoadImage` tries, in its order, each with its format.
    const BY_EXTENSION: [(&'static str, Self); 5] = [
        ("tga", Self::Tga),
        ("png", Self::Png),
        ("jpeg", Self::Jpeg),
        ("jpg", Self::Jpeg),
        ("pcx", Self::Pcx),
    ];

    /// The format of a file whose extension is `extension`, without its dot, in any case.
    #[must_use]
    pub fn of_extension(extension: &str) -> Option<Self> {
        Self::BY_EXTENSION
            .iter()
            .find(|(ext, _)| ext.eq_ignore_ascii_case(extension))
            .map(|&(_, format)| format)
    }

    /// The picture `bytes` hold in this format, rows from the top; `None` for a file that is
    /// not one, or one the decoder refuses.
    #[must_use]
    pub fn decode(self, bytes: &[u8]) -> Option<Image> {
        match self {
            Self::Tga => read_tga(bytes),
            Self::Png => decode(bytes, image::ImageFormat::Png),
            Self::Jpeg => decode(bytes, image::ImageFormat::Jpeg),
            Self::Pcx => read_pcx(bytes),
        }
    }
}

impl Palette {
    /// QuakeSpasm-Spiked's `Image_LoadImage`, as the MD5 skins are found (REND-12.4): `name`
    /// with each extension in turn, `.tga`, `.png`, `.jpeg`, `.jpg` and `.pcx`, as it is, then
    /// under `textures/`, then its last path part under `textures/`; at last `name.lmp` through
    /// `palette`. The first file found decides: one that does not read gives no image, as
    /// QuakeSpasm-Spiked returns its loader's result.
    pub(crate) fn load_image(
        &self,
        name: &str,
        read: &dyn Fn(&str) -> Option<Vec<u8>>,
    ) -> Option<Image> {
        let base = name.rsplit('/').next().unwrap_or(name);
        let mut places = vec![name.to_owned(), format!("textures/{name}")];
        if base != name {
            places.push(format!("textures/{base}"));
        }
        places
            .iter()
            .flat_map(|place| {
                PictureFormat::BY_EXTENSION
                    .iter()
                    .map(move |(ext, format)| (place, ext, format))
            })
            .find_map(|(place, ext, format)| {
                read(&format!("{place}.{ext}")).map(|bytes| format.decode(&bytes))
            })
            .unwrap_or_else(|| {
                let bytes = read(&format!("{name}.lmp"))?;
                QPic::parse(&bytes).ok().map(|pic| self.pic_image(&pic))
            })
    }
}

/// QuakeSpasm's `Image_LoadImage (name, ...)`: `name.tga` through `read`, else `name.pcx`.
/// The first file found decides: one that does not read gives no image, as QuakeSpasm returns
/// its loader's result (REND-8.2, REND-13.28).
pub(crate) fn quakespasm_image(
    name: &str,
    read: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> Option<Image> {
    match read(&format!("{name}.tga")) {
        Some(bytes) => read_tga(&bytes),
        None => read(&format!("{name}.pcx")).and_then(|bytes| read_pcx(&bytes)),
    }
}

/// A picture `image` decodes from `bytes` as `format`, rows from the top.
pub(crate) fn decode(bytes: &[u8], format: image::ImageFormat) -> Option<Image> {
    let picture = image::load_from_memory_with_format(bytes, format).ok()?;
    let rgba = picture.to_rgba8();
    Some(Image {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    })
}

/// A TGA as `Image_LoadTGA` reads it: its rows from the top, whichever way the file stores
/// them. `None` for a file that is not one.
pub(crate) fn read_tga(bytes: &[u8]) -> Option<Image> {
    decode(bytes, image::ImageFormat::Tga)
}

/// `pcxheader_t`'s size on disk, before the pixels.
const PCX_HEADER: usize = 128;
/// The palette at the file's end, `com_filesize - 768`.
const PCX_PALETTE: usize = 768;
/// A byte from 0xC0 up starts a run of `byte & 0x3F` of the next byte.
const PCX_RUN: u8 = 0xc0;
const PCX_RUN_LENGTH: u8 = 0x3f;

/// `pcx_t`'s fields read, by offset: `manufacturer`, `version`, `encoding`,
/// `bits_per_pixel`, `xmin`, `ymin`, `xmax`, `ymax`, `color_planes` and `bytes_per_line`
/// (REND-8.2).
const PCX_MANUFACTURER: usize = 0;
const PCX_VERSION_AT: usize = 1;
const PCX_ENCODING: usize = 2;
const PCX_BITS_AT: usize = 3;
const PCX_XMIN: usize = 4;
const PCX_YMIN: usize = 6;
const PCX_XMAX: usize = 8;
const PCX_YMAX: usize = 10;
const PCX_PLANES: usize = 65;
const PCX_BYTES_PER_LINE: usize = 66;
/// The PCX a skybox face may be: ZSoft's, version 5, 8 bits a pixel (REND-8.2).
const PCX_SIGNATURE: u8 = 0x0a;
const PCX_VERSION: u8 = 5;
const PCX_BITS: u8 = 8;

/// `Image_LoadPCX`: an 8-bit, one-plane, run-length PCX of version 5 through the palette at
/// its end. Each row decodes `bytes_per_line` pixels and keeps its first `xmax - xmin + 1`,
/// as the next row's start overwrites the rest in QuakeSpasm. `None` for any other file, or
/// one that ends before its pixels, where QuakeSpasm stops with an error or reads past its
/// end (REND-8.2).
pub(crate) fn read_pcx(bytes: &[u8]) -> Option<Image> {
    pcx_image(bytes, |_, [r, g, b]| [r, g, b, CHANNEL_MAX])
}

/// The PCX of [`read_pcx`], each texel as `texel` makes it of its number and its colour in the
/// palette.
pub(crate) fn pcx_image(
    bytes: &[u8],
    texel: impl Fn(u8, [u8; RGB]) -> [u8; RGBA_BYTES],
) -> Option<Image> {
    let header = bytes.get(..PCX_HEADER)?;
    let byte = |at: usize| header.get(at).copied();
    let short = |at: usize| {
        let pair = header.get(at..at.checked_add(2)?)?;
        Some(u16::from_le_bytes(pair.try_into().ok()?))
    };
    let (signature, version, encoding, bits, planes) = (
        byte(PCX_MANUFACTURER)?,
        byte(PCX_VERSION_AT)?,
        byte(PCX_ENCODING)?,
        byte(PCX_BITS_AT)?,
        byte(PCX_PLANES)?,
    );
    if signature != PCX_SIGNATURE
        || version != PCX_VERSION
        || encoding != 1
        || bits != PCX_BITS
        || planes != 1
    {
        return None;
    }
    let width = short(PCX_XMAX)?
        .checked_sub(short(PCX_XMIN)?)?
        .checked_add(1)?;
    let height = short(PCX_YMAX)?
        .checked_sub(short(PCX_YMIN)?)?
        .checked_add(1)?;
    let line = usize::from(short(PCX_BYTES_PER_LINE)?);
    // A line shorter than the picture would make it from no data at all; QuakeSpasm leaves
    // the hunk's zeroes there, and the preview host refuses it (REND-8.2).
    if line < usize::from(width) {
        return None;
    }
    let palette = bytes.get(bytes.len().checked_sub(PCX_PALETTE)?..)?;
    let mut data = bytes.get(PCX_HEADER..)?.iter().copied();
    let mut rgba = Vec::new();
    for _ in 0..height {
        let mut row = Vec::new();
        while row.len() < line {
            let mut value = data.next()?;
            let mut run = 1;
            if value >= PCX_RUN {
                run = value & PCX_RUN_LENGTH;
                value = data.next()?;
            }
            row.extend(core::iter::repeat_n(value, usize::from(run)));
        }
        for &index in row.iter().take(usize::from(width)) {
            let at = usize::from(index).checked_mul(RGB)?;
            let colour = palette.get(at..at.checked_add(RGB)?)?;
            rgba.extend(texel(index, colour.try_into().ok()?));
        }
    }
    Some(Image {
        width: u32::from(width),
        height: u32::from(height),
        rgba,
    })
}

#[cfg(test)]
pub(crate) mod tests;

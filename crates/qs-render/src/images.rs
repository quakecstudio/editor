// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/image.c, Image_LocateHighResTexture, ReadRawImageFile

//! The images of a game of FTEQW's engine, found by their names (FTEMAT-7).

use qs_wad::QPic;

use crate::material::{Alpha, Filter, ImageUse, ReadFile, Wrap, without_extension};
use crate::mesh::{Image, Palette, notexture_image};
use crate::picture::{decode, pcx_image};
use crate::{CHANNEL_MAX, RGB, RGBA_BYTES};

/// An image of a model's, and how it is read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SkinImage {
    pub(crate) image: Image,
    pub(crate) reading: Reading,
}

/// How the GPU reads an image.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Reading {
    pub(crate) filter: Filter,
    pub(crate) wrap: Wrap,
}

/// What a skin has of its own, each by its place among the model's images.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SkinImages {
    pub(crate) diffuse: Option<usize>,
    pub(crate) shirt: Option<usize>,
    pub(crate) trousers: Option<usize>,
}

/// Whether an image shows what its file says of its alpha.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Opacity {
    Kept,
    /// `IF_NOALPHA`.
    Solid,
}

/// Whether the images of a material may be beside the model that wears it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Home {
    WithModel,
    Apart,
}

impl Home {
    /// Where the images of the material `name` may be. One with a folder in its name is its own.
    pub(crate) fn of(name: &str) -> Self {
        if name.contains('/') {
            Self::Apart
        } else {
            Self::WithModel
        }
    }
}

/// An image as a material asks for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Asked {
    pub(crate) image: ImageUse,
    pub(crate) opacity: Opacity,
    pub(crate) home: Home,
}

/// The files of a game, as its images are looked for.
#[derive(Clone, Copy)]
pub(crate) struct ImageFiles<'a> {
    pub(crate) read: ReadFile<'a>,
    /// How deep in the search path a file is, the smaller the sooner; `None` when it is not there.
    pub(crate) rank: &'a dyn Fn(&str) -> Option<usize>,
    pub(crate) palette: &'a Palette,
}

/// The images of a model as they are found.
pub(crate) struct ModelImages<'a> {
    files: ImageFiles<'a>,
    /// The folder of the model, where the images of some materials are looked for.
    folder: Option<&'a str>,
    asked: Vec<(Asked, Option<usize>)>,
    images: Vec<SkinImage>,
}

impl<'a> ModelImages<'a> {
    /// No images yet of the model `name`.
    pub(crate) fn new(files: ImageFiles<'a>, name: &'a str) -> Self {
        Self {
            files,
            folder: name.rsplit_once('/').map(|(folder, _)| folder),
            asked: Vec::new(),
            images: Vec::new(),
        }
    }

    /// The images that were found.
    pub(crate) fn into_images(self) -> Vec<SkinImage> {
        self.images
    }

    /// Adds `image`, which is no file's.
    pub(crate) fn add(&mut self, image: Image, reading: Reading) -> usize {
        self.images.push(SkinImage { image, reading });
        self.images.len().saturating_sub(1)
    }

    /// The image that `asked` names, which is read once. `None` when it is nowhere.
    pub(crate) fn find(&mut self, asked: Asked) -> Option<usize> {
        if let Some((_, place)) = self.asked.iter().find(|(known, _)| *known == asked) {
            return *place;
        }
        // `R_RegisterSkin` adds the model's folder.
        let folders = match (asked.home, self.folder) {
            (Home::WithModel, Some(folder)) => format!("{folder}:models"),
            (Home::WithModel, None) | (Home::Apart, _) => "models".to_owned(),
        };
        let Asked { image: wanted, .. } = &asked;
        let image = self.files.image(&wanted.name, &folders);
        let place = image.map(|mut image| {
            match wanted.alpha {
                Alpha::Apart => {}
                Alpha::Multiplied => image.multiply_alpha(),
            }
            match asked.opacity {
                Opacity::Kept => {}
                Opacity::Solid => image.make_solid(),
            }
            let reading = Reading {
                filter: wanted.filter,
                wrap: wanted.wrap,
            };
            self.add(image, reading)
        });
        self.asked.push((asked, place));
        place
    }
}

impl ImageFiles<'_> {
    /// `r_imageextensions`, and no extension at all.
    const EXTENSIONS: [&str; 7] = [".dds", ".ktx", ".tga", ".png", ".jpg", ".pcx", ""];

    /// `Image_LoadHiResTextureWorker`: the image `name`, which may be in one of `folders`.
    fn image(&self, name: &str, folders: &str) -> Option<Image> {
        let plain = |[r, g, b]: [u8; RGB]| Image {
            width: 1,
            height: 1,
            rgba: vec![r, g, b, CHANNEL_MAX],
        };
        match name {
            ImageUse::WHITE => Some(plain([CHANNEL_MAX; RGB])),
            ImageUse::BLACK => Some(plain([0; RGB])),
            ImageUse::MISSING => Some(self.missing()),
            _ => {
                let file = self.locate(name, folders)?;
                Image::of_file(&(self.read)(&file)?, self.palette)
            }
        }
    }

    /// `missing_texture`: `r_notexture_mip` in the colours of the palette.
    fn missing(&self) -> Image {
        let mut image = notexture_image();
        for texel in image.rgba.as_chunks_mut::<RGBA_BYTES>().0 {
            let is_dark = texel.iter().take(RGB).all(|channel| *channel == 0);
            *texel = self.palette.rgba(if is_dark { 0 } else { CHANNEL_MAX });
        }
        image
    }

    /// `Image_LocateHighResTexture`: the file of the image `name`, which may be several names with
    /// `:` between them, and may be in one of `folders`. The file that is the soonest in the search
    /// path counts, and of two that are as soon the one that is looked for first.
    fn locate(&self, name: &str, folders: &str) -> Option<String> {
        let mut best: Option<(usize, String)> = None;
        let mut consider = |file: String| {
            if let Some(depth) = (self.rank)(&file)
                && best.as_ref().is_none_or(|(least, _)| depth < *least)
            {
                best = Some((depth, file));
            }
        };
        let extended =
            |stem: String| Self::EXTENSIONS.map(|extension| format!("{stem}{extension}"));
        let mut rest = name;
        while !rest.is_empty() {
            let exact = rest.strip_prefix("file:");
            let (one, after) = exact
                .unwrap_or(rest)
                .split_once(':')
                .unwrap_or_else(|| (exact.unwrap_or(rest), ""));
            rest = after;
            let stem = without_known_extension(one);
            if exact.is_some() {
                extended(stem.to_owned())
                    .into_iter()
                    .for_each(&mut consider);
            } else {
                consider(format!("dds/{stem}.dds"));
                if stem.contains(['/', '\\']) {
                    extended(stem.to_owned())
                        .into_iter()
                        .for_each(&mut consider);
                }
                let base = base_name(stem, one);
                for form in ["textures/", ""] {
                    for folder in folders.split(':').filter(|_| !base.is_empty()) {
                        let file = format!("{form}{folder}/{base}");
                        extended(file).into_iter().for_each(&mut consider);
                    }
                }
                for form in ["textures/", "override/"] {
                    let file = format!("{form}{stem}");
                    extended(file).into_iter().for_each(&mut consider);
                }
            }
            let has_extension = without_extension(stem) != stem;
            consider(if has_extension {
                stem.to_owned()
            } else {
                format!("{stem}.lmp")
            });
        }
        best.map(|(_, file)| file)
    }
}

/// `name` without an extension that images are known by.
fn without_known_extension(name: &str) -> &str {
    let stem = without_extension(name);
    let extension = name.get(stem.len()..).unwrap_or("");
    let mut known = ImageFiles::EXTENSIONS.iter().chain(&[".lmp", ".wal"]);
    if known.any(|known| known.eq_ignore_ascii_case(extension)) {
        stem
    } else {
        name
    }
}

/// The last part of `stem`, the name `name` without its extension: what is before its first dot, and
/// from the `_` that follows. A name whose extension is not known is taken whole.
fn base_name(stem: &str, name: &str) -> String {
    let base = stem.rsplit(['/', '\\']).next().unwrap_or(stem);
    if stem == name && without_extension(name) != name {
        return base.to_owned();
    }
    let (start, after) = base.split_once('.').unwrap_or((base, ""));
    let end = after.find('_').and_then(|at| after.get(at..));
    format!("{start}{}", end.unwrap_or(""))
}

impl Image {
    /// `ReadRawImageFile`: the image that a file holds, told by what is in it. One without a mark
    /// is a picture of Quake's.
    fn of_file(bytes: &[u8], palette: &Palette) -> Option<Self> {
        use image::ImageFormat as Format;
        const MARKS: [(&[u8], Format); 4] = [
            (b"\x89PNG", Format::Png),
            (b"\xff\xd8\xff", Format::Jpeg),
            (b"BM", Format::Bmp),
            (b"DDS ", Format::Dds),
        ];
        let marked = MARKS.iter().find(|(mark, _)| bytes.starts_with(mark));
        if let Some(image) = marked.and_then(|(_, format)| decode(bytes, *format)) {
            return Some(image);
        }
        if let Some(blocks) = dds_of_ktx(bytes) {
            return decode(&blocks, Format::Dds);
        }
        if is_targa(bytes)
            && let Some(image) = decode(bytes, Format::Tga)
        {
            return Some(image);
        }
        // Colour 255 is a hole, and a black one, for a filter may show what colour it has.
        let holed = |index, [r, g, b]: [u8; RGB]| match index {
            CHANNEL_MAX => [0; RGBA_BYTES],
            _ => [r, g, b, CHANNEL_MAX],
        };
        pcx_image(bytes, holed).or_else(|| {
            let picture = QPic::parse(bytes).ok()?;
            Some(palette.pic_image(&picture))
        })
    }

    /// Multiplies the colours by the alpha.
    fn multiply_alpha(&mut self) {
        for [r, g, b, alpha] in self.rgba.as_chunks_mut().0 {
            for channel in [r, g, b] {
                let product = u16::from(*channel).saturating_mul(u16::from(*alpha));
                let share = product.checked_div(u16::from(CHANNEL_MAX));
                *channel = share.and_then(|n| u8::try_from(n).ok()).unwrap_or(0);
            }
        }
    }

    fn make_solid(&mut self) {
        for [_, _, _, alpha] in self.rgba.as_chunks_mut().0 {
            *alpha = CHANNEL_MAX;
        }
    }
}

/// Whether `bytes` start as a TGA file does: which has no mark, so its fields must make sense.
fn is_targa(bytes: &[u8]) -> bool {
    const HEADER: usize = 18;
    const KIND: usize = 2;
    const DEPTH: usize = 16;
    const KINDS: [u8; 6] = [1, 2, 3, 9, 10, 11];
    const DEPTHS: [u8; 4] = [8, 16, 24, 32];
    let field = |at: usize| bytes.get(at).copied().unwrap_or(0);
    bytes.len() >= HEADER
        && field(1) <= 1
        && KINDS.contains(&field(KIND))
        && DEPTHS.contains(&field(DEPTH))
}

/// `Image_ReadKTXFile`: the blocks of the first image in a `.ktx` file as a `.dds` file has them,
/// whose header is of the same numbers. `None` for a file of another kind, or whose image is no
/// blocks of S3's.
fn dds_of_ktx(bytes: &[u8]) -> Option<Vec<u8>> {
    const MARK: &[u8] = b"\xabKTX 11\xbb\r\n\x1a\n";
    /// The numbers of the header after the mark.
    const NUMBERS: usize = 13;
    const IN_ORDER: u32 = 0x0403_0201;
    const KINDS: [(u32, [u8; 4]); 4] = [
        (0x83f0, *b"DXT1"),
        (0x83f1, *b"DXT1"),
        (0x83f2, *b"DXT3"),
        (0x83f3, *b"DXT5"),
    ];
    const DDS_NUMBERS: usize = 31;
    let rest = bytes.strip_prefix(MARK)?;
    let words = rest.as_chunks::<{ size_of::<u32>() }>().0;
    let number = |at: usize| words.get(at).copied().map(u32::from_le_bytes);
    let [
        Some(order),
        Some(kind),
        Some(width),
        Some(height),
        Some(faces),
        Some(keys),
    ] = [0, 4, 6, 7, 10, 12].map(number)
    else {
        return None;
    };
    let (_, name) = KINDS.iter().find(|(known, _)| *known == kind)?;
    if order != IN_ORDER || faces != 1 {
        return None;
    }
    // The size of the largest image is before it.
    let start = NUMBERS
        .checked_add(1)?
        .checked_mul(size_of::<u32>())?
        .checked_add(usize::try_from(keys).ok()?)?;
    let mut header = [0; DDS_NUMBERS];
    for (at, value) in [
        (0, 124),
        (1, 0x1007),
        (2, height),
        (3, width),
        (18, 32),
        (19, 4),
        (20, u32::from_le_bytes(*name)),
        (26, 0x1000),
    ] {
        *header.get_mut(at)? = value;
    }
    let mut dds = b"DDS ".to_vec();
    dds.extend(header.into_iter().flat_map(u32::to_le_bytes));
    dds.extend(rest.get(start..)?);
    Some(dds)
}

#[cfg(test)]
mod tests;

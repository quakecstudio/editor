// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/image.c, Image_LocateHighResTexture, Image_FixupImageSize, ReadRawImageFile
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/wad.c, W_GetTexture, W_ConvertWAD3Texture

//! The images of a game of FTEQW's engine, found by their names (FTEMAT-7).

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use qs_wad::texture::Palette as WadPalette;
use qs_wad::{MapWad, QPic, WAD_TYP_MIPTEX, WAD_TYP_QPIC, Wad};

use crate::material::{Alpha, ImageUse, without_extension};
use crate::mesh::{Image, Palette, mip_levels, notexture_image};
use crate::picture::pcx_image;
use crate::{CHANNEL_MAX, RGB, RGBA_BYTES};

/// The files of a game, as its images and fonts are looked for.
pub trait GameFiles {
    fn read(&self, name: &str) -> Option<Vec<u8>>;

    /// How deep in the search path `name` is, the smaller the sooner; `None` when it is not there.
    fn depth(&self, name: &str) -> Option<usize>;

    /// A font of the system's, by the name of its file.
    fn system_font(&self, _name: &str) -> Option<Vec<u8>> {
        None
    }
}

/// Whether an image is also kept at smaller sizes, for what is far away.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Levels {
    /// The one size of what is drawn over the view.
    #[default]
    One,
    Mipmapped,
}

/// An image that is ready to be drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaintImage {
    /// The largest first.
    pub(crate) levels: Vec<Image>,
    /// The size that a program is told, which is that of the picture it takes the place of.
    pub size: [u32; 2],
}

impl PaintImage {
    /// `image` as it is.
    #[must_use]
    pub fn new(image: Image) -> Self {
        Self {
            size: [image.width, image.height],
            levels: vec![image],
        }
    }

    pub(crate) fn largest(&self) -> Option<&Image> {
        self.levels.first()
    }

    fn with_levels(mut self, levels: Levels) -> Self {
        match levels {
            Levels::One => {}
            Levels::Mipmapped => {
                if let Some(image) = self.levels.first() {
                    self.levels = mip_levels(image);
                }
            }
        }
        self
    }
}

/// How an image is asked for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Asked {
    name: String,
    folders: String,
    alpha: Alpha,
    levels: Levels,
}

/// The images of a game by their names.
pub struct GameImages {
    files: Rc<dyn GameFiles>,
    palette: Palette,
    /// `gfx.wad`, and the wads of textures that the map names.
    pictures: Option<Vec<u8>>,
    textures: Vec<Vec<u8>>,
    found: HashMap<Asked, Option<Arc<PaintImage>>>,
    /// Those that a program has made, by name.
    given: HashMap<String, Arc<PaintImage>>,
    white: Arc<PaintImage>,
    black: Arc<PaintImage>,
    /// `missing_texture`.
    missing: Arc<PaintImage>,
}

impl GameImages {
    /// `r_imageextensions`, and no extension at all.
    const EXTENSIONS: [&str; 7] = [".dds", ".ktx", ".tga", ".png", ".jpg", ".pcx", ""];
    /// The file of the pictures.
    const PICTURES: &str = "gfx.wad";

    /// The images among `files`, whose 8-bit ones are in the colours of `palette`.
    #[must_use]
    pub fn new(files: Rc<dyn GameFiles>, palette: Palette) -> Self {
        let plain = |color: [u8; RGB]| {
            let [r, g, b] = color;
            Arc::new(PaintImage::new(Image {
                width: 1,
                height: 1,
                rgba: vec![r, g, b, CHANNEL_MAX],
            }))
        };
        Self {
            pictures: files.read(Self::PICTURES),
            files,
            missing: Arc::new(PaintImage::new(checker(&palette))),
            palette,
            textures: Vec::new(),
            found: HashMap::new(),
            given: HashMap::new(),
            white: plain([CHANNEL_MAX; RGB]),
            black: plain([0; RGB]),
        }
    }

    /// Takes in a wad of textures that the map names.
    pub fn add_textures(&mut self, wad: Vec<u8>) {
        self.textures.push(wad);
        self.found.clear();
    }

    /// `r_whiteimage`.
    pub(crate) fn white(&self) -> Arc<PaintImage> {
        Arc::clone(&self.white)
    }

    pub(crate) fn black(&self) -> Arc<PaintImage> {
        Arc::clone(&self.black)
    }

    /// `missing_texture`: what is drawn for an image that is not there.
    pub(crate) fn missing(&self) -> Arc<PaintImage> {
        Arc::clone(&self.missing)
    }

    pub(crate) const fn palette(&self) -> &Palette {
        &self.palette
    }

    pub(crate) fn files(&self) -> &dyn GameFiles {
        &*self.files
    }

    /// `R_LoadRawTexture`: `image` is the one of `name` from now on.
    pub fn give(&mut self, name: &str, image: Image) {
        self.given
            .insert(name.to_owned(), Arc::new(PaintImage::new(image)));
    }

    /// The image that `asked` names, which may be in one of `folders`; `None` when it is nowhere.
    pub(crate) fn image(
        &mut self,
        asked: &ImageUse,
        folders: &str,
        levels: Levels,
    ) -> Option<Arc<PaintImage>> {
        match asked.name.as_str() {
            ImageUse::WHITE => return Some(self.white()),
            ImageUse::BLACK => return Some(self.black()),
            _ => {}
        }
        if let Some(given) = self.given.get(&asked.name) {
            return Some(Arc::clone(given));
        }
        let key = Asked {
            name: asked.name.clone(),
            folders: folders.to_owned(),
            alpha: asked.alpha,
            levels,
        };
        if let Some(found) = self.found.get(&key) {
            return found.clone();
        }
        let image = self.read(&asked.name, folders).map(|mut image| {
            match asked.alpha {
                Alpha::Apart => {}
                Alpha::Multiplied => image.multiply_alpha(),
            }
            let size = self
                .original_size(&asked.name)
                .unwrap_or([image.width, image.height]);
            Arc::new(PaintImage {
                size,
                ..PaintImage::new(image).with_levels(levels)
            })
        });
        self.found.insert(key, image.clone());
        image
    }

    /// `Image_LoadHiResTextureWorker`: the image `name`.
    fn read(&self, name: &str, folders: &str) -> Option<Image> {
        let file = self.locate(name, folders);
        file.and_then(|file| self.files.read(&file))
            .and_then(|bytes| Image::of_file(&bytes, &self.palette))
            .or_else(|| self.of_wads(without_extension(name)))
    }

    /// `Image_LocateHighResTexture`: the file of the image `name`, which may be several names with
    /// `:` between them, and may be in one of `folders`, with `:` between them too.
    fn locate(&self, name: &str, folders: &str) -> Option<String> {
        let mut best: Option<(usize, String)> = None;
        let mut consider = |file: String| {
            if let Some(depth) = self.files.depth(&file)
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
                    for folder in folders.split(':').filter(|folder| !folder.is_empty()) {
                        if !base.is_empty() {
                            let file = format!("{form}{folder}/{base}");
                            extended(file).into_iter().for_each(&mut consider);
                        }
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

    /// `W_GetTexture`: the image `name` of `gfx.wad`, or of a wad of the map.
    fn of_wads(&self, name: &str) -> Option<Image> {
        let picture = name
            .strip_prefix("gfx/")
            .or_else(|| name.strip_prefix("wad/"))
            .and_then(|name| self.picture(name));
        picture.or_else(|| self.texture(name))
    }

    /// The lump `name` of `gfx.wad`.
    pub(crate) fn lump(&self, name: &str) -> Option<&[u8]> {
        let wad = Wad::read(self.pictures.as_deref()?).ok()?;
        let lump = wad.find(name.as_bytes()).ok()?;
        wad.data(lump).ok()
    }

    /// The lump `name` when it is of `kind`, one of the `WAD_TYP_` constants.
    fn lump_of(&self, name: &str, kind: u8) -> Option<&[u8]> {
        let wad = Wad::read(self.pictures.as_deref()?).ok()?;
        let lump = wad.find(name.as_bytes()).ok()?;
        (lump.lump_type == kind).then(|| wad.data(lump).ok())?
    }

    /// The lump `name` when it is a picture of Quake's and nothing else.
    pub(crate) fn exact_picture(&self, name: &str) -> Option<Image> {
        let (size, pixels, after) = header_and_pixels(self.lump_of(name, WAD_TYP_QPIC)?)?;
        after
            .is_empty()
            .then(|| self.palette.with_holes(size, pixels))
    }

    /// The lump `name` when it is a sheet of characters, which some have made a picture of.
    pub(crate) fn character_lump(&self, name: &str) -> Option<Image> {
        let plain = self.lump_of(name, WAD_TYP_MIPTEX);
        let pixels = plain.or_else(|| self.lump_of(name, WAD_TYP_QPIC)?.get(PICTURE_HEADER..))?;
        (pixels.len() == CHARACTERS).then(|| self.palette.sheet(pixels))
    }

    /// The lump `name` when it is a font of Half-Life's.
    pub(crate) fn half_life_font(&self, name: &str) -> Option<&[u8]> {
        self.lump_of(name, WAD_TYP_HLFONT)
    }

    fn picture(&self, name: &str) -> Option<Image> {
        let data = self.lump(name)?;
        if name == "conchars" {
            let headless = match data.len().checked_sub(PICTURE_HEADER) {
                Some(CHARACTERS) => data.get(PICTURE_HEADER..),
                _ => Some(data),
            };
            if let Some(pixels) = headless.filter(|pixels| pixels.len() == CHARACTERS) {
                return Some(self.palette.sheet(pixels));
            }
        }
        let (size, pixels, after) = header_and_pixels(data)?;
        match after.len() {
            0 => Some(self.palette.with_holes(size, pixels)),
            HALF_LIFE_WAD_EXTRA => {
                let palette = after.get(HALF_LIFE_WAD_EXTRA.checked_sub(PALETTE)?..)?;
                Some(in_its_palette(size, pixels, |index| {
                    let [r, g, b] = color_of(palette, index);
                    let alpha = if index == CHANNEL_MAX { 0 } else { CHANNEL_MAX };
                    [r, g, b, alpha]
                }))
            }
            _ => None,
        }
    }

    /// `W_ConvertWAD3Texture`: the texture `name` of the first wad that has it.
    fn texture(&self, name: &str) -> Option<Image> {
        let name = name.strip_prefix("textures/").unwrap_or(name);
        let name = name.replace('*', "#");
        self.textures.iter().find_map(|wad| {
            let wad = MapWad::read(wad).ok()?;
            let texture = wad.texture(name.as_bytes())?;
            let size = [texture.width, texture.height];
            let own = texture
                .palette
                .map(|palette| Palette::from(&WadPalette::from_wad3(palette)));
            let palette = own.as_ref().unwrap_or(&self.palette);
            let [r, g, b, _] = palette.rgba(CHANNEL_MAX);
            let last = [r, g, b];
            let color = |index| {
                let color = palette.rgba(index);
                let [red, ..] = color;
                if !texture.name.starts_with(b"{") {
                    color
                } else if last == [CHANNEL_MAX; RGB] {
                    // Glass: white, as solid as its colour is red.
                    [CHANNEL_MAX, CHANNEL_MAX, CHANNEL_MAX, red]
                } else if last != [0, 0, CHANNEL_MAX] {
                    // A decal in one colour, the last.
                    [r, g, b, CHANNEL_MAX.saturating_sub(red)]
                } else if index == CHANNEL_MAX {
                    [0; RGBA_BYTES]
                } else {
                    color
                }
            };
            Some(in_its_palette(size, texture.pixels, color))
        })
    }

    /// `Image_FixupImageSize`: the size of the picture that the image `name` takes the place of.
    fn original_size(&self, name: &str) -> Option<[u32; 2]> {
        let short = name.strip_prefix("gfx/")?;
        if let Some(lump) = self.lump(short) {
            let (size, _, after) = header_and_pixels(lump)?;
            return after.is_empty().then_some(size);
        }
        let file = match name.get(without_extension(name).len()..) {
            Some(".lmp") => name.to_owned(),
            Some("") => format!("{name}.lmp"),
            _ => return None,
        };
        let bytes = self.files.read(&file)?;
        let (size, _, after) = header_and_pixels(&bytes)?;
        after.is_empty().then_some(size)
    }
}

/// The bytes of the width and the height before the pixels of a picture.
const PICTURE_HEADER: usize = 8;
/// The pixels of `conchars`, 128 by 128, and how wide a sheet of characters may be.
const CHARACTERS: usize = 128 * 128;
const SHEET_HEIGHT: u32 = 128;
const HEXEN2_CHARACTERS: usize = 256 * 128;
/// `TYP_HLFONT`: the kind of a lump that is a font of Half-Life's.
const WAD_TYP_HLFONT: u8 = 70;
/// The bytes of a palette.
const PALETTE: usize = 768;
/// What Half-Life has behind the pixels of a picture: in its wads, and in files of their own.
const HALF_LIFE_WAD_EXTRA: usize = 4 + PALETTE;
const HALF_LIFE_FILE_EXTRA: usize = 2 + PALETTE;
/// The least size of a picture's file, and the one smaller that Hexen II has.
const LEAST_PICTURE: [u32; 2] = [3, 4];
const HEXEN2S_LINE: [u32; 2] = [26, 1];

/// `r_notexture_mip` in the colours of `palette`.
fn checker(palette: &Palette) -> Image {
    let mut image = notexture_image();
    for texel in image.rgba.as_chunks_mut::<RGBA_BYTES>().0 {
        let is_dark = texel.iter().take(RGB).all(|channel| *channel == 0);
        *texel = palette.rgba(if is_dark { 0 } else { CHANNEL_MAX });
    }
    image
}

/// `name` without an extension that images are known by.
fn without_known_extension(name: &str) -> &str {
    let stem = without_extension(name);
    let extension = name.get(stem.len()..).unwrap_or("");
    let mut known = GameImages::EXTENSIONS.iter().chain(&[".lmp", ".wal"]);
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

/// The size, the pixels and what follows them of a picture's bytes.
fn header_and_pixels(bytes: &[u8]) -> Option<([u32; 2], &[u8], &[u8])> {
    let (header, rest) = bytes.split_first_chunk::<PICTURE_HEADER>()?;
    let [w0, w1, w2, w3, h0, h1, h2, h3] = *header;
    let size = [
        u32::from_le_bytes([w0, w1, w2, w3]),
        u32::from_le_bytes([h0, h1, h2, h3]),
    ];
    let [width, height] = size;
    let count = usize::try_from(width.checked_mul(height)?).ok()?;
    let (pixels, after) = rest.split_at_checked(count)?;
    Some((size, pixels, after))
}

fn in_its_palette(
    [width, height]: [u32; 2],
    pixels: &[u8],
    color: impl Fn(u8) -> [u8; RGBA_BYTES],
) -> Image {
    let texels = usize::try_from(width.saturating_mul(height)).unwrap_or(0);
    let mut rgba: Vec<u8> = pixels.iter().flat_map(|index| color(*index)).collect();
    rgba.resize(texels.saturating_mul(RGBA_BYTES), 0);
    Image {
        width,
        height,
        rgba,
    }
}

/// Colour `index` of `palette`, red, green and blue bytes.
fn color_of(palette: &[u8], index: u8) -> [u8; RGB] {
    let colors = palette.as_chunks::<RGB>().0;
    colors.get(usize::from(index)).copied().unwrap_or_default()
}

impl Palette {
    /// A picture whose colour 255 is a hole.
    fn with_holes(&self, [width, height]: [u32; 2], pixels: &[u8]) -> Image {
        self.pic_image(&QPic {
            width: usize::try_from(width).unwrap_or(0),
            height: usize::try_from(height).unwrap_or(0),
            pixels,
        })
    }

    /// A sheet of characters, whose colour 0 is a hole.
    pub(crate) fn sheet(&self, pixels: &[u8]) -> Image {
        let width = u32::try_from(pixels.len())
            .ok()
            .and_then(|count| count.checked_div(SHEET_HEIGHT));
        in_its_palette([width.unwrap_or(0), SHEET_HEIGHT], pixels, |index| {
            if index == 0 {
                [0; RGBA_BYTES]
            } else {
                self.rgba(index)
            }
        })
    }
}

impl Image {
    /// `ReadRawImageFile`: the image that a file holds, told by what is in it. One without a mark
    /// is a picture of Quake's or Half-Life's, or a sheet of characters.
    pub(crate) fn of_file(bytes: &[u8], palette: &Palette) -> Option<Self> {
        use image::ImageFormat as Format;
        let decode = |format| {
            let image = image::load_from_memory_with_format(bytes, format).ok()?;
            let rgba = image.to_rgba8();
            Some(Self {
                width: rgba.width(),
                height: rgba.height(),
                rgba: rgba.into_raw(),
            })
        };
        const MARKS: [(&[u8], Format); 4] = [
            (b"\x89PNG", Format::Png),
            (b"\xff\xd8\xff", Format::Jpeg),
            (b"BM", Format::Bmp),
            (b"DDS ", Format::Dds),
        ];
        let marked = MARKS.iter().find(|(mark, _)| bytes.starts_with(mark));
        if let Some(image) = marked.and_then(|(_, format)| decode(*format)) {
            return Some(image);
        }
        if is_targa(bytes)
            && let Some(image) = decode(Format::Tga)
        {
            return Some(image);
        }
        // Colour 255 is a hole, and a black one, for a filter may show what colour it has.
        let holed = |index, [r, g, b]: [u8; RGB]| match index {
            CHANNEL_MAX => [0; RGBA_BYTES],
            _ => [r, g, b, CHANNEL_MAX],
        };
        if let Some(image) = pcx_image(bytes, holed) {
            return Some(image);
        }
        Self::of_unmarked(bytes, palette)
    }

    fn of_unmarked(bytes: &[u8], palette: &Palette) -> Option<Self> {
        if let Some((size, pixels, after)) = header_and_pixels(bytes) {
            let is_large = size
                .iter()
                .zip(LEAST_PICTURE)
                .all(|(size, least)| *size >= least);
            match after.len() {
                0 if is_large || size == HEXEN2S_LINE => {
                    return Some(palette.with_holes(size, pixels));
                }
                // FTE takes red for blue here.
                HALF_LIFE_FILE_EXTRA if is_large => {
                    let own = after.get(2..)?;
                    return Some(in_its_palette(size, pixels, |index| {
                        let [r, g, b] = color_of(own, index);
                        [b, g, r, CHANNEL_MAX]
                    }));
                }
                _ => {}
            }
        }
        matches!(bytes.len(), CHARACTERS | HEXEN2_CHARACTERS).then(|| palette.sheet(bytes))
    }

    /// Multiplies the colours by the alpha.
    pub(crate) fn multiply_alpha(&mut self) {
        for [r, g, b, alpha] in self.rgba.as_chunks_mut().0 {
            for channel in [r, g, b] {
                let product = u16::from(*channel).saturating_mul(u16::from(*alpha));
                let share = product.checked_div(u16::from(CHANNEL_MAX));
                *channel = share.and_then(|n| u8::try_from(n).ok()).unwrap_or(0);
            }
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

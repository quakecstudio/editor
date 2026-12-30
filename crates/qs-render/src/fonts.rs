// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_font.c, Font_LoadFont, Font_LoadDefaultConchars, Font_LoadReplacementConchars, Font_LoadHexen2Conchars, Font_LoadFallbackConchars, Font_CopyGlyph, Font_GetChar, Font_TryLoadGlyph, Font_DrawScaleChar

//! The characters of FTEQW's fonts (FTEMAT-8).
//!
//! A font has faces, which are files that characters are read from, and a sheet of 256 characters.
//! Each character is found when it is first asked for, and is kept on a page with others.

use std::collections::HashMap;
use std::sync::Arc;

use qc_builtins::fte::funstring::Drawn;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qs_bytes::atof::strtod;
use qs_sim::client_program::Font;

use crate::images::{GameImages, Levels, PaintImage};
use crate::material::{Alpha, Filter, ImageUse, without_extension};
use crate::mesh::{Image, Palette};
use crate::{CHANNEL_MAX, RGB, RGBA_BYTES};

mod codepage;
mod faces;
mod pages;
mod placeholder;

use codepage::Format;
use faces::Face;
pub(crate) use pages::PageNumber;
use pages::Pages;

/// `FONT_MAXCHARS`, and what is shown for a character beyond it.
const MOST_CHARACTERS: u32 = 0x0011_0000;
const REPLACEMENT: u32 = 0xfffd;
const NO_BREAK_SPACE: u32 = 0xa0;
const SPACE: u32 = 0x20;
const TAB: u32 = 0x09;
const LINE_END: u32 = 0x0a;
const RETURN: u32 = 0x0d;
/// Quake's own characters, from its sheet.
const QUAKES: core::ops::RangeInclusive<u32> = 0xe000..=0xe0ff;
/// The characters that are pictures of the status bar.
const PICTURES: core::ops::RangeInclusive<u32> = 0xe100..=0xe1ff;
/// The characters that are pictures of who killed whom.
const TRACKERS: core::ops::RangeInclusive<u32> = 0xe200..=0xe2ff;
/// The highest and the widest picture of a character.
const LARGEST_PICTURE: u32 = 64;
/// How many characters a sheet has across and down.
const SHEET: u8 = 16;
/// One of them on it.
const CELL: f32 = 0.0625;

/// What a character is drawn from.
#[derive(Clone, Debug)]
pub(crate) enum GlyphImage {
    /// It is not seen.
    Nothing,
    Page(PageNumber),
    Sheet(Arc<PaintImage>),
}

/// Whose colours a character has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum GlyphColors {
    /// Those of the text.
    #[default]
    Texts,
    /// `CHARF_FORCEWHITE`: its own.
    Own,
}

/// A character of a font at its size, in pixels.
#[derive(Clone, Debug)]
pub(crate) struct Glyph {
    pub(crate) image: GlyphImage,
    /// The upper left and the lower right corner on the image.
    pub(crate) texture: [[f32; 2]; 2],
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) size: [i32; 2],
    /// How far after it the next one starts.
    pub(crate) advance: i32,
    pub(crate) colors: GlyphColors,
}

impl Glyph {
    /// One that is not seen, but takes room.
    const fn unseen(advance: i32) -> Self {
        Self {
            image: GlyphImage::Nothing,
            texture: [[0.0; 2]; 2],
            left: 0,
            top: 0,
            size: [0; 2],
            advance,
            colors: GlyphColors::Texts,
        }
    }
}

/// A character's pixels and how it stands in a line, before it has a place on a page.
struct Shape {
    image: Image,
    left: i32,
    top: i32,
    advance: i32,
    colors: GlyphColors,
}

/// A character as it is drawn in a text.
pub(crate) struct Shown {
    pub(crate) glyph: Glyph,
    /// How high the characters of its font are.
    pub(crate) height: i32,
    /// What the colour of the text is multiplied by.
    pub(crate) tint: [f32; RGB],
}

/// What tells two fonts apart.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct FontKey {
    face: Vec<u8>,
    height: i32,
    outline: i32,
}

/// The fonts in use, and the pages of their characters.
pub(crate) struct Fonts {
    /// `r_font_linear`.
    filter: Filter,
    fonts: HashMap<FontKey, LoadedFont>,
    /// `fontplanes.defaultfont`.
    usual_sheet: Option<Arc<PaintImage>>,
    pages: Pages,
}

impl Fonts {
    pub(crate) fn new(filter: Filter) -> Self {
        Self {
            filter,
            fonts: HashMap::new(),
            usual_sheet: None,
            pages: Pages::default(),
        }
    }

    pub(crate) const fn filter(&self) -> Filter {
        self.filter
    }

    /// The image of a page, `None` when it is gone.
    pub(crate) fn page(&mut self, number: PageNumber) -> Option<Arc<PaintImage>> {
        self.pages.image(number)
    }

    /// Forgets the oldest pages, when nothing is being drawn from them.
    pub(crate) fn end_frame(&mut self) {
        self.pages.forget_oldest();
    }

    /// The character `drawn` of `font`.
    pub(crate) fn character(
        &mut self,
        images: &mut GameImages,
        font: &Font,
        drawn: Drawn,
    ) -> Shown {
        let key = FontKey {
            face: font.face.clone(),
            height: font.height,
            outline: font.outline,
        };
        if !self.fonts.contains_key(&key) {
            let names = String::from_utf8_lossy(&font.face);
            let loaded = LoadedFont::load(&names, &key, self, images);
            self.fonts.insert(key.clone(), loaded);
        }
        let Some(loaded) = self.fonts.get_mut(&key) else {
            return Shown {
                glyph: Glyph::unseen(font.height),
                height: font.height,
                tint: LoadedFont::WHITE,
            };
        };
        let mut store = Store {
            images,
            pages: &mut self.pages,
        };
        if drawn.is_second_set() {
            if let Some(second) = &mut loaded.second {
                return second.shown(drawn.code, second.tint, &mut store);
            }
            if !QUAKES.contains(&drawn.code) {
                return loaded.shown(drawn.code, loaded.second_tint, &mut store);
            }
        }
        loaded.shown(drawn.code, loaded.tint, &mut store)
    }

    /// `Font_LoadDefaultConchars`: the sheet of a font that has none of its own.
    fn usual_sheet(&mut self, images: &mut GameImages) -> Arc<PaintImage> {
        /// The sheets of Quake, Quake II and Quake III.
        const SHEETS: [&str; 3] = [
            "gfx/conchars.lmp",
            "pics/conchars.pcx",
            "gfx/2d/bigchars.tga",
        ];
        if let Some(sheet) = &self.usual_sheet {
            return Arc::clone(sheet);
        }
        let sheet = SHEETS
            .iter()
            .find_map(|name| images.image(&multiplied(name), "", Levels::One))
            .or_else(|| hexen2_sheet(images))
            .unwrap_or_else(|| {
                Arc::new(PaintImage::new(
                    built_in_sheet(images.palette()).unwrap_or_default(),
                ))
            });
        self.usual_sheet = Some(Arc::clone(&sheet));
        sheet
    }
}

/// The image `name`, whose colours are multiplied by its alpha.
fn multiplied(name: &str) -> ImageUse {
    ImageUse {
        alpha: Alpha::Multiplied,
        ..ImageUse::new(name)
    }
}

/// `Font_LoadHexen2Conchars`: Hexen II's characters, which are 32 across, in the order of Quake's.
fn hexen2_sheet(images: &GameImages) -> Option<Arc<PaintImage>> {
    const FILE: &str = "gfx/menu/conchars.lmp";
    const ACROSS: usize = 32;
    const SIDE: usize = 8;
    /// The second set, whose first are Quake's drawings of the characters from 128 to 159.
    const DRAWINGS: core::ops::Range<usize> = 128..160;
    let bytes = images.files().read(FILE)?;
    let mut pixels = Vec::new();
    let sheet = usize::from(SHEET);
    for line in 0..sheet.saturating_mul(SIDE) {
        for column in 0..sheet.saturating_mul(SIDE) {
            let (row, y) = (line.checked_div(SIDE)?, line.checked_rem(SIDE)?);
            let (across, x) = (column.checked_div(SIDE)?, column.checked_rem(SIDE)?);
            let character = row.saturating_mul(sheet).saturating_add(across);
            let from = if DRAWINGS.contains(&character) {
                character.saturating_add(DRAWINGS.start)
            } else {
                character
            };
            let down = from.checked_div(ACROSS)?.saturating_mul(SIDE);
            let start = from.checked_rem(ACROSS)?.saturating_mul(SIDE);
            let stride = ACROSS.saturating_mul(SIDE);
            let at = down.saturating_add(y).saturating_mul(stride);
            let at = at.saturating_add(start).saturating_add(x);
            pixels.push(bytes.get(at).copied().unwrap_or(0));
        }
    }
    Some(Arc::new(PaintImage::new(images.palette().sheet(&pixels))))
}

/// `Font_LoadFallbackConchars`: FTE's own characters.
pub(crate) fn built_in_sheet(palette: &Palette) -> Option<Image> {
    const SHEET_FILE: &[u8] = include_bytes!("../assets/charset.tga");
    /// What is drawn for the ends and the middle of a bar, its mark and an arrow.
    const COPIES: [(u8, u8); 5] = [
        (b'[', 128),
        (b'-', 129),
        (b']', 130),
        (b'|', 131),
        (b'>', 13),
    ];
    let mut image = Image::of_file(SHEET_FILE, palette)?;
    for texel in image.rgba.as_chunks_mut::<RGBA_BYTES>().0 {
        let [shade, ..] = *texel;
        *texel = [shade; RGBA_BYTES];
    }
    for (from, to) in COPIES {
        image.copy_cell(from, to);
    }
    Some(image)
}

impl Image {
    /// `Font_CopyGlyph`: character `from` of a sheet is drawn for `to` too.
    fn copy_cell(&mut self, from: u8, to: u8) {
        let side = self.width.checked_div(u32::from(SHEET)).unwrap_or(0);
        let corner = |character: u8| {
            let (row, column) = (
                character.wrapping_shr(4),
                character & (SHEET.wrapping_sub(1)),
            );
            [column, row].map(|cell| u32::from(cell).saturating_mul(side))
        };
        let ([from_x, from_y], [to_x, to_y]) = (corner(from), corner(to));
        for y in 0..side {
            for x in 0..side {
                let texel = self.texel(from_x.saturating_add(x), from_y.saturating_add(y));
                self.set_texel(to_x.saturating_add(x), to_y.saturating_add(y), texel);
            }
        }
    }

    fn texel_at(&self, x: u32, y: u32) -> Option<usize> {
        let is_inside = x < self.width && y < self.height;
        let at = y.checked_mul(self.width)?.checked_add(x)?;
        is_inside.then(|| usize::try_from(at).ok()).flatten()
    }

    /// The texel at `x` and `y`, clear beyond the edges.
    fn texel(&self, x: u32, y: u32) -> [u8; RGBA_BYTES] {
        let texels = self.rgba.as_chunks().0;
        let texel = self.texel_at(x, y).and_then(|at| texels.get(at));
        texel.copied().unwrap_or_default()
    }

    fn set_texel(&mut self, x: u32, y: u32, texel: [u8; RGBA_BYTES]) {
        let at = self.texel_at(x, y);
        let texels = self.rgba.as_chunks_mut().0;
        if let Some(slot) = at.and_then(|at| texels.get_mut(at)) {
            *slot = texel;
        }
    }

    /// An image all of `texel`.
    fn filled(width: u32, height: u32, texel: [u8; RGBA_BYTES]) -> Self {
        let count = usize::try_from(width.saturating_mul(height)).unwrap_or(0);
        Self {
            width,
            height,
            rgba: vec![texel; count].into_flattened(),
        }
    }
}

/// Where a font's characters come from while they are found.
struct Store<'a> {
    images: &'a GameImages,
    pages: &'a mut Pages,
}

/// The name of a font, taken apart.
#[derive(Clone, Debug, PartialEq)]
struct FontName<'a> {
    faces: &'a str,
    tint: [f32; RGB],
    format: Option<Format>,
    /// How wide the characters of a sheet are, 1 when they are as wide as high.
    aspect: f32,
    /// The font of the second set of characters.
    second: Option<&'a str>,
}

impl<'a> FontName<'a> {
    fn read(name: &'a str) -> Self {
        let (first, second) = name
            .split_once(':')
            .map_or((name, None), |(first, second)| (first, Some(second)));
        let (faces, words) = first.split_once('?').unwrap_or((first, ""));
        let mut read = Self {
            faces,
            tint: LoadedFont::WHITE,
            format: None,
            aspect: 1.0,
            second,
        };
        for word in words.split('&') {
            if let Some(color) = word.strip_prefix("col=") {
                read.tint = three_numbers(color);
            } else if let Some(format) = word.strip_prefix("fmt=") {
                read.format = Format::of_letter(format);
            } else if let Some(aspect) = word.strip_prefix("aspect=") {
                read.aspect = double_to_float(strtod(aspect.as_bytes()).0);
            }
        }
        read
    }
}

/// Three numbers, with a comma, a space or both between them.
fn three_numbers(text: &str) -> [f32; RGB] {
    let mut rest = text.as_bytes();
    [(); RGB].map(|()| {
        let (number, taken) = strtod(rest);
        rest = rest.get(taken..).unwrap_or_default();
        rest = rest.strip_prefix(b",").unwrap_or(rest);
        rest = rest.strip_prefix(b" ").unwrap_or(rest);
        double_to_float(number)
    })
}

/// A sheet of characters, and which of them a font takes from it.
struct Sheet {
    image: Arc<PaintImage>,
    format: Format,
    /// How far after each the next one starts.
    advance: i32,
    /// How many characters it has across and down, and how large one is on the image.
    has: SheetHas,
}

/// Which characters are taken from a sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SheetHas {
    All,
    /// Quake's own alone, for the faces have the others.
    QuakesOwn,
}

impl Sheet {
    /// The character `code` at `height`.
    fn glyph(&self, code: u32, height: i32) -> Option<Glyph> {
        if self.has == SheetHas::QuakesOwn && !QUAKES.contains(&code) {
            return None;
        }
        let cell = self.format.cell(code)?;
        let (row, column) = (cell.wrapping_shr(4), cell & SHEET.wrapping_sub(1));
        let corner = [column, row].map(|at| f32::from(at) * CELL);
        Some(Glyph {
            image: GlyphImage::Sheet(Arc::clone(&self.image)),
            texture: [corner, corner.map(|at| at + CELL)],
            size: [height; 2],
            ..Glyph::unseen(self.advance)
        })
    }
}

/// `font_t`: a font at one size.
struct LoadedFont {
    height: i32,
    outline: u32,
    tint: [f32; RGB],
    /// `alttint`: the colour of the second set of characters.
    second_tint: [f32; RGB],
    /// `alt`: the font of the second set, when it has one of its own.
    second: Option<Box<Self>>,
    faces: Vec<Face>,
    sheet: Sheet,
    known: HashMap<u32, Glyph>,
}

impl LoadedFont {
    const WHITE: [f32; RGB] = [1.0; RGB];
    /// Quake's brown.
    const SECOND_TINT: [f32; RGB] = [1.16, 0.54, 0.41];
    /// `MAXOUTLINE`.
    const WIDEST_OUTLINE: u32 = 4;
    /// The folders that a sheet may be in.
    const FOLDERS: &str = "fonts:charsets";
    /// `gfx.wad`'s sheet.
    const CHARACTERS: &str = "conchars";

    /// `Font_LoadFont`: the font `name` at the size of `key`.
    fn load(name: &str, key: &FontKey, fonts: &mut Fonts, images: &mut GameImages) -> Self {
        let name = FontName::read(name);
        let mut second_tint = Self::SECOND_TINT;
        let mut second = None;
        if let Some(other) = name.second {
            if let Some(color) = other.strip_prefix("?col=") {
                second_tint = three_numbers(color);
            } else {
                let font = Self::load(other, key, fonts, images);
                second_tint = font.tint;
                second = Some(Box::new(font));
            }
        }
        let mut faces = Vec::new();
        let mut known = HashMap::new();
        let mut own_sheet = None;
        // Whether the sheet is of a font that says where on it each character is.
        let mut laid_out = None;
        for face in name.faces.split(',').filter(|face| !face.is_empty()) {
            let is_found = match name.format {
                None => {
                    if let Some(sheet) = faces::read_kex(face, key.height, images, &mut known) {
                        laid_out.get_or_insert(sheet);
                        true
                    } else {
                        let found = Face::scalable(face, key.height, images.files());
                        let is_found = found.is_some();
                        faces.extend(found);
                        is_found
                    }
                }
                Some(Format::Strip) => {
                    let found = Face::strip(face, images);
                    let is_found = found.is_some();
                    faces.extend(found);
                    is_found
                }
                Some(_) => false,
            };
            let extension = face.get(without_extension(face).len()..).unwrap_or("");
            let is_scalable = [".ttf", ".otf"]
                .iter()
                .any(|known| known.eq_ignore_ascii_case(extension));
            if !is_found && !is_scalable && own_sheet.is_none() && laid_out.is_none() {
                own_sheet = images.image(&multiplied(face), Self::FOLDERS, Levels::One);
                if own_sheet.is_none() {
                    faces.extend(Face::of_lump(face, images));
                }
            }
        }
        let has_faces = !faces.is_empty() || laid_out.is_some();
        if !has_faces && own_sheet.is_none() && fonts.filter == Filter::Linear {
            faces.extend(Face::of_lump(Self::CHARACTERS, images));
        }
        let has = if faces.is_empty() && laid_out.is_none() {
            SheetHas::All
        } else {
            SheetHas::QuakesOwn
        };
        Self {
            height: key.height,
            outline: u32::try_from(key.outline)
                .unwrap_or(0)
                .min(Self::WIDEST_OUTLINE),
            tint: name.tint,
            second_tint,
            second,
            faces,
            sheet: Sheet {
                image: own_sheet.unwrap_or_else(|| fonts.usual_sheet(images)),
                format: name.format.unwrap_or_default(),
                advance: float_to_int(int_to_float(key.height) * name.aspect),
                has,
            },
            known,
        }
    }

    fn shown(&mut self, code: u32, tint: [f32; RGB], store: &mut Store<'_>) -> Shown {
        Shown {
            glyph: self.glyph(code, store),
            height: self.height,
            tint,
        }
    }

    /// `Font_GetCharIfLoaded`.
    fn known(&self, code: u32, pages: &Pages) -> Option<Glyph> {
        let glyph = self.known.get(&code)?;
        match glyph.image {
            GlyphImage::Page(page) if !pages.has(page) => None,
            GlyphImage::Page(_) | GlyphImage::Nothing | GlyphImage::Sheet(_) => Some(glyph.clone()),
        }
    }

    /// `Font_GetChar`: the character `code`, or what stands for it.
    fn glyph(&mut self, code: u32, store: &mut Store<'_>) -> Glyph {
        let mut code = if code > MOST_CHARACTERS {
            REPLACEMENT
        } else {
            code
        };
        if TRACKERS.contains(&code) {
            code = u32::from(b'?');
        }
        let asked = code;
        if let Some(known) = self.known(code, store.pages) {
            return known;
        }
        if code == NO_BREAK_SPACE
            && let Some(space) = self.known(SPACE, store.pages)
        {
            return space;
        }
        let mut found = self.find(code, store);
        for stand_in in [codepage::cyrillic, codepage::latin] {
            if found.is_none()
                && let Some(other) = stand_in(code)
            {
                code = other;
                found = self
                    .known(code, store.pages)
                    .or_else(|| self.find(code, store));
            }
        }
        let glyph = found.unwrap_or_else(|| {
            let shape = placeholder::shape(code, self.height);
            self.keep(shape, store.pages)
        });
        self.known.insert(asked, glyph.clone());
        glyph
    }

    /// `Font_TryLoadGlyph`: the character `code`, `None` when the font does not have it.
    fn find(&mut self, code: u32, store: &mut Store<'_>) -> Option<Glyph> {
        if let Some(glyph) = self.sheet.glyph(code, self.height) {
            return Some(glyph);
        }
        if PICTURES.contains(&code)
            && let Some(shape) = picture(code, self.height, store.images)
        {
            return Some(self.keep(shape, store.pages));
        }
        if matches!(code, TAB | LINE_END) {
            return Some(Glyph::unseen(self.height));
        }
        let height = self.height;
        let mut faces = self.faces.iter();
        if let Some(shape) = faces.find_map(|face| face.shape(code, height)) {
            return Some(self.keep(shape, store.pages));
        }
        // The end of a line is drawn as Quake's arrow.
        (code == RETURN)
            .then(|| self.sheet.glyph(QUAKES.start() | code, self.height))
            .flatten()
    }

    /// Puts `shape` on a page.
    fn keep(&self, shape: Shape, pages: &mut Pages) -> Glyph {
        let Shape {
            image,
            left,
            top,
            advance,
            colors,
        } = shape;
        let (image, texture, size) = pages.add(image, self.outline);
        Glyph {
            image,
            texture,
            left,
            top,
            size,
            advance,
            colors,
        }
    }
}

/// The picture of the status bar that the character `code` is.
fn picture(code: u32, height: i32, images: &GameImages) -> Option<Shape> {
    const FRACTION: u32 = 16;
    const ONE: f32 = 65536.0;
    let texels = images.exact_picture(codepage::picture_name(code)?)?;
    let (width, high) = (texels.width, texels.height);
    let height = u32::try_from(height).ok()?;
    let (mut across, mut down) = (width, high);
    while down < height {
        down = down.checked_mul(2)?;
        across = across.checked_mul(2)?;
    }
    if down > height {
        across = across.checked_mul(height)?.checked_div(down)?;
        down = height;
    }
    let step = |of: u32, to: u32| {
        let share = double_to_float(f64::from(of) / f64::from(to));
        u32::try_from(float_to_int(ONE * share)).unwrap_or(0)
    };
    let (step_x, step_y) = (step(width, across), step(high, down));
    let mut image = Image::filled(
        across.min(LARGEST_PICTURE),
        down.min(LARGEST_PICTURE),
        [0; RGBA_BYTES],
    );
    for y in 0..image.height {
        for x in 0..image.width {
            let from = |at: u32, step: u32| at.wrapping_mul(step).wrapping_shr(FRACTION);
            let [r, g, b, alpha] = texels.texel(from(x, step_x), from(y, step_y));
            if alpha == CHANNEL_MAX {
                image.set_texel(x, y, [r, g, b, alpha]);
            }
        }
    }
    Some(Shape {
        left: 0,
        top: i32::try_from(height.saturating_sub(image.height)).unwrap_or(0),
        advance: i32::try_from(image.width).unwrap_or(0),
        colors: GlyphColors::Own,
        image,
    })
}

#[cfg(test)]
mod tests;

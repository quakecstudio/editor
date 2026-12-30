// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_font.c, Font_LoadKexFont, Font_LoadHorizontalFont, Font_LoadFreeTypeFont, Font_ChangeFTSize, Font_LoadFontLump, Font_TryLoadGlyph, Font_TryLoadGlyphRaster
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/image.c, Image_Resample32LerpLine, Image_Resample32Lerp

//! The files that the characters of a font are read from (FTEMAT-8).

use std::collections::HashMap;
use std::sync::Arc;

use qc_builtins::fte::parse::{Escapes, Words};
use qc_vm::convert::{double_to_float, double_to_int, float_to_int, int_to_float};
use qs_sim::atoi;
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{
    DrawSettings, HintingInstance, HintingOptions, OutlinePen, SmoothMode, Target,
};
use skrifa::{FontRef, GlyphId, MetadataProvider as _};
use vello_cpu::color::palette::css;
use vello_cpu::kurbo::{Affine, BezPath};
use vello_cpu::{Pixmap, RenderContext, RenderSettings, Resources};

use super::codepage::Format;
use super::{
    Glyph, GlyphColors, GlyphImage, MOST_CHARACTERS, QUAKES, SHEET, SPACE, Shape, multiplied,
};
use crate::images::{GameFiles, GameImages, Levels, PaintImage};
use crate::mesh::Image;
use crate::{CHANNEL_MAX, RGB, RGBA_BYTES};

/// `fontface_t`: what characters are read from.
pub(super) enum Face {
    Raster(Raster),
    HalfLife(HalfLife),
    Scalable(Scalable),
}

impl Face {
    /// `Font_LoadHorizontalFont`: the image `name`, a strip of characters.
    pub(super) fn strip(name: &str, images: &GameImages) -> Option<Self> {
        let bytes = images.files().read(name)?;
        Some(Self::Raster(Raster {
            image: Image::of_file(&bytes, images.palette())?,
            rows: 1,
            format: Format::Strip,
            edges: Edges::Trimmed,
        }))
    }

    /// `Font_LoadFontLump`: the characters of the lump `name` of `gfx.wad`.
    pub(super) fn of_lump(name: &str, images: &GameImages) -> Option<Self> {
        if let Some(image) = images.character_lump(name) {
            return Some(Self::Raster(Raster {
                image,
                rows: u32::from(SHEET),
                format: Format::Quake,
                edges: Edges::Whole,
            }));
        }
        HalfLife::read(images.half_life_font(name)?).map(Self::HalfLife)
    }

    /// `Font_LoadFreeTypeFont`: the font file `name`, among the files of the game or of the system.
    pub(super) fn scalable(name: &str, height: i32, files: &dyn GameFiles) -> Option<Self> {
        let found = [
            name.to_owned(),
            format!("{name}.ttf"),
            format!("{name}.otf"),
        ]
        .iter()
        .find_map(|file| files.read(file));
        let bytes = found.or_else(|| files.system_font(name))?;
        Scalable::read(bytes, height).map(Self::Scalable)
    }

    /// The character `code` at `height`, `None` when the face does not have it.
    pub(super) fn shape(&self, code: u32, height: i32) -> Option<Shape> {
        match self {
            Self::Raster(raster) => raster.shape(code, height),
            Self::HalfLife(font) => font.shape(code, height),
            Self::Scalable(font) => font.shape(code, height),
        }
    }
}

/// Whether the empty columns at the right of a character are of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edges {
    Whole,
    Trimmed,
}

/// An image with the characters at one size, all as wide.
pub(super) struct Raster {
    image: Image,
    rows: u32,
    format: Format,
    edges: Edges,
}

impl Raster {
    /// `Font_TryLoadGlyphRaster`.
    fn shape(&self, code: u32, height: i32) -> Option<Shape> {
        const ALL: u32 = 256;
        let cell = u32::from(self.format.cell(code)?);
        let across = ALL.checked_div(self.rows)?;
        let width = self.image.width.checked_div(across)?;
        let high = self.image.height.checked_div(self.rows)?;
        let left = cell.checked_rem(across)?.saturating_mul(width);
        let top = cell.checked_div(across)?.saturating_mul(high);
        let mut image = self.image.part([left, top], [width, high]);
        if self.edges == Edges::Trimmed {
            image = image.part([0, 0], [image.width_seen(), high]);
        }
        Shape::of_raster(&image, height)
    }
}

impl Shape {
    /// `image` at `height`, as wide as it then is; one that is not seen has a third of its height.
    fn of_raster(image: &Image, height: i32) -> Option<Self> {
        const UNSEEN_SHARE: u32 = 3;
        let image_height = image.height;
        let high = u32::try_from(height).ok()?;
        let width = image.width.checked_mul(high)?.checked_div(image_height)?;
        let advance = match width {
            0 => image_height.checked_div(UNSEEN_SHARE)?,
            _ => width,
        };
        Some(Self {
            image: image.resampled(width, high),
            left: 0,
            top: 0,
            advance: i32::try_from(advance).ok()?,
            colors: GlyphColors::Texts,
        })
    }
}

impl Image {
    fn part(&self, [left, top]: [u32; 2], [width, height]: [u32; 2]) -> Self {
        let mut part = Self::filled(width, height, [0; RGBA_BYTES]);
        for y in 0..height {
            for x in 0..width {
                part.set_texel(
                    x,
                    y,
                    self.texel(left.saturating_add(x), top.saturating_add(y)),
                );
            }
        }
        part
    }

    /// How wide the image is without the columns at its right that are black or clear.
    fn width_seen(&self) -> u32 {
        let is_seen = |x: &u32| {
            (0..self.height).any(|y| {
                self.texel(*x, y)
                    .iter()
                    .take(RGB)
                    .any(|channel| *channel != 0)
            })
        };
        let last = (0..self.width).rev().find(is_seen);
        last.map_or(0, |x| x.saturating_add(1))
    }

    /// `Image_Resample32Lerp`: the image at another size.
    fn resampled(&self, width: u32, height: u32) -> Self {
        const FRACTION: u32 = 16;
        const ONE: f64 = 65536.0;
        const BELOW_ONE: i32 = 0xffff;
        if [width, height] == [self.width, self.height] {
            return self.clone();
        }
        // Which texel is before a place, which is after it, and how far between them it is.
        let between = |at: u32, of: u32, to: u32| {
            let step = double_to_int(f64::from(double_to_float(
                f64::from(of) * ONE / f64::from(to),
            )));
            let place = i32::try_from(at).unwrap_or(0).wrapping_mul(step);
            let first = u32::try_from(place.wrapping_shr(FRACTION)).unwrap_or(0);
            let last = of.saturating_sub(1);
            if first < last {
                (first, first.saturating_add(1), place & BELOW_ONE)
            } else {
                (last, last, 0)
            }
        };
        let mix = |a: [u8; RGBA_BYTES], b: [u8; RGBA_BYTES], share: i32| {
            let mut out = a;
            for (channel, to) in out.iter_mut().zip(b) {
                let from = i32::from(*channel);
                let more = i32::from(to).wrapping_sub(from).wrapping_mul(share);
                let mixed = from.wrapping_add(more.wrapping_shr(FRACTION));
                *channel = u8::try_from(mixed).unwrap_or(0);
            }
            out
        };
        let mut out = Self::filled(width, height, [0; RGBA_BYTES]);
        for y in 0..height {
            let (above, below, down) = between(y, self.height, height);
            for x in 0..width {
                let (left, right, across) = between(x, self.width, width);
                let line = |y| mix(self.texel(left, y), self.texel(right, y), across);
                out.set_texel(x, y, mix(line(above), line(below), down));
            }
        }
        out
    }
}

/// A font of Half-Life's, from a wad.
pub(super) struct HalfLife {
    height: u32,
    /// Its characters in shades of grey, and what is clear between them.
    image: Image,
    /// Where each character is on the image, and how wide.
    places: Vec<HalfLifePlace>,
}

struct HalfLifePlace {
    corner: [u32; 2],
    width: u32,
}

impl HalfLife {
    const WIDTH: usize = 256;
    /// The four numbers before the places.
    const HEADER: usize = 16;
    const CHARACTERS: usize = 256;
    /// The size of the palette before its colours.
    const PALETTE_SIZE: usize = 2;

    fn read(bytes: &[u8]) -> Option<Self> {
        const PLACE: usize = 4;
        let (header, rest) = bytes.split_at_checked(Self::HEADER)?;
        let mut numbers = header
            .as_chunks()
            .0
            .iter()
            .map(|word| i32::from_le_bytes(*word));
        let height = u32::try_from(numbers.next()?).ok()?;
        let image_height = u32::try_from(numbers.next()?).ok()?;
        let (places, rest) = rest.split_at_checked(Self::CHARACTERS.checked_mul(PLACE)?)?;
        let count = usize::try_from(image_height)
            .ok()?
            .checked_mul(Self::WIDTH)?;
        let (pixels, rest) = rest.split_at_checked(count)?;
        let colors = rest.get(Self::PALETTE_SIZE..)?.as_chunks::<RGB>().0;
        let rgba = pixels.iter().flat_map(|index| {
            if *index == CHANNEL_MAX {
                return [0; RGBA_BYTES];
            }
            let color = colors.get(usize::from(*index)).copied().unwrap_or_default();
            let shade = color.into_iter().max().unwrap_or(0);
            [shade, shade, shade, CHANNEL_MAX]
        });
        Some(Self {
            height,
            image: Image {
                width: u32::try_from(Self::WIDTH).ok()?,
                height: image_height,
                rgba: rgba.collect(),
            },
            places: places
                .as_chunks::<PLACE>()
                .0
                .iter()
                .map(|[x, y, width, _]| HalfLifePlace {
                    corner: [u32::from(*x), u32::from(*y)],
                    width: u32::from(*width),
                })
                .collect(),
        })
    }

    fn shape(&self, code: u32, height: i32) -> Option<Shape> {
        let own = code.checked_sub(*QUAKES.start()).filter(|own| *own > 0);
        let place = self
            .places
            .get(usize::try_from(own.unwrap_or(code)).ok()?)?;
        let image = self.image.part(place.corner, [place.width, self.height]);
        let shape = Shape::of_raster(&image, height)?;
        Some(Shape {
            advance: i32::try_from(shape.image.width).ok()?,
            ..shape
        })
    }
}

/// A TrueType or OpenType font.
pub(super) struct Scalable {
    bytes: Vec<u8>,
    /// What fits its outlines to the pixels of the font's height.
    hinting: Option<HintingInstance>,
}

impl Scalable {
    /// The character that is drawn for one that a font does not have, which can be asked for.
    const UNKNOWN: u32 = 0xfffe;

    fn read(bytes: Vec<u8>, height: i32) -> Option<Self> {
        let font = FontRef::from_index(&bytes, 0).ok()?;
        let options = HintingOptions::from(Target::from(SmoothMode::Normal));
        let hinting = HintingInstance::new(
            &font.outline_glyphs(),
            Size::new(int_to_float(height)),
            LocationRef::default(),
            options,
        );
        let hinting = hinting.ok();
        Some(Self { bytes, hinting })
    }

    fn shape(&self, code: u32, height: i32) -> Option<Shape> {
        const HALF: f32 = 0.5;
        /// The base line is so many quarters of the height down.
        const BASE: i32 = 3;
        const QUARTERS: i32 = 4;
        let font = FontRef::from_index(&self.bytes, 0).ok()?;
        let of_code = font.charmap().map(code);
        let id = of_code
            .filter(|id| *id != GlyphId::NOTDEF)
            .or_else(|| (code == Self::UNKNOWN).then_some(GlyphId::NOTDEF))?;
        let size = Size::new(int_to_float(height));
        let mut pen = Pen::default();
        let settings = self.hinting.as_ref().map_or_else(
            || DrawSettings::unhinted(size, LocationRef::default()),
            |hinting| DrawSettings::hinted(hinting, false),
        );
        let metrics = font
            .outline_glyphs()
            .get(id)?
            .draw(settings, &mut pen)
            .ok()?;
        let advance = metrics.advance_width.or_else(|| {
            font.glyph_metrics(size, LocationRef::default())
                .advance_width(id)
        });
        let (image, [left, down]) = pen.filled();
        let base = height.saturating_mul(BASE).checked_div(QUARTERS)?;
        Some(Shape {
            image,
            left,
            top: base.saturating_add(down),
            advance: float_to_int((advance.unwrap_or(0.0) + HALF).floor()),
            colors: GlyphColors::Texts,
        })
    }
}

/// Draws the outline of a character, with what is above the base line up.
#[derive(Default)]
struct Pen(BezPath);

impl Pen {
    /// The widest and highest character.
    const LARGEST: f64 = 255.0;

    /// The character filled in white, and where its corner is from the start of the base line.
    fn filled(self) -> (Image, [i32; 2]) {
        let bounds = self.0.control_box().expand();
        let sides = [bounds.width(), bounds.height()].map(|side| {
            let side = double_to_int(side.clamp(0.0, Self::LARGEST));
            u16::try_from(side).unwrap_or(0)
        });
        let [width, height] = sides;
        if self.0.is_empty() || width == 0 || height == 0 {
            return (Image::default(), [0; 2]);
        }
        let mut context = RenderContext::new_with(
            width,
            height,
            RenderSettings {
                num_threads: 0,
                ..RenderSettings::default()
            },
        );
        context.set_transform(Affine::translate((-bounds.x0, -bounds.y0)));
        context.set_paint(css::WHITE);
        context.fill_path(&self.0);
        context.flush();
        let mut pixels = Pixmap::new(width, height);
        context.render(&mut pixels, &mut Resources::new());
        let image = Image {
            width: u32::from(width),
            height: u32::from(height),
            rgba: pixels.data_as_u8_slice().to_vec(),
        };
        (image, [bounds.x0, bounds.y0].map(double_to_int))
    }
}

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(point(x, y));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(point(x, y));
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.0.quad_to(point(cx, cy), point(x, y));
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.0
            .curve_to(point(cx0, cy0), point(cx1, cy1), point(x, y));
    }

    fn close(&mut self) {
        self.0.close_path();
    }
}

/// A place of an outline, whose way up is an image's way down.
fn point(x: f32, y: f32) -> (f64, f64) {
    (f64::from(x), -f64::from(y))
}

/// `Font_LoadKexFont`: the characters that `fonts/<name>.kfont` lists, with their places on an
/// image, which is returned.
pub(super) fn read_kex(
    name: &str,
    height: i32,
    images: &mut GameImages,
    known: &mut HashMap<u32, Glyph>,
) -> Option<Arc<PaintImage>> {
    /// A character's place has two rows above it and two below that are not of it.
    const MARGIN: i32 = 2;
    let file = images.files().read(&format!("fonts/{name}.kfont"))?;
    let mut sheet: Option<Arc<PaintImage>> = None;
    for line in file.split(|byte| *byte == b'\n') {
        let mut at = 0;
        let words: Vec<Vec<u8>> = core::iter::from_fn(|| {
            let (word, after) = Words::Console.next(line, at, Escapes::None)?;
            at = after;
            Some(word)
        })
        .collect();
        let mut words = words.iter().map(Vec::as_slice);
        let Some(first) = words.next() else { continue };
        if first == b"texture" {
            if let Some(image) = words.next()
                && sheet.is_none()
            {
                let image = String::from_utf8_lossy(image);
                sheet = images.image(&multiplied(&image), "", Levels::One);
            }
            continue;
        }
        if !first.first().is_some_and(u8::is_ascii_digit) {
            continue;
        }
        let Some(image) = &sheet else { break };
        let mut number = || words.next().map(atoi);
        let (Some(x), Some(y), Some(width), Some(tall), Some(_)) =
            (number(), number(), number(), number(), number())
        else {
            continue;
        };
        let Ok(code) = u32::try_from(atoi(first)) else {
            continue;
        };
        if code >= MOST_CHARACTERS || tall == 0 {
            continue;
        }
        let (y, tall) = if code == SPACE {
            (y, tall)
        } else {
            let margins = MARGIN.saturating_mul(2);
            (y.saturating_add(MARGIN), tall.saturating_sub(margins))
        };
        let advance = height
            .saturating_mul(width)
            .checked_div(tall)
            .unwrap_or(0)
            .max(1);
        let [across, down] = image.size.map(|side| double_to_float(f64::from(side)));
        let place = |x: i32, y: i32| [int_to_float(x) / across, int_to_float(y) / down];
        let end = place(x.saturating_add(width), y.saturating_add(tall));
        let glyph = Glyph {
            image: GlyphImage::Sheet(Arc::clone(image)),
            texture: [place(x, y), end],
            size: [height; 2],
            ..Glyph::unseen(advance)
        };
        known.insert(code, glyph);
    }
    sheet
}

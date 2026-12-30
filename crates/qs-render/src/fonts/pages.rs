// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_font.c, Font_LoadGlyphData, Font_FlushPlane

//! The pages that the characters of fonts are kept on (FTEMAT-8).

use std::sync::Arc;

use qc_vm::convert::{double_to_float, double_to_int};

use super::GlyphImage;
use crate::images::PaintImage;
use crate::mesh::Image;
use crate::{CHANNEL_MAX, RGBA_BYTES};

/// Which page it is, of all that there have been.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PageNumber(u64);

/// A page, which is filled from its top in rows.
struct Page {
    number: PageNumber,
    image: Image,
    /// The image as it is drawn from, `None` when it has changed since.
    shown: Option<Arc<PaintImage>>,
    /// Where the next character goes, and how high the row is.
    next: [u32; 2],
    row: u32,
}

impl Page {
    /// `PLANEWIDTH` and `PLANEHEIGHT`.
    const SIDE: u32 = 1024;
    const SIDE_LENGTH: f32 = 1024.0;
    /// Clear texels round each character, so that a filter does not see the next one.
    const PAD: u32 = 1;

    /// Where a character of `width` by `height` goes, `None` when the page is full.
    fn room(&mut self, width: u32, height: u32) -> Option<[u32; 2]> {
        let [across, down] =
            [width, height].map(|side| side.saturating_add(Self::PAD.saturating_mul(2)));
        let [mut x, mut y] = self.next;
        if x.saturating_add(across) > Self::SIDE {
            x = 0;
            y = y.saturating_add(self.row);
            self.row = 0;
        }
        if x.saturating_add(across) > Self::SIDE || y.saturating_add(down) > Self::SIDE {
            return None;
        }
        self.row = self.row.max(down);
        self.next = [x.saturating_add(across), y];
        Some([x, y].map(|at| at.saturating_add(Self::PAD)))
    }
}

/// `fontplanes`: the pages, the oldest first.
#[derive(Default)]
pub(super) struct Pages {
    pages: Vec<Page>,
    made: u64,
}

impl Pages {
    /// `FONTPLANES`.
    const MOST: usize = 4;

    pub(super) fn has(&self, number: PageNumber) -> bool {
        self.pages.iter().any(|page| page.number == number)
    }

    pub(super) fn image(&mut self, number: PageNumber) -> Option<Arc<PaintImage>> {
        let mut pages = self.pages.iter_mut();
        let page = pages.find(|page| page.number == number)?;
        let image = &page.image;
        let shown = page
            .shown
            .get_or_insert_with(|| Arc::new(PaintImage::new(image.clone())));
        Some(Arc::clone(shown))
    }

    pub(super) fn forget_oldest(&mut self) {
        let extra = self.pages.len().saturating_sub(Self::MOST);
        self.pages.drain(..extra);
    }

    /// `Font_LoadGlyphData`: puts the character `image` on a page, with an outline of so many
    /// pixels, and says where on it the character is and how large it then is.
    pub(super) fn add(
        &mut self,
        image: Image,
        outline: u32,
    ) -> (GlyphImage, [[f32; 2]; 2], [i32; 2]) {
        let nothing = (GlyphImage::Nothing, [[0.0; 2]; 2], [0; 2]);
        if image.width == 0 || image.height == 0 {
            return nothing;
        }
        let image = match outline {
            0 => image,
            _ => image.outlined(outline),
        };
        let (width, height) = (image.width, image.height);
        let last = self.pages.last_mut();
        let place = match last.and_then(|page| page.room(width, height)) {
            Some(place) => place,
            None => {
                let mut page = self.new_page();
                let Some(place) = page.room(width, height) else {
                    return nothing;
                };
                self.pages.push(page);
                place
            }
        };
        let Some(page) = self.pages.last_mut() else {
            return nothing;
        };
        page.shown = None;
        let [left, top] = place;
        for y in 0..height {
            for x in 0..width {
                let texel = image.texel(x, y);
                page.image
                    .set_texel(left.saturating_add(x), top.saturating_add(y), texel);
            }
        }
        let share = |at: u32| double_to_float(f64::from(at)) / Page::SIDE_LENGTH;
        let end = [left.saturating_add(width), top.saturating_add(height)];
        (
            GlyphImage::Page(page.number),
            [place.map(share), end.map(share)],
            [width, height].map(|side| i32::try_from(side).unwrap_or(0)),
        )
    }

    fn new_page(&mut self) -> Page {
        self.made = self.made.saturating_add(1);
        Page {
            number: PageNumber(self.made),
            image: Image::filled(Page::SIDE, Page::SIDE, [0; RGBA_BYTES]),
            shown: None,
            next: [0; 2],
            row: 0,
        }
    }
}

impl Image {
    /// The image with a black line round it, `outline` pixels wide.
    fn outlined(&self, outline: u32) -> Self {
        let grown = |side: u32| side.saturating_add(outline.saturating_mul(2));
        let mut out = Self::filled(grown(self.width), grown(self.height), [0; RGBA_BYTES]);
        let weights = Weight::within(outline);
        for y in 0..out.height {
            for x in 0..out.width {
                // Where the first of the texels around is on this image, `outline` before it.
                let mut most = 0;
                for weight in &weights {
                    let from = |at: u32, by: u32| {
                        let twice = outline.saturating_mul(2);
                        at.saturating_add(by).checked_sub(twice)
                    };
                    let [across, down] = weight.place;
                    if let (Some(x), Some(y)) = (from(x, across), from(y, down)) {
                        let [.., alpha] = self.texel(x, y);
                        most = most.max(u32::from(alpha).saturating_mul(weight.share));
                    }
                }
                let alpha = most.checked_div(u32::from(CHANNEL_MAX)).unwrap_or(0);
                let [r, g, b, _] = match (x.checked_sub(outline), y.checked_sub(outline)) {
                    (Some(x), Some(y)) => self.texel(x, y),
                    _ => [0; RGBA_BYTES],
                };
                out.set_texel(x, y, [r, g, b, u8::try_from(alpha).unwrap_or(CHANNEL_MAX)]);
            }
        }
        out
    }
}

/// How much of a texel is seen as an outline from a place near it.
struct Weight {
    /// How far right and down from the first of the places.
    place: [u32; 2],
    /// Of 255.
    share: u32,
}

impl Weight {
    /// `filter_highest`: those of the texels up to `outline` away.
    fn within(outline: u32) -> Vec<Self> {
        const FULL: f64 = 255.0;
        const ROUND: f64 = 0.5;
        let side = outline.saturating_mul(2);
        let away = |at: u32| f64::from(at) - f64::from(outline);
        let mut weights = Vec::new();
        for y in 0..=side {
            for x in 0..=side {
                let distance = away(x).hypot(away(y));
                let share = (f64::from(outline) + 1.0 - distance) * FULL + ROUND;
                let share = double_to_int(share.clamp(0.0, FULL));
                weights.push(Self {
                    place: [x, y],
                    share: u32::try_from(share).unwrap_or(0),
                });
            }
        }
        weights
    }
}

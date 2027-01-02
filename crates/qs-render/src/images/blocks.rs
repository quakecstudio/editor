// SPDX-License-Identifier: GPL-3.0-or-later

//! The blocks of four by four texels that S3's compression keeps an image in (FTEMAT-7.7).

use crate::mesh::Image;
use crate::{CHANNEL_MAX, RGB, RGBA_BYTES};

type Texel = [u8; RGBA_BYTES];

/// The bytes of a block's colours, and of its alphas.
const PART: usize = 8;

/// What a block has beside its colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Blocks {
    /// `PTI_BC1_RGB`: nothing.
    Solid,
    /// `PTI_BC1_RGBA`: one of its four colours may be a hole.
    Holed,
    /// `PTI_BC2_RGBA`: the alpha of each texel, in 16 steps.
    Stepped,
    /// `PTI_BC3_RGBA`: two alphas, and how far each texel is between them.
    Graded,
}

impl Blocks {
    /// Texels along a side of a block.
    pub(super) const SIDE: usize = 4;

    /// The bytes of one block.
    pub(super) fn bytes(self) -> usize {
        match self {
            Self::Solid | Self::Holed => PART,
            Self::Stepped | Self::Graded => PART.saturating_mul(2),
        }
    }

    /// The image of the size `[width, height]` that starts `bytes`.
    pub(super) fn image(self, [width, height]: [u32; 2], bytes: &[u8]) -> Option<Image> {
        let [across, down] = [usize::try_from(width).ok()?, usize::try_from(height).ok()?];
        let block = self.bytes();
        let row = across.div_ceil(Self::SIDE).checked_mul(block)?;
        let bytes = bytes.get(..row.checked_mul(down.div_ceil(Self::SIDE))?)?;
        let line = across.checked_mul(RGBA_BYTES)?;
        let mut rgba = vec![0; line.checked_mul(down)?];
        if rgba.is_empty() {
            return None;
        }
        let band = line.saturating_mul(Self::SIDE);
        for (blocks, lines) in bytes.chunks_exact(row).zip(rgba.chunks_mut(band)) {
            for (n, block) in blocks.chunks_exact(block).enumerate() {
                let start = n.saturating_mul(Self::SIDE).saturating_mul(RGBA_BYTES);
                let texels = self.texels(block)?;
                let rows = texels.as_chunks::<{ Self::SIDE }>().0;
                for (texels, line) in rows.iter().zip(lines.chunks_mut(line)) {
                    let places = line.get_mut(start..).unwrap_or_default();
                    for (place, texel) in places.as_chunks_mut().0.iter_mut().zip(texels) {
                        *place = *texel;
                    }
                }
            }
        }
        Some(Image {
            width,
            height,
            rgba,
        })
    }

    /// The texels of one block, row by row.
    fn texels(self, block: &[u8]) -> Option<Vec<Texel>> {
        let (colors, rest) = block
            .split_last_chunk::<PART>()
            .map(|(rest, colors)| (colors, rest))?;
        let mut texels = self.colors(*colors);
        let alphas = match self {
            Self::Solid | Self::Holed => return Some(texels),
            Self::Stepped => steps(*rest.first_chunk()?),
            Self::Graded => grades(*rest.first_chunk()?),
        };
        for ([_, _, _, alpha], own) in texels.iter_mut().zip(alphas) {
            *alpha = own;
        }
        Some(texels)
    }

    /// Two colours, those between them, and which of the four each texel has.
    fn colors(self, [a, b, c, d, places @ ..]: [u8; PART]) -> Vec<Texel> {
        let (first, second) = (u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d]));
        let (from, to) = (unpacked(first), unpacked(second));
        let has_hole = match self {
            Self::Solid | Self::Holed => first <= second,
            Self::Stepped | Self::Graded => false,
        };
        let hole = match self {
            Self::Holed => 0,
            Self::Solid | Self::Stepped | Self::Graded => CHANNEL_MAX,
        };
        let solid = |[red, green, blue]: [u8; RGB]| [red, green, blue, CHANNEL_MAX];
        let mixed = |share, whole| {
            let mut color = from;
            for (channel, to) in color.iter_mut().zip(to) {
                *channel = between((*channel, to), share, whole);
            }
            solid(color)
        };
        let colors = if has_hole {
            [solid(from), solid(to), mixed(1, 2), [0, 0, 0, hole]]
        } else {
            [solid(from), solid(to), mixed(1, THIRDS), mixed(2, THIRDS)]
        };
        let places = u32::from_le_bytes(places);
        /// The bits that say which one.
        const PLACE: u32 = 3;
        let texel = |n: u32| {
            let place = places.checked_shr(n.saturating_mul(2)).unwrap_or(0) & PLACE;
            let place = usize::try_from(place).unwrap_or(0);
            colors.get(place).copied().unwrap_or_default()
        };
        (0..TEXELS).map(texel).collect()
    }
}

/// Texels in a block.
const TEXELS: u32 = 16;
/// The parts of the way from one colour to another.
const THIRDS: u16 = 3;

/// `share` parts of `whole` of the way from one channel to the other.
fn between((from, to): (u8, u8), share: u16, whole: u16) -> u8 {
    let left = whole.saturating_sub(share);
    let from = u16::from(from).saturating_mul(left);
    let sum = u16::from(to).saturating_mul(share).saturating_add(from);
    let mean = sum.checked_div(whole);
    mean.and_then(|mean| u8::try_from(mean).ok()).unwrap_or(0)
}

/// A colour of 5, 6 and 5 bits.
fn unpacked(color: u16) -> [u8; RGB] {
    const MASKS: [u32; RGB] = [0xf800, 0x07e0, 0x001f];
    MASKS.map(|mask| channel(color.into(), mask))
}

/// The part of `bits` that is under `mask`, whose highest value is [`CHANNEL_MAX`]. 0 for no mask.
pub(super) fn channel(bits: u32, mask: u32) -> u8 {
    let least = mask.trailing_zeros();
    let own = |bits: u32| u64::from((bits & mask).checked_shr(least).unwrap_or(0));
    let most = own(mask);
    let scaled = own(bits).saturating_mul(CHANNEL_MAX.into());
    let rounded = scaled.saturating_add(most >> 1).checked_div(most);
    rounded
        .and_then(|part| u8::try_from(part).ok())
        .unwrap_or(0)
}

/// An alpha of 4 bits for each texel.
fn steps(bytes: [u8; PART]) -> Vec<u8> {
    const LOW: u32 = 0x0f;
    const HIGH: u32 = 0xf0;
    let both = |byte: u8| [channel(byte.into(), LOW), channel(byte.into(), HIGH)];
    bytes.into_iter().flat_map(both).collect()
}

/// Two alphas, and which of the eight that they make each texel has.
fn grades([from, to, places @ ..]: [u8; PART]) -> Vec<u8> {
    const BITS: u32 = 3;
    const PLACE: u64 = 7;
    const SEVENTHS: u16 = 7;
    const FIFTHS: u16 = 5;
    let whole = if from > to { SEVENTHS } else { FIFTHS };
    let mut alphas = vec![from, to];
    alphas.extend((1..whole).map(|share| between((from, to), share, whole)));
    if from <= to {
        alphas.extend([0, CHANNEL_MAX]);
    }
    let [a, b, c, d, e, f] = places;
    let places = u64::from_le_bytes([a, b, c, d, e, f, 0, 0]);
    let alpha = |n: u32| {
        let place = places.checked_shr(n.saturating_mul(BITS)).unwrap_or(0) & PLACE;
        let place = usize::try_from(place).unwrap_or(0);
        alphas.get(place).copied().unwrap_or(0)
    };
    (0..TEXELS).map(alpha).collect()
}

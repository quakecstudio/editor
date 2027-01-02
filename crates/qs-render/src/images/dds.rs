// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/image.c, Image_ReadDDSFile

//! Images in `.dds` files (FTEMAT-7.7).

use super::blocks::{Blocks, channel};
use crate::mesh::Image;
use crate::{CHANNEL_MAX, RGBA_BYTES};

/// How a file keeps its texels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Texels {
    Blocks(Blocks),
    Packed(Packed),
}

/// Texels of `bytes` each, whose channels are under the masks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Packed {
    bytes: usize,
    masks: [u32; RGBA_BYTES],
    colors: Colors,
}

/// What the channels of a texel are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Colors {
    Own,
    /// The first is all three.
    Gray,
}

/// The numbers of 4 bytes that start `bytes`, and what follows them.
pub(super) fn numbers<const COUNT: usize>(bytes: &[u8]) -> Option<([u32; COUNT], &[u8])> {
    let (head, rest) = bytes.split_at_checked(COUNT.checked_mul(size_of::<u32>())?)?;
    let mut numbers = [0; COUNT];
    for (number, bytes) in numbers.iter_mut().zip(head.as_chunks().0) {
        *number = u32::from_le_bytes(*bytes);
    }
    Some((numbers, rest))
}

/// The first image of a `.dds` file. `None` for a file of another kind, or whose texels are kept in
/// a way that is not read here.
pub(super) fn read(bytes: &[u8]) -> Option<Image> {
    /// How many numbers `ddsheader_t` has, which are as many bytes as it says.
    const NUMBERS: usize = 31;
    const BYTES: u32 = 124;
    /// How many of them are between the size and the kind of the texels.
    const SKIPPED: usize = 14;
    /// How many are about the kind, before what the file is used for.
    const OF_KIND: usize = 7;
    const HAS_ROW: u32 = 8;
    const HAS_SIZE: u32 = 0x8_0000;
    const IS_NAMED: u32 = 4;
    let (header, rest) = numbers::<NUMBERS>(bytes.strip_prefix(b"DDS ")?)?;
    let [size, flags, height, width, whole, more @ ..] = header;
    let (_, kind) = more.split_at_checked(SKIPPED)?;
    let [kind_flags, name, bits, masks @ ..] = *kind.first_chunk::<OF_KIND>()?;
    if size != BYTES {
        return None;
    }
    let (texels, rest) = if kind_flags & IS_NAMED == 0 {
        (Texels::Packed(Packed::of(kind_flags, bits, masks)?), rest)
    } else {
        Texels::named(name.to_le_bytes(), rest)?
    };
    let size = [width.max(1), height.max(1)];
    // "we don't support any padding"
    let (row, all) = texels.bytes(size)?;
    let whole = u64::from(whole);
    if (flags & HAS_ROW != 0 && whole != row) || (flags & HAS_SIZE != 0 && whole != all) {
        return None;
    }
    match texels {
        Texels::Blocks(blocks) => blocks.image(size, rest),
        Texels::Packed(packed) => packed.image(size, rest),
    }
}

impl Texels {
    /// The bytes of a row, and of an image of the size `[width, height]`. FTE's sum for a row is
    /// more than that of its blocks when the last one is cut.
    fn bytes(self, [width, height]: [u32; 2]) -> Option<(u64, u64)> {
        let (bytes, side) = match self {
            Self::Blocks(blocks) => (blocks.bytes(), Blocks::SIDE),
            Self::Packed(packed) => (packed.bytes, 1),
        };
        let (bytes, side) = (u64::try_from(bytes).ok()?, u64::try_from(side).ok()?);
        let to_end = side.saturating_sub(1);
        let row = u64::from(width).checked_add(to_end)?.checked_mul(bytes)?;
        let [across, down] = [width, height].map(|size| u64::from(size).div_ceil(side));
        let all = across.checked_mul(down)?.checked_mul(bytes)?;
        Some((row.checked_div(side)?, all))
    }

    /// The kind `name`. That of `DX10` is in a header of its own, which is before the texels.
    fn named(name: [u8; 4], rest: &[u8]) -> Option<(Self, &[u8])> {
        let blocks = match &name {
            b"DXT1" => Blocks::Holed,
            b"DXT2" | b"DXT3" => Blocks::Stepped,
            b"DXT4" | b"DXT5" => Blocks::Graded,
            b"DX10" => {
                /// `dds10header_t`.
                const NUMBERS: usize = 5;
                let ([kind, ..], rest) = numbers::<NUMBERS>(rest)?;
                return Some((Self::of_dxgi(kind)?, rest));
            }
            _ => return None,
        };
        Some((Self::Blocks(blocks), rest))
    }

    /// The kind that DXGI has the number `kind` for, with the linear and the sRGB one alike.
    fn of_dxgi(kind: u32) -> Option<Self> {
        Some(match kind {
            0x18 => Self::Packed(Packed::A2BGR10),
            0x1c | 0x1d => Self::Packed(Packed::RGBA8),
            0x31 => Self::Packed(Packed::RG8),
            0x3d => Self::Packed(Packed::R8),
            0x47 | 0x48 => Self::Blocks(Blocks::Holed),
            0x4a | 0x4b => Self::Blocks(Blocks::Stepped),
            0x4d | 0x4e => Self::Blocks(Blocks::Graded),
            0x55 => Self::Packed(Packed::RGB565),
            0x56 => Self::Packed(Packed::ARGB1555),
            0x57 | 0x5b => Self::Packed(Packed::BGRA8),
            0x58 | 0x5d => Self::Packed(Packed::BGRX8),
            0x73 => Self::Packed(Packed::ARGB4444),
            _ => return None,
        })
    }
}

impl Packed {
    /// The names are FTE's: the channel of the highest bits is first when they are in one number,
    /// and the one of the first byte when they are bytes.
    const A2BGR10: Self = Self::colored(4, [0x3ff, 0xf_fc00, 0x3ff0_0000, 0xc000_0000]);
    const RGBA8: Self = Self::colored(4, [0xff, 0xff00, 0xff_0000, 0xff00_0000]);
    const BGRA8: Self = Self::colored(4, [0xff_0000, 0xff00, 0xff, 0xff00_0000]);
    const BGRX8: Self = Self::colored(4, [0xff_0000, 0xff00, 0xff, 0]);
    const RG8: Self = Self::colored(2, [0xff, 0xff00, 0, 0]);
    const R8: Self = Self::colored(1, [0xff, 0, 0, 0]);
    const RGB565: Self = Self::colored(2, [0xf800, 0x07e0, 0x001f, 0]);
    const ARGB1555: Self = Self::colored(2, [0x7c00, 0x03e0, 0x001f, 0x8000]);
    const ARGB4444: Self = Self::colored(2, [0x0f00, 0x00f0, 0x000f, 0xf000]);

    const fn colored(bytes: usize, masks: [u32; RGBA_BYTES]) -> Self {
        Self {
            bytes,
            masks,
            colors: Colors::Own,
        }
    }

    /// Texels of `bits` with these `masks`.
    fn of(flags: u32, bits: u32, masks: [u32; RGBA_BYTES]) -> Option<Self> {
        const IS_GRAY: u32 = 0x2_0000;
        if bits == 0 || bits > u32::BITS || !bits.is_multiple_of(u8::BITS) {
            return None;
        }
        let bytes = usize::try_from(bits.checked_div(u8::BITS)?).ok()?;
        let [_, green, blue, alpha] = masks;
        let is_one = green == 0 && blue == 0;
        let colors = if is_one && (flags & IS_GRAY != 0 || alpha != 0) {
            Colors::Gray
        } else {
            Colors::Own
        };
        Some(Self {
            bytes,
            masks,
            colors,
        })
    }

    fn image(self, [width, height]: [u32; 2], bytes: &[u8]) -> Option<Image> {
        let count = usize::try_from(u64::from(width).checked_mul(height.into())?).ok()?;
        let texels = bytes.get(..count.checked_mul(self.bytes)?)?;
        let rgba = texels.chunks_exact(self.bytes).flat_map(|texel| {
            let mut whole = [0; size_of::<u32>()];
            for (to, from) in whole.iter_mut().zip(texel) {
                *to = *from;
            }
            let bits = u32::from_le_bytes(whole);
            let [red, green, blue, alpha] = self.masks.map(|mask| channel(bits, mask));
            let [_, _, _, has_alpha] = self.masks;
            let alpha = if has_alpha == 0 { CHANNEL_MAX } else { alpha };
            match self.colors {
                Colors::Own => [red, green, blue, alpha],
                Colors::Gray => [red, red, red, alpha],
            }
        });
        Some(Image {
            width,
            height,
            rgba: rgba.collect(),
        })
    }
}

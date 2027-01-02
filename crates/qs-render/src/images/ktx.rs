// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/image.c, Image_ReadKTX1File

//! Images in `.ktx` files (FTEMAT-7.7).

use super::blocks::Blocks;
use super::dds::numbers;
use crate::mesh::Image;

/// The first image in a `.ktx` file. `None` for a file of another kind, or whose image is no blocks
/// of S3's.
pub(super) fn read(bytes: &[u8]) -> Option<Image> {
    const MARK: &[u8] = b"\xabKTX 11\xbb\r\n\x1a\n";
    /// How many numbers `ktxheader_t` has after the mark.
    const NUMBERS: usize = 13;
    const IN_ORDER: u32 = 0x0403_0201;
    let (header, rest) = numbers::<NUMBERS>(bytes.strip_prefix(MARK)?)?;
    let [
        order,
        _,
        _,
        _,
        kind,
        _,
        width,
        height,
        _,
        _,
        faces,
        _,
        notes,
    ] = header;
    // OpenGL's names of S3's ways to keep an image, each with its name for sRGB.
    let blocks = match kind {
        0x83f0 | 0x8c4c => Blocks::Solid,
        0x83f1 | 0x8c4d => Blocks::Holed,
        0x83f2 | 0x8c4e => Blocks::Stepped,
        0x83f3 | 0x8c4f => Blocks::Graded,
        _ => return None,
    };
    if order != IN_ORDER || faces != 1 {
        return None;
    }
    // The size of the largest image is between the notes and the image.
    let start = usize::try_from(notes).ok()?.checked_add(size_of::<u32>())?;
    blocks.image([width.max(1), height.max(1)], rest.get(start..)?)
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/image.c, Image_ReadKTX1File

//! Images in `.ktx` files, whose blocks are read as those of a `.dds` file (FTEMAT-7.7).

/// The blocks of the first image in a `.ktx` file as a `.dds` file has them. `None` for a file of
/// another kind, or whose image is no blocks of S3's.
pub(super) fn as_dds(bytes: &[u8]) -> Option<Vec<u8>> {
    const MARK: &[u8] = b"\xabKTX 11\xbb\r\n\x1a\n";
    /// How many numbers of 4 bytes `ktxheader_t` has after the mark.
    const NUMBERS: usize = 13;
    const IN_ORDER: u32 = 0x0403_0201;
    /// OpenGL's names of S3's ways to keep an image, and those of a `.dds` file.
    const KINDS: [(u32, [u8; 4]); 4] = [
        (0x83f0, *b"DXT1"),
        (0x83f1, *b"DXT1"),
        (0x83f2, *b"DXT3"),
        (0x83f3, *b"DXT5"),
    ];
    let (header, rest) = bytes
        .strip_prefix(MARK)?
        .split_first_chunk::<{ NUMBERS * size_of::<u32>() }>()?;
    let numbers = header.as_chunks().0.iter().copied().map(u32::from_le_bytes);
    let numbers: [u32; NUMBERS] = numbers.collect::<Vec<_>>().try_into().ok()?;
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
    ] = numbers;
    let (_, name) = KINDS.iter().find(|(known, _)| *known == kind)?;
    if order != IN_ORDER || faces != 1 {
        return None;
    }
    // The size of the largest image is between the notes and the image.
    let start = usize::try_from(notes).ok()?.checked_add(size_of::<u32>())?;
    let mut dds = dds_header([width, height], *name);
    dds.extend(rest.get(start..)?);
    Some(dds)
}

/// `ddsheader_t` of an image of the size `[width, height]` in the blocks `name`, with the mark of
/// its file before it.
fn dds_header([width, height]: [u32; 2], name: [u8; 4]) -> Vec<u8> {
    const BYTES: u32 = 124;
    /// It has its size, its capabilities and its kind of pixels.
    const FIELDS: u32 = 0x1007;
    const NOT_USED: usize = 11;
    const PIXEL_BYTES: u32 = 32;
    /// Its pixels have the name of their blocks.
    const NAMED: u32 = 4;
    const IS_TEXTURE: u32 = 0x1000;
    let sizes = [BYTES, FIELDS, height, width, 0, 0, 0];
    let pixels = [PIXEL_BYTES, NAMED, u32::from_le_bytes(name), 0, 0, 0, 0, 0];
    let capabilities = [IS_TEXTURE, 0, 0, 0, 0];
    let numbers = sizes.into_iter().chain([0; NOT_USED]);
    let numbers = numbers.chain(pixels).chain(capabilities);
    let header = numbers.flat_map(u32::to_le_bytes);
    b"DDS ".iter().copied().chain(header).collect()
}

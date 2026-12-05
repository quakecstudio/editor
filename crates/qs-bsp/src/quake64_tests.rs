// SPDX-License-Identifier: GPL-3.0-or-later

//! Quake 64's version (BSP-25), as QuakeSpasm's `Mod_LoadBrushModel` loads it.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use super::fixtures::{BspSpec, TextureSpec, texture};
use super::*;

fn read(spec: &BspSpec, loader: BspLoader) -> Result<Bsp<'static>, BspError> {
    Bsp::read(Vec::leak(spec.build()), loader)
}

/// The base as Quake 64's, its lighting two bytes a sample.
fn quake64() -> BspSpec {
    BspSpec {
        version: BspVersion::Quake64,
        lighting: (0..50).collect(),
        ..BspSpec::default()
    }
}

/// [`quake64`] with one 16 by 16 texture `name` of `shift`, `trailer` after its header's
/// pixels, or after the header alone when `external`.
fn quake64_texture(name: &'static [u8], shift: u32, external: bool) -> BspSpec {
    BspSpec {
        textures: Some(vec![Some(TextureSpec {
            name,
            width: 16,
            height: 16,
            pixel: 7,
            trailer: &[1, 2, 3, 4],
            external,
            shift,
        })]),
        ..quake64()
    }
}

// spec BSP-20.22: the FitzQuake lineage's loader reads Quake 64's version; WinQuake's and
// GLQuake's fail it with BSP-1.2's error
// spec BSP-25.1: Quake 64's version is ' 46Q' as read, its lumps BSP29's
#[test]
fn quake64_reads_as_bsp29() {
    assert_eq!(
        BSP_QUAKE64_VERSION,
        (i32::from(b'Q') << 24) | (i32::from(b'6') << 16) | (i32::from(b'4') << 8) | 0x20
    );
    let bsp = read(&quake64(), BspLoader::default()).unwrap();
    assert_eq!(bsp.version, BspVersion::Quake64);
    let base = read(&BspSpec::default(), BspLoader::default()).unwrap();
    assert_eq!(bsp.planes, base.planes);
    assert_eq!(bsp.nodes, base.nodes);
    assert_eq!(bsp.leafs, base.leafs);
    assert_eq!(bsp.faces, base.faces);
    assert_eq!(bsp.clipnodes, base.clipnodes);
    assert_eq!(bsp.models, base.models);
    for loader in [BspLoader::WinQuake, BspLoader::GlQuake] {
        assert_eq!(
            read(&quake64(), loader),
            Err(BspError::WrongVersion {
                version: BSP_QUAKE64_VERSION
            })
        );
    }
}

// spec BSP-25.2: a texture's header is 44 bytes, its shift after the size and its pixels after
// the offsets; one a WAD gives has no shift
#[test]
fn a_texture_has_its_shift_and_pixels_after_the_longer_header() {
    let bsp = read(&quake64_texture(b"wall", 3, false), BspLoader::default()).unwrap();
    let texture = bsp.textures[0].as_ref().unwrap();
    assert_eq!(texture.shift, 3);
    assert_eq!(texture.offsets, [44, 300, 364, 380]);
    assert_eq!(texture.mip(0), Some(&[7; 256][..]));
    assert_eq!(texture.mip(1), None, "level 0 alone");
    assert_eq!(texture.levels, MipLevels::First);
    let base = read(&BspSpec::default(), BspLoader::default()).unwrap();
    assert_eq!(base.textures[0].as_ref().unwrap().shift, 0);
}

// spec BSP-25.2: the end of the lump cuts the pixels where a 40-byte header's would start, so
// the 4 bytes after the lump in the file are read; the shift is the offset QuakeSpasm tests for
// an external texture, so a texture of shift 0 is looked for in the WADs
#[test]
fn the_pixels_run_4_bytes_past_the_lump() {
    let spec = quake64_texture(b"wall", 2, true);
    let file = Vec::leak(spec.build());
    let bsp = Bsp::read(file, BspLoader::default()).unwrap();
    let texture = bsp.textures[0].as_ref().unwrap();
    let next = bsp.lumps[LumpId::Vertexes.index()].fileofs;
    let next = usize::try_from(next).unwrap();
    assert_eq!(texture.pixels[..4], [1, 2, 3, 4]);
    assert_eq!(texture.pixels[4..], file[next..next + 4]);
    assert_eq!(texture.mip(0), None, "fewer than 256 pixels");
}

// spec BSP-25.3: a size that is not a multiple of 16 loads, as BSP-20.4's does, without its
// warning
#[test]
fn an_unaligned_texture_loads() {
    let mut spec = quake64_texture(b"wall", 0, false);
    if let Some(Some(texture)) = spec.textures.as_mut().and_then(|t| t.first_mut()) {
        texture.width = 24;
        texture.height = 8;
    }
    let bsp = read(&spec, BspLoader::default()).unwrap();
    let texture = bsp.textures[0].as_ref().unwrap();
    assert_eq!((texture.width, texture.height), (24, 8));
    assert_eq!(texture.mip(0).map(<[u8]>::len), Some(192));
}

// spec BSP-25.4: a primary animation with a gap is a set of plain textures, where BSP-4.9 fails
// it; a gap in the alternate frames still fails
#[test]
fn an_animation_with_a_gap_is_plain() {
    let gap = |version| BspSpec {
        version,
        lighting: (0..50).collect(),
        textures: Some(vec![texture(b"+0a"), texture(b"+2a")]),
        ..BspSpec::default()
    };
    let bsp = read(&gap(BspVersion::Quake64), BspLoader::default()).unwrap();
    assert!(
        bsp.textures
            .iter()
            .flatten()
            .all(|texture| texture.animation.is_none())
    );
    assert!(matches!(
        read(&gap(BspVersion::Bsp29), BspLoader::default()),
        Err(BspError::MissingFrame { frame: 1, .. })
    ));
    let alternate = BspSpec {
        textures: Some(vec![texture(b"+0a"), texture(b"+aa"), texture(b"+ca")]),
        ..quake64()
    };
    assert!(matches!(
        read(&alternate, BspLoader::default()),
        Err(BspError::MissingFrame { frame: 1, .. })
    ));
}

// spec BSP-25.5: each 16-bit sample unpacks to red, green and blue as `Mod_LoadLighting`
// shifts them; an odd last byte is left out
#[test]
fn a_sample_unpacks_from_16_bits() {
    let light = BspVersion::Quake64.lightdata(&[0xff, 0xff, 0x07, 0xc0, 0x08, 0x01, 9]);
    assert_eq!(light, [0xf8, 230, 252, 0, 230, 0, 0x08, 0, 4]);
}

// spec BSP-25.6: `lofs /= 2` truncates toward zero before -1 means no samples: -1 has samples
// from the first, -2 and -3 none; the samples are 2 bytes in the lump and 3 in the light data
#[test]
fn the_light_offset_is_halved() {
    let version = BspVersion::Quake64;
    assert_eq!(version.lofs(-1), 0);
    assert_eq!(version.lump_start(-1), Some(0));
    assert_eq!(version.lump_start(-2), None);
    assert_eq!(version.lump_start(-3), None);
    assert_eq!(version.lump_start(5), Some(4));
    assert_eq!(version.lightdata_start(5), Some(6));
    assert_eq!(BspVersion::Bsp29.lump_start(-1), None);
    assert_eq!(BspVersion::Valve.lightdata_start(5), Some(5));
    let mut spec = quake64();
    spec.faces[0].lightofs = -1;
    spec.texinfo[0].miptex = 7;
    let bsp = read(&spec, BspLoader::default()).unwrap();
    let face = &bsp.faces[0];
    assert_eq!(bsp.face_samples(face).map(<[u8]>::len), Some(50));
    // BSP-20.11: a missing texture's face with samples is not tiled.
    assert_eq!(face.flags, SURF_NOTEXTURE);
    spec.faces[0].lightofs = 2;
    assert!(
        matches!(
            read(&spec, BspLoader::default()),
            Err(BspError::BadIndex { .. })
        ),
        "50 bytes from the second sample pass the lump"
    );
}

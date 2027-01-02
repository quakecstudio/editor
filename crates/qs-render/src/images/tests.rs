// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

#![expect(
    clippy::indexing_slicing,
    clippy::unwrap_used,
    reason = "test code: an image that is not there fails the test"
)]

use super::*;
use crate::mesh::tests::palette;
use crate::picture::tests::solid;

const RED: [u8; 4] = [200, 0, 0, 255];
const GREEN: [u8; 4] = [0, 200, 0, 255];
const CLEAR: [u8; 4] = [200, 100, 50, 51];

/// The images `asked` of a model `model`, in a game with `files`. Each file is as deep in the search
/// path as it says.
fn found(model: &str, files: &[(&str, usize, Vec<u8>)], asked: &[Asked]) -> Vec<Option<SkinImage>> {
    let file = |name: &str| files.iter().find(|(known, _, _)| *known == name);
    let palette = palette();
    let files = ImageFiles {
        read: &|name| file(name).map(|(_, _, bytes)| bytes.clone()),
        rank: &|name| file(name).map(|(_, depth, _)| *depth),
        palette: &palette,
    };
    let mut images = ModelImages::new(files, model);
    let places: Vec<_> = asked.iter().map(|one| images.find(one.clone())).collect();
    let images = images.into_images();
    let of = |place: Option<usize>| place.map(|place| images[place].clone());
    places.into_iter().map(of).collect()
}

fn asked(name: &str) -> Asked {
    Asked {
        image: ImageUse::new(name),
        opacity: Opacity::Kept,
        home: Home::WithModel,
    }
}

/// The first texel of the image `name` of `progs/a.iqm`, where `files` are red or green.
fn texel(name: &str, files: &[(&str, usize, [u8; 4])]) -> Option<[u8; 4]> {
    let files: Vec<_> = files
        .iter()
        .map(|(name, depth, color)| (*name, *depth, solid([1, 1], *color)))
        .collect();
    let [image] = &found("progs/a.iqm", &files, &[asked(name)])[..] else {
        return None;
    };
    image.as_ref()?.image.rgba.first_chunk().copied()
}

// spec FTEMAT-7.2: the folders that an image is looked for in
#[test]
fn an_image_is_found_in_its_folders() {
    for file in [
        "dds/skin.dds",
        "textures/progs/skin.tga",
        "textures/models/skin.png",
        "progs/skin.tga",
        "models/skin.tga",
        "textures/skin.tga",
        "override/skin.tga",
        "skin.lmp",
    ] {
        assert_eq!(texel("skin", &[(file, 0, RED)]), Some(RED), "{file}");
    }
    // One without a folder is not looked for at the top.
    assert_eq!(texel("skin", &[("skin.tga", 0, RED)]), None);
    assert_eq!(texel("a/skin", &[("a/skin.tga", 0, RED)]), Some(RED));
    assert_eq!(texel("a/skin", &[("progs/skin.tga", 0, RED)]), Some(RED));
    assert_eq!(texel("file:skin", &[("skin.tga", 0, RED)]), Some(RED));
    assert_eq!(texel("file:skin", &[("progs/skin.tga", 0, RED)]), None);
    assert_eq!(texel("no:skin", &[("progs/skin.tga", 0, RED)]), Some(RED));
}

// spec FTEMAT-7.2: an extension that images have is left out, and another is part of the name
#[test]
fn an_image_has_one_of_several_extensions() {
    assert_eq!(texel("skin.pcx", &[("progs/skin.tga", 0, RED)]), Some(RED));
    assert_eq!(texel("skin.TGA", &[("progs/skin.png", 0, RED)]), Some(RED));
    assert_eq!(texel("a.b_c", &[("progs/a.b_c.tga", 0, RED)]), Some(RED));
    assert_eq!(texel("a.b_c.tga", &[("progs/a_c.tga", 0, RED)]), Some(RED));
    assert_eq!(texel("a.b_c", &[("a.b_c", 0, RED)]), Some(RED));
}

// spec FTEMAT-7.3: the file that is the soonest in the search path counts, and then the first
#[test]
fn a_mods_image_comes_before_its_games() {
    let both = |first, second| {
        let files = [
            ("textures/progs/skin.tga", first, RED),
            ("progs/skin.tga", second, GREEN),
        ];
        texel("skin", &files)
    };
    assert_eq!(both(1, 0), Some(GREEN));
    assert_eq!(both(0, 1), Some(RED));
    assert_eq!(both(1, 1), Some(RED));
}

// spec FTEMAT-7.4: the model's folder is looked in for a material without a folder in its name
#[test]
fn a_materials_own_folder_is_its_home() {
    assert_eq!(Home::of("skin"), Home::WithModel);
    assert_eq!(Home::of("models/skin"), Home::Apart);
    let files = [("progs/skin.tga", 0, solid([1, 1], RED))];
    let apart = Asked {
        home: Home::Apart,
        ..asked("skin")
    };
    assert_eq!(found("progs/a.iqm", &files, &[apart]), [None]);
    assert_eq!(found("a.iqm", &files, &[asked("skin")]), [None]);
}

// spec FTEMAT-7.1: an image is read once, and once for each way that it is asked for
// spec FTEMAT-7.5: its alpha may be left out, or its colours multiplied by it
#[test]
fn an_image_is_read_as_it_is_asked_for() {
    let reads = core::cell::Cell::new(0);
    let palette = palette();
    let files = ImageFiles {
        read: &|_| {
            reads.set(reads.get() + 1);
            Some(solid([1, 1], CLEAR))
        },
        rank: &|name| (name == "progs/skin.tga").then_some(0),
        palette: &palette,
    };
    let mut images = ModelImages::new(files, "progs/a.iqm");
    let solid = Asked {
        opacity: Opacity::Solid,
        ..asked("skin")
    };
    let multiplied = ImageUse {
        alpha: Alpha::Multiplied,
        filter: Filter::Nearest,
        wrap: Wrap::Clamp,
        ..ImageUse::new("skin")
    };
    let multiplied = Asked {
        image: multiplied,
        ..asked("skin")
    };
    let wanted = [asked("skin"), solid, multiplied, asked("none")];
    let mut places = || wanted.clone().map(|one| images.find(one));
    assert_eq!(places(), [Some(0), Some(1), Some(2), None]);
    assert_eq!(places(), [Some(0), Some(1), Some(2), None]);
    assert_eq!(reads.get(), 3);
    let images = images.into_images();
    let texels: Vec<_> = images.iter().map(|one| &one.image.rgba[..]).collect();
    let [red, green, blue, _] = CLEAR;
    let wanted: [&[u8]; 3] = [&CLEAR, &[red, green, blue, 255], &[40, 20, 10, 51]];
    assert_eq!(texels, wanted);
    let reading = Reading {
        filter: Filter::Nearest,
        wrap: Wrap::Clamp,
    };
    assert_eq!(images[2].reading, reading);
    assert_eq!(images[0].reading, Reading::default());
}

// spec FTEMAT-7.6: white, black and the image for one that is missing are no files
#[test]
fn some_images_are_no_files() {
    let asked = [ImageUse::WHITE, ImageUse::BLACK, ImageUse::MISSING].map(asked);
    let images = found("progs/a.iqm", &[], &asked);
    let of = |n: usize| images[n].as_ref().map(|one| one.image.rgba.as_slice());
    assert_eq!(of(0), Some(&[255; 4][..]));
    assert_eq!(of(1), Some(&[0, 0, 0, 255][..]));
    let checker = of(2).map_or_default(<[u8]>::to_vec);
    let colors: std::collections::BTreeSet<_> = checker.chunks(4).collect();
    let palette = palette();
    let wanted = [palette.rgba(0), palette.rgba(255)];
    assert_eq!(colors, wanted.iter().map(|color| &color[..]).collect());
}

/// `image` as a file of `format`.
fn encoded(format: image::ImageFormat) -> Vec<u8> {
    let picture = image::RgbImage::from_pixel(8, 8, image::Rgb([200, 0, 0]));
    let mut bytes = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut bytes, format).unwrap();
    bytes.into_inner()
}

/// The blocks of an 8 by 8 picture, all in the first colour of their two: a red one.
fn blocks() -> Vec<u8> {
    [0, 0xf8, 0, 0, 0, 0, 0, 0].repeat(4)
}

/// A `.ktx` file of `kind` with `faces` sides, whose numbers are in the order that `order` says.
fn ktx(kind: u32, faces: u32, order: u32) -> Vec<u8> {
    let mut bytes = b"\xabKTX 11\xbb\r\n\x1a\n".to_vec();
    let of_blocks = blocks();
    let size = u32::try_from(of_blocks.len()).unwrap();
    let numbers = [order, 0, 1, 0, kind, 0x1907, 8, 8, 0, 0, faces, 1, 4];
    bytes.extend(numbers.into_iter().flat_map(u32::to_le_bytes));
    bytes.extend(b"key\0");
    bytes.extend(size.to_le_bytes());
    bytes.extend(of_blocks);
    bytes
}

// spec FTEMAT-7.7: what is in a file says what kind of image it is
#[test]
fn a_file_is_known_by_what_is_in_it() {
    use image::ImageFormat as Format;
    const IN_ORDER: u32 = 0x0403_0201;
    const DXT1: u32 = 0x83f0;
    let palette = palette();
    let read = |bytes: &[u8]| {
        let image = Image::of_file(bytes, &palette)?;
        let [red, green, blue, _] = *image.rgba.first_chunk()?;
        Some(([image.width, image.height], [red, green, blue]))
    };
    for format in [Format::Png, Format::Bmp] {
        let wanted = Some(([8, 8], [200, 0, 0]));
        assert_eq!(read(&encoded(format)), wanted, "{format:?}");
    }
    let (size, [red, green, blue]) = read(&encoded(Format::Jpeg)).unwrap();
    assert_eq!(size, [8, 8]);
    assert!(red > 190 && green < 10 && blue < 10);
    assert_eq!(read(&solid([2, 3], RED)), Some(([2, 3], [200, 0, 0])));
    assert_eq!(read(&ktx(DXT1, 1, IN_ORDER)), Some(([8, 8], [255, 0, 0])));
    for refused in [
        ktx(DXT1, 6, IN_ORDER),
        ktx(DXT1, 1, 0x0102_0304),
        ktx(0x8c3d, 1, IN_ORDER),
        ktx(DXT1, 1, IN_ORDER)[..50].to_vec(),
        b"no image at all".to_vec(),
        Vec::new(),
    ] {
        assert_eq!(read(&refused), None);
    }
    // A picture of Quake's: its size, and then its colours. The last one is a hole.
    let picture = [2, 0, 0, 0, 1, 0, 0, 0, 7, 255];
    let image = Image::of_file(&picture, &palette).unwrap();
    assert_eq!(image.rgba[..4], palette.rgba(7));
    assert_eq!(image.rgba[7], 0);
}

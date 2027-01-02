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
    // What a script names is where it says.
    let said = |folder: &str| {
        let file = format!("{folder}skin.tga");
        let files = [(file.as_str(), 0, solid([1, 1], RED))];
        let asked = Asked {
            home: Home::Said,
            ..asked("skin")
        };
        found("progs/a.iqm", &files, &[asked])[0].is_some()
    };
    let places = ["textures/", "override/", "progs/", "models/", ""].map(said);
    assert_eq!(places, [true, true, false, false, false]);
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
        ktx(0x8dbb, 1, IN_ORDER),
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

/// The header of a `.dds` file of the size `[width, height]`, with the texels `kind`.
fn dds([width, height]: [u32; 2], kind: [u32; 7], rest: &[u8]) -> Vec<u8> {
    let mut numbers = [0; 31];
    numbers[..4].copy_from_slice(&[124, 0, height, width]);
    numbers[19..26].copy_from_slice(&kind);
    let mut bytes = b"DDS ".to_vec();
    bytes.extend(numbers.into_iter().flat_map(u32::to_le_bytes));
    bytes.extend(rest);
    bytes
}

/// What says that the texels are of the kind `name`.
fn kind_named(name: [u8; 4]) -> [u32; 7] {
    [4, u32::from_le_bytes(name), 0, 0, 0, 0, 0]
}

fn texels(bytes: &[u8]) -> Option<Vec<[u8; 4]>> {
    let image = Image::of_file(bytes, &palette())?;
    Some(image.rgba.as_chunks().0.to_vec())
}

const BLACK: [u8; 4] = [0, 0, 0, 255];
const HOLE: [u8; 4] = [0; 4];
/// A block whose colours are black and white. Its first row has each of its four colours, and the
/// other rows the first.
const COLORS: [u8; 8] = [0, 0, 0xff, 0xff, 0b1110_0100, 0, 0, 0];
/// The same with the two the other way round, which makes the other two a third each.
const THIRDS: [u8; 8] = [0xff, 0xff, 0, 0, 0b1110_0100, 0, 0, 0];

fn gray(level: u8) -> [u8; 4] {
    [level, level, level, 255]
}

// spec FTEMAT-7.10: the colours of a block, and when one of them is a hole
#[test]
fn a_block_has_four_colours() {
    let row = |name: [u8; 4], block: &[u8]| {
        let image = texels(&dds([4, 4], kind_named(name), block)).unwrap();
        assert_eq!(image.len(), 16);
        assert!(image[4..].iter().all(|texel| *texel == image[4]));
        image[..4].to_vec()
    };
    let thirds = [gray(255), BLACK, gray(170), gray(85)];
    assert_eq!(row(*b"DXT1", &COLORS), [BLACK, gray(255), gray(127), HOLE]);
    assert_eq!(row(*b"DXT1", &THIRDS), thirds);
    // With alphas of their own, blocks have no holes.
    let solid = [[255; 8], COLORS].concat();
    let thirds = [BLACK, gray(255), gray(85), gray(170)];
    for name in [*b"DXT2", *b"DXT3", *b"DXT4", *b"DXT5"] {
        assert_eq!(row(name, &solid), thirds, "{name:?}");
    }
    // OpenGL's first kind has none either.
    let first = |kind| {
        let mut file = ktx(kind, 1, 0x0403_0201);
        let start = file.len() - 32;
        file[start..start + 8].copy_from_slice(&COLORS);
        texels(&file).unwrap()[3]
    };
    assert_eq!([0x83f0, 0x8c4c].map(first), [BLACK; 2]);
    assert_eq!([0x83f1, 0x8c4d].map(first), [HOLE; 2]);
}

// spec FTEMAT-7.10: the alphas of a block
#[test]
fn a_block_may_have_alphas() {
    let alphas = |name: [u8; 4], alphas: [u8; 8]| {
        let block = [alphas, COLORS].concat();
        let image = texels(&dds([4, 4], kind_named(name), &block)).unwrap();
        image
            .iter()
            .map(|[_, _, _, alpha]| *alpha)
            .collect::<Vec<_>>()
    };
    let steps = alphas(*b"DXT3", [0x10, 0xf8, 0, 0, 0, 0, 0, 0xf0]);
    assert_eq!(steps[..5], [0, 17, 136, 255, 0]);
    assert_eq!(steps[15], 255);
    // Each of the eight, three bits for each texel.
    let places = [0b1000_1000, 0b1100_0110, 0b1111_1010];
    let graded = |from, to| {
        let [a, b, c] = places;
        alphas(*b"DXT5", [from, to, a, b, c, 0, 0, 0])
    };
    assert_eq!(graded(70, 0)[..8], [70, 0, 60, 50, 40, 30, 20, 10]);
    assert_eq!(graded(0, 50)[..8], [0, 50, 10, 20, 30, 40, 0, 255]);
    assert_eq!(graded(9, 9)[..8], [9, 9, 9, 9, 9, 9, 0, 255]);
}

// spec FTEMAT-7.10: a block at the edge may be cut
#[test]
fn an_image_of_blocks_has_any_size() {
    let blocks = [THIRDS, COLORS, COLORS, THIRDS].concat();
    let file = dds([5, 6], kind_named(*b"DXT1"), &blocks);
    let image = texels(&file).unwrap();
    assert_eq!(image.len(), 30);
    assert_eq!(image[..5], [gray(255), BLACK, gray(170), gray(85), BLACK]);
    assert_eq!(
        image[20..25],
        [BLACK, gray(255), gray(127), HOLE, gray(255)]
    );
    assert_eq!(texels(&file[..file.len() - 1]), None);
    let small = dds([1, 1], kind_named(*b"DXT1"), &THIRDS);
    assert_eq!(texels(&small), Some(vec![gray(255)]));
}

// spec FTEMAT-7.11: the ways that a `.dds` file may keep its texels
#[test]
fn a_dds_file_has_texels_under_masks() {
    let first =
        |kind: [u32; 7], rest: &[u8]| texels(&dds([1, 1], kind, rest)).map(|image| image[0]);
    let masks =
        |bits, [red, green, blue, alpha]: [u32; 4]| [0x41, 0, bits, red, green, blue, alpha];
    let low = [0xff, 0xff00, 0xff_0000, 0xff00_0000];
    let high = [0xff_0000, 0xff00, 0xff, 0xff00_0000];
    let four = [10, 20, 30, 40];
    assert_eq!(first(masks(32, low), &four), Some([10, 20, 30, 40]));
    assert_eq!(first(masks(32, high), &four), Some([30, 20, 10, 40]));
    let [red, green, blue, _] = high;
    let no_alpha = [red, green, blue, 0];
    assert_eq!(first(masks(32, no_alpha), &four), Some([30, 20, 10, 255]));
    assert_eq!(first(masks(24, no_alpha), &four), Some([30, 20, 10, 255]));
    for (masks_of, texel, wanted) in [
        ([0xf800, 0x07e0, 0x001f, 0], 0xf81f_u16, [255, 0, 255, 255]),
        ([0x7c00, 0x03e0, 0x001f, 0x8000], 0x83e0, [0, 255, 0, 255]),
        ([0x0f00, 0x00f0, 0x000f, 0xf000], 0x8f01, [255, 0, 17, 136]),
    ] {
        assert_eq!(
            first(masks(16, masks_of), &texel.to_le_bytes()),
            Some(wanted)
        );
    }
    let ten = [0x3ff0_0000, 0xf_fc00, 0x3ff, 0xc000_0000];
    let texel = 0x8000_03ff_u32.to_le_bytes();
    assert_eq!(first(masks(32, ten), &texel), Some([0, 0, 255, 170]));
    const GRAY: u32 = 0x2_0000;
    let gray_of = |bits, alpha| [GRAY, 0, bits, 0xff, 0, 0, alpha];
    assert_eq!(first(gray_of(8, 0), &[7]), Some(gray(7)));
    assert_eq!(first(gray_of(16, 0xff00), &[7, 9]), Some([7, 7, 7, 9]));
    assert_eq!(first(masks(8, [0xff, 0, 0, 0]), &[7]), Some([7, 0, 0, 255]));
    assert_eq!(first(masks(12, low), &four), None);
    assert_eq!(first(masks(32, low), &four[..3]), None);
}

// spec FTEMAT-7.11: a kind may be in a header of its own, and a row has no more than its texels
#[test]
fn a_dds_file_may_have_two_headers() {
    let of = |kind: u32, texels_of: &[u8]| {
        let mut rest: Vec<u8> = [kind, 3, 0, 1, 0]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        rest.extend(texels_of);
        texels(&dds([1, 1], kind_named(*b"DX10"), &rest)).map(|image| image[0])
    };
    let four = [10, 20, 30, 40];
    for (kinds, wanted) in [
        ([0x1c, 0x1d], [10, 20, 30, 40]),
        ([0x57, 0x5b], [30, 20, 10, 40]),
        ([0x58, 0x5d], [30, 20, 10, 255]),
    ] {
        assert_eq!(kinds.map(|kind| of(kind, &four)), [Some(wanted); 2]);
    }
    assert_eq!(
        [0x47, 0x48].map(|kind| of(kind, &THIRDS)),
        [Some(gray(255)); 2]
    );
    let steps = [[0xff; 8], THIRDS].concat();
    assert_eq!(
        [0x4a, 0x4b].map(|kind| of(kind, &steps)),
        [Some(gray(255)); 2]
    );
    let grades = [[0; 8], THIRDS].concat();
    assert_eq!(
        [0x4d, 0x4e].map(|kind| of(kind, &grades)),
        [Some([255, 255, 255, 0]); 2]
    );
    for (kind, texel, wanted) in [
        (0x18, 0x8000_03ff_u32, [255, 0, 0, 170]),
        (0x31, 0x0907, [7, 9, 0, 255]),
        (0x3d, 7, [7, 0, 0, 255]),
        (0x55, 0xf81f, [255, 0, 255, 255]),
        (0x56, 0x83e0, [0, 255, 0, 255]),
        (0x73, 0x8f01, [255, 0, 17, 136]),
    ] {
        assert_eq!(of(kind, &texel.to_le_bytes()), Some(wanted), "{kind}");
    }
    assert_eq!(of(0x62, &steps), None);
    assert_eq!(texels(&dds([1, 1], kind_named(*b"ATI2"), &steps)), None);

    let low = [0x41, 0, 32, 0xff, 0xff00, 0xff_0000, 0];
    const ROW: u32 = 8;
    const WHOLE: u32 = 0x8_0000;
    let fits = |kind, flag: u32, bytes: u32| {
        let mut file = dds([8, 8], kind, &[1; 512]);
        file[8..12].copy_from_slice(&flag.to_le_bytes());
        file[20..24].copy_from_slice(&bytes.to_le_bytes());
        texels(&file).is_some()
    };
    assert_eq!([32, 36].map(|row| fits(low, ROW, row)), [true, false]);
    assert_eq!([256, 32].map(|all| fits(low, WHOLE, all)), [true, false]);
    let blocks = kind_named(*b"DXT1");
    // FTE's sum for two blocks of four texels is that of 11 texels.
    assert_eq!([22, 16].map(|row| fits(blocks, ROW, row)), [true, false]);
    assert_eq!([32, 16].map(|all| fits(blocks, WHOLE, all)), [true, false]);
    assert!(fits(blocks, 0, 5));
    let mut other = dds([1, 1], low, &four);
    other[4] = 100;
    assert_eq!(texels(&other), None);
}

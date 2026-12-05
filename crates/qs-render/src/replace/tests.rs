// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;

use super::{Replacement, TextureFiles};
use crate::mesh::Image;
use crate::picture::tests::solid;

/// A texture of `name`, its sky flag `sky`, for [`TextureFiles::replacement`].
fn texture(name: &[u8], sky: bool) -> qs_bsp::Texture<'static> {
    qs_bsp::Texture {
        name: name.to_vec(),
        width: 16,
        height: 16,
        offsets: [0; 4],
        pixels: &[],
        sky,
        palette: None,
        animation: None,
        shift: 0,
        levels: qs_bsp::MipLevels::First,
    }
}

/// The replacement of `name` for the model `model` among `files`.
fn replaced(model: &str, files: &[(&str, Vec<u8>)], name: &[u8]) -> Option<Replacement> {
    let files: HashMap<String, Vec<u8>> = files
        .iter()
        .map(|(name, bytes)| ((*name).to_owned(), bytes.clone()))
        .collect();
    let read = move |name: &str| files.get(name).cloned();
    TextureFiles::new(model, &read).replacement(&texture(name, name.starts_with(b"sky")))
}

/// A 1 by 1 image of `colour`.
fn pixel(colour: [u8; 4]) -> Image {
    Image {
        width: 1,
        height: 1,
        rgba: colour.to_vec(),
    }
}

// spec REND-13.28: a regular texture is looked for in `textures/<map>/` first, then
// `textures/`, as a TGA else a PCX, opaque, with `_glow`, else `_luma`, beside the one found
#[test]
fn a_texture_is_replaced_from_the_maps_directory_first() {
    let red = solid([1, 1], [200, 0, 0, 10]);
    let green = solid([1, 1], [0, 200, 0, 255]);
    let glow = solid([1, 1], [9, 9, 9, 255]);
    let luma = solid([1, 1], [7, 7, 7, 255]);
    let regular = |image, glow| Some(Replacement::Regular { image, glow });
    let files = [
        ("textures/e1m1/wall.tga", red.clone()),
        ("textures/wall.tga", green.clone()),
        ("textures/wall_glow.tga", glow.clone()),
        ("textures/e1m1/wall_luma.tga", luma),
    ];
    assert_eq!(
        replaced("maps/e1m1.bsp", &files, b"wall"),
        regular(pixel([200, 0, 0, 255]), Some(pixel([7, 7, 7, 255])))
    );
    assert_eq!(
        replaced("maps/e1m2.bsp", &files, b"wall"),
        regular(pixel([0, 200, 0, 255]), Some(pixel([9, 9, 9, 255])))
    );
    let both = [
        ("textures/wall.tga", green),
        ("textures/wall_glow.tga", glow),
        ("textures/wall_luma.tga", solid([1, 1], [1, 1, 1, 255])),
    ];
    assert_eq!(
        replaced("maps/e1m1.bsp", &both, b"wall"),
        regular(pixel([0, 200, 0, 255]), Some(pixel([9, 9, 9, 255]))),
        "the glow before the luma"
    );
    assert_eq!(replaced("maps/e1m1.bsp", &both, b"floor"), None);
    // A fence keeps its alpha.
    let fence = [("textures/{grate.tga", red)];
    assert_eq!(
        replaced("maps/e1m1.bsp", &fence, b"{grate"),
        regular(pixel([200, 0, 0, 10]), None)
    );
}

// spec REND-13.28: a warping texture's replacement is `#` and the rest of its name; the sky has
// none
#[test]
fn a_warp_is_named_with_a_hash_and_the_sky_is_not_replaced() {
    let blue = solid([1, 1], [0, 0, 200, 0]);
    let files = [
        ("textures/#water1.tga", blue.clone()),
        ("textures/e1m1/#lava.tga", blue.clone()),
        ("textures/sky1.tga", blue),
    ];
    let warp = Some(Replacement::Warp(pixel([0, 0, 200, 255])));
    assert_eq!(replaced("maps/e1m1.bsp", &files, b"*water1"), warp);
    assert_eq!(replaced("maps/e1m1.bsp", &files, b"!lava"), warp);
    assert_eq!(replaced("maps/e1m1.bsp", &files, b"sky1"), None);
}

// spec REND-13.28: the map's name is the model's past its first 5 bytes, its extension cut
// only when no `/` or `\` follows the last `.`
#[test]
fn the_map_name_strips_the_extension() {
    let read = |_: &str| None;
    let name = |model| TextureFiles::new(model, &read).map_name();
    assert_eq!(name("maps/e1m1.bsp"), "e1m1");
    assert_eq!(name("maps/b_bh25.bsp"), "b_bh25");
    assert_eq!(name("maps/dir.v2/start"), "dir.v2/start");
    assert_eq!(name("maps/start"), "start");
    assert_eq!(name("maps/.bsp"), ".bsp");
    assert_eq!(name("maps"), "");
}

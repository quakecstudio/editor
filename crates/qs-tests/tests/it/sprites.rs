// SPDX-License-Identifier: GPL-3.0-or-later

//! A sprite made from PNG pictures by `sprite.import` (L-237), loaded and drawn as the preview
//! host loads and draws one.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use std::path::Path;

use qc_project::FsLoader;
use qs_client::{EntScale, ModelInfo, ModelKind};
use qs_commands::{Registry, Session};
use qs_mdl::spr::Sprite;
use qs_render::{Eye, Palette, SpriteEntity, SpriteModel};
use qs_units::Vec3;
use qs_wad::texture::Palette as WadPalette;
use qs_workbench::{Config, Preview, PreviewConfig, Workbench, register, register_preview};
use serde_json::json;

use crate::compile_profile::Context;

/// A palette whose colour `n` is `(n, 255 - n, n / 2)`: every colour its own.
fn palette() -> Vec<u8> {
    (0..=u8::MAX).flat_map(|n| [n, !n, n >> 1]).collect()
}

// spec REND-11.2: a sprite sprite.import made from PNGs loads in the preview host's renderer,
// each clear pixel of the pictures transparent and each other its colour, and is drawn
#[test]
fn a_sprite_made_from_pictures_is_drawn_with_its_clear_pixels_left_out() {
    let root = std::env::temp_dir().join(format!("qs-it-sprites-{}", std::process::id()));
    let _gone = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("gfx")).unwrap();
    std::fs::write(root.join("progs.src"), "progs.dat\nworld.qc\n").unwrap();
    std::fs::write(root.join("world.qc"), "void() worldspawn = {};\n").unwrap();
    std::fs::write(root.join("gfx/palette.lmp"), palette()).unwrap();
    // A flame of 2 by 2 whose left column is clear, and a frame of a group all coloured.
    let mut flame = image::RgbaImage::new(2, 2);
    flame.put_pixel(1, 0, image::Rgba([40, 215, 20, 255]));
    flame.put_pixel(1, 1, image::Rgba([41, 214, 20, 255]));
    flame.save(root.join("flame.png")).unwrap();
    image::RgbaImage::from_pixel(2, 2, image::Rgba([7, 248, 3, 255]))
        .save(root.join("glow.png"))
        .unwrap();
    let mut registry = Registry::new();
    register(&mut registry).unwrap();
    register_preview(&mut registry).unwrap();
    let context = Context {
        workbench: Workbench::new(FsLoader, Config::default()),
        preview: Preview::new(PreviewConfig {
            host: None,
            app: Path::new("/nowhere/app").to_path_buf(),
            game: None,
            hexen2_game: None,
            extra: Vec::new(),
        }),
    };
    let mut session = Session::new(context, registry);
    session
        .execute("project.open", json!({ "path": root }))
        .unwrap();
    let path = root.join("progs/flame.spr");
    session
        .execute(
            "sprite.import",
            json!({ "path": path, "frames": [
                { "entry": "single", "picture": { "png_path": root.join("flame.png") } },
                { "entry": "group", "pictures": [
                    { "png_path": root.join("glow.png"), "seconds": 0.25 },
                ] },
            ] }),
        )
        .unwrap();
    let bytes = std::fs::read(&path).unwrap();
    // The host's client takes the model's frames and bounds from it.
    let info = ModelInfo::sprite(&Sprite::read(&bytes).unwrap());
    assert_eq!(info.kind, ModelKind::Sprite { frames: 2 });
    assert!(info.random_sync, "sprgen's default sync");
    let lmp = palette();
    let palette = Palette::from(&WadPalette::from_lmp(&lmp).unwrap());
    let model = SpriteModel::read(
        "progs/flame.spr",
        &bytes,
        &palette,
        qc_progs::ModelFormats::Id,
    )
    .unwrap();
    let images = model.images();
    assert_eq!(images.len(), 2);
    let clear = [0, 0, 0, 0];
    let texel = |image: usize, n: usize| &images[image].rgba[n * 4..n * 4 + 4];
    assert_eq!(texel(0, 0), clear);
    assert_eq!(texel(0, 2), clear);
    assert_eq!(texel(0, 1), [40, 215, 20, 255]);
    assert_eq!(texel(0, 3), [41, 214, 20, 255]);
    assert!((0..4).all(|n| texel(1, n) == [7, 248, 3, 255]));
    let eye = Eye {
        origin: Vec3::new(-64.0, 0.0, 0.0),
        forward: Vec3::new(1.0, 0.0, 0.0),
        right: Vec3::new(0.0, -1.0, 0.0),
        up: Vec3::new(0.0, 0.0, 1.0),
    };
    let mut quad = Vec::new();
    let entity = |frame| SpriteEntity {
        origin: Vec3::ZERO,
        angles: [0.0; 3],
        frame,
        syncbase: 0.0,
        scale: EntScale::DEFAULT,
    };
    assert_eq!(model.draw(&entity(0), 0.0, &eye, &mut quad), Some(0));
    assert_eq!(quad.len(), 6);
    assert_eq!(model.draw(&entity(1), 0.0, &eye, &mut quad), Some(1));
}

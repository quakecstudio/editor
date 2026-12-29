// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "test code: a failed unwrap, index or match is a failed test"
)]

use std::path::{Path, PathBuf};

use qc_project::FsLoader;
use qs_commands::{Registry, Session};
use qs_mdl::spr::{SPR_ST_SYNC, SPR_VP_PARALLEL, SPR_VP_PARALLEL_UPRIGHT, SpriteFrameEntry};
use serde_json::json;

use super::*;
use crate::map::compile::tests::Context;
use crate::preview::{Preview, PreviewConfig};
use crate::{Config, Workbench, register, register_preview};

/// A palette whose colour `n` is `(n, 255 - n, n / 2)`: every colour its own.
fn palette() -> Vec<u8> {
    (0..=u8::MAX).flat_map(|n| [n, !n, n >> 1]).collect()
}

/// A project in a folder of its own, with that palette, and a session over it.
fn project(name: &str) -> (PathBuf, Session<Context>) {
    let dir = std::env::temp_dir().join(format!("qs-wb-sprites-{name}-{}", std::process::id()));
    let _gone = std::fs::remove_dir_all(&dir);
    let root = dir.join("mod");
    std::fs::create_dir_all(root.join("gfx")).unwrap();
    std::fs::write(root.join("progs.src"), "progs.dat\nworld.qc\n").unwrap();
    std::fs::write(root.join("world.qc"), "void() worldspawn = {};\n").unwrap();
    std::fs::write(root.join("gfx/palette.lmp"), palette()).unwrap();
    let mut registry = Registry::new();
    register(&mut registry).unwrap();
    register_preview(&mut registry).unwrap();
    let context = Context::new(
        Workbench::new(FsLoader, Config::default()),
        Preview::new(PreviewConfig {
            host: None,
            app: Path::new("/nowhere/app").to_path_buf(),
            game: None,
            hexen2_game: None,
            extra: Vec::new(),
        }),
    );
    let mut session = Session::new(context, registry);
    session
        .execute("project.open", json!({ "path": root }))
        .unwrap();
    (root, session)
}

/// A PNG of `width` by `height` at `path`: pixel `n` row by row is the palette's colour
/// `colour + n`, and the top-left pixel is clear.
fn png(path: &Path, width: u32, height: u32, colour: u8) {
    let mut picture = image::RgbaImage::new(width, height);
    for (n, pixel) in picture.pixels_mut().enumerate() {
        let index = colour.wrapping_add(u8::try_from(n).unwrap());
        *pixel = image::Rgba([index, !index, index >> 1, u8::MAX]);
    }
    picture.put_pixel(0, 0, image::Rgba([1, 2, 3, 0]));
    picture.save(path).unwrap();
}

// spec SPR-3.3: sprite.import makes a sprite of single frames and a group from PNGs, each
// pixel its nearest colour, a clear one 255, each group frame ending at the sum of the times;
// sprite.inspect reads it back
#[test]
fn pictures_make_a_sprite_that_reads_back() {
    let (root, mut session) = project("import");
    for (name, colour) in [("flame0", 10), ("flame1", 20), ("flame2", 30)] {
        png(&root.join(format!("{name}.png")), 4, 2, colour);
    }
    let path = root.join("progs/flame.spr");
    let picture = |name: &str| root.join(format!("{name}.png"));
    let made: SpriteImported = serde_json::from_value(
        session
            .execute(
                SPRITE_IMPORT,
                json!({
                    "path": path,
                    "frames": [
                        { "entry": "single", "picture": { "png_path": picture("flame0") } },
                        { "entry": "group", "pictures": [
                            { "png_path": picture("flame1"), "seconds": 0.2 },
                            { "png_path": picture("flame2"), "centre": [1, 2] },
                        ] },
                    ],
                    "sync": "together",
                }),
            )
            .unwrap(),
    )
    .unwrap();
    assert_eq!(made.frames, 2);
    assert_eq!(made.size, [4, 2]);
    assert_eq!(made.transparent, 3);
    let bytes = std::fs::read(&path).unwrap();
    let sprite = Sprite::read(&bytes).unwrap();
    assert_eq!(sprite.header.sprite_type, SPR_VP_PARALLEL);
    assert_eq!(sprite.header.sync_type, SPR_ST_SYNC);
    let SpriteFrameEntry::Single(first) = &sprite.frames[0] else {
        panic!("the first entry is one frame")
    };
    assert_eq!(first.pixels, [255, 11, 12, 13, 14, 15, 16, 17]);
    // sprgen's middle: two across and one down.
    assert_eq!(first.origin, [-2, 1]);
    let inspected: SpriteInspected = serde_json::from_value(
        session
            .execute(SPRITE_INSPECT, json!({ "path": path }))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(inspected.orientation, Some(SpriteOrientation::Parallel));
    assert_eq!(inspected.sync, Some(SpriteSync::Together));
    assert_eq!(inspected.entries.len(), 2);
    assert!(inspected.entries[0].ends.is_empty());
    let group = &inspected.entries[1];
    assert_eq!(group.ends, [0.2, 0.2_f32 + 0.1]);
    assert_eq!(group.frames[1].centre, [1, 2]);
    assert_eq!(group.frames[1].transparent, 1);
    // A sprite there already is not written over.
    let again = session
        .execute(
            SPRITE_IMPORT,
            json!({ "path": path, "frames": [
                { "entry": "single", "picture": { "png_path": picture("flame0") } },
            ], "orientation": "parallel_upright" }),
        )
        .unwrap_err();
    assert!(again.to_string().contains("there already"), "{again}");
    let other = root.join("progs/upright.spr");
    session
        .execute(
            SPRITE_IMPORT,
            json!({ "path": other, "frames": [
                { "entry": "single", "picture": { "png_path": picture("flame0") } },
            ], "orientation": "parallel_upright" }),
        )
        .unwrap();
    let bytes = std::fs::read(&other).unwrap();
    assert_eq!(
        Sprite::read(&bytes).unwrap().header.sprite_type,
        SPR_VP_PARALLEL_UPRIGHT
    );
}

// spec SPR-3.4: pictures that make no sprite the engine loads are refused, and nothing is
// written
#[test]
fn what_makes_no_sprite_is_refused() {
    let (root, mut session) = project("refused");
    png(&root.join("one.png"), 2, 2, 0);
    let path = root.join("progs/bad.spr");
    let empty = session
        .execute(
            SPRITE_IMPORT,
            json!({ "path": path, "frames": [{ "entry": "group", "pictures": [] }] }),
        )
        .unwrap_err();
    assert!(empty.to_string().contains("no frame"), "{empty}");
    let zero = session
        .execute(
            SPRITE_IMPORT,
            json!({ "path": path, "frames": [{ "entry": "group", "pictures": [
                { "png_path": root.join("one.png"), "seconds": 0.0 },
            ] }] }),
        )
        .unwrap_err();
    assert!(zero.to_string().contains("not greater than 0"), "{zero}");
    let missing = session
        .execute(
            SPRITE_IMPORT,
            json!({ "path": path, "frames": [
                { "entry": "single", "picture": { "png_path": root.join("none.png") } },
            ] }),
        )
        .unwrap_err();
    assert!(missing.to_string().contains("none.png"), "{missing}");
    std::fs::write(root.join("not.png"), b"text").unwrap();
    let not_png = session
        .execute(
            SPRITE_IMPORT,
            json!({ "path": path, "frames": [
                { "entry": "single", "picture": { "png_path": root.join("not.png") } },
            ] }),
        )
        .unwrap_err();
    assert!(not_png.to_string().contains("not a PNG"), "{not_png}");
    assert!(!path.exists());
    // A model is no sprite.
    std::fs::write(root.join("thing.mdl"), b"IDPO").unwrap();
    let model = session
        .execute(SPRITE_INSPECT, json!({ "path": root.join("thing.mdl") }))
        .unwrap_err();
    assert!(model.to_string().contains("no IDSP id"), "{model}");
}

// spec SPR-1.5: the sprite types and sync types are each their stored value, and an unknown
// value is none
#[test]
fn orientations_and_syncs_are_their_stored_values() {
    for orientation in [
        SpriteOrientation::ParallelUpright,
        SpriteOrientation::FacingUpright,
        SpriteOrientation::Parallel,
        SpriteOrientation::Oriented,
        SpriteOrientation::ParallelOriented,
    ] {
        assert_eq!(
            SpriteOrientation::of(orientation.value()),
            Some(orientation)
        );
    }
    assert_eq!(SpriteOrientation::of(5), None);
    for sync in [SpriteSync::Together, SpriteSync::Random] {
        assert_eq!(SpriteSync::of(sync.value()), Some(sync));
    }
    assert_eq!(SpriteSync::of(2), None);
}

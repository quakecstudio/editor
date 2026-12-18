// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use std::path::{Path, PathBuf};

use qs_commands::Session;
use qs_wad::Wad;
use qs_wad::texture::Palette;
use serde_json::json;

use super::{DitherChoice, MAP_ADD_WAD, TEXTURE_IMPORT, TextureImported, project_wad, quantized};
use crate::MAP_OPEN;
use crate::testing::MapContext;

/// The desktop's keep project, with its palette, WAD and map.
fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/desktop/fixtures/keep")
}

/// A copy of the keep project in a folder of its own named `name`.
fn keep(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("qs-wb-import-{}", std::process::id()))
        .join(name);
    let _gone = std::fs::remove_dir_all(&dir);
    for file in [
        "progs.src",
        "defs.qc",
        "world.qc",
        "maps/keep.map",
        "gfx/keep.wad",
        "gfx/palette.lmp",
    ] {
        let to = dir.join(file);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(fixture().join(file), to).unwrap();
    }
    dir
}

/// A `width` by `height` PNG of one colour, written to `path`.
fn png(path: &Path, width: u32, height: u32, colour: [u8; 4]) {
    let image = image::RgbaImage::from_pixel(width, height, image::Rgba(colour));
    let mut bytes = std::io::Cursor::new(Vec::new());
    image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    std::fs::write(path, bytes.into_inner()).unwrap();
}

fn session(project: Option<&Path>) -> Session<MapContext> {
    project.map_or_else(MapContext::session, MapContext::in_project)
}

fn import(session: &mut Session<MapContext>, params: serde_json::Value) -> TextureImported {
    serde_json::from_value(session.execute(TEXTURE_IMPORT, params).unwrap()).unwrap()
}

/// The world's `wad` key in the open map.
fn wad_key(session: &Session<MapContext>) -> String {
    let map = session.context().map().unwrap();
    String::from_utf8_lossy(map.file().entities[0].value(b"wad").unwrap()).into_owned()
}

/// The lumps of the WAD at `path`, by name.
fn lumps(path: &Path) -> Vec<(String, Vec<u8>)> {
    let bytes = std::fs::read(path).unwrap();
    let wad = Wad::read(&bytes).unwrap();
    wad.lumps()
        .iter()
        .map(|lump| {
            (
                String::from_utf8_lossy(lump.name.as_bytes()).into_owned(),
                wad.data(lump).unwrap().to_vec(),
            )
        })
        .collect()
}

// spec WAD-7.1: an imported PNG is quantized into the project's WAD, as the preview shows it,
// and the open map's world names the WAD, in one step that undoes
#[test]
fn a_png_is_imported_into_the_project_s_wad() {
    let dir = keep("import");
    let image = dir.join("brick16.png");
    png(&image, 16, 16, [200, 40, 30, 255]);
    let mut session = session(Some(&dir));
    session
        .execute(MAP_OPEN, json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    let before = wad_key(&session);
    let done = import(&mut session, json!({ "path": image }));
    assert_eq!(done.name, "brick16");
    assert_eq!(done.wad, project_wad(&dir));
    assert_eq!(done.wad, dir.join("textures/import.wad"));
    assert!(!done.replaced && done.map_names_wad);
    assert_eq!(wad_key(&session), format!("{before};textures/import.wad"));
    let written = lumps(&done.wad);
    assert_eq!(written.len(), 1);
    let palette = Palette::from_lmp(&std::fs::read(dir.join("gfx/palette.lmp")).unwrap()).unwrap();
    let shown = quantized(
        &std::fs::read(&image).unwrap(),
        "brick16",
        &palette,
        DitherChoice::None,
    )
    .unwrap();
    assert_eq!(palette.decode_miptex(&written[0].1).unwrap(), shown);
    session.execute("edit.undo", json!({})).unwrap();
    assert_eq!(wad_key(&session), before);
    // The WAD named already, a second import leaves the key alone and adds to the WAD.
    session.execute("edit.redo", json!({})).unwrap();
    let other = dir.join("stone.png");
    png(&other, 32, 16, [90, 90, 90, 255]);
    let second = import(&mut session, json!({ "path": other, "name": "+0stone" }));
    assert!(second.map_names_wad);
    assert_eq!(wad_key(&session), format!("{before};textures/import.wad"));
    let names: Vec<String> = lumps(&second.wad).into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, ["brick16", "+0stone"]);
}

// No spec statement: P6-16: importing a changed PNG under a name already in the WAD replaces
// that texture in its place
#[test]
fn a_changed_png_replaces_its_texture_in_place() {
    let dir = keep("reimport");
    let mut session = session(Some(&dir));
    let (a, b) = (dir.join("a.png"), dir.join("b.png"));
    png(&a, 16, 16, [200, 40, 30, 255]);
    png(&b, 16, 16, [30, 40, 200, 255]);
    import(&mut session, json!({ "path": a }));
    import(&mut session, json!({ "path": b }));
    let wad = project_wad(&dir);
    let before = lumps(&wad);
    png(&a, 16, 16, [30, 200, 40, 255]);
    let again = import(&mut session, json!({ "path": a }));
    assert!(again.replaced);
    assert!(!again.map_names_wad, "no map is open");
    let after = lumps(&wad);
    assert_eq!(
        after.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
        ["a", "b"],
        "kept in its place"
    );
    assert_ne!(after[0].1, before[0].1);
    assert_eq!(after[1].1, before[1].1);
}

// spec WAD-6.1: a name or size Quake's textures cannot take, a file that is no PNG, one that is
// not there, no palette and no project are each refused, and nothing is written
#[test]
fn what_cannot_be_a_texture_is_refused() {
    let dir = keep("refused");
    let mut session = session(Some(&dir));
    let odd = dir.join("odd.png");
    png(&odd, 17, 16, [1, 2, 3, 255]);
    let good = dir.join("good.png");
    png(&good, 16, 16, [1, 2, 3, 255]);
    let text = dir.join("text.png");
    std::fs::write(&text, b"no image here").unwrap();
    for (params, says) in [
        (json!({ "path": odd }), "17"),
        (
            json!({ "path": good, "name": "far too long a name" }),
            "far too long",
        ),
        (json!({ "path": text }), "text.png"),
        (json!({ "path": dir.join("gone.png") }), "gone.png"),
    ] {
        let error = session.execute(TEXTURE_IMPORT, params).unwrap_err();
        assert!(error.to_string().contains(says), "{error}");
    }
    assert!(!project_wad(&dir).exists());
    std::fs::remove_file(dir.join("gfx/palette.lmp")).unwrap();
    let error = session
        .execute(TEXTURE_IMPORT, json!({ "path": good }))
        .unwrap_err();
    assert!(error.to_string().contains("palette"), "{error}");
    let mut alone = session_alone();
    let error = alone
        .execute(TEXTURE_IMPORT, json!({ "path": good }))
        .unwrap_err();
    assert!(error.to_string().contains("project"), "{error}");
}

/// A session with no project open.
fn session_alone() -> Session<MapContext> {
    session(None)
}

// spec MAP-6.3: a map listing its WADs in `_wad`, which the compilers read first, gets the
// project's WAD there, so the imported texture is found
#[test]
fn an_import_extends_the_key_the_map_uses() {
    let dir = keep("underscore");
    let map = dir.join("maps/keep.map");
    let text = std::fs::read_to_string(&map).unwrap();
    std::fs::write(
        &map,
        text.replace("\"wad\" \"gfx/keep.wad\"", "\"_wad\" \"gfx/keep.wad\""),
    )
    .unwrap();
    let image = dir.join("brick16.png");
    png(&image, 16, 16, [200, 40, 30, 255]);
    let mut session = session(Some(&dir));
    session.execute(MAP_OPEN, json!({ "path": map })).unwrap();
    import(&mut session, json!({ "path": image }));
    let document = session.context().map().unwrap();
    let world = &document.file().entities[0];
    assert_eq!(
        world.value(b"_wad"),
        Some(b"gfx/keep.wad;textures/underscore.wad".as_slice())
    );
    assert_eq!(world.value(b"wad"), None);
    assert!(!project_wad(&dir).with_extension("wad.writing").exists());
}

// No spec statement: P6-16: the WAD is named after the project's folder, kept to letters,
// digits, `-` and `_`, so the world's key can list it
#[test]
fn the_project_wad_has_a_name_the_key_can_list() {
    assert_eq!(
        project_wad(Path::new("/p/my;mod \"x\"")),
        Path::new("/p/my;mod \"x\"/textures/my_mod__x_.wad")
    );
    assert_eq!(
        project_wad(Path::new("/")),
        Path::new("/textures/project.wad")
    );
}

// spec MAP-6.9: map.add_wad names a WAD in the project by its path from the project's folder,
// the game directory the compilers read the key from, as texture.import names the project's
// own WAD; never by an absolute path, and its textures are then found
#[test]
fn a_project_wad_is_named_from_the_project() {
    use crate::textures::{MAP_TEXTURES, MapTextures, TextureOrigin};

    let dir = keep("add-wad");
    let image = dir.join("brick16.png");
    png(&image, 16, 16, [200, 40, 30, 255]);
    let map = dir.join("maps/keep.map");
    let mut imported = session(Some(&dir));
    imported.execute(MAP_OPEN, json!({ "path": map })).unwrap();
    let done = import(&mut imported, json!({ "path": image }));
    let by_import = wad_key(&imported);

    let text = std::fs::read_to_string(&map).unwrap();
    std::fs::write(
        &map,
        text.replace("\"wad\" \"gfx/keep.wad\"", "\"wad\" \"\""),
    )
    .unwrap();
    let mut added = session(Some(&dir));
    added.execute(MAP_OPEN, json!({ "path": map })).unwrap();
    added
        .execute(MAP_ADD_WAD, json!({ "path": dir.join("gfx/keep.wad") }))
        .unwrap();
    added
        .execute(MAP_ADD_WAD, json!({ "path": done.wad }))
        .unwrap();
    let by_add = wad_key(&added);
    assert_eq!(by_add, "gfx/keep.wad;textures/add-wad.wad");
    assert_eq!(by_add, by_import);
    assert!(!by_add.contains(&*dir.to_string_lossy()), "{by_add}");
    let listed: MapTextures =
        serde_json::from_value(added.execute(MAP_TEXTURES, json!({})).unwrap()).unwrap();
    assert!(
        listed
            .textures
            .iter()
            .all(|texture| texture.origin != TextureOrigin::Missing),
        "{listed:?}"
    );
    // A WAD outside the project is named as it was given, its separators forward slashes on
    // every system.
    let outside = std::env::temp_dir().join("qs-elsewhere.wad");
    added
        .execute(MAP_ADD_WAD, json!({ "path": outside }))
        .unwrap();
    let given = outside.to_string_lossy().replace('\\', "/");
    assert!(
        wad_key(&added).ends_with(&format!(";{given}")),
        "{}",
        wad_key(&added)
    );
}

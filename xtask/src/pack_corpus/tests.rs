// SPDX-License-Identifier: GPL-3.0-or-later

//! Offline tests of `pack-corpus`: archives built here, served by [`FakeNet`].

#![expect(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test; the sizes are small"
)]

use std::fs;

use qs_map::{Brush, Item, MapFile, Surface, TexDef};
use qs_pak::write_pak;

use super::{Count, Finding, Kind, PackRecord, Record, read_pack};
use crate::corpus::archive::tests::zip;
use crate::corpus::fetch::tests::{FakeNet, TempDir};
use crate::corpus::manifest::{Entry, Manifest};
use crate::oracles::sha256::hex_digest;
use qs_render::PictureFormat;

const URL: &str = "https://example.org/jam.zip";

/// An alias model of `verts` vertices with one skin `skin_height` tall, one triangle and
/// one frame: the shape MDL-1 to MDL-5 read.
fn mdl(verts: i32, skin_height: i32) -> Vec<u8> {
    let skin_width = 4_i32;
    let mut out = b"IDPO".to_vec();
    out.extend(6_i32.to_le_bytes());
    for value in [1.0_f32, 1.0, 1.0, 0.0, 0.0, 0.0, 8.0, 0.0, 0.0, 0.0] {
        out.extend(value.to_le_bytes());
    }
    for value in [1, skin_width, skin_height, verts, 1, 1, 0, 0] {
        out.extend(value.to_le_bytes());
    }
    out.extend(1.0_f32.to_le_bytes());
    out.extend(0_i32.to_le_bytes());
    out.extend(vec![
        0_u8;
        usize::try_from(skin_width * skin_height).unwrap()
    ]);
    for _ in 0..verts {
        out.extend([0_i32, 0, 0].iter().flat_map(|v| v.to_le_bytes()));
    }
    out.extend([1_i32, 0, 0, 0].iter().flat_map(|v| v.to_le_bytes()));
    out.extend(0_i32.to_le_bytes());
    out.extend([0_u8; 8]);
    out.extend(*b"frame\0\0\0\0\0\0\0\0\0\0\0");
    out.extend(vec![0_u8; usize::try_from(verts * 4).unwrap()]);
    out
}

/// A sealed room 256 units across with a player start, compiled with `qs-map-bsp`, unlit.
fn bsp() -> Vec<u8> {
    let mut file = MapFile::parse(
        b"{\n\"classname\" \"worldspawn\"\n}\n\
          {\n\"classname\" \"info_player_start\"\n\"origin\" \"0 0 24\"\n}\n",
    )
    .unwrap();
    let rock = Surface {
        texture: b"rock".to_vec(),
        texdef: TexDef::Standard {
            shift: [0.0; 2],
            rotate: 0.0,
            scale: [1.0; 2],
        },
    };
    let cuboid = |min: [f64; 3], max: [f64; 3]| Brush::cuboid(min, max, &rock).unwrap();
    let brushes = [
        cuboid([-144.0, -144.0, -16.0], [144.0, 144.0, 0.0]),
        cuboid([-144.0, -144.0, 256.0], [144.0, 144.0, 272.0]),
        cuboid([-144.0, -144.0, 0.0], [-128.0, 144.0, 256.0]),
        cuboid([128.0, -144.0, 0.0], [144.0, 144.0, 256.0]),
        cuboid([-128.0, -144.0, 0.0], [128.0, -128.0, 256.0]),
        cuboid([-128.0, 128.0, 0.0], [128.0, 144.0, 256.0]),
    ];
    file.entities[0]
        .items
        .extend(brushes.into_iter().map(Item::Brush));
    qs_map_bsp::Compiler::default()
        .compile(&file.to_bytes(), None)
        .unwrap()
        .bsp
}

/// A `.lit` for a map whose light lump is empty.
fn lit() -> Vec<u8> {
    let mut out = b"QLIT".to_vec();
    out.extend(1_i32.to_le_bytes());
    out
}

/// A 2 by 1 grayscale TGA, image type 3.
fn grey_tga() -> Vec<u8> {
    vec![
        0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 1, 0, 8, 0x20, 10, 20,
    ]
}

fn pack(body: &[u8]) -> Manifest {
    Manifest {
        pack: vec![Entry {
            id: "jam".to_owned(),
            url: URL.to_owned(),
            sha256: hex_digest(body),
            use_: "fetch-at-test".to_owned(),
            members: [("readme.txt".to_owned(), hex_digest(b"terms"))].into(),
            evidence: vec!["readme.txt".to_owned()],
            ..Entry::default()
        }],
        ..Manifest::default()
    }
}

fn finding(file: &str, finding: &str) -> Finding {
    Finding {
        file: file.to_owned(),
        finding: finding.to_owned(),
    }
}

// L-96: every map, light, model, sprite, WAD and picture of a pack is read, loose and in its
// paks; each that does not read is listed with its error, and each that an engine refuses
// with the limit; a `.lit` is read against its map
#[test]
fn every_file_of_a_pack_is_read_or_listed() {
    let room = bsp();
    let paked = write_pak(&[
        ("progs/small.mdl", mdl(3, 4)),
        ("maps/b_box.bsp", room.clone()),
        ("maps/b_box.lit", lit()),
        ("gfx/bad.pcx", b"not a pcx".to_vec()),
    ])
    .unwrap();
    let big = mdl(2104, 4);
    let body = zip(
        &[
            ("readme.txt", b"terms"),
            ("maps/start.bsp", &room),
            ("maps/START.lit", &lit()),
            ("maps/orphan.lit", &lit()),
            ("maps/broken.bsp", b"BSP2"),
            ("progs/plant1.mdl", &big),
            ("progs/broken.mdl", b"IDPO"),
            ("progs/v_gun.md3", b"IDP3"),
            ("progs/s_x.spr", b"IDSP"),
            ("gfx/rabbit.tga", &grey_tga()),
            ("textures.wad", b"WAD9"),
            ("pak0.pak", &paked),
            ("music/track02.ogg", b"OggS"),
        ],
        true,
    );
    let m = pack(&body);
    let net = FakeNet::serving(URL, &body);
    let found = read_pack(&m, "jam", &TempDir::new().0, &net).unwrap();
    let count = |files, read| Count { files, read };
    let want: Vec<(&str, Count)> = vec![
        ("bsp", count(3, 2)),
        ("image", count(2, 1)),
        ("lit", count(3, 2)),
        ("md3", count(1, 0)),
        ("mdl", count(3, 2)),
        ("pak", count(1, 1)),
        ("spr", count(1, 0)),
        ("wad", count(1, 0)),
    ];
    let got: Vec<(&str, Count)> = found.read.iter().map(|(k, c)| (k.as_str(), *c)).collect();
    assert_eq!(got, want);
    let files: Vec<&str> = found.finding.iter().map(|f| f.file.as_str()).collect();
    assert_eq!(
        files,
        [
            "maps/broken.bsp",
            "maps/orphan.lit",
            "pak0.pak:gfx/bad.pcx",
            "progs/broken.mdl",
            "progs/plant1.mdl",
            "progs/s_x.spr",
            "progs/v_gun.md3",
            "textures.wad",
        ]
    );
    let of = |file: &str| {
        &found
            .finding
            .iter()
            .find(|f| f.file == file)
            .unwrap()
            .finding
    };
    assert_eq!(
        of("maps/orphan.lit"),
        "no map of its name was read before it"
    );
    assert_eq!(of("pak0.pak:gfx/bad.pcx"), "the Pcx decoder refuses it");
    assert_eq!(
        of("progs/v_gun.md3"),
        "no reader of this project reads MD3 models"
    );
    // The RoofTop Jam start map's model: past id's GLQuake 1024, within QuakeSpasm's 2400.
    assert_eq!(
        of("progs/plant1.mdl"),
        "Vanilla does not load it: 2104 vertices past 1024"
    );
    assert!(!of("maps/broken.bsp").is_empty());
}

// L-96: a pack fetched once is read again from the cache with no download
#[test]
fn a_pack_is_read_from_the_cache() {
    let body = zip(
        &[("readme.txt", b"terms"), ("maps/start.bsp", &bsp())],
        false,
    );
    let m = pack(&body);
    let dest = TempDir::new();
    let net = FakeNet::serving(URL, &body);
    let first = read_pack(&m, "jam", &dest.0, &net).unwrap();
    assert_eq!(read_pack(&m, "jam", &dest.0, &net).unwrap(), first);
    assert_eq!(net.calls(), 1);
    assert!(read_pack(&m, "jam", &dest.0, &FakeNet::default()).is_ok());
    let err = read_pack(&m, "nosuch", &dest.0, &net).unwrap_err();
    assert_eq!(err, "pack nosuch: no such pack in the manifest");
}

// L-96: a file's kind comes from its extension in any case; a picture's from the decoders'
#[test]
fn kinds_come_from_extensions() {
    for (name, kind) in [
        ("maps/a.bsp", Some(Kind::Bsp)),
        ("maps/a.LIT", Some(Kind::Lit)),
        ("progs/a.mdl", Some(Kind::Mdl)),
        ("progs/a.md3", Some(Kind::Md3)),
        ("progs/a.spr", Some(Kind::Spr)),
        ("a.wad", Some(Kind::Wad)),
        ("pak0.PAK", Some(Kind::Pak)),
        (
            "gfx/env/sky_up.tga",
            Some(Kind::Picture(PictureFormat::Tga)),
        ),
        ("a.jpg", Some(Kind::Picture(PictureFormat::Jpeg))),
        ("sound/a.wav", None),
        ("readme", None),
        ("maps/", None),
    ] {
        assert_eq!(Kind::of(name), kind, "{name}");
    }
}

// L-96: the record replaces a pack's entry, keeps the manifest's order, and reads back as
// written
#[test]
fn the_record_keeps_one_entry_a_pack_in_manifest_order() {
    let m = Manifest {
        pack: ["a", "b"]
            .iter()
            .map(|id| Entry {
                id: (*id).to_owned(),
                ..Entry::default()
            })
            .collect(),
        ..Manifest::default()
    };
    let entry = |id: &str, files| {
        let mut found = PackRecord {
            id: id.to_owned(),
            ..PackRecord::default()
        };
        found
            .read
            .insert("bsp".to_owned(), Count { files, read: 1 });
        found.finding.push(finding("maps/x.bsp", "why"));
        found
    };
    let mut record = Record::default();
    record.put(entry("b", 1), &m);
    record.put(entry("a", 2), &m);
    record.put(entry("b", 3), &m);
    let ids: Vec<&str> = record.pack.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["a", "b"]);
    assert_eq!(record.of("b").unwrap().read["bsp"].files, 3);
    assert!(record.of("c").is_none());
    let dir = TempDir::new();
    let path = dir.0.join("packs.toml");
    let text = record.text().unwrap();
    assert!(text.starts_with("# Generated by `cargo xtask pack-corpus --write`"));
    fs::write(&path, text).unwrap();
    assert_eq!(Record::load(&path).unwrap(), record);
    assert_eq!(
        Record::load(&dir.0.join("missing.toml")).unwrap(),
        Record::default()
    );
    fs::write(&path, "pack = 3").unwrap();
    assert!(Record::load(&path).is_err());
}

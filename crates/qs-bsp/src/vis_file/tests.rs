// SPDX-License-Identifier: GPL-3.0-or-later

//! External `.vis` files (BSP-26), as QuakeSpasm's `Mod_FindVisibilityExternal` and the
//! loaders after it read them.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code: a failed unwrap, index or overflow is a failed test"
)]

use super::*;
use crate::fixtures::{BspSpec, leaf};
use crate::{Bsp, BspError, BspLoader, LumpId};

/// An entry: the header naming `name` with its length, then `data`.
fn entry(name: &[u8], data: &[u8]) -> Vec<u8> {
    let mut out = name.to_vec();
    out.resize(VISPATCH_NAME_LEN, 0);
    out.extend_from_slice(&i32::try_from(data.len()).unwrap().to_le_bytes());
    out.extend_from_slice(data);
    out
}

/// An entry's data: each lump as its length and its bytes.
fn data(lumps: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for lump in lumps {
        out.extend_from_slice(&i32::try_from(lump.len()).unwrap().to_le_bytes());
        out.extend_from_slice(lump);
    }
    out
}

// spec BSP-26.2: a header is 36 bytes, the name in 32 then the entry's length
// spec BSP-26.3: the entry is found by its name, case aside, each next header the length past
// this one's end
#[test]
fn an_entry_is_found_by_name_past_the_others() {
    let first = entry(b"e1m2.bsp", &[9; 5]);
    let second = entry(b"E1M1.BSP", &data(&[&[1], &[2; 28]]));
    let file = [first.clone(), second].concat();
    assert_eq!(VISPATCH_HEADER_LEN, 36);
    let found = VisFile::find(file.clone(), "e1m1.bsp").unwrap();
    assert_eq!(found.entry, first.len() + VISPATCH_HEADER_LEN);
    let found = VisFile::find(file.clone(), "e1m2.bsp").unwrap();
    assert_eq!(found.entry, VISPATCH_HEADER_LEN);
    assert_eq!(VisFile::find(file, "e1m3.bsp"), Err(VisMiss::NotFound));
}

// spec BSP-26.3: a length of 0 or less ends the search with nothing said; a header cut short
// or past the file's end is not found
#[test]
fn a_bad_or_short_entry_ends_the_search() {
    let mut bad = entry(b"e1m2.bsp", &[]);
    bad.extend(entry(b"e1m1.bsp", &[1]));
    assert_eq!(VisFile::find(bad, "e1m1.bsp"), Err(VisMiss::BadEntry));
    let mut negative = entry(b"e1m1.bsp", &[]);
    negative[VISPATCH_NAME_LEN..VISPATCH_HEADER_LEN].copy_from_slice(&(-1_i32).to_le_bytes());
    assert_eq!(VisFile::find(negative, "e1m1.bsp"), Err(VisMiss::BadEntry));
    let short = entry(b"e1m1.bsp", &[1])[..VISPATCH_HEADER_LEN - 1].to_vec();
    assert_eq!(VisFile::find(short, "e1m1.bsp"), Err(VisMiss::NotFound));
    assert_eq!(
        VisFile::find(Vec::new(), "e1m1.bsp"),
        Err(VisMiss::NotFound)
    );
    let mut past = entry(b"e1m2.bsp", &[1]);
    past[VISPATCH_NAME_LEN..VISPATCH_HEADER_LEN].copy_from_slice(&1000_i32.to_le_bytes());
    past.extend(entry(b"e1m1.bsp", &[1]));
    assert_eq!(VisFile::find(past, "e1m1.bsp"), Err(VisMiss::NotFound));
}

// spec BSP-26.2: a name of 32 bytes with no NUL runs on into the length
#[test]
fn a_name_with_no_nul_runs_into_the_length() {
    let name = [b'a'; VISPATCH_NAME_LEN];
    let file = entry(&name, &[b'b'; 0x62]);
    let mut long = String::from_utf8(name.to_vec()).unwrap();
    assert_eq!(VisFile::find(file.clone(), &long), Err(VisMiss::NotFound));
    long.push('b');
    assert!(
        VisFile::find(file, &long).is_ok(),
        "the length 0x62 is 'b' then NULs"
    );
}

// spec BSP-26.4: the visibility then the leaves, each a length and its bytes, with a line for
// each length above 0
#[test]
fn an_entry_reads_its_visibility_and_leaves() {
    let file = entry(b"e1m1.bsp", &data(&[&[1, 2], &[3; 28]]));
    let found = VisFile::find(file, "e1m1.bsp").unwrap();
    let read = found.read();
    assert_eq!(
        read.vis,
        Some(ExternalVis {
            visibility: &[1, 2],
            leafs: &[3; 28],
        })
    );
    assert_eq!(
        read.printed,
        ["...2 bytes visibility data", "...28 bytes leaf data"]
    );
}

// spec BSP-26.6: no visibility, or no leaves, fails the file with its line, and the leaves are
// not read without the visibility
#[test]
fn a_missing_lump_fails_the_file() {
    let failed = "External VIS data failed, using standard vis.";
    let read = |data: Vec<u8>| {
        let file = VisFile {
            bytes: data,
            entry: 0,
        };
        let read = file.read();
        (read.vis.is_some(), read.printed)
    };
    assert_eq!(read(Vec::new()), (false, vec![failed.to_owned()]));
    assert_eq!(read(data(&[&[]])), (false, vec![failed.to_owned()]));
    assert_eq!(
        read(data(&[&[1, 2]])[..5].to_vec()),
        (
            false,
            vec!["...2 bytes visibility data".to_owned(), failed.to_owned()]
        ),
        "a short read"
    );
    assert_eq!(
        read(data(&[&[1], &[]])),
        (
            false,
            vec!["...1 bytes visibility data".to_owned(), failed.to_owned()]
        )
    );
    let mut cut = data(&[&[1], &[3; 28]]);
    cut.pop();
    assert_eq!(
        read(cut),
        (
            false,
            vec![
                "...1 bytes visibility data".to_owned(),
                "...28 bytes leaf data".to_owned(),
                failed.to_owned()
            ]
        )
    );
}

/// The base with leaf 1's visibility at offset 1 of 2 bytes.
fn second_set() -> BspSpec {
    BspSpec {
        visibility: vec![0, 7],
        leafs: vec![leaf(-2, -1, 0, 0), leaf(-1, 1, 0, 1)],
        ..BspSpec::default()
    }
}

/// The leaf lump of `spec`, built.
fn leaf_lump(spec: &BspSpec) -> Vec<u8> {
    let file = spec.build();
    let bsp = Bsp::read(&file, BspLoader::default()).unwrap();
    let lump = bsp.lumps[LumpId::Leafs.index()];
    let start = usize::try_from(lump.fileofs).unwrap();
    file[start..start + usize::try_from(lump.filelen).unwrap()].to_vec()
}

// spec BSP-26.5: the entry's visibility and leaves take the place of the map's, and the nodes
// are read again against the new leaves
#[test]
fn the_entry_replaces_the_visibility_and_leaves() {
    let file = BspSpec::default().build();
    let bsp = Bsp::read(&file, BspLoader::default()).unwrap();
    let leafs = leaf_lump(&second_set());
    let visibility = [0, 7];
    let vis = ExternalVis {
        visibility: &visibility,
        leafs: &leafs,
    };
    let patched = bsp
        .clone()
        .with_external_vis(vis, BspLoader::default())
        .unwrap();
    assert_eq!(patched.visibility, &visibility);
    assert_eq!(patched.leafs[1].visofs, 1);
    assert_eq!(patched.nodes, bsp.nodes);
    assert_eq!(patched.faces, bsp.faces);
}

// spec BSP-26.5: a leaf lump of the wrong size is `Mod_ProcessLeafs_S`'s `Sys_Error`, a
// visibility offset past the new lump fails as the map's own would, and the nodes are read
// against the new count of leaves
#[test]
fn a_bad_entry_lump_fails_the_load() {
    let file = BspSpec::default().build();
    let bsp = Bsp::read(&file, BspLoader::default()).unwrap();
    let leafs = leaf_lump(&BspSpec::default());
    let patch = |visibility: &[u8], leafs: &[u8]| {
        bsp.clone()
            .with_external_vis(ExternalVis { visibility, leafs }, BspLoader::default())
            .map(|_| ())
    };
    assert_eq!(
        patch(&[1], &leafs[..leafs.len() - 1]).err(),
        Some(BspError::FunnyLumpSize {
            lump: LumpId::Leafs
        })
    );
    let second = leaf_lump(&second_set());
    assert_eq!(
        patch(&[1], &second).err(),
        Some(BspError::BadIndex {
            lump: LumpId::Leafs,
            element: 1
        }),
        "leaf 1's offset 1 past 1 byte"
    );
    let one_leaf = bsp
        .clone()
        .with_external_vis(
            ExternalVis {
                visibility: &[1],
                leafs: &leafs[..28],
            },
            BspLoader::default(),
        )
        .unwrap();
    assert_eq!(bsp.nodes[0].children, [-2, -1]);
    assert_eq!(
        one_leaf.nodes[0].children,
        [-1, -1],
        "BSP-20.15: leaf 1 is gone, so node 0 reaches leaf 0"
    );
}

// spec BSP-26.1: the map's file is `maps/` and `COM_FileBase` of its name in 32 bytes, `?model?`
// for a base under 2 bytes; the game directory's is its last component's, in 64 bytes
#[test]
fn the_file_names_are_quakespasms() {
    assert_eq!(VisFile::map_file_name("maps/e1m1.bsp"), "maps/e1m1.vis");
    assert_eq!(VisFile::map_file_name("maps/sub\\dm3.bsp"), "maps/dm3.vis");
    assert_eq!(VisFile::map_file_name("maps/x.bsp"), "maps/?model?.vis");
    assert_eq!(VisFile::map_file_name("a.b/map"), "maps/?model?.vis");
    assert_eq!(VisFile::map_file_name("maps/start"), "maps/start.vis");
    let long = "b".repeat(40);
    assert_eq!(
        VisFile::map_file_name(&format!("maps/{long}.bsp")),
        format!("maps/{}.vis", "b".repeat(31))
    );
    assert_eq!(VisFile::game_file_name("/q/fortress"), "fortress.vis");
    assert_eq!(VisFile::game_file_name("id1"), "id1.vis");
    let dir = "d".repeat(70);
    assert_eq!(VisFile::game_file_name(&dir), "d".repeat(63));
    assert_eq!(VisFile::skip_path("maps/e1m1.bsp"), "e1m1.bsp");
}

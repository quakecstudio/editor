// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures other crates' tests build a game's folders from: PAK archives, one of them taken
//! by Hexen II's search path for Raven's demo pak (H2-8.5).

#![expect(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "test code: a failed unwrap, index or overflow is a failed test"
)]

use qs_bytes::crc::{crc_block, crc_process_byte};

use crate::hexen2::{KNOWN_PAKS, Release};

/// A PAK archive of `entries` (name, data), data first and the directory last, followed by
/// `extra` directory bytes.
#[must_use]
pub fn pak_with_extra(entries: &[(&[u8], &[u8])], extra: &[u8]) -> Vec<u8> {
    let mut data = Vec::new();
    let mut directory = Vec::new();
    for &(name, bytes) in entries {
        let filepos = i32::try_from(12 + data.len()).unwrap();
        data.extend_from_slice(bytes);
        let mut field = name.to_vec();
        field.resize(56, 0);
        directory.extend_from_slice(&field);
        directory.extend_from_slice(&filepos.to_le_bytes());
        directory.extend_from_slice(&i32::try_from(bytes.len()).unwrap().to_le_bytes());
    }
    directory.extend_from_slice(extra);
    let mut out = b"PACK".to_vec();
    out.extend_from_slice(&i32::try_from(12 + data.len()).unwrap().to_le_bytes());
    out.extend_from_slice(&i32::try_from(directory.len()).unwrap().to_le_bytes());
    out.extend_from_slice(&data);
    out.extend_from_slice(&directory);
    out
}

/// An archive of `entries` padded with empty entries to `count`, and two extra directory
/// bytes chosen so the directory CRC is `crc`: one of a release's paks, as a check that reads
/// only the count and the CRC sees it.
#[must_use]
pub fn pak_matching<D: AsRef<[u8]>>(entries: &[(&str, D)], count: usize, crc: u16) -> Vec<u8> {
    let mut all: Vec<(Vec<u8>, Vec<u8>)> = entries
        .iter()
        .map(|(name, data)| (name.as_bytes().to_vec(), data.as_ref().to_vec()))
        .collect();
    while all.len() < count {
        all.push((format!("pad/{}", all.len()).into_bytes(), Vec::new()));
    }
    let refs: Vec<(&[u8], &[u8])> = all
        .iter()
        .map(|(n, d)| (n.as_slice(), d.as_slice()))
        .collect();
    let plain = pak_with_extra(&refs, &[]);
    let dir_start = plain.len() - count * 64;
    let start = crc_block(&plain[dir_start..]);
    for pair in 0..=u16::MAX {
        let [a, b] = pair.to_be_bytes();
        if crc_process_byte(crc_process_byte(start, a), b) == crc {
            return pak_with_extra(&refs, &[a, b]);
        }
    }
    panic!("no two bytes reach the CRC {crc}");
}

/// Hexen II's demo `pak0.pak` as its search path identifies it (H2-8.5), holding `entries`
/// first: with it alone in `data1`, Hexen II's search path opens as the demo's.
#[must_use]
pub fn hexen2_demo_pak<D: AsRef<[u8]>>(entries: &[(&str, D)]) -> Vec<u8> {
    let demo = KNOWN_PAKS
        .iter()
        .find(|known| known.release == Release::Demo)
        .unwrap();
    pak_matching(entries, demo.files, demo.crc)
}

/// Hexen II's registered 1.11 `pak0.pak` and `pak1.pak` as its search path identifies them
/// (H2-8.5), holding nothing: with them in `data1` and Quake's `gfx/pop.lmp` there, Hexen II's
/// search path opens as the registered game's, which plays modified games (H2-8.7).
#[must_use]
pub fn hexen2_registered_paks() -> [Vec<u8>; 2] {
    [Release::Registered0, Release::Registered1].map(|release| {
        let known = KNOWN_PAKS
            .iter()
            .find(|known| known.release == release)
            .unwrap();
        pak_matching::<&[u8]>(&[], known.files, known.crc)
    })
}

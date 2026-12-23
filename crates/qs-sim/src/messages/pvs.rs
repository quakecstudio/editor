// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/model.c, Mod_LeafPVS, Mod_DecompressVis

//! Each leaf's PVS row, packed as the map has it and unpacked when it is read, as id's server
//! does. All of the rows of a large map unpacked are over a gigabyte: the rerelease's mg1 hub has
//! 65,000 leaves of 16 KB each.

use qs_bsp::Bsp;

/// The PVS rows of a map's leaves (BSP-6).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Pvs {
    /// The map's visibility lump.
    lump: Vec<u8>,
    leaves: Vec<LeafRow>,
    /// The bytes a packed row unpacks to.
    packed_width: usize,
    /// The bytes of a row as the server reads it.
    width: usize,
}

/// Where one leaf's row comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LeafRow {
    /// The packed bytes that start here in the lump.
    Packed(usize),
    /// Every leaf the map counts as visible (BSP-6.4).
    Every,
}

impl Pvs {
    /// The rows of `bsp`, each `width` bytes.
    pub(crate) fn new(bsp: &Bsp<'_>, width: usize) -> Self {
        let leaves = bsp
            .leafs
            .iter()
            .enumerate()
            .map(|(leaf, found)| match usize::try_from(found.visofs) {
                Ok(start) if leaf != 0 && !bsp.visibility.is_empty() => LeafRow::Packed(start),
                _ => LeafRow::Every,
            })
            .collect();
        Self {
            lump: bsp.visibility.to_vec(),
            leaves,
            packed_width: bsp.vis_row_size(),
            width,
        }
    }

    /// How many leaves have a row.
    pub(crate) const fn len(&self) -> usize {
        self.leaves.len()
    }

    /// Leaf `leaf`'s row, `Mod_LeafPVS` (BSP-6.2); `None` for a leaf that does not exist. A set that
    /// runs past the lump sees everything.
    pub(crate) fn row(&self, leaf: usize) -> Option<Vec<u8>> {
        let mut row = match *self.leaves.get(leaf)? {
            LeafRow::Packed(start) => {
                qs_bsp::unpacked_vis(&self.lump, start, self.packed_width).unwrap_or_default()
            }
            LeafRow::Every => vec![0xFF; self.packed_width],
        };
        if row.is_empty() {
            row = vec![0xFF; self.width];
        }
        row.resize(self.width, 0);
        Some(row)
    }

    /// The rows given, for a test.
    #[cfg(test)]
    pub(crate) fn of_rows(rows: &[Vec<u8>]) -> Self {
        let width = rows.iter().map(Vec::len).max().unwrap_or(0);
        let mut lump = Vec::new();
        let leaves = rows
            .iter()
            .map(|row| {
                let start = lump.len();
                for at in 0..width {
                    match row.get(at) {
                        None | Some(0) => lump.extend([0, 1]),
                        Some(&byte) => lump.push(byte),
                    }
                }
                LeafRow::Packed(start)
            })
            .collect();
        Self {
            lump,
            leaves,
            packed_width: width,
            width,
        }
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed unwrap is a failed test"
    )]

    use super::Pvs;
    use crate::fixtures::{CONTENTS_EMPTY, CONTENTS_SOLID, MapSpec, bsp};

    // spec BSP-6.2, BSP-6.4, BSP-6.5: the row the server reads of each leaf is the BSP's, widened with
    // zeros; leaf 0 and a leaf with no set see everything, and so does one whose set runs past the
    // lump
    #[test]
    fn each_leafs_row_is_the_maps() {
        // Ten leaves after leaf 0: rows of two bytes, read as four.
        let mut leafs = vec![CONTENTS_SOLID];
        leafs.extend([CONTENTS_EMPTY; 10]);
        let map = bsp(&MapSpec {
            leafs,
            visibility: vec![0b101, 0, 1, 0b11, 0b10, 9],
            visofs: vec![0, 0, 3, -1, 5, 0, 0, 0, 0, 0, 0],
            ..MapSpec::default()
        });
        let pvs = Pvs::new(&map, 4);
        assert_eq!(pvs.len(), 11);
        let every = [0xff, 0xff, 0, 0];
        for (leaf, row) in [
            (0, every),
            (1, [0b101, 0, 0, 0]),
            (2, [0b11, 0b10, 0, 0]),
            (3, every),
            (4, [0xff; 4]),
        ] {
            assert_eq!(pvs.row(leaf).unwrap(), row, "leaf {leaf}");
            if let Ok(found) = map.leaf_pvs(leaf) {
                assert!(row.starts_with(&found), "leaf {leaf}: {found:?}");
            } else {
                assert_eq!(leaf, 4, "only the last set runs past the lump");
            }
        }
        assert_eq!(pvs.row(11), None);
    }

    // spec BSP-6.4: a map with no visibility sees everything from every leaf
    #[test]
    fn a_map_with_no_visibility_sees_everything() {
        let map = bsp(&MapSpec::default());
        assert_eq!(Pvs::new(&map, 4).row(1).unwrap(), [0xff; 4]);
    }
}

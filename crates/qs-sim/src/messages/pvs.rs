// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/model.c, Mod_LeafPVS, Mod_DecompressVis, Mod_PointInLeaf
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/sv_main.c, SV_FatPVS, SV_AddToFatPVS

//! What can be seen from where (NET-3.1). A map lists, for each of its leaves, the leaves that can
//! be seen from it: the leaf's row of the PVS. A client is sent only the entities in a leaf that it
//! might see.
//!
//! The rows stay packed as the map has them, and each is unpacked when it is read, as id's server
//! does. All of the rows of a large map unpacked are over a gigabyte: the rerelease's mg1 hub has
//! 65,000 leaves of 16 KB each.

use qs_bsp::Bsp;
use qs_units::Vec3;

use super::{BYTE_SHIFT, NET_FAT_PVS_DISTANCE};
use crate::collision::CONTENTS_SOLID;

/// A PVS row's bytes: `(numleafs + 31) >> 3`, a leaf a bit (NET-3.1).
const ROW_ROUND_UP: usize = 31;

/// What the world keeps of its BSP for the fat PVS (NET-3.1): the nodes, their planes, each
/// leaf's contents and each leaf's PVS.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Vis {
    /// Each node's plane and children: a node when 0 or more, else leaf `-1 - c`.
    pub(super) nodes: Vec<(usize, [i32; 2])>,
    pub(super) planes: Vec<(Vec3, f32)>,
    /// Each leaf's contents.
    pub(super) leafs: Vec<i32>,
    /// Each leaf's PVS row.
    pub(super) pvs: Pvs,
    /// Each leaf's PHS row, QuakeWorld's alone (`SV_CalcPHS`, QW-13.4).
    pub(super) phs: Vec<Vec<u8>>,
    pub(super) row: usize,
}

impl Vis {
    /// The map's nodes, leafs and PVS, and for QuakeWorld's server its PHS (QW-13.4).
    pub(crate) fn new(bsp: &Bsp<'_>, game: qc_progs::Game) -> Self {
        // `fatbytes = (numleafs + 31) >> 3`; a map without visibility sees everything.
        let row = bsp.leafs.len().saturating_add(ROW_ROUND_UP) >> BYTE_SHIFT;
        let mut vis = Self {
            nodes: bsp.nodes.iter().map(|n| (n.planenum, n.children)).collect(),
            planes: bsp
                .planes
                .iter()
                .map(|p| (Vec3::from(p.normal), p.dist))
                .collect(),
            leafs: bsp.leafs.iter().map(|l| l.contents).collect(),
            pvs: Pvs::new(bsp, row),
            phs: Vec::new(),
            row,
        };
        match game {
            qc_progs::Game::Quake | qc_progs::Game::Hexen2 => {}
            qc_progs::Game::QuakeWorld => vis.calc_phs(),
        }
        vis
    }

    /// `Mod_PointInLeaf (p, sv.worldmodel)`: the leaf `p` is in, walking to a node's front
    /// child when `p` is strictly in front of its plane (BSP-21.1); `None` with no nodes.
    pub(crate) fn point_in_leaf(&self, p: Vec3) -> Option<usize> {
        let mut child = 0_i32;
        for _ in 0..=self.nodes.len() {
            let Ok(node) = usize::try_from(child) else {
                return usize::try_from((-1_i32).wrapping_sub(child)).ok();
            };
            let &(planenum, children) = self.nodes.get(node)?;
            let (normal, dist) = self.planes.get(planenum).copied()?;
            let d = p.dot(normal) - dist;
            child = if d > 0.0 { children[0] } else { children[1] };
        }
        None
    }

    /// Leaf `leaf`'s PVS row, `Mod_LeafPVS` (BSP-6.2): every leaf's for leaf 0.
    pub(crate) fn leaf_row(&self, leaf: usize) -> Option<Vec<u8>> {
        self.pvs.row(leaf)
    }

    /// Leaf `leaf`'s PHS row; `None` for a map whose PHS the server has not worked out.
    pub(crate) fn phs_row(&self, leaf: usize) -> Option<Vec<u8>> {
        self.phs.get(leaf).cloned()
    }

    /// `SV_FatPVS (org)`: the PVS of every non-solid leaf within 8 units of `org` (NET-3.1).
    pub(crate) fn fat_pvs(&self, org: Vec3) -> Vec<u8> {
        let mut fat = vec![0; self.row];
        if self.nodes.is_empty() {
            return fat;
        }
        let mut stack = vec![0_i32];
        while let Some(child) = stack.pop() {
            let Ok(node) = usize::try_from(child) else {
                // A leaf: `-1 - c`.
                let leaf = usize::try_from((-1_i32).wrapping_sub(child)).unwrap_or(usize::MAX);
                if self.leafs.get(leaf).copied() != Some(CONTENTS_SOLID)
                    && let Some(row) = self.pvs.row(leaf)
                {
                    for (byte, bit) in fat.iter_mut().zip(&row) {
                        *byte |= bit;
                    }
                }
                continue;
            };
            let Some(&(planenum, children)) = self.nodes.get(node) else {
                continue;
            };
            let (normal, dist) = self.planes.get(planenum).copied().unwrap_or_default();
            let d = org.dot(normal) - dist;
            if d > NET_FAT_PVS_DISTANCE {
                stack.push(children[0]);
            } else if d < -NET_FAT_PVS_DISTANCE {
                stack.push(children[1]);
            } else {
                stack.push(children[1]);
                stack.push(children[0]);
            }
        }
        fat
    }
}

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

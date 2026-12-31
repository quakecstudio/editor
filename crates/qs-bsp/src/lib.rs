// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/model.c, Mod_LoadBrushModel, Mod_LoadVertexes, Mod_LoadEdges, Mod_LoadSurfedges, Mod_LoadTextures, Mod_LoadLighting, Mod_LoadPlanes, Mod_LoadTexinfo, CalcSurfaceExtents, Mod_LoadFaces, Mod_LoadMarksurfaces, Mod_LoadVisibility, Mod_LoadLeafs, Mod_LoadNodes, Mod_LoadClipnodes, Mod_LoadEntities, Mod_LoadSubmodels, Mod_MakeHull0, RadiusFromBounds, Mod_DecompressVis, Mod_LeafPVS, Mod_PointInLeaf
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/gl_model.c, CalcSurfaceExtents, Mod_LoadLeafs
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/world.c, SV_HullForEntity, SV_HullPointContents
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/model.c, Mod_LoadBrushModel

//! Reads compiled maps: BSP29 as id's engine loads it, the two BSP2 variants, and `.lit`
//! coloured light (`docs/spec/bsp.md`, BSP-1 to BSP-20).
//!
//! [`Bsp::read`] is id's `Mod_LoadBrushModel` and the loaders it calls, in the same order,
//! with the bounds and index checks id's engine leaves out. Its caller's [`BspLoader`] picks
//! whose rules apply where loaders differ: WinQuake's, GLQuake's, or by default the FitzQuake
//! lineage's as QuakeSpasm has them (BSP-20, ADR-0012). It rejects malformed input with
//! a [`BspError`], never a panic. Textures, lighting, visibility and the entity text borrow
//! the file's bytes. BSP2 and the FitzQuake-lineage rules follow QuakeSpasm's loader, cited for
//! description only; nothing is ported from it. [`lit`] reads `.lit` files and [`ent`] names `.ent` files, and
//! [`replace_entities`] writes a BSP with a new entity lump: the two ways to edit the
//! entities of a shipped map that has no `.map` source.

pub mod bspx;
pub mod ent;
pub mod lit;
mod md4;
pub mod vis_file;
pub mod wads;
pub mod write;

#[cfg(test)]
mod fitz_tests;
#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod quake64_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod valve_tests;

use core::fmt;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use qs_bytes::read_array;

pub use bspx::Bspx;
pub use ent::{BSP_ENT_EXTENSION, ent_file_names};
pub use lit::{
    BSP_LIT_HEADER_SIZE, BSP_LIT_MAGIC, BSP_LIT_VERSION, ConsolePrint, FoundLit, Lit, LitChoice,
    LitError, PathId, companion_name, mod_load_lighting,
};
pub use md4::block_checksum;
pub use vis_file::{ExternalVis, VIS_EXTENSION, VISPATCH_HEADER_LEN, VisFile, VisMiss, VisRead};

/// The version of a BSP29 file, id's `BSPVERSION` (BSP-1.2).
pub const BSP_VERSION: i32 = 29;
/// The version field of a `2PSB` file, QuakeSpasm's `BSP2VERSION_2PSB` (BSP-17.1).
pub const BSP_2PSB_VERSION: i32 = i32::from_le_bytes(*b"2PSB");
/// The version field of a `BSP2` file, QuakeSpasm's `BSP2VERSION_BSP2` (BSP-17.1).
pub const BSP_BSP2_VERSION: i32 = i32::from_le_bytes(*b"BSP2");
/// The pixels of mip level 0 that [`BSP_MIP_BYTES`] bytes over all four levels go with: id's
/// `width * height / 64 * 85` (BSP-4.5).
pub const BSP_MIP_PIXELS: usize = qs_wad::WAD_MIP_PIXELS;
/// The bytes all four mip levels take for every [`BSP_MIP_PIXELS`] pixels of level 0:
/// 64 + 16 + 4 + 1 (BSP-4.5).
pub const BSP_MIP_BYTES: usize = qs_wad::WAD_MIP_BYTES;
/// The bytes of one light sample of a Half-Life BSP: red, green and blue (BSP-22.3).
pub const BSP_VALVE_SAMPLE_BYTES: usize = 3;
/// The bytes of one colour of a Half-Life texture's palette: red, green and blue (BSP-22.2).
pub const BSP_VALVE_COLOR_BYTES: usize = 3;
/// The version of a Half-Life BSP, QuakeSpasm's `BSPVERSION_VALVE` (BSP-22.1).
pub const BSP_VALVE_VERSION: i32 = 30;
/// The version of a Quake 64 BSP, QuakeSpasm's `BSPVERSION_QUAKE64`,
/// `(('Q' << 24) | ('6' << 16) | ('4' << 8) | ' ')` read little-endian (BSP-25.1).
pub const BSP_QUAKE64_VERSION: i32 = i32::from_le_bytes(*b" 46Q");
/// The bytes of one light sample of a Quake 64 BSP, its red, green and blue packed in 16 bits
/// (BSP-25.5).
pub const BSP_QUAKE64_SAMPLE_BYTES: usize = 2;
/// Bytes in a Quake 64 texture's header, QuakeSpasm's `miptex64_t`: [`BSP_MIPTEX_HEADER_SIZE`]
/// and the `shift` before the offsets (BSP-25.2).
pub const BSP_QUAKE64_MIPTEX_HEADER_SIZE: usize = 44;
/// Where a Quake 64 texture's `shift` lies in its header, where `miptex_t` has `offsets[0]`
/// (BSP-25.2).
const QUAKE64_SHIFT_AT: usize = 24;

/// The bits a texture's width and height must leave clear to be "16 aligned": `(mt->width & 15)`
/// (BSP-4.4, BSP-20.4).
const TEXTURE_ALIGN_MASK: u32 = 15;
/// The bytes of one colour of QuakeSpasm's `lightdata`: red, green and blue (BSP-25.5).
pub const BSP_LIGHTDATA_BYTES: usize = 3;

/// The number of lumps, id's `HEADER_LUMPS` (BSP-1.1).
pub const BSP_HEADER_LUMPS: usize = 15;
/// Bytes in the header, id's `sizeof(dheader_t)` (BSP-1.1).
pub const BSP_HEADER_SIZE: usize = 124;
/// Where the header's lump directory starts, after its 32-bit `version` (BSP-1.1).
const LUMP_DIRECTORY: usize = 4;
/// Bytes in a directory entry, id's `sizeof(lump_t)`: `fileofs` then `filelen` (BSP-1.1).
const LUMP_ENTRY: usize = 8;
/// The leaves one byte of a PVS row holds, a bit each (BSP-6.2).
const LEAVES_A_BYTE: usize = 8;
/// Where an entry's `filelen` lies, after its 32-bit `fileofs` (BSP-1.1).
const LUMP_FILELEN: usize = 4;

/// One of the lumps of the header, in the order of the lump table (BSP-1.1): id's
/// `LUMP_ENTITIES` to `LUMP_MODELS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LumpId {
    /// `LUMP_ENTITIES`.
    Entities,
    /// `LUMP_PLANES`.
    Planes,
    /// `LUMP_TEXTURES`.
    Textures,
    /// `LUMP_VERTEXES`.
    Vertexes,
    /// `LUMP_VISIBILITY`.
    Visibility,
    /// `LUMP_NODES`.
    Nodes,
    /// `LUMP_TEXINFO`.
    Texinfo,
    /// `LUMP_FACES`.
    Faces,
    /// `LUMP_LIGHTING`.
    Lighting,
    /// `LUMP_CLIPNODES`.
    Clipnodes,
    /// `LUMP_LEAFS`.
    Leafs,
    /// `LUMP_MARKSURFACES`.
    Marksurfaces,
    /// `LUMP_EDGES`.
    Edges,
    /// `LUMP_SURFEDGES`.
    Surfedges,
    /// `LUMP_MODELS`.
    Models,
}

impl LumpId {
    /// Every lump, in the order of the lump table.
    pub const ALL: [Self; BSP_HEADER_LUMPS] = [
        Self::Entities,
        Self::Planes,
        Self::Textures,
        Self::Vertexes,
        Self::Visibility,
        Self::Nodes,
        Self::Texinfo,
        Self::Faces,
        Self::Lighting,
        Self::Clipnodes,
        Self::Leafs,
        Self::Marksurfaces,
        Self::Edges,
        Self::Surfedges,
        Self::Models,
    ];

    /// Its place in the lump table.
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Entities => 0,
            Self::Planes => 1,
            Self::Textures => 2,
            Self::Vertexes => 3,
            Self::Visibility => 4,
            Self::Nodes => 5,
            Self::Texinfo => 6,
            Self::Faces => 7,
            Self::Lighting => 8,
            Self::Clipnodes => 9,
            Self::Leafs => 10,
            Self::Marksurfaces => 11,
            Self::Edges => 12,
            Self::Surfedges => 13,
            Self::Models => 14,
        }
    }

    /// Its name in id's messages and the reader's errors.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Entities => "entities",
            Self::Planes => "planes",
            Self::Textures => "textures",
            Self::Vertexes => "vertexes",
            Self::Visibility => "visibility",
            Self::Nodes => "nodes",
            Self::Texinfo => "texinfo",
            Self::Faces => "faces",
            Self::Lighting => "lighting",
            Self::Clipnodes => "clipnodes",
            Self::Leafs => "leafs",
            Self::Marksurfaces => "marksurfaces",
            Self::Edges => "edges",
            Self::Surfedges => "surfedges",
            Self::Models => "models",
        }
    }
}

/// Bytes in a plane, `sizeof(dplane_t)` (BSP-3.1).
pub const BSP_PLANE_SIZE: usize = 20;
/// Plane type `PLANE_X`.
pub const BSP_PLANE_X: i32 = 0;
/// Plane type `PLANE_Y`.
pub const BSP_PLANE_Y: i32 = 1;
/// Plane type `PLANE_Z`.
pub const BSP_PLANE_Z: i32 = 2;
/// Plane type `PLANE_ANYX`.
pub const BSP_PLANE_ANYX: i32 = 3;
/// Plane type `PLANE_ANYY`.
pub const BSP_PLANE_ANYY: i32 = 4;
/// Plane type `PLANE_ANYZ`.
pub const BSP_PLANE_ANYZ: i32 = 5;
/// Bytes in a texture's header, `sizeof(miptex_t)` (BSP-4.3): a WAD2 texture's header, which
/// `qs_wad::MipTexHeader` reads for both.
pub const BSP_MIPTEX_HEADER_SIZE: usize = qs_wad::WAD_MIPTEX_HEADER_SIZE;
/// Mip levels per texture, `MIPLEVELS` (BSP-4.5).
pub const BSP_MIPLEVELS: usize = qs_wad::WAD_MIPLEVELS;
/// Units of an animation frame, `ANIM_CYCLE` (BSP-4.9).
pub const BSP_ANIM_CYCLE: i32 = 2;
/// Bytes in a vertex (BSP-5.1).
pub const BSP_VERTEX_SIZE: usize = 12;
/// The leaves the engine's visibility row holds, `MAX_MAP_LEAFS` (BSP-6).
pub const BSP_MAX_MAP_LEAFS: usize = 8192;
/// The widest visibility row in bytes, `i32::MAX >> 3`, from the largest `visleafs` (BSP-6.7):
/// the most one [`Bsp::leaf_pvs`] allocates.
pub const BSP_MAX_VIS_ROW: usize = 268_435_455;
/// Bytes in a BSP29 node, `sizeof(dnode_t)` (BSP-7.1).
pub const BSP_NODE_SIZE: usize = 24;
/// Bytes in a texinfo, `sizeof(texinfo_t)` (BSP-8.1).
pub const BSP_TEXINFO_SIZE: usize = 40;
/// The texinfo flag for sky and liquids, `TEX_SPECIAL` (BSP-8.5).
pub const BSP_TEX_SPECIAL: i32 = 1;
/// Bytes in a BSP29 face, `sizeof(dface_t)` (BSP-9.1).
pub const BSP_FACE_SIZE: usize = 20;
/// Light styles per face, `MAXLIGHTMAPS` (BSP-9.6).
pub const BSP_MAXLIGHTMAPS: usize = 4;
/// The largest extent of a face without `TEX_SPECIAL` in WinQuake (BSP-9.4).
pub const BSP_MAX_SURFACE_EXTENT: i32 = 256;
/// The largest extent of a face without `TEX_SPECIAL` in GLQuake (BSP-9.17).
pub const BSP_GL_MAX_SURFACE_EXTENT: i32 = 512;
/// The largest extent of a face without `TEX_SPECIAL` in the FitzQuake lineage (BSP-20.10).
pub const BSP_FITZ_MAX_SURFACE_EXTENT: i32 = 2000;
/// The most leaves a BSP29 file may have in the FitzQuake lineage (BSP-20.13).
pub const BSP_FITZ_MAX_LEAFS: usize = 32767;
/// The texinfo flag the FitzQuake lineage sets when its texture is missing, QuakeSpasm's
/// `TEX_MISSING` (BSP-20.7).
pub const BSP_TEX_MISSING: i32 = 2;
/// Texels per lightmap sample (BSP-9.7).
pub const BSP_LIGHTMAP_SCALE: i32 = 16;
/// Bytes in a BSP29 clipnode, `sizeof(dclipnode_t)` (BSP-11.1).
pub const BSP_CLIPNODE_SIZE: usize = 8;
/// Hulls per model, `MAX_MAP_HULLS` (BSP-11, BSP-15.1).
pub const BSP_MAX_MAP_HULLS: usize = 4;
/// Hull 1's box, the player's size (BSP-11.3).
pub const BSP_HULL1_MINS: [f32; 3] = [-16.0, -16.0, -24.0];
/// Hull 1's box, the player's size (BSP-11.3).
pub const BSP_HULL1_MAXS: [f32; 3] = [16.0, 16.0, 32.0];
/// Hull 2's box (BSP-11.3).
pub const BSP_HULL2_MINS: [f32; 3] = [-32.0, -32.0, -24.0];
/// Hull 2's box (BSP-11.3).
pub const BSP_HULL2_MAXS: [f32; 3] = [32.0, 32.0, 64.0];
/// Bytes in a BSP29 leaf, `sizeof(dleaf_t)` (BSP-12.1).
pub const BSP_LEAF_SIZE: usize = 28;
/// `CONTENTS_EMPTY`.
pub const BSP_CONTENTS_EMPTY: i32 = -1;
/// `CONTENTS_SOLID`.
pub const BSP_CONTENTS_SOLID: i32 = -2;
/// `CONTENTS_WATER`.
pub const BSP_CONTENTS_WATER: i32 = -3;
/// `CONTENTS_SLIME`.
pub const BSP_CONTENTS_SLIME: i32 = -4;
/// `CONTENTS_LAVA`.
pub const BSP_CONTENTS_LAVA: i32 = -5;
/// `CONTENTS_SKY`.
pub const BSP_CONTENTS_SKY: i32 = -6;
/// Ambient sounds per leaf, `NUM_AMBIENTS` (BSP-12.4).
pub const BSP_NUM_AMBIENTS: usize = 4;
/// Bytes in a BSP29 edge, `sizeof(dedge_t)` (BSP-14.1).
pub const BSP_EDGE_SIZE: usize = 4;
/// Bytes in a surfedge (BSP-14.2).
pub const BSP_SURFEDGE_SIZE: usize = 4;
/// Bytes in a model, `sizeof(dmodel_t)` (BSP-15.1).
pub const BSP_MODEL_SIZE: usize = 64;
/// Hulls per model in Hexen II's maps, its `MAX_MAP_HULLS` (H2-10.1).
pub const BSP_H2_MAX_MAP_HULLS: usize = 8;
/// Bytes in a Hexen II model, its `sizeof(dmodel_t)` (H2-10.1).
pub const BSP_H2_MODEL_SIZE: usize = 80;
/// The head nodes a [`Model`] has room for: Hexen II's eight, of which Quake's maps fill
/// four (BSP-15.1, H2-10.1).
pub const BSP_HEADNODE_SLOTS: usize = BSP_H2_MAX_MAP_HULLS;
/// Hexen II's hull 2, the scorpion's, from `Mod_MakeHulls` (H2-10.3).
pub const BSP_H2_HULL2_MINS: [f32; 3] = [-24.0, -24.0, -20.0];
/// Hexen II's hull 2, the scorpion's (H2-10.3).
pub const BSP_H2_HULL2_MAXS: [f32; 3] = [24.0, 24.0, 20.0];
/// Hexen II's hull 3, the crouching player's (H2-10.3).
pub const BSP_H2_HULL3_MINS: [f32; 3] = [-16.0, -16.0, -12.0];
/// Hexen II's hull 3, the crouching player's (H2-10.3).
pub const BSP_H2_HULL3_MAXS: [f32; 3] = [16.0, 16.0, 16.0];
/// Hexen II's hull 4, the hydra's, outside the HexenWorld build (H2-10.3).
pub const BSP_H2_HULL4_MINS: [f32; 3] = [-8.0, -8.0, -8.0];
/// Hexen II's hull 4, the hydra's (H2-10.3).
pub const BSP_H2_HULL4_MAXS: [f32; 3] = [8.0, 8.0, 8.0];
/// Hexen II's hull 5, the golem's (H2-10.3).
pub const BSP_H2_HULL5_MINS: [f32; 3] = [-48.0, -48.0, -50.0];
/// Hexen II's hull 5, the golem's (H2-10.3).
pub const BSP_H2_HULL5_MAXS: [f32; 3] = [48.0, 48.0, 50.0];
/// Quake's hulls with a head node to check, 0 to 2: hull 3 is not used (BSP-11.3).
const QUAKE_CHECKED_HULLS: usize = 3;
/// Hexen II's hulls with a head node to check, 0 to 5, the ones with a size (H2-10.2).
const H2_CHECKED_HULLS: usize = 6;
/// Where a model's head nodes start, after its bounds and origin (BSP-15.1, H2-10.1).
const MODEL_HEADNODE_OFFSET: usize = 36;
/// Bytes in each head node and in each of the counts after them.
const MODEL_INT: usize = 4;

/// Which game's BSP29 a map is (H2-10): the same version number, with Quake's 4 hulls per
/// model or Hexen II's 8.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BspFormat {
    /// id's `dmodel_t` of 4 head nodes (BSP-15.1).
    #[default]
    Quake,
    /// Raven's `dmodel_t` of 8 head nodes (H2-10.1).
    Hexen2,
}

impl From<qc_progs::Game> for BspFormat {
    /// The format of `game`'s maps: Hexen II's models have eight hulls (H2-10.1).
    fn from(game: qc_progs::Game) -> Self {
        match game {
            qc_progs::Game::Quake | qc_progs::Game::QuakeWorld => Self::Quake,
            qc_progs::Game::Hexen2 => Self::Hexen2,
        }
    }
}

impl BspFormat {
    /// `sizeof(dmodel_t)` (BSP-15.1, H2-10.1).
    #[must_use]
    pub const fn model_size(self) -> usize {
        match self {
            Self::Quake => BSP_MODEL_SIZE,
            Self::Hexen2 => BSP_H2_MODEL_SIZE,
        }
    }

    /// `MAX_MAP_HULLS`: the head nodes each model stores (BSP-15.1, H2-10.1).
    #[must_use]
    pub const fn hulls(self) -> usize {
        match self {
            Self::Quake => BSP_MAX_MAP_HULLS,
            Self::Hexen2 => BSP_H2_MAX_MAP_HULLS,
        }
    }

    /// The hulls a model's head nodes must name, the ones the server collides with: 0 to 2
    /// (BSP-11.3), or 0 to 5 (H2-10.2).
    const fn checked_hulls(self) -> usize {
        match self {
            Self::Quake => QUAKE_CHECKED_HULLS,
            Self::Hexen2 => H2_CHECKED_HULLS,
        }
    }

    /// The box `hull` collides, `Mod_LoadClipnodes`' or Hexen II's `Mod_MakeHulls`'
    /// `clip_mins` and `clip_maxs` (BSP-11.3, H2-10.3); `None` for hull 0, the point hull, and
    /// a hull the format gives no size.
    #[must_use]
    pub const fn hull_box(self, hull: usize) -> Option<([f32; 3], [f32; 3])> {
        match self {
            Self::Quake => match hull {
                1 => Some((BSP_HULL1_MINS, BSP_HULL1_MAXS)),
                2 => Some((BSP_HULL2_MINS, BSP_HULL2_MAXS)),
                _ => None,
            },
            Self::Hexen2 => match hull {
                1 => Some((BSP_HULL1_MINS, BSP_HULL1_MAXS)),
                2 => Some((BSP_H2_HULL2_MINS, BSP_H2_HULL2_MAXS)),
                3 => Some((BSP_H2_HULL3_MINS, BSP_H2_HULL3_MAXS)),
                4 => Some((BSP_H2_HULL4_MINS, BSP_H2_HULL4_MAXS)),
                5 => Some((BSP_H2_HULL5_MINS, BSP_H2_HULL5_MAXS)),
                _ => None,
            },
        }
    }
}

/// Bytes in a `2PSB` node, QuakeSpasm's `dl1node_t` (BSP-17).
pub const BSP_2PSB_NODE_SIZE: usize = 32;
/// Bytes in a `BSP2` node, QuakeSpasm's `dl2node_t` (BSP-17).
pub const BSP_BSP2_NODE_SIZE: usize = 44;
/// Bytes in a `2PSB` leaf, QuakeSpasm's `dl1leaf_t` (BSP-17).
pub const BSP_2PSB_LEAF_SIZE: usize = 32;
/// Bytes in a `BSP2` leaf, QuakeSpasm's `dl2leaf_t` (BSP-17).
pub const BSP_BSP2_LEAF_SIZE: usize = 44;
/// Bytes in a BSP2 clipnode, QuakeSpasm's `dlclipnode_t` (BSP-17).
pub const BSP_BSP2_CLIPNODE_SIZE: usize = 12;
/// Bytes in a BSP2 edge, QuakeSpasm's `dledge_t` (BSP-17).
pub const BSP_BSP2_EDGE_SIZE: usize = 8;
/// Bytes in a BSP2 face, QuakeSpasm's `dlface_t` (BSP-17).
pub const BSP_BSP2_FACE_SIZE: usize = 28;
/// Bytes in a BSP2 marksurface (BSP-17).
pub const BSP_BSP2_MARKSURFACE_SIZE: usize = 4;

/// A submodel of a map, `*n` with `n` from 1: `Mod_LoadBrushModel` names the map's model `n`
/// `"*%i"`, and `Mod_FindName` finds a model by its whole name, so `*01` names none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Submodel(usize);

impl Submodel {
    /// The submodel `name` names, `*n` with `n` a whole number from 1 written with no leading
    /// zero; `None` for any other name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        let digits = name.strip_prefix('*')?;
        if digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        digits.parse().ok().filter(|&n| n >= 1).map(Self)
    }

    /// The submodel `n`, from 1; `None` for 0, the world.
    #[must_use]
    pub const fn new(n: usize) -> Option<Self> {
        if n == 0 { None } else { Some(Self(n)) }
    }

    /// Its name, `*n`.
    #[must_use]
    pub fn name(self) -> String {
        format!("*{}", self.0)
    }

    /// Its place in a BSP's models, the world's being 0.
    #[must_use]
    pub const fn get(self) -> usize {
        self.0
    }
}

/// The compiler limits of BSP-16, `MAX_MAP_*` in id's `bspfile.h`; the engine checks none.
pub mod limits {
    /// `MAX_MAP_MODELS`.
    pub const BSP_MAX_MAP_MODELS: usize = 256;
    /// `MAX_MAP_BRUSHES`.
    pub const BSP_MAX_MAP_BRUSHES: usize = 4096;
    /// `MAX_MAP_ENTITIES`.
    pub const BSP_MAX_MAP_ENTITIES: usize = 1024;
    /// `MAX_MAP_ENTSTRING`.
    pub const BSP_MAX_MAP_ENTSTRING: usize = 65536;
    /// `MAX_MAP_PLANES`.
    pub const BSP_MAX_MAP_PLANES: usize = 32767;
    /// `MAX_MAP_NODES`.
    pub const BSP_MAX_MAP_NODES: usize = 32767;
    /// `MAX_MAP_CLIPNODES`.
    pub const BSP_MAX_MAP_CLIPNODES: usize = 32767;
    /// `MAX_MAP_VERTS`.
    pub const BSP_MAX_MAP_VERTS: usize = 65535;
    /// `MAX_MAP_FACES`.
    pub const BSP_MAX_MAP_FACES: usize = 65535;
    /// `MAX_MAP_MARKSURFACES`.
    pub const BSP_MAX_MAP_MARKSURFACES: usize = 65535;
    /// `MAX_MAP_TEXINFO`.
    pub const BSP_MAX_MAP_TEXINFO: usize = 4096;
    /// `MAX_MAP_EDGES`.
    pub const BSP_MAX_MAP_EDGES: usize = 256_000;
    /// `MAX_MAP_SURFEDGES`.
    pub const BSP_MAX_MAP_SURFEDGES: usize = 512_000;
    /// `MAX_MAP_TEXTURES`.
    pub const BSP_MAX_MAP_TEXTURES: usize = 512;
    /// `MAX_MAP_MIPTEX`.
    pub const BSP_MAX_MAP_MIPTEX: usize = 0x20_0000;
    /// `MAX_MAP_LIGHTING`.
    pub const BSP_MAX_MAP_LIGHTING: usize = 0x10_0000;
    /// `MAX_MAP_VISIBILITY`.
    pub const BSP_MAX_MAP_VISIBILITY: usize = 0x10_0000;
    /// `MAX_KEY`.
    pub const BSP_MAX_KEY: usize = 32;
    /// `MAX_VALUE`.
    pub const BSP_MAX_VALUE: usize = 1024;
}

/// Face flag `SURF_PLANEBACK`: the face is on its plane's back (BSP-9.1).
pub const SURF_PLANEBACK: u32 = 2;
/// Face flag `SURF_DRAWSKY` (BSP-9.5).
pub const SURF_DRAWSKY: u32 = 4;
/// Face flag `SURF_DRAWTURB` (BSP-9.5).
pub const SURF_DRAWTURB: u32 = 0x10;
/// Face flag `SURF_DRAWTILED` (BSP-9.5).
pub const SURF_DRAWTILED: u32 = 0x20;
/// Face flag `SURF_UNDERWATER`, GLQuake's only: a leaf that is not empty lists the face
/// (BSP-12.6).
pub const SURF_UNDERWATER: u32 = 0x80;
/// Face flag `SURF_NOTEXTURE`, the FitzQuake lineage's: its texinfo has
/// [`BSP_TEX_MISSING`] (BSP-20.11).
pub const SURF_NOTEXTURE: u32 = 0x100;
/// Face flag `SURF_DRAWFENCE`, the FitzQuake lineage's: a `{` texture (BSP-20.11).
pub const SURF_DRAWFENCE: u32 = 0x200;
/// Face flag `SURF_DRAWLAVA`, the FitzQuake lineage's (BSP-20.11).
pub const SURF_DRAWLAVA: u32 = 0x400;
/// Face flag `SURF_DRAWSLIME`, the FitzQuake lineage's (BSP-20.11).
pub const SURF_DRAWSLIME: u32 = 0x800;
/// Face flag `SURF_DRAWTELE`, the FitzQuake lineage's (BSP-20.11).
pub const SURF_DRAWTELE: u32 = 0x1000;
/// Face flag `SURF_DRAWWATER`, the FitzQuake lineage's (BSP-20.11).
pub const SURF_DRAWWATER: u32 = 0x2000;

/// Which format a file is (BSP-1.2, BSP-17.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BspVersion {
    /// Version 29, id's.
    Bsp29,
    /// `2PSB`: 32-bit fields, 16-bit bounds.
    Bsp2Psb,
    /// `BSP2`: 32-bit fields, float bounds.
    Bsp2,
    /// Version 30, Half-Life's: BSP29's layout, textures with their own palettes and RGB
    /// lighting (BSP-22); only [`BspLoader::FitzQuake`] reads it.
    Valve,
    /// `Q64 `, Quake 64's: BSP29's layout, textures with a `shift`, and RGB lighting packed in
    /// 16 bits (BSP-25); only [`BspLoader::FitzQuake`] reads it.
    Quake64,
}

impl BspVersion {
    /// The bytes of one light sample: 1, 3 for a Half-Life BSP's RGB (BSP-22.3), or 2 for
    /// Quake 64's packed RGB (BSP-25.5).
    #[must_use]
    pub const fn sample_bytes(self) -> usize {
        match self {
            Self::Bsp29 | Self::Bsp2Psb | Self::Bsp2 => 1,
            Self::Valve => BSP_VALVE_SAMPLE_BYTES,
            Self::Quake64 => BSP_QUAKE64_SAMPLE_BYTES,
        }
    }

    /// QuakeSpasm's `loadmodel->lightdata` for a lighting lump `lighting` with no `.lit`
    /// used: each byte a grey triple, "`// LordHavoc: no .lit found, expand the white lighting
    /// data to color`" (BSP-18.5); a Half-Life BSP's bytes as they are (BSP-22.3); and each
    /// 16-bit Quake 64 sample unpacked, an odd last byte left out (BSP-25.5).
    #[must_use]
    pub fn lightdata(self, lighting: &[u8]) -> Vec<u8> {
        match self {
            Self::Bsp29 | Self::Bsp2Psb | Self::Bsp2 => lighting
                .iter()
                .flat_map(|&value| [value; BSP_LIGHTDATA_BYTES])
                .collect(),
            Self::Valve => lighting.to_vec(),
            Self::Quake64 => lighting
                .as_chunks::<BSP_QUAKE64_SAMPLE_BYTES>()
                .0
                .iter()
                .flat_map(|&[b0, b1]| quake64_rgb(b0, b1))
                .collect(),
        }
    }

    /// QuakeSpasm's `lofs` as `Mod_LoadFaces` keeps a face's `lightofs`: halved in a Quake 64
    /// BSP, `lofs /= 2;` with C's division toward zero, so -1 becomes 0, before -1 is taken for
    /// no samples (BSP-25.6); else as stored.
    #[must_use]
    pub const fn lofs(self, lightofs: i32) -> i32 {
        match self {
            Self::Bsp29 | Self::Bsp2Psb | Self::Bsp2 | Self::Valve => lightofs,
            Self::Quake64 => match lightofs.checked_div(2) {
                Some(half) => half,
                None => lightofs,
            },
        }
    }

    /// Where a face whose stored `lightofs` is `lightofs` has its first sample in the lighting
    /// lump, in bytes: `None` for no samples (BSP-10.1, BSP-25.6); `lofs` sample bytes in.
    #[must_use]
    pub fn lump_start(self, lightofs: i32) -> Option<usize> {
        let lofs = self.lofs(lightofs);
        if lofs == -1 {
            return None;
        }
        let lofs = usize::try_from(lofs).ok()?;
        match self {
            // BSP-22.3: a byte offset already.
            Self::Bsp29 | Self::Bsp2Psb | Self::Bsp2 | Self::Valve => Some(lofs),
            Self::Quake64 => lofs.checked_mul(BSP_QUAKE64_SAMPLE_BYTES),
        }
    }

    /// Where a face's first sample is in QuakeSpasm's `lightdata`, [`Bsp::light_data`]:
    /// `loadmodel->lightdata + (lofs * 3)`, or `+ lofs` in a Half-Life BSP (BSP-22.3,
    /// BSP-25.6); `None` for no samples.
    #[must_use]
    pub fn lightdata_start(self, lightofs: i32) -> Option<usize> {
        let lofs = self.lofs(lightofs);
        if lofs == -1 {
            return None;
        }
        let lofs = usize::try_from(lofs).ok()?;
        match self {
            Self::Valve => Some(lofs),
            Self::Bsp29 | Self::Bsp2Psb | Self::Bsp2 | Self::Quake64 => {
                lofs.checked_mul(BSP_LIGHTDATA_BYTES)
            }
        }
    }
}

/// Where id's `CalcSurfaceExtents` starts a face's texture bounds before any vertex widens
/// them (BSP-9.10).
const EXTENTS_START_MIN: f32 = 999_999.0;
const EXTENTS_START_MAX: f32 = -99_999.0;
/// The texels of a light sample, [`BSP_LIGHTMAP_SCALE`], as `CalcSurfaceExtents` divides by
/// it (BSP-9.10).
const LUXEL_TEXELS: f32 = 16.0;

/// Whose loader [`Bsp::read`] follows where loaders differ (BSP-9.17, BSP-12.6, BSP-20).
///
/// The default is [`BspLoader::FitzQuake`], the rules of the engines modders play on
/// (ADR-0012); [`BspLoader::WinQuake`] and [`BspLoader::GlQuake`] answer exactly whether id's
/// own engines load a map.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::enum_variant_names,
    reason = "spec BSP-20.23: each variant is the engine's own name"
)]
pub enum BspLoader {
    /// WinQuake's `WinQuake/model.c`: an extent over 256 fails (BSP-9.4), and no face has
    /// [`SURF_UNDERWATER`].
    WinQuake,
    /// GLQuake's `WinQuake/gl_model.c`: an extent over 512 fails (BSP-9.17), and a face a
    /// leaf that is not empty lists has [`SURF_UNDERWATER`] (BSP-12.6).
    GlQuake,
    /// The FitzQuake lineage (FitzQuake, QuakeSpasm, Ironwail, vkQuake), as QuakeSpasm's
    /// `Quake/gl_model.c` loads a map: BSP-20 says where it differs from GLQuake.
    #[default]
    FitzQuake,
}

impl BspLoader {
    /// The largest extent of a face without `TEX_SPECIAL` this loader accepts (BSP-9.4,
    /// BSP-9.17, BSP-20.10).
    #[must_use]
    pub const fn max_surface_extent(self) -> i32 {
        match self {
            Self::WinQuake => BSP_MAX_SURFACE_EXTENT,
            Self::GlQuake => BSP_GL_MAX_SURFACE_EXTENT,
            Self::FitzQuake => BSP_FITZ_MAX_SURFACE_EXTENT,
        }
    }

    const fn fitz(self) -> bool {
        match self {
            Self::FitzQuake => true,
            Self::WinQuake | Self::GlQuake => false,
        }
    }

    /// The `texturemins` and `extents` of a face whose texinfo axes are `vecs` and whose
    /// vertices are `vertices`, in order, as this loader's `CalcSurfaceExtents` computes them
    /// (BSP-9.7, BSP-9.10 to BSP-9.14, BSP-20.8, BSP-20.9), before its check of the extent
    /// (BSP-9.4, BSP-9.17, BSP-20.10).
    #[must_use]
    pub fn surface_extents(
        self,
        vecs: [[f32; 4]; 2],
        vertices: &[[f32; 3]],
    ) -> ([i16; 2], [i16; 2]) {
        let (mut mins, mut maxs) = if self.fitz() {
            ([f32::MAX; 2], [f32::MIN; 2])
        } else {
            ([EXTENTS_START_MIN; 2], [EXTENTS_START_MAX; 2])
        };
        for &vertex in vertices {
            for (axis, axis_vecs) in vecs.iter().enumerate() {
                let (Some(min), Some(max)) = (mins.get_mut(axis), maxs.get_mut(axis)) else {
                    continue;
                };
                if self.fitz() {
                    // BSP-20.8: C's comparisons, so a NaN replaces neither bound.
                    let value = double_texture_coordinate(vertex, *axis_vecs);
                    if value < *min {
                        *min = value;
                    }
                    if value > *max {
                        *max = value;
                    }
                } else {
                    let value = x87_texture_coordinate(vertex, *axis_vecs);
                    if x87_replaces(value, *min) {
                        *min = value;
                    }
                    if x87_replaces(*max, value) {
                        *max = value;
                    }
                }
            }
        }
        let mut texturemins = [0; 2];
        let mut extents = [0; 2];
        for axis in 0..2 {
            let min = mins.get(axis).copied().unwrap_or_default();
            let max = maxs.get(axis).copied().unwrap_or_default();
            let bmin = x86_double_to_int(f64::from(min / LUXEL_TEXELS).floor());
            let bmax = x86_double_to_int(f64::from(max / LUXEL_TEXELS).ceil());
            if let Some(slot) = texturemins.get_mut(axis) {
                *slot = low_16(bmin.wrapping_mul(BSP_LIGHTMAP_SCALE));
            }
            if let Some(slot) = extents.get_mut(axis) {
                *slot = low_16(bmax.wrapping_sub(bmin).wrapping_mul(BSP_LIGHTMAP_SCALE));
            }
        }
        (texturemins, extents)
    }
}

/// Why a BSP could not be read.
///
/// [`BspError::message`] gives id's message with the map's name where id has one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BspError {
    /// The file is shorter than its header (BSP-1.6).
    TooShort,
    /// The version is not 29 or a BSP2 variant (BSP-1.2, BSP-17.1).
    WrongVersion {
        /// The stored version.
        version: i32,
    },
    /// A lump's offset or length is negative or runs past the file (BSP-1.6).
    LumpOutOfBounds {
        /// The lump.
        lump: LumpId,
    },
    /// A lump's length is not a multiple of its element size (BSP-1.4).
    FunnyLumpSize {
        /// The lump.
        lump: LumpId,
    },
    /// An index names an element that does not exist (BSP-1.8).
    BadIndex {
        /// The lump holding the index.
        lump: LumpId,
        /// The element holding it.
        element: usize,
    },
    /// The textures lump's count or offsets do not fit it (BSP-4.6).
    BadTexturesLump,
    /// A texture's header or mip levels do not lie in the lump (BSP-4.5, BSP-4.6).
    BadTexture {
        /// The texture's slot.
        index: usize,
    },
    /// A texture's size is not a multiple of 16 (BSP-4.4).
    NotAligned {
        /// The texture's name.
        name: Vec<u8>,
    },
    /// A `+` texture's frame is not `0` to `9` or `A` to `J` (BSP-4.8).
    BadAnimatingTexture {
        /// The name id's message gives.
        name: Vec<u8>,
    },
    /// An animation has a gap (BSP-4.9).
    MissingFrame {
        /// The missing frame.
        frame: usize,
        /// The animation's first texture.
        name: Vec<u8>,
    },
    /// A texinfo's `miptex` names no texture slot (BSP-8.3).
    BadMiptex,
    /// A face without `TEX_SPECIAL` spans more texels than the loader accepts: 256 in
    /// WinQuake, 512 in GLQuake, 2000 in the FitzQuake lineage (BSP-9.4, BSP-9.17, BSP-20.10).
    BadSurfaceExtents,
    /// A BSP29 file has more leaves than the FitzQuake lineage accepts (BSP-20.13).
    TooManyLeafs {
        /// The number of leaves.
        count: usize,
    },
    /// A marksurface names no face (BSP-13.2).
    BadMarksurface,
    /// The BSP has no nodes (BSP-7.6).
    NoNodes,
    /// A node names a leaf whose contents is 0 or more, which every loader would take for a
    /// node (BSP-12.7, BSP-20.19).
    LeafContents {
        /// The node.
        node: usize,
        /// The leaf it names.
        leaf: usize,
        /// The leaf's contents.
        contents: i32,
    },
    /// The BSP has no models (BSP-15.6).
    NoModels,
    /// A leaf's visibility runs past the lump (BSP-6.5).
    VisTruncated {
        /// The leaf.
        leaf: usize,
    },
}

impl BspError {
    /// id's message, with `name` where id names the map.
    #[must_use]
    pub fn message(&self, name: &str) -> String {
        match self {
            Self::TooShort => format!("{name} is shorter than a BSP header"),
            Self::WrongVersion { version } => format!(
                "Mod_LoadBrushModel: {name} has wrong version number ({version} should be {BSP_VERSION})"
            ),
            Self::LumpOutOfBounds { lump } => {
                format!("{name}: the {} lump runs past the file", lump.name())
            }
            Self::FunnyLumpSize { .. } => format!("MOD_LoadBmodel: funny lump size in {name}"),
            Self::BadIndex { lump, element } => format!(
                "{name}: {} {element} names an element that does not exist",
                lump.name()
            ),
            Self::BadTexturesLump => format!("{name}: the textures lump's directory runs past it"),
            Self::BadTexture { index } => {
                format!("{name}: texture {index} runs past the textures lump")
            }
            Self::NotAligned { name: texture } => {
                format!("Texture {} is not 16 aligned", texture.escape_ascii())
            }
            Self::BadAnimatingTexture { name: texture } => {
                format!("Bad animating texture {}", texture.escape_ascii())
            }
            Self::MissingFrame {
                frame,
                name: texture,
            } => {
                format!("Missing frame {frame} of {}", texture.escape_ascii())
            }
            Self::BadMiptex => "miptex >= loadmodel->numtextures".to_owned(),
            Self::BadSurfaceExtents => "Bad surface extents".to_owned(),
            Self::TooManyLeafs { count } => {
                format!("Mod_LoadLeafs: {count} leafs exceeds limit of {BSP_FITZ_MAX_LEAFS}.")
            }
            Self::BadMarksurface => "Mod_ParseMarksurfaces: bad surface number".to_owned(),
            Self::NoNodes => format!("{name} has no nodes"),
            Self::LeafContents {
                node,
                leaf,
                contents,
            } => format!(
                "{name}: node {node} names leaf {leaf}, whose contents {contents} is not negative"
            ),
            Self::NoModels => format!("{name} has no models"),
            Self::VisTruncated { leaf } => {
                format!("{name}: the visibility of leaf {leaf} runs past the lump")
            }
        }
    }
}

impl fmt::Display for BspError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message("the map"))
    }
}

impl core::error::Error for BspError {}

/// A lump's directory entry (BSP-1.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lump {
    /// Offset from the start of the file.
    pub fileofs: i32,
    /// Length in bytes.
    pub filelen: i32,
}

/// A plane, id's `mplane_t` (BSP-3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    /// The normal.
    pub normal: [f32; 3],
    /// The distance from the origin.
    pub dist: f32,
    /// The stored type, not checked (BSP-3.2).
    pub plane_type: i32,
    /// Bit `j` set when `normal[j] < 0` (BSP-3.3).
    pub signbits: u8,
}

impl Plane {
    /// The distance of `p` from the plane as id's `SV_HullPointContents` works it out:
    /// `p[type] - dist` for a plane on an axis, else `DotProduct (normal, p) - dist`.
    /// Implements WORLD-2.1.
    #[must_use]
    pub fn distance(&self, p: [f32; 3]) -> f32 {
        // Types 0 to 2 are the axes `p` has; any other is a general plane.
        match usize::try_from(self.plane_type)
            .ok()
            .and_then(|axis| p.get(axis))
        {
            Some(&value) => value - self.dist,
            None => {
                let [a, b, c] = self.normal;
                let [x, y, z] = p;
                a * x + b * y + c * z - self.dist
            }
        }
    }

    /// [`Plane::distance`] as Hexen II's engine works it out for a general plane,
    /// `DotProductDBL (plane->normal, p) - plane->dist`: the dot product and the difference
    /// in double, stored in a float (H2-11.3).
    #[must_use]
    pub fn distance_double(&self, p: [f32; 3]) -> f32 {
        match usize::try_from(self.plane_type)
            .ok()
            .and_then(|axis| p.get(axis))
        {
            Some(&value) => value - self.dist,
            None => {
                let [a, b, c] = self.normal.map(f64::from);
                let [x, y, z] = p.map(f64::from);
                narrow(a * x + b * y + c * z - f64::from(self.dist))
            }
        }
    }
}

/// A `double` stored in a `float`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec H2-11.3: the double distance is stored in a float"
)]
const fn narrow(value: f64) -> f32 {
    value as f32
}

/// A texture's place in an animation (BSP-4.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Animation {
    /// `anim_total`: the cycle's length in units.
    pub total: i32,
    /// `anim_min`: when this frame starts.
    pub min: i32,
    /// `anim_max`: when it ends.
    pub max: i32,
    /// The next frame's texture slot.
    pub next: usize,
    /// The other animation's first frame, if the texture has both.
    pub alternate: Option<usize>,
}

/// A texture, id's `texture_t` (BSP-4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Texture<'a> {
    /// The name: the bytes before the first NUL, or all 16 (BSP-4.3).
    pub name: Vec<u8>,
    /// Width in pixels, a multiple of 16.
    pub width: u32,
    /// Height in pixels, a multiple of 16.
    pub height: u32,
    /// Each mip level's offset from the start of the `miptex_t`.
    pub offsets: [u32; BSP_MIPLEVELS],
    /// The `width * height / 64 * 85` bytes after the header (BSP-4.5); for the FitzQuake
    /// lineage the `width * height` bytes of level 0 only, cut short at the end of the lump
    /// (BSP-20.5).
    pub pixels: &'a [u8],
    /// Whether the name starts with `sky`: case included for WinQuake and GLQuake (BSP-4.7),
    /// in any case for the FitzQuake lineage (BSP-20.6).
    pub sky: bool,
    /// The texture's own palette, a 16-bit colour count, then that many RGB triples: in a
    /// Half-Life BSP the bytes after its four mip levels, cut at the end of the lump
    /// (BSP-22.2), and for an external texture taken from a WAD3 palette lump that lump's
    /// (WAD3-3.3), in a BSP of any version; `None` otherwise, a WAD2's texture included.
    pub palette: Option<&'a [u8]>,
    /// Its animation, for a `+` texture in a cycle (BSP-4.8 to BSP-4.10).
    pub animation: Option<Animation>,
    /// A Quake 64 texture's `shift`, which divides its texture coordinates (BSP-25.2); 0 for
    /// every other version's and for one a WAD gives.
    pub shift: u32,
    /// Which mip levels [`Texture::pixels`] holds.
    pub levels: MipLevels,
}

/// The mip levels a loader keeps of a texture (BSP-4.5, BSP-20.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MipLevels {
    /// id's four, each at its offset.
    Four,
    /// The FitzQuake lineage's level 0, the pixels from the start whatever the offsets say.
    First,
}

impl Texture<'_> {
    /// Mip level `level`'s pixels, `(width >> level) * (height >> level)` bytes, when they lie
    /// in [`Texture::pixels`]: at `offsets[level]` for id's loaders; a texture the FitzQuake
    /// lineage read has only level 0, its pixels from the start, as QuakeSpasm reads no offset
    /// but to see whether the first is 0 (BSP-20.5, BSP-22.5).
    #[must_use]
    pub fn mip(&self, level: usize) -> Option<&[u8]> {
        let start = match self.levels {
            MipLevels::Four => {
                let offset = usize::try_from(*self.offsets.get(level)?).ok()?;
                match (level, offset) {
                    (0, 0) => 0,
                    _ => offset.checked_sub(BSP_MIPTEX_HEADER_SIZE)?,
                }
            }
            MipLevels::First if level == 0 => 0,
            MipLevels::First => return None,
        };
        let size = mip_size(self.width, self.height, level)?;
        self.pixels.get(start..start.checked_add(size)?)
    }
}

/// The bytes of mip level `level` of a `width` by `height` texture.
fn mip_size(width: u32, height: u32, level: usize) -> Option<usize> {
    let shift = u32::try_from(level).ok()?;
    let width = usize::try_from(width.checked_shr(shift)?).ok()?;
    let height = usize::try_from(height.checked_shr(shift)?).ok()?;
    width.checked_mul(height)
}

/// A texinfo, id's `mtexinfo_t` (BSP-8).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Texinfo {
    /// The s and t axes and offsets.
    pub vecs: [[f32; 4]; 2],
    /// The stored `miptex`.
    pub miptex: i32,
    /// The texture slot used, or `None` for the engine's checkerboard (BSP-8.4, BSP-20.7).
    pub texture: Option<usize>,
    /// The flags: 0 when WinQuake or GLQuake use the checkerboard (BSP-8.4, BSP-8.5); the
    /// stored flags, with [`BSP_TEX_MISSING`] when the texture is missing, for the FitzQuake
    /// lineage (BSP-20.7).
    pub flags: i32,
    /// The mip bias, 1 to 4 (BSP-8.6); the FitzQuake lineage computes none (BSP-20.7).
    pub mipadjust: i32,
}

/// A face, id's `msurface_t` (BSP-9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Face {
    /// Its plane.
    pub planenum: usize,
    /// The stored side; any value but 0 is the back (BSP-9.1).
    pub side: i32,
    /// Its first surfedge.
    pub firstedge: usize,
    /// Its number of surfedges.
    pub numedges: usize,
    /// Its texinfo.
    pub texinfo: usize,
    /// Up to four light styles, ended by 255 (BSP-9.6).
    pub styles: [u8; BSP_MAXLIGHTMAPS],
    /// Its first light sample, or -1 (BSP-9.6).
    pub lightofs: i32,
    /// `texturemins`, kept in 16 bits as id's `short` field (BSP-9.5, BSP-9.10, BSP-9.14).
    pub texturemins: [i16; 2],
    /// `extents`, kept in 16 bits as id's `short` field (BSP-9.5, BSP-9.10, BSP-9.14).
    pub extents: [i16; 2],
    /// `SURF_` flags (BSP-9.1, BSP-9.5, BSP-12.6).
    pub flags: u32,
    /// Lightmap width and height in samples, from the extents before BSP-9.5 (BSP-9.7);
    /// 0 by 0 when either stored extent is negative (BSP-9.16).
    pub lightmap_size: [usize; 2],
}

impl Face {
    /// The number of light styles before the first 255 (BSP-9.6).
    #[must_use]
    pub fn style_count(&self) -> usize {
        self.styles
            .iter()
            .take_while(|&&style| style != 255)
            .count()
    }
}

/// A node, id's `mnode_t` as read (BSP-7, BSP-17).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Node {
    /// The splitting plane.
    pub planenum: usize,
    /// Front and back: a node when 0 or more, else leaf `-1 - c` (BSP-7.2), after the
    /// FitzQuake lineage's reading of the stored value (BSP-20.15, BSP-20.16).
    pub children: [i32; 2],
    /// The bounding box's minimum.
    pub mins: [f32; 3],
    /// The bounding box's maximum.
    pub maxs: [f32; 3],
    /// The first face on the node's plane.
    pub firstface: usize,
    /// The number of faces on it.
    pub numfaces: usize,
}

/// A clipnode, id's `dclipnode_t` (BSP-11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipNode {
    /// The splitting plane.
    pub planenum: i32,
    /// Front and back: a clipnode when 0 or more, else a contents value, after the FitzQuake
    /// lineage's reading of the stored value (BSP-20.17).
    pub children: [i32; 2],
}

/// A leaf, id's `mleaf_t` as read (BSP-12, BSP-17).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leaf {
    /// A `CONTENTS_` value, not checked (BSP-12.2), except that a leaf a node names has a
    /// negative one (BSP-12.7).
    pub contents: i32,
    /// The offset of its visibility set, or -1 (BSP-6.1).
    pub visofs: i32,
    /// The bounding box's minimum.
    pub mins: [f32; 3],
    /// The bounding box's maximum.
    pub maxs: [f32; 3],
    /// Its first marksurface.
    pub firstmarksurface: usize,
    /// Its number of marksurfaces.
    pub nummarksurfaces: usize,
    /// Water, sky, slime and lava volumes (BSP-12.4).
    pub ambient_level: [u8; BSP_NUM_AMBIENTS],
}

/// A model, id's `dmodel_t` after `Mod_LoadSubmodels` (BSP-15).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Model {
    /// The bounds' minimum, lowered by 1 (BSP-15.4).
    pub mins: [f32; 3],
    /// The bounds' maximum, raised by 1 (BSP-15.4).
    pub maxs: [f32; 3],
    /// Read and not used (BSP-15.5).
    pub origin: [f32; 3],
    /// The first node of hull 0 and clipnode of hulls 1 to 3, or to 7 in a Hexen II map;
    /// the rest 0 (BSP-15.1, H2-10.1).
    pub headnode: [i32; BSP_HEADNODE_SLOTS],
    /// Leaves with visibility, not counting leaf 0.
    pub visleafs: i32,
    /// The first face drawn for it.
    pub firstface: usize,
    /// The number of faces.
    pub numfaces: usize,
    /// `RadiusFromBounds` (BSP-15.4).
    pub radius: f32,
}

/// QuakeWorld's two checksums of a map, `Mod_LoadBrushModel`'s `checksum` and `checksum2`
/// (`docs/spec/quakeworld.md`, QW-7.5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MapChecksums {
    /// Every lump but the entities'.
    pub checksum: u32,
    /// Every lump but the entities', the visibility, the leaves and the nodes.
    pub checksum2: u32,
}

/// A loaded BSP.
#[derive(Clone, Debug, PartialEq)]
pub struct Bsp<'a> {
    /// The format.
    pub version: BspVersion,
    /// The game whose models it was read as: Quake's, or Hexen II's with 8 hulls (H2-10.1).
    pub format: BspFormat,
    /// The directory.
    pub lumps: [Lump; BSP_HEADER_LUMPS],
    /// The whole file as read, which the directory's lumps lie in; empty for a BSP made in
    /// memory.
    pub bytes: &'a [u8],
    /// The entities lump.
    pub entity_lump: &'a [u8],
    /// The planes.
    pub planes: Vec<Plane>,
    /// The texture slots, `None` for a missing texture (BSP-4.2); empty when the lump is.
    pub textures: Vec<Option<Texture<'a>>>,
    /// The vertexes.
    pub vertexes: Vec<[f32; 3]>,
    /// The visibility lump.
    pub visibility: &'a [u8],
    /// The nodes.
    pub nodes: Vec<Node>,
    /// The texinfo.
    pub texinfo: Vec<Texinfo>,
    /// The faces.
    pub faces: Vec<Face>,
    /// The lighting lump.
    pub lighting: &'a [u8],
    /// The clipnodes.
    pub clipnodes: Vec<ClipNode>,
    /// The leaves.
    pub leafs: Vec<Leaf>,
    /// The marksurfaces: face numbers.
    pub marksurfaces: Vec<usize>,
    /// The edges' vertex numbers.
    pub edges: Vec<[u32; 2]>,
    /// The surfedges.
    pub surfedges: Vec<i32>,
    /// The models.
    pub models: Vec<Model>,
}

impl<'a> Bsp<'a> {
    /// QuakeWorld's `Mod_LoadBrushModel` checksums (QW-7.5): `Com_BlockChecksum` of each
    /// lump's bytes, exclusive-ored, but the entities', `if (i == LUMP_ENTITIES) continue;`, for
    /// `checksum`, and also but the visibility, the leaves and the nodes for `checksum2`.
    #[must_use]
    pub fn map_checksums(&self) -> MapChecksums {
        let mut sums = MapChecksums::default();
        for id in LumpId::ALL {
            if id == LumpId::Entities {
                continue;
            }
            let lump = self.lumps.get(id.index()).copied().unwrap_or_default();
            let bytes = usize::try_from(lump.fileofs)
                .ok()
                .zip(usize::try_from(lump.filelen).ok())
                .and_then(|(start, len)| self.bytes.get(start..start.checked_add(len)?))
                .unwrap_or_default();
            let sum = md4::block_checksum(bytes);
            sums.checksum ^= sum;
            if matches!(id, LumpId::Visibility | LumpId::Leafs | LumpId::Nodes) {
                continue;
            }
            sums.checksum2 ^= sum;
        }
        sums
    }

    /// A BSP with no geometry and the entity text `entities`: one world model whose hulls
    /// hold nothing but empty space (`BSP_CONTENTS_EMPTY`), for spawning a map's entities that
    /// has not been compiled. Not one id's loader reads: nothing in it is drawn or collided
    /// with.
    #[must_use]
    pub fn empty(entities: &'a [u8]) -> Self {
        Self {
            version: BspVersion::Bsp29,
            format: BspFormat::Quake,
            lumps: [Lump::default(); BSP_HEADER_LUMPS],
            bytes: &[],
            entity_lump: entities,
            planes: Vec::new(),
            textures: Vec::new(),
            vertexes: Vec::new(),
            visibility: &[],
            nodes: Vec::new(),
            texinfo: Vec::new(),
            faces: Vec::new(),
            lighting: &[],
            clipnodes: Vec::new(),
            leafs: Vec::new(),
            marksurfaces: Vec::new(),
            edges: Vec::new(),
            surfedges: Vec::new(),
            models: vec![Model {
                mins: [0.0; 3],
                maxs: [0.0; 3],
                origin: [0.0; 3],
                headnode: [BSP_CONTENTS_EMPTY; BSP_HEADNODE_SLOTS],
                visleafs: 0,
                firstface: 0,
                numfaces: 0,
                radius: 0.0,
            }],
        }
    }

    /// Loads a BSP held in memory, id's `Mod_LoadBrushModel`.
    ///
    /// Implements BSP-1 to BSP-17 and BSP-20: checks the version, then loads the lumps in id's
    /// order (BSP-1.5), each with id's checks and the bounds and index checks the spec adds.
    /// `loader` picks WinQuake's, GLQuake's or the FitzQuake lineage's rules where they differ:
    /// the limit on face extents (BSP-9.4, BSP-9.17, BSP-20.10), whether faces in leaves that
    /// are not empty get [`SURF_UNDERWATER`] (BSP-12.6), and the rest of BSP-20.
    ///
    /// # Errors
    ///
    /// The first [`BspError`] in load order.
    pub fn read(bytes: &'a [u8], loader: BspLoader) -> Result<Self, BspError> {
        Self::read_with_wads(bytes, loader, &[])
    }

    /// [`Bsp::read`], with the external textures of the FitzQuake lineage's loader read from
    /// `wads`, the WADs the world's `wad` key names in its order ([`wads::wad_key`],
    /// [`wads::wad_files`]): a texture whose first offset is 0 is looked for in the last of
    /// them first, and when one has it, its pixels, palette, name and size are that WAD's
    /// (WAD3-4.3); otherwise the BSP's own (BSP-22.5). `BspLoader::WinQuake` and
    /// `BspLoader::GlQuake` read no WAD.
    ///
    /// # Errors
    ///
    /// As [`Bsp::read`].
    pub fn read_with_wads(
        bytes: &'a [u8],
        loader: BspLoader,
        wads: &[qs_wad::MapWad<'a>],
    ) -> Result<Self, BspError> {
        Self::read_format(bytes, loader, BspFormat::Quake, wads)
    }

    /// [`Bsp::read_with_wads`] for a map of `format`: Hexen II's models are 80 bytes with 8
    /// head nodes (H2-10.1).
    ///
    /// # Errors
    ///
    /// As [`Bsp::read`], the model lump's size checked against `format`'s models.
    pub fn read_format(
        bytes: &'a [u8],
        loader: BspLoader,
        format: BspFormat,
        wads: &[qs_wad::MapWad<'a>],
    ) -> Result<Self, BspError> {
        let header = bytes.get(..BSP_HEADER_SIZE).ok_or(BspError::TooShort)?;
        let version = match i32_at(header, 0) {
            BSP_VERSION => BspVersion::Bsp29,
            BSP_2PSB_VERSION => BspVersion::Bsp2Psb,
            BSP_BSP2_VERSION => BspVersion::Bsp2,
            BSP_VALVE_VERSION if loader.fitz() => BspVersion::Valve,
            BSP_QUAKE64_VERSION if loader.fitz() => BspVersion::Quake64,
            version => return Err(BspError::WrongVersion { version }),
        };
        let mut lumps = [Lump::default(); BSP_HEADER_LUMPS];
        for (id, lump) in LumpId::ALL.into_iter().zip(lumps.iter_mut()) {
            let at = id
                .index()
                .saturating_mul(LUMP_ENTRY)
                .saturating_add(LUMP_DIRECTORY);
            *lump = Lump {
                fileofs: i32_at(header, at),
                filelen: i32_at(header, at.saturating_add(LUMP_FILELEN)),
            };
            let fits = usize::try_from(lump.fileofs)
                .ok()
                .zip(usize::try_from(lump.filelen).ok())
                .and_then(|(start, len)| start.checked_add(len))
                .is_some_and(|end| end <= bytes.len());
            if !fits {
                return Err(BspError::LumpOutOfBounds { lump: id });
            }
        }
        let reader = Reader {
            bytes,
            lumps,
            version,
        };
        let mut bsp = Self {
            version,
            format,
            lumps,
            bytes,
            entity_lump: &[],
            planes: Vec::new(),
            textures: Vec::new(),
            vertexes: Vec::new(),
            visibility: &[],
            nodes: Vec::new(),
            texinfo: Vec::new(),
            faces: Vec::new(),
            lighting: &[],
            clipnodes: Vec::new(),
            leafs: Vec::new(),
            marksurfaces: Vec::new(),
            edges: Vec::new(),
            surfedges: Vec::new(),
            models: Vec::new(),
        };
        bsp.mod_load_vertexes(&reader)?;
        bsp.mod_load_edges(&reader)?;
        bsp.mod_load_surfedges(&reader)?;
        bsp.mod_load_textures(&reader, loader, wads)?;
        bsp.lighting = reader.lump(LumpId::Lighting);
        bsp.mod_load_planes(&reader)?;
        bsp.mod_load_texinfo(&reader, loader)?;
        bsp.mod_load_faces(&reader, loader)?;
        bsp.mod_load_marksurfaces(&reader)?;
        bsp.visibility = reader.lump(LumpId::Visibility);
        bsp.mod_load_leafs(&reader, reader.lump(LumpId::Leafs), loader)?;
        bsp.mod_load_nodes(&reader, loader)?;
        bsp.mod_load_clipnodes(&reader, loader)?;
        bsp.entity_lump = reader.lump(LumpId::Entities);
        bsp.mod_load_submodels(&reader, format)?;
        Ok(bsp)
    }

    /// The map with `vis`'s visibility and leaves in place of its own, as QuakeSpasm's
    /// `Mod_LoadBrushModel` takes an external `.vis` file's: the leaves read as
    /// `Mod_ProcessLeafs_S` reads them, then the nodes again, which name them. `loader` is the
    /// one the map was read with.
    ///
    /// # Errors
    ///
    /// As [`Bsp::read`] for the leaves and the nodes: `Mod_ProcessLeafs_S`'s `Sys_Error` for a
    /// leaf lump of the wrong size and `Host_Error` for too many leaves.
    ///
    /// Implements BSP-26.5.
    pub fn with_external_vis(
        mut self,
        vis: ExternalVis<'a>,
        loader: BspLoader,
    ) -> Result<Self, BspError> {
        let reader = Reader {
            bytes: self.bytes,
            lumps: self.lumps,
            version: self.version,
        };
        self.visibility = vis.visibility;
        self.mod_load_leafs(&reader, vis.leafs, loader)?;
        self.mod_load_nodes(&reader, loader)?;
        Ok(self)
    }

    /// id's `Mod_LoadVertexes` (BSP-5.1).
    fn mod_load_vertexes(&mut self, reader: &Reader<'a>) -> Result<(), BspError> {
        self.vertexes = reader
            .elements(LumpId::Vertexes, BSP_VERTEX_SIZE)?
            .map(|chunk| vec3_at(chunk, 0))
            .collect();
        Ok(())
    }

    /// id's `Mod_LoadEdges` (BSP-14.1, BSP-17.3).
    fn mod_load_edges(&mut self, reader: &Reader<'a>) -> Result<(), BspError> {
        self.edges = if reader.bsp2() {
            reader
                .elements(LumpId::Edges, BSP_BSP2_EDGE_SIZE)?
                .map(|chunk| [u32_at(chunk, 0), u32_at(chunk, 4)])
                .collect()
        } else {
            reader
                .elements(LumpId::Edges, BSP_EDGE_SIZE)?
                .map(|chunk| [u32::from(u16_at(chunk, 0)), u32::from(u16_at(chunk, 2))])
                .collect()
        };
        Ok(())
    }

    /// id's `Mod_LoadSurfedges` (BSP-14.2).
    fn mod_load_surfedges(&mut self, reader: &Reader<'a>) -> Result<(), BspError> {
        self.surfedges = reader
            .elements(LumpId::Surfedges, BSP_SURFEDGE_SIZE)?
            .map(|chunk| i32_at(chunk, 0))
            .collect();
        Ok(())
    }

    /// id's `Mod_LoadTextures`: the slots, then the animations (BSP-4, BSP-20.3 to BSP-20.6).
    fn mod_load_textures(
        &mut self,
        reader: &Reader<'a>,
        loader: BspLoader,
        wads: &[qs_wad::MapWad<'a>],
    ) -> Result<(), BspError> {
        let lump = reader.lump(LumpId::Textures);
        if lump.is_empty() {
            return Ok(());
        }
        let count = usize::try_from(i32_at(lump, 0))
            .ok()
            .filter(|_| lump.len() >= 4)
            .ok_or(BspError::BadTexturesLump)?;
        let table_end = count
            .checked_mul(4)
            .and_then(|size| size.checked_add(4))
            .filter(|&end| end <= lump.len())
            .ok_or(BspError::BadTexturesLump)?;
        let table = lump.get(4..table_end).unwrap_or_default();
        let mut textures = Vec::with_capacity(count);
        for (index, slot) in table.as_chunks::<4>().0.iter().enumerate() {
            let offset = i32::from_le_bytes(*slot);
            if offset == -1 {
                textures.push(None);
                continue;
            }
            let source = TextureSource {
                loader,
                version: reader.version,
                wads,
                tail: reader.lump_to_end(LumpId::Textures),
            };
            textures.push(load_texture(lump, offset, index, source)?);
        }
        sequence_animations(&mut textures, reader.version)?;
        self.textures = textures;
        Ok(())
    }

    /// id's `Mod_LoadPlanes` (BSP-3).
    fn mod_load_planes(&mut self, reader: &Reader<'a>) -> Result<(), BspError> {
        self.planes = reader
            .elements(LumpId::Planes, BSP_PLANE_SIZE)?
            .map(|chunk| {
                let normal = vec3_at(chunk, 0);
                let mut signbits = 0_u8;
                for (bit, value) in normal.iter().enumerate() {
                    if *value < 0.0 {
                        signbits |= 1_u8
                            .checked_shl(u32::try_from(bit).unwrap_or(0))
                            .unwrap_or(0);
                    }
                }
                Plane {
                    normal,
                    dist: f32_at(chunk, 12),
                    plane_type: i32_at(chunk, 16),
                    signbits,
                }
            })
            .collect();
        Ok(())
    }

    /// id's `Mod_LoadTexinfo` (BSP-8, BSP-20.7).
    fn mod_load_texinfo(&mut self, reader: &Reader<'a>, loader: BspLoader) -> Result<(), BspError> {
        let mut texinfo = Vec::new();
        for chunk in reader.elements(LumpId::Texinfo, BSP_TEXINFO_SIZE)? {
            let mut vecs = [[0.0_f32; 4]; 2];
            for (row, axis) in vecs.iter_mut().enumerate() {
                for (column, value) in axis.iter_mut().enumerate() {
                    *value = f32_at(
                        chunk,
                        row.saturating_mul(16)
                            .saturating_add(column.saturating_mul(4)),
                    );
                }
            }
            let [s, t] = vecs;
            let mean = (length(s) + length(t)) / 2.0;
            let mipadjust = if f64::from(mean) < 0.32 {
                4
            } else if f64::from(mean) < 0.49 {
                3
            } else if f64::from(mean) < 0.99 {
                2
            } else {
                1
            };
            let miptex = i32_at(chunk, 32);
            let mut flags = i32_at(chunk, 36);
            let mut texture = None;
            if loader.fitz() {
                // BSP-20.7: slot `nummiptex` is QuakeSpasm's checkerboard for lit faces, and
                // a slot past it, or an empty one, is missing.
                let slots = self.textures.len();
                let slot = usize::try_from(miptex).map_err(|_| BspError::BadMiptex)?;
                match self.textures.get(slot) {
                    Some(Some(_)) => texture = Some(slot),
                    Some(None) => flags |= BSP_TEX_MISSING,
                    None if slot == slots => {}
                    None => flags |= BSP_TEX_MISSING,
                }
            } else if reader.lump(LumpId::Textures).is_empty() {
                flags = 0;
            } else {
                let slot = usize::try_from(miptex)
                    .ok()
                    .filter(|&slot| slot < self.textures.len())
                    .ok_or(BspError::BadMiptex)?;
                if self.textures.get(slot).is_some_and(Option::is_some) {
                    texture = Some(slot);
                } else {
                    flags = 0;
                }
            }
            texinfo.push(Texinfo {
                vecs,
                miptex,
                texture,
                flags,
                mipadjust,
            });
        }
        self.texinfo = texinfo;
        Ok(())
    }

    /// id's `Mod_LoadFaces` with `CalcSurfaceExtents` (BSP-9, BSP-10, BSP-14).
    fn mod_load_faces(&mut self, reader: &Reader<'a>, loader: BspLoader) -> Result<(), BspError> {
        let size = if reader.bsp2() {
            BSP_BSP2_FACE_SIZE
        } else {
            BSP_FACE_SIZE
        };
        let mut faces = Vec::new();
        for (element, chunk) in reader.elements(LumpId::Faces, size)?.enumerate() {
            let (planenum, side, firstedge, numedges, texinfo, styles_at) = if reader.bsp2() {
                (
                    i64::from(i32_at(chunk, 0)),
                    i32_at(chunk, 4),
                    i64::from(i32_at(chunk, 8)),
                    i64::from(i32_at(chunk, 12)),
                    i64::from(i32_at(chunk, 16)),
                    20,
                )
            } else {
                (
                    i64::from(i16_at(chunk, 0)),
                    i32::from(i16_at(chunk, 2)),
                    i64::from(i32_at(chunk, 4)),
                    i64::from(i16_at(chunk, 8)),
                    i64::from(i16_at(chunk, 10)),
                    12,
                )
            };
            let planenum = index(planenum, self.planes.len(), LumpId::Faces, element)?;
            let texinfo = index(texinfo, self.texinfo.len(), LumpId::Faces, element)?;
            let (firstedge, numedges) = range(
                firstedge,
                numedges,
                self.surfedges.len(),
                LumpId::Faces,
                element,
            )?;
            let styles = read_array(chunk, styles_at).unwrap_or_default();
            let lightofs = i32_at(chunk, styles_at.saturating_add(4));
            let (texturemins, extents) =
                self.calc_surface_extents(texinfo, (firstedge, numedges), element, loader)?;
            let mut face = Face {
                planenum,
                side,
                firstedge,
                numedges,
                texinfo,
                styles,
                lightofs,
                texturemins,
                extents,
                flags: if side == 0 { 0 } else { SURF_PLANEBACK },
                lightmap_size: lightmap_size(extents),
            };
            self.check_light(&face, element)?;
            let info = self.texinfo.get(texinfo);
            let name = info
                .and_then(|info| info.texture)
                .and_then(|slot| self.textures.get(slot))
                .and_then(Option::as_ref)
                .map_or_default(|texture| texture.name.as_slice());
            if loader.fitz() {
                // BSP-25.6: the flags see Quake 64's halved `lofs`.
                let lofs = self.version.lofs(lightofs);
                face.flags |= fitz_face_flags(name, info.map_or(0, |info| info.flags), lofs);
            } else if name.starts_with(b"sky") {
                face.flags |= SURF_DRAWSKY | SURF_DRAWTILED;
            } else if name.starts_with(b"*") {
                face.flags |= SURF_DRAWTURB | SURF_DRAWTILED;
                face.extents = [16384; 2];
                face.texturemins = [-8192; 2];
            }
            faces.push(face);
        }
        self.faces = faces;
        Ok(())
    }

    /// The face's vertex for surfedge `edge`: an edge's `v[0]`, or a negated edge's `v[1]`
    /// (BSP-14.2, BSP-14.3).
    fn surfedge_vertex(&self, edge: usize, element: usize) -> Result<[f32; 3], BspError> {
        let bad = BspError::BadIndex {
            lump: LumpId::Faces,
            element,
        };
        let surfedge = *self.surfedges.get(edge).ok_or_else(|| bad.clone())?;
        let (edge, end) = if surfedge >= 0 {
            (surfedge, 0)
        } else {
            (surfedge.checked_neg().ok_or_else(|| bad.clone())?, 1)
        };
        let edge = self
            .edges
            .get(usize::try_from(edge).map_err(|_| bad.clone())?)
            .ok_or_else(|| bad.clone())?;
        let vertex = edge.get(end).copied().ok_or_else(|| bad.clone())?;
        self.vertexes
            .get(usize::try_from(vertex).map_err(|_| bad.clone())?)
            .copied()
            .ok_or(bad)
    }

    /// The vertices of face `face`, in order (BSP-9.2, BSP-14.2).
    #[must_use]
    pub fn face_vertices(&self, face: &Face) -> Vec<[f32; 3]> {
        (face.firstedge..face.firstedge.saturating_add(face.numedges))
            .filter_map(|edge| self.surfedge_vertex(edge, 0).ok())
            .collect()
    }

    /// id's `CalcSurfaceExtents` as WinQuake's and GLQuake's x86 builds run it (BSP-9.4,
    /// BSP-9.7, BSP-9.10 to BSP-9.14, BSP-9.17), or QuakeSpasm's as its x86-64 build runs it
    /// (BSP-20.8 to BSP-20.10): the `texturemins` and `extents` of face `element`, whose
    /// `texinfo` and surfedges `firstedge..firstedge + numedges` are given.
    fn calc_surface_extents(
        &self,
        texinfo: usize,
        (firstedge, numedges): (usize, usize),
        element: usize,
        loader: BspLoader,
    ) -> Result<([i16; 2], [i16; 2]), BspError> {
        let texinfo = self
            .texinfo
            .get(texinfo)
            .copied()
            .ok_or(BspError::BadIndex {
                lump: LumpId::Faces,
                element,
            })?;
        let mut vertices = Vec::with_capacity(numedges);
        for edge in firstedge..firstedge.saturating_add(numedges) {
            vertices.push(self.surfedge_vertex(edge, element)?);
        }
        let (texturemins, extents) = loader.surface_extents(texinfo.vecs, &vertices);
        let special = texinfo.flags & BSP_TEX_SPECIAL != 0;
        if !special
            && extents
                .iter()
                .any(|&extent| i32::from(extent) > loader.max_surface_extent())
        {
            return Err(BspError::BadSurfaceExtents);
        }
        Ok((texturemins, extents))
    }

    /// Checks that a face's light samples lie in the lighting lump (BSP-10.2).
    fn check_light(&self, face: &Face, element: usize) -> Result<(), BspError> {
        if self.version.lofs(face.lightofs) == -1 {
            return Ok(());
        }
        let bad = BspError::BadIndex {
            lump: LumpId::Faces,
            element,
        };
        let start = self
            .version
            .lump_start(face.lightofs)
            .ok_or_else(|| bad.clone())?;
        let [width, height] = face.lightmap_size;
        let size = width
            .checked_mul(height)
            .and_then(|size| size.checked_mul(face.style_count()))
            .and_then(|size| size.checked_mul(self.version.sample_bytes()))
            .ok_or_else(|| bad.clone())?;
        if start
            .checked_add(size)
            .is_none_or(|end| end > self.lighting.len())
        {
            return Err(bad);
        }
        Ok(())
    }

    /// The light samples of `face`: `smax * tmax` for each style, or `None` when it has
    /// none (BSP-9.6, BSP-9.7, BSP-10.1); empty for a face with a negative stored extent
    /// (BSP-9.16). In a Half-Life BSP each sample is three bytes, red, green and blue, and
    /// `lightofs` counts bytes (BSP-22.3); in a Quake 64 BSP two, from twice the halved
    /// `lightofs` (BSP-25.6).
    #[must_use]
    pub fn face_samples(&self, face: &Face) -> Option<&'a [u8]> {
        let start = self.version.lump_start(face.lightofs)?;
        let [width, height] = face.lightmap_size;
        let size = width
            .checked_mul(height)?
            .checked_mul(face.style_count())?
            .checked_mul(self.version.sample_bytes())?;
        self.lighting.get(start..start.checked_add(size)?)
    }

    /// QuakeSpasm's `loadmodel->lightdata`: the `.lit`'s samples when one is used (BSP-18.8),
    /// else [`BspVersion::lightdata`] of the lighting lump; a face's samples start at
    /// [`BspVersion::lightdata_start`].
    #[must_use]
    pub fn light_data(&self, lit: Option<&Lit<'_>>) -> Vec<u8> {
        lit.map_or_else(
            || self.version.lightdata(self.lighting),
            |lit| lit.rgb.to_vec(),
        )
    }

    /// id's `Mod_LoadMarksurfaces` (BSP-13, BSP-17.3).
    fn mod_load_marksurfaces(&mut self, reader: &Reader<'a>) -> Result<(), BspError> {
        let values: Vec<u32> = if reader.bsp2() {
            reader
                .elements(LumpId::Marksurfaces, BSP_BSP2_MARKSURFACE_SIZE)?
                .map(|chunk| u32_at(chunk, 0))
                .collect()
        } else {
            reader
                .elements(LumpId::Marksurfaces, 2)?
                .map(|chunk| u32::from(u16_at(chunk, 0)))
                .collect()
        };
        let mut marksurfaces = Vec::with_capacity(values.len());
        for value in values {
            let face = usize::try_from(value)
                .ok()
                .filter(|&face| face < self.faces.len())
                .ok_or(BspError::BadMarksurface)?;
            marksurfaces.push(face);
        }
        self.marksurfaces = marksurfaces;
        Ok(())
    }

    /// id's `Mod_LoadLeafs` (BSP-12, BSP-17.4), GLQuake's flag on the faces of a leaf that is
    /// not empty (BSP-12.6), and the FitzQuake lineage's limit on leaves (BSP-20.13).
    /// `lump` is the leaf lump: the BSP's, or an external `.vis` file's (BSP-26.5).
    fn mod_load_leafs(
        &mut self,
        reader: &Reader<'a>,
        lump: &[u8],
        loader: BspLoader,
    ) -> Result<(), BspError> {
        let size = match reader.version {
            BspVersion::Bsp29 | BspVersion::Valve | BspVersion::Quake64 => BSP_LEAF_SIZE,
            BspVersion::Bsp2Psb => BSP_2PSB_LEAF_SIZE,
            BspVersion::Bsp2 => BSP_BSP2_LEAF_SIZE,
        };
        let chunks = Reader::chunks(lump, LumpId::Leafs, size)?;
        let count = chunks.len();
        if loader.fitz() && !reader.bsp2() && count > BSP_FITZ_MAX_LEAFS {
            return Err(BspError::TooManyLeafs { count });
        }
        let mut leafs = Vec::with_capacity(count);
        for (element, chunk) in chunks.enumerate() {
            let (mins, maxs, marks_at) = match reader.version {
                BspVersion::Bsp29
                | BspVersion::Valve
                | BspVersion::Quake64
                | BspVersion::Bsp2Psb => (short3_at(chunk, 8), short3_at(chunk, 14), 20),
                BspVersion::Bsp2 => (vec3_at(chunk, 8), vec3_at(chunk, 20), 32),
            };
            let (first, count, ambient_at) = if reader.bsp2() {
                (
                    i64::from(u32_at(chunk, marks_at)),
                    i64::from(u32_at(chunk, marks_at.saturating_add(4))),
                    marks_at.saturating_add(8),
                )
            } else {
                (
                    i64::from(u16_at(chunk, marks_at)),
                    i64::from(u16_at(chunk, marks_at.saturating_add(2))),
                    marks_at.saturating_add(4),
                )
            };
            let (firstmarksurface, nummarksurfaces) = range(
                first,
                count,
                self.marksurfaces.len(),
                LumpId::Leafs,
                element,
            )?;
            let visofs = i32_at(chunk, 4);
            // BSP-6.6: leaf 0's offset is never read, and 0 into an empty lump is no set.
            let unread = element == 0 || (visofs == 0 && self.visibility.is_empty());
            if visofs != -1 && !unread {
                index(
                    i64::from(visofs),
                    self.visibility.len(),
                    LumpId::Leafs,
                    element,
                )?;
            }
            let contents = i32_at(chunk, 0);
            if loader == BspLoader::GlQuake && contents != BSP_CONTENTS_EMPTY {
                let marks = self
                    .marksurfaces
                    .iter()
                    .skip(firstmarksurface)
                    .take(nummarksurfaces);
                for &face in marks {
                    if let Some(face) = self.faces.get_mut(face) {
                        face.flags |= SURF_UNDERWATER;
                    }
                }
            }
            leafs.push(Leaf {
                contents,
                visofs,
                mins,
                maxs,
                firstmarksurface,
                nummarksurfaces,
                ambient_level: read_array(chunk, ambient_at).unwrap_or_default(),
            });
        }
        self.leafs = leafs;
        Ok(())
    }

    /// Fails when a child of node `node` is a leaf whose contents is 0 or more, which id's
    /// `Mod_SetParent` and `Mod_MakeHull0`, and QuakeSpasm's, take for a node (BSP-12.7,
    /// BSP-20.19).
    fn check_leaf_children(&self, children: [i32; 2], node: usize) -> Result<(), BspError> {
        for child in children {
            let Some(leaf) = leaf_of(child) else {
                continue;
            };
            if let Some(found) = self.leafs.get(leaf)
                && found.contents >= 0
            {
                return Err(BspError::LeafContents {
                    node,
                    leaf,
                    contents: found.contents,
                });
            }
        }
        Ok(())
    }

    /// id's `Mod_LoadNodes` (BSP-7, BSP-17.4), with the FitzQuake lineage's reading of the
    /// children (BSP-20.15, BSP-20.16), and no child a leaf whose contents is 0 or more
    /// (BSP-12.7, BSP-20.19).
    fn mod_load_nodes(&mut self, reader: &Reader<'a>, loader: BspLoader) -> Result<(), BspError> {
        let size = match reader.version {
            BspVersion::Bsp29 | BspVersion::Valve | BspVersion::Quake64 => BSP_NODE_SIZE,
            BspVersion::Bsp2Psb => BSP_2PSB_NODE_SIZE,
            BspVersion::Bsp2 => BSP_BSP2_NODE_SIZE,
        };
        let chunks = reader.elements(LumpId::Nodes, size)?;
        let count = chunks.len();
        let mut nodes = Vec::with_capacity(count);
        for (element, chunk) in chunks.enumerate() {
            let (children, mins, maxs, faces_at) = match reader.version {
                BspVersion::Bsp29 | BspVersion::Valve | BspVersion::Quake64 => (
                    [i32::from(i16_at(chunk, 4)), i32::from(i16_at(chunk, 6))],
                    short3_at(chunk, 8),
                    short3_at(chunk, 14),
                    20,
                ),
                BspVersion::Bsp2Psb => (
                    [i32_at(chunk, 4), i32_at(chunk, 8)],
                    short3_at(chunk, 12),
                    short3_at(chunk, 18),
                    24,
                ),
                BspVersion::Bsp2 => (
                    [i32_at(chunk, 4), i32_at(chunk, 8)],
                    vec3_at(chunk, 12),
                    vec3_at(chunk, 24),
                    36,
                ),
            };
            let (first, numfaces) = if reader.bsp2() {
                (
                    i64::from(u32_at(chunk, faces_at)),
                    i64::from(u32_at(chunk, faces_at.saturating_add(4))),
                )
            } else {
                (
                    i64::from(u16_at(chunk, faces_at)),
                    i64::from(u16_at(chunk, faces_at.saturating_add(2))),
                )
            };
            let planenum = index(
                i64::from(i32_at(chunk, 0)),
                self.planes.len(),
                LumpId::Nodes,
                element,
            )?;
            let (firstface, numfaces) =
                range(first, numfaces, self.faces.len(), LumpId::Nodes, element)?;
            let children = if loader.fitz() {
                children
                    .map(|child| fitz_node_child(child, reader.version, count, self.leafs.len()))
            } else {
                children
            };
            if !children
                .iter()
                .all(|&child| child_ok(child, count, Some(self.leafs.len())))
            {
                return Err(BspError::BadIndex {
                    lump: LumpId::Nodes,
                    element,
                });
            }
            self.check_leaf_children(children, element)?;
            nodes.push(Node {
                planenum,
                children,
                mins,
                maxs,
                firstface,
                numfaces,
            });
        }
        if nodes.is_empty() {
            return Err(BspError::NoNodes);
        }
        self.nodes = nodes;
        Ok(())
    }

    /// id's `Mod_LoadClipnodes` (BSP-11, BSP-17.3), with the FitzQuake lineage's reading of a
    /// BSP29 clipnode's children (BSP-20.17).
    fn mod_load_clipnodes(
        &mut self,
        reader: &Reader<'a>,
        loader: BspLoader,
    ) -> Result<(), BspError> {
        let size = if reader.bsp2() {
            BSP_BSP2_CLIPNODE_SIZE
        } else {
            BSP_CLIPNODE_SIZE
        };
        let chunks = reader.elements(LumpId::Clipnodes, size)?;
        let count = chunks.len();
        let mut clipnodes = Vec::with_capacity(count);
        for (element, chunk) in chunks.enumerate() {
            let children = if reader.bsp2() {
                [i32_at(chunk, 4), i32_at(chunk, 8)]
            } else if loader.fitz() {
                [4, 6].map(|at| fitz_clipnode_child(i32::from(i16_at(chunk, at)), count))
            } else {
                [i32::from(i16_at(chunk, 4)), i32::from(i16_at(chunk, 6))]
            };
            let planenum = i32_at(chunk, 0);
            index(
                i64::from(planenum),
                self.planes.len(),
                LumpId::Clipnodes,
                element,
            )?;
            if !children.iter().all(|&child| child_ok(child, count, None)) {
                return Err(BspError::BadIndex {
                    lump: LumpId::Clipnodes,
                    element,
                });
            }
            clipnodes.push(ClipNode { planenum, children });
        }
        self.clipnodes = clipnodes;
        Ok(())
    }

    /// id's `Mod_LoadSubmodels` with `RadiusFromBounds` (BSP-15), for models of `format`
    /// (H2-10.1).
    fn mod_load_submodels(
        &mut self,
        reader: &Reader<'a>,
        format: BspFormat,
    ) -> Result<(), BspError> {
        let mut models = Vec::new();
        let counts = MODEL_HEADNODE_OFFSET.saturating_add(format.hulls().saturating_mul(MODEL_INT));
        let at_count = |n: usize| counts.saturating_add(n.saturating_mul(MODEL_INT));
        for (element, chunk) in reader
            .elements(LumpId::Models, format.model_size())?
            .enumerate()
        {
            let mins = vec3_at(chunk, 0).map(|value| value - 1.0);
            let maxs = vec3_at(chunk, 12).map(|value| value + 1.0);
            let mut headnode = [0; BSP_HEADNODE_SLOTS];
            for (hull, head) in headnode.iter_mut().take(format.hulls()).enumerate() {
                *head = i32_at(
                    chunk,
                    MODEL_HEADNODE_OFFSET.saturating_add(hull.saturating_mul(MODEL_INT)),
                );
            }
            let (firstface, numfaces) = range(
                i64::from(i32_at(chunk, at_count(1))),
                i64::from(i32_at(chunk, at_count(2))),
                self.faces.len(),
                LumpId::Models,
                element,
            )?;
            // Only the hulls the server collides with must name a node: Quake's hull 3 is not
            // used (BSP-11.3), nor Hexen II's 6 and 7, which have no size (H2-10.2).
            let heads_ok = headnode
                .iter()
                .take(format.checked_hulls())
                .enumerate()
                .all(|(hull, &head)| match hull {
                    0 => child_ok(head, self.nodes.len(), None),
                    _ => child_ok(head, self.clipnodes.len(), None),
                });
            if !heads_ok {
                return Err(BspError::BadIndex {
                    lump: LumpId::Models,
                    element,
                });
            }
            let mut corner = [0.0_f32; 3];
            for ((value, min), max) in corner.iter_mut().zip(mins).zip(maxs) {
                *value = if min.abs() > max.abs() {
                    min.abs()
                } else {
                    max.abs()
                };
            }
            models.push(Model {
                mins,
                maxs,
                origin: vec3_at(chunk, 24),
                headnode,
                visleafs: i32_at(chunk, at_count(0)),
                firstface,
                numfaces,
                radius: length(corner),
            });
        }
        if models.is_empty() {
            return Err(BspError::NoModels);
        }
        self.models = models;
        Ok(())
    }

    /// The entity text: the lump up to its first NUL, or all of it (BSP-2.2).
    #[must_use]
    pub fn entities(&self) -> &'a [u8] {
        let end = self
            .entity_lump
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(self.entity_lump.len());
        self.entity_lump.get(..end).unwrap_or_default()
    }

    /// The bytes of a visibility row: `(visleafs + 7) >> 3` for model 0's `visleafs`
    /// (BSP-6.2), at most [`BSP_MAX_VIS_ROW`], and 0 for a negative `visleafs` (BSP-6.7).
    #[must_use]
    pub fn vis_row_size(&self) -> usize {
        let visleafs = self.models.first().map_or(0, |model| model.visleafs);
        usize::try_from(visleafs.saturating_add(7) >> 3).unwrap_or(0)
    }

    /// The leaf the point `p` is in, id's `Mod_PointInLeaf` over the world's nodes: the walk
    /// goes to a node's front child when `p` is strictly in front of its plane, else to its
    /// back child (BSP-21.1). `None` for a BSP with no nodes, where id stops the engine, and
    /// for a tree that reaches no leaf (BSP-21.2).
    ///
    /// Implements BSP-21.
    #[must_use]
    pub fn point_in_leaf(&self, p: [f32; 3]) -> Option<usize> {
        let mut node = self.nodes.first()?;
        for _ in 0..self.nodes.len() {
            let plane = self.planes.get(node.planenum)?;
            let [a, b, c] = plane.normal;
            let d = p[0] * a + p[1] * b + p[2] * c - plane.dist;
            let child = if d > 0.0 {
                node.children[0]
            } else {
                node.children[1]
            };
            match usize::try_from(child) {
                Ok(next) => node = self.nodes.get(next)?,
                Err(_) => return leaf_of(child),
            }
        }
        None
    }

    /// The leaves `leaf` sees, id's `Mod_LeafPVS` and `Mod_DecompressVis`: bit `k` is leaf
    /// `k + 1` (BSP-6.2 to BSP-6.5).
    ///
    /// The row is [`Bsp::vis_row_size`] bytes, sized by model 0's `visleafs` alone, as id's and
    /// QuakeSpasm's are, so a small file can make it as wide as [`BSP_MAX_VIS_ROW`]; that is
    /// the bound on what one call allocates (BSP-6.7).
    ///
    /// # Errors
    ///
    /// [`BspError::VisTruncated`] when its set runs past the lump, and
    /// [`BspError::BadIndex`] for a leaf that does not exist.
    pub fn leaf_pvs(&self, leaf: usize) -> Result<Vec<u8>, BspError> {
        let row = self.vis_row_size();
        let found = self.leafs.get(leaf).ok_or(BspError::BadIndex {
            lump: LumpId::Leafs,
            element: leaf,
        })?;
        let Ok(start) = usize::try_from(found.visofs) else {
            return Ok(vec![0xFF; row]);
        };
        if leaf == 0 || self.visibility.is_empty() {
            return Ok(vec![0xFF; row]);
        }
        unpacked_vis(self.visibility, start, row).ok_or(BspError::VisTruncated { leaf })
    }

    /// How many faces a player in `leaf` may see: those of the leaf and of every leaf its PVS
    /// holds (BSP-6.2), each once. It is an upper bound on what `r_speeds` counts there, as the
    /// renderer also culls by the view.
    ///
    /// # Errors
    ///
    /// As [`Bsp::leaf_pvs`].
    pub fn faces_seen(&self, leaf: usize) -> Result<usize, BspError> {
        let pvs = self.leaf_pvs(leaf)?;
        let mut seen = vec![false; self.faces.len()];
        let mut count = 0_usize;
        let leaves = (pvs.iter().enumerate())
            .flat_map(|(at, &byte)| {
                (0..u8::BITS)
                    .filter(move |&bit| byte.checked_shr(bit).is_some_and(|rest| rest & 1 == 1))
                    .map(move |bit| {
                        // Bit `k` of a row is leaf `k + 1`: leaf 0 is the outside.
                        at.saturating_mul(LEAVES_A_BYTE)
                            .saturating_add(usize::try_from(bit).unwrap_or(0))
                            .saturating_add(1)
                    })
            })
            .chain([leaf]);
        for index in leaves {
            let Some(found) = self.leafs.get(index) else {
                continue;
            };
            let marks = (self.marksurfaces.iter())
                .skip(found.firstmarksurface)
                .take(found.nummarksurfaces);
            for &face in marks {
                if let Some(mark) = seen.get_mut(face)
                    && !*mark
                {
                    *mark = true;
                    count = count.saturating_add(1);
                }
            }
        }
        Ok(count)
    }

    /// Hull 0 as clipnodes, id's `Mod_MakeHull0`: each node with its plane, a child node
    /// kept and a child leaf replaced by its contents (BSP-7.5).
    #[must_use]
    pub fn hull0(&self) -> Vec<ClipNode> {
        self.nodes
            .iter()
            .map(|node| ClipNode {
                planenum: i32::try_from(node.planenum).unwrap_or(i32::MAX),
                children: node.children.map(|child| {
                    if child >= 0 {
                        child
                    } else {
                        leaf_of(child)
                            .and_then(|leaf| self.leafs.get(leaf))
                            .map_or(BSP_CONTENTS_SOLID, |leaf| leaf.contents)
                    }
                }),
            })
            .collect()
    }
}

// These read 0 past the end of `bytes`, as the reader always has; `read_array` gives `None`
// where a caller has to know.
fn i32_at(bytes: &[u8], offset: usize) -> i32 {
    read_array(bytes, offset).map_or_default(i32::from_le_bytes)
}

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    read_array(bytes, offset).map_or_default(u32::from_le_bytes)
}

fn i16_at(bytes: &[u8], offset: usize) -> i16 {
    read_array(bytes, offset).map_or_default(i16::from_le_bytes)
}

fn u16_at(bytes: &[u8], offset: usize) -> u16 {
    read_array(bytes, offset).map_or_default(u16::from_le_bytes)
}

fn f32_at(bytes: &[u8], offset: usize) -> f32 {
    read_array(bytes, offset).map_or_default(f32::from_le_bytes)
}

fn vec3_at(bytes: &[u8], offset: usize) -> [f32; 3] {
    [0, 4, 8].map(|step| f32_at(bytes, offset.saturating_add(step)))
}

/// A 16-bit bound as a float, as id's `minmaxs` holds it.
fn short3_at(bytes: &[u8], offset: usize) -> [f32; 3] {
    [0, 2, 4].map(|step| f32::from(i16_at(bytes, offset.saturating_add(step))))
}

/// An index read from a file, which must be in `0..count` (BSP-1.8).
fn index(value: i64, count: usize, lump: LumpId, element: usize) -> Result<usize, BspError> {
    usize::try_from(value)
        .ok()
        .filter(|&value| value < count)
        .ok_or(BspError::BadIndex { lump, element })
}

/// A range `first..first + count` read from a file, which must lie in `0..len` (BSP-1.8).
fn range(
    first: i64,
    count: i64,
    len: usize,
    lump: LumpId,
    element: usize,
) -> Result<(usize, usize), BspError> {
    let bad = BspError::BadIndex { lump, element };
    let first = usize::try_from(first).map_err(|_| bad.clone())?;
    let count = usize::try_from(count).map_err(|_| bad.clone())?;
    if first.checked_add(count).is_none_or(|end| end > len) {
        return Err(bad);
    }
    Ok((first, count))
}

/// The leaf a node's child names: a negative child `c` is leaf `-1 - c` (BSP-7.2); `None`
/// for a child of 0 or more, which is a node.
fn leaf_of(child: i32) -> Option<usize> {
    usize::try_from(child.wrapping_neg().wrapping_sub(1)).ok()
}

/// A child of a node or clipnode: a node when 0 or more, else a leaf or contents
/// (BSP-7.2, BSP-11.1).
fn child_ok(child: i32, nodes: usize, leaves: Option<usize>) -> bool {
    match usize::try_from(child) {
        Ok(node) => node < nodes,
        Err(_) => leaves.is_none_or(|leaves| leaf_of(child).is_some_and(|leaf| leaf < leaves)),
    }
}

/// A node child as QuakeSpasm's `Mod_LoadNodes_S`, `_L1` and `_L2` read the stored `child`
/// of a node in a lump of `nodes` nodes, given `leaves` leaves, written as BSP-7.2 writes it:
/// node `n` as `n` and leaf `l` as `-1 - l`. A leaf that does not exist is leaf 0
/// (BSP-20.15, BSP-20.16).
fn fitz_node_child(child: i32, version: BspVersion, nodes: usize, leaves: usize) -> i32 {
    let leaf = match version {
        BspVersion::Bsp29 | BspVersion::Valve | BspVersion::Quake64 => {
            // `p = (unsigned short)LittleShort(in->children[j])`, then `p = 65535 - p`.
            let stored = u16::from_le_bytes(low_16(child).to_le_bytes());
            if usize::from(stored) < nodes {
                return i32::from(stored);
            }
            Some(usize::from(u16::MAX.wrapping_sub(stored)))
        }
        BspVersion::Bsp2Psb | BspVersion::Bsp2 => {
            let first = if version == BspVersion::Bsp2 { 1 } else { 0 };
            if usize::try_from(child).is_ok_and(|node| node >= first && node < nodes) {
                return child;
            }
            // `p = 0xffffffff - p`, stored back in an int: -1 - p.
            leaf_of(child)
        }
    };
    leaf.filter(|&leaf| leaf < leaves)
        .and_then(|leaf| i32::try_from(leaf).ok())
        .map_or(-1, |leaf| leaf.wrapping_neg().wrapping_sub(1))
}

/// A BSP29 clipnode child as QuakeSpasm's `Mod_LoadClipnodes` reads the stored `child` in a
/// lump of `clipnodes` clipnodes: unsigned, less 65536 when it is not below `clipnodes`
/// (BSP-20.17).
fn fitz_clipnode_child(child: i32, clipnodes: usize) -> i32 {
    let stored = u16::from_le_bytes(low_16(child).to_le_bytes());
    if usize::from(stored) < clipnodes {
        i32::from(stored)
    } else {
        i32::from(stored).wrapping_sub(65536)
    }
}

/// A vertex's texture coordinate on one axis as WinQuake's and GLQuake's x86 builds compute
/// it: each product exact, added in the order `((x * s[0] + z * s[2]) + y * s[1]) + s[3]` at
/// 53-bit precision, then rounded once to single precision (BSP-9.11).
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec BSP-9.11: the sum is rounded to single precision when id's build stores it"
)]
fn x87_texture_coordinate(vertex: [f32; 3], vecs: [f32; 4]) -> f32 {
    let [x, y, z] = vertex.map(f64::from);
    let [s0, s1, s2, offset] = vecs.map(f64::from);
    // A product of two singles has at most 48 significant bits, so a double holds it exactly.
    let sum = x * s0 + z * s2 + y * s1 + offset;
    sum as f32
}

/// Whether the original x86 build replaces `bound` with a coordinate when it compares `lower`
/// with `upper`: unless `lower >= upper`, so an unordered (NaN) comparison replaces it
/// (BSP-9.12).
#[expect(
    clippy::neg_cmp_op_on_partial_ord,
    reason = "spec BSP-9.12: id's build treats an unordered comparison as less"
)]
fn x87_replaces(lower: f32, upper: f32) -> bool {
    !(lower >= upper)
}

/// A vertex's texture coordinate on one axis as QuakeSpasm computes it: every product and sum
/// in double precision, added in C's order `((x * s[0] + y * s[1]) + z * s[2]) + s[3]`, then
/// rounded once to single precision (BSP-20.9).
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec BSP-20.9: QuakeSpasm stores the double sum in a float"
)]
fn double_texture_coordinate(vertex: [f32; 3], vecs: [f32; 4]) -> f32 {
    let [x, y, z] = vertex.map(f64::from);
    let [s0, s1, s2, offset] = vecs.map(f64::from);
    let sum = x * s0 + y * s1 + z * s2 + offset;
    sum as f32
}

/// A `double` converted to `int` as the original x86 build does it: in range it truncates,
/// otherwise it gives the integer indefinite value, `i32::MIN` (BSP-9.13).
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec BSP-9.13: in range the value is already whole, so nothing is lost"
)]
fn x86_double_to_int(value: f64) -> i32 {
    let value = value.trunc();
    if value >= f64::from(i32::MIN) && value <= f64::from(i32::MAX) {
        value as i32
    } else {
        i32::MIN
    }
}

/// The low 16 bits of `value` as a signed value, as C's conversion to `short` keeps them on
/// id's x86 builds (BSP-9.14).
fn low_16(value: i32) -> i16 {
    let [low, high, ..] = value.to_le_bytes();
    i16::from_le_bytes([low, high])
}

/// The lumps of a header and the file they index.
struct Reader<'a> {
    bytes: &'a [u8],
    lumps: [Lump; BSP_HEADER_LUMPS],
    version: BspVersion,
}

impl<'a> Reader<'a> {
    fn lump(&self, id: LumpId) -> &'a [u8] {
        let lump = self.lumps.get(id.index()).copied().unwrap_or_default();
        usize::try_from(lump.fileofs)
            .ok()
            .zip(usize::try_from(lump.filelen).ok())
            .and_then(|(start, len)| self.bytes.get(start..start.checked_add(len)?))
            .unwrap_or_default()
    }

    /// The file from the lump's start to its end, for a read QuakeSpasm lets run past the
    /// lump (BSP-25.2).
    fn lump_to_end(&self, id: LumpId) -> &'a [u8] {
        let lump = self.lumps.get(id.index()).copied().unwrap_or_default();
        usize::try_from(lump.fileofs)
            .ok()
            .and_then(|start| self.bytes.get(start..))
            .unwrap_or_default()
    }

    /// The lump's elements of `size` bytes, failing on a length that is not a multiple
    /// (BSP-1.4).
    fn elements(
        &self,
        id: LumpId,
        size: usize,
    ) -> Result<core::slice::ChunksExact<'a, u8>, BspError> {
        Self::chunks(self.lump(id), id, size)
    }

    /// The elements of `size` bytes `lump`, the lump `id` or one in its place, holds.
    fn chunks(
        lump: &[u8],
        id: LumpId,
        size: usize,
    ) -> Result<core::slice::ChunksExact<'_, u8>, BspError> {
        if size == 0 || lump.len().checked_rem(size) != Some(0) {
            return Err(BspError::FunnyLumpSize { lump: id });
        }
        Ok(lump.chunks_exact(size))
    }

    const fn bsp2(&self) -> bool {
        match self.version {
            BspVersion::Bsp29 | BspVersion::Valve | BspVersion::Quake64 => false,
            BspVersion::Bsp2Psb | BspVersion::Bsp2 => true,
        }
    }
}

/// The row of `row` bytes packed from `start` in the visibility lump `lump`, id's
/// `Mod_DecompressVis` (BSP-6.3); `None` when it runs past the lump (BSP-6.5).
#[must_use]
pub fn unpacked_vis(lump: &[u8], start: usize, row: usize) -> Option<Vec<u8>> {
    let mut input = lump.get(start..)?.iter();
    let mut out = Vec::new();
    // A do-while in id's code: at least one byte or run is read.
    loop {
        match *input.next()? {
            0 => {
                let count = *input.next()?;
                out.extend(core::iter::repeat_n(0, usize::from(count)));
            }
            byte => out.push(byte),
        }
        if out.len() >= row {
            break;
        }
    }
    out.truncate(row);
    Some(out)
}

/// The name of brush model `n` above 0, `*<n>` (BSP-15.3).
#[must_use]
pub fn model_name(n: usize) -> String {
    format!("*{n}")
}

/// The server's precache index of brush model `n`: the world is 1 and `*<n>` is `n + 1`
/// (BSP-15.3).
#[must_use]
pub const fn model_precache_index(n: usize) -> usize {
    n.saturating_add(1)
}

/// The hull a `SOLID_BSP` model is collided with for another entity of x size `size`,
/// id's `SV_HullForEntity`: 0 under 3, 1 up to 32, otherwise 2 (BSP-11.3).
#[must_use]
pub fn hull_for_size(size: f32) -> usize {
    if size < 3.0 {
        0
    } else if size <= 32.0 {
        1
    } else {
        2
    }
}

/// id's `Length`: the square root of the float sum of squares, through `double`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec BSP-8.6: id's Length stores the double square root in a float"
)]
fn length<const N: usize>(vector: [f32; N]) -> f32 {
    let mut sum = 0.0_f32;
    for value in vector.iter().take(3) {
        sum += value * value;
    }
    f64::from(sum).sqrt() as f32
}

/// Where [`load_texture`] reads a texture from: the loader, the BSP's version, the WADs
/// its external textures come from, and the file from the textures lump on.
#[derive(Clone, Copy)]
struct TextureSource<'w, 'a> {
    loader: BspLoader,
    version: BspVersion,
    wads: &'w [qs_wad::MapWad<'a>],
    tail: &'a [u8],
}

/// Loads the texture at `offset` in the textures lump (BSP-4.3 to BSP-4.5), or leaves its slot
/// empty where the FitzQuake lineage does (BSP-20.3).
fn load_texture<'a>(
    lump: &'a [u8],
    offset: i32,
    index: usize,
    source: TextureSource<'_, 'a>,
) -> Result<Option<Texture<'a>>, BspError> {
    let TextureSource {
        loader,
        version,
        wads,
        tail,
    } = source;
    let bad = BspError::BadTexture { index };
    let start = usize::try_from(offset).map_err(|_| bad.clone())?;
    let header = lump
        .get(start..)
        .and_then(|texture| qs_wad::MipTexHeader::parse(texture).ok())
        .ok_or_else(|| bad.clone())?;
    // The name ends at its first NUL.
    let name_len = header
        .name
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(header.name.len());
    let name = header.name.get(..name_len).unwrap_or_default().to_vec();
    let (width, height, offsets) = (header.width, header.height, header.offsets);
    if loader.fitz() {
        let header = (name, width, height, offsets);
        return fitz_texture((lump, tail), start, header, index, (version, wads));
    }
    if width & TEXTURE_ALIGN_MASK != 0 || height & TEXTURE_ALIGN_MASK != 0 {
        return Err(BspError::NotAligned { name });
    }
    let pixels = width
        .checked_mul(height)
        .and_then(|area| usize::try_from(area).ok())
        .and_then(|area| area.checked_div(BSP_MIP_PIXELS))
        .and_then(|area| area.checked_mul(BSP_MIP_BYTES))
        .ok_or_else(|| bad.clone())?;
    let data_start = start.saturating_add(BSP_MIPTEX_HEADER_SIZE);
    let data = data_start
        .checked_add(pixels)
        .and_then(|end| lump.get(data_start..end))
        .ok_or_else(|| bad.clone())?;
    let texture = Texture {
        sky: name.starts_with(b"sky"),
        name,
        width,
        height,
        offsets,
        pixels: data,
        palette: None,
        animation: None,
        shift: 0,
        levels: MipLevels::Four,
    };
    for level in 0..BSP_MIPLEVELS {
        if texture.mip(level).is_none() {
            return Err(bad);
        }
    }
    Ok(Some(texture))
}

/// QuakeSpasm's `Mod_LoadTextures` for one texture whose header lies at `start`: a texture
/// with no pixels leaves its slot empty, any size loads, and only level 0's
/// `width * height` bytes are kept, cut short at the end of the lump (BSP-20.3 to BSP-20.6);
/// in a Half-Life BSP its palette too, and the `sky` prefix makes no sky (BSP-22.2, BSP-22.4);
/// in a Quake 64 BSP from after its longer header, with its `shift` (BSP-25.2). `tail` is the
/// file from the lump's start on.
fn fitz_texture<'a>(
    (lump, tail): (&'a [u8], &'a [u8]),
    start: usize,
    (name, width, height, offsets): (Vec<u8>, u32, u32, [u32; BSP_MIPLEVELS]),
    index: usize,
    (version, wads): (BspVersion, &[qs_wad::MapWad<'a>]),
) -> Result<Option<Texture<'a>>, BspError> {
    let valve = version == BspVersion::Valve;
    // BSP-20.6, BSP-22.4: the sky prefix in any case, and never in a Half-Life BSP.
    let sky = |name: &[u8]| !valve && fitz_sky(name);
    if width == 0 || height == 0 {
        return Ok(None);
    }
    // BSP-20.4: the size need not be aligned, with a warning; BSP-25.3: none for Quake 64.
    if (width & TEXTURE_ALIGN_MASK != 0 || height & TEXTURE_ALIGN_MASK != 0)
        && version != BspVersion::Quake64
    {
        tracing::warn!(
            "Texture {} ({width} x {height}) is not 16 aligned",
            String::from_utf8_lossy(&name)
        );
    }
    // WAD3-4.3: an external texture comes from the first WAD, last named first, whose
    // directory has its name (`W_GetLumpinfoList`), before the BSP's copy is measured; when
    // that entry is no texture QuakeSpasm uses the BSP's (`Missing texture %s in WAD, using
    // BSP.`), with no other WAD tried.
    if offsets.first() == Some(&0)
        && let Some(found) = wads
            .iter()
            .rev()
            .find(|wad| wad.find(&name).is_some())
            .and_then(|wad| wad.texture(&name))
    {
        return Ok(Some(Texture {
            sky: sky(&found.name),
            name: found.name,
            width: found.width,
            height: found.height,
            offsets,
            pixels: found.pixels,
            palette: found.palette,
            animation: None,
            // BSP-25.2: `Mod_LoadWadTexture`'s `tx->shift = 0;`.
            shift: 0,
            levels: MipLevels::First,
        }));
    }
    // BSP-20.5: `pixels = mt->width*mt->height` multiplies as unsigned; a product that
    // does not fit an int would make QuakeSpasm copy a negative count.
    let pixels = usize::try_from(width.wrapping_mul(height))
        .ok()
        .filter(|&pixels| i32::try_from(pixels).is_ok())
        .ok_or(BspError::BadTexture { index })?;
    let data_start = start.saturating_add(BSP_MIPTEX_HEADER_SIZE);
    let available = lump.len().saturating_sub(data_start);
    let count = pixels.min(available);
    if version == BspVersion::Quake64 {
        // BSP-25.2: `memcpy ( tx+1, mt64+1, pixels);` from after the 44-byte header, with
        // `pixels` cut where the 40-byte header's pixels meet the end of the lump, so up to 4
        // bytes past the lump, the file's next, are read; the file's end cuts them.
        let shift = lump
            .get(start.saturating_add(QUAKE64_SHIFT_AT)..)
            .map_or(0, |at| u32_at(at, 0));
        let quake64_start = start.saturating_add(BSP_QUAKE64_MIPTEX_HEADER_SIZE);
        let end = quake64_start.saturating_add(count).min(tail.len());
        let offsets = lump
            .get(quake64_start.saturating_sub(BSP_MIPLEVELS.saturating_mul(size_of::<u32>()))..)
            .map_or([0; BSP_MIPLEVELS], |at| {
                core::array::from_fn(|level| u32_at(at, level.saturating_mul(size_of::<u32>())))
            });
        return Ok(Some(Texture {
            sky: sky(&name),
            name,
            width,
            height,
            offsets,
            pixels: tail.get(quake64_start..end).unwrap_or_default(),
            palette: None,
            animation: None,
            shift,
            levels: MipLevels::First,
        }));
    }
    let data = lump
        .get(data_start..data_start.saturating_add(count))
        .unwrap_or_default();
    let palette = valve.then(|| valve_palette(lump, data_start, pixels));
    Ok(Some(Texture {
        sky: sky(&name),
        name,
        width,
        height,
        offsets,
        pixels: data,
        palette,
        animation: None,
        shift: 0,
        levels: MipLevels::First,
    }))
}

/// The palette QuakeSpasm copies after a Half-Life texture's pixels (BSP-22.2): from
/// `pixels / 64 * 85` bytes past the pixels' start, its 16-bit colour count and that many
/// RGB triples, `2 + colors * 3` bytes, or 2 when the count is past the lump; cut at the end of
/// the lump.
fn valve_palette(lump: &[u8], data_start: usize, pixels: usize) -> &[u8] {
    /// The palette's 16-bit colour count before its triples.
    const VALVE_COUNT_BYTES: usize = 2;
    // `pixels / 64 * 85`: the four mip levels' bytes.
    let mips = pixels
        .checked_div(BSP_MIP_PIXELS)
        .unwrap_or(0)
        .saturating_mul(BSP_MIP_BYTES);
    let palette_start = data_start.saturating_add(mips);
    let colors = lump
        .get(palette_start..palette_start.saturating_add(VALVE_COUNT_BYTES))
        .map_or(0, |count| usize::from(u16_at(count, 0)));
    let size = colors
        .saturating_mul(BSP_VALVE_COLOR_BYTES)
        .saturating_add(VALVE_COUNT_BYTES);
    let end = palette_start.saturating_add(size).min(lump.len());
    lump.get(palette_start..end).unwrap_or_default()
}

/// Which of a texture's two animations a `+` frame belongs to (BSP-4.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AnimationSet {
    /// Frames `+0` to `+9`.
    Primary,
    /// Frames `+a` to `+j`.
    Alternate,
}

/// The animation and frame a `+` texture's second character names (BSP-4.8).
fn frame_of(name: &[u8]) -> Option<(AnimationSet, usize)> {
    let character = name.get(1).copied().unwrap_or(0).to_ascii_uppercase();
    match character {
        b'0'..=b'9' => Some((
            AnimationSet::Primary,
            usize::from(character.wrapping_sub(b'0')),
        )),
        b'A'..=b'J' => Some((
            AnimationSet::Alternate,
            usize::from(character.wrapping_sub(b'A')),
        )),
        _ => None,
    }
}

/// id's animation sequencing in `Mod_LoadTextures` (BSP-4.8 to BSP-4.10); in a Quake 64 BSP a
/// primary animation with a gap is left unanimated (BSP-25.4).
fn sequence_animations(
    textures: &mut [Option<Texture<'_>>],
    version: BspVersion,
) -> Result<(), BspError> {
    for first in 0..textures.len() {
        let Some(texture) = textures.get(first).and_then(Option::as_ref) else {
            continue;
        };
        if texture.name.first() != Some(&b'+') || texture.animation.is_some() {
            continue;
        }
        let name = texture.name.clone();
        let suffix = name.get(2..).unwrap_or_default().to_vec();
        let mut anims: [Option<usize>; 10] = [None; 10];
        let mut altanims: [Option<usize>; 10] = [None; 10];
        let mut max = 0_usize;
        let mut altmax = 0_usize;
        let bad = || BspError::BadAnimatingTexture { name: name.clone() };
        match frame_of(&name).ok_or_else(bad)? {
            (AnimationSet::Primary, frame) => {
                if let Some(slot) = anims.get_mut(frame) {
                    *slot = Some(first);
                }
                max = frame.saturating_add(1);
            }
            (AnimationSet::Alternate, frame) => {
                if let Some(slot) = altanims.get_mut(frame) {
                    *slot = Some(first);
                }
                altmax = frame.saturating_add(1);
            }
        }
        for other in first.saturating_add(1)..textures.len() {
            let Some(candidate) = textures.get(other).and_then(Option::as_ref) else {
                continue;
            };
            if candidate.name.first() != Some(&b'+')
                || candidate.name.get(2..).unwrap_or_default() != suffix.as_slice()
            {
                continue;
            }
            // id names the first texture of the animation, not the bad one.
            let (set, frame) = frame_of(&candidate.name).ok_or_else(bad)?;
            let (slots, top) = match set {
                AnimationSet::Primary => (&mut anims, &mut max),
                AnimationSet::Alternate => (&mut altanims, &mut altmax),
            };
            if let Some(slot) = slots.get_mut(frame) {
                *slot = Some(other);
            }
            *top = (*top).max(frame.saturating_add(1));
        }
        // BSP-25.4: "`// Just pretend this is a normal texture`", for the primary frames only.
        if version == BspVersion::Quake64
            && anims
                .get(..max)
                .is_some_and(|frames| frames.iter().any(Option::is_none))
        {
            continue;
        }
        link(
            textures,
            &anims,
            max,
            altanims.first().copied().flatten().filter(|_| altmax > 0),
            &name,
        )?;
        link(
            textures,
            &altanims,
            altmax,
            anims.first().copied().flatten().filter(|_| max > 0),
            &name,
        )?;
    }
    Ok(())
}

/// Links one animation's frames in a cycle (BSP-4.9).
fn link(
    textures: &mut [Option<Texture<'_>>],
    frames: &[Option<usize>; 10],
    count: usize,
    alternate: Option<usize>,
    name: &[u8],
) -> Result<(), BspError> {
    let total = i32::try_from(count)
        .unwrap_or(0)
        .saturating_mul(BSP_ANIM_CYCLE);
    // id links frame by frame and stops at the first gap, so check them all first.
    if let Some(frame) = (0..count).find(|&frame| frames.get(frame).copied().flatten().is_none()) {
        return Err(BspError::MissingFrame {
            frame,
            name: name.to_vec(),
        });
    }
    for frame in 0..count {
        let slot = frames.get(frame).copied().flatten().unwrap_or_default();
        let next = frame
            .saturating_add(1)
            .checked_rem(count)
            .and_then(|next| frames.get(next).copied().flatten())
            .unwrap_or(slot);
        let start = i32::try_from(frame)
            .unwrap_or(0)
            .saturating_mul(BSP_ANIM_CYCLE);
        if let Some(texture) = textures.get_mut(slot).and_then(Option::as_mut) {
            texture.animation = Some(Animation {
                total,
                min: start,
                max: start.saturating_add(BSP_ANIM_CYCLE),
                next,
                alternate,
            });
        }
    }
    Ok(())
}

/// Whether `name` starts with `sky` in any case, QuakeSpasm's `q_strncasecmp(name, "sky", 3)`
/// (BSP-20.6).
fn fitz_sky(name: &[u8]) -> bool {
    name.get(..3)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"sky"))
}

/// The flags QuakeSpasm's `Mod_LoadFaces` adds to a face from its texture's name, its
/// texinfo's flags and its `lofs` (BSP-20.6, BSP-20.11, BSP-25.6).
fn fitz_face_flags(name: &[u8], texinfo_flags: i32, lofs: i32) -> u32 {
    if fitz_sky(name) {
        return SURF_DRAWSKY | SURF_DRAWTILED;
    }
    match name.first() {
        Some(b'*' | b'!') => {
            let mut flags = SURF_DRAWTURB;
            if texinfo_flags & BSP_TEX_SPECIAL != 0 {
                flags |= SURF_DRAWTILED;
            }
            let liquid = name.get(1..).unwrap_or_default();
            flags |= if liquid.starts_with(b"lava") {
                SURF_DRAWLAVA
            } else if liquid.starts_with(b"slime") {
                SURF_DRAWSLIME
            } else if liquid.starts_with(b"tele") {
                SURF_DRAWTELE
            } else {
                SURF_DRAWWATER
            };
            flags
        }
        Some(b'{') => SURF_DRAWFENCE,
        _ if texinfo_flags & BSP_TEX_MISSING != 0 => {
            if lofs == -1 {
                SURF_NOTEXTURE | SURF_DRAWTILED
            } else {
                SURF_NOTEXTURE
            }
        }
        _ => 0,
    }
}

/// Masks and shifts of a Quake 64 light sample, `RRRRR GGGGG BBBBBB` over its two bytes
/// (BSP-25.5).
const Q64_RED: u8 = 0xf8;
const Q64_GREEN_HIGH: u8 = 0x07;
const Q64_GREEN_LOW: u8 = 0xc0;
const Q64_BLUE: u8 = 0x3f;
const Q64_GREEN_HIGH_SHIFT: u32 = 5;
const Q64_GREEN_LOW_SHIFT: u32 = 5;
const Q64_BLUE_SHIFT: u32 = 2;

/// One Quake 64 light sample, bytes `b0` and `b1`, as `Mod_LoadLighting` unpacks it:
/// `q64_b0 & 0xf8`, `((q64_b0 & 0x07) << 5) + ((q64_b1 & 0xc0) >> 5)` and
/// `(q64_b1 & 0x3f) << 2`, each stored in a byte (BSP-25.5).
fn quake64_rgb(b0: u8, b1: u8) -> [u8; 3] {
    let green = ((b0 & Q64_GREEN_HIGH).wrapping_shl(Q64_GREEN_HIGH_SHIFT))
        .wrapping_add((b1 & Q64_GREEN_LOW).wrapping_shr(Q64_GREEN_LOW_SHIFT));
    [
        b0 & Q64_RED,
        green,
        (b1 & Q64_BLUE).wrapping_shl(Q64_BLUE_SHIFT),
    ]
}

/// A face's lightmap size in samples: `(extent >> 4) + 1` on each axis (BSP-9.7), or 0 by 0
/// when either stored extent is negative, which no id renderer draws light from (BSP-9.16).
fn lightmap_size(extents: [i16; 2]) -> [usize; 2] {
    if extents.iter().any(|&extent| extent < 0) {
        return [0, 0];
    }
    extents.map(|extent| usize::from(extent.unsigned_abs() >> 4).saturating_add(1))
}

/// A BSP with its entity lump replaced by `text` and a NUL, as `qbsp` writes it (BSP-2.2):
/// the header, then every lump in the order of its offset in the original file, each at an
/// offset that is a multiple of 4, the others' bytes unchanged. For editing the entities of
/// a map with no `.map` source (BSP-19).
///
/// # Errors
///
/// Any [`BspError`] the original file gives [`Bsp::read`] with `loader`, or
/// [`BspError::LumpOutOfBounds`] when the new file would pass 2 GiB.
pub fn replace_entities(bytes: &[u8], text: &[u8], loader: BspLoader) -> Result<Vec<u8>, BspError> {
    let bsp = Bsp::read(bytes, loader)?;
    let mut entities = text.to_vec();
    entities.push(0);
    let mut order = LumpId::ALL;
    order.sort_by_key(|id| bsp.lumps.get(id.index()).map_or(0, |lump| lump.fileofs));
    let mut out = bytes.get(..BSP_HEADER_SIZE).unwrap_or_default().to_vec();
    let mut directory = [Lump::default(); BSP_HEADER_LUMPS];
    let reader = Reader {
        bytes,
        lumps: bsp.lumps,
        version: bsp.version,
    };
    for id in order {
        while out.len().checked_rem(4) != Some(0) {
            out.push(0);
        }
        let data = if id == LumpId::Entities {
            entities.as_slice()
        } else {
            reader.lump(id)
        };
        let too_big = BspError::LumpOutOfBounds { lump: id };
        let entry = Lump {
            fileofs: i32::try_from(out.len()).map_err(|_| too_big.clone())?,
            filelen: i32::try_from(data.len()).map_err(|_| too_big.clone())?,
        };
        if let Some(slot) = directory.get_mut(id.index()) {
            *slot = entry;
        }
        out.extend_from_slice(data);
        i32::try_from(out.len()).map_err(|_| too_big)?;
    }
    for (index, lump) in directory.iter().enumerate() {
        let at = index
            .saturating_mul(LUMP_ENTRY)
            .saturating_add(LUMP_DIRECTORY);
        let filelen = at.saturating_add(LUMP_FILELEN);
        for (offset, value) in [(at, lump.fileofs), (filelen, lump.filelen)] {
            if let Some(slot) = offset
                .checked_add(size_of::<i32>())
                .and_then(|end| out.get_mut(offset..end))
            {
                slot.copy_from_slice(&value.to_le_bytes());
            }
        }
    }
    Ok(out)
}

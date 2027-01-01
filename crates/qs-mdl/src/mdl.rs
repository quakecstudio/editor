// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/model.c, Mod_LoadAliasModel, Mod_LoadAliasSkin, Mod_LoadAliasSkinGroup, Mod_LoadAliasFrame, Mod_LoadAliasGroup
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/r_alias.c, r_avertexnormals
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/gl_model.c, Mod_LoadAliasModel, Mod_LoadAliasModelNew, Mod_LoadAliasFrame, Mod_LoadAliasGroup, R_AliasTransformVector

//! Alias models: id's `.mdl` files, read as `Mod_LoadAliasModel` reads them (MDL-1 to MDL-5),
//! and under Hexen II's rules Raven's `RAPO` files too, as uHexen2's `Mod_LoadAliasModelNew`
//! reads them (H2-10.6 to H2-10.9).

#[cfg(test)]
mod fixtures;
pub mod grab;
pub mod make;
#[cfg(test)]
mod tests;
pub mod write;

use core::fmt;

use crate::cursor::{self, le_i32, read_array};

/// The four bytes an alias model starts with, id's `IDPOLYHEADER` (MDL-1.2).
pub const MDL_MAGIC: [u8; 4] = *b"IDPO";
/// The only version the engine loads, id's `ALIAS_VERSION` (MDL-1.3).
pub const MDL_VERSION: i32 = 6;
/// Bytes in the header, id's `sizeof(mdl_t)` (MDL-1.1).
pub const MDL_HEADER_SIZE: usize = 84;
/// Raven's newer alias model's `ident`, `RAPOLYHEADER`, `common/genmodel.h` (H2-10.6).
pub const MDL_H2_MAGIC: [u8; 4] = *b"RAPO";
/// Its version, `ALIAS_NEWVERSION`, `common/genmodel.h` (H2-10.6).
pub const MDL_H2_VERSION: i32 = 50;
/// Its header's size, `newmdl_t`: `mdl_t` and `num_st_verts` (H2-10.6).
pub const MDL_H2_HEADER_SIZE: usize = 88;
/// The tallest skin, id's `MAX_LBM_HEIGHT` (MDL-1.4).
pub const MDL_MAX_SKIN_HEIGHT: i32 = 480;
/// The most vertices, the software renderer's `MAXALIASVERTS` (MDL-1.4).
pub const MDL_MAX_VERTS: i32 = 2000;
/// What `size` is multiplied by, id's `ALIAS_BASE_SIZE_RATIO` (MDL-1.6).
pub const MDL_SIZE_RATIO: f64 = 1.0 / 11.0;
/// GLQuake's most vertices, `MAXALIASVERTS` in `gl_model.h` (MDL-1.8).
pub const MDL_GL_MAX_VERTS: i32 = 1024;
/// GLQuake's most skins, `MAX_SKINS` (MDL-1.8).
pub const MDL_GL_MAX_SKINS: i32 = 32;
/// GLQuake's triangle array, `MAXALIASTRIS` (MDL-1.8).
pub const MDL_GL_MAX_TRIS: i32 = 2048;
/// GLQuake's pose array, `MAXALIASFRAMES` (MDL-1.8).
pub const MDL_GL_MAX_POSES: usize = 256;
/// Sync type `ST_SYNC`.
pub const MDL_ST_SYNC: i32 = 0;
/// Sync type `ST_RAND`.
pub const MDL_ST_RAND: i32 = 1;
/// `EF_ROCKET`: a rocket trail (MDL-1.9).
pub const MDL_EF_ROCKET: i32 = 1;
/// `EF_GRENADE`: a grenade trail.
pub const MDL_EF_GRENADE: i32 = 2;
/// `EF_GIB`: a blood trail.
pub const MDL_EF_GIB: i32 = 4;
/// `EF_ROTATE`: the model spins.
pub const MDL_EF_ROTATE: i32 = 8;
/// `EF_TRACER`: a green split trail.
pub const MDL_EF_TRACER: i32 = 16;
/// `EF_ZOMGIB`: a small blood trail.
pub const MDL_EF_ZOMGIB: i32 = 32;
/// `EF_TRACER2`: an orange split trail.
pub const MDL_EF_TRACER2: i32 = 64;
/// `EF_TRACER3`: a purple trail.
pub const MDL_EF_TRACER3: i32 = 128;
/// Skin type `ALIAS_SKIN_SINGLE` (MDL-2.1).
pub const MDL_SKIN_SINGLE: i32 = 0;
/// Skin type `ALIAS_SKIN_GROUP`; any non-zero type is read as a group (MDL-2.1).
pub const MDL_SKIN_GROUP: i32 = 1;
/// Bytes in a texture coordinate, `sizeof(stvert_t)` (MDL-3.1).
pub const MDL_STVERT_SIZE: usize = 12;
/// The seam flag, `ALIAS_ONSEAM` (MDL-3.2).
pub const MDL_ALIAS_ONSEAM: i32 = 0x20;
/// Bytes in a triangle, `sizeof(dtriangle_t)` (MDL-4.1).
pub const MDL_TRIANGLE_SIZE: usize = 16;
/// `DT_FACES_FRONT` (MDL-4.2).
pub const MDL_DT_FACES_FRONT: i32 = 0x10;
/// Frame type `ALIAS_SINGLE` (MDL-5.1).
pub const MDL_FRAME_SINGLE: i32 = 0;
/// Frame type `ALIAS_GROUP`; any non-zero type is read as a group (MDL-5.1).
pub const MDL_FRAME_GROUP: i32 = 1;
/// Bytes in a frame's header, `sizeof(daliasframe_t)` (MDL-5.2).
pub const MDL_FRAME_HEADER_SIZE: usize = 24;
/// Bytes in a frame's name, `daliasframe_t`'s `name[16]` (MDL-5.2).
pub const MDL_FRAME_NAME_SIZE: usize = 16;
/// What Hexen II's GL loader starts its bounds from, `aliasmins[i] = 32768` and
/// `aliasmaxs[i] = -32768` (H2-10.5).
pub const MDL_H2_BOUNDS_START: f32 = 32768.0;
/// How far Hexen II's GL loader widens its bounds on each side, `aliasmins[i] - 10` (H2-10.5).
pub const MDL_H2_BOUNDS_MARGIN: f32 = 10.0;
/// Bytes in a frame group's header, `sizeof(daliasgroup_t)` (MDL-5.4).
pub const MDL_GROUP_HEADER_SIZE: usize = 12;
/// Entries in the renderer's normal table, `NUMVERTEXNORMALS` (MDL-5.3).
pub const MDL_NUMVERTEXNORMALS: u8 = 162;

/// The 162 vertex normals of `anorms.h`, which a frame's vertex names by index (MDL-5.3), in
/// id's order.
pub const MDL_VERTEX_NORMALS: [[f32; 3]; 162] = [
    [-0.525731, 0.000000, 0.850651],
    [-0.442863, 0.238856, 0.864188],
    [-0.295242, 0.000000, 0.955423],
    [-0.309017, 0.500000, 0.809017],
    [-0.162460, 0.262866, 0.951056],
    [0.000000, 0.000000, 1.000000],
    [0.000000, 0.850651, 0.525731],
    [-0.147621, 0.716567, 0.681718],
    [0.147621, 0.716567, 0.681718],
    [0.000000, 0.525731, 0.850651],
    [0.309017, 0.500000, 0.809017],
    [0.525731, 0.000000, 0.850651],
    [0.295242, 0.000000, 0.955423],
    [0.442863, 0.238856, 0.864188],
    [0.162460, 0.262866, 0.951056],
    [-0.681718, 0.147621, 0.716567],
    [-0.809017, 0.309017, 0.500000],
    [-0.587785, 0.425325, 0.688191],
    [-0.850651, 0.525731, 0.000000],
    [-0.864188, 0.442863, 0.238856],
    [-0.716567, 0.681718, 0.147621],
    [-0.688191, 0.587785, 0.425325],
    [-0.500000, 0.809017, 0.309017],
    [-0.238856, 0.864188, 0.442863],
    [-0.425325, 0.688191, 0.587785],
    [-0.716567, 0.681718, -0.147621],
    [-0.500000, 0.809017, -0.309017],
    [-0.525731, 0.850651, 0.000000],
    [0.000000, 0.850651, -0.525731],
    [-0.238856, 0.864188, -0.442863],
    [0.000000, 0.955423, -0.295242],
    [-0.262866, 0.951056, -0.162460],
    [0.000000, 1.000000, 0.000000],
    [0.000000, 0.955423, 0.295242],
    [-0.262866, 0.951056, 0.162460],
    [0.238856, 0.864188, 0.442863],
    [0.262866, 0.951056, 0.162460],
    [0.500000, 0.809017, 0.309017],
    [0.238856, 0.864188, -0.442863],
    [0.262866, 0.951056, -0.162460],
    [0.500000, 0.809017, -0.309017],
    [0.850651, 0.525731, 0.000000],
    [0.716567, 0.681718, 0.147621],
    [0.716567, 0.681718, -0.147621],
    [0.525731, 0.850651, 0.000000],
    [0.425325, 0.688191, 0.587785],
    [0.864188, 0.442863, 0.238856],
    [0.688191, 0.587785, 0.425325],
    [0.809017, 0.309017, 0.500000],
    [0.681718, 0.147621, 0.716567],
    [0.587785, 0.425325, 0.688191],
    [0.955423, 0.295242, 0.000000],
    [1.000000, 0.000000, 0.000000],
    [0.951056, 0.162460, 0.262866],
    [0.850651, -0.525731, 0.000000],
    [0.955423, -0.295242, 0.000000],
    [0.864188, -0.442863, 0.238856],
    [0.951056, -0.162460, 0.262866],
    [0.809017, -0.309017, 0.500000],
    [0.681718, -0.147621, 0.716567],
    [0.850651, 0.000000, 0.525731],
    [0.864188, 0.442863, -0.238856],
    [0.809017, 0.309017, -0.500000],
    [0.951056, 0.162460, -0.262866],
    [0.525731, 0.000000, -0.850651],
    [0.681718, 0.147621, -0.716567],
    [0.681718, -0.147621, -0.716567],
    [0.850651, 0.000000, -0.525731],
    [0.809017, -0.309017, -0.500000],
    [0.864188, -0.442863, -0.238856],
    [0.951056, -0.162460, -0.262866],
    [0.147621, 0.716567, -0.681718],
    [0.309017, 0.500000, -0.809017],
    [0.425325, 0.688191, -0.587785],
    [0.442863, 0.238856, -0.864188],
    [0.587785, 0.425325, -0.688191],
    [0.688191, 0.587785, -0.425325],
    [-0.147621, 0.716567, -0.681718],
    [-0.309017, 0.500000, -0.809017],
    [0.000000, 0.525731, -0.850651],
    [-0.525731, 0.000000, -0.850651],
    [-0.442863, 0.238856, -0.864188],
    [-0.295242, 0.000000, -0.955423],
    [-0.162460, 0.262866, -0.951056],
    [0.000000, 0.000000, -1.000000],
    [0.295242, 0.000000, -0.955423],
    [0.162460, 0.262866, -0.951056],
    [-0.442863, -0.238856, -0.864188],
    [-0.309017, -0.500000, -0.809017],
    [-0.162460, -0.262866, -0.951056],
    [0.000000, -0.850651, -0.525731],
    [-0.147621, -0.716567, -0.681718],
    [0.147621, -0.716567, -0.681718],
    [0.000000, -0.525731, -0.850651],
    [0.309017, -0.500000, -0.809017],
    [0.442863, -0.238856, -0.864188],
    [0.162460, -0.262866, -0.951056],
    [0.238856, -0.864188, -0.442863],
    [0.500000, -0.809017, -0.309017],
    [0.425325, -0.688191, -0.587785],
    [0.716567, -0.681718, -0.147621],
    [0.688191, -0.587785, -0.425325],
    [0.587785, -0.425325, -0.688191],
    [0.000000, -0.955423, -0.295242],
    [0.000000, -1.000000, 0.000000],
    [0.262866, -0.951056, -0.162460],
    [0.000000, -0.850651, 0.525731],
    [0.000000, -0.955423, 0.295242],
    [0.238856, -0.864188, 0.442863],
    [0.262866, -0.951056, 0.162460],
    [0.500000, -0.809017, 0.309017],
    [0.716567, -0.681718, 0.147621],
    [0.525731, -0.850651, 0.000000],
    [-0.238856, -0.864188, -0.442863],
    [-0.500000, -0.809017, -0.309017],
    [-0.262866, -0.951056, -0.162460],
    [-0.850651, -0.525731, 0.000000],
    [-0.716567, -0.681718, -0.147621],
    [-0.716567, -0.681718, 0.147621],
    [-0.525731, -0.850651, 0.000000],
    [-0.500000, -0.809017, 0.309017],
    [-0.238856, -0.864188, 0.442863],
    [-0.262866, -0.951056, 0.162460],
    [-0.864188, -0.442863, 0.238856],
    [-0.809017, -0.309017, 0.500000],
    [-0.688191, -0.587785, 0.425325],
    [-0.681718, -0.147621, 0.716567],
    [-0.442863, -0.238856, 0.864188],
    [-0.587785, -0.425325, 0.688191],
    [-0.309017, -0.500000, 0.809017],
    [-0.147621, -0.716567, 0.681718],
    [-0.425325, -0.688191, 0.587785],
    [-0.162460, -0.262866, 0.951056],
    [0.442863, -0.238856, 0.864188],
    [0.162460, -0.262866, 0.951056],
    [0.309017, -0.500000, 0.809017],
    [0.147621, -0.716567, 0.681718],
    [0.000000, -0.525731, 0.850651],
    [0.425325, -0.688191, 0.587785],
    [0.587785, -0.425325, 0.688191],
    [0.688191, -0.587785, 0.425325],
    [-0.955423, 0.295242, 0.000000],
    [-0.951056, 0.162460, 0.262866],
    [-1.000000, 0.000000, 0.000000],
    [-0.850651, 0.000000, 0.525731],
    [-0.955423, -0.295242, 0.000000],
    [-0.951056, -0.162460, 0.262866],
    [-0.864188, 0.442863, -0.238856],
    [-0.951056, 0.162460, -0.262866],
    [-0.809017, 0.309017, -0.500000],
    [-0.864188, -0.442863, -0.238856],
    [-0.951056, -0.162460, -0.262866],
    [-0.809017, -0.309017, -0.500000],
    [-0.681718, 0.147621, -0.716567],
    [-0.681718, -0.147621, -0.716567],
    [-0.850651, 0.000000, -0.525731],
    [-0.688191, 0.587785, -0.425325],
    [-0.587785, 0.425325, -0.688191],
    [-0.425325, 0.688191, -0.587785],
    [-0.425325, -0.688191, -0.587785],
    [-0.587785, -0.425325, -0.688191],
    [-0.688191, -0.587785, -0.425325],
];

/// Why an alias model could not be read.
///
/// [`MdlError::message`] gives id's message with the model's name where id has one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MdlError {
    /// The file does not start with `IDPO` (MDL-1.2).
    WrongId,
    /// The version is not 6 (MDL-1.3).
    WrongVersion {
        /// The stored version.
        version: i32,
    },
    /// The skin is taller than 480 (MDL-1.4).
    SkinTooTall,
    /// `numverts` is 0 or less (MDL-1.4).
    NoVertices,
    /// `numverts` is over 2000 (MDL-1.4).
    TooManyVertices,
    /// `numtris` is 0 or less (MDL-1.4).
    NoTriangles,
    /// `skinwidth` is not a multiple of 4 (MDL-1.4).
    SkinWidth,
    /// `numskins` is under 1 (MDL-1.4).
    InvalidSkinCount {
        /// The stored `numskins`.
        numskins: i32,
    },
    /// The skin's size is negative or overflows (MDL-1.5).
    BadSkinSize {
        /// The stored width.
        width: i32,
        /// The stored height.
        height: i32,
    },
    /// A skin group has fewer than one skin (MDL-2.4).
    InvalidSkinGroupCount {
        /// The stored count.
        count: i32,
    },
    /// A skin group's interval is 0 or less (MDL-2.3).
    SkinInterval,
    /// A triangle's vertex is not below `numverts` (MDL-4.3).
    BadVertexIndex {
        /// The triangle.
        triangle: usize,
    },
    /// A Raven model's version is not 50 (H2-10.6).
    WrongRavenVersion {
        /// The stored version.
        version: i32,
    },
    /// A Raven model's `num_st_verts` is below 0, or over 2000 where id's limits are checked
    /// (H2-10.7).
    BadStVertCount {
        /// The stored count.
        count: i32,
    },
    /// A Raven model's triangle names a texture coordinate not below `num_st_verts`
    /// (H2-10.8).
    BadStIndex {
        /// The triangle.
        triangle: usize,
    },
    /// `numframes` is under 1 (MDL-1.4).
    InvalidFrameCount {
        /// The stored `numframes`.
        numframes: i32,
    },
    /// A frame group has fewer than one frame (MDL-5.6).
    InvalidFrameGroupCount {
        /// The stored count.
        count: i32,
    },
    /// A frame group's interval is 0 or less (MDL-5.5).
    FrameInterval,
    /// A structure runs past the end of the file (MDL-1.5, MDL-2.5, MDL-5.6).
    Truncated {
        /// Offset of the structure that does not fit.
        offset: usize,
    },
}

impl MdlError {
    /// id's message, with `name` where id names the model.
    #[must_use]
    pub fn message(&self, name: &str) -> String {
        match self {
            Self::WrongId => format!("{name} is not an alias model (no IDPO id)"),
            Self::WrongVersion { version } => {
                format!("{name} has wrong version number ({version} should be {MDL_VERSION})")
            }
            Self::SkinTooTall => {
                format!("model {name} has a skin taller than {MDL_MAX_SKIN_HEIGHT}")
            }
            Self::NoVertices => format!("model {name} has no vertices"),
            Self::TooManyVertices => format!("model {name} has too many vertices"),
            Self::NoTriangles => format!("model {name} has no triangles"),
            Self::SkinWidth => "Mod_LoadAliasModel: skinwidth not multiple of 4".to_owned(),
            Self::InvalidSkinCount { numskins } => {
                format!("Mod_LoadAliasModel: Invalid # of skins: {numskins}")
            }
            Self::BadSkinSize { width, height } => {
                format!("model {name} has a skin of {width} by {height}, which is invalid")
            }
            Self::InvalidSkinGroupCount { count } => {
                format!("model {name} has a skin group of {count} skins")
            }
            Self::SkinInterval => "Mod_LoadAliasSkinGroup: interval<=0".to_owned(),
            Self::BadVertexIndex { triangle } => {
                format!("model {name}: triangle {triangle} names a vertex that does not exist")
            }
            Self::WrongRavenVersion { version } => {
                format!("{name} has wrong version number ({version} should be {MDL_H2_VERSION})")
            }
            Self::BadStVertCount { count } => {
                format!("model {name} has {count} texture coordinates, which is invalid")
            }
            Self::BadStIndex { triangle } => format!(
                "model {name}: triangle {triangle} names a texture coordinate that does not exist"
            ),
            Self::InvalidFrameCount { numframes } => {
                format!("Mod_LoadAliasModel: Invalid # of frames: {numframes}")
            }
            Self::InvalidFrameGroupCount { count } => {
                format!("model {name} has a frame group of {count} frames")
            }
            Self::FrameInterval => "Mod_LoadAliasGroup: interval<=0".to_owned(),
            Self::Truncated { offset } => {
                format!("model {name}: data at offset {offset} runs past the end of the file")
            }
        }
    }
}

impl fmt::Display for MdlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message("the model"))
    }
}

impl core::error::Error for MdlError {}

/// An alias model's header, id's `mdl_t` (MDL-1.1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MdlHeader {
    /// The size of one vertex step on each axis.
    pub scale: [f32; 3],
    /// The position of vertex (0, 0, 0).
    pub scale_origin: [f32; 3],
    /// Not used by the engine.
    pub bounding_radius: f32,
    /// Not used by the engine.
    pub eye_position: [f32; 3],
    /// Skin entries, at least 1.
    pub numskins: i32,
    /// Skin width in pixels, a multiple of 4.
    pub skinwidth: i32,
    /// Skin height in pixels, at most 480.
    pub skinheight: i32,
    /// Vertices per frame, 1 to 2000.
    pub numverts: i32,
    /// Triangles, at least 1.
    pub numtris: i32,
    /// Frame entries, at least 1.
    pub numframes: i32,
    /// `ST_SYNC` or `ST_RAND`; not checked.
    pub synctype: i32,
    /// `EF_` bits; not checked (MDL-1.9).
    pub flags: i32,
    /// The stored average triangle size.
    pub size: f32,
}

/// One skin entry (MDL-2.1).
#[derive(Clone, Debug, PartialEq)]
pub enum MdlSkin<'a> {
    /// Type 0: one skin's `skinwidth * skinheight` pixels (MDL-2.2).
    Single(&'a [u8]),
    /// Any other type: a group (MDL-2.3).
    Group {
        /// The stored type.
        skin_type: i32,
        /// One interval per skin: each greater than 0 or NaN when read with
        /// [`IdLimits::Checked`], any value as stored with [`IdLimits::Unchecked`].
        intervals: Vec<f32>,
        /// The skins.
        skins: Vec<&'a [u8]>,
    },
}

/// A vertex's position on the skin, id's `stvert_t` (MDL-3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StVert {
    /// Non-zero for a vertex on the seam (MDL-3.2).
    pub onseam: i32,
    /// Pixels from the left (MDL-3.3).
    pub s: i32,
    /// Pixels from the top.
    pub t: i32,
}

/// A triangle, id's `dtriangle_t` (MDL-4.1), or Raven's `dnewtriangle_t` (H2-10.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Triangle {
    /// 0 for a triangle on the back half of the skin (MDL-4.2).
    pub facesfront: i32,
    /// Its three vertices, each below `numverts` (MDL-4.3).
    pub vertindex: [usize; 3],
    /// Its three corners' texture coordinates, each below the count of
    /// [`Mdl::stverts`]: `vertindex` in id's format, as uHexen2's loader copies it
    /// (H2-10.8), and Raven's own in its newer one.
    pub stindex: [usize; 3],
}

impl Triangle {
    /// A triangle of id's format: its texture coordinates are its vertices' (H2-10.8).
    #[must_use]
    pub const fn id(facesfront: i32, vertindex: [usize; 3]) -> Self {
        Self {
            facesfront,
            vertindex,
            stindex: vertindex,
        }
    }
}

/// A packed vertex, id's `trivertx_t` (MDL-5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TriVertX {
    /// x, y and z steps.
    pub v: [u8; 3],
    /// The entry of the normal table (MDL-5.3).
    pub lightnormalindex: u8,
}

impl TriVertX {
    fn read(bytes: &[u8], offset: usize) -> Self {
        let byte = |at: usize| bytes.get(offset.saturating_add(at)).copied().unwrap_or(0);
        Self {
            v: [byte(0), byte(1), byte(2)],
            lightnormalindex: byte(3),
        }
    }
}

/// A frame: its bounding box, name and vertices (MDL-5.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MdlFrame<'a> {
    /// The bounding box's minimum.
    pub bboxmin: TriVertX,
    /// The bounding box's maximum.
    pub bboxmax: TriVertX,
    /// The bytes before the first NUL of its 16-byte name, or all 16.
    pub name: Vec<u8>,
    /// All 16 bytes of its name as stored: what follows the first NUL is whatever the tool
    /// that wrote the file left there, and a file written back whole keeps it (MDL-6.1).
    pub raw_name: [u8; MDL_FRAME_NAME_SIZE],
    verts: &'a [u8],
}

impl MdlFrame<'_> {
    /// Vertex `index`.
    #[must_use]
    pub fn vertex(&self, index: usize) -> Option<TriVertX> {
        let offset = index.checked_mul(4)?;
        self.verts
            .get(offset..offset.checked_add(4)?)
            .map(|bytes| TriVertX::read(bytes, 0))
    }

    /// The number of vertices.
    #[must_use]
    pub const fn vertex_count(&self) -> usize {
        match self.verts.len().checked_div(4) {
            Some(count) => count,
            None => 0,
        }
    }
}

/// Where each field of the header is, in 32-bit words from the start of the file
/// (`mdl_t`, MDL-1.1).
/// The bytes of one word of the header, an `int` or a `float`.
const WORD_BYTES: usize = 4;
/// The bits of `skinwidth` that make it not a multiple of 4 (MDL-1.4).
const SKIN_WIDTH_UNALIGNED: i32 = 3;

/// The bits an `unsigned short` keeps of an `int`: uHexen2's `(unsigned short)LittleLong
/// (...)` of an id-format triangle's index (H2-10.9).
const UNSIGNED_SHORT_BITS: i32 = 0xffff;
/// The corners of a triangle, each a vertex's index (MDL-4.3).
const TRIANGLE_CORNERS: usize = 3;

mod header_word {
    /// `version`, after the 4-byte `ident`.
    pub(super) const VERSION: usize = 1;
    /// `scale`, three floats.
    pub(super) const SCALE: usize = 2;
    /// `scale_origin`, three floats.
    pub(super) const SCALE_ORIGIN: usize = 5;
    /// `boundingradius`.
    pub(super) const BOUNDING_RADIUS: usize = 8;
    /// `eyeposition`, three floats.
    pub(super) const EYE_POSITION: usize = 9;
    /// `numskins`.
    pub(super) const NUMSKINS: usize = 12;
    /// `skinwidth`.
    pub(super) const SKINWIDTH: usize = 13;
    /// `skinheight`.
    pub(super) const SKINHEIGHT: usize = 14;
    /// `numverts`.
    pub(super) const NUMVERTS: usize = 15;
    /// `numtris`.
    pub(super) const NUMTRIS: usize = 16;
    /// `numframes`.
    pub(super) const NUMFRAMES: usize = 17;
    /// `synctype`.
    pub(super) const SYNCTYPE: usize = 18;
    /// `flags`.
    pub(super) const FLAGS: usize = 19;
    /// `size`.
    pub(super) const SIZE: usize = 20;
    /// Raven's `num_st_verts`, after `size` (H2-10.6).
    pub(super) const NUM_ST_VERTS: usize = 21;
}

/// Which engine's loader reads a model: Quake's reads id's format alone; Hexen II's reads
/// Raven's newer one too, by its `ident` (H2-10.6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MdlRules {
    /// `Mod_LoadAliasModel` alone.
    #[default]
    Quake,
    /// uHexen2's `Mod_LoadModel`: `Mod_LoadAliasModelNew` for `RAPO`, `Mod_LoadAliasModel`
    /// for `IDPO`, both with Hexen II's checks (H2-10.9).
    Hexen2,
}

impl From<qc_progs::Game> for MdlRules {
    /// The loader `game`'s engine reads models with: uHexen2's for Hexen II (H2-10.9), id's
    /// for Quake and QuakeWorld.
    fn from(game: qc_progs::Game) -> Self {
        match game {
            qc_progs::Game::Quake | qc_progs::Game::QuakeWorld => Self::Quake,
            qc_progs::Game::Hexen2 => Self::Hexen2,
        }
    }
}

impl MdlRules {
    /// Whether `numframes` is checked with the header, before the skins, as both of uHexen2's
    /// loaders do, rather than after the triangles, as id's does (MDL-1.4, H2-10.9).
    const fn frames_checked_first(self) -> bool {
        matches!(self, Self::Hexen2)
    }

    /// Whether a `skinwidth` not a multiple of 4 is refused: id's check, which neither of
    /// uHexen2's loaders makes (MDL-1.4, H2-10.9).
    const fn checks_skin_width(self) -> bool {
        matches!(self, Self::Quake)
    }

    /// A triangle's index as read: id's `int` under Quake's rules; under Hexen II's, the
    /// `unsigned short` uHexen2's `mtriangle_t` keeps, Raven's read as one and id's
    /// truncated to one (H2-10.8, H2-10.9).
    fn index(self, format: MdlFormat, cursor: &mut Cursor<'_>) -> Result<i32, MdlError> {
        Ok(match (format, self) {
            (MdlFormat::Raven, _) => i32::from(cursor.ushort()?),
            (MdlFormat::Id, Self::Quake) => cursor.int()?,
            (MdlFormat::Id, Self::Hexen2) => cursor.int()? & UNSIGNED_SHORT_BITS,
        })
    }
}

/// A file's format: id's `mdl_t` and `dtriangle_t`, or Raven's `newmdl_t` and
/// `dnewtriangle_t` (H2-10.6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MdlFormat {
    /// `IDPO`, version 6.
    #[default]
    Id,
    /// `RAPO`, version 50.
    Raven,
}

impl MdlFormat {
    /// The format `bytes` start with under `rules`, or [`MdlError::WrongId`].
    fn of(bytes: &[u8], rules: MdlRules) -> Result<Self, MdlError> {
        // One 32-bit comparison each, which coverage-guided fuzzers can solve.
        let ident = le_i32(bytes, 0);
        let raven = match rules {
            MdlRules::Hexen2 => ident == Some(i32::from_le_bytes(MDL_H2_MAGIC)),
            MdlRules::Quake => false,
        };
        if ident == Some(i32::from_le_bytes(MDL_MAGIC)) {
            Ok(Self::Id)
        } else if raven {
            Ok(Self::Raven)
        } else {
            Err(MdlError::WrongId)
        }
    }

    /// The header's size: where the first skin starts.
    #[must_use]
    pub const fn header_size(self) -> usize {
        match self {
            Self::Id => MDL_HEADER_SIZE,
            Self::Raven => MDL_H2_HEADER_SIZE,
        }
    }

    /// The version check: `ALIAS_VERSION` or `ALIAS_NEWVERSION`.
    const fn check_version(self, version: i32) -> Result<(), MdlError> {
        match self {
            Self::Id if version != MDL_VERSION => Err(MdlError::WrongVersion { version }),
            Self::Raven if version != MDL_H2_VERSION => {
                Err(MdlError::WrongRavenVersion { version })
            }
            Self::Id | Self::Raven => Ok(()),
        }
    }
}

/// Whether a read checks what only id's software loaders refuse: the tallest skin, the most
/// vertices and a skin width that is no multiple of 4 (MDL-1.4), and the group intervals
/// (MDL-2.3, MDL-5.5); MDL-1.12 leaves them out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IdLimits {
    /// Refused past them, as id's engine refuses the model.
    #[default]
    Checked,
    /// Not checked: the model is measured against other engines' limits, and its intervals
    /// are kept as stored, as the FitzQuake lineage reads them.
    Unchecked,
}

impl IdLimits {
    /// A group's `count` intervals: refused with `bad` when one is 0 or less and they are
    /// checked (MDL-2.3, MDL-5.5), kept as stored when not (MDL-1.12).
    fn intervals(
        self,
        cursor: &mut Cursor<'_>,
        count: usize,
        bad: MdlError,
    ) -> Result<Vec<f32>, MdlError> {
        match self {
            Self::Checked => cursor.intervals(count, |_| bad),
            Self::Unchecked => cursor.floats(count),
        }
    }
}

/// One frame entry (MDL-5.1).
#[derive(Clone, Debug, PartialEq)]
pub enum MdlFrameEntry<'a> {
    /// Type 0: one frame.
    Single(MdlFrame<'a>),
    /// Any other type: a group (MDL-5.4).
    Group {
        /// The stored type.
        frame_type: i32,
        /// The group's bounding box's minimum.
        bboxmin: TriVertX,
        /// The group's bounding box's maximum.
        bboxmax: TriVertX,
        /// One interval per frame: each greater than 0 or NaN when read with
        /// [`IdLimits::Checked`], any value as stored with [`IdLimits::Unchecked`].
        intervals: Vec<f32>,
        /// The frames, at least one.
        frames: Vec<MdlFrame<'a>>,
    },
}

impl MdlFrameEntry<'_> {
    /// The entry's name: its frame's, or for a group its last frame's (MDL-5.4).
    #[must_use]
    pub fn name(&self) -> &[u8] {
        match self {
            Self::Single(frame) => &frame.name,
            Self::Group { frames, .. } => frames.last().map_or(&[], |frame| &frame.name),
        }
    }

    /// The entry's bounding box: its frame's, or the group's (MDL-5.4).
    #[must_use]
    pub const fn bbox(&self) -> (TriVertX, TriVertX) {
        match self {
            Self::Single(frame) => (frame.bboxmin, frame.bboxmax),
            Self::Group {
                bboxmin, bboxmax, ..
            } => (*bboxmin, *bboxmax),
        }
    }
}

/// A limit of GLQuake's loader that a model exceeds (MDL-1.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlLimit {
    /// More than 1024 vertices.
    Vertices,
    /// More than 32 skins.
    Skins,
    /// More than 2048 triangles.
    Triangles,
    /// More than 256 poses, counting each frame of a group.
    Poses,
}

/// A loaded alias model, whose skins and vertices borrow the file's bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct Mdl<'a> {
    /// The header.
    pub header: MdlHeader,
    /// `numskins` skin entries.
    pub skins: Vec<MdlSkin<'a>>,
    /// The texture coordinates: `numverts` of them in id's format, `num_st_verts` in Raven's
    /// (H2-10.7). A triangle names its own by [`Triangle::stindex`].
    pub stverts: Vec<StVert>,
    /// `numtris` triangles.
    pub triangles: Vec<Triangle>,
    /// `numframes` frame entries.
    pub frames: Vec<MdlFrameEntry<'a>>,
    /// The file's layout.
    pub format: MdlFormat,
    /// Where the last frame entry ends: the bytes after it are ignored (MDL-5.7).
    pub end: usize,
}

/// A cursor over an alias model.
type Cursor<'a> = cursor::Cursor<'a, MdlError>;

/// A count of 1 or more read from the file, or `error`.
fn count(value: i32, error: MdlError) -> Result<usize, MdlError> {
    usize::try_from(value)
        .ok()
        .filter(|&count| count >= 1)
        .ok_or(error)
}

impl<'a> Mdl<'a> {
    /// Loads an alias model held in memory, id's `Mod_LoadAliasModel`.
    ///
    /// Implements MDL-1 to MDL-5: the header's checks in id's order, then the skins,
    /// texture coordinates, triangles and frames, checking every size against the file.
    ///
    /// # Errors
    ///
    /// The first [`MdlError`] in id's order.
    pub fn read(bytes: &'a [u8]) -> Result<Self, MdlError> {
        Self::read_with(bytes, IdLimits::Checked)
    }

    /// [`Mdl::read`], id's own limits on the skin's height, its width's alignment and the
    /// vertices, and the group intervals, checked or not (MDL-1.12): a model measured against other
    /// engines' limits may pass id's.
    ///
    /// # Errors
    ///
    /// The first [`MdlError`] in id's order, those left out when they are not checked.
    pub fn read_with(bytes: &'a [u8], limits: IdLimits) -> Result<Self, MdlError> {
        Self::read_for(bytes, limits, MdlRules::Quake)
    }

    /// [`Mdl::read_with`] by `rules`' loader: under Hexen II's, Raven's newer format too,
    /// `Mod_LoadAliasModelNew`, whose texture coordinates are counted apart from the
    /// vertices and named by each triangle's own indices (H2-10.6 to H2-10.8), and both
    /// formats checked as uHexen2's loaders check them (H2-10.9).
    ///
    /// # Errors
    ///
    /// The first [`MdlError`] in the loader's order.
    #[expect(
        clippy::too_many_lines,
        reason = "one loader in its upstream order, both layouts' few differences inline"
    )]
    pub fn read_for(bytes: &'a [u8], limits: IdLimits, rules: MdlRules) -> Result<Self, MdlError> {
        let format = MdlFormat::of(bytes, rules)?;
        let header = bytes
            .get(..format.header_size())
            .ok_or(MdlError::Truncated { offset: 0 })?;
        let word =
            |index: usize| le_i32(header, index.saturating_mul(WORD_BYTES)).unwrap_or_default();
        let float = |index: usize| f32::from_bits(word(index).cast_unsigned());
        format.check_version(word(header_word::VERSION))?;
        // A vector's three floats, from its first word on.
        let vector = |first: usize| {
            [
                float(first),
                float(first.saturating_add(1)),
                float(first.saturating_add(2)),
            ]
        };
        let header = MdlHeader {
            scale: vector(header_word::SCALE),
            scale_origin: vector(header_word::SCALE_ORIGIN),
            bounding_radius: float(header_word::BOUNDING_RADIUS),
            eye_position: vector(header_word::EYE_POSITION),
            numskins: word(header_word::NUMSKINS),
            skinwidth: word(header_word::SKINWIDTH),
            skinheight: word(header_word::SKINHEIGHT),
            numverts: word(header_word::NUMVERTS),
            numtris: word(header_word::NUMTRIS),
            numframes: word(header_word::NUMFRAMES),
            synctype: word(header_word::SYNCTYPE),
            flags: word(header_word::FLAGS),
            size: float(header_word::SIZE),
        };
        let checked = limits == IdLimits::Checked;
        if checked && header.skinheight > MDL_MAX_SKIN_HEIGHT {
            return Err(MdlError::SkinTooTall);
        }
        if header.numverts <= 0 {
            return Err(MdlError::NoVertices);
        }
        if checked && header.numverts > MDL_MAX_VERTS {
            return Err(MdlError::TooManyVertices);
        }
        if header.numtris <= 0 {
            return Err(MdlError::NoTriangles);
        }
        let frame_count = || {
            count(
                header.numframes,
                MdlError::InvalidFrameCount {
                    numframes: header.numframes,
                },
            )
        };
        if rules.frames_checked_first() {
            frame_count()?;
        }
        if checked && rules.checks_skin_width() && header.skinwidth & SKIN_WIDTH_UNALIGNED != 0 {
            return Err(MdlError::SkinWidth);
        }
        let numskins = count(
            header.numskins,
            MdlError::InvalidSkinCount {
                numskins: header.numskins,
            },
        )?;
        let bad_size = MdlError::BadSkinSize {
            width: header.skinwidth,
            height: header.skinheight,
        };
        if header.skinwidth < 0 || header.skinheight < 0 {
            return Err(bad_size);
        }
        let skinsize = header
            .skinwidth
            .checked_mul(header.skinheight)
            .and_then(|size| usize::try_from(size).ok())
            .ok_or(bad_size)?;
        let mut cursor = Cursor::new(bytes, format.header_size(), |offset| MdlError::Truncated {
            offset,
        });
        let mut skins = Vec::new();
        for _ in 0..numskins {
            let skin_type = cursor.int()?;
            skins.push(if skin_type == MDL_SKIN_SINGLE {
                MdlSkin::Single(cursor.take(skinsize)?)
            } else {
                mod_load_alias_skin_group(&mut cursor, skin_type, skinsize, limits)?
            });
        }
        let numverts = usize::try_from(header.numverts).unwrap_or(0);
        // H2-10.7: Raven's count of texture coordinates is its own, bounded as the vertices.
        let num_st = match format {
            MdlFormat::Id => numverts,
            MdlFormat::Raven => {
                let count = word(header_word::NUM_ST_VERTS);
                usize::try_from(count)
                    .ok()
                    .filter(|_| !checked || count <= MDL_MAX_VERTS)
                    .ok_or(MdlError::BadStVertCount { count })?
            }
        };
        // Grown as read, never sized from the header: a count with no file behind it, which
        // MDL-1.12 lets past 2000, fails on the bytes it lacks rather than allocating them.
        let mut stverts = Vec::new();
        for _ in 0..num_st {
            stverts.push(StVert {
                onseam: cursor.int()?,
                s: cursor.int()?,
                t: cursor.int()?,
            });
        }
        let numtris = usize::try_from(header.numtris).unwrap_or(0);
        let mut triangles = Vec::new();
        for triangle in 0..numtris {
            let facesfront = cursor.int()?;
            let mut index = |below: usize, error: MdlError| {
                let value = rules.index(format, &mut cursor)?;
                usize::try_from(value)
                    .ok()
                    .filter(|&value| value < below)
                    .ok_or(error)
            };
            let mut vertindex = [0_usize; TRIANGLE_CORNERS];
            for vertex in &mut vertindex {
                *vertex = index(numverts, MdlError::BadVertexIndex { triangle })?;
            }
            let stindex = match format {
                MdlFormat::Id => vertindex,
                MdlFormat::Raven => {
                    let mut stindex = [0_usize; TRIANGLE_CORNERS];
                    for st in &mut stindex {
                        *st = index(num_st, MdlError::BadStIndex { triangle })?;
                    }
                    stindex
                }
            };
            triangles.push(Triangle {
                facesfront,
                vertindex,
                stindex,
            });
        }
        let numframes = frame_count()?;
        let mut frames = Vec::new();
        for _ in 0..numframes {
            let frame_type = cursor.int()?;
            frames.push(if frame_type == MDL_FRAME_SINGLE {
                MdlFrameEntry::Single(mod_load_alias_frame(&mut cursor, numverts)?)
            } else {
                mod_load_alias_group(&mut cursor, frame_type, numverts, limits)?
            });
        }
        Ok(Self {
            header,
            skins,
            stverts,
            triangles,
            frames,
            format,
            end: cursor.pos(),
        })
    }

    /// The size the loader keeps: `size * (1.0 / 11.0)`, the product in double stored in a
    /// float (MDL-1.6).
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "spec MDL-1.6: id stores the double product in a float"
    )]
    pub fn size(&self) -> f32 {
        (f64::from(self.header.size) * MDL_SIZE_RATIO) as f32
    }

    /// Every alias model's bounds, `mins` then `maxs` (MDL-1.7).
    #[must_use]
    pub const fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        ([-16.0; 3], [16.0; 3])
    }

    /// Hexen II's bounds of the model, `mins` then `maxs`, as uHexen2's GL loader keeps them
    /// (`gl_model.c`, `Mod_LoadAliasModel`): every vertex of every pose, a group's frames
    /// included, placed by [`Mdl::position`], from [`MDL_H2_BOUNDS_START`], widened by
    /// [`MDL_H2_BOUNDS_MARGIN`] on each side. Implements H2-10.5.
    #[must_use]
    pub fn hexen2_bounds(&self) -> ([f32; 3], [f32; 3]) {
        let (mins, maxs) = self.pose_bounds();
        (
            mins.map(|min| min - MDL_H2_BOUNDS_MARGIN),
            maxs.map(|max| max + MDL_H2_BOUNDS_MARGIN),
        )
    }

    /// The box that holds every vertex of every pose, placed by [`Mdl::position`]. A model with no
    /// vertex has the box that starts from [`MDL_H2_BOUNDS_START`].
    #[must_use]
    pub fn pose_bounds(&self) -> ([f32; 3], [f32; 3]) {
        let mut mins: [f32; 3] = std::array::from_fn(|_| MDL_H2_BOUNDS_START);
        let mut maxs: [f32; 3] = std::array::from_fn(|_| -MDL_H2_BOUNDS_START);
        let poses = self.frames.iter().flat_map(|entry| match entry {
            MdlFrameEntry::Single(frame) => std::slice::from_ref(frame),
            MdlFrameEntry::Group { frames, .. } => frames.as_slice(),
        });
        let verts = usize::try_from(self.header.numverts).unwrap_or(0);
        for pose in poses {
            for vertex in (0..verts).map_while(|index| pose.vertex(index)) {
                let out = self.position(vertex);
                for ((min, max), value) in mins.iter_mut().zip(maxs.iter_mut()).zip(out) {
                    // H2-10.5: `if (aliasmins[i] > out[i]) aliasmins[i] = out[i];`.
                    if *min > value {
                        *min = value;
                    }
                    if *max < value {
                        *max = value;
                    }
                }
            }
        }
        (mins, maxs)
    }

    /// A vertex's position in the model: `v * scale + scale_origin` on each axis, in single
    /// precision (MDL-5.3).
    #[must_use]
    pub fn position(&self, vertex: TriVertX) -> [f32; 3] {
        let mut out = [0.0; 3];
        for (((value, step), scale), origin) in out
            .iter_mut()
            .zip(vertex.v)
            .zip(self.header.scale)
            .zip(self.header.scale_origin)
        {
            *value = f32::from(step) * scale + origin;
        }
        out
    }

    /// The `s` a triangle uses for one of its vertices: moved right by `skinwidth / 2` for a
    /// seam vertex of a triangle that does not face front (MDL-3.2).
    #[must_use]
    pub fn skin_s(&self, triangle: &Triangle, corner: usize) -> Option<i32> {
        let vertex = self.stverts.get(*triangle.stindex.get(corner)?)?;
        let half = self.header.skinwidth.checked_div(2).unwrap_or(0);
        if vertex.onseam != 0 && triangle.facesfront == 0 {
            Some(vertex.s.wrapping_add(half))
        } else {
            Some(vertex.s)
        }
    }

    /// Every frame vertex whose normal index is past the 162-entry table, as (entry, frame
    /// in the entry, vertex) (MDL-5.3).
    #[must_use]
    pub fn bad_normals(&self) -> Vec<(usize, usize, usize)> {
        let mut out = Vec::new();
        for (entry, frames) in self.frames.iter().enumerate() {
            let frames: Vec<&MdlFrame<'_>> = match frames {
                MdlFrameEntry::Single(frame) => vec![frame],
                MdlFrameEntry::Group { frames, .. } => frames.iter().collect(),
            };
            for (index, frame) in frames.into_iter().enumerate() {
                for vertex in 0..frame.vertex_count() {
                    if frame
                        .vertex(vertex)
                        .is_some_and(|found| found.lightnormalindex >= MDL_NUMVERTEXNORMALS)
                    {
                        out.push((entry, index, vertex));
                    }
                }
            }
        }
        out
    }

    /// The limits of GLQuake's loader the model exceeds (MDL-1.8).
    #[must_use]
    pub fn gl_limits(&self) -> Vec<GlLimit> {
        let poses: usize = self
            .frames
            .iter()
            .map(|entry| match entry {
                MdlFrameEntry::Single(_) => 1,
                MdlFrameEntry::Group { frames, .. } => frames.len(),
            })
            .sum();
        let mut out = Vec::new();
        if self.header.numverts > MDL_GL_MAX_VERTS {
            out.push(GlLimit::Vertices);
        }
        if self.header.numskins > MDL_GL_MAX_SKINS {
            out.push(GlLimit::Skins);
        }
        if self.header.numtris > MDL_GL_MAX_TRIS {
            out.push(GlLimit::Triangles);
        }
        if poses > MDL_GL_MAX_POSES {
            out.push(GlLimit::Poses);
        }
        out
    }
}

/// id's `Mod_LoadAliasSkinGroup` (MDL-2.3 to MDL-2.5).
fn mod_load_alias_skin_group<'a>(
    cursor: &mut Cursor<'a>,
    skin_type: i32,
    skinsize: usize,
    limits: IdLimits,
) -> Result<MdlSkin<'a>, MdlError> {
    let stored = cursor.int()?;
    let numskins = count(stored, MdlError::InvalidSkinGroupCount { count: stored })?;
    let intervals = limits.intervals(cursor, numskins, MdlError::SkinInterval)?;
    let mut skins = Vec::new();
    for _ in 0..numskins {
        skins.push(cursor.take(skinsize)?);
    }
    Ok(MdlSkin::Group {
        skin_type,
        intervals,
        skins,
    })
}

/// id's `Mod_LoadAliasFrame` (MDL-5.2).
fn mod_load_alias_frame<'a>(
    cursor: &mut Cursor<'a>,
    numverts: usize,
) -> Result<MdlFrame<'a>, MdlError> {
    let header = cursor.take(MDL_FRAME_HEADER_SIZE)?;
    let raw_name: [u8; MDL_FRAME_NAME_SIZE] = read_array(header, 8).unwrap_or_default();
    let name_len = raw_name
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(MDL_FRAME_NAME_SIZE);
    let verts = cursor.take(numverts.saturating_mul(4))?;
    Ok(MdlFrame {
        bboxmin: TriVertX::read(header, 0),
        bboxmax: TriVertX::read(header, 4),
        name: raw_name.get(..name_len).unwrap_or_default().to_vec(),
        raw_name,
        verts,
    })
}

/// id's `Mod_LoadAliasGroup` (MDL-5.4 to MDL-5.6).
fn mod_load_alias_group<'a>(
    cursor: &mut Cursor<'a>,
    frame_type: i32,
    numverts: usize,
    limits: IdLimits,
) -> Result<MdlFrameEntry<'a>, MdlError> {
    let header = cursor.take(MDL_GROUP_HEADER_SIZE)?;
    let stored = le_i32(header, 0).unwrap_or_default();
    let numframes = count(stored, MdlError::InvalidFrameGroupCount { count: stored })?;
    let intervals = limits.intervals(cursor, numframes, MdlError::FrameInterval)?;
    let mut frames = Vec::new();
    for _ in 0..numframes {
        frames.push(mod_load_alias_frame(cursor, numverts)?);
    }
    Ok(MdlFrameEntry::Group {
        frame_type,
        bboxmin: TriVertX::read(header, 4),
        bboxmax: TriVertX::read(header, 8),
        intervals,
        frames,
    })
}

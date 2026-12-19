// SPDX-License-Identifier: GPL-3.0-or-later

//! The light compiler (P6-06, L-22, L-23, `docs/spec/light.md`): each face's lightmaps from
//! the map's lights, written into the BSP's lighting lump with each face's styles and offset,
//! and coloured light in a `.lit` file beside it.
//!
//! [`Light::run`] takes the BSP and gives the lit BSP, the `.lit` when the light has a colour,
//! and the warnings `light` prints. It has `qs-map-bsp`'s two dialects (LIGHT-1.11):
//!
//! - The id dialect is id's `light` (LIGHT-1 to LIGHT-6), its lightmaps held to it byte for
//!   byte: this crate's `entities`, `face`, `trace` and `lump` modules, written from the spec,
//!   which was written from id's source.
//! - The extended dialect, the default, is ericw-tools' `light` (LIGHT-8 to LIGHT-20):
//!   sunlight, the sky dome, surface lights, minimum light, phong shading, dirt and bounce,
//!   with shadows cast by brush models, fences and glass. It is the `extended` module, ported
//!   from ericw-tools' `light/` (ADR-0025, ADR-0027). [`Light::run_with`] gives it what a BSP
//!   compiler writes beside the BSP for light ([`Sidecars`]) and the game's palette.
//!
//! The fast mode takes one sample per luxel; the full mode, `-extra`, four (LIGHT-1.3,
//! LIGHT-8.2). Faces are lit on every thread the machine has and written in face order, so
//! the result is the one a single thread gives (LIGHT-1.5).

mod entities;
mod extended;
mod face;
mod lump;
mod preview;
mod trace;

use core::fmt;
use std::path::{Path, PathBuf};

use qs_bsp::{Bsp, BspFormat, BspLoader, BspVersion};
pub use qs_map_bsp::{Dialect, LeafKind, SurfaceFlags};

use crate::entities::Entities;
pub use crate::face::FaceId;
use crate::face::Scene;
use crate::lump::Colour;
use crate::trace::Tree;

pub use crate::entities::EntityId;
pub use crate::extended::options::{
    DebugMode, EmissiveQuality, FilePriority, LightOptions, LightgridFormat, LitOutput, LuxOutput,
    OptionError, Switch, VisApprox,
};
pub use crate::extended::{
    CONTENT_EXTENSION, Extras, LIGHTS_RAD, RAD_EXTENSION, RadFile, RadFiles, SidecarFile, Sidecars,
    TEXINFO_EXTENSION,
};
#[cfg(test)]
pub(crate) use crate::lump::LIGHT_MAX_MAP_LIGHTING;
pub use crate::preview::{Cone, LightPreview};

/// The style of an unused lightmap slot (LIGHT-5.1).
pub(crate) const NO_STYLE: u8 = 255;
/// The axes of a point, and the channels of a colour.
pub(crate) const AXES: usize = 3;
/// A point or direction, or a colour's red, green and blue, as ericw-tools' `qvec3f` holds
/// both.
pub(crate) use qs_units::{Axis, Bounds, Vec3};
/// A colour as bytes.
pub(crate) type Rgb = [u8; AXES];

/// How many samples a luxel takes (LIGHT-1.3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sampling {
    /// One per luxel: `light`'s default.
    #[default]
    Fast,
    /// Four, each two by two averaged: `light -extra`.
    Extra,
    /// Sixteen, four by four: `light -extra4`, in the extended dialect (LIGHT-9.12).
    Extra4,
}

/// Which C library's `rand` scatters a sun's penumbra and a light's `_deviance`
/// (LIGHT-14.5): ericw-tools draws from the library it is built with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Jitter {
    /// glibc's, as ericw-tools draws on Linux.
    #[default]
    Glibc,
    /// The BSDs' and macOS's.
    Bsd,
}

/// How much of the extended dialect's lighting is done (LIGHT-8.8, MAP-13, MAP-14).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Finish {
    /// All of it: the final light.
    #[default]
    Final,
    /// The quick light, for playing a map at once: everything but dirt and bounce, the two
    /// that cost the most.
    Quick,
}

/// `scaledist`, `scalecos` and `rangescale` (LIGHT-1.2).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    /// `-dist`: how much a light's distance counts.
    pub dist: f32,
    /// How much the angle of incidence counts; `light` has no option for it.
    pub cos: f32,
    /// `-range`: what a sample's light is scaled by before it is a byte.
    pub range: f32,
}

/// `LIGHT_SCALEDIST` (LIGHT-1.2).
pub(crate) const LIGHT_SCALEDIST: f32 = 1.0;
/// `LIGHT_SCALECOS` (LIGHT-1.2).
pub(crate) const LIGHT_SCALECOS: f32 = 0.5;
/// `LIGHT_RANGESCALE` (LIGHT-1.2).
pub(crate) const LIGHT_RANGESCALE: f32 = 0.5;

impl Default for Scale {
    fn default() -> Self {
        Self {
            dist: LIGHT_SCALEDIST,
            cos: LIGHT_SCALECOS,
            range: LIGHT_RANGESCALE,
        }
    }
}

/// What stops `light`, as its errors read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LightError {
    /// `LoadEntities: found <token> when expecting {` (LIGHT-2.7).
    ExpectedBrace {
        /// The token found.
        found: Vec<u8>,
    },
    /// `LoadEntities: MAX_MAP_ENTITIES`, in the id dialect (LIGHT-2.7, LIGHT-1.11).
    TooManyEntities,
    /// `LoadEntities: EOF without closing brace` (LIGHT-2.7).
    Unclosed,
    /// `LoadEntities: closing brace without data` (LIGHT-2.7).
    NoValue,
    /// `LoadEntities: not 3 values for origin` (LIGHT-2.3).
    Origin,
    /// `Bad light style <n> (must be 0-254)` (LIGHT-2.3).
    BadStyle {
        /// The style read.
        style: i32,
    },
    /// More than 32 names given switchable styles (LIGHT-2.4).
    TooManySwitched,
    /// `Texture axis perpendicular to face` (LIGHT-3.6).
    TextureAxis {
        /// The face.
        face: FaceId,
    },
    /// `Bad surface extents` (LIGHT-3.2).
    Extents {
        /// The face.
        face: FaceId,
    },
    /// `GetFileSpace: overrun` in the id dialect; in the extended one, a lightmap whose offset
    /// does not fit `lightofs` (LIGHT-1.5, LIGHT-1.11).
    Overrun,
    /// `Entity text too long`, in the id dialect (LIGHT-1.6, LIGHT-1.11).
    EntityTextTooLong,
    /// A key and value too long for `light`'s 128-byte line, in the id dialect (LIGHT-2.8).
    PairTooLong {
        /// The key.
        key: String,
    },
    /// `WorldEnt() failed to get worldspawn`: the first entity is not the worldspawn, in the
    /// extended dialect (LIGHT-8.10).
    NoWorldspawn,
    /// `Too many unique light targetnames (max=<n>)`, in the extended dialect (LIGHT-10.2).
    TooManyStyles {
        /// The first style that may not be given.
        max: i32,
    },
    /// `Couldn't find entity for model *<n>`, in the extended dialect (LIGHT-9.7).
    NoEntityForModel {
        /// The model.
        model: usize,
    },
    /// `FindDebugFace: f == NULL`: `-debugface` with no face nearest it (LIGHT-22.2).
    NoDebugFace,
    /// `Q_assert(s_builtPhongCaches) failed.`: `-exportobj` with `-onlyents`, which works
    /// out no corner's normal (LIGHT-22.5).
    NoVertexNormals,
    /// A file beside the BSP, `<map>.texinfo.json` or `<map>.content.json`, is not what
    /// ericw-tools' qbsp writes (LIGHT-9.8, LIGHT-9.9).
    Sidecar(SidecarFile),
    /// `lightmap scale is 0 or negative`: the world's `_lightmap_scale`, in the extended
    /// dialect (LIGHT-12.9).
    LightmapScale,
    /// `Unsupported fov: <n>. Expected a value in [1..179] range.`: a light's `_project_fov`,
    /// in the extended dialect (LIGHT-10.11).
    ProjectFov {
        /// The light's entity.
        entity: EntityId,
    },
    /// A setting of `light`'s that stops it: a second debug mode, or `-debugneighbours` with
    /// no `-debugface`, from the command line or the worldspawn (LIGHT-9.12).
    Option(OptionError),
    /// `-extra4` asked of the id dialect, whose `light` samples once or four times
    /// (LIGHT-1.3).
    IdExtra4,
    /// `no light data, but litonly was specified`: `-litonly` on a BSP with no lighting
    /// (LIGHT-18.15).
    LitOnlyUnlit,
    /// `<file>: EOF inside quoted token`, in the extended dialect (LIGHT-8.10).
    QuotedEof {
        /// The text the string is in.
        of: EntityText,
        /// The line it is on.
        line: usize,
    },
    /// A line of a surface lights file whose colour is not three numbers: `std::stod` throws
    /// and `light` stops (LIGHT-16.6).
    RadColour {
        /// The file.
        of: EntityText,
    },
    /// The BSP cannot be read or is a format `light` does not write.
    Format,
    /// A thread could not be run.
    Thread,
}

impl fmt::Display for LightError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ExpectedBrace { found } => write!(
                f,
                "LoadEntities: found {} when expecting {{",
                String::from_utf8_lossy(found)
            ),
            Self::TooManyEntities => f.write_str("LoadEntities: MAX_MAP_ENTITIES"),
            Self::Unclosed => f.write_str("LoadEntities: EOF without closing brace"),
            Self::NoValue => f.write_str("LoadEntities: closing brace without data"),
            Self::Origin => f.write_str("LoadEntities: not 3 values for origin"),
            Self::BadStyle { style } => write!(f, "Bad light style {style} (must be 0-254)"),
            Self::TooManySwitched => f.write_str("more than 32 switchable light styles"),
            Self::TextureAxis { face } => {
                write!(
                    f,
                    "Texture axis perpendicular to face (face {})",
                    face.index()
                )
            }
            Self::Extents { face } => {
                write!(f, "Bad surface extents (face {})", face.index())
            }
            Self::Overrun => f.write_str("GetFileSpace: overrun"),
            Self::LitOnlyUnlit => f.write_str("no light data, but litonly was specified"),
            Self::QuotedEof { of, line } => write!(f, "{of}:{line}: EOF inside quoted token"),
            Self::RadColour { of } => {
                write!(f, "{of}: a surface light's colour is not three numbers")
            }
            Self::EntityTextTooLong => f.write_str("Entity text too long"),
            Self::PairTooLong { key } => {
                write!(f, "the pair of key {key} is too long for id's light")
            }
            Self::NoWorldspawn => f.write_str("WorldEnt() failed to get worldspawn"),
            Self::TooManyStyles { max } => {
                write!(f, "Too many unique light targetnames (max={max})")
            }
            Self::NoEntityForModel { model } => {
                write!(f, "Couldn't find entity for model *{model}.")
            }
            Self::NoDebugFace => f.write_str("FindDebugFace: f == NULL"),
            Self::NoVertexNormals => {
                f.write_str("light/phong.cc:277: Q_assert(s_builtPhongCaches) failed.")
            }
            Self::Sidecar(SidecarFile::Texinfo) => {
                f.write_str("the .texinfo.json beside the BSP cannot be read")
            }
            Self::Sidecar(SidecarFile::Content) => {
                f.write_str("the .content.json beside the BSP cannot be read")
            }
            Self::LightmapScale => f.write_str("lightmap scale is 0 or negative"),
            Self::ProjectFov { entity } => write!(
                f,
                "Unsupported fov of the light that is entity {}. Expected a value in [1..179] \
                 range.",
                entity.index()
            ),
            Self::Option(error) => error.fmt(f),
            Self::IdExtra4 => f.write_str("id's light has no -extra4"),
            Self::Format => f.write_str("the BSP cannot be lit"),
            Self::Thread => f.write_str("a light thread could not be run"),
        }
    }
}

impl std::error::Error for LightError {}

/// Which bound a setting's value passed (LIGHT-9.13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    /// Its least.
    Minimum,
    /// Its most.
    Maximum,
}

/// How a face's lightmaps that do not fit are told of: a warning, or a note when BSPX lumps
/// are written to hold them (`IsOutputtingSupplementaryData`, LIGHT-18.13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    /// `WARNING:`.
    Warning,
    /// `INFO:`.
    Info,
}

/// A text ericw-tools' `light` reads entities from, as its messages name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityText {
    /// The BSP's entity lump.
    EntityLump,
    /// `lights.rad`, the surface lights file for every map (LIGHT-16.6).
    LightsRad,
    /// `<map>.rad`, the map's own (LIGHT-16.6).
    MapRad,
    /// The file `-radlights` or the worldspawn's `_radlights` names (LIGHT-16.6).
    Radlights,
}

impl fmt::Display for EntityText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::EntityLump => "the BSP's entities",
            Self::LightsRad => "lights.rad",
            Self::MapRad => "the map's .rad",
            Self::Radlights => "the radlights file",
        })
    }
}

/// What `light` warns of and carries on past.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LightWarning {
    /// `WARNING: entity at (x,y,z) (<class>) has unmatched target` (LIGHT-2.5).
    UnmatchedTarget {
        /// The entity's origin, each coordinate truncated.
        origin: [i32; 3],
        /// Its classname.
        classname: String,
    },
    /// `WARNING: Too many light styles on a face` (LIGHT-4.5).
    TooManyStyles,
    /// `WARNING: a face has exceeded max light style id (<max>). ...`, or its `INFO:` when
    /// BSPX lumps are written: a style past 255 is not kept, in the extended dialect
    /// (LIGHT-18.13).
    StyleIdOverflow {
        /// The highest style the face could have.
        max: u16,
        notice: Notice,
    },
    /// `WARNING: a face has exceeded max light styles (<max>). ...`, or its `INFO:` when
    /// BSPX lumps are written, in the extended dialect (LIGHT-18.13).
    StylesOverflow {
        /// The most styles the face holds.
        max: usize,
        notice: Notice,
    },
    /// `WARNING: styles per face <used> exceeds compiler-set max styles <max>; use
    /// `-facestyles` if you need more.` (LIGHT-18.9).
    StylesPerFace {
        /// The most styles a face's BSPX entry has.
        used: usize,
        /// `-facestyles`.
        max: i32,
    },
    /// `WARNING: '<name>': <value> is less than minimum value <bound>.`, or `greater than
    /// maximum`: a setting held to its bounds, in the extended dialect (LIGHT-9.13).
    OutOfRange {
        /// The setting's first name.
        name: String,
        /// The value given.
        value: String,
        /// Which bound it passed.
        limit: Limit,
        /// The bound, the value it is given.
        bound: String,
    },
    /// `WARNING: -gate value greater than 1 may cause artifacts` (LIGHT-9.12).
    GateAboveOne,
    /// `WARNING: worldspawn key <key> has invalid value of "<value>"`, in the extended dialect
    /// (LIGHT-9.14).
    InvalidWorldKey {
        /// The key.
        key: String,
        /// Its value.
        value: String,
    },
    /// `WARNING: light has "_project_texture" "<name>", but this texture was not found`, in
    /// the extended dialect (LIGHT-10.11).
    ProjectTextureMissing {
        /// The texture's name.
        texture: String,
    },
    /// `WARNING: <entity> has empty key/value "<key>" "<value>"`, in the extended dialect
    /// (LIGHT-9.15).
    EmptyKeyValue {
        /// The entity's classname.
        classname: String,
        /// The key.
        key: String,
        /// Its value.
        value: String,
    },
    /// `WARNING: lightmap_scale should be _lightmap_scale` (LIGHT-9.15).
    LightmapScaleKey,
    /// `WARNING: _falloff is currently only supported on linear (delay 0) lights`
    /// (LIGHT-9.15).
    FalloffNotLinear {
        /// The light's classname.
        classname: String,
        /// Its origin.
        at: String,
    },
    /// `WARNING: unknown delay <n> on <class> at [<origin>]` (LIGHT-9.15).
    UnknownDelay {
        /// The light's classname.
        classname: String,
        /// Its origin.
        at: String,
    },
    /// `WARNING: sun missing target, entity origin used.` (LIGHT-9.15).
    SunMissingTarget,
    /// `WARNING: couldn't nudge light out of solid at <origin>` (LIGHT-9.15).
    LightInSolid {
        /// The light's origin.
        at: String,
    },
    /// `WARNING: no faces found with texture <name> (qbsp may have been run with .wad's
    /// missing?)` (LIGHT-9.15).
    SurfaceTextureMissing {
        /// The `_surface` texture's name.
        texture: String,
    },
    /// `FindDebugFace: dumping face <n> (texture '<name>' model <m>)` (LIGHT-22.2).
    DebugFace {
        /// The face nearest `-debugface`.
        face: usize,
        /// Its texture's name.
        texture: String,
        /// Its model, none for a face of none.
        model: Option<usize>,
    },
    /// `FindDebugVert: dumping vert <n> at <point>` (LIGHT-22.2).
    DebugVert {
        /// The vertex nearest `-debugvert`.
        vertex: usize,
        /// Where it is, as `{fmt}` writes it.
        at: String,
    },
    /// `wrote face <n>'s sample points (<w>x<h>) to calcpoints.map` (LIGHT-22.3).
    CalcPointsWritten {
        /// The face.
        face: usize,
        /// Its samples across.
        width: usize,
        /// Its samples down.
        height: usize,
    },
    /// `PrintFaceInfo`'s lines: the face's texture, axes, corners and normals (LIGHT-22.3).
    FaceInfo {
        /// The lines.
        text: String,
    },
    /// `WARNING: Extended texinfo flags in <file> does not match bsp, ignoring`, or the leaf
    /// contents' file (LIGHT-9.11).
    SidecarMismatch(SidecarFile),
    /// `WARNING: <file>: escaped double-quote at end of string` (LIGHT-8.10).
    EscapedQuoteAtEnd {
        /// The text the string is in.
        of: EntityText,
        /// The line it is on.
        line: usize,
    },
    /// `WARNING: <file>: Unrecognised string escape - \<c>` (LIGHT-8.10).
    UnknownEscape {
        /// The text the string is in.
        of: EntityText,
        /// The line it is on.
        line: usize,
        /// The byte after the backslash.
        escape: u8,
    },
    /// `Unable to read surface lights file <name>`: the file `-radlights` names is not there
    /// (LIGHT-16.6).
    RadlightsUnreadable {
        /// The name it was given.
        name: String,
    },
}

impl fmt::Display for LightWarning {
    #[expect(
        clippy::too_many_lines,
        reason = "one arm a message, each as light writes it, read as one table"
    )]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnmatchedTarget {
                origin: [x, y, z],
                classname,
            } => write!(
                f,
                "WARNING: entity at ({x},{y},{z}) ({classname}) has unmatched target"
            ),
            Self::TooManyStyles => f.write_str("WARNING: Too many light styles on a face"),
            Self::StyleIdOverflow {
                max,
                notice: Notice::Info,
            } => write!(
                f,
                "INFO: a face has exceeded max light style id ({max});\n LMSTYLE16 will be \
                 output to hold the non-truncated data.\n Use -verbose to find which faces."
            ),
            Self::StyleIdOverflow {
                max,
                notice: Notice::Warning,
            } => write!(
                f,
                "WARNING: a face has exceeded max light style id ({max}). Use -verbose to find \
                 which faces."
            ),
            Self::StylesOverflow {
                max,
                notice: Notice::Info,
            } => write!(
                f,
                "INFO: a face has exceeded max light styles ({max});\n LMSTYLE/LMSTYLE16 will \
                 be output to hold the non-truncated data.\n Use -verbose to find which faces."
            ),
            Self::StylesOverflow {
                max,
                notice: Notice::Warning,
            } => write!(
                f,
                "WARNING: a face has exceeded max light styles ({max}). Use -verbose to find \
                 which faces."
            ),
            Self::StylesPerFace { used, max } => write!(
                f,
                "WARNING: styles per face {used} exceeds compiler-set max styles {max}; use \
                 `-facestyles` if you need more."
            ),
            Self::InvalidWorldKey { key, value } => {
                write!(
                    f,
                    "WARNING: worldspawn key {key} has invalid value of \"{value}\""
                )
            }
            Self::ProjectTextureMissing { texture } => write!(
                f,
                "WARNING: light has \"_project_texture\" \"{texture}\", but this texture was not \
                 found"
            ),
            Self::EmptyKeyValue {
                classname,
                key,
                value,
            } => write!(
                f,
                "WARNING: {classname} has empty key/value \"{key}\" \"{value}\""
            ),
            Self::OutOfRange {
                name,
                value,
                limit: Limit::Minimum,
                bound,
            } => write!(
                f,
                "WARNING: '{name}': {value} is less than minimum value {bound}."
            ),
            Self::OutOfRange {
                name,
                value,
                limit: Limit::Maximum,
                bound,
            } => write!(
                f,
                "WARNING: '{name}': {value} is greater than maximum value {bound}."
            ),
            Self::GateAboveOne => {
                f.write_str("WARNING: -gate value greater than 1 may cause artifacts")
            }
            Self::LightmapScaleKey => {
                f.write_str("WARNING: lightmap_scale should be _lightmap_scale")
            }
            Self::FalloffNotLinear { classname, at } => write!(
                f,
                "WARNING: _falloff is currently only supported on linear (delay 0) lights: \
                 {classname} at [{at}]"
            ),
            Self::UnknownDelay { classname, at } => {
                write!(f, "WARNING: unknown delay on {classname} at [{at}]")
            }
            Self::SunMissingTarget => {
                f.write_str("WARNING: sun missing target, entity origin used.")
            }
            Self::LightInSolid { at } => {
                write!(f, "WARNING: couldn't nudge light out of solid at {at}")
            }
            Self::SurfaceTextureMissing { texture } => write!(
                f,
                "WARNING: no faces found with texture {texture} (qbsp may have been run with \
                 .wad's missing?)"
            ),
            Self::DebugFace {
                face,
                texture,
                model,
            } => {
                let model = model.map_or_else(|| "-1".to_owned(), |m| m.to_string());
                write!(
                    f,
                    "FindDebugFace: dumping face {face} (texture '{texture}' model {model})"
                )
            }
            Self::DebugVert { vertex, at } => {
                write!(f, "FindDebugVert: dumping vert {vertex} at {at}")
            }
            Self::CalcPointsWritten {
                face,
                width,
                height,
            } => write!(
                f,
                "wrote face {face}'s sample points ({width}x{height}) to calcpoints.map"
            ),
            Self::FaceInfo { text } => f.write_str(text.trim_end_matches('\n')),
            Self::SidecarMismatch(SidecarFile::Texinfo) => f.write_str(
                "WARNING: Extended texinfo flags in the .texinfo.json do not match the bsp, \
                 ignoring",
            ),
            Self::SidecarMismatch(SidecarFile::Content) => {
                f.write_str("WARNING: the .content.json does not match the bsp's leaves, ignoring")
            }
            Self::EscapedQuoteAtEnd { of, line } => {
                write!(
                    f,
                    "WARNING: {of}:{line}: escaped double-quote at end of string"
                )
            }
            Self::UnknownEscape { of, line, escape } => write!(
                f,
                "WARNING: {of}:{line}: Unrecognised string escape - \\{}",
                char::from(*escape)
            ),
            Self::RadlightsUnreadable { name } => {
                write!(f, "Unable to read surface lights file {name}")
            }
        }
    }
}

/// A lit map: the BSP, its `.lit` when a light is coloured, and the warnings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lighted {
    /// The BSP with its lighting, styles and entities.
    pub bsp: Vec<u8>,
    /// The `.lit` file's bytes, when any light is not white (LIGHT-6.5). With `-onlyents`
    /// none, and a `.lit` already beside the BSP is kept (LIGHT-18.16).
    pub lit: Option<Vec<u8>>,
    /// The `.lux` file's bytes, the direction of each luxel's light, when `-lux` asks for it
    /// (LIGHT-18.14).
    pub lux: Option<Vec<u8>>,
    /// What `light` warned of, in the order it prints them.
    pub warnings: Vec<LightWarning>,
    /// How many names were given switchable styles (`<n> switchable light styles`).
    pub switchable: usize,
    /// The files a debug option writes beside the BSP.
    pub debug_files: Vec<DebugFile>,
}

/// A file a debug option writes beside the BSP.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DebugFile {
    /// Which file it is, which names it.
    pub kind: DebugFileKind,
    /// Its bytes.
    pub bytes: Vec<u8>,
}

/// The files the debug options write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugFileKind {
    /// `-debug_lightgrid_octree`: the light grid's octree leaves as boxes in a portal file
    /// (LIGHT-21.4).
    OctreePortals,
    /// `-surflight_dump`: the lights put over surface lights' faces, as a `.map`
    /// (LIGHT-22.4).
    SurfaceLights,
    /// `-exportobj` and `-phongdebug_obj`: the world's faces with their normals, as an `.obj`
    /// (LIGHT-22.5).
    Obj,
    /// `-debugface`: the face's sample points as lights in a `.map` (LIGHT-22.3).
    CalcPoints,
}

impl DebugFileKind {
    /// The file's path for the BSP at `bsp`: the BSP's with its extension replaced, its stem
    /// and `-surflights.map`, or `calcpoints.map` beside it.
    #[must_use]
    pub fn path_beside(self, bsp: &Path) -> PathBuf {
        match self {
            Self::OctreePortals => bsp.with_extension("octree.prt"),
            Self::Obj => bsp.with_extension("obj"),
            Self::SurfaceLights => {
                let mut name = bsp.file_stem().unwrap_or_default().to_os_string();
                name.push("-surflights.map");
                bsp.with_file_name(name)
            }
            Self::CalcPoints => bsp.with_file_name("calcpoints.map"),
        }
    }
}

/// The light compiler.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Light {
    sampling: Sampling,
    scale: Scale,
    dialect: Dialect,
    jitter: Jitter,
    finish: Finish,
    options: LightOptions,
    game: BspFormat,
}

impl Light {
    /// A compiler that samples by `sampling`, with `light`'s default scales.
    #[must_use]
    pub fn new(sampling: Sampling) -> Self {
        Self {
            sampling,
            scale: Scale::default(),
            dialect: Dialect::default(),
            jitter: Jitter::default(),
            finish: Finish::default(),
            options: LightOptions::default(),
            game: BspFormat::Quake,
        }
    }

    /// The compiler for the game whose maps are of the format `game`: a Hexen II map's models
    /// are read as Hexen II's (H2-31.3).
    #[must_use]
    pub fn for_game(self, game: BspFormat) -> Self {
        Self { game, ..self }
    }

    /// The compiler with `light`'s command line, `options`, read into each lighting's
    /// settings before the worldspawn's keys, in the extended dialect (LIGHT-9.12).
    #[must_use]
    pub fn with_options(self, options: LightOptions) -> Self {
        Self { options, ..self }
    }

    /// The compiler doing as much of the extended dialect's lighting as `finish` says
    /// (LIGHT-8.8).
    #[must_use]
    pub fn with_finish(self, finish: Finish) -> Self {
        Self { finish, ..self }
    }

    /// The compiler scattering by `jitter`'s sequence (LIGHT-14.5).
    #[must_use]
    pub fn with_jitter(self, jitter: Jitter) -> Self {
        Self { jitter, ..self }
    }

    /// The compiler with `scale` instead of the defaults.
    #[must_use]
    pub fn with_scale(self, scale: Scale) -> Self {
        Self { scale, ..self }
    }

    /// The compiler in `dialect`: id's fixed tables, or only the format's limits (LIGHT-1.11).
    #[must_use]
    pub fn with_dialect(self, dialect: Dialect) -> Self {
        Self { dialect, ..self }
    }

    /// The BSP `bsp` lit (LIGHT-1 to LIGHT-6).
    ///
    /// # Errors
    ///
    /// The [`LightError`] `light` stops with, or [`LightError::Format`] for a BSP that cannot
    /// be read.
    pub fn run(&self, bsp: &[u8]) -> Result<Lighted, LightError> {
        self.run_with(bsp, Extras::default())
    }

    /// The BSP `bsp` lit, the extended dialect with what `extras` gives it besides: the
    /// texinfos' lighting flags from the BSP compiler, and the palette (LIGHT-8, LIGHT-9.8).
    ///
    /// # Errors
    ///
    /// As [`Light::run`].
    pub fn run_with(&self, bsp: &[u8], extras: Extras<'_>) -> Result<Lighted, LightError> {
        // The faces' old lighting is not read: `light` overwrites it (LIGHT-1.1).
        let unlit = lump::without_lighting(bsp)?;
        let read = Bsp::read_format(&unlit, BspLoader::FitzQuake, self.game, &[])
            .map_err(|_| LightError::Format)?;
        if read.version == BspVersion::Valve {
            return Err(LightError::Format);
        }
        if self.dialect == Dialect::Extended {
            return self.run_extended(bsp, &read, extras);
        }
        if self.sampling == Sampling::Extra4 {
            return Err(LightError::IdExtra4);
        }
        let mut warnings = Vec::new();
        let entities = Entities::read(read.entity_lump, self.dialect, &mut warnings)?;
        let colour = if entities.all.iter().any(|e| e.is_light() && e.is_coloured()) {
            Colour::Coloured
        } else {
            Colour::White
        };
        let tree = Tree::new(&read);
        let scene = Scene {
            bsp: &read,
            tree: &tree,
            entities: &entities,
            sampling: self.sampling,
            scale: self.scale,
            colour,
        };
        let faces = scene.lit_faces()?;
        let mut lit = Vec::with_capacity(faces.len());
        for (face, face_warnings) in faces {
            warnings.extend(face_warnings);
            lit.push(face);
        }
        let text = entities.written(self.dialect)?;
        let out = lump::written(bsp, &read, &lit, &text, colour, self.dialect)?;
        Ok(Lighted {
            bsp: out.bsp,
            lit: out.lit,
            lux: None,
            warnings,
            switchable: entities.switched(),
            debug_files: Vec::new(),
        })
    }
}

/// A `double` stored as a `float`, as C converts on assignment.
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec LIGHT-1.1: light keeps every coordinate and amount as a float"
)]
pub(crate) const fn to_f32(value: f64) -> f32 {
    value as f32
}

#[cfg(test)]
mod tests;

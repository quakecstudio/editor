// SPDX-License-Identifier: GPL-3.0-or-later

//! Writing a BSP29 or `BSP2` file (BSP-23): the header, then the lumps in the order id's
//! `WriteBSPFile` writes them, each padded to four bytes, from records laid out as BSP-1 to
//! BSP-15 read them, or BSP-17's for `BSP2`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::fmt;

use crate::{
    BSP_BSP2_VERSION, BSP_HEADER_LUMPS, BSP_HEADER_SIZE, BSP_HEADNODE_SLOTS, BSP_MAXLIGHTMAPS,
    BSP_NUM_AMBIENTS, BSP_VERSION, LumpId,
};

/// The head nodes a Quake model is written with, `MAX_MAP_HULLS` in id's `bspfile.h`
/// (BSP-15.1).
const QUAKE_HEADNODES: usize = 4;

/// The lumps' numbers in the header (BSP-1.1).
const LUMP_ENTITIES: usize = 0;
const LUMP_PLANES: usize = 1;
const LUMP_TEXTURES: usize = 2;
const LUMP_VERTEXES: usize = 3;
const LUMP_VISIBILITY: usize = 4;
const LUMP_NODES: usize = 5;
const LUMP_TEXINFO: usize = 6;
const LUMP_FACES: usize = 7;
const LUMP_LIGHTING: usize = 8;
const LUMP_CLIPNODES: usize = 9;
const LUMP_LEAFS: usize = 10;
const LUMP_MARKSURFACES: usize = 11;
const LUMP_EDGES: usize = 12;
const LUMP_SURFEDGES: usize = 13;
const LUMP_MODELS: usize = 14;
/// What each lump's length is padded to a multiple of (BSP-23.2).
const LUMP_ALIGN: usize = 4;
/// The bytes of a header entry: its offset and length.
const LUMP_ENTRY: usize = 8;

/// A plane as the file stores it (BSP-3.1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DiskPlane {
    /// The unit normal.
    pub normal: [f32; 3],
    /// The distance from the origin.
    pub dist: f32,
    /// `PLANE_X` to `PLANE_ANYZ` (BSP-3.2).
    pub plane_type: i32,
}

/// The layout a file is written in (BSP-23.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BspFormat {
    /// Version 29, id's (BSP-1 to BSP-15).
    #[default]
    Bsp29,
    /// `BSP2`: 32-bit fields and float bounds (BSP-17).
    Bsp2,
}

/// A node (BSP-7.1, BSP-17), its fields as wide as `BSP2`'s.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DiskNode {
    /// Its plane.
    pub planenum: i32,
    /// Its children: a node, or `-(leaf + 1)` (BSP-7.2).
    pub children: [i32; 2],
    /// Its bounds; BSP29 stores each as a 16-bit integer, truncated toward zero.
    pub mins: [f32; 3],
    /// Its bounds; BSP29 stores each as a 16-bit integer, truncated toward zero.
    pub maxs: [f32; 3],
    /// Its first face.
    pub firstface: u32,
    /// Its faces.
    pub numfaces: u32,
}

/// A clip node (BSP-11.1, BSP-17).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiskClipNode {
    /// Its plane.
    pub planenum: i32,
    /// Its children: a clip node, or a contents value.
    pub children: [i32; 2],
}

/// A texinfo as the file stores it (BSP-8.1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DiskTexinfo {
    /// The s and t axes and offsets.
    pub vecs: [[f32; 4]; 2],
    /// The texture slot.
    pub miptex: i32,
    /// `TEX_SPECIAL` or 0.
    pub flags: i32,
}

/// A face (BSP-9.1, BSP-17).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiskFace {
    /// Its plane.
    pub planenum: i32,
    /// 1 when it faces away from its plane.
    pub side: i32,
    /// Its first surfedge.
    pub firstedge: i32,
    /// Its surfedges.
    pub numedges: i32,
    /// Its texinfo.
    pub texinfo: i32,
    /// Its light styles, 255 for unused slots.
    pub styles: [u8; BSP_MAXLIGHTMAPS],
    /// Its lightmaps' offset, -1 for none.
    pub lightofs: i32,
}

/// A leaf (BSP-12, BSP-17).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DiskLeaf {
    /// `CONTENTS_` value.
    pub contents: i32,
    /// Its visibility row's offset, -1 for none.
    pub visofs: i32,
    /// Its bounds; BSP29 stores each as a 16-bit integer, truncated toward zero.
    pub mins: [f32; 3],
    /// Its bounds; BSP29 stores each as a 16-bit integer, truncated toward zero.
    pub maxs: [f32; 3],
    /// Its first marksurface.
    pub firstmarksurface: u32,
    /// Its marksurfaces.
    pub nummarksurfaces: u32,
    /// The ambient sound levels.
    pub ambient_level: [u8; BSP_NUM_AMBIENTS],
}

/// A model as the file stores it (BSP-15).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DiskModel {
    /// Its bounds.
    pub mins: [f32; 3],
    /// Its bounds.
    pub maxs: [f32; 3],
    /// Its origin.
    pub origin: [f32; 3],
    /// The head node of each hull: Quake's maps write the first four, Hexen II's all eight
    /// (BSP-15.1, H2-31.1).
    pub headnode: [i32; BSP_HEADNODE_SLOTS],
    /// Its leaves, the shared solid leaf not counted.
    pub visleafs: i32,
    /// Its first face.
    pub firstface: i32,
    /// Its faces.
    pub numfaces: i32,
}

/// Why a BSP could not be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BspWriteError {
    /// The file would be larger than a signed 32-bit offset reaches (BSP-23.3).
    TooLarge,
    /// A value of the lump does not fit BSP29's 16-bit field (BSP-23.5).
    TooWide(LumpId),
}

impl fmt::Display for BspWriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => f.write_str("the BSP would be larger than 2 GiB"),
            Self::TooWide(lump) => {
                write!(
                    f,
                    "a value of the {lump:?} lump does not fit BSP29's 16 bits"
                )
            }
        }
    }
}

impl core::error::Error for BspWriteError {}

/// Every lump of a BSP file, as records.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BspFile {
    /// The entity text, its NUL included (BSP-2).
    pub entities: Vec<u8>,
    /// The planes.
    pub planes: Vec<DiskPlane>,
    /// The textures lump's bytes (BSP-4).
    pub textures: Vec<u8>,
    /// The vertexes.
    pub vertexes: Vec<[f32; 3]>,
    /// The visibility lump's bytes (BSP-6).
    pub visibility: Vec<u8>,
    /// The nodes.
    pub nodes: Vec<DiskNode>,
    /// The texinfo.
    pub texinfo: Vec<DiskTexinfo>,
    /// The faces.
    pub faces: Vec<DiskFace>,
    /// The lighting lump's bytes (BSP-10).
    pub lighting: Vec<u8>,
    /// The clip nodes.
    pub clipnodes: Vec<DiskClipNode>,
    /// The leaves.
    pub leafs: Vec<DiskLeaf>,
    /// The marksurfaces.
    pub marksurfaces: Vec<u32>,
    /// The edges, each two vertexes.
    pub edges: Vec<[u32; 2]>,
    /// The surfedges.
    pub surfedges: Vec<i32>,
    /// The models.
    pub models: Vec<DiskModel>,
    /// The game whose models the file holds: Quake's of four head nodes, or Hexen II's of
    /// eight (H2-31.1).
    pub game: crate::BspFormat,
}

/// What a BSP file holds, counted (ENGT-5.4): each lump's records, or bytes for the lumps of
/// bytes, the world's `visleafs`, and the largest extent of a face that is not `TEX_SPECIAL`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BspCounts {
    /// Models, the world's first.
    pub models: usize,
    /// Entities of the entity text: each `{` outside a quoted string, as `COM_Parse` reads
    /// the text (BSP-2).
    pub entities: usize,
    /// Bytes of entity text, its NUL included.
    pub entity_text: usize,
    /// Planes.
    pub planes: usize,
    /// Nodes.
    pub nodes: usize,
    /// Clipnodes.
    pub clipnodes: usize,
    /// Leaves.
    pub leafs: usize,
    /// The world model's `visleafs`; 0 with no model.
    pub visleafs: usize,
    /// Vertexes.
    pub vertexes: usize,
    /// Faces.
    pub faces: usize,
    /// Marksurfaces.
    pub marksurfaces: usize,
    /// Texinfo.
    pub texinfo: usize,
    /// Edges.
    pub edges: usize,
    /// Surfedges.
    pub surfedges: usize,
    /// Textures: the textures lump's count (BSP-4.1); 0 for an empty lump.
    pub textures: usize,
    /// Bytes of lighting.
    pub lighting: usize,
    /// Bytes of visibility.
    pub visibility: usize,
    /// The largest extent, in texels, on either axis, of a face that is not `TEX_SPECIAL`,
    /// as WinQuake's `CalcSurfaceExtents` computes it (BSP-9.7, BSP-9.10 to BSP-9.14), read
    /// as an unsigned 16-bit value: an extent the engine's `short` wraps negative counts as
    /// the 32768 or more it is.
    pub face_extent: usize,
    /// The same as the FitzQuake lineage computes it (BSP-20.8, BSP-20.9).
    pub fitz_face_extent: usize,
}

impl BspFile {
    /// Its counts (ENGT-5.4).
    #[must_use]
    pub fn counts(&self) -> BspCounts {
        let textures = self
            .textures
            .get(..core::mem::size_of::<i32>())
            .and_then(|count| <[u8; 4]>::try_from(count).ok())
            .map(i32::from_le_bytes)
            .and_then(|count| usize::try_from(count).ok())
            .unwrap_or(0);
        BspCounts {
            models: self.models.len(),
            entities: entity_count(&self.entities),
            entity_text: self.entities.len(),
            planes: self.planes.len(),
            nodes: self.nodes.len(),
            clipnodes: self.clipnodes.len(),
            leafs: self.leafs.len(),
            visleafs: self
                .models
                .first()
                .and_then(|world| usize::try_from(world.visleafs).ok())
                .unwrap_or(0),
            vertexes: self.vertexes.len(),
            faces: self.faces.len(),
            marksurfaces: self.marksurfaces.len(),
            texinfo: self.texinfo.len(),
            edges: self.edges.len(),
            surfedges: self.surfedges.len(),
            textures,
            lighting: self.lighting.len(),
            visibility: self.visibility.len(),
            face_extent: self.largest_extent(crate::BspLoader::WinQuake),
            fitz_face_extent: self.largest_extent(crate::BspLoader::FitzQuake),
        }
    }

    /// The vertices of face `face`, in order, through its surfedges (BSP-9.2, BSP-14.2): those
    /// it names that the file holds.
    fn face_vertices(&self, face: &DiskFace) -> Vec<[f32; 3]> {
        let first = usize::try_from(face.firstedge).unwrap_or(0);
        let count = usize::try_from(face.numedges).unwrap_or(0);
        self.surfedges
            .iter()
            .skip(first)
            .take(count)
            .filter_map(|&surfedge| {
                let edge = self
                    .edges
                    .get(usize::try_from(surfedge.unsigned_abs()).ok()?)?;
                let vertex = if surfedge >= 0 { edge[0] } else { edge[1] };
                self.vertexes.get(usize::try_from(vertex).ok()?).copied()
            })
            .collect()
    }

    /// The largest extent of a face that is not `TEX_SPECIAL`, by `loader`'s rule.
    fn largest_extent(&self, loader: crate::BspLoader) -> usize {
        let mut largest = 0;
        for face in &self.faces {
            let Some(texinfo) = usize::try_from(face.texinfo)
                .ok()
                .and_then(|n| self.texinfo.get(n))
            else {
                continue;
            };
            if texinfo.flags & crate::BSP_TEX_SPECIAL != 0 {
                continue;
            }
            let (_, extents) = loader.surface_extents(texinfo.vecs, &self.face_vertices(face));
            for extent in extents {
                largest = largest.max(usize::from(extent.cast_unsigned()));
            }
        }
        largest
    }

    /// The models lump: each model's bounds, origin, head nodes and counts, the same in BSP29
    /// and `BSP2`, with Quake's four head nodes or Hexen II's eight (BSP-15.1, H2-31.1).
    fn model_lump(&self) -> Vec<u8> {
        let headnodes = match self.game {
            crate::BspFormat::Quake => QUAKE_HEADNODES,
            crate::BspFormat::Hexen2 => BSP_HEADNODE_SLOTS,
        };
        let mut out = Vec::new();
        for model in &self.models {
            let floats = model.mins.iter().chain(&model.maxs).chain(&model.origin);
            for value in floats {
                out.extend_from_slice(&value.to_le_bytes());
            }
            let counts = [model.visleafs, model.firstface, model.numfaces];
            for value in model.headnode.iter().take(headnodes).chain(&counts) {
                out.extend_from_slice(&value.to_le_bytes());
            }
        }
        out
    }

    /// The file's bytes in `format`.
    ///
    /// Implements BSP-23: the version, then planes, leafs, vertexes, nodes, texinfo, faces,
    /// clipnodes, marksurfaces, surfedges, edges, models, lighting, visibility, entities and
    /// textures, each lump's bytes followed by NUL bytes to a multiple of four.
    ///
    /// # Errors
    ///
    /// [`BspWriteError::TooLarge`] when an offset or length would not fit 32 signed bits, and
    /// [`BspWriteError::TooWide`] when a BSP29 field cannot hold its value.
    pub fn to_bytes(&self, format: BspFormat) -> Result<Vec<u8>, BspWriteError> {
        let marksurfaces: Vec<Marksurface> =
            self.marksurfaces.iter().map(|&m| Marksurface(m)).collect();
        let lumps: [(usize, Vec<u8>); BSP_HEADER_LUMPS] = [
            (LUMP_PLANES, records(&self.planes, format)?),
            (LUMP_LEAFS, records(&self.leafs, format)?),
            (LUMP_VERTEXES, records(&self.vertexes, format)?),
            (LUMP_NODES, records(&self.nodes, format)?),
            (LUMP_TEXINFO, records(&self.texinfo, format)?),
            (LUMP_FACES, records(&self.faces, format)?),
            (LUMP_CLIPNODES, records(&self.clipnodes, format)?),
            (LUMP_MARKSURFACES, records(&marksurfaces, format)?),
            (LUMP_SURFEDGES, records(&self.surfedges, format)?),
            (LUMP_EDGES, records(&self.edges, format)?),
            (LUMP_MODELS, self.model_lump()),
            (LUMP_LIGHTING, self.lighting.clone()),
            (LUMP_VISIBILITY, self.visibility.clone()),
            (LUMP_ENTITIES, self.entities.clone()),
            (LUMP_TEXTURES, self.textures.clone()),
        ];
        let mut out = vec![0_u8; BSP_HEADER_SIZE];
        if let Some(version) = out.get_mut(..LUMP_ALIGN) {
            let number = match format {
                BspFormat::Bsp29 => BSP_VERSION,
                BspFormat::Bsp2 => BSP_BSP2_VERSION,
            };
            version.copy_from_slice(&number.to_le_bytes());
        }
        for (number, data) in lumps {
            let offset = offset_field(out.len())?;
            let length = offset_field(data.len())?;
            out.extend_from_slice(&data);
            while !out.len().is_multiple_of(LUMP_ALIGN) {
                out.push(0);
            }
            let entry = number
                .checked_mul(LUMP_ENTRY)
                .and_then(|at| at.checked_add(LUMP_ALIGN))
                .ok_or(BspWriteError::TooLarge)?;
            if let Some(slot) = out.get_mut(entry..entry.saturating_add(LUMP_ENTRY)) {
                let mut both = [0_u8; LUMP_ENTRY];
                for (to, from) in both
                    .iter_mut()
                    .zip(offset.to_le_bytes().into_iter().chain(length.to_le_bytes()))
                {
                    *to = from;
                }
                slot.copy_from_slice(&both);
            }
        }
        offset_field(out.len())?;
        Ok(out)
    }
}

impl crate::Bsp<'_> {
    /// Its counts (ENGT-5.4), as it was read: each face's extent is the one its loader computed,
    /// so both extents are that loader's.
    #[must_use]
    pub fn counts(&self) -> BspCounts {
        let mut face_extent = 0;
        for face in &self.faces {
            let special = self
                .texinfo
                .get(face.texinfo)
                .is_none_or(|texinfo| texinfo.flags & crate::BSP_TEX_SPECIAL != 0);
            if special {
                continue;
            }
            for extent in face.extents {
                face_extent = face_extent.max(usize::from(extent.cast_unsigned()));
            }
        }
        BspCounts {
            models: self.models.len(),
            entities: entity_count(self.entity_lump),
            entity_text: self
                .lumps
                .get(LUMP_ENTITIES)
                .map_or(0, |lump| usize::try_from(lump.filelen).unwrap_or(0)),
            planes: self.planes.len(),
            nodes: self.nodes.len(),
            clipnodes: self.clipnodes.len(),
            leafs: self.leafs.len(),
            visleafs: self
                .models
                .first()
                .and_then(|world| usize::try_from(world.visleafs).ok())
                .unwrap_or(0),
            vertexes: self.vertexes.len(),
            faces: self.faces.len(),
            marksurfaces: self.marksurfaces.len(),
            texinfo: self.texinfo.len(),
            edges: self.edges.len(),
            surfedges: self.surfedges.len(),
            textures: self.textures.len(),
            lighting: self.lighting.len(),
            visibility: self.visibility.len(),
            face_extent,
            fitz_face_extent: face_extent,
        }
    }
}

/// The entities of entity text: each `{` outside a quoted string.
fn entity_count(text: &[u8]) -> usize {
    let mut quoted = false;
    let mut count = 0_usize;
    for &byte in text {
        match byte {
            b'"' => quoted = !quoted,
            b'{' if !quoted => count = count.saturating_add(1),
            _ => {}
        }
    }
    count
}

/// Little-endian records in one of the formats.
trait Record {
    /// Appends the record; BSP29's narrower fields refuse a value they cannot hold.
    fn put(&self, format: BspFormat, out: &mut Vec<u8>) -> Result<(), BspWriteError>;
}

/// The bytes a record is written into, in a format, with the lump to blame.
struct Put<'a> {
    out: &'a mut Vec<u8>,
    format: BspFormat,
    lump: LumpId,
}

impl Put<'_> {
    fn bytes(&mut self, bytes: &[u8]) {
        self.out.extend_from_slice(bytes);
    }

    fn floats(&mut self, values: &[f32]) {
        for value in values {
            self.bytes(&value.to_le_bytes());
        }
    }

    fn ints(&mut self, values: &[i32]) {
        for value in values {
            self.bytes(&value.to_le_bytes());
        }
    }

    /// A signed field: 16 bits in BSP29, 32 in `BSP2` (BSP-17.2).
    fn signed(&mut self, values: &[i32]) -> Result<(), BspWriteError> {
        for &value in values {
            match self.format {
                BspFormat::Bsp29 => {
                    let narrow =
                        i16::try_from(value).map_err(|_| BspWriteError::TooWide(self.lump))?;
                    self.bytes(&narrow.to_le_bytes());
                }
                BspFormat::Bsp2 => self.bytes(&value.to_le_bytes()),
            }
        }
        Ok(())
    }

    /// An unsigned field: 16 bits in BSP29, 32 in `BSP2` (BSP-17.3).
    fn unsigned(&mut self, values: &[u32]) -> Result<(), BspWriteError> {
        for &value in values {
            match self.format {
                BspFormat::Bsp29 => {
                    let narrow =
                        u16::try_from(value).map_err(|_| BspWriteError::TooWide(self.lump))?;
                    self.bytes(&narrow.to_le_bytes());
                }
                BspFormat::Bsp2 => self.bytes(&value.to_le_bytes()),
            }
        }
        Ok(())
    }

    /// Node or leaf bounds: 16-bit integers truncated toward zero in BSP29, refused when the
    /// truncated value does not fit, floats in `BSP2` (BSP-17.4, BSP-23.5).
    #[expect(
        clippy::cast_possible_truncation,
        reason = "spec BSP-23.5: BSP29 bounds are the floats assigned to shorts, toward zero"
    )]
    fn bounds(&mut self, values: &[f32]) -> Result<(), BspWriteError> {
        let range = f32::from(i16::MIN)..=f32::from(i16::MAX);
        for &value in values {
            match self.format {
                BspFormat::Bsp29 if range.contains(&value.trunc()) => {
                    self.bytes(&(value as i16).to_le_bytes());
                }
                BspFormat::Bsp29 => return Err(BspWriteError::TooWide(self.lump)),
                BspFormat::Bsp2 => self.bytes(&value.to_le_bytes()),
            }
        }
        Ok(())
    }
}

impl Record for DiskPlane {
    fn put(&self, format: BspFormat, out: &mut Vec<u8>) -> Result<(), BspWriteError> {
        let mut put = Put {
            out,
            format,
            lump: LumpId::Planes,
        };
        put.floats(&self.normal);
        put.floats(&[self.dist]);
        put.ints(&[self.plane_type]);
        Ok(())
    }
}

impl Record for [f32; 3] {
    fn put(&self, format: BspFormat, out: &mut Vec<u8>) -> Result<(), BspWriteError> {
        Put {
            out,
            format,
            lump: LumpId::Vertexes,
        }
        .floats(self);
        Ok(())
    }
}

impl Record for DiskNode {
    fn put(&self, format: BspFormat, out: &mut Vec<u8>) -> Result<(), BspWriteError> {
        let mut put = Put {
            out,
            format,
            lump: LumpId::Nodes,
        };
        put.ints(&[self.planenum]);
        put.signed(&self.children)?;
        put.bounds(&self.mins)?;
        put.bounds(&self.maxs)?;
        put.unsigned(&[self.firstface, self.numfaces])
    }
}

impl Record for DiskTexinfo {
    fn put(&self, format: BspFormat, out: &mut Vec<u8>) -> Result<(), BspWriteError> {
        let mut put = Put {
            out,
            format,
            lump: LumpId::Texinfo,
        };
        for axis in &self.vecs {
            put.floats(axis);
        }
        put.ints(&[self.miptex, self.flags]);
        Ok(())
    }
}

impl Record for DiskFace {
    fn put(&self, format: BspFormat, out: &mut Vec<u8>) -> Result<(), BspWriteError> {
        let mut put = Put {
            out,
            format,
            lump: LumpId::Faces,
        };
        put.signed(&[self.planenum, self.side])?;
        put.ints(&[self.firstedge]);
        put.signed(&[self.numedges, self.texinfo])?;
        put.bytes(&self.styles);
        put.ints(&[self.lightofs]);
        Ok(())
    }
}

impl Record for DiskClipNode {
    fn put(&self, format: BspFormat, out: &mut Vec<u8>) -> Result<(), BspWriteError> {
        let mut put = Put {
            out,
            format,
            lump: LumpId::Clipnodes,
        };
        put.ints(&[self.planenum]);
        put.signed(&self.children)
    }
}

impl Record for DiskLeaf {
    fn put(&self, format: BspFormat, out: &mut Vec<u8>) -> Result<(), BspWriteError> {
        let mut put = Put {
            out,
            format,
            lump: LumpId::Leafs,
        };
        put.ints(&[self.contents, self.visofs]);
        put.bounds(&self.mins)?;
        put.bounds(&self.maxs)?;
        put.unsigned(&[self.firstmarksurface, self.nummarksurfaces])?;
        put.bytes(&self.ambient_level);
        Ok(())
    }
}

/// A marksurface entry.
struct Marksurface(u32);

impl Record for Marksurface {
    fn put(&self, format: BspFormat, out: &mut Vec<u8>) -> Result<(), BspWriteError> {
        Put {
            out,
            format,
            lump: LumpId::Marksurfaces,
        }
        .unsigned(&[self.0])
    }
}

impl Record for [u32; 2] {
    fn put(&self, format: BspFormat, out: &mut Vec<u8>) -> Result<(), BspWriteError> {
        Put {
            out,
            format,
            lump: LumpId::Edges,
        }
        .unsigned(self)
    }
}

impl Record for i32 {
    fn put(&self, format: BspFormat, out: &mut Vec<u8>) -> Result<(), BspWriteError> {
        Put {
            out,
            format,
            lump: LumpId::Surfedges,
        }
        .ints(&[*self]);
        Ok(())
    }
}

fn records<T: Record>(items: &[T], format: BspFormat) -> Result<Vec<u8>, BspWriteError> {
    let mut out = Vec::new();
    for item in items {
        item.put(format, &mut out)?;
    }
    Ok(out)
}

/// A size or offset as the file's signed 32-bit field (BSP-23.3).
fn offset_field(value: usize) -> Result<i32, BspWriteError> {
    i32::try_from(value).map_err(|_| BspWriteError::TooLarge)
}

#[cfg(test)]
mod tests;

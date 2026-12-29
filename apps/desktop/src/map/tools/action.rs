// SPDX-License-Identifier: GPL-3.0-or-later

//! The brush edits the map editor asks for.

use qs_map::TextureLock;
use qs_map_edit::uv::{FaceRef, UvChoice};
use qs_map_edit::{BrushIndex, EntityIndex, ExtrudeMode, KeepPart, ShapeSpec};
use qs_units::{Axis, DVec3};

use super::BrushRef;
use crate::map::editor::Arrange;

/// A brush edit the map editor asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum BrushAction {
    /// Create a box brush in the world from one corner to the other.
    Create(DVec3, DVec3),
    /// Flip or turn the selected brushes and entities (P7-08).
    Arrange(Arrange),
    /// Add the convex brush around the points (P7-08).
    Hull(Vec<DVec3>),
    /// Put the second texture in the first's place on the brushes, or everywhere (P7-08).
    ReplaceTexture(String, String, Vec<BrushRef>),
    /// Cut a brush by the plane through three points, keeping the parts chosen.
    Clip(EntityIndex, BrushIndex, [DVec3; 3], KeepPart),
    /// Move a corner of a brush from one point to another.
    Vertex(EntityIndex, BrushIndex, DVec3, DVec3),
    /// Subtract a brush from the others of its entity.
    Subtract(EntityIndex, BrushIndex),
    /// Merge brushes of an entity into their hull.
    Merge(EntityIndex, Vec<BrushIndex>),
    /// Delete a brush.
    Delete(EntityIndex, BrushIndex),
    /// Move brushes of an entity by an offset, their textures fixed in the world or not.
    Move(EntityIndex, Vec<BrushIndex>, DVec3, TextureLock),
    /// Set the texture or alignment of every face of brushes of an entity.
    Texture(EntityIndex, Vec<BrushIndex>, TextureChange),
    /// Fill the box from one corner to the other with a shape, in the world.
    Shape(DVec3, DVec3, ShapeSpec),
    /// Fit, justify, flip, reset, snap or adjust the texture of faces (MAP-13).
    Uv(Vec<FaceRef>, UvChoice),
    /// Carry one face's texture alignment onto others (MAP-13.8).
    AlignFaces(FaceRef, Vec<FaceRef>),
    /// Save brushes, each by its entity, and whole entities as the prefab of the name (P6-23).
    SavePrefab(String, Vec<BrushRef>, Vec<EntityIndex>),
    /// Hollow a brush into walls of the thickness (MAP-15.5).
    Hollow(EntityIndex, BrushIndex, f64),
    /// Replace brushes of an entity with the solid all hold (MAP-15.6).
    Intersect(EntityIndex, Vec<BrushIndex>),
    /// Scale brushes of an entity about their middle by factors along x, y and z (MAP-15.2).
    Scale(EntityIndex, Vec<BrushIndex>, DVec3, TextureLock),
    /// Shear brushes of an entity about their middle along an axis by another (MAP-15.2).
    Shear(EntityIndex, Vec<BrushIndex>, Axis, Axis, f64, TextureLock),
    /// Sweep a brush along a path from the origin (MAP-15.4).
    Sweep(EntityIndex, BrushIndex, Vec<DVec3>, TextureLock),
    /// Move a face along its normal (MAP-15.3), in a mode of TrenchBroom's extrude tool (P7-08).
    Extrude(FaceRef, f64, TextureLock, ExtrudeMode),
    /// Split a face by a new vertex the distance out from its middle (MAP-15.8).
    SplitFace(FaceRef, f64),
    /// Move several corners of a brush at once (MAP-15.7).
    Vertices(EntityIndex, BrushIndex, Vec<(DVec3, DVec3)>),
    /// Split an edge by a new vertex the distance out from its middle (MAP-15.8).
    SplitEdge(EntityIndex, BrushIndex, [DVec3; 2], f64),
    /// Chamfer an edge into bevel faces from the distance along its faces (MAP-15.9).
    Chamfer(EntityIndex, BrushIndex, [DVec3; 2], f64, u32),
}

/// What `map.brush_texture` sets; the parts not given are kept (MAP-12).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextureChange {
    /// The texture's name.
    pub texture: Option<String>,
    /// The s and t shift.
    pub shift: Option<[f64; 2]>,
    /// The rotation in degrees.
    pub rotate: Option<f64>,
    /// The s and t scale.
    pub scale: Option<[f64; 2]>,
}

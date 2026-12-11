// SPDX-License-Identifier: GPL-3.0-or-later

//! Brush editing (P6-08, MAP-3): a box created on the grid, a brush clipped by a plane, a
//! vertex moved, a brush subtracted from the others of its entity, brushes merged into their
//! convex hull, and a brush deleted. Each is a `map.*` command with undo, made through
//! `qs-map`'s brush operations, which give only valid brushes; an edit that would not is
//! refused and changes nothing.

use qs_commands::params::ValueSource;
use std::collections::BTreeMap;

use qs_commands::{Command, Outcome, Precondition};
use qs_map::geometry::plane as plane_of;
use qs_map::{Alignment, Brush, BrushError, Entity, Item, MapFile, Surface, TexDef, TextureLock};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{EntityIndex, MapDocument, edit_map};
use crate::{HasMap, MapEditError};

/// What a brush tool answers: the brushes it left of the entity it worked on, so the next tool
/// can name them without listing the entity's brushes again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BrushesEdited {
    /// The entity, by its place in the file.
    pub entity: EntityIndex,
    /// How many brushes the entity has now.
    pub total: usize,
    /// The brushes the tool made or changed, by their places among the entity's brushes
    /// now, in order. None when it only removed brushes, or left every brush as it was: a
    /// move that the grid snaps to nothing, or a texture a brush already has. A tool that
    /// changes how many brushes the entity has moves the places of those after the brush
    /// it worked on, so places answered before it are stale for them.
    pub brushes: Vec<BrushIndex>,
}

/// What tells most brushes apart without comparing them whole: how many faces a brush has
/// and its first face's points, as their bits.
type BrushKey = (usize, Option<[[u64; 3]; 3]>);

impl BrushesEdited {
    /// The key of `brush`.
    fn key(brush: &Brush) -> BrushKey {
        let first = brush
            .faces
            .first()
            .map(|face| face.points().map(|point| point.map(f64::to_bits)));
        (brush.faces.len(), first)
    }

    /// What is left of `entity` whose brushes were `before` and are `after`: the brushes of
    /// `after` that are not brushes of `before`, each brush of `before` standing for one of
    /// `after` at most. The brushes are found by their keys, so the work grows with their
    /// number, not its square.
    fn of(entity: EntityIndex, before: &[&Brush], after: &[&Brush]) -> Self {
        let mut old: BTreeMap<BrushKey, Vec<&Brush>> = BTreeMap::new();
        for brush in before {
            old.entry(Self::key(brush)).or_default().push(brush);
        }
        let mut brushes = Vec::new();
        for (place, brush) in after.iter().enumerate() {
            let same = old.get_mut(&Self::key(brush)).and_then(|alike| {
                let found = alike.iter().position(|was| was == brush)?;
                Some(alike.swap_remove(found))
            });
            if same.is_none() {
                brushes.push(BrushIndex::new(place));
            }
        }
        Self {
            entity,
            total: after.len(),
            brushes,
        }
    }
}

/// The brushes of `entity` in `file`; none for an entity that is not there.
fn brushes_of(file: &MapFile, entity: EntityIndex) -> Vec<&Brush> {
    file.entities
        .get(entity.get())
        .map_or_default(|found| found.brushes().collect())
}

/// Runs a brush tool's `edit` on the open map of `context`, as [`edit_map`] does, and answers
/// what it left of `entity`'s brushes ([`BrushesEdited`]), told from the map as it was, which
/// the undo step keeps.
pub(crate) fn edit_brushes<C: HasMap + 'static>(
    context: &mut C,
    entity: EntityIndex,
    edit: impl FnOnce(&mut MapDocument) -> Result<(), MapEditError>,
) -> Result<Outcome<BrushesEdited, C>, MapEditError> {
    let ((), step) = edit_map(context, edit)?;
    let document = context.map_store().map_mut()?;
    let edited = BrushesEdited::of(
        entity,
        &brushes_of(&step.other.0, entity),
        &brushes_of(&document.file, entity),
    );
    Ok(Outcome::undoable(edited, step))
}

/// The id of `map.brush_create`.
pub const MAP_BRUSH_CREATE: &str = "map.brush_create";

/// The id of the command that adds the convex brush around points (P7-08).
pub const MAP_BRUSH_HULL: &str = "map.brush_hull";

/// The parameters of `map.brush_hull`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BrushHullParams {
    /// The entity to add it to, such as the current layer's; the world when not given.
    #[serde(default)]
    pub entity: Option<EntityIndex>,
    /// The points, each snapped to the grid; the brush is the convex shape around them.
    pub points: Vec<[f64; 3]>,
    /// Its texture; the texture of the map's last brush face when not given.
    #[serde(default)]
    pub texture: Option<String>,
    /// The grid the points snap to, in map units; 16 when not given, 0 for none.
    #[serde(default)]
    pub grid: Option<f64>,
}

/// `map.brush_hull`.
pub(super) struct BrushHull;

impl<C: HasMap + 'static> Command<C> for BrushHull {
    const ID: &'static str = MAP_BRUSH_HULL;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[
        ("entity", ValueSource::Entities),
        ("texture", ValueSource::Textures),
    ];
    const SUMMARY: &'static str = "Adds to the world, or the entity given, the convex brush \
        around points snapped to the grid, with a texture, as TrenchBroom's complex shape tool \
        makes one.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = BrushHullParams;
    type Output = BrushesEdited;
    type Error = MapEditError;

    fn run(
        &self,
        context: &mut C,
        params: BrushHullParams,
    ) -> Result<Outcome<BrushesEdited, C>, MapEditError> {
        let entity = params.entity.unwrap_or(EntityIndex::WORLD);
        edit_brushes(context, entity, |document| {
            document.editable(entity)?;
            let points: Vec<[f64; 3]> = params
                .points
                .iter()
                .map(|p| p.map(|c| snap(c, params.grid)))
                .collect();
            let surface = document.new_surface(params.texture.as_deref());
            let brush = Brush::convex_hull(&points, &surface)?;
            document.entity_mut(entity)?.items.push(Item::Brush(brush));
            Ok(())
        })
    }
}
/// The id of `map.brush_clip`.
pub const MAP_BRUSH_CLIP: &str = "map.brush_clip";
/// The id of `map.brush_vertex`.
pub const MAP_BRUSH_VERTEX: &str = "map.brush_vertex";
/// The id of `map.brush_subtract`.
pub const MAP_BRUSH_SUBTRACT: &str = "map.brush_subtract";
/// The id of `map.brush_merge`.
pub const MAP_BRUSH_MERGE: &str = "map.brush_merge";
/// The id of `map.brush_delete`.
pub const MAP_BRUSH_DELETE: &str = "map.brush_delete";
/// The id of `map.brush_move`.
pub const MAP_BRUSH_MOVE: &str = "map.brush_move";
/// The id of `map.brush_texture`.
pub const MAP_BRUSH_TEXTURE: &str = "map.brush_texture";

/// TrenchBroom's grid, `Grid(4)`: 2^4 units, the step points snap to by default.
pub(super) const DEFAULT_GRID: f64 = 16.0;
/// The texture a new brush takes in a map whose brushes name none.
const DEFAULT_TEXTURE: &[u8] = b"__TB_empty";

/// A brush, by the entity holding it and its place among that entity's brushes, from 0.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct BrushIndex(usize);

impl BrushIndex {
    /// The brush at `index`.
    #[must_use]
    pub const fn new(index: usize) -> Self {
        Self(index)
    }

    /// Its place among its entity's brushes.
    #[must_use]
    pub const fn get(self) -> usize {
        self.0
    }
}

/// Which parts of a clipped brush stay.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Keep {
    /// The part behind the plane, the side its normal points away from.
    #[default]
    Back,
    /// The part in front of it.
    Front,
    /// Both, as two brushes.
    Both,
}

/// The parameters of `map.brush_create`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BrushCreateParams {
    /// The entity to add it to; the world when not given.
    #[serde(default)]
    pub entity: Option<EntityIndex>,
    /// One corner of the box.
    pub min: [f64; 3],
    /// The opposite corner.
    pub max: [f64; 3],
    /// Its texture; the texture of the map's last brush face when not given.
    #[serde(default)]
    pub texture: Option<String>,
    /// The grid the corners snap to, in map units; 16 when not given, 0 for none.
    #[serde(default)]
    pub grid: Option<f64>,
}

/// The parameters of `map.brush_clip`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BrushClipParams {
    /// The entity holding the brush.
    pub entity: EntityIndex,
    /// The brush.
    pub brush: BrushIndex,
    /// Three points on the clipping plane; its normal is `(p0 - p1) x (p2 - p1)`, as a
    /// face's (MAP-3.4).
    pub points: [[f64; 3]; 3],
    /// Which parts stay.
    #[serde(default)]
    pub keep: Keep,
}

/// The parameters of `map.brush_vertex`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BrushVertexParams {
    /// The entity holding the brush.
    pub entity: EntityIndex,
    /// The brush.
    pub brush: BrushIndex,
    /// The vertex.
    pub from: [f64; 3],
    /// Where it goes.
    pub to: [f64; 3],
    /// The grid `to` snaps to; 16 when not given, 0 for none.
    #[serde(default)]
    pub grid: Option<f64>,
}

/// The parameters of `map.brush_subtract` and `map.brush_delete`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BrushParams {
    /// The entity holding the brush.
    pub entity: EntityIndex,
    /// The brush.
    pub brush: BrushIndex,
}

/// The parameters of `map.brush_merge`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BrushMergeParams {
    /// The entity holding the brushes.
    pub entity: EntityIndex,
    /// The brushes, two or more.
    pub brushes: Vec<BrushIndex>,
}

/// Whether a moved brush's textures stay fixed in the world (P6-09, MAP-11.2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Lock {
    /// Texture lock on: the textures stay where they are in the world.
    #[default]
    Locked,
    /// Texture lock off: the textures move with the brush.
    Free,
}

impl From<Lock> for TextureLock {
    fn from(lock: Lock) -> Self {
        match lock {
            Lock::Locked => Self::Locked,
            Lock::Free => Self::Free,
        }
    }
}

/// The parameters of `map.brush_move`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BrushMoveParams {
    /// The entity holding the brushes.
    pub entity: EntityIndex,
    /// The brushes.
    pub brushes: Vec<BrushIndex>,
    /// How far to move them, snapped to the grid.
    pub by: [f64; 3],
    /// Whether their textures stay fixed in the world; locked when not given.
    #[serde(default)]
    pub lock: Lock,
    /// The grid the move snaps to, in map units; 16 when not given, 0 for none.
    #[serde(default)]
    pub grid: Option<f64>,
}

/// The parameters of `map.brush_texture`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BrushTextureParams {
    /// The entity holding the brushes.
    pub entity: EntityIndex,
    /// The brushes, every face of each.
    pub brushes: Vec<BrushIndex>,
    /// The texture to put on them; kept when not given.
    #[serde(default)]
    pub texture: Option<String>,
    /// The s and t shift; kept when not given.
    #[serde(default)]
    pub shift: Option<[f64; 2]>,
    /// The rotation in degrees; kept when not given.
    #[serde(default)]
    pub rotate: Option<f64>,
    /// The s and t scale; kept when not given.
    #[serde(default)]
    pub scale: Option<[f64; 2]>,
}

/// `value` on the grid `grid`, or as it is with no grid.
pub(super) fn snap(value: f64, grid: Option<f64>) -> f64 {
    let grid = grid.unwrap_or(DEFAULT_GRID);
    if grid > 0.0 {
        (value / grid).round() * grid + 0.0
    } else {
        value
    }
}

impl MapDocument {
    /// The brush `brush` of `entity`.
    pub(crate) fn brush(
        &mut self,
        entity: EntityIndex,
        brush: BrushIndex,
    ) -> Result<Brush, MapEditError> {
        let found = self.entity_mut(entity)?;
        let place = found
            .brush_places()
            .get(brush.get())
            .copied()
            .ok_or(MapEditError::NoBrush { entity, brush })?;
        match found.items.get(place) {
            Some(Item::Brush(found)) => Ok(found.clone()),
            Some(Item::Pair(_)) | None => Err(MapEditError::NoBrush { entity, brush }),
        }
    }

    /// Replaces the brush `brush` of `entity` with `with`, none to remove it.
    pub(crate) fn replace_brush(
        &mut self,
        entity: EntityIndex,
        brush: BrushIndex,
        with: Vec<Brush>,
    ) -> Result<(), MapEditError> {
        let found = self.entity_mut(entity)?;
        let place = found
            .brush_places()
            .get(brush.get())
            .copied()
            .ok_or(MapEditError::NoBrush { entity, brush })?;
        let tail = found.items.split_off(place);
        found.items.extend(with.into_iter().map(Item::Brush));
        found.items.extend(tail.into_iter().skip(1));
        Ok(())
    }

    /// The surface a new brush takes: `texture`, else the map's last brush face's.
    pub(super) fn new_surface(&self, texture: Option<&str>) -> Surface {
        let last = self
            .file
            .entities
            .iter()
            .flat_map(Entity::brushes)
            .flat_map(|brush| &brush.faces)
            .last();
        let texdef = last.map_or(
            TexDef::Standard {
                shift: [0.0, 0.0],
                rotate: 0.0,
                scale: [1.0, 1.0],
            },
            |face| *face.texdef(),
        );
        let texture = texture.map_or_else(
            || last.map_or_else(|| DEFAULT_TEXTURE.to_vec(), |f| f.texture().to_vec()),
            |t| t.as_bytes().to_vec(),
        );
        Surface { texture, texdef }
    }
}

impl From<BrushError> for MapEditError {
    fn from(error: BrushError) -> Self {
        Self::Brush { error }
    }
}

/// `map.brush_create`.
pub(super) struct BrushCreate;

impl<C: HasMap + 'static> Command<C> for BrushCreate {
    const ID: &'static str = MAP_BRUSH_CREATE;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[
        ("entity", ValueSource::Entities),
        ("texture", ValueSource::Textures),
    ];
    const SUMMARY: &'static str = "Adds a box brush from two corners, snapped to the grid (16 \
        units unless given), to the world or an entity of the open map, with a texture.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = BrushCreateParams;
    type Output = BrushesEdited;
    type Error = MapEditError;

    fn run(
        &self,
        context: &mut C,
        params: BrushCreateParams,
    ) -> Result<Outcome<BrushesEdited, C>, MapEditError> {
        let entity = params.entity.unwrap_or(EntityIndex::WORLD);
        edit_brushes(context, entity, |document| {
            let corners = [params.min, params.max].map(|p| p.map(|c| snap(c, params.grid)));
            let [a, b] = corners;
            let min = [0, 1, 2].map(|i| {
                a.get(i)
                    .copied()
                    .unwrap_or_default()
                    .min(b.get(i).copied().unwrap_or_default())
            });
            let max = [0, 1, 2].map(|i| {
                a.get(i)
                    .copied()
                    .unwrap_or_default()
                    .max(b.get(i).copied().unwrap_or_default())
            });
            let surface = document.new_surface(params.texture.as_deref());
            let brush = Brush::cuboid(min, max, &surface)?;
            document.entity_mut(entity)?.items.push(Item::Brush(brush));
            Ok(())
        })
    }
}

/// `map.brush_move`.
pub(super) struct BrushMove;

impl<C: HasMap + 'static> Command<C> for BrushMove {
    const ID: &'static str = MAP_BRUSH_MOVE;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("entity", ValueSource::Entities)];
    const SUMMARY: &'static str = "Moves brushes of an entity by an offset snapped to the grid \
        (16 units unless given), their textures fixed in the world unless lock is free.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = BrushMoveParams;
    type Output = BrushesEdited;
    type Error = MapEditError;

    fn run(
        &self,
        context: &mut C,
        params: BrushMoveParams,
    ) -> Result<Outcome<BrushesEdited, C>, MapEditError> {
        let by = params.by.map(|c| snap(c, params.grid));
        edit_brushes(context, params.entity, |document| {
            for &brush in &params.brushes {
                let moved = document
                    .brush(params.entity, brush)?
                    .translated(by, params.lock.into())?;
                document.replace_brush(params.entity, brush, vec![moved])?;
            }
            Ok(())
        })
    }
}

/// `map.brush_texture`.
pub(super) struct BrushTexture;

impl<C: HasMap + 'static> Command<C> for BrushTexture {
    const ID: &'static str = MAP_BRUSH_TEXTURE;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[
        ("entity", ValueSource::Entities),
        ("texture", ValueSource::Textures),
    ];
    const SUMMARY: &'static str = "Sets the texture, shift, rotation or scale of every face of \
        brushes of an entity, keeping what is not given (MAP-12).";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = BrushTextureParams;
    type Output = BrushesEdited;
    type Error = MapEditError;

    fn run(
        &self,
        context: &mut C,
        params: BrushTextureParams,
    ) -> Result<Outcome<BrushesEdited, C>, MapEditError> {
        let alignment = Alignment {
            shift: params.shift,
            rotate: params.rotate,
            scale: params.scale,
        };
        edit_brushes(context, params.entity, |document| {
            for &brush in &params.brushes {
                let mut found = document.brush(params.entity, brush)?;
                for face in &mut found.faces {
                    let texture = params
                        .texture
                        .as_ref()
                        .map_or_else(|| face.texture().to_vec(), |t| t.as_bytes().to_vec());
                    let texdef = face.texdef().aligned(alignment);
                    let points = *face.points();
                    face.set(points, &texture, texdef)
                        .map_err(BrushError::Map)?;
                }
                document.replace_brush(params.entity, brush, vec![found])?;
            }
            Ok(())
        })
    }
}

/// `map.brush_clip`.
pub(super) struct BrushClip;

impl<C: HasMap + 'static> Command<C> for BrushClip {
    const ID: &'static str = MAP_BRUSH_CLIP;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("entity", ValueSource::Entities)];
    const SUMMARY: &'static str = "Clips a brush of the open map by the plane through three \
        points, keeping the part behind it, in front of it, or both as two brushes.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = BrushClipParams;
    type Output = BrushesEdited;
    type Error = MapEditError;

    fn run(
        &self,
        context: &mut C,
        params: BrushClipParams,
    ) -> Result<Outcome<BrushesEdited, C>, MapEditError> {
        edit_brushes(context, params.entity, |document| {
            let brush = document.brush(params.entity, params.brush)?;
            let plane = plane_of(params.points).ok_or(BrushError::Degenerate)?;
            let surface = brush
                .faces
                .first()
                .map(|face| Surface {
                    texture: face.texture().to_vec(),
                    texdef: *face.texdef(),
                })
                .ok_or(BrushError::Degenerate)?;
            let (back, front) = brush.split(plane, &surface)?;
            let kept: Vec<Brush> = match params.keep {
                Keep::Back => back.into_iter().collect(),
                Keep::Front => front.into_iter().collect(),
                Keep::Both => back.into_iter().chain(front).collect(),
            };
            if kept.is_empty() {
                return Err(BrushError::Degenerate.into());
            }
            if kept == [brush] {
                return Err(BrushError::Missed.into());
            }
            document.replace_brush(params.entity, params.brush, kept)
        })
    }
}

/// `map.brush_vertex`.
pub(super) struct BrushVertex;

impl<C: HasMap + 'static> Command<C> for BrushVertex {
    const ID: &'static str = MAP_BRUSH_VERTEX;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("entity", ValueSource::Entities)];
    const SUMMARY: &'static str = "Moves a vertex of a brush of the open map to a point snapped \
        to the grid; the brush becomes the convex hull of its vertices so moved.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = BrushVertexParams;
    type Output = BrushesEdited;
    type Error = MapEditError;

    fn run(
        &self,
        context: &mut C,
        params: BrushVertexParams,
    ) -> Result<Outcome<BrushesEdited, C>, MapEditError> {
        edit_brushes(context, params.entity, |document| {
            let brush = document.brush(params.entity, params.brush)?;
            let to = params.to.map(|c| snap(c, params.grid));
            let moved = brush.move_vertex(params.from, to)?;
            document.replace_brush(params.entity, params.brush, vec![moved])
        })
    }
}

/// `map.brush_subtract`.
pub(super) struct BrushSubtract;

impl<C: HasMap + 'static> Command<C> for BrushSubtract {
    const ID: &'static str = MAP_BRUSH_SUBTRACT;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("entity", ValueSource::Entities)];
    const SUMMARY: &'static str = "Subtracts a brush of the open map from every other brush of \
        its entity, then deletes it: the brushes it overlapped become the parts outside it.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = BrushParams;
    type Output = BrushesEdited;
    type Error = MapEditError;

    fn run(
        &self,
        context: &mut C,
        params: BrushParams,
    ) -> Result<Outcome<BrushesEdited, C>, MapEditError> {
        edit_brushes(context, params.entity, |document| {
            let cutter = document.brush(params.entity, params.brush)?;
            let found = document.entity_mut(params.entity)?;
            let place = found
                .brush_places()
                .get(params.brush.get())
                .copied()
                .ok_or(MapEditError::NoBrush {
                    entity: params.entity,
                    brush: params.brush,
                })?;
            // Each brush is replaced where it stands by its pieces, so the map's text changes
            // only around the brushes the cutter overlaps.
            let mut items = Vec::with_capacity(found.items.len());
            for (index, item) in core::mem::take(&mut found.items).into_iter().enumerate() {
                match item {
                    Item::Brush(_) if index == place => {}
                    Item::Brush(brush) => {
                        items.extend(brush.subtract(&cutter)?.into_iter().map(Item::Brush));
                    }
                    Item::Pair(pair) => items.push(Item::Pair(pair)),
                }
            }
            document.entity_mut(params.entity)?.items = items;
            Ok(())
        })
    }
}

/// `map.brush_merge`.
pub(super) struct BrushMerge;

impl<C: HasMap + 'static> Command<C> for BrushMerge {
    const ID: &'static str = MAP_BRUSH_MERGE;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("entity", ValueSource::Entities)];
    const SUMMARY: &'static str = "Merges two or more brushes of an entity of the open map into \
        their convex hull, which takes the first's place.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = BrushMergeParams;
    type Output = BrushesEdited;
    type Error = MapEditError;

    fn run(
        &self,
        context: &mut C,
        params: BrushMergeParams,
    ) -> Result<Outcome<BrushesEdited, C>, MapEditError> {
        edit_brushes(context, params.entity, |document| {
            let mut indices = params.brushes.clone();
            indices.sort();
            indices.dedup();
            let (Some(&first), true) = (indices.first(), indices.len() > 1) else {
                return Err(BrushError::Degenerate.into());
            };
            let mut brushes = Vec::new();
            for &index in &indices {
                brushes.push(document.brush(params.entity, index)?);
            }
            let (head, rest) = brushes.split_first().ok_or(BrushError::Degenerate)?;
            let others: Vec<&Brush> = rest.iter().collect();
            let merged = head.merge(&others)?;
            for &index in indices.iter().skip(1).rev() {
                document.replace_brush(params.entity, index, Vec::new())?;
            }
            document.replace_brush(params.entity, first, vec![merged])
        })
    }
}

/// `map.brush_delete`.
pub(super) struct BrushDelete;

impl<C: HasMap + 'static> Command<C> for BrushDelete {
    const ID: &'static str = MAP_BRUSH_DELETE;
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("entity", ValueSource::Entities)];
    const SUMMARY: &'static str = "Deletes a brush of an entity of the open map.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Map];
    type Params = BrushParams;
    type Output = BrushesEdited;
    type Error = MapEditError;

    fn run(
        &self,
        context: &mut C,
        params: BrushParams,
    ) -> Result<Outcome<BrushesEdited, C>, MapEditError> {
        edit_brushes(context, params.entity, |document| {
            document.replace_brush(params.entity, params.brush, Vec::new())
        })
    }
}

#[cfg(test)]
mod tests;

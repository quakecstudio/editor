// SPDX-License-Identifier: GPL-3.0-or-later

//! Each brush edit the map editor asks for, run as its `map.brush_*` command.

use qs_map_edit::uv::{FaceAlignParams, FaceUvParams, MAP_FACE_ALIGN, MAP_FACE_UV};
use qs_map_edit::{
    BrushChamferParams, BrushClipParams, BrushCreateParams, BrushExtrudeParams, BrushHollowParams,
    BrushHullParams, BrushIntersectParams, BrushMergeParams, BrushMoveParams, BrushParams,
    BrushScaleParams, BrushShapeParams, BrushShearParams, BrushSplitEdgeParams,
    BrushSplitFaceParams, BrushSweepParams, BrushTextureParams, BrushVertexParams,
    BrushVerticesParams, MAP_BRUSH_CHAMFER, MAP_BRUSH_CLIP, MAP_BRUSH_CREATE, MAP_BRUSH_DELETE,
    MAP_BRUSH_EXTRUDE, MAP_BRUSH_HOLLOW, MAP_BRUSH_HULL, MAP_BRUSH_INTERSECT, MAP_BRUSH_MERGE,
    MAP_BRUSH_MOVE, MAP_BRUSH_SCALE, MAP_BRUSH_SHAPE, MAP_BRUSH_SHEAR, MAP_BRUSH_SPLIT_EDGE,
    MAP_BRUSH_SPLIT_FACE, MAP_BRUSH_SUBTRACT, MAP_BRUSH_SWEEP, MAP_BRUSH_TEXTURE, MAP_BRUSH_VERTEX,
    MAP_BRUSH_VERTICES, MAP_REPLACE_TEXTURE, MAP_SAVE_PREFAB, NewVertex, ReplaceTextureParams,
    SavePrefabParams, VertexMove,
};

use super::MapFeature;
use crate::features::Commands;
use crate::map::tools::BrushAction;
use crate::shell::ShellError;

impl MapFeature {
    /// Runs a brush edit as its `map.brush_*` command, on the commands' grid.
    #[expect(
        clippy::too_many_lines,
        reason = "one arm per brush action, each its command's parameters: one match reads \
                  better whole than split"
    )]
    pub(crate) fn brush_action(
        &mut self,
        commands: &mut Commands<'_>,
        action: BrushAction,
    ) -> Result<serde_json::Value, ShellError> {
        let grid = Some(commands.session().context().layout.map_grid.units());
        // TrenchBroom's current material: the texture chosen in the browser, else the map's
        // last face's.
        let texture = self.map_editor.current_texture();
        // A new brush goes into the current layer's own entity, as TrenchBroom keeps a layer's
        // brushes; the world's for the default layer.
        let layer = self.map_editor.current_layer().map(|(entity, _)| entity);
        match action {
            BrushAction::Create(min, max) => commands.attempt(
                MAP_BRUSH_CREATE,
                &BrushCreateParams {
                    entity: layer,
                    min,
                    max,
                    texture,
                    grid,
                },
            ),
            BrushAction::Clip(entity, brush, points, keep) => commands.attempt(
                MAP_BRUSH_CLIP,
                &BrushClipParams {
                    entity,
                    brush,
                    points,
                    keep,
                },
            ),
            BrushAction::Vertex(entity, brush, from, to) => commands.attempt(
                MAP_BRUSH_VERTEX,
                &BrushVertexParams {
                    entity,
                    brush,
                    from,
                    to,
                    // The view has snapped the corner across its plane and keeps its height.
                    grid: Some(0.0),
                },
            ),
            BrushAction::Subtract(entity, brush) => {
                commands.attempt(MAP_BRUSH_SUBTRACT, &BrushParams { entity, brush })
            }
            BrushAction::Merge(entity, brushes) => {
                commands.attempt(MAP_BRUSH_MERGE, &BrushMergeParams { entity, brushes })
            }
            BrushAction::Delete(entity, brush) => {
                commands.attempt(MAP_BRUSH_DELETE, &BrushParams { entity, brush })
            }
            BrushAction::Move(entity, brushes, by, lock) => commands.attempt(
                MAP_BRUSH_MOVE,
                &BrushMoveParams {
                    entity,
                    brushes,
                    by,
                    lock,
                    // The view has snapped the move to the grid.
                    grid: Some(0.0),
                },
            ),
            BrushAction::Texture(entity, brushes, change) => commands.attempt(
                MAP_BRUSH_TEXTURE,
                &BrushTextureParams {
                    entity,
                    brushes,
                    texture: change.texture,
                    shift: change.shift,
                    rotate: change.rotate,
                    scale: change.scale,
                },
            ),
            BrushAction::Uv(faces, edit) => {
                commands.attempt(MAP_FACE_UV, &FaceUvParams { faces, edit })
            }
            BrushAction::AlignFaces(from, to) => {
                commands.attempt(MAP_FACE_ALIGN, &FaceAlignParams { from, to })
            }
            BrushAction::SavePrefab(name, brushes, entities) => {
                let saved = commands.attempt::<_, serde_json::Value>(
                    MAP_SAVE_PREFAB,
                    &SavePrefabParams {
                        name,
                        brushes,
                        entities,
                        grid,
                    },
                );
                // The browser lists the new prefab.
                saved.and_then(|_| self.list_prefabs(commands))
            }
            BrushAction::Shape(min, max, shape) => commands.attempt(
                MAP_BRUSH_SHAPE,
                &BrushShapeParams {
                    entity: layer,
                    min,
                    max,
                    shape,
                    texture,
                    grid,
                },
            ),
            BrushAction::Hollow(entity, brush, wall) => commands.attempt(
                MAP_BRUSH_HOLLOW,
                &BrushHollowParams {
                    entity,
                    brush,
                    wall,
                },
            ),
            BrushAction::Intersect(entity, brushes) => commands.attempt(
                MAP_BRUSH_INTERSECT,
                &BrushIntersectParams { entity, brushes },
            ),
            BrushAction::Scale(entity, brushes, factors, lock) => commands.attempt(
                MAP_BRUSH_SCALE,
                &BrushScaleParams {
                    entity,
                    brushes,
                    factors,
                    about: None,
                    lock,
                },
            ),
            BrushAction::Shear(entity, brushes, along, by, factor, lock) => commands.attempt(
                MAP_BRUSH_SHEAR,
                &BrushShearParams {
                    entity,
                    brushes,
                    along,
                    by,
                    factor,
                    about: None,
                    lock,
                },
            ),
            BrushAction::Sweep(entity, brush, path, lock) => commands.attempt(
                MAP_BRUSH_SWEEP,
                &BrushSweepParams {
                    entity,
                    brush,
                    path,
                    lock,
                    grid,
                },
            ),
            BrushAction::Extrude(face, by, lock, mode) => commands.attempt(
                MAP_BRUSH_EXTRUDE,
                &BrushExtrudeParams {
                    face,
                    by,
                    lock,
                    // The distance is the one typed in the panel, or snapped by the drag.
                    grid: Some(0.0),
                    mode,
                },
            ),
            BrushAction::Arrange(arrange) => Self::arrange(commands, arrange),
            BrushAction::Hull(points) => commands.attempt(
                MAP_BRUSH_HULL,
                &BrushHullParams {
                    entity: layer,
                    points,
                    texture,
                    grid,
                },
            ),
            BrushAction::ReplaceTexture(from, to, brushes) => commands.attempt(
                MAP_REPLACE_TEXTURE,
                &ReplaceTextureParams { from, to, brushes },
            ),
            BrushAction::SplitFace(face, by) => commands.attempt(
                MAP_BRUSH_SPLIT_FACE,
                &BrushSplitFaceParams {
                    face,
                    at: NewVertex::Out { by },
                },
            ),
            BrushAction::Vertices(entity, brush, moves) => commands.attempt(
                MAP_BRUSH_VERTICES,
                &BrushVerticesParams {
                    entity,
                    brush,
                    moves: moves
                        .into_iter()
                        .map(|(from, to)| VertexMove { from, to })
                        .collect(),
                    // The view has snapped the move to the grid.
                    grid: Some(0.0),
                },
            ),
            BrushAction::SplitEdge(entity, brush, edge, by) => commands.attempt(
                MAP_BRUSH_SPLIT_EDGE,
                &BrushSplitEdgeParams {
                    entity,
                    brush,
                    edge,
                    at: NewVertex::Out { by },
                },
            ),
            BrushAction::Chamfer(entity, brush, edge, distance, faces) => commands.attempt(
                MAP_BRUSH_CHAMFER,
                &BrushChamferParams {
                    entity,
                    brush,
                    edge,
                    distance,
                    faces,
                },
            ),
        }
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2011 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, PF_R_RenderScene
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_rmain.c, R_Clear
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_alias.c, BE_GenPolyBatches

//! The scenes of a frame: the one that shows the map, and those that are drawn beside it
//! (FTEMAT-11).

use qs_client::DrawnParts;
use qs_sim::client_program::{Drawing, Polygons, Scene, Shape, Visibility};

use super::batches::{Batch, Forced, Seen, Walls};
use super::surface::Surface;
use super::view::SceneView;
use super::{Layer, Look, PaintRequest, PaintState, PaintVertex, Painter, Purpose, Sheet};
use crate::RGBA_BYTES;
use crate::material::{Channels, DepthTest, DepthWrite, Hidden, Pass, Sort};

/// Which of the map is seen under what the programs draw.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum MapSeen {
    /// What the client sees by itself.
    #[default]
    ByClient,
    /// None: the program has drawn the view, without the map.
    Nothing,
    /// What a program's scene sees.
    From(SceneView),
}

/// The scene of `drawings` that shows the map, the first that does. Of a frame, one can.
#[must_use]
pub fn map_scene(drawings: &[Drawing]) -> Option<&Scene> {
    drawings.iter().find_map(|drawing| match drawing {
        Drawing::Scene(scene) => match scene.view.world {
            Visibility::Shown => Some(&**scene),
            Visibility::Hidden => None,
        },
        Drawing::Polygons(_)
        | Drawing::Text(_)
        | Drawing::Clip(_)
        | Drawing::Image(..)
        | Drawing::Texture(_)
        | Drawing::Remap(..) => None,
    })
}

impl Painter {
    /// `BE_GenPolyBatches`: polygons in the map.
    pub(super) fn map_polygons(&mut self, polygons: &Polygons) -> Batch {
        let name = String::from_utf8_lossy(&polygons.style.shader).into_owned();
        let purpose = if name.is_empty() {
            Purpose::Plain
        } else {
            Purpose::Polygon
        };
        let mut batch = Batch::new(
            Surface::of_polygons(polygons),
            self.shown_material(&name, purpose),
        );
        batch.forced = Forced {
            mixing: polygons.style.mixing,
            sides: polygons.style.sides,
            walls: Walls::Hide,
        };
        batch
    }

    /// `R_Clear`: forgets how near what is drawn already is, in the part that `view` is on.
    fn clear_depth(&mut self, sheet: &mut Sheet, view: &SceneView) {
        let pass = Pass {
            depth: DepthTest::Always,
            write: DepthWrite::Writes,
            channels: Channels([false; RGBA_BYTES]),
            ..Pass::default()
        };
        let state = PaintState {
            hidden: Hidden::Neither,
            ..PaintState::of(
                &pass,
                &Default::default(),
                Shape::Triangles,
                Forced::default(),
            )
        };
        let corner = |[x, y]: [f32; 2]| PaintVertex {
            clip: [x, y, 1.0, 1.0],
            ..PaintVertex::default()
        };
        let [a, b, c, d] = [[-1.0, 1.0], [1.0, 1.0], [1.0, -1.0], [-1.0, -1.0]].map(corner);
        sheet.clip = Some(view.area);
        sheet.add([a, b, c, a, c, d], Look::plain(self.images.white()), state);
    }

    /// `R_RenderScene`: draws `batches`, those that hide others first.
    pub(super) fn draw_batches(
        &mut self,
        sheet: &mut Sheet,
        mut batches: Vec<Batch>,
        (view, time): (&SceneView, f32),
    ) {
        let (clip, layer) = (sheet.clip.replace(view.area), sheet.layer);
        batches.sort_by_key(Batch::sort);
        for batch in batches {
            sheet.layer = match layer {
                Layer::Solid if batch.sort() >= Sort::Blend => Layer::Blended,
                other => other,
            };
            self.draw_batch(sheet, batch, (Seen::From(view), time));
        }
        sheet.clip = clip;
        sheet.layer = layer;
    }

    /// `renderscene`: a scene that a program has put together.
    pub(super) fn scene(
        &mut self,
        sheet: &mut Sheet,
        (scene, parts): (&Scene, Option<&DrawnParts>),
        request: &PaintRequest<'_>,
    ) {
        let view = SceneView::of_program(&scene.view, request.screen);
        let mut batches = Vec::new();
        for polygons in &scene.polygons {
            batches.push(self.map_polygons(polygons));
        }
        let shows_map =
            map_scene(request.drawings).is_some_and(|first| core::ptr::eq(first, scene));
        if sheet.scenes > 0 {
            let clip = sheet.clip;
            self.clear_depth(sheet, &view);
            sheet.clip = clip;
        }
        sheet.scenes = sheet.scenes.saturating_add(1);
        if shows_map {
            sheet.seen = MapSeen::From(view);
            sheet.layer = Layer::Solid;
        }
        self.draw_batches(sheet, batches, (&view, request.scene.time));
        if shows_map {
            sheet.layer = Layer::Screen;
        }
    }
}

impl Surface {
    /// The corners of `polygons` as they are.
    pub(super) fn of_polygons(polygons: &Polygons) -> Self {
        let corners = || polygons.vertices.iter();
        Self {
            places: corners().map(|corner| corner.place).collect(),
            textures: corners().map(|corner| corner.texture).collect(),
            colors: corners().map(|corner| corner.color).collect(),
            normals: Vec::new(),
            indices: polygons.indices.clone(),
            shape: polygons.shape,
        }
    }
}

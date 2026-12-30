// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_backend.c, DrawMeshes, BE_SendPassBlendDepthMask, GLBE_SelectEntity
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_alias.c, R_GAlias_GenerateBatches, BE_GenPolyBatches

//! What a scene is made of, a surface and its material at a time, and the order they are drawn in
//! (FTEMAT-11.4).

use std::rc::Rc;
use std::sync::Arc;

use qs_sim::client_program::{Mixing, Sides};
use qs_units::Vec3;

use super::surface::{Sight, Surface, Wearer};
use super::view::SceneView;
use super::{Look, PaintState, PaintVertex, Painter, Sheet};
use crate::RGB;
use crate::images::{Levels, PaintImage};
use crate::material::{Material, Pass, Sort, Source};

/// Whether walls hide something that is behind them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Walls {
    #[default]
    Hide,
    /// `BEF_FORCENODEPTH`.
    Show,
}

/// How something differs from what its material says, `BEF_` flags.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Forced {
    pub(super) mixing: Mixing,
    pub(super) sides: Sides,
    pub(super) walls: Walls,
}

/// Which of the two depths something has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Reach {
    #[default]
    Map,
    /// `RF_DEPTHHACK`: nearer than all of the map.
    Hand,
}

/// Where something is in the map: its axes, forward, left and up, and its place.
#[derive(Clone, Copy, Debug)]
pub(super) struct Placed {
    pub(super) axes: [Vec3; RGB],
    pub(super) origin: Vec3,
}

impl Default for Placed {
    fn default() -> Self {
        Self {
            axes: [
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
            ],
            origin: Vec3::ZERO,
        }
    }
}

impl Placed {
    /// Where `place`, told from the thing, is in the map.
    pub(super) fn out(&self, place: Vec3) -> Vec3 {
        self.origin + self.out_way(place)
    }

    /// Which way of the map `way` is, told from the thing.
    pub(super) fn out_way(&self, way: Vec3) -> Vec3 {
        let [forward, left, up] = self.axes;
        forward * way.x() + left * way.y() + up * way.z()
    }

    /// `Matrix4_Invert`: which way `way` of the map is, told from the thing. None for a thing that
    /// is flat.
    pub(super) fn into_way(&self, way: Vec3) -> Vec3 {
        let [forward, left, up] = self.axes;
        let volume = forward.dot(left.cross(up));
        if volume == 0.0 {
            return Vec3::ZERO;
        }
        let along = |one: Vec3, other: Vec3| one.cross(other).dot(way) / volume;
        Vec3::new(along(left, up), along(up, forward), along(forward, left))
    }
}

/// The skin of a model's surface, which goes before what the material names.
#[derive(Clone, Debug, Default)]
pub(super) struct SkinImages {
    pub(super) diffuse: Option<Arc<PaintImage>>,
    pub(super) fullbright: Option<Arc<PaintImage>>,
    pub(super) shirt: Option<Arc<PaintImage>>,
    pub(super) trousers: Option<Arc<PaintImage>>,
}

impl SkinImages {
    pub(super) fn of(&self, source: &Source) -> Option<&Arc<PaintImage>> {
        match source {
            Source::Diffuse => self.diffuse.as_ref(),
            Source::Fullbright => self.fullbright.as_ref(),
            Source::Shirt => self.shirt.as_ref(),
            Source::Trousers => self.trousers.as_ref(),
            Source::Missing
            | Source::Image(_)
            | Source::Frames { .. }
            | Source::Lightmap
            | Source::Screen
            | Source::ViewImage => None,
        }
    }
}

/// `batch_t`: a surface that is drawn with one material.
#[derive(Clone, Debug)]
pub(super) struct Batch {
    pub(super) surface: Surface,
    pub(super) placed: Placed,
    pub(super) material: Rc<Material>,
    /// How many seconds the material's time is behind.
    pub(super) behind: f32,
    pub(super) skin: SkinImages,
    /// Where images are looked for that the material does not say the folder of.
    pub(super) folder: String,
    pub(super) wearer: Wearer,
    /// The light on each corner, none for all of it.
    pub(super) light: Vec<[f32; RGB]>,
    pub(super) forced: Forced,
    pub(super) reach: Reach,
    pub(super) levels: Levels,
}

impl Batch {
    /// `surface` in the map with `material`.
    pub(super) fn new(surface: Surface, (material, behind): (Rc<Material>, f32)) -> Self {
        Self {
            surface,
            placed: Placed::default(),
            material,
            behind,
            skin: SkinImages::default(),
            folder: String::new(),
            wearer: Wearer::default(),
            light: Vec::new(),
            forced: Forced::default(),
            reach: Reach::Map,
            levels: Levels::Mipmapped,
        }
    }

    /// `BE_GenPolyBatches`: when it is drawn.
    pub(super) fn sort(&self) -> Sort {
        let mut sort = self.material.sort;
        match self.forced.mixing {
            Mixing::Shaders => {}
            Mixing::Added => sort = sort.max(Sort::Additive),
            Mixing::Blended if sort > Sort::Portal => sort = sort.max(Sort::Blend),
            Mixing::Blended => {}
        }
        match self.forced.walls {
            Walls::Hide => sort,
            Walls::Show => sort.max(Sort::Banner),
        }
    }
}

/// From where and when batches are seen.
#[derive(Clone, Copy, Debug)]
pub(super) enum Seen<'a> {
    /// On the screen, whose size it is.
    Flat([f32; 2]),
    /// In the map.
    From(&'a SceneView),
}

impl Seen<'_> {
    /// The eye and the ways to the right and up, told from something at `placed`.
    fn told_from(self, placed: &Placed) -> [Vec3; RGB] {
        match self {
            // The view on the screen looks into it, with its right to the right and down below.
            Self::Flat(_) => [
                Vec3::ZERO,
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
            ],
            Self::From(view) => {
                [view.eye - placed.origin, view.right, view.up].map(|way| placed.into_way(way))
            }
        }
    }

    /// Where `place` is in clip space.
    fn clip(self, place: Vec3, reach: Reach) -> [f32; 4] {
        match self {
            Self::Flat(size) => super::on_flat(size, place),
            Self::From(view) => view.clip_of(place, reach),
        }
    }
}

impl Painter {
    /// `GLBE_SubmitBatch`: draws `batch` as it is at `time`.
    pub(super) fn draw_batch(
        &mut self,
        sheet: &mut Sheet,
        mut batch: Batch,
        (seen, time): (Seen<'_>, f32),
    ) {
        let material = Rc::clone(&batch.material);
        let time = time - batch.behind;
        let noise = Rc::clone(&self.noise);
        let [eye, right, up] = seen.told_from(&batch.placed);
        let sight = Sight {
            eye,
            right,
            up,
            time,
            noise: &noise,
        };
        for deform in &material.deforms {
            batch.surface.deform(deform, &sight);
        }
        let surface = &batch.surface;
        let places = surface.places.iter();
        let clips: Vec<_> = places
            .map(|place| seen.clip(batch.placed.out(*place), batch.reach))
            .collect();
        let opaque = match batch.forced.mixing {
            Mixing::Blended => batch.wearer.alpha(),
            Mixing::Shaders | Mixing::Added => 1.0,
        };
        for pass in &material.passes {
            let Some(look) = self.batch_look(pass, &batch, time) else {
                continue;
            };
            let textures = surface.textures_of(pass, &sight);
            let light = (material.portal_distance, &batch.light[..]);
            let colors = surface.colors_of(pass, opaque, (&batch.wearer, &sight), light);
            let corner = |index: &u32| {
                let n = usize::try_from(*index).ok()?;
                Some(PaintVertex {
                    clip: *clips.get(n)?,
                    texture: *textures.get(n)?,
                    color: *colors.get(n)?,
                })
            };
            let state = PaintState::of(pass, &material, surface.shape, batch.forced);
            let state = match seen {
                Seen::Flat(_) => state.on_screen(),
                Seen::From(_) => state,
            };
            sheet.add(surface.indices.iter().filter_map(corner), look, state);
        }
    }

    fn batch_look(&mut self, pass: &Pass, batch: &Batch, time: f32) -> Option<Look> {
        if let Some(own) = batch.skin.of(&pass.source) {
            return Some(Look::of_skin(Arc::clone(own), &batch.material));
        }
        let place = (batch.levels, &*batch.folder);
        self.look_of(pass, &batch.material, place, time)
    }
}

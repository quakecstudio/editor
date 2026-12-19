// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997  Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: light/light.cc, light_main, LightWorld

//! The extended dialect's lighting (LIGHT-8 on): a map lit as ericw-tools' `light` lights it.
//!
//! [`run`] reads the entities and the world's settings (`keys`, `lights`), gathers the map's
//! models and the faces that cast shadow (`scene`, `rays`), finds each face's smoothed
//! normals and sample points (`phong`, `points`), lights them (`shade`, `sun`) and writes
//! the lightmaps (`output`).

mod bounce;
mod brush_faces;
mod debug;
mod dirt;
mod grid;
mod keys;
mod lights;
mod math;
mod mottle;
mod normals;
mod number;
pub(crate) mod options;
mod output;
mod parser;
mod phong;
mod points;
mod project;
mod rad;
mod rays;
mod save;
mod scene;
mod shade;
mod sidecar;
mod sun;
mod surflight;
#[cfg(test)]
mod tests;
mod vis;
mod winding;

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use qs_bsp::{Bsp, Bspx};
use qs_map_bsp::{LeafKind, SurfaceFlags};

use self::bounce::{Bouncer, Stage};
use self::debug::Shortest;
use self::dirt::Dirt;
use self::grid::{Grid, GridPoint};
use self::lights::Lights;
use self::options::{DebugMode, LitOutput, Switch, VisApprox};
use self::output::Finished;
use self::phong::Smoothing;
use self::points::Patch;
pub use self::rad::{LIGHTS_RAD, RAD_EXTENSION, RadFile, RadFiles};
use self::rays::{Rays, Stack};
use self::save::{Files, Scales};
use self::scene::{Given, Map, MapFault};
use self::shade::{Lightmaps, Shader};
pub use self::sidecar::{CONTENT_EXTENSION, SidecarFile, Sidecars, TEXINFO_EXTENSION};
use crate::face::FaceId;
use crate::lump;
use crate::{DebugFile, DebugFileKind, Finish, Light, LightError, LightWarning, Lighted};

/// The BSPX lumps of a lighting, which `light` takes out before it writes its own
/// (`bspdata->bspx.entries.erase`).
const STALE_LUMPS: [&[u8]; 8] = [
    b"LMSTYLE16",
    b"LMSTYLE",
    b"LMOFFSET",
    b"DECOUPLED_LM",
    b"RGBLIGHTING",
    b"LIGHTINGDIR",
    b"LIGHTING_E5BGR9",
    b"FACENORMALS",
];

/// How many faces a thread lights before taking more.
const FACE_BATCH: usize = 16;

/// What the BSP compiler and the game give the extended dialect's lighting besides the BSP.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Extras<'a> {
    /// The flags of each texinfo, in order (LIGHT-9.8); a texinfo past the end has none.
    pub surfaces: &'a [SurfaceFlags],
    /// What each leaf is to a sample, in order (LIGHT-9.9); a leaf past the end is as the
    /// BSP says.
    pub leaves: &'a [LeafKind],
    /// The game's palette, 256 colours of three bytes, for the colour of glass
    /// (LIGHT-11.6); without it glass does not colour light.
    pub palette: Option<&'a [u8]>,
    /// The surface lights files: `lights.rad`, `<map>.rad` and the one `-radlights` names
    /// (LIGHT-16.6).
    pub rad: RadFiles<'a>,
}

impl Extras<'_> {
    /// `LoadExtendedTexinfoFlags`, `LoadExtendedContentFlags`: these with what is not
    /// `read`'s taken out, and a warning for each: flags for more texinfos than the BSP has,
    /// or leaves in another number than its own, are another BSP's (LIGHT-9.11).
    fn matched_to(self, read: &Bsp<'_>) -> (Self, Vec<LightWarning>) {
        let mut extras = self;
        let mut mismatched = Vec::new();
        if extras.surfaces.len() > read.texinfo.len() {
            mismatched.push(LightWarning::SidecarMismatch(SidecarFile::Texinfo));
            extras.surfaces = &[];
        }
        if !extras.leaves.is_empty() && extras.leaves.len() != read.leafs.len() {
            mismatched.push(LightWarning::SidecarMismatch(SidecarFile::Content));
            extras.leaves = &[];
        }
        (extras, mismatched)
    }
}

impl Light {
    /// `light_main` and `LightWorld`: the BSP `bytes`, read as `read`, lit in the extended
    /// dialect (LIGHT-8).
    #[expect(
        clippy::too_many_lines,
        reason = "light_main's steps in order, read as one: set up, light, finish, save"
    )]
    pub(crate) fn run_extended(
        &self,
        bytes: &[u8],
        read: &Bsp<'_>,
        extras: Extras<'_>,
    ) -> Result<Lighted, LightError> {
        let light = self;
        let mut lights = Lights::read(read.entity_lump, &light.options, extras.rad)?;
        let (extras, mismatched) = extras.matched_to(read);
        let map = Map::new(
            read,
            lights.world.clone(),
            lights.map_dicts(),
            extras.surfaces.to_vec(),
            &Given {
                switches: lights.shadow_switches(),
                leaves: extras.leaves,
                palette: extras.palette,
            },
        )
        .map_err(|MapFault::NoEntityForModel(model)| LightError::NoEntityForModel { model })?;
        let rays = Rays::new(map.casters());
        // `FindDebugFace` and `FindDebugVert` (LIGHT-22.2).
        let mut notes = Vec::new();
        let debug_face = if map.world.light.debugface.is_changed() {
            let face = map
                .nearest_centroid(map.world.light.debugface.get())
                .ok_or(LightError::NoDebugFace)?;
            notes.push(LightWarning::DebugFace {
                face: face.index(),
                texture: map.face(face).map_or_else(String::new, |f| {
                    String::from_utf8_lossy(map.texture_name(f)).into_owned()
                }),
                model: map.model_of(face.index()),
            });
            Some(face)
        } else {
            None
        };
        if map.world.light.debugvert.is_changed()
            && let Some(vertex) = map.nearest_vertex(map.world.light.debugvert.get())
        {
            notes.push(LightWarning::DebugVert {
                vertex,
                at: read
                    .vertexes
                    .get(vertex)
                    .map_or_else(String::new, |&at| Shortest::vector(crate::Vec3::from(at))),
            });
        }
        let smoothing = Smoothing::new(&map);
        // `-phongdebug_obj`: the world as an `.obj` with its normals, and nothing else
        // (LIGHT-22.5).
        if map.world.light.debug == Some(DebugMode::PhongObj) {
            return Ok(Lighted {
                bsp: bytes.to_vec(),
                lit: None,
                lux: None,
                warnings: lights.warned(&[], mismatched, &notes),
                switchable: lights.switchable(),
                debug_files: vec![DebugFile {
                    kind: DebugFileKind::Obj,
                    bytes: map.obj(&smoothing).into_bytes(),
                }],
            });
        }
        let unprojected = lights.project(&map)?;
        lights.set_up(&map, &rays, light.jitter);
        // `-onlyents`: the entities rewritten after `SetupLights`, the lighting and the BSPX
        // lumps left as they were (LIGHT-18.16).
        if map.world.light.has(Switch::OnlyEnts) {
            let (placed, lighting) = lump::old_lighting(bytes)?;
            let mut bsp = lump::with_lighting(bytes, read, &placed, lighting, &lights.written())?;
            Bspx::read(bytes)
                .append_to(&mut bsp)
                .map_err(|_| LightError::Overrun)?;
            // `-exportobj` reads the corners' normals, which are worked out only to light:
            // ericw-tools stops on `Q_assert(s_builtPhongCaches)` (LIGHT-22.5).
            if map.world.light.has(Switch::ExportObj) && map.has_world_corners() {
                return Err(LightError::NoVertexNormals);
            }
            return Ok(Lighted {
                bsp,
                lit: None,
                lux: None,
                warnings: lights.warned(&unprojected, mismatched, &notes),
                switchable: lights.switchable(),
                // `SetupLights` wrote the surface lights before `-onlyents` (LIGHT-22.4).
                debug_files: lights
                    .surflight_dump
                    .take()
                    .map(|bytes| DebugFile {
                        kind: DebugFileKind::SurfaceLights,
                        bytes,
                    })
                    .into_iter()
                    .collect(),
            });
        }
        // The radiosity surface lights, before any face is lit (LIGHT-16.4).
        let (mut emitters, surface_lit) = lights.radiosity(&map, &rays)?;
        // The quick light does neither dirt nor bounce (LIGHT-8.8).
        let quick = light.finish == Finish::Quick;
        let dirt = Dirt::new(&map.world, &lights.lamps, light.jitter).filter(|_| !quick);
        let shader = Shader {
            map: &map,
            rays: &rays,
            lights: &lights,
            dirt: dirt.as_ref(),
            surface_lit: &surface_lit,
            debug_face,
        };
        let count = read.faces.len();
        let workers = Workers::new(map.world.light.threads.get());
        // `-extra` and `-extra4` in the settings outweigh the compiler's own (LIGHT-9.12).
        let sampling = map.world.light.sampling(light.sampling);
        // LIGHT-18.7: the BSP's BSPX lumps are kept, but those that held a lighting this one
        // takes the place of.
        let mut bspx = Bspx::read(bytes);
        for stale in STALE_LUMPS {
            bspx.remove(stale);
        }
        let scales = Scales::new(&map.world, &mut bspx, count);
        // `-litonly` writes its `.lit` to the BSP's own lighting (LIGHT-18.15).
        let old = if map.world.light.has(Switch::LitOnly) {
            Some(lump::old_lighting(bytes)?)
        } else {
            None
        };
        let keep = |face: usize| {
            if old.is_some() {
                Scales::keep_all()
            } else {
                scales.keep(face, &map.world)
            }
        };
        // Each face's samples and lightmaps, between the passes: every face is lit directly
        // before any light bounces, and every bounce is over before the minimum light.
        let direct_emitters = &emitters;
        let slots: Vec<Mutex<Option<(Patch, Lightmaps)>>> =
            workers.on_threads(count, |face, stack| {
                Mutex::new(
                    Patch::new(
                        &map,
                        &smoothing,
                        FaceId::new(face),
                        sampling,
                        scales.luxel(face),
                    )
                    .map(|mut patch| {
                        let lightmaps = shader.direct(&mut patch, direct_emitters, stack);
                        (patch, lightmaps)
                    }),
                )
            })?;
        // `bouncerequired`: no bounce in a debug mode but `-bouncedebug` and
        // `-bouncelightsdebug`, which light nothing to bounce (LIGHT-22.1).
        let bounce_debug = matches!(
            map.world.light.debug,
            None | Some(DebugMode::Bounce | DebugMode::BounceLights)
        );
        let bounces = if quick || !bounce_debug {
            0
        } else {
            usize::try_from(map.world.bounce.get()).unwrap_or(0)
        };
        if bounces > 0 {
            // `Face_ShouldBounce`: a face that is a surface light gives none back.
            let mut bouncing = map.bouncing_faces();
            for (bounces, lit) in bouncing.iter_mut().zip(&surface_lit) {
                *bounces &= lit.is_none();
            }
            let corners = map.moved_corners();
            let texture = map.bounce_colours();
            let bouncer = Bouncer {
                world: &map.world,
                bounces: &bouncing,
                corners: &corners,
                texture: &texture,
            };
            for depth in 0..bounces {
                let mut any = false;
                let mut stack = Vec::new();
                for (face, (slot, emitter)) in slots.iter().zip(&mut emitters).enumerate() {
                    let Ok(mut slot) = slot.lock() else {
                        continue;
                    };
                    let Some((patch, lightmaps)) = slot.as_mut() else {
                        continue;
                    };
                    let had = emitter.is_some();
                    any |= bouncer.emit(face, lightmaps, emitter, depth);
                    // A new emitter is culled as a light is: by the leaves its face is in
                    // (LIGHT-10.14), or by what it can see (LIGHT-10.13), as `-visapprox`
                    // says.
                    if !had && let Some(emitter) = emitter {
                        if map.visibility.is_some() {
                            emitter.leaves.clone_from(&patch.leaves);
                        } else if map.approx == VisApprox::Rays {
                            // From its middle and each of its points (LIGHT-20.9).
                            let middle = rays.visible_bounds(&map, emitter.pos, &mut stack);
                            emitter.bounds =
                                Some(emitter.points.iter().fold(middle, |bounds, &point| {
                                    bounds.joined(rays.visible_bounds(&map, point, &mut stack))
                                }));
                        }
                    }
                }
                if !any {
                    break;
                }
                let emitters = &emitters;
                workers.on_threads(count, |face, stack| {
                    if let Some(mut slot) = slots.get(face).and_then(|slot| slot.lock().ok())
                        && let Some((patch, lightmaps)) = slot.as_mut()
                    {
                        shader.emitted(patch, lightmaps, emitters, Stage::Bounce(depth), stack);
                    }
                })?;
            }
        }
        let emitters = &emitters;
        let faces: Vec<Option<Finished>> = workers.on_threads(count, |face, stack| {
            let taken = slots
                .get(face)
                .and_then(|slot| slot.lock().ok())
                .and_then(|mut slot| slot.take());
            taken.map(|(mut patch, mut lightmaps)| {
                shader.post(&mut patch, &mut lightmaps, emitters, stack);
                lightmaps.finish(&map.world, &patch, sampling, keep(face))
            })
        })?;
        // ericw-tools warns of each kind once, however many faces it is true of.
        let mut written: Vec<LightWarning> = Vec::new();
        for warning in faces.iter().flatten().flat_map(|face| &face.warnings) {
            let kind = std::mem::discriminant(warning);
            if !written
                .iter()
                .any(|seen| std::mem::discriminant(seen) == kind)
            {
                written.push(warning.clone());
            }
        }
        let saved = match &old {
            Some((placed, lighting)) => {
                scales.save_lit_only(&map.world, &faces, (placed, lighting.len()))?
            }
            None => scales.save(&map.world, &faces, &mut bspx)?,
        };
        written.extend(saved.warnings);
        let mut debug_files = Vec::new();
        // `CalcPoints_Debug`: `-debugface`'s face's samples, as `CalcPoints` placed them
        // (LIGHT-22.3).
        if let Some(face) = debug_face
            && let Some(patch) =
                Patch::new(&map, &smoothing, face, sampling, scales.luxel(face.index()))
        {
            debug_files.push(DebugFile {
                kind: DebugFileKind::CalcPoints,
                bytes: patch.calcpoints().into_bytes(),
            });
            notes.push(LightWarning::CalcPointsWritten {
                face: face.index(),
                width: patch.width,
                height: patch.height,
            });
            notes.push(LightWarning::FaceInfo {
                text: map.face_info(face, &smoothing),
            });
        }
        notes.append(&mut written);
        let written = notes;
        // `LightGrid`: after the lighting, before `-lit2` returns (LIGHT-21).
        let options = &map.world.light;
        if options.has(Switch::Lightgrid) {
            let dist = options.lightgrid_dist.get();
            let (mins, size) = Grid::points(&map, lights.map_dicts(), dist);
            let total = size.iter().fold(1_usize, |total, &n| {
                total.saturating_mul(usize::try_from(n).unwrap_or(0))
            });
            let samples = workers.on_threads(total, |index, stack| {
                let point = GridPoint::new(index).in_world(mins, size, dist);
                shader.light_at(point, emitters, stack)
            })?;
            let grid = Grid::new(dist, (mins, size), samples);
            if let Some((name, lump, portals)) = grid.lump(options.lightgrid_format.get()) {
                bspx.set(name, lump);
                if options.has(Switch::DebugLightgridOctree) {
                    debug_files.push(DebugFile {
                        kind: DebugFileKind::OctreePortals,
                        bytes: portals.into_bytes(),
                    });
                }
            }
        }
        // `-surflight_dump`: the lights put over surface lights' faces (LIGHT-22.4).
        if let Some(dump) = lights.surflight_dump.take() {
            debug_files.push(DebugFile {
                kind: DebugFileKind::SurfaceLights,
                bytes: dump,
            });
        }
        // `-exportobj`: the world with its normals, unless `-lit2` returned first (LIGHT-22.5).
        if map.world.light.has(Switch::ExportObj) && !map.world.light.lit.contains(&LitOutput::Lit2)
        {
            debug_files.push(DebugFile {
                kind: DebugFileKind::Obj,
                bytes: map.obj(&smoothing).into_bytes(),
            });
        }
        let bsp = match saved.files {
            // `-lit2` and `-litonly` write the `.lit` and leave the BSP as it was
            // (LIGHT-18.12, LIGHT-18.15).
            Files::Unchanged => bytes.to_vec(),
            Files::Bsp => {
                // `-wrnormals`: the corners' normals, after the lighting (LIGHT-18.17).
                if map.world.light.has(Switch::WriteNormals) {
                    bspx.set(b"FACENORMALS", smoothing.face_normals(&read.faces));
                }
                let mut bsp = lump::with_lighting(
                    bytes,
                    read,
                    &saved.placed,
                    &saved.lighting,
                    &lights.written(),
                )?;
                bspx.append_to(&mut bsp).map_err(|_| LightError::Overrun)?;
                bsp
            }
        };
        Ok(Lighted {
            bsp,
            lit: saved.lit,
            lux: saved.lux,
            warnings: lights.warned(&unprojected, mismatched, &written),
            switchable: lights.switchable(),
            debug_files,
        })
    }
}

/// The threads the lighting runs on: `-threads`, or with 0 or less every thread the machine
/// has (`configureTBB`, LIGHT-9.16). The result is the same on any number (LIGHT-1.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Workers {
    most: usize,
}

impl Workers {
    /// The threads `-threads` `threads` allows.
    fn new(threads: i32) -> Self {
        let most = usize::try_from(threads)
            .ok()
            .filter(|&most| most > 0)
            .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, usize::from));
        Self { most }
    }

    /// `work` done for each of `count` things, with a stack for its rays; the results in
    /// order.
    fn on_threads<T: Send>(
        self,
        count: usize,
        work: impl Fn(usize, &mut Stack) -> T + Sync,
    ) -> Result<Vec<T>, LightError> {
        let threads = self.most;
        let batches = count.div_ceil(FACE_BATCH);
        let next = AtomicUsize::new(0);
        let mut results: Vec<Option<T>> = std::iter::repeat_with(|| None).take(count).collect();
        std::thread::scope(|s| {
            let handles: Vec<_> = (0..threads.clamp(1, batches.max(1)))
                .map(|_| {
                    s.spawn(|| {
                        let mut mine = Vec::new();
                        let mut stack = Vec::new();
                        loop {
                            let start = next
                                .fetch_add(1, Ordering::Relaxed)
                                .saturating_mul(FACE_BATCH);
                            if start >= count {
                                break;
                            }
                            for index in start..start.saturating_add(FACE_BATCH).min(count) {
                                mine.push((index, work(index, &mut stack)));
                            }
                        }
                        mine
                    })
                })
                .collect();
            for handle in handles {
                if let Ok(mine) = handle.join() {
                    for (index, result) in mine {
                        if let Some(slot) = results.get_mut(index) {
                            *slot = Some(result);
                        }
                    }
                }
            }
        });
        results
            .into_iter()
            .map(|result| result.ok_or(LightError::Thread))
            .collect()
    }
}

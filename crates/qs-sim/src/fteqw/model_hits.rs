// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2001 James 'Ender' Brown [ender@quakesrc.org]
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/com_mesh.c, PlaneNearest, Mod_Trace_Trisoup, Mod_Trace
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_hlmdl.c, HLMDL_Trace
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/world.c, World_TransformedTrace, World_ClipMoveToEntity

//! A move that is stopped by a model itself, and not by the box around it (FTEBI-46).

use std::rc::Rc;

use qc_builtins::fte::vectors::Axes;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, float_to_int};
use qs_mdl::animated::{
    AliasModel, AnimatedModel, BoneMatrix, FrameState, HalfLifeModel, Hitbox, Surface, Vertices,
};
use qs_units::{Bounds, Vec3};

use super::animations::ModelFile;
use super::contents::Contents;
use super::skeletons::Shown;
use super::solids::Solids;
use super::trace::{Impact, Movement, Struck, seen_by, unturned};
use crate::collision::{DIST_EPSILON, Trace, TracePlane};
use crate::player::angle_vectors;
use crate::server::ServerCall;

/// The corners of a triangle.
const CORNERS: usize = 3;
/// What a move enters before it has entered anything, and leaves before it has left anything.
const NOT_ENTERED: f32 = -1.0;
const NOT_LEFT: f32 = 10.0;

/// The triangle of a model that a move met.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TriangleHit {
    /// The number of the model.
    pub(super) model: i32,
    /// The surface's place in the model.
    pub(super) surface: usize,
    pub(super) triangle: usize,
    /// The bone that pulls a corner of it the most.
    pub(super) bone: Option<usize>,
}

/// The box around a bone that a move met.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct HitboxHit {
    /// Its place in the model.
    pub(super) number: usize,
    /// Its side, from 1 on, or 0 for a move that starts in it.
    pub(super) side: u8,
    pub(super) bone: usize,
    pub(super) body: i32,
}

/// `PlaneNearest`: how far the corner of a box that is nearest to a plane is along its normal.
fn nearest(normal: Vec3, size: Bounds) -> f32 {
    let [x, y, z] = normal.get().map(|part| part > 0.0);
    let (least, most) = (size.mins(), size.maxs());
    let corner = Vec3::new(
        if x { least.x() } else { most.x() },
        if y { least.y() } else { most.y() },
        if z { least.z() } else { most.z() },
    );
    normal.dot(corner)
}

/// A move against the triangles of a surface, and what has stopped it so far.
struct Shot {
    start: Vec3,
    end: Vec3,
    size: Bounds,
    /// How far it is to what stops it, `truefraction`.
    truth: f32,
    /// How far the move gets.
    near: f32,
    plane: TracePlane,
}

impl Shot {
    /// The move against one triangle: whether it stops the move sooner than what stopped it
    /// before.
    fn meets(&mut self, [a, b, c]: [Vec3; CORNERS]) -> bool {
        let (back, along) = (a - b, c - b);
        let (normal, _) = back.cross(along).normalize();
        if normal.is_zero() {
            return false;
        }
        let dist = a.dot(normal) - nearest(normal, self.size);
        let first = self.start.dot(normal);
        let last = self.end.dot(normal);
        if first < dist || last > dist || (first > dist && last >= first) {
            return false;
        }
        let fraction = (first - dist) / (first - last);
        // A move along the plane has no such number.
        if fraction.is_nan() || fraction >= self.truth {
            return false;
        }
        let place = self.start + (self.end - self.start) * fraction;
        let Some(around) = Bounds::around(&[a, b, c]) else {
            return false;
        };
        let part = |place: Vec3| place.get().into_iter().map(f64::from);
        let least = part(around.mins()).zip(part(self.size.maxs()));
        let most = part(around.maxs()).zip(part(self.size.mins()));
        let mut sides = part(place).zip(least.zip(most));
        if !sides.all(|(place, ((least, wide), (most, narrow)))| {
            let from = double_to_float(least - (wide + DIST_EPSILON));
            let to = double_to_float(most - (narrow - DIST_EPSILON));
            (f64::from(from)..=f64::from(to)).contains(&place)
        }) {
            return false;
        }
        let is_past = |out: Vec3, corner: Vec3| {
            let (out, _) = out.normalize();
            let edge = corner.dot(out) - nearest(out, self.size);
            f64::from(place.dot(out)) > f64::from(edge) + DIST_EPSILON
        };
        if is_past(back.cross(normal), b)
            || is_past(normal.cross(along), c)
            || is_past(normal.cross(a - c), a)
        {
            return false;
        }
        self.truth = fraction;
        let short = f64::from(first) - (f64::from(dist) + DIST_EPSILON);
        self.near = double_to_float(short / f64::from(first - last)).max(0.0);
        self.plane = TracePlane { normal, dist };
        true
    }
}

/// The bone that pulls one of the corners of a triangle the most.
fn strongest(surface: &Surface, triangle: usize) -> Option<usize> {
    let Vertices::OnBones(vertices) = &surface.vertices else {
        return None;
    };
    let mut strongest = (0.0, None);
    for corner in surface.triangles.get(triangle)? {
        let vertex = vertices.get(*corner)?;
        for (weight, bone) in vertex.weights.into_iter().zip(vertex.bones) {
            if strongest.0 < weight {
                strongest = (weight, Some(bone));
            }
        }
    }
    strongest.1
}

/// How a thing is turned: `None` when it is not.
type Turn = Option<Axes>;

/// A model that a move is stopped by, as an entity shows it.
#[derive(Debug)]
pub(super) struct ShownModel {
    index: i32,
    model: Rc<AnimatedModel>,
    /// What stops moves in place of the triangles, for a model that nothing moves.
    solids: Option<Rc<Solids>>,
    /// `None` when it does not matter what the entity shows, as for a player that meets it.
    shown: Option<Shown>,
    turn: Turn,
}

impl ShownModel {
    /// The box of a model with triangles.
    pub(super) fn bounds(&self) -> Option<Bounds> {
        match &*self.model {
            AnimatedModel::Alias(model) => Some(model.bounds),
            AnimatedModel::HalfLife(_) => None,
        }
    }

    /// Whether it stops moves as a part of the map does (FTEBI-46.5).
    pub(super) const fn is_fixed(&self) -> bool {
        self.solids.is_some()
    }

    fn turned(angles: [f32; 3]) -> Turn {
        if angles.iter().all(|angle| *angle == 0.0) {
            return None;
        }
        let (forward, right, up) = angle_vectors(angles);
        Some(Axes([forward, -right, up].map(Vec3::get)))
    }

    /// What it does to a move that is told from its place.
    pub(super) fn stop(&self, movement: &Movement) -> Impact {
        if let Some(solids) = &self.solids {
            let struck = Struck::Nameless;
            let impact = solids.stop(movement, self.turn.as_ref());
            return Impact { struck, ..impact };
        }
        let state = self.shown.as_ref().map(Shown::state);
        match (&*self.model, &state) {
            (AnimatedModel::Alias(model), state) => {
                movement.against_mesh((self.index, model), state.as_ref(), self.turn.as_ref())
            }
            (AnimatedModel::HalfLife(model), Some(state)) => {
                movement.against_bones(model, state, self.turn.as_ref())
            }
            (AnimatedModel::HalfLife(_), None) => Impact::clear(movement.end),
        }
    }
}

impl Movement {
    /// `Mod_Trace`: the move, told from the thing's place, against the triangles of a model.
    fn against_mesh(
        &self,
        (index, model): (i32, &AliasModel),
        state: Option<&FrameState<'_>>,
        turn: Option<&Axes>,
    ) -> Impact {
        let seen = |point: Vec3| turn.map_or(point, |axes| seen_by(axes, point));
        let mut shot = Shot {
            start: seen(self.start),
            end: seen(self.end),
            size: self.size,
            truth: 1.0,
            near: 1.0,
            plane: TracePlane {
                normal: Vec3::ZERO,
                dist: 0.0,
            },
        };
        let mut impact = Impact::clear(self.end);
        for (number, surface) in model.surfaces.iter().enumerate() {
            let contents = Contents::from_bits(surface.contents.cast_signed());
            if !contents.meets(self.stops) {
                continue;
            }
            let Some(places) = model.places_shown(surface, state) else {
                continue;
            };
            let place = |corner: usize| places.get(corner).copied();
            for (triangle, corners) in surface.triangles.iter().enumerate() {
                let [Some(a), Some(b), Some(c)] = corners.map(place) else {
                    continue;
                };
                if shot.meets([a, b, c]) {
                    impact.contents = contents;
                    impact.struck = Struck::Triangle(TriangleHit {
                        model: index,
                        surface: number,
                        triangle,
                        bone: strongest(surface, triangle),
                    });
                }
            }
        }
        if impact.struck != Struck::Unknown {
            impact.trace = Trace {
                fraction: shot.near,
                endpos: self.start + (self.end - self.start) * shot.near,
                plane: TracePlane {
                    normal: turn
                        .map_or(shot.plane.normal, |axes| unturned(axes, shot.plane.normal)),
                    dist: shot.plane.dist,
                },
                ..impact.trace
            };
        }
        impact
    }

    /// `HLMDL_Trace`: the move, told from the thing's place, against the boxes around the bones of
    /// a Half-Life model.
    fn against_bones(
        &self,
        model: &HalfLifeModel,
        state: &FrameState<'_>,
        turn: Option<&Axes>,
    ) -> Impact {
        let mut impact = Impact::clear(self.end);
        impact.trace.inopen = false;
        if !self.stops.meets(Contents::BODY) {
            return impact;
        }
        let turn = turn.map_or(BoneMatrix::IDENTITY, |Axes(axes)| {
            BoneMatrix::from_columns(axes.map(Vec3::from_array), Vec3::ZERO)
        });
        let bones = model.bones_shown(state, &turn);
        for (number, hitbox) in model.hitboxes.iter().enumerate() {
            let bone = bones.get(hitbox.bone).copied().unwrap_or_default();
            let Some(met) = self.against_box(hitbox, &bone) else {
                continue;
            };
            let struck = |side: u8| {
                Struck::Hitbox(HitboxHit {
                    number,
                    side,
                    bone: hitbox.bone,
                    body: hitbox.body,
                })
            };
            match met {
                BoxMet::Inside { ends_inside } => {
                    impact.trace.startsolid = true;
                    impact.trace.allsolid = ends_inside == Ends::Inside;
                    impact.trace.plane.normal = Vec3::ZERO;
                    impact.contents = Contents::BODY;
                    impact.struck = struck(0);
                    break;
                }
                BoxMet::Side {
                    side,
                    fraction,
                    plane,
                } if fraction < impact.trace.fraction => {
                    impact.trace.fraction = fraction;
                    impact.trace.plane = TracePlane {
                        normal: bone.rotated(plane.normal),
                        dist: plane.dist,
                    };
                    impact.contents = Contents::BODY;
                    impact.struck = struck(side);
                }
                BoxMet::Side { .. } => {}
            }
        }
        impact.trace.endpos = self.start + (self.end - self.start) * impact.trace.fraction;
        impact
    }

    /// The move against one box around a bone; `None` when it goes past.
    fn against_box(&self, hitbox: &Hitbox, bone: &BoneMatrix) -> Option<BoxMet> {
        let inverse = bone.even_inverse();
        let (start, end) = (inverse.moved(self.start), inverse.moved(self.end));
        let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(Vec3::from_array);
        let upward = axes.map(|normal| {
            let dist = hitbox.bounds.maxs().dot(normal) - self.size.mins().dot(normal);
            TracePlane { normal, dist }
        });
        let downward = axes.map(|normal| {
            let dist = self.size.maxs().dot(normal) - hitbox.bounds.mins().dot(normal);
            TracePlane {
                normal: -normal,
                dist,
            }
        });
        let (mut starts, mut ends) = (Ends::Inside, Ends::Inside);
        let (mut entered, mut left) = (NOT_ENTERED, NOT_LEFT);
        let mut met = None;
        for (side, plane) in (1..).zip(upward.into_iter().chain(downward)) {
            let first = start.dot(plane.normal) - plane.dist;
            let last = end.dot(plane.normal) - plane.dist;
            if first >= 0.0 {
                starts = Ends::Outside;
            }
            if last > 0.0 {
                ends = Ends::Outside;
            }
            if first > 0.0 && last >= 0.0 {
                return None;
            }
            if first < 0.0 && last <= 0.0 {
                continue;
            }
            let fraction = first / (first - last);
            if first > last {
                if entered < fraction {
                    entered = fraction;
                    met = Some((side, plane));
                }
            } else if left > fraction {
                left = fraction;
            }
        }
        if starts == Ends::Inside {
            return Some(BoxMet::Inside { ends_inside: ends });
        }
        let (side, plane) = met.filter(|_| entered < left)?;
        Some(BoxMet::Side {
            side,
            fraction: entered,
            plane,
        })
    }
}

/// Where an end of a move is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ends {
    Inside,
    Outside,
}

/// How a move met a box around a bone.
enum BoxMet {
    /// It starts in the box.
    Inside { ends_inside: Ends },
    Side {
        side: u8,
        fraction: f32,
        /// As the bone has it.
        plane: TracePlane,
    },
}

impl ServerCall<'_, '_, '_> {
    /// The model of entity `n`, with animations, as the entity shows it. One that is not
    /// Half-Life's has its pitch the other way.
    pub(super) fn shown_model(&mut self, n: usize) -> Result<Option<ShownModel>, RunError> {
        let Some(mut found) = self.model_for_player(n)? else {
            return Ok(None);
        };
        found.shown = Some(self.frame_state(n));
        match &*found.model {
            AnimatedModel::Alias(_) => {
                let [pitch, yaw, roll] = self.angles(n, "angles");
                found.turn = ShownModel::turned([
                    pitch * self.setting_named("r_meshpitch", -1.0),
                    yaw,
                    roll * self.setting_named("r_meshroll", 1.0),
                ]);
            }
            AnimatedModel::HalfLife(_) => {}
        }
        Ok(Some(found))
    }

    /// The model of entity `n` as a player meets it (FTEBI-46.6).
    pub(super) fn model_for_player(&mut self, n: usize) -> Result<Option<ShownModel>, RunError> {
        let index = float_to_int(self.float(n, "modelindex"));
        self.model_numbered(index, self.angles(n, "angles"))
    }

    /// The model of number `number`, turned by `angles`, as a player meets it.
    pub(super) fn model_numbered(
        &mut self,
        number: i32,
        angles: [f32; 3],
    ) -> Result<Option<ShownModel>, RunError> {
        let Some(ModelFile::Animated(model, solids)) = self.model_file(number)? else {
            return Ok(None);
        };
        Ok(Some(ShownModel {
            index: number,
            model,
            solids,
            shown: None,
            turn: ShownModel::turned(angles),
        }))
    }

    /// The surface that a move met.
    pub(super) fn surface_of(&mut self, hit: &TriangleHit) -> Result<Option<Surface>, RunError> {
        let file = self.model_file(hit.model)?;
        Ok(match file {
            Some(ModelFile::Animated(model, _)) => match &*model {
                AnimatedModel::Alias(model) => model.surfaces.get(hit.surface).cloned(),
                AnimatedModel::HalfLife(_) => None,
            },
            _ => None,
        })
    }
}

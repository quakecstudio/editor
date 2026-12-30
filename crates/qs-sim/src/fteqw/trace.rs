// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/q1bsp.c, Q1BSP_RecursiveHullTrace, Q1BSP_RecursiveHullCheck, Q1BSP_ChooseHull, Q1BSP_Trace, Q1BSP_PointContents
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/world.c, World_TransformedTrace, World_PortalCSG
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pmovetst.c, PM_PortalCSG

//! A box moved through one model or against one box, as FTEQW does it (FTEBI-21.2 to 21.4).

use std::rc::Rc;

use qc_builtins::fte::vectors::Axes;
use qc_edict::EdictNumber;
use qc_vm::convert::double_to_float;
use qs_bsp::{BspFormat, BspVersion};
use qs_units::{Bounds, Vec3};

use super::brushes::{AddedBrushes, AddedHit, MoverShape};
use super::contents::{Contents, LeafContents};
use super::model_hits::{HitboxHit, ShownModel, TriangleHit};
use super::solids::Solids;
use crate::collision::{
    BoxHull, BrushModel, CollisionError, DIST_EPSILON, Hull, HullSet, Trace, TracePlane,
};

const BAD_NODE: &str = "Q1BSP_RecursiveHullTrace: bad node number";

/// The width below which a box is a point.
const POINT: f32 = 3.0;
/// The widest a box is that takes a player's hull.
const PLAYER_WIDTH: f32 = 32.1;
/// The tallest a box is that takes Hexen II's hull of half a player.
const HALF_PLAYER_HEIGHT: f32 = 28.1;
/// The widest a box is that takes Hexen II's hull of a pentacle.
const PENTACLE_WIDTH: f32 = 8.1;
/// The height below which a box takes Half-Life's hull of a player that ducks.
const DUCKED_HEIGHT: f32 = 54.1;
const DUCKED_HULL: usize = 3;
/// Half-Life's hulls, from the second on: a player, a large monster and a player that ducks.
const HALF_LIFE_HULLS: [([f32; 3], [f32; 3]); 3] = [
    ([-16.0, -16.0, -36.0], [16.0, 16.0, 36.0]),
    ([-32.0, -32.0, -32.0], [32.0, 32.0, 32.0]),
    ([-16.0, -16.0, -18.0], [16.0, 16.0, 18.0]),
];
const HALF_PLAYER_HULL: usize = 3;
const PENTACLE_HULL: usize = 4;
const GOLEM_HULL: usize = 5;

/// `trace_t`: how far a move got and what stopped it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Impact {
    pub(crate) trace: Trace,
    /// `contents`: what the move ended in.
    pub(crate) contents: Contents,
    /// Which part of a thing stopped it.
    pub(super) struck: Struck,
    /// `entnum`: the entity of the server's that stopped a move of a client's program.
    pub(super) sent: Option<EdictNumber>,
}

/// The part of a thing that a move met.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Struck {
    /// A box, or a map's own hulls, which do not say.
    #[default]
    Unknown,
    /// A solid of a model or of a map's list, which has no name.
    Nameless,
    /// A brush that a program has added.
    Added(AddedHit),
    Triangle(TriangleHit),
    /// A box around a bone of a Half-Life model.
    Hitbox(HitboxHit),
}

impl Impact {
    /// A move to `end` that nothing has stopped yet.
    pub(super) fn unmoved(end: Vec3) -> Self {
        Self {
            trace: Trace::new(end),
            contents: Contents::EMPTY,
            struck: Struck::Unknown,
            sent: None,
        }
    }

    /// A move to `end` that met nothing.
    pub(super) fn clear(end: Vec3) -> Self {
        let trace = Trace {
            allsolid: false,
            inopen: true,
            ..Trace::new(end)
        };
        Self {
            trace,
            contents: Contents::EMPTY,
            struck: Struck::Unknown,
            sent: None,
        }
    }

    /// Whether the move was stopped, or began in what stops it.
    #[expect(clippy::float_cmp, reason = "spec FTEBI-21.4: FTE tests fraction != 1")]
    pub(super) fn met_something(&self) -> bool {
        self.trace.fraction != 1.0 || self.trace.startsolid
    }

    /// The move also met `met`, an entity of the server's that has no edict here.
    pub(super) fn join_sent(&mut self, met: Self, entity: EdictNumber) {
        let before = self.trace;
        let trace = Trace {
            startsolid: before.startsolid || met.trace.startsolid,
            allsolid: before.allsolid || met.trace.allsolid,
            ent: Some(0),
            ..met.trace
        };
        if trace.fraction < before.fraction {
            *self = Self {
                trace,
                sent: Some(entity),
                ..met
            };
        } else if met.trace.startsolid || met.trace.allsolid {
            self.trace.startsolid = trace.startsolid;
            self.trace.allsolid = trace.allsolid;
            #[expect(
                clippy::float_cmp,
                reason = "spec CSM-12.4: FTE tests that they are equal"
            )]
            let is_level = trace.fraction == before.fraction;
            if before.ent.is_none() || is_level {
                self.contents = met.contents;
                self.trace.ent = Some(0);
                self.sent = Some(entity);
            }
        }
    }

    /// A branch of the hull ends in `contents`.
    fn passes(&mut self, contents: Contents) {
        self.trace.allsolid = false;
        if contents.meets(Contents::FLUID) {
            self.trace.inwater = true;
        } else {
            self.trace.inopen = true;
        }
    }
}

/// A box that moves, and what stops it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Movement {
    pub(super) start: Vec3,
    pub(super) end: Vec3,
    pub(super) size: Bounds,
    /// The contents it does not pass.
    pub(super) stops: Contents,
    /// The hull it asks for, one more than its index, 0 for the one its size picks.
    pub(super) hull: usize,
    pub(super) shape: MoverShape,
}

/// Where a model stands.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Place {
    pub(super) origin: Vec3,
    pub(super) angles: [f32; 3],
}

impl Place {
    /// The box in the world that has all of a model of this size here, however it is turned.
    pub(super) fn space_of(self, size: Bounds) -> Bounds {
        if self.angles.iter().all(|angle| *angle == 0.0) {
            return size.moved(self.origin);
        }
        let corners = size.mins().get().into_iter().chain(size.maxs().get());
        let reach = corners.fold(0.0_f32, |reach, part| reach.max(part.abs()));
        Bounds::at(self.origin).grown(Vec3::splat(reach))
    }

    /// Its axes; `None` when it is not turned.
    fn axes(self) -> Option<Axes> {
        let turned = self.angles.iter().any(|angle| *angle != 0.0);
        turned.then(|| Axes::of_angles(self.angles))
    }

    /// A point of the world as the model has it.
    fn seen(self, point: Vec3) -> Vec3 {
        let point = point - self.origin;
        self.axes().map_or(point, |axes| seen_by(&axes, point))
    }
}

/// `v` as the turned model has it.
pub(super) fn seen_by(axes: &Axes, v: Vec3) -> Vec3 {
    Vec3::from(axes.0.map(|axis| v.dot(Vec3::from(axis))))
}

/// `Matrix3x3_RM_Invert_Simple`: `v` of the turned model as the world has it. The axes are not quite 1
/// long, which is made good by the length of the first.
pub(super) fn unturned(axes: &Axes, v: Vec3) -> Vec3 {
    let [forward, left, up] = axes.0.map(Vec3::from);
    let scale = 1.0 / f64::from(forward.dot(forward));
    let column = |part: fn(Vec3) -> f32| {
        Vec3::new(part(forward), part(left), part(up))
            .map(|part| double_to_float(f64::from(part) * scale))
    };
    Vec3::new(
        v.dot(column(Vec3::x)),
        v.dot(column(Vec3::y)),
        v.dot(column(Vec3::z)),
    )
}

/// `VectorInterpolate`: the point `fraction` of the way from `from` to `to`.
pub(super) fn between(from: Vec3, fraction: f32, to: Vec3) -> Vec3 {
    from + (to - from) * fraction
}

impl HullSet {
    /// The box that hull `index` is for; `None` for the first, which is a point's, and for one that
    /// the map does not have.
    fn hull_size(&self, index: usize) -> Option<Bounds> {
        let (mins, maxs) = match (self.format(), self.version()) {
            (BspFormat::Quake, BspVersion::Valve) => {
                *index.checked_sub(1).and_then(|n| HALF_LIFE_HULLS.get(n))?
            }
            (
                BspFormat::Quake,
                BspVersion::Bsp29 | BspVersion::Bsp2Psb | BspVersion::Bsp2 | BspVersion::Quake64,
            )
            | (BspFormat::Hexen2, _) => self.format().hull_box(index)?,
        };
        Some(Bounds::new(Vec3::from(mins), Vec3::from(maxs)))
    }

    /// `Q1BSP_ChooseHull`: which hull of the model whose head nodes are `heads` a box of `size` is
    /// moved through, where `asked` is one more than the hull that is asked for.
    fn choose_hull(&self, heads: &[i32], size: Vec3, asked: usize) -> usize {
        // A model whose hull starts past the last node does not have it.
        let is_there = |index: usize| {
            self.hull_size(index).is_some() && {
                let hull = self.hull(index, heads);
                hull.first <= hull.last
            }
        };
        let asked = asked.checked_sub(1);
        if let Some(index) = asked.filter(|&index| index == 0 || is_there(index)) {
            return index;
        }
        let (width, height) = (size.x(), size.z());
        if width < POINT {
            0
        } else if is_there(GOLEM_HULL) {
            if width <= PENTACLE_WIDTH && is_there(PENTACLE_HULL) {
                PENTACLE_HULL
            } else if width <= PLAYER_WIDTH && height <= HALF_PLAYER_HEIGHT {
                HALF_PLAYER_HULL
            } else if width <= PLAYER_WIDTH {
                1
            } else {
                GOLEM_HULL
            }
        } else if !is_there(1) {
            0
        } else if width <= PLAYER_WIDTH || !is_there(2) {
            if height < DUCKED_HEIGHT && is_there(DUCKED_HULL) {
                DUCKED_HULL
            } else {
                1
            }
        } else {
            2
        }
    }

    /// The box of the hull that a box of `size` is moved through, `clip_mins` to `clip_maxs`.
    pub(super) fn hull_bounds(&self, size: Bounds, asked: usize) -> Bounds {
        // FTE asks the map's own model.
        let index = self.choose_hull(&[], size.size(), asked);
        self.hull_size(index).unwrap_or(Bounds::at(Vec3::ZERO))
    }

    /// What the model whose head nodes are `heads` has at `point`, told from the model.
    fn contents_at(&self, heads: &[i32], point: Vec3) -> Result<Contents, CollisionError> {
        let hull = self.hull(0, heads).in_game(BspFormat::Quake);
        let leaf = hull.point_contents(hull.first, point)?;
        Ok(Contents::of_leaf(LeafContents::from(leaf)))
    }
}

/// A brush model: its hulls, and the brushes that a program has added to it.
#[derive(Clone, Copy)]
pub(super) struct Brushwork<'a> {
    pub(super) set: &'a HullSet,
    pub(super) model: &'a BrushModel,
    pub(super) added: Option<&'a AddedBrushes>,
    /// The brushes that the file lists, which stand for its hulls.
    pub(super) solids: Option<&'a Solids>,
}

impl Brushwork<'_> {
    /// The box of it all.
    pub(super) fn bounds(&self) -> Bounds {
        let own = self.model.bounds;
        self.added.map_or(own, |added| added.bounds(own))
    }

    /// `Q1BSP_PointContents`: what it has at `point` when it stands at `place`.
    pub(super) fn contents_at(
        &self,
        place: Place,
        point: Vec3,
    ) -> Result<Contents, CollisionError> {
        let point = place.seen(point);
        let own = match self.solids {
            Some(solids) => solids.contents_at(point),
            None => self.set.contents_at(&self.model.heads, point)?,
        };
        let added = self.added.map(|added| added.contents(point));
        Ok(own | added.unwrap_or(Contents::EMPTY))
    }
}

/// What a move is clipped against.
pub(super) enum Obstacle<'a> {
    /// A brush model.
    Model(Brushwork<'a>),
    /// A model with animations, or of triangles alone.
    Shown(Rc<ShownModel>),
    /// A box about its origin.
    Box(Bounds),
}

impl Obstacle<'_> {
    /// The box that has all of it, when it is not a box itself.
    pub(super) fn bounds(&self) -> Option<Bounds> {
        match self {
            Self::Model(brushwork) => Some(brushwork.bounds()),
            Self::Shown(model) => model.bounds(),
            Self::Box(_) => None,
        }
    }

    /// `World_TransformedTrace`: the move clipped to this alone, which stands at `place`.
    pub(super) fn clip(&self, place: Place, movement: &Movement) -> Result<Impact, CollisionError> {
        let end = movement.end;
        let mut impact = Impact::unmoved(end);
        impact.trace.inopen = true;
        if end.get().iter().any(|part| part.is_nan()) {
            return Ok(impact);
        }
        let start_l = movement.start - place.origin;
        let end_l = end - place.origin;
        match self {
            Self::Model(brushwork) => {
                let local = Movement {
                    start: start_l,
                    end: end_l,
                    ..*movement
                };
                impact = local.through(brushwork, place.axes())?;
            }
            Self::Shown(model) => {
                impact = model.stop(&Movement {
                    start: start_l,
                    end: end_l,
                    ..*movement
                });
            }
            Self::Box(bounds) => {
                if !movement.stops.meets(Contents::BODY) {
                    return Ok(impact);
                }
                let around = Bounds::new(
                    bounds.mins() - movement.size.maxs(),
                    bounds.maxs() - movement.size.mins(),
                );
                let hull = BoxHull::new(around);
                impact.trace.endpos = end_l;
                hull.hull()
                    .walk((start_l, end_l), Contents::PLAYER_SOLID, &mut impact)?;
                if impact.contents != Contents::EMPTY {
                    impact.contents = Contents::BODY;
                }
            }
        }
        impact.trace.endpos += place.origin;
        Ok(impact)
    }
}

impl Movement {
    /// `Q1BSP_Trace`: the move through a model that stands at the world's origin, with its
    /// `axes` when it is turned.
    fn through(
        &self,
        brushwork: &Brushwork<'_>,
        axes: Option<Axes>,
    ) -> Result<Impact, CollisionError> {
        let mut impact = match brushwork.solids {
            Some(solids) => solids.stop(self, axes.as_ref()),
            None => self.through_hull(brushwork, axes.as_ref())?,
        };
        if impact.trace.fraction != 0.0
            && let Some(met) = (brushwork.added).and_then(|added| added.clip(self, axes.as_ref()))
            && met.trace.fraction < impact.trace.fraction
        {
            impact = met;
        }
        Ok(impact)
    }

    fn through_hull(
        &self,
        brushwork: &Brushwork<'_>,
        axes: Option<&Axes>,
    ) -> Result<Impact, CollisionError> {
        let mut impact = Impact::unmoved(Vec3::ZERO);
        let Brushwork { set, model, .. } = brushwork;
        let index = set.choose_hull(&model.heads, self.size.size(), self.hull);
        // FTE measures from a plane in floats in every game.
        let hull = set.hull(index, &model.heads).in_game(BspFormat::Quake);
        let foot = set.hull_size(index).map_or(Vec3::ZERO, Bounds::mins);
        let offset = foot - self.size.mins();
        let mut line = (self.start - offset, self.end - offset);
        if let Some(axes) = axes {
            line = (seen_by(axes, line.0), seen_by(axes, line.1));
        }
        hull.walk(line, self.stops, &mut impact)?;
        let trace = &mut impact.trace;
        #[expect(clippy::float_cmp, reason = "spec FTEBI-21.3: FTE tests fraction == 1")]
        let whole = trace.fraction == 1.0;
        trace.endpos = match axes {
            _ if whole => self.end,
            Some(_) => between(self.start, trace.fraction, self.end),
            None => trace.endpos + offset,
        };
        if let (false, Some(axes)) = (whole, axes) {
            trace.plane.normal = unturned(axes, trace.plane.normal);
        }
        Ok(impact)
    }
}

/// How a branch of a hull ended a move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Branch {
    /// `rht_solid`: it is all of what stops the move.
    Solid,
    /// `rht_empty`.
    Empty,
    /// `rht_impact`: the move was stopped in it.
    Impact,
}

/// `rhtctx_s`: the whole of a move through a hull.
struct Walk<'a> {
    hull: &'a Hull<'a>,
    stops: Contents,
    start: Vec3,
    end: Vec3,
}

/// A part of a move: how far along it starts and ends, and the two places.
#[derive(Clone, Copy)]
struct Part {
    from: (f32, Vec3),
    to: (f32, Vec3),
}

impl Hull<'_> {
    /// `Q1BSP_RecursiveHullCheck`: a point moved through the hull.
    fn walk(
        &self,
        (start, end): (Vec3, Vec3),
        stops: Contents,
        impact: &mut Impact,
    ) -> Result<(), CollisionError> {
        if start == end {
            let leaf = self.point_contents(self.first, start)?;
            let contents = Contents::of_branch(LeafContents::from(leaf));
            impact.contents = contents;
            if contents.meets(stops) {
                impact.trace.startsolid = true;
            } else {
                impact.passes(contents);
            }
            return Ok(());
        }
        let walk = Walk {
            hull: self,
            stops,
            start,
            end,
        };
        let part = Part {
            from: (0.0, start),
            to: (1.0, end),
        };
        walk.branch(self.first, part, impact, self.size())?;
        Ok(())
    }
}

impl Walk<'_> {
    /// `Q1BSP_RecursiveHullTrace`: the part of the move in the branch below `num`. `room` is how
    /// much deeper a hull without a cycle can go.
    fn branch(
        &self,
        num: i32,
        part: Part,
        impact: &mut Impact,
        room: usize,
    ) -> Result<Branch, CollisionError> {
        let (mut num, mut room) = (num, room);
        let (children, plane) = loop {
            if num < 0 {
                let contents = Contents::of_branch(LeafContents::from(num));
                if !contents.meets(self.stops) {
                    impact.passes(contents);
                    return Ok(Branch::Empty);
                }
                impact.contents = contents;
                if impact.trace.allsolid {
                    impact.trace.startsolid = true;
                }
                return Ok(Branch::Solid);
            }
            room = room
                .checked_sub(1)
                .ok_or(CollisionError::BadNode(BAD_NODE))?;
            let (node, plane) = self.hull.node(num, BAD_NODE)?;
            let [front, back] = node.children;
            let t1 = self.hull.distance(&plane, part.from.1);
            let t2 = self.hull.distance(&plane, part.to.1);
            if t1 >= 0.0 && t2 >= 0.0 {
                num = front;
            } else if t1 < 0.0 && t2 < 0.0 {
                num = back;
            } else {
                break (node.children, plane);
            }
        };
        // Where the whole move crosses the plane, which the parts before it did not round.
        let t1 = self.hull.distance(&plane, self.start);
        let t2 = self.hull.distance(&plane, self.end);
        let behind = t1 < 0.0;
        let [front, back] = children;
        let (near, far) = if behind { (back, front) } else { (front, back) };
        let mut midf = t1 / (t1 - t2);
        if midf < part.from.0 {
            midf = part.from.0;
        }
        if midf > part.to.0 {
            midf = part.to.0;
        }
        let mid = between(self.start, midf, self.end);
        let first = Part {
            to: (midf, mid),
            ..part
        };
        let ended = self.branch(near, first, impact, room)?;
        if ended != Branch::Empty && !impact.trace.allsolid {
            return Ok(ended);
        }
        let second = Part {
            from: (midf, mid),
            ..part
        };
        let ended = self.branch(far, second, impact, room)?;
        if ended != Branch::Solid {
            return Ok(ended);
        }
        let normal = Vec3::from(plane.normal);
        let plane = if behind {
            TracePlane {
                normal: -normal,
                dist: -plane.dist,
            }
        } else {
            TracePlane {
                normal,
                dist: plane.dist,
            }
        };
        let t1 = plane.normal.dot(self.start) - plane.dist;
        let t2 = plane.normal.dot(self.end) - plane.dist;
        let fraction = double_to_float((f64::from(t1) - DIST_EPSILON) / f64::from(t1 - t2));
        // `bound`: a fraction that is no number is 0.
        let fraction = if fraction >= 0.0 {
            fraction.min(1.0)
        } else {
            0.0
        };
        impact.trace.plane = plane;
        impact.trace.fraction = fraction;
        impact.trace.endpos = between(self.start, fraction, self.end);
        Ok(Branch::Impact)
    }
}

/// How far in front of a portal's plane its hole begins.
const HOLE_EPSILON: f32 = 4.0 / 32.0;
/// How far a portal's hole goes past its sides.
const HOLE_MARGIN: f32 = 24.0;
/// How wide each portal is for a player.
const PLAYER_HOLE: f32 = 128.0;
/// How far from the edge of the hole a player stops.
const PLAYER_EPSILON: f32 = 1.0 / 32.0;

/// The hole that a portal makes in what stands behind it (FTEBI-21.12).
pub(super) struct Hole {
    place: Place,
    width: f32,
    /// How far from its edge a move stops.
    epsilon: f32,
    /// Where a move ends that leaves the hole by its far side.
    leaves: Leaves,
}

/// Where a move that leaves a hole by its far side is said to end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Leaves {
    /// Where it was stopped.
    Stopped,
    /// At that side, though the move is as long as it was.
    AtFarSide,
}

impl Hole {
    /// The hole `World_PortalCSG` cuts, for whatever moves.
    pub(super) const fn for_things(place: Place, width: f32) -> Self {
        Self {
            place,
            width,
            epsilon: 0.0,
            leaves: Leaves::Stopped,
        }
    }

    /// The one `PM_PortalCSG` cuts, for a player that a command moves.
    pub(super) const fn for_players(place: Place) -> Self {
        Self {
            place,
            width: PLAYER_HOLE,
            epsilon: PLAYER_EPSILON,
            leaves: Leaves::AtFarSide,
        }
    }

    /// The far, near, right, left, up and down sides, which face into the hole, for a box of
    /// `size`.
    fn sides(&self, size: Bounds) -> [TracePlane; 6] {
        let [near, left, up] = Axes::of_angles(self.place.angles).0.map(Vec3::from);
        let origin = self.place.origin;
        let side = |normal: Vec3, back: f32| TracePlane {
            normal,
            dist: normal.dot(origin) - back,
        };
        let far = -near;
        let corner = |part: fn(Vec3) -> f32| {
            let along = part(far) >= 0.0;
            part(if along { size.maxs() } else { size.mins() })
        };
        let nearest = Vec3::new(corner(Vec3::x), corner(Vec3::y), corner(Vec3::z));
        let mut far = side(far, HOLE_EPSILON);
        far.dist -= nearest.dot(far.normal);
        let edge = |normal| {
            let mut edge = side(normal, self.width / 2.0);
            edge.dist += HOLE_MARGIN;
            edge
        };
        [
            far,
            side(near, HOLE_EPSILON),
            edge(left),
            edge(-left),
            edge(-up),
            edge(up),
        ]
    }

    /// Takes a move that ended in the hole on to its edge. Whether the portal's own plane is what
    /// stops it now.
    pub(super) fn lengthen(
        &self,
        trace: &mut Trace,
        (start, end): (Vec3, Vec3),
        size: Bounds,
    ) -> bool {
        #[expect(
            clippy::float_cmp,
            reason = "spec FTEBI-21.12: FTE tests fraction == 1"
        )]
        let unhindered = trace.fraction == 1.0 && !trace.startsolid;
        if unhindered || self.width == 0.0 {
            return false;
        }
        let place = if trace.startsolid {
            start
        } else {
            trace.endpos
        };
        let sides = self.sides(size);
        if sides
            .iter()
            .any(|side| place.dot(side.normal) - side.dist < 0.0)
        {
            return false;
        }
        let mut best: Option<(usize, TracePlane)> = None;
        let mut fraction = 1.0;
        for (number, side) in sides.into_iter().enumerate() {
            let from = start.dot(side.normal) - side.dist;
            let to = end.dot(side.normal) - side.dist;
            if from >= 0.0 && to < 0.0 {
                let crossed = (from - self.epsilon) / (from - to);
                if crossed < fraction {
                    fraction = crossed.max(0.0);
                    best = Some((number, side));
                }
            }
        }
        trace.startsolid = false;
        trace.allsolid = false;
        let endpos = between(start, fraction, end);
        if matches!(best, Some((0, _))) && trace.fraction > fraction {
            if self.leaves == Leaves::AtFarSide {
                trace.endpos = endpos;
            }
            return false;
        }
        trace.fraction = fraction;
        trace.endpos = endpos;
        let Some((number, side)) = best else {
            return false;
        };
        trace.plane = side;
        number == 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{MapSpec, bsp, plane};

    fn set(format: BspFormat, version: BspVersion) -> HullSet {
        let mut bsp = bsp(&MapSpec {
            format,
            planes: vec![plane([0.0, 0.0, 1.0], 0.0, 2)],
            clipnodes: vec![qs_bsp::ClipNode {
                planenum: 0,
                children: [-1, -2],
            }],
            ..MapSpec::default()
        });
        bsp.version = version;
        HullSet::new(&bsp)
    }

    fn size(width: f32, height: f32) -> Vec3 {
        Vec3::new(width, width, height)
    }

    // spec FTEBI-48.1: a box takes the hull of its width and height
    #[test]
    fn a_half_life_map_has_a_hull_for_who_ducks() {
        let set = set(BspFormat::Quake, BspVersion::Valve);
        let taken = |width, height| set.choose_hull(&[], size(width, height), 0);
        assert_eq!(taken(2.9, 72.0), 0);
        assert_eq!([taken(32.0, 72.0), taken(32.1, 54.1)], [1, 1]);
        assert_eq!([taken(32.0, 36.0), taken(3.0, 54.0)], [3, 3]);
        assert_eq!(taken(33.0, 36.0), 2);
        let ducked = Bounds::new(Vec3::splat(-16.0), Vec3::splat(16.0));
        let bounds = set.hull_bounds(ducked, 0);
        assert_eq!(bounds.size(), Vec3::new(32.0, 32.0, 36.0));
        assert_eq!(set.hull_bounds(ducked, 2).size().z(), 72.0);
        assert_eq!(set.hull_bounds(ducked, 1).size(), Vec3::ZERO);
    }

    // spec FTEBI-48.1, FTEBI-21.2: Quake's maps have no such hull, and Hexen II's have their own
    #[test]
    fn each_games_maps_have_their_hulls() {
        let quake = set(BspFormat::Quake, BspVersion::Bsp29);
        let taken = |width, height| quake.choose_hull(&[], size(width, height), 0);
        assert_eq!([taken(32.0, 36.0), taken(33.0, 36.0)], [1, 2]);
        assert_eq!(quake.choose_hull(&[], size(32.0, 36.0), 4), 1);
        let hexen2 = set(BspFormat::Hexen2, BspVersion::Bsp29);
        let taken = |width, height| hexen2.choose_hull(&[], size(width, height), 0);
        assert_eq!([taken(2.0, 2.0), taken(8.0, 8.0)], [0, 4]);
        assert_eq!([taken(32.0, 28.0), taken(32.0, 56.0)], [3, 1]);
        assert_eq!(taken(48.0, 40.0), 5);
    }

    // spec FTEBI-48.1: a hull that starts past the last node is not there
    #[test]
    fn a_model_can_lack_a_hull() {
        let set = set(BspFormat::Quake, BspVersion::Valve);
        let taken =
            |heads: [i32; 4], width, height| set.choose_hull(&heads, size(width, height), 0);
        assert_eq!(taken([0, 0, 0, 9], 32.0, 36.0), 1);
        assert_eq!(taken([0, 0, 9, 0], 64.0, 64.0), 1);
        assert_eq!(taken([0, 0, 9, 0], 64.0, 36.0), 3);
        assert_eq!(taken([0, 9, 0, 0], 32.0, 72.0), 0);
        assert_eq!(set.choose_hull(&[0, 0, 9, 0], size(32.0, 72.0), 3), 1);
    }
}

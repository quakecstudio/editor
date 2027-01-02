// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/com_bih.c, BIH_ClipToTriangle, BIH_TestToTriangle, BIH_ClipBoxToBrush, BIH_TestBoxInBrush, BIH_RecursiveTrace, BIH_RecursiveTest, BIH_Trace, BIH_TestContents, BIH_BuildNode, BIH_Build, BIH_BuildAlias
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/q1bsp.c, Q1BSP_LoadBrushes

//! The brushes that a map lists beside its hulls, and the triangles of a model that nothing moves.
//! They stop a mover of any size (FTEBI-47).

use core::ops::Range;
use std::collections::BTreeMap;

use qc_builtins::fte::Axes;
use qc_vm::convert::double_to_float;
use qs_bsp::bspx::Bspx;
use qs_mdl::animated::AliasModel;
use qs_units::{Axis, Bounds, Vec3};

use super::contents::{Contents, LeafContents};
use super::fte_trace::{Impact, Movement, between};
use super::{DIST_EPSILON, TracePlane};
use crate::HALF;

/// How many solids are kept in a list, where more are divided in two.
const MOST_IN_LIST: usize = 8;
/// How far behind its face a triangle is solid.
const THICKNESS: f32 = 4.0;
/// How far around a triangle a move is looked at.
const NEAR_TRIANGLE: f32 = 1.0 / 8.0;
/// How far around a point's move a solid is looked for.
const POINT_REACH: f32 = 1.0 / 32.0;
/// The version of a list of brushes.
const LIST_VERSION: u32 = 1;
/// The bytes of the head of a list, and what FTE takes for the least of a brush and of a plane.
const LIST_HEAD: usize = 16;

/// The parts of a box's width and depth that make a capsule's radius.
const QUARTER: f64 = 4.0;

/// The shape of what moves: `geomtype` of the entity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum MoverShape {
    #[default]
    Box,
    /// `GEOMTYPE_CAPSULE`: a pillar with round ends.
    Capsule,
}

impl MoverShape {
    /// The shape that an entity's `geomtype` is.
    #[expect(
        clippy::float_cmp_const,
        reason = "spec FTEBI-47.3: FTE compares the field with a whole number"
    )]
    pub(super) fn of_entity(geomtype: f32) -> Self {
        const CAPSULE: f32 = 3.0;
        if geomtype == CAPSULE {
            Self::Capsule
        } else {
            Self::Box
        }
    }
}

/// How far what moves reaches from its origin.
#[derive(Clone, Copy, Debug)]
enum Reach {
    Point,
    Box(Bounds),
    Capsule {
        up: Vec3,
        radius: f32,
        /// The middle of each round end, above and below the origin.
        top: f32,
        bottom: f32,
    },
}

impl Reach {
    fn new(movement: &Movement, axes: Option<Axes>) -> Self {
        let size = movement.size;
        if size.mins().is_zero() && size.maxs().is_zero() {
            return Self::Point;
        }
        match movement.shape {
            MoverShape::Box => Self::Box(size),
            MoverShape::Capsule => {
                let around = size.size();
                let radius = double_to_float(f64::from(around.x() + around.y()) / QUARTER);
                Self::Capsule {
                    up: axes.map_or(Vec3::new(0.0, 0.0, 1.0), |axes| {
                        let [forward, left, up] =
                            axes.directions().map(|axis| Vec3::from(axis).z());
                        Vec3::new(forward, -left, up)
                    }),
                    radius,
                    top: size.maxs().z() - radius,
                    bottom: size.mins().z() + radius,
                }
            }
        }
    }

    /// The plane's distance, moved out so that the origin of what moves is stopped by it.
    fn distance(self, plane: FacePlane) -> f64 {
        let FacePlane { normal, dist } = plane;
        let dist = f64::from(dist);
        match self {
            Self::Point => dist,
            Self::Box(size) => {
                let [x, y, z] = normal.get().map(|part| part < 0.0);
                let (mins, maxs) = (size.mins(), size.maxs());
                let nearest = Vec3::new(
                    if x { maxs.x() } else { mins.x() },
                    if y { maxs.y() } else { mins.y() },
                    if z { maxs.z() } else { mins.z() },
                );
                dist - f64::from(nearest.dot(normal))
            }
            Self::Capsule {
                up,
                radius,
                top,
                bottom,
            } => {
                let along = up.dot(normal);
                let end = if along < 0.0 { top } else { bottom };
                dist - (f64::from(along) * f64::from(end) - f64::from(radius))
            }
        }
    }
}

/// The plane of a face, which looks out of the brush.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct FacePlane {
    normal: Vec3,
    dist: f32,
}

/// What a solid is.
#[derive(Clone, Debug, PartialEq)]
enum Form {
    /// What is behind all of these planes. The last six are the sides of its box.
    Brush(Vec<FacePlane>),
    Triangle(Triangle),
}

/// The corners of a triangle.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Triangle([Vec3; 3]);

#[derive(Clone, Debug, PartialEq)]
struct Solid {
    bounds: Bounds,
    contents: Contents,
    form: Form,
}

/// A part of the tree.
#[derive(Clone, Debug, PartialEq)]
enum Node {
    Solid(Solid),
    List(Range<usize>),
    /// Two parts, one after the other in the tree, and how far each reaches along an axis.
    Halves {
        axis: Axis,
        first: usize,
        reach: [(f32, f32); 2],
    },
}

/// Solids, divided so that a move looks at few of them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Solids {
    nodes: Vec<Node>,
    bounds: Bounds,
}

impl Triangle {
    /// The planes that what is in it is behind: its face, 4 units below it, and its edges.
    fn planes(self) -> [FacePlane; 5] {
        let Self([a, b, c]) = self;
        let (back, along) = (a - b, c - b);
        let (normal, _) = back.cross(along).normalize();
        let dist = a.dot(normal);
        let edge = |out: Vec3, corner: Vec3| {
            let (normal, _) = out.normalize();
            FacePlane {
                normal,
                dist: corner.dot(normal),
            }
        };
        [
            FacePlane { normal, dist },
            FacePlane {
                normal: -normal,
                dist: -dist + THICKNESS,
            },
            edge(back.cross(normal), b),
            edge(normal.cross(along), c),
            edge(normal.cross(a - c), a),
        ]
    }
}

impl Solid {
    fn is_left_of(&self, other: &Self, axis: Axis) -> core::cmp::Ordering {
        let middle = |solid: &Self| solid.bounds.maxs()[axis] + solid.bounds.mins()[axis];
        middle(self).total_cmp(&middle(other))
    }

    /// The next of a map's lists: the number of its model, its brushes, and what follows it. One
    /// that breaks off has no brushes and nothing follows it.
    fn list(lump: &[u8]) -> Option<List<'_>> {
        let (head, mut rest) = taken::<LIST_HEAD>(lump)?;
        let (words, _) = head.as_chunks();
        let words = words.iter().map(|word| u32::from_le_bytes(*word));
        let words: Vec<_> = words.collect();
        let [version, model, brushes, mut planes] = *words else {
            return None;
        };
        let size = |count: u32| usize::try_from(count).ok()?.checked_mul(LIST_HEAD);
        let least = size(brushes)?.checked_add(size(planes)?)?;
        if version != LIST_VERSION || rest.len() < least {
            return None;
        }
        let model = usize::try_from(model).ok()?;
        let mut solids = Vec::new();
        for _ in 0..brushes {
            let Some((solid, after)) = Self::listed(rest, &mut planes) else {
                return Some(List {
                    model,
                    solids: Vec::new(),
                    rest: None,
                });
            };
            solids.push(solid);
            rest = after;
        }
        Some(List {
            model,
            solids,
            rest: Some(rest),
        })
    }

    /// A brush of a list, which has `planes` more, and what follows it.
    fn listed<'a>(lump: &'a [u8], planes: &mut u32) -> Option<(Self, &'a [u8])> {
        let vector = |lump: &'a [u8]| -> Option<(Vec3, &'a [u8])> {
            let (x, rest) = taken(lump)?;
            let (y, rest) = taken(rest)?;
            let (z, rest) = taken(rest)?;
            Some((Vec3::from([x, y, z].map(f32::from_le_bytes)), rest))
        };
        let (mins, rest) = vector(lump)?;
        let (maxs, rest) = vector(rest)?;
        let (contents, rest) = taken(rest)?;
        let (count, mut rest) = taken(rest)?;
        let count = u16::from_le_bytes(count);
        *planes = planes.checked_sub(count.into())?;
        let mut sides = Vec::new();
        for _ in 0..count {
            let (normal, after) = vector(rest)?;
            let (dist, after) = taken(after)?;
            let dist = f32::from_le_bytes(dist);
            sides.push(FacePlane { normal, dist });
            rest = after;
        }
        let bounds = Bounds::new(mins, maxs);
        sides.extend(FacePlane::sides_of(bounds));
        let leaf = LeafContents::from(i32::from(i16::from_le_bytes(contents)));
        let solid = Self {
            bounds,
            contents: Contents::of_leaf(leaf),
            form: Form::Brush(sides),
        };
        Some((solid, rest))
    }
}

impl FacePlane {
    /// The six sides of a box, those that look up an axis first.
    fn sides_of(bounds: Bounds) -> Vec<Self> {
        let upward = Axis::ALL.map(|axis| Self {
            normal: Vec3::along(axis, 1.0),
            dist: bounds.maxs()[axis],
        });
        let downward = Axis::ALL.map(|axis| Self {
            normal: Vec3::along(axis, -1.0),
            dist: -bounds.mins()[axis],
        });
        upward.into_iter().chain(downward).collect()
    }
}

impl Solids {
    /// `BIH_Build`: the tree of `solids` in the model whose box is `bounds`.
    fn new(mut solids: Vec<Solid>, bounds: Bounds) -> Self {
        let mut tree = Self {
            nodes: vec![Node::List(0..0)],
            bounds,
        };
        if !solids.is_empty() {
            tree.build(0, &mut solids);
        }
        tree
    }

    /// `BIH_BuildAlias`: the triangles of a model.
    pub(crate) fn of_model(model: &AliasModel) -> Self {
        let mut solids = Vec::new();
        for surface in &model.surfaces {
            let vertices = model.vertices_shown(surface, None).unwrap_or_default();
            let contents = Contents::from_bits(surface.contents.cast_signed());
            for corners in &surface.triangles {
                let corners = corners.map(|corner| {
                    let vertex = vertices.get(corner);
                    vertex.map_or_default(|vertex| vertex.place)
                });
                solids.push(Solid {
                    bounds: Bounds::around(&corners).unwrap_or_default(),
                    contents,
                    form: Form::Triangle(Triangle(corners)),
                });
            }
        }
        Self::new(solids, model.bounds)
    }

    /// `BIH_BuildNode`: puts `solids` at place `at`, and gives the box around them.
    fn build(&mut self, at: usize, solids: &mut [Solid]) -> Bounds {
        let (node, bounds) = match solids {
            [solid] => (
                Node::Solid(solid.clone()),
                // "expand by 1qu, to avoid precision issues."
                solid.bounds.grown(Vec3::splat(1.0)),
            ),
            solids if solids.len() < MOST_IN_LIST => {
                let first = self.more(solids.len());
                let mut bounds: Option<Bounds> = None;
                for (child, solid) in (first..).zip(solids.chunks_mut(1)) {
                    let around = self.build(child, solid);
                    bounds = Some(bounds.map_or(around, |bounds| bounds.joined(around)));
                }
                (
                    Node::List(first..self.nodes.len()),
                    bounds.unwrap_or_default(),
                )
            }
            solids => {
                let axis = Self::best_axis(solids);
                solids.sort_by(|a, b| a.is_left_of(b, axis));
                let first = self.more(2);
                let (left, right) = solids.split_at_mut(solids.len().div_euclid(2));
                let left = self.build(first, left);
                let right = self.build(first.saturating_add(1), right);
                let reach = [left, right].map(|half| (half.mins()[axis], half.maxs()[axis]));
                (Node::Halves { axis, first, reach }, left.joined(right))
            }
        };
        if let Some(place) = self.nodes.get_mut(at) {
            *place = node;
        }
        bounds
    }

    /// Room for `count` more parts, and the place of the first.
    fn more(&mut self, count: usize) -> usize {
        let first = self.nodes.len();
        let empty = Node::List(0..0);
        self.nodes.resize(first.saturating_add(count), empty);
        first
    }

    /// The axis along which the middle divides the solids the most evenly.
    fn best_axis(solids: &[Solid]) -> Axis {
        let boxes: Vec<_> = solids.iter().map(|solid| solid.bounds).collect();
        let around = boxes.iter().copied().reduce(Bounds::joined);
        let middle = around.map_or(Vec3::ZERO, |around| (around.maxs() + around.mins()) * HALF);
        let [x, y, z] = Axis::ALL.map(|axis| {
            // FTE takes the smaller of this and of the count that starts left of the middle, which
            // has all of these in it.
            (boxes
                .iter()
                .filter(|bounds| bounds.maxs()[axis] < middle[axis]))
            .count()
        });
        if x > y && x > z {
            Axis::X
        } else if y > z {
            Axis::Y
        } else {
            Axis::Z
        }
    }

    /// `BIH_PointContents`: what is at `point`, as the model has it.
    pub(super) fn contents_at(&self, point: Vec3) -> Contents {
        self.contents_in(0, point)
    }

    /// `BIH_TestContents`.
    fn contents_in(&self, at: usize, point: Vec3) -> Contents {
        match self.nodes.get(at) {
            Some(Node::Solid(solid)) => {
                let is_outside = |plane: &FacePlane| point.dot(plane.normal) - plane.dist > 0.0;
                match &solid.form {
                    Form::Brush(planes)
                        if solid.bounds.holds(point) && !planes.iter().any(is_outside) =>
                    {
                        solid.contents
                    }
                    Form::Brush(_) | Form::Triangle(_) => Contents::EMPTY,
                }
            }
            Some(Node::List(children)) => children.clone().fold(Contents::EMPTY, |all, child| {
                all | self.contents_in(child, point)
            }),
            Some(Node::Halves { axis, first, reach }) => (*first..)
                .zip(reach)
                .filter(|(_, (least, most))| (*least..=*most).contains(&point[*axis]))
                .fold(Contents::EMPTY, |all, (child, _)| {
                    all | self.contents_in(child, point)
                }),
            None => Contents::EMPTY,
        }
    }

    /// `BIH_Trace`: the move, told from the model's place, stopped by the solids.
    pub(super) fn stop(&self, movement: &Movement, axes: Option<Axes>) -> Impact {
        let Passage {
            near, mut impact, ..
        } = self.passage(movement, axes);
        let near = near.max(0.0);
        #[expect(clippy::float_cmp, reason = "spec FTEBI-47.3: FTE tests fraction == 1")]
        let is_whole = near == 1.0;
        impact.trace.fraction = near;
        if !is_whole {
            impact.trace.endpos = between(movement.start, near, movement.end);
            if let Some(axes) = axes {
                let normal = axes.unseen(impact.trace.plane.normal.get());
                impact.trace.plane.normal = Vec3::from(normal);
            }
        }
        impact
    }

    /// The move past the solids, and how far it got.
    fn passage(&self, movement: &Movement, axes: Option<Axes>) -> Passage {
        let middle = (movement.size.maxs() + movement.size.mins()) * HALF;
        let seen =
            |place: Vec3| axes.map_or(place, |axes| Vec3::from(axes.seen(place.get()))) + middle;
        let centred = Movement {
            start: seen(movement.start),
            end: seen(movement.end),
            size: movement.size.moved(-middle),
            ..*movement
        };
        let size = centred.size;
        let reach = Reach::new(&centred, axes);
        let grown = match reach {
            Reach::Point => Vec3::splat(POINT_REACH),
            Reach::Box(size) => (-size.mins()).max(size.maxs()) + Vec3::splat(1.0),
            Reach::Capsule { .. } => Vec3::splat((-size.mins().z()).max(size.maxs().z()) + 1.0),
        };
        let line = Bounds::between(centred.start, centred.end);
        let swept = match reach {
            Reach::Point => line,
            Reach::Box(size) => Bounds::new(line.mins() + size.mins(), line.maxs() + size.maxs()),
            Reach::Capsule { .. } => line.grown(grown),
        };
        let mut passage = Passage {
            start: centred.start,
            end: centred.end,
            way: centred.end - centred.start,
            reach,
            grown,
            swept: swept.grown(Vec3::splat(1.0)),
            stops: movement.stops,
            truth: 1.0,
            near: 1.0,
            impact: Impact::clear(movement.end),
        };
        passage.impact.trace.inopen = false;
        if centred.start == centred.end {
            self.test(0, &mut passage);
        } else {
            let swept = passage.swept;
            self.pass(0, &mut passage, swept, self.bounds);
        }
        passage
    }

    /// `BIH_RecursiveTrace`: the part of a move that is in `swept` against the part of the tree
    /// that is in `around`.
    fn pass(&self, at: usize, passage: &mut Passage, swept: Bounds, around: Bounds) {
        let (axis, first, reach) = match self.nodes.get(at) {
            Some(Node::Solid(solid)) => {
                if passage.sees(solid, swept) {
                    passage.clip(solid);
                }
                return;
            }
            Some(Node::List(children)) => {
                for child in children.clone() {
                    self.pass(child, passage, swept, around);
                }
                return;
            }
            Some(Node::Halves { axis, first, reach }) => (*axis, *first, reach),
            None => return,
        };
        let way = passage.way[axis];
        let is_backward = way < 0.0;
        let mut halves: Vec<_> = (first..).zip(reach).collect();
        if is_backward {
            halves.reverse();
        }
        for (child, &(least, most)) in halves {
            let (least, most) = (least - passage.grown[axis], most + passage.grown[axis]);
            let (mut mins, mut maxs) = (around.mins(), around.maxs());
            (mins[axis], maxs[axis]) = (least, most);
            let half = Bounds::new(mins, maxs);
            let from = passage.start[axis];
            if way == 0.0 {
                if (least..=most).contains(&from) {
                    self.pass(child, passage, swept, half);
                }
                continue;
            }
            if !swept.touches(half) {
                continue;
            }
            let (enters, leaves) = if is_backward {
                (most, least)
            } else {
                (least, most)
            };
            let entered = (enters - from) / way;
            if entered <= passage.truth {
                let place = |fraction: f32| passage.start + passage.way * fraction;
                let part = Bounds::between(place(entered), place((leaves - from) / way));
                let part = part.grown(passage.grown);
                let part =
                    Bounds::new(swept.mins().max(part.mins()), swept.maxs().min(part.maxs()));
                self.pass(child, passage, part, half);
            }
        }
    }

    /// `BIH_RecursiveTest`: what stands still against the solids.
    fn test(&self, at: usize, passage: &mut Passage) {
        match self.nodes.get(at) {
            Some(Node::Solid(solid)) => passage.test(solid),
            Some(Node::List(children)) => {
                for child in children.clone() {
                    self.test(child, passage);
                    if passage.impact.trace.allsolid {
                        break;
                    }
                }
            }
            Some(Node::Halves { axis, first, reach }) => {
                let grown = passage.grown[*axis];
                for (child, (least, most)) in (*first..).zip(reach) {
                    let is_there = (least - grown..=most + grown).contains(&passage.start[*axis]);
                    if is_there && !passage.impact.trace.allsolid {
                        self.test(child, passage);
                    }
                }
            }
            None => {}
        }
    }

    /// `Q1BSP_LoadBrushes`: the brushes that a map lists for each of its models, by the model's
    /// number, where `boxes` are the models' own.
    pub(super) fn listed(file: &[u8], boxes: &[Bounds]) -> BTreeMap<usize, Self> {
        let mut found = BTreeMap::new();
        let lumps = Bspx::read(file);
        let Some(mut lump) = lumps.get(b"BRUSHLIST").filter(|lump| !lump.is_empty()) else {
            return found;
        };
        while let Some(List {
            model,
            solids,
            rest,
        }) = Solid::list(lump)
        {
            let Some(bounds) = boxes.get(model) else {
                break;
            };
            found.insert(model, Self::new(solids, *bounds));
            match rest {
                Some(rest) => lump = rest,
                None => break,
            }
        }
        found
    }
}

/// One value of a list of brushes, and the list after it.
fn taken<const N: usize>(lump: &[u8]) -> Option<([u8; N], &[u8])> {
    lump.split_first_chunk().map(|(value, rest)| (*value, rest))
}

/// The brushes of one model of a map, and what follows them in the lump.
struct List<'a> {
    model: usize,
    solids: Vec<Solid>,
    rest: Option<&'a [u8]>,
}

/// `bihtrace_s`: a move past the solids, and what has stopped it so far.
struct Passage {
    start: Vec3,
    end: Vec3,
    way: Vec3,
    reach: Reach,
    /// How far around the start and the end solids are looked for.
    grown: Vec3,
    /// Where the move goes, and a little around it.
    swept: Bounds,
    stops: Contents,
    /// How far it is to what stops the move, and how far the move gets.
    truth: f32,
    near: f32,
    impact: Impact,
}

/// A move against the planes of one solid.
struct Crossing {
    line: (Vec3, Vec3),
    entered: f32,
    near: f32,
    left: f32,
    plane: Option<TracePlane>,
    starts_outside: bool,
    ends_outside: bool,
}

impl Crossing {
    /// The move against `plane`, whose distance for what moves is `dist`; `None` when it never
    /// gets behind it.
    fn against(&mut self, plane: FacePlane, dist: f32) -> Option<()> {
        let first = self.line.0.dot(plane.normal) - dist;
        let last = self.line.1.dot(plane.normal) - dist;
        self.ends_outside |= last > 0.0;
        self.starts_outside |= first > 0.0;
        if first > 0.0 && last >= first {
            return None;
        }
        if first <= 0.0 && last <= 0.0 {
            return Some(());
        }
        let fraction = first / (first - last);
        if first > last {
            if fraction > self.entered {
                self.entered = fraction;
                let short = f64::from(first) - DIST_EPSILON;
                self.near = double_to_float(short / f64::from(first - last));
                self.plane = Some(TracePlane {
                    normal: plane.normal,
                    dist: plane.dist,
                });
            }
        } else if fraction < self.left {
            self.left = fraction;
        }
        Some(())
    }
}

impl Passage {
    /// The planes of a solid, and the distance of each for what moves.
    fn planes(&self, solid: &Solid) -> impl Iterator<Item = (FacePlane, f32)> {
        let reach = self.reach;
        let (listed, mut own): (&[FacePlane], _) = match &solid.form {
            Form::Brush(planes) => (planes, Vec::new()),
            Form::Triangle(triangle) => (&[], triangle.planes().to_vec()),
        };
        match (&solid.form, reach) {
            (Form::Brush(_), _) | (Form::Triangle(_), Reach::Point) => {}
            // They keep a box from catching on a sharp edge.
            (Form::Triangle(_), Reach::Box(_) | Reach::Capsule { .. }) => {
                own.extend(FacePlane::sides_of(solid.bounds));
            }
        }
        let planes = listed.iter().copied().chain(own);
        planes.map(move |plane| (plane, double_to_float(reach.distance(plane))))
    }

    /// Whether a solid can stop the part of the move that is in `swept`.
    fn sees(&self, solid: &Solid, swept: Bounds) -> bool {
        solid.contents.meets(self.stops)
            && match &solid.form {
                Form::Brush(_) => solid.bounds.touches(swept),
                Form::Triangle(_) => self.is_near(solid),
            }
    }

    /// Whether the move comes near the box of a solid.
    fn is_near(&self, solid: &Solid) -> bool {
        let around = self.swept.grown(Vec3::splat(NEAR_TRIANGLE));
        around.touches(solid.bounds)
    }

    /// `BIH_ClipToTriangle` and `BIH_ClipBoxToBrush`.
    fn clip(&mut self, solid: &Solid) {
        let mut crossing = Crossing {
            line: (self.start, self.end),
            entered: -1.0,
            near: 0.0,
            left: 2.0,
            plane: None,
            starts_outside: false,
            ends_outside: false,
        };
        for (plane, dist) in self.planes(solid) {
            if crossing.against(plane, dist).is_none() {
                return;
            }
        }
        if !crossing.starts_outside {
            self.impact.trace.startsolid = true;
            self.impact.trace.allsolid |= !crossing.ends_outside;
            return;
        }
        if let Some(plane) = crossing.plane
            && crossing.entered <= crossing.left
            && crossing.entered <= self.truth
        {
            self.near = crossing.near;
            self.truth = crossing.entered.max(0.0);
            self.impact.trace.plane = plane;
            self.impact.contents = solid.contents;
        }
    }

    /// `BIH_TestToTriangle` and `BIH_TestBoxInBrush`.
    fn test(&mut self, solid: &Solid) {
        match &solid.form {
            Form::Triangle(_) if !self.is_near(solid) => return,
            Form::Brush(_) | Form::Triangle(_) => {}
        }
        let start = self.start;
        let mut planes = self.planes(solid);
        if solid.contents.meets(self.stops)
            && !planes.any(|(plane, dist)| start.dot(plane.normal) - dist > 0.0)
        {
            drop(planes);
            self.impact.trace.startsolid = true;
            self.impact.trace.allsolid = true;
            self.impact.contents |= solid.contents;
        }
    }
}

#[cfg(test)]
mod tests;

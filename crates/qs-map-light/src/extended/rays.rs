// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2016 Eric Wasylishen
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: light/trace_embree.cc, Embree_FilterFuncN, PerRay_FilterFuncN, AddGlassToRay, AddDynamicOccluderToRay

//! What a ray of light meets (LIGHT-11): the triangles of the faces that cast shadows, in a
//! tree of boxes, with what each stands for; and the two questions lighting asks of them,
//! whether anything stands between a sample and a light, and what a ray toward the sky reaches
//! first.
//!
//! ericw-tools asks Embree; the tree and the triangle test here are our own, so a ray that
//! grazes the edge of a triangle may be answered differently (LIGHT-11.9).

use crate::extended::keys::CHANNEL_DEFAULT;
use crate::extended::math::Aabb;
use crate::{AXES, Axis, Vec3};

/// The most triangles a leaf of the tree holds.
const LEAF_TRIANGLES: usize = 4;
/// Half, as what the sum of a box's two corners is scaled by for its middle.
const HALF: f32 = 0.5;
/// The corners of a triangle, as what their sum is divided by for its middle.
const CORNERS: f32 = 3.0;
/// A texel that is not see-through.
const OPAQUE: u8 = 255;

/// What a triangle is to light (LIGHT-11.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Surface {
    /// Sky: sunlight comes from it, and it stops every other light.
    Sky,
    /// Solid: it stops light.
    Solid,
    /// It stops light for some rays: asked of each (LIGHT-11.4).
    Filtered,
}

/// The model a ray starts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ModelId(pub(crate) usize);

/// What a triangle stands for: its face's model and how it casts shadow (`triinfo`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Caster {
    pub(crate) model: ModelId,
    pub(crate) face: usize,
    pub(crate) surface: Surface,
    /// `_shadowworldonly`: it shadows only the world.
    pub(crate) world_only: bool,
    /// `_shadowself`: it shadows only its own model.
    pub(crate) self_only: bool,
    /// `_switchableshadow`: the style its shadow is switched by.
    pub(crate) switch_style: Option<i32>,
    pub(crate) channels: i32,
    pub(crate) alpha: f32,
    /// A texture whose name starts with `{`.
    pub(crate) fence: bool,
    /// An alpha under 1.
    pub(crate) glass: bool,
}

/// Who asks: the model the sample is on and the channels its light is stopped on
/// (`ray_source_info`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Asker {
    /// The model, none for a point that is on no face.
    pub(crate) model: Option<ModelId>,
    /// Its model's `switchshadstyle`.
    pub(crate) switch_style: i32,
    pub(crate) shadow_mask: i32,
}

impl Asker {
    /// A point on no model, on the default channel.
    pub(crate) const NOBODY: Self = Self {
        model: None,
        switch_style: 0,
        shadow_mask: CHANNEL_DEFAULT,
    };
}

/// The boxes of a tree a ray has yet to look in, each with how far along the ray it is
/// entered: kept between rays so that each does not make its own.
pub(crate) type Stack = Vec<(Child, f32)>;

/// A texel: its red, green and blue, and its alpha.
pub(crate) type Texel = [u8; 4];

/// The texels of the faces: what a fence or glass triangle is at a point (`SampleTexture`).
pub(crate) trait Texels: Sync {
    /// The colour and alpha of `face`'s texture at `point`; all 0 for a missing texture.
    fn sample(&self, face: usize, point: Vec3) -> Texel;
}

/// What a ray passed through without being stopped (LIGHT-11.5, LIGHT-11.6).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Passed {
    /// The style of a switchable shadow it crossed, 0 for none.
    pub(crate) dynamic_style: i32,
    /// The colour and opacity of glass it left.
    pub(crate) glass: Option<(Vec3, f32)>,
}

impl Passed {
    /// `getPushedRayColor`: `colour` tinted by the glass, by its opacity.
    pub(crate) fn tinted(&self, colour: Vec3) -> Vec3 {
        match self.glass {
            Some((glass, opacity)) => {
                let tinted = colour.mul_each(glass);
                (colour * (1.0 - opacity)) + (tinted * opacity)
            }
            None => colour,
        }
    }
}

/// What a ray reaches first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Struck {
    /// What it hit and how far along; none when it hit nothing.
    pub(crate) hit: Option<(Surface, f32)>,
    /// The face it hit.
    pub(crate) face: Option<usize>,
    pub(crate) passed: Passed,
}

/// What stopped the last of a run of rays, to be tried first by the next
/// ([`Rays::occluded_after`]).
#[derive(Default)]
pub(crate) struct LastBlocker(Option<Triangle>);

#[derive(Clone, Copy)]
struct Triangle {
    v0: Vec3,
    /// `v0 - v1`.
    e1: Vec3,
    /// `v2 - v0`.
    e2: Vec3,
    /// `e2` cross `e1`: the geometric normal, not unit.
    normal: Vec3,
    caster: usize,
}

impl Triangle {
    /// Where along the ray from `origin` along `dir` it is hit, past 0 and at most `far`: the
    /// Moller-Trumbore test, a hit on an edge counting (LIGHT-11.9).
    #[inline(always)]
    fn hit(&self, origin: Vec3, dir: Vec3, far: f32) -> Option<f32> {
        let to_corner = self.v0 - origin;
        let around = fused_cross(to_corner, dir);
        let den = fused_dot(self.normal, dir);
        if den == 0.0 {
            return None;
        }
        let (size, sign) = (den.abs(), den.signum());
        let u = fused_dot(around, self.e2) * sign;
        let v = fused_dot(around, self.e1) * sign;
        if u < 0.0 || v < 0.0 || u + v > size {
            return None;
        }
        let t = fused_dot(self.normal, to_corner) * sign;
        if !(t > 0.0 && t <= size * far) {
            return None;
        }
        Some(t / size)
    }

    /// For each axis `dir` does not move along, the side of the plane through `origin`
    /// across that axis the triangle lies wholly on; none where it spans it.
    fn sides_of(&self, origin: Vec3, dir: Vec3) -> [Option<Side>; AXES] {
        let (v1, v2) = ((self.v0 - self.e1), (self.v0 + self.e2));
        let mut out = [None; AXES];
        for (axis, slot) in Axis::ALL.into_iter().zip(out.iter_mut()) {
            let (d, o) = (dir[axis], origin[axis]);
            let (a, b, c) = (self.v0[axis], v1[axis], v2[axis]);
            if d.abs() >= NEARLY_IN_PLANE {
                continue;
            }
            let (above, below) = (o <= a.min(b).min(c), o >= a.max(b).max(c));
            *slot = match (above, below) {
                (true, _) if d == 0.0 => Some(Side::High),
                (_, true) if d == 0.0 => Some(Side::Low),
                (true, _) => Some(if d > 0.0 { Side::Ahead } else { Side::Behind }),
                (_, true) => Some(if d < 0.0 { Side::Ahead } else { Side::Behind }),
                _ => None,
            };
        }
        out
    }
}

/// The even cuts of an axis a node's split is chosen from.
const SPLIT_BINS: u8 = 16;

/// The bin a triangle's middle falls in, `along` its place in bin widths from the first.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a place from 0 to the number of bins, cut to a whole bin"
)]
fn bin_of(along: f32) -> usize {
    (along.max(0.0) as usize).min(usize::from(SPLIT_BINS).saturating_sub(1))
}

/// A count of triangles as a float.
#[expect(
    clippy::cast_precision_loss,
    reason = "a count of triangles weighs a box's surface: its last digits do not matter"
)]
const fn count_of(count: u32) -> f32 {
    count as f32
}

/// A dot product with each product but the last fused into the sum, as Embree works it
/// where the processor fuses a multiply and an add (LIGHT-11.9).
fn fused_dot(a: Vec3, b: Vec3) -> f32 {
    a.x().mul_add(b.x(), a.y().mul_add(b.y(), a.z() * b.z()))
}

/// A cross product with the first product of each difference fused into it.
fn fused_cross(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(
        a.y().mul_add(b.z(), -(a.z() * b.y())),
        a.z().mul_add(b.x(), -(a.x() * b.z())),
        a.x().mul_add(b.y(), -(a.y() * b.x())),
    )
}

/// A side of a plane across an axis.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    /// The triangle is wholly below a ray that does not move along the axis.
    Low,
    /// It is wholly above one.
    High,
    /// The ray moves, by next to nothing, toward the triangle's side.
    Ahead,
    /// It moves away from it.
    Behind,
}

/// A ray that moves less than this along an axis for each unit it goes runs along the
/// planes across that axis.
const NEARLY_IN_PLANE: f32 = 1e-6;

/// How near two hits are for them to be of one surface.
const SAME_DISTANCE: f32 = 0.01;

#[derive(Clone, Copy)]
struct Bounds {
    min: Vec3,
    max: Vec3,
}

impl Bounds {
    const EMPTY: Self = Self {
        min: Vec3::splat(f32::INFINITY),
        max: Vec3::splat(f32::NEG_INFINITY),
    };

    fn with(self, point: Vec3) -> Self {
        Self {
            min: self.min.min(point),
            max: self.max.max(point),
        }
    }

    /// The box widened to hold `triangle`.
    fn with_triangle(self, triangle: &Triangle) -> Self {
        self.with(triangle.v0)
            .with(triangle.v0 - triangle.e1)
            .with(triangle.v0 + triangle.e2)
    }

    /// The box's surface, halved; nothing for a box that holds nothing.
    fn half_surface(self) -> f32 {
        let size = self.max - self.min;
        if size.get().iter().any(|c| *c < 0.0) {
            return 0.0;
        }
        size.x() * size.y() + size.y() * size.z() + size.z() * size.x()
    }

    /// Where to part `pending`, whose middles this box holds: the axis and the coordinate
    /// that leave the least surface, each side's box weighed by its triangles, of the
    /// [`SPLIT_BINS`] even cuts of each axis; none when no cut parts them.
    fn best_split(self, pending: &[(Vec3, Triangle)]) -> Option<(Axis, f32)> {
        let mut best: Option<(f32, Axis, f32)> = None;
        for axis in Axis::ALL {
            let (low, high) = (self.min[axis], self.max[axis]);
            let width = (high - low) / f32::from(SPLIT_BINS);
            if width <= 0.0 {
                continue;
            }
            let mut bins = [(Self::EMPTY, 0_u32); SPLIT_BINS as usize];
            for (middle, triangle) in pending {
                let along = middle[axis];
                let bin = bin_of((along - low) / width);
                if let Some((bounds, count)) = bins.get_mut(bin) {
                    *bounds = bounds.with_triangle(triangle);
                    *count = count.saturating_add(1);
                }
            }
            // The boxes and counts of the bins after each cut, then those before it.
            let mut after = [(Self::EMPTY, 0_u32); SPLIT_BINS as usize];
            let mut running = (Self::EMPTY, 0_u32);
            for (slot, (bounds, count)) in after.iter_mut().zip(&bins).rev() {
                running = (running.0.union(*bounds), running.1.saturating_add(*count));
                *slot = running;
            }
            let mut before = (Self::EMPTY, 0_u32);
            for (cut, ((bounds, count), rest)) in bins.iter().zip(after.iter().skip(1)).enumerate()
            {
                before = (before.0.union(*bounds), before.1.saturating_add(*count));
                if before.1 == 0 || rest.1 == 0 {
                    continue;
                }
                let cost = before.0.half_surface() * count_of(before.1)
                    + rest.0.half_surface() * count_of(rest.1);
                if best.is_none_or(|(least, ..)| cost < least) {
                    let cuts = u8::try_from(cut.saturating_add(1)).unwrap_or(SPLIT_BINS);
                    best = Some((cost, axis, low + width * f32::from(cuts)));
                }
            }
        }
        best.map(|(_, axis, coordinate)| (axis, coordinate))
    }

    /// The box that holds both.
    fn union(self, other: Self) -> Self {
        Self {
            min: Vec3::new(
                self.min.x().min(other.min.x()),
                self.min.y().min(other.min.y()),
                self.min.z().min(other.min.z()),
            ),
            max: Vec3::new(
                self.max.x().max(other.max.x()),
                self.max.y().max(other.max.y()),
                self.max.z().max(other.max.z()),
            ),
        }
    }
}

/// The boxes a node of the tree holds.
const WIDTH: usize = 4;

/// What is under one of a node's boxes.
#[derive(Clone, Copy, Default)]
pub(crate) enum Child {
    /// Nothing: the node has fewer than [`WIDTH`] boxes.
    #[default]
    Empty,
    /// The triangles from `first`, `count` of them.
    Leaf { first: usize, count: usize },
    /// The node at this place in the tree.
    Node(usize),
}

/// A node of the tree: [`WIDTH`] boxes and what is under each. The boxes are kept a
/// coordinate at a time, the same coordinate of every box side by side, so that a ray is
/// tried against all of them in one pass the processor can do at once.
struct Node {
    low: [[f32; WIDTH]; AXES],
    high: [[f32; WIDTH]; AXES],
    children: [Child; WIDTH],
}

impl Node {
    /// No boxes: one at infinity is entered by no ray.
    const EMPTY: Self = Self {
        low: [[f32::INFINITY; WIDTH]; AXES],
        high: [[f32::INFINITY; WIDTH]; AXES],
        children: [Child::Empty; WIDTH],
    };

    /// The box `bounds`, with `child` under it, as the node's box `slot`.
    fn put(&mut self, slot: usize, bounds: Bounds, child: Child) {
        let sides = self.low.iter_mut().zip(&mut self.high);
        for ((low, high), (min, max)) in
            sides.zip(bounds.min.get().into_iter().zip(bounds.max.get()))
        {
            if let (Some(low), Some(high)) = (low.get_mut(slot), high.get_mut(slot)) {
                *low = min;
                *high = max;
            }
        }
        if let Some(under) = self.children.get_mut(slot) {
            *under = child;
        }
    }

    /// The node with each box wider by `half` each way; a box of none stays one.
    fn widened(&self, half: Vec3) -> Self {
        let mut wide = Self {
            low: self.low,
            high: self.high,
            children: self.children,
        };
        for ((low, high), half) in wide.low.iter_mut().zip(&mut wide.high).zip(half.get()) {
            for (low, high) in low.iter_mut().zip(high) {
                *low -= half;
                *high += half;
            }
        }
        wide
    }

    /// How far along the ray from `origin`, `inverse` one over its direction, each box is
    /// entered; infinity for one the ray misses or enters past `far`.
    #[inline(always)]
    fn entered(&self, origin: Vec3, inverse: Vec3, far: f32) -> [f32; WIDTH] {
        let mut near = [0.0_f32; WIDTH];
        let mut end = [far; WIDTH];
        let axes = self
            .low
            .iter()
            .zip(&self.high)
            .zip(origin.get().into_iter().zip(inverse.get()));
        for ((low, high), (o, i)) in axes {
            if i.is_infinite() {
                // A ray along this axis crosses a box only from between its two sides.
                for (near, (low, high)) in near.iter_mut().zip(low.iter().zip(high)) {
                    if o < *low || o > *high {
                        *near = f32::INFINITY;
                    }
                }
                continue;
            }
            // The side the ray comes to first, then the one it leaves by.
            let (first, last) = if i < 0.0 { (high, low) } else { (low, high) };
            for ((near, end), (first, last)) in
                near.iter_mut().zip(&mut end).zip(first.iter().zip(last))
            {
                *near = near.max((first - o) * i);
                *end = end.min((last - o) * i);
            }
        }
        for (near, end) in near.iter_mut().zip(end) {
            *near = if *near <= end { *near } else { f32::INFINITY };
        }
        near
    }
}

/// Triangles yet to be put in the tree, each with its middle, and the box that holds them.
struct Group {
    bounds: Bounds,
    pending: Vec<(Vec3, Triangle)>,
}

impl Group {
    fn of(pending: Vec<(Vec3, Triangle)>) -> Self {
        let bounds = pending.iter().fold(Bounds::EMPTY, |bounds, (_, triangle)| {
            bounds.with_triangle(triangle)
        });
        Self { bounds, pending }
    }

    /// The group in two, parted where the halves' boxes, each weighed by its triangles, have
    /// the least surface: a ray meets a box about as often as it has surface. The group
    /// itself when it is no more than a leaf holds, or no cut parts it.
    fn parted(self) -> Result<[Self; 2], Self> {
        if self.pending.len() <= LEAF_TRIANGLES {
            return Err(self);
        }
        let middles = self
            .pending
            .iter()
            .fold(Bounds::EMPTY, |bounds, (middle, _)| bounds.with(*middle));
        let Some((axis, at_coordinate)) = middles.best_split(&self.pending) else {
            return Err(self);
        };
        let coordinate = |middle: &Vec3| middle[axis];
        let (lower, mut upper): (Vec<_>, Vec<_>) = self
            .pending
            .into_iter()
            .partition(|(middle, _)| coordinate(middle) < at_coordinate);
        // Middles a rounding apart can all fall on one side of a cut between them: parting
        // them again would never end, so they stay together.
        if lower.is_empty() || upper.is_empty() {
            upper.extend(lower);
            return Err(Self {
                bounds: self.bounds,
                pending: upper,
            });
        }
        Ok([Self::of(lower), Self::of(upper)])
    }
}

/// Triangles and the tree of boxes over them.
#[derive(Default)]
struct Tree {
    triangles: Vec<Triangle>,
    nodes: Vec<Node>,
}

/// The triangles that cast shadow, in a tree; and those of them that are sky, in another, so
/// that what a ray toward a sun meets is asked of the sky first.
pub(crate) struct Rays {
    tree: Tree,
    sky: Tree,
    casters: Vec<Caster>,
}

/// A triangle to be put in the tree.
pub(crate) struct Corners {
    pub(crate) points: [Vec3; 3],
    pub(crate) caster: Caster,
}

impl Rays {
    /// The tree over `corners`' triangles.
    pub(crate) fn new(corners: Vec<Corners>) -> Self {
        let mut casters = Vec::with_capacity(corners.len());
        let mut pending: Vec<(Vec3, Triangle)> = Vec::with_capacity(corners.len());
        let mut sky: Vec<(Vec3, Triangle)> = Vec::new();
        for (index, corner) in corners.into_iter().enumerate() {
            let [v0, v1, v2] = corner.points;
            let (e1, e2) = ((v0 - v1), (v2 - v0));
            let middle = ((v0 + v1) + v2) * (1.0 / CORNERS);
            let triangle = || Triangle {
                v0,
                e1,
                e2,
                normal: fused_cross(e2, e1),
                caster: index,
            };
            if corner.caster.surface == Surface::Sky {
                sky.push((middle, triangle()));
            }
            pending.push((middle, triangle()));
            casters.push(corner.caster);
        }
        let mut rays = Self {
            tree: Tree::default(),
            sky: Tree::default(),
            casters,
        };
        if !pending.is_empty() {
            rays.tree.build(pending);
        }
        if !sky.is_empty() {
            rays.sky.build(sky);
        }
        rays
    }

    /// Whether a ray along the unit `dir` from some point of `bounds` may reach sky within
    /// `far`; when not, [`Rays::sees_sky`] finds none for any of them.
    pub(crate) fn may_see_sky(&self, bounds: Aabb, dir: Vec3, far: f32, stack: &mut Stack) -> bool {
        self.sky.is_swept_into(bounds, dir, far, stack)
    }

    /// Whether `caster` stops the ray `asker` sent, hit at `point`; what the ray passes
    /// through instead is added to `passed` (`Embree_FilterFuncN`, LIGHT-11.4 to LIGHT-11.7).
    fn stops(
        caster: &Caster,
        asker: &Asker,
        texels: &dyn Texels,
        (point, dir, normal): (Vec3, Vec3, Vec3),
        passed: &mut Passed,
    ) -> bool {
        // `PerRay_FilterFuncN`: a ray not on the default channel asks every triangle.
        if asker.shadow_mask != CHANNEL_DEFAULT && caster.channels & asker.shadow_mask == 0 {
            return false;
        }
        if caster.surface != Surface::Filtered {
            return true;
        }
        if caster.channels & asker.shadow_mask == 0 {
            return false;
        }
        let from_world = asker.model == Some(ModelId(0));
        if caster.world_only && !from_world {
            return false;
        }
        if caster.self_only && asker.model != Some(caster.model) {
            return false;
        }
        if let Some(style) = caster.switch_style
            && (asker.model.is_none() || asker.switch_style != style)
        {
            passed.dynamic_style = style;
            return false;
        }
        if caster.fence || caster.glass {
            let [r, g, b, a] = texels.sample(caster.face, point);
            if caster.glass {
                let alpha = if a < OPAQUE {
                    f32::from(a) / f32::from(OPAQUE)
                } else {
                    caster.alpha
                };
                // Only the side the ray leaves the glass by gives its colour.
                if dir.dot(normal) < 0.0 {
                    let colour = [r, g, b].map(|c| f32::from(c) / f32::from(OPAQUE));
                    passed.glass = Some((Vec3::from(colour), alpha.clamp(0.0, 1.0)));
                }
                return false;
            }
            if a < OPAQUE {
                return false;
            }
        }
        true
    }

    /// Whether anything stops the ray from `origin` along the unit `dir` within `far`; when
    /// nothing does, what it passed through (`rtcOccluded1`, LIGHT-11.3).
    pub(crate) fn occluded(
        &self,
        ray: (Vec3, Vec3, f32),
        asker: &Asker,
        texels: &dyn Texels,
        stack: &mut Stack,
    ) -> Option<Passed> {
        self.occluded_after(ray, asker, texels, stack, &mut LastBlocker::default())
    }

    /// [`Rays::occluded`] for one of many rays of one asker that run near each other, as
    /// those from a light to a face's samples: `last` is what stopped the ray before, which
    /// is tried first, since what stops one ray mostly stops the next (LIGHT-11.11). A ray
    /// the tree's boxes would lose at a triangle's very edge is stopped by it this way.
    pub(crate) fn occluded_after(
        &self,
        (origin, dir, far): (Vec3, Vec3, f32),
        asker: &Asker,
        texels: &dyn Texels,
        stack: &mut Stack,
        last: &mut LastBlocker,
    ) -> Option<Passed> {
        if dir.get().iter().any(|c| c.abs() < NEARLY_IN_PLANE) {
            let struck = self.along_axis_plane((origin, dir, far), asker, texels, stack);
            return struck.hit.is_none().then_some(struck.passed);
        }
        if let Some(triangle) = &last.0
            && let Some(t) = triangle.hit(origin, dir, far)
            && let Some(caster) = self.casters.get(triangle.caster)
            && Self::stops(
                caster,
                asker,
                texels,
                ((origin + (dir * t)), dir, triangle.normal),
                &mut Passed::default(),
            )
        {
            return None;
        }
        let mut passed = Passed::default();
        let mut blocked = false;
        self.tree.walk((origin, dir), far, stack, |triangle, t| {
            let Some(caster) = self.casters.get(triangle.caster) else {
                return Some(far);
            };
            let point = origin + (dir * t);
            if Self::stops(
                caster,
                asker,
                texels,
                (point, dir, triangle.normal),
                &mut passed,
            ) {
                blocked = true;
                last.0 = Some(*triangle);
                None
            } else {
                Some(far)
            }
        });
        (!blocked).then_some(passed)
    }

    /// What the ray from `origin` along the unit `dir` reaches first within `far`, and what
    /// it passed through before that (`rtcIntersect1`, LIGHT-11.3).
    pub(crate) fn struck(
        &self,
        (origin, dir, far): (Vec3, Vec3, f32),
        asker: &Asker,
        texels: &dyn Texels,
        stack: &mut Stack,
    ) -> Struck {
        if dir.get().iter().any(|c| c.abs() < NEARLY_IN_PLANE) {
            return self.along_axis_plane((origin, dir, far), asker, texels, stack);
        }
        let mut hit: Option<(Surface, f32)> = None;
        let mut face = None;
        // What each triangle that did not stop the ray would add, with how far along it is:
        // only those before the hit count.
        let mut through: Vec<(f32, Passed)> = Vec::new();
        self.tree.walk((origin, dir), far, stack, |triangle, t| {
            let nearest = hit.map_or(far, |(_, at)| at);
            let Some(caster) = self.casters.get(triangle.caster) else {
                return Some(nearest);
            };
            let point = origin + (dir * t);
            let mut passed = Passed::default();
            if Self::stops(
                caster,
                asker,
                texels,
                (point, dir, triangle.normal),
                &mut passed,
            ) {
                hit = Some((caster.surface, t));
                face = Some(caster.face);
                Some(t)
            } else {
                through.push((t, passed));
                Some(nearest)
            }
        });
        Struck {
            hit,
            face,
            passed: passed_before(through, hit.map_or(far, |(_, at)| at)),
        }
    }

    /// Whether the ray from `origin` along the unit `dir` reaches sky before anything else
    /// stops it, within `far`: what it passed through on the way and the sky's face it
    /// reached (LIGHT-11.3). The sky
    /// is asked first, since most rays reach none: only one that does is asked of the rest.
    pub(crate) fn sees_sky(
        &self,
        (origin, dir, far): (Vec3, Vec3, f32),
        asker: &Asker,
        texels: &dyn Texels,
        stack: &mut Stack,
    ) -> Option<(Passed, usize)> {
        if self.sky.nodes.is_empty() {
            return None;
        }
        // A ray along a plane of the grid, or one that sky may not stop, is asked whole.
        if asker.shadow_mask != CHANNEL_DEFAULT
            || dir.get().iter().any(|c| c.abs() < NEARLY_IN_PLANE)
        {
            let struck = self.struck((origin, dir, far), asker, texels, stack);
            return match (struck.hit, struck.face) {
                (Some((Surface::Sky, _)), Some(face)) => Some((struck.passed, face)),
                _ => None,
            };
        }
        let mut nearest: Option<(f32, usize)> = None;
        self.sky.walk((origin, dir), far, stack, |triangle, t| {
            let face = self
                .casters
                .get(triangle.caster)
                .map_or(0, |caster| caster.face);
            nearest = Some((t, face));
            Some(t)
        });
        let (to_sky, sky_face) = nearest?;
        let mut passed = Passed::default();
        let mut blocked = false;
        self.tree.walk((origin, dir), to_sky, stack, |triangle, t| {
            let Some(caster) = self.casters.get(triangle.caster) else {
                return Some(to_sky);
            };
            if caster.surface == Surface::Sky {
                return Some(to_sky);
            }
            let point = origin + (dir * t);
            if Self::stops(
                caster,
                asker,
                texels,
                (point, dir, triangle.normal),
                &mut passed,
            ) {
                blocked = true;
                None
            } else {
                Some(to_sky)
            }
        });
        (!blocked).then_some((passed, sky_face))
    }

    /// What a ray with no movement along one axis or two reaches first (LIGHT-11.9). Such a
    /// ray lies in a plane of the grid maps are built on, and so runs along the edges of
    /// triangles that end on that plane. Embree's boxes lose it where the box of a leaf
    /// ends on the plane, its slab test multiplying a distance of 0 by an infinite
    /// reciprocal, so which of those triangles stop it is its tree's; here one does only
    /// where another across the plane from it is hit at the same distance: the ray is
    /// stopped by a surface it crosses, and passes the edge of one it only touches.
    fn along_axis_plane(
        &self,
        (origin, dir, far): (Vec3, Vec3, f32),
        asker: &Asker,
        texels: &dyn Texels,
        stack: &mut Stack,
    ) -> Struck {
        struct Met {
            t: f32,
            surface: Surface,
            face: usize,
            /// For each axis the ray does not move along, the side of the ray's plane the
            /// triangle lies wholly on; none where it spans the plane.
            sides: [Option<Side>; AXES],
        }
        let mut stopping: Vec<Met> = Vec::new();
        let mut through: Vec<(f32, Passed)> = Vec::new();
        self.tree.walk((origin, dir), far, stack, |triangle, t| {
            let Some(caster) = self.casters.get(triangle.caster) else {
                return Some(far);
            };
            let point = origin + (dir * t);
            let mut passed = Passed::default();
            if Self::stops(
                caster,
                asker,
                texels,
                (point, dir, triangle.normal),
                &mut passed,
            ) {
                stopping.push(Met {
                    t,
                    surface: caster.surface,
                    face: caster.face,
                    sides: triangle.sides_of(origin, dir),
                });
            } else {
                through.push((t, passed));
            }
            Some(far)
        });
        let crossed = |met: &Met| {
            met.sides.iter().enumerate().all(|(axis, side)| match side {
                None | Some(Side::Ahead) => true,
                Some(Side::Behind) => false,
                Some(side @ (Side::Low | Side::High)) => stopping.iter().any(|other| {
                    (other.t - met.t).abs() <= SAME_DISTANCE
                        && other
                            .sides
                            .get(axis)
                            .is_some_and(|across| *across != Some(*side))
                }),
            })
        };
        let hit = stopping
            .iter()
            .filter(|met| crossed(met))
            .min_by(|a, b| a.t.total_cmp(&b.t));
        let face = hit.map(|met| met.face);
        let hit = hit.map(|met| (met.surface, met.t));
        Struck {
            hit,
            face,
            passed: passed_before(through, hit.map_or(far, |(_, at)| at)),
        }
    }
}

impl Tree {
    /// The node over `pending`, and those under it, after the nodes there are; its triangles
    /// go after those there are, in the order of the leaves. The triangles are parted, the
    /// part with the largest box first, until the node has its [`WIDTH`] boxes or no part can
    /// be parted further; a part larger than a leaf then gets a node of its own.
    fn build(&mut self, pending: Vec<(Vec3, Triangle)>) {
        let at = self.nodes.len();
        self.nodes.push(Node::EMPTY);
        let mut open = vec![Group::of(pending)];
        let mut leaves: Vec<Group> = Vec::new();
        while open.len().saturating_add(leaves.len()) < WIDTH {
            let largest = open
                .iter()
                .enumerate()
                .max_by(|a, b| {
                    let (a, b) = (a.1.bounds.half_surface(), b.1.bounds.half_surface());
                    a.total_cmp(&b)
                })
                .map(|(index, _)| index);
            let Some(largest) = largest else {
                break;
            };
            match open.swap_remove(largest).parted() {
                Ok(halves) => open.extend(halves),
                Err(whole) => leaves.push(whole),
            }
        }
        let mut node = Node::EMPTY;
        for (slot, group) in leaves
            .into_iter()
            .map(Err)
            .chain(open.into_iter().map(Ok))
            .enumerate()
        {
            let (bounds, child) = match group {
                Ok(group) if group.pending.len() > LEAF_TRIANGLES => {
                    let under = self.nodes.len();
                    self.build(group.pending);
                    (group.bounds, Child::Node(under))
                }
                Ok(group) | Err(group) => {
                    let first = self.triangles.len();
                    let count = group.pending.len();
                    self.triangles
                        .extend(group.pending.into_iter().map(|(_, triangle)| triangle));
                    (group.bounds, Child::Leaf { first, count })
                }
            };
            node.put(slot, bounds, child);
        }
        if let Some(slot) = self.nodes.get_mut(at) {
            *slot = node;
        }
    }

    /// The triangles the ray from `origin` along `dir` hits before `far`, nearest box first
    /// where it can tell, each given to `visit` with how far along; `visit` gives the new
    /// `far`, and stops the walk with none.
    fn walk(
        &self,
        (origin, dir): (Vec3, Vec3),
        mut far: f32,
        stack: &mut Stack,
        mut visit: impl FnMut(&Triangle, f32) -> Option<f32>,
    ) {
        let inverse = dir.map(|c| 1.0 / c);
        stack.clear();
        if !self.nodes.is_empty() {
            stack.push((Child::Node(0), 0.0));
        }
        while let Some((child, entry)) = stack.pop() {
            // A hit since the box was put by may be nearer than the box.
            if entry > far {
                continue;
            }
            match child {
                Child::Empty => {}
                Child::Node(at) => {
                    let Some(node) = self.nodes.get(at) else {
                        continue;
                    };
                    // The nearest of the boxes first: what stops the ray is likelier there,
                    // and a nearer hit lets the farther boxes be passed over.
                    let mut nearest = (f32::INFINITY, stack.len());
                    for (under, entry) in
                        node.children.iter().zip(node.entered(origin, inverse, far))
                    {
                        if entry.is_finite() {
                            if entry < nearest.0 {
                                nearest = (entry, stack.len());
                            }
                            stack.push((*under, entry));
                        }
                    }
                    if let Some(top) = stack.len().checked_sub(1)
                        && nearest.1 < top
                    {
                        stack.swap(nearest.1, top);
                    }
                }
                Child::Leaf { first, count } => {
                    let triangles = self
                        .triangles
                        .get(first..first.saturating_add(count))
                        .unwrap_or_default();
                    for triangle in triangles {
                        if let Some(t) = triangle.hit(origin, dir, far) {
                            match visit(triangle, t) {
                                Some(nearer) => far = nearer,
                                None => return,
                            }
                        }
                    }
                }
            }
        }
    }

    /// Whether a leaf's box is met by the box `bounds` moved along `dir` as far as `far`:
    /// when none is, no ray along `dir` from a point of `bounds` meets a triangle of the
    /// tree. The box of the samples is taken as a point at its middle, and each of the
    /// tree's boxes as wider by half of it.
    fn is_swept_into(&self, bounds: Aabb, dir: Vec3, far: f32, stack: &mut Stack) -> bool {
        let middle = (bounds.mins + bounds.maxs) * HALF;
        let half = (bounds.maxs - middle).map(|c| c + SWEPT_MARGIN);
        let inverse = dir.map(|c| 1.0 / c);
        stack.clear();
        if !self.nodes.is_empty() {
            stack.push((Child::Node(0), 0.0));
        }
        while let Some((child, _)) = stack.pop() {
            let Child::Node(at) = child else {
                continue;
            };
            let Some(node) = self.nodes.get(at) else {
                continue;
            };
            for (under, entry) in node
                .children
                .iter()
                .zip(node.widened(half).entered(middle, inverse, far))
            {
                if !entry.is_finite() {
                    continue;
                }
                match under {
                    Child::Leaf { .. } => return true,
                    Child::Node(_) => stack.push((*under, entry)),
                    Child::Empty => {}
                }
            }
        }
        false
    }
}

/// How much wider than a face's samples the space swept toward a sun is taken, so that sky a
/// ray only touches is within it.
const SWEPT_MARGIN: f32 = 0.05;

/// What the triangles that did not stop a ray add to it, of those no farther than `nearest`,
/// the farther over the nearer.
fn passed_before(mut through: Vec<(f32, Passed)>, nearest: f32) -> Passed {
    through.retain(|(t, _)| *t <= nearest);
    through.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut passed = Passed::default();
    for (_, one) in through {
        if one.dynamic_style != 0 {
            passed.dynamic_style = one.dynamic_style;
        }
        if one.glass.is_some() {
            passed.glass = one.glass;
        }
    }
    passed
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::extended::math::normalize;

    struct NoTexels;

    impl Texels for NoTexels {
        fn sample(&self, _face: usize, _point: Vec3) -> Texel {
            [0; 4]
        }
    }

    struct Grey;

    impl Texels for Grey {
        fn sample(&self, _face: usize, _point: Vec3) -> Texel {
            [255, 0, 0, 255]
        }
    }

    const fn caster(surface: Surface) -> Caster {
        Caster {
            model: ModelId(0),
            face: 0,
            surface,
            world_only: false,
            self_only: false,
            switch_style: None,
            channels: CHANNEL_DEFAULT,
            alpha: 1.0,
            fence: false,
            glass: false,
        }
    }

    /// A square of side 8 at height `z`, as two triangles.
    fn square(z: f32, caster: Caster) -> Vec<Corners> {
        let corner = |x: f32, y: f32| [x, y, z];
        vec![
            Corners {
                points: [
                    Vec3::from(corner(0.0, 0.0)),
                    Vec3::from(corner(8.0, 0.0)),
                    Vec3::from(corner(8.0, 8.0)),
                ],
                caster,
            },
            Corners {
                points: [
                    Vec3::from(corner(0.0, 0.0)),
                    Vec3::from(corner(8.0, 8.0)),
                    Vec3::from(corner(0.0, 8.0)),
                ],
                caster,
            },
        ]
    }

    const UP: Vec3 = Vec3::new(0.0, 0.0, 1.0);
    const WORLD: Asker = Asker {
        model: Some(ModelId(0)),
        switch_style: 0,
        shadow_mask: CHANNEL_DEFAULT,
    };

    fn clear(rays: &Rays, from: Vec3, far: f32, asker: &Asker, texels: &dyn Texels) -> bool {
        rays.occluded((from, UP, far), asker, texels, &mut Vec::new())
            .is_some()
    }

    // spec LIGHT-11.3: triangles whose middles are a rounding apart, which no cut parts, are
    // kept together, and still stop a ray.
    #[test]
    fn triangles_a_rounding_apart_are_one_leaf() {
        let low = 1000.0_f32;
        let high = low.next_up();
        let triangle = |z: f32| Corners {
            points: [
                Vec3::new(0.0, 0.0, z),
                Vec3::new(8.0, 0.0, z),
                Vec3::new(8.0, 8.0, z),
            ],
            caster: caster(Surface::Solid),
        };
        let rays = Rays::new([low, low, low, high, high, high].map(triangle).into());
        assert!(!clear(
            &rays,
            Vec3::new(6.0, 2.0, 0.0),
            2000.0,
            &WORLD,
            &NoTexels
        ));
        assert!(clear(
            &rays,
            Vec3::new(6.0, 2.0, 0.0),
            900.0,
            &WORLD,
            &NoTexels
        ));
    }

    // spec LIGHT-11.11: what stopped the last ray is tried first and stops the next ray it
    // is in the way of; a ray it is not in the way of is asked of the tree as any other.
    #[test]
    fn the_last_blocker_is_tried_first() {
        let rays = Rays::new(square(10.0, caster(Surface::Solid)));
        // A ray in no plane of the grid, which is asked of the tree (LIGHT-11.9).
        let slant = normalize(Vec3::new(0.01, 0.02, 1.0));
        let mut stack = Vec::new();
        let mut ask = |from: Vec3, last: &mut LastBlocker| {
            rays.occluded_after((from, slant, 20.0), &WORLD, &NoTexels, &mut stack, last)
                .is_some()
        };
        let mut last = LastBlocker::default();
        assert!(
            ask(Vec3::new(20.0, 4.0, 0.0), &mut last),
            "nothing in the way"
        );
        assert!(last.0.is_none());
        assert!(!ask(Vec3::new(6.0, 2.0, 0.0), &mut last));
        assert!(last.0.is_some(), "the triangle that stopped it is kept");
        assert!(
            !ask(Vec3::new(7.0, 1.0, 0.0), &mut last),
            "stopped by the same triangle"
        );
        // The square's other triangle, and a ray past both: the kept one is not in the way.
        assert!(!ask(Vec3::new(2.0, 6.0, 0.0), &mut last));
        assert!(ask(Vec3::new(20.0, 4.0, 0.0), &mut last));
        // The same answers with nothing kept.
        for (from, clear) in [
            (Vec3::new(6.0, 2.0, 0.0), false),
            (Vec3::new(2.0, 6.0, 0.0), false),
            (Vec3::new(20.0, 4.0, 0.0), true),
        ] {
            assert_eq!(ask(from, &mut LastBlocker::default()), clear);
        }
    }

    // spec LIGHT-11.3: a solid triangle between a sample and a light stops the light; one
    // past the light, or beside the ray, does not.
    #[test]
    fn a_solid_triangle_stops_a_ray_that_reaches_it() {
        let rays = Rays::new(square(10.0, caster(Surface::Solid)));
        assert!(!clear(
            &rays,
            Vec3::new(4.0, 4.0, 0.0),
            20.0,
            &WORLD,
            &NoTexels
        ));
        assert!(clear(
            &rays,
            Vec3::new(4.0, 4.0, 0.0),
            9.0,
            &WORLD,
            &NoTexels
        ));
        assert!(clear(
            &rays,
            Vec3::new(20.0, 4.0, 0.0),
            20.0,
            &WORLD,
            &NoTexels
        ));
        assert!(
            clear(&rays, Vec3::new(4.0, 4.0, 20.0), 20.0, &WORLD, &NoTexels),
            "a ray starting past it"
        );
        let down = rays.occluded(
            (Vec3::new(4.0, 4.0, 20.0), Vec3::new(0.0, 0.0, -1.0), 20.0),
            &WORLD,
            &NoTexels,
            &mut Vec::new(),
        );
        assert!(down.is_none(), "either side of a triangle stops a ray");
    }

    // spec LIGHT-11.9: a ray that slants through a triangle's edge hits it; one that lies in
    // a plane of the grid is stopped by a surface it crosses, and passes the edge of one that
    // ends on the plane.
    #[test]
    fn a_ray_in_a_grid_plane_passes_an_edge_and_is_stopped_by_a_surface() {
        let slant = normalize(Vec3::new(1.0, 0.0, 10.0));
        let rays = Rays::new(square(10.0, caster(Surface::Solid)));
        let through_edge = rays.occluded(
            (Vec3::new(-1.0, 4.0, 0.0), slant, 40.0),
            &WORLD,
            &NoTexels,
            &mut Vec::new(),
        );
        assert!(through_edge.is_none(), "a slanting ray through the edge");
        assert!(
            clear(&rays, Vec3::new(0.0, 4.0, 0.0), 20.0, &WORLD, &NoTexels),
            "a ray straight up the plane the square ends on only touches it"
        );
        assert!(clear(
            &rays,
            Vec3::new(8.0, 8.0, 0.0),
            20.0,
            &WORLD,
            &NoTexels
        ));
        assert!(
            !clear(&rays, Vec3::new(4.0, 4.0, 0.0), 20.0, &WORLD, &NoTexels),
            "the seam of its two triangles is within it"
        );
        // A second square across the plane: the ray crosses a surface.
        let mut both = square(10.0, caster(Surface::Solid));
        let mut beyond = square(10.0, caster(Surface::Solid));
        for corner in &mut beyond {
            for point in &mut corner.points {
                point[Axis::X] -= 8.0;
            }
        }
        both.extend(beyond);
        let rays = Rays::new(both);
        assert!(!clear(
            &rays,
            Vec3::new(0.0, 4.0, 0.0),
            20.0,
            &WORLD,
            &NoTexels
        ));
        let struck = rays.struck(
            (Vec3::new(0.0, 4.0, 0.0), UP, 20.0),
            &WORLD,
            &NoTexels,
            &mut Vec::new(),
        );
        assert_eq!(struck.hit, Some((Surface::Solid, 10.0)));
        let along = rays.occluded(
            (Vec3::new(-12.0, 4.0, 10.0), Vec3::new(1.0, 0.0, 0.0), 40.0),
            &WORLD,
            &NoTexels,
            &mut Vec::new(),
        );
        assert!(along.is_some(), "a ray in the triangles' plane misses them");
        // A ray that barely moves across the plane is stopped by what it moves toward only.
        let toward = rays_of_one_square().occluded(
            (
                Vec3::new(0.0, 4.0, 0.0),
                normalize(Vec3::new(1e-8, 0.0, 1.0)),
                20.0,
            ),
            &WORLD,
            &NoTexels,
            &mut Vec::new(),
        );
        assert!(toward.is_none());
        let away = rays_of_one_square().occluded(
            (
                Vec3::new(0.0, 4.0, 0.0),
                normalize(Vec3::new(-1e-8, 0.0, 1.0)),
                20.0,
            ),
            &WORLD,
            &NoTexels,
            &mut Vec::new(),
        );
        assert!(away.is_some());
    }

    fn rays_of_one_square() -> Rays {
        Rays::new(square(10.0, caster(Surface::Solid)))
    }

    // spec LIGHT-11.3: a face none of whose rays toward a sun can reach sky is told so without
    // a ray asked: sky above any part of it, or just beside it, may be reached; sky off to
    // the side, behind it or past the rays' reach may not
    #[test]
    fn a_face_with_no_sky_toward_the_sun_is_known() {
        let rays = Rays::new(square(100.0, caster(Surface::Sky)));
        let mut stack = Vec::new();
        let mut may = |mins: Vec3, maxs: Vec3, dir: Vec3, far: f32| {
            let bounds = Aabb::at(mins).with(maxs);
            rays.may_see_sky(bounds, normalize(dir), far, &mut stack)
        };
        assert!(may(
            Vec3::new(2.0, 2.0, 0.0),
            Vec3::new(6.0, 6.0, 1.0),
            UP,
            200.0
        ));
        // Only a corner of the face is under the sky.
        assert!(may(
            Vec3::new(-20.0, -20.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            UP,
            200.0
        ));
        // Beside the sky by less than the margin: a ray may touch its edge.
        assert!(may(
            Vec3::new(8.01, 0.0, 0.0),
            Vec3::new(12.0, 8.0, 0.0),
            UP,
            200.0
        ));
        assert!(!may(
            Vec3::new(9.0, 0.0, 0.0),
            Vec3::new(12.0, 8.0, 0.0),
            UP,
            200.0
        ));
        // Toward the sky aslant, and aslant past it.
        assert!(may(
            Vec3::new(-104.0, 0.0, 0.0),
            Vec3::new(-100.0, 8.0, 0.0),
            Vec3::new(1.0, 0.0, 1.0),
            200.0
        ));
        assert!(!may(
            Vec3::new(-104.0, 0.0, 0.0),
            Vec3::new(-100.0, 8.0, 0.0),
            Vec3::new(-1.0, 0.0, 1.0),
            200.0
        ));
        // Away from it, and too far below it.
        assert!(!may(
            Vec3::new(2.0, 2.0, 0.0),
            Vec3::new(6.0, 6.0, 1.0),
            Vec3::new(0.0, 0.0, -1.0),
            200.0
        ));
        assert!(!may(
            Vec3::new(2.0, 2.0, 0.0),
            Vec3::new(6.0, 6.0, 1.0),
            UP,
            50.0
        ));
        // Every ray sees_sky answers with sky is one the face was told it may have.
        for x in -4_i8..12 {
            let from = [f32::from(x) + 0.5, 4.0, 0.0];
            let slant = normalize(Vec3::new(0.01, 0.02, 1.0));
            let seen = rays
                .sees_sky(
                    (Vec3::from(from), slant, 200.0),
                    &WORLD,
                    &NoTexels,
                    &mut stack,
                )
                .is_some();
            let bounds = Aabb::at(Vec3::from(from));
            assert!(
                !seen || rays.may_see_sky(bounds, slant, 200.0, &mut stack),
                "{x}"
            );
        }
        // With no sky at all there is none to reach.
        let none = Rays::new(square(100.0, caster(Surface::Solid)));
        assert!(!none.may_see_sky(Aabb::at(Vec3::new(4.0, 4.0, 0.0)), UP, 200.0, &mut stack));
    }

    // spec LIGHT-11.3: the first thing a ray reaches is the nearest that stops it, sky or
    // solid.
    #[test]
    fn the_nearest_triangle_is_what_a_ray_reaches() {
        let mut corners = square(30.0, caster(Surface::Sky));
        corners.extend(square(10.0, caster(Surface::Solid)));
        for z in 0..40_u8 {
            let mut far = square(100.0 + f32::from(z), caster(Surface::Sky));
            for corner in &mut far {
                for point in &mut corner.points {
                    point[Axis::X] += 100.0;
                }
            }
            corners.extend(far);
        }
        let rays = Rays::new(corners);
        let from_below = rays.struck(
            (Vec3::new(4.0, 4.0, 0.0), UP, 1000.0),
            &WORLD,
            &NoTexels,
            &mut Vec::new(),
        );
        assert_eq!(from_below.hit, Some((Surface::Solid, 10.0)));
        let between = rays.struck(
            (Vec3::new(4.0, 4.0, 20.0), UP, 1000.0),
            &WORLD,
            &NoTexels,
            &mut Vec::new(),
        );
        assert_eq!(between.hit, Some((Surface::Sky, 10.0)));
        let aside = rays.struck(
            (Vec3::new(104.0, 4.0, 0.0), UP, 1000.0),
            &WORLD,
            &NoTexels,
            &mut Vec::new(),
        );
        assert_eq!(aside.hit, Some((Surface::Sky, 100.0)));
        let nothing = rays.struck(
            (Vec3::new(50.0, 4.0, 0.0), UP, 1000.0),
            &WORLD,
            &NoTexels,
            &mut Vec::new(),
        );
        assert_eq!(nothing.hit, None);
    }

    // spec LIGHT-11.4: a model that shadows only the world, or only itself, stops only the
    // rays of the world's samples, or of its own.
    #[test]
    fn world_only_and_self_only_shadows_stop_only_their_own_rays() {
        let other = Asker {
            model: Some(ModelId(2)),
            ..WORLD
        };
        let mut world_only = caster(Surface::Filtered);
        world_only.world_only = true;
        world_only.model = ModelId(1);
        let rays = Rays::new(square(10.0, world_only));
        assert!(!clear(
            &rays,
            Vec3::new(4.0, 4.0, 0.0),
            20.0,
            &WORLD,
            &NoTexels
        ));
        assert!(clear(
            &rays,
            Vec3::new(4.0, 4.0, 0.0),
            20.0,
            &other,
            &NoTexels
        ));
        assert!(clear(
            &rays,
            Vec3::new(4.0, 4.0, 0.0),
            20.0,
            &Asker::NOBODY,
            &NoTexels
        ));
        let mut self_only = caster(Surface::Filtered);
        self_only.self_only = true;
        self_only.model = ModelId(2);
        let rays = Rays::new(square(10.0, self_only));
        assert!(clear(
            &rays,
            Vec3::new(4.0, 4.0, 0.0),
            20.0,
            &WORLD,
            &NoTexels
        ));
        assert!(!clear(
            &rays,
            Vec3::new(4.0, 4.0, 0.0),
            20.0,
            &other,
            &NoTexels
        ));
    }

    // spec LIGHT-11.5: a switchable shadow does not stop a ray; the ray carries its style,
    // unless it starts on a model of that style.
    #[test]
    fn a_switchable_shadow_gives_the_ray_its_style() {
        let mut switchable = caster(Surface::Filtered);
        switchable.switch_style = Some(33);
        switchable.model = ModelId(1);
        let rays = Rays::new(square(10.0, switchable));
        let through = rays.occluded(
            (Vec3::new(4.0, 4.0, 0.0), UP, 20.0),
            &WORLD,
            &NoTexels,
            &mut Vec::new(),
        );
        assert_eq!(through.map(|p| p.dynamic_style), Some(33));
        let own = Asker {
            model: Some(ModelId(1)),
            switch_style: 33,
            shadow_mask: CHANNEL_DEFAULT,
        };
        assert!(!clear(
            &rays,
            Vec3::new(4.0, 4.0, 0.0),
            20.0,
            &own,
            &NoTexels
        ));
        let struck = rays.struck(
            (Vec3::new(4.0, 4.0, 0.0), UP, 20.0),
            &WORLD,
            &NoTexels,
            &mut Vec::new(),
        );
        assert_eq!(struck.hit, None);
        assert_eq!(struck.passed.dynamic_style, 33);
    }

    // spec LIGHT-11.6: glass never stops a ray; it tints the ray that leaves it, by its
    // texel's colour and its alpha.
    // spec LIGHT-11.7: a fence stops a ray only at an opaque texel.
    #[test]
    fn glass_tints_and_a_fence_stops_at_opaque_texels() {
        let mut glass = caster(Surface::Filtered);
        glass.glass = true;
        glass.alpha = 0.5;
        // The normal of these triangles is down, so a ray going up enters by their back.
        let rays = Rays::new(square(10.0, glass));
        let up = rays.occluded(
            (Vec3::new(4.0, 4.0, 0.0), UP, 20.0),
            &WORLD,
            &Grey,
            &mut Vec::new(),
        );
        let down = rays.occluded(
            (Vec3::new(4.0, 4.0, 20.0), Vec3::new(0.0, 0.0, -1.0), 20.0),
            &WORLD,
            &Grey,
            &mut Vec::new(),
        );
        let tinted: Vec<Passed> = [up, down]
            .into_iter()
            .flatten()
            .filter(|p| p.glass.is_some())
            .collect();
        assert_eq!(tinted.len(), 1, "only the side the ray leaves by tints");
        let passed = tinted.first().copied().unwrap_or_default();
        assert_eq!(passed.glass, Some((Vec3::new(1.0, 0.0, 0.0), 0.5)));
        assert_eq!(
            passed.tinted(Vec3::new(100.0, 100.0, 100.0)),
            Vec3::new(100.0, 50.0, 50.0)
        );
        assert_eq!(
            Passed::default().tinted(Vec3::new(1.0, 2.0, 3.0)),
            Vec3::new(1.0, 2.0, 3.0)
        );

        let mut fence = caster(Surface::Filtered);
        fence.fence = true;
        let rays = Rays::new(square(10.0, fence));
        assert!(!clear(&rays, Vec3::new(4.0, 4.0, 0.0), 20.0, &WORLD, &Grey));
        assert!(
            clear(&rays, Vec3::new(4.0, 4.0, 0.0), 20.0, &WORLD, &NoTexels),
            "a missing texture is see-through"
        );
    }

    // spec LIGHT-11.8: a ray stopped only on channels its light is not on passes.
    #[test]
    fn a_ray_passes_triangles_on_other_channels() {
        let mut second = caster(Surface::Solid);
        second.channels = 2;
        let rays = Rays::new(square(10.0, second));
        let on_two = Asker {
            shadow_mask: 2,
            ..WORLD
        };
        let on_four = Asker {
            shadow_mask: 4,
            ..WORLD
        };
        assert!(!clear(
            &rays,
            Vec3::new(4.0, 4.0, 0.0),
            20.0,
            &on_two,
            &NoTexels
        ));
        assert!(clear(
            &rays,
            Vec3::new(4.0, 4.0, 0.0),
            20.0,
            &on_four,
            &NoTexels
        ));
        assert!(
            !clear(&rays, Vec3::new(4.0, 4.0, 0.0), 20.0, &WORLD, &NoTexels),
            "a ray on the default channel asks only filtered triangles"
        );
        let mut filtered = caster(Surface::Filtered);
        filtered.channels = 2;
        let rays = Rays::new(square(10.0, filtered));
        assert!(clear(
            &rays,
            Vec3::new(4.0, 4.0, 0.0),
            20.0,
            &WORLD,
            &NoTexels
        ));
        assert!(!clear(
            &rays,
            Vec3::new(4.0, 4.0, 0.0),
            20.0,
            &on_two,
            &NoTexels
        ));
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997  Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: light/lightgrid.cc, LightGridBounds, MakeOctreeLump, LightGrid
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: common/lightgrid.cc, child_index, get_octant
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: common/bspxfile.cc, stream_write
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: common/bsputils.cc, Model_BoundsOfFaces
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: light/ltface.cc, round_to_int, used_styles, to_bspx_lightgrid_samples, to_lightgrids_sampleset_t

//! `-lightgrid` (LIGHT-21): the light at points spaced over the map, for lighting what moves,
//! stored as an octree in the `LIGHTGRID_OCTREE` or `LIGHTGRIDS` BSPX lump.

use qs_map_bsp::DebugPortals;
use qs_units::{Bounds, DBounds, DVec3};

use crate::extended::keys::{Dict, Value};
use crate::extended::options::LightgridFormat;
use crate::extended::scene::Map;
use crate::extended::shade::PointLight;
use crate::{AXES, Axis, Rgb, Vec3};

/// `lightgrid::FLAG_LEAF`: a child that is a leaf, its number in the low bits.
const FLAG_LEAF: u32 = 1 << 31;
/// `lightgrid::FLAG_OCCLUDED`: a child whose every point is in solid.
const FLAG_OCCLUDED: u32 = 1 << 30;
/// `MAX_DEPTH`: the deepest a node is split.
const MAX_DEPTH: u32 = 5;
/// `MIN_NODE_DIMENSION`: a block fewer points across than this on any axis is a leaf.
const MIN_NODE_DIMENSION: i32 = 4;
/// A block with fewer points in solid than this is a leaf.
const FEW_OCCLUDED: usize = 8;
/// The children of a node.
const OCTANTS: usize = 8;
/// The bits of an octant's number that say it is past the division on x, y and z.
const OCTANT_BITS: [usize; AXES] = [4, 2, 1];
/// The byte that marks a point in solid.
const OCCLUDED: u8 = 0xff;
/// The sides of a cube a `LIGHTGRIDS` sample holds.
const CUBE_SIDES: u32 = 6;

/// A block of the grid's points: its first point and how many it spans on each axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Block {
    mins: [i32; AXES],
    size: [i32; AXES],
}

/// A node of the octree: where it divides, and its eight children (`lightgrid_node_t`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Node {
    division: [i32; AXES],
    children: [u32; OCTANTS],
}

/// The octree of a grid: its nodes, its leaves and its root (`MakeOctreeLump`).
#[derive(Debug, Default)]
struct Octree {
    nodes: Vec<Node>,
    leaves: Vec<Block>,
    root: u32,
}

/// The light grid (`lightgrid_raw_data`): the points' spacing, the first point, how many
/// there are on each axis, the light at each (none in solid), and the most styles any has.
pub(crate) struct Grid {
    dist: Vec3,
    mins: Vec3,
    size: [i32; AXES],
    samples: Vec<Option<PointLight>>,
    styles: u8,
}

impl Grid {
    /// `LightGrid`'s points: from the least corner of the bounds, `dist` apart, as many on
    /// each axis as the bounds' size over `dist` rounded up; z, then y, then x (LIGHT-21.1).
    pub(crate) fn points(map: &Map<'_>, dicts: &[Dict], dist: Vec3) -> (Vec3, [i32; AXES]) {
        let bounds = Self::bounds(map, dicts);
        let (mins, maxs) = (bounds.mins(), bounds.maxs());
        let mut size = [0; AXES];
        for (((count, low), high), step) in size
            .iter_mut()
            .zip(mins.get())
            .zip(maxs.get())
            .zip(dist.get())
        {
            *count = WholeCount((high - low) / step).ceil();
        }
        (mins, size)
    }

    /// `LightGridBounds`: the box of the entities with a `_lightgrid_hint` that is not 0, when
    /// it has some size on every axis; else the box of the world's faces' corners.
    fn bounds(map: &Map<'_>, dicts: &[Dict]) -> Bounds {
        let mut mins = Vec3::splat(f32::INFINITY);
        let mut maxs = Vec3::splat(f32::NEG_INFINITY);
        let add = |point: Vec3, mins: &mut Vec3, maxs: &mut Vec3| {
            *mins = mins.min(point);
            *maxs = maxs.max(point);
        };
        for dict in dicts {
            if Value(dict.get(b"_lightgrid_hint")).atoi() != 0 {
                add(dict.vector(b"origin"), &mut mins, &mut maxs);
            }
        }
        let sized = Axis::ALL
            .into_iter()
            .all(|axis| maxs[axis] - mins[axis] > 0.0);
        if sized {
            return Bounds::new(mins, maxs);
        }
        let (mut mins, mut maxs) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        if let Some(world) = map.bsp.models.first() {
            let faces = map
                .bsp
                .faces
                .iter()
                .skip(world.firstface)
                .take(world.numfaces);
            for face in faces {
                for at in 0..face.numedges {
                    if let Some(&point) = map
                        .vertex_at(face, at)
                        .and_then(|vertex| map.bsp.vertexes.get(vertex))
                    {
                        add(Vec3::from(point), &mut mins, &mut maxs);
                    }
                }
            }
        }
        Bounds::new(mins, maxs)
    }

    /// The grid of `samples`, taken at the points [`Grid::points`] gives.
    pub(crate) fn new(
        dist: Vec3,
        (mins, size): (Vec3, [i32; AXES]),
        samples: Vec<Option<PointLight>>,
    ) -> Self {
        let most = samples
            .iter()
            .flatten()
            .map(|sample| sample.styles.len())
            .max()
            .unwrap_or(0);
        Self {
            dist,
            mins,
            size,
            samples,
            styles: u8::try_from(most).unwrap_or(u8::MAX),
        }
    }

    /// The number of the point at `x`, `y` and `z` (`get_grid_index`).
    fn index(&self, [x, y, z]: [i32; AXES]) -> Option<usize> {
        let [sx, sy, _] = self.size;
        let at = sx
            .checked_mul(sy)?
            .checked_mul(z)?
            .checked_add(sx.checked_mul(y)?)?
            .checked_add(x)?;
        usize::try_from(at).ok()
    }

    /// A point's place on an axis as a `float`.
    #[expect(
        clippy::cast_precision_loss,
        reason = "spec LIGHT-21.1: ericw-tools makes the place a float, qvec3f{x, y, z}"
    )]
    const fn float(n: usize) -> f32 {
        n as f32
    }

    /// Whether the point at `at` is in solid.
    fn occluded(&self, at: [i32; AXES]) -> bool {
        self.index(at)
            .and_then(|index| self.samples.get(index))
            .is_none_or(Option::is_none)
    }

    /// The points of `block` in order, z, then y, then x.
    fn block_points(block: Block) -> impl Iterator<Item = [i32; AXES]> {
        let [mx, my, mz] = block.mins;
        let [sx, sy, sz] = block.size;
        (mz..mz.saturating_add(sz)).flat_map(move |z| {
            (my..my.saturating_add(sy))
                .flat_map(move |y| (mx..mx.saturating_add(sx)).map(move |x| [x, y, z]))
        })
    }

    /// `MakeOctreeLump`'s `build_octree`: a block every point of which is in solid is
    /// `FLAG_OCCLUDED`; one under four points on an axis, at depth 5, or with fewer than 8
    /// points in solid is a leaf; any other a node, divided at its first point plus half its
    /// size, its eight children made first (LIGHT-21.3).
    fn build(&self, octree: &mut Octree, block: Block, depth: u32) -> u32 {
        let mut occluded = 0_usize;
        let mut open = 0_usize;
        for at in Self::block_points(block) {
            if self.occluded(at) {
                occluded = occluded.saturating_add(1);
            } else {
                open = open.saturating_add(1);
            }
        }
        if open == 0 {
            return FLAG_OCCLUDED;
        }
        let small = block.size.iter().any(|&n| n < MIN_NODE_DIMENSION);
        if small || depth == MAX_DEPTH || occluded < FEW_OCCLUDED {
            let number = u32::try_from(octree.leaves.len()).unwrap_or(u32::MAX);
            octree.leaves.push(block);
            return FLAG_LEAF | number;
        }
        let mut division = block.mins;
        for (at, size) in division.iter_mut().zip(block.size) {
            *at = at.saturating_add(size.checked_div(2).unwrap_or(0));
        }
        let mut children = [0; OCTANTS];
        for (octant, child) in children.iter_mut().enumerate() {
            let part = Self::octant(octant, block, division);
            *child = self.build(octree, part, depth.saturating_add(1));
        }
        let number = u32::try_from(octree.nodes.len()).unwrap_or(u32::MAX);
        octree.nodes.push(Node { division, children });
        number
    }

    /// `get_octant`: octant `octant` of `block` divided at `division`; bit 4 past it on x,
    /// 2 on y, 1 on z.
    fn octant(octant: usize, block: Block, division: [i32; AXES]) -> Block {
        let mut part = block;
        for (axis, bit) in OCTANT_BITS.into_iter().enumerate() {
            let (Some(min), Some(size), Some(&split), Some(&low), Some(&span)) = (
                part.mins.get_mut(axis),
                part.size.get_mut(axis),
                division.get(axis),
                block.mins.get(axis),
                block.size.get(axis),
            ) else {
                continue;
            };
            if octant & bit == 0 {
                *min = low;
                *size = split.saturating_sub(low);
            } else {
                *min = split;
                *size = low.saturating_add(span).saturating_sub(split);
            }
        }
        part
    }

    /// The octree of the grid, built from its whole block.
    fn octree(&self) -> Octree {
        let mut octree = Octree::default();
        let whole = Block {
            mins: [0; AXES],
            size: self.size,
        };
        octree.root = self.build(&mut octree, whole, 0);
        octree
    }

    /// `LightGrid`'s lump for `format` and, with `-debug_lightgrid_octree`, the octree's
    /// leaves drawn as boxes (LIGHT-21.3, LIGHT-21.4); none for a format of another number.
    pub(crate) fn lump(&self, format: LightgridFormat) -> Option<(&'static [u8], Vec<u8>, String)> {
        let octree = self.octree();
        let mut portals = DebugPortals::default();
        for leaf in &octree.leaves {
            let corner = |place: [i32; AXES]| {
                let mut point = [0.0; AXES];
                for (((c, low), step), n) in point
                    .iter_mut()
                    .zip(self.mins.get())
                    .zip(self.dist.get())
                    .zip(place)
                {
                    *c = f64::from(low + Self::int_float(n) * step);
                }
                point
            };
            let mut last = leaf.mins;
            for (c, size) in last.iter_mut().zip(leaf.size) {
                *c = c.saturating_add(size).saturating_sub(1);
            }
            portals.add_box(DBounds::new(
                DVec3::from_array(corner(leaf.mins)),
                DVec3::from_array(corner(last)),
            ));
        }
        let mut body = self.header(octree.root);
        body.extend_from_slice(&Self::count(octree.nodes.len()));
        for node in &octree.nodes {
            for at in node.division {
                body.extend_from_slice(&at.to_le_bytes());
            }
            for child in node.children {
                body.extend_from_slice(&child.to_le_bytes());
            }
        }
        body.extend_from_slice(&Self::count(octree.leaves.len()));
        let (name, lump): (&'static [u8], Vec<u8>) = match format {
            LightgridFormat::Octree => {
                for leaf in &octree.leaves {
                    Self::leaf_head(&mut body, *leaf);
                    for sample in self.leaf_samples(*leaf) {
                        Self::flat_sample(&mut body, sample);
                    }
                }
                (b"LIGHTGRID_OCTREE", body)
            }
            LightgridFormat::Lightgrids => {
                for leaf in &octree.leaves {
                    Self::leaf_head(&mut body, *leaf);
                    let most = self
                        .leaf_samples(*leaf)
                        .flatten()
                        .map(|sample| sample.styles.len())
                        .max()
                        .unwrap_or(0);
                    body.push(u8::try_from(most).unwrap_or(u8::MAX));
                    for sample in self.leaf_samples(*leaf) {
                        Self::cube_sample(&mut body, sample);
                    }
                }
                // `lightgrids_t`: each subgrid after its size; this light writes one.
                let mut lump = Self::count(body.len()).to_vec();
                lump.extend_from_slice(&body);
                (b"LIGHTGRIDS", lump)
            }
            LightgridFormat::Unwritten => return None,
        };
        Some((name, lump, portals.text()))
    }

    /// A grid place as a `float`.
    #[expect(
        clippy::cast_precision_loss,
        reason = "spec LIGHT-21.4: ericw-tools makes the place a float, qvec3f(grid_coord)"
    )]
    const fn int_float(n: i32) -> f32 {
        n as f32
    }

    /// `lightgrid_header_t`: the spacing, the size, the first point, the most styles and the
    /// root, little-endian.
    fn header(&self, root: u32) -> Vec<u8> {
        let mut out = Vec::new();
        for step in self.dist.get() {
            out.extend_from_slice(&step.to_le_bytes());
        }
        for count in self.size {
            out.extend_from_slice(&count.to_le_bytes());
        }
        for c in self.mins.get() {
            out.extend_from_slice(&c.to_le_bytes());
        }
        out.push(self.styles);
        out.extend_from_slice(&root.to_le_bytes());
        out
    }

    /// A count as four bytes.
    fn count(n: usize) -> [u8; 4] {
        u32::try_from(n).unwrap_or(u32::MAX).to_le_bytes()
    }

    /// A leaf's first point and size, twelve bytes each.
    fn leaf_head(body: &mut Vec<u8>, leaf: Block) {
        for value in leaf.mins.into_iter().chain(leaf.size) {
            body.extend_from_slice(&value.to_le_bytes());
        }
    }

    /// The samples of a leaf's points, in order.
    fn leaf_samples(&self, leaf: Block) -> impl Iterator<Item = Option<&PointLight>> {
        Self::block_points(leaf).map(|at| {
            self.index(at)
                .and_then(|index| self.samples.get(index))
                .and_then(Option::as_ref)
        })
    }

    /// `bspx_lightgrid_samples_t`: 255 for a point in solid, else how many styles, then each
    /// style's number and its light taken whole.
    fn flat_sample(body: &mut Vec<u8>, sample: Option<&PointLight>) {
        let Some(sample) = sample else {
            body.push(OCCLUDED);
            return;
        };
        body.push(u8::try_from(sample.styles.len()).unwrap_or(u8::MAX));
        for style in &sample.styles {
            body.push(style.style_byte());
            body.extend_from_slice(&Self::bytes(style.flat));
        }
    }

    /// `lightgrids_sampleset_t`: 255 for a point in solid, else how many styles, then each
    /// style's number, a bit for each side of the cube that is not black, and those sides'
    /// light, `+x`, `-x`, `+y`, `-y`, `+z`, `-z`.
    fn cube_sample(body: &mut Vec<u8>, sample: Option<&PointLight>) {
        let Some(sample) = sample else {
            body.push(OCCLUDED);
            return;
        };
        body.push(u8::try_from(sample.styles.len()).unwrap_or(u8::MAX));
        for style in &sample.styles {
            body.push(style.style_byte());
            let sides = style.sides.map(Self::bytes);
            let mut flags = 0_u8;
            for (bit, side) in (0..CUBE_SIDES).zip(&sides) {
                if *side != [0; AXES] {
                    flags |= 1_u8.wrapping_shl(bit);
                }
            }
            body.push(flags);
            for side in sides.iter().filter(|side| **side != [0; AXES]) {
                body.extend_from_slice(side);
            }
        }
    }

    /// `round_to_int`: each channel rounded half away from 0, converted to `int` as x86
    /// does (0 for NaN or past `int`'s range, by way of `INT_MIN`), and held to 0 to 255.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "spec LIGHT-21.3: ericw-tools converts the rounded channel to int and clamps \
                  it to a byte"
    )]
    fn bytes(colour: Vec3) -> Rgb {
        colour.get().map(|c| {
            let rounded = c.round();
            let int = if rounded >= i32::MIN as f32 && rounded < -(i32::MIN as f32) {
                rounded as i32
            } else {
                i32::MIN
            };
            int.clamp(0, i32::from(u8::MAX)) as u8
        })
    }
}

/// A point of the grid by its place in the order of [`Grid::points`], x fastest.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GridPoint(usize);

impl GridPoint {
    /// The point at `place` in the grid's order.
    pub(crate) const fn new(place: usize) -> Self {
        Self(place)
    }

    /// The point in the world: the first point and `dist` times its place on each axis
    /// (LIGHT-21.1).
    pub(crate) fn in_world(self, mins: Vec3, size: [i32; AXES], dist: Vec3) -> Vec3 {
        let [sx, sy, _] = size.map(|n| usize::try_from(n).unwrap_or(0));
        let plane = sx.saturating_mul(sy);
        let z = self.0.checked_div(plane).unwrap_or(0);
        let y = self
            .0
            .checked_div(sx)
            .and_then(|row| row.checked_rem(sy))
            .unwrap_or(0);
        let x = self.0.checked_rem(sx).unwrap_or(0);
        let mut point = mins;
        for (axis, n) in Axis::ALL.into_iter().zip([x, y, z]) {
            point[axis] += Grid::float(n) * dist[axis];
        }
        point
    }
}

/// A count of grid points on an axis from a `float`, as ericw-tools converts `ceil`'s result
/// to `int` (`qvec3i{ceil(...), ...}`).
struct WholeCount(f32);

impl WholeCount {
    /// Rounded up and converted as x86 converts: `INT_MIN` for NaN or past `int`'s range.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "spec LIGHT-21.1: ericw-tools converts the ceiling to int"
    )]
    fn ceil(self) -> i32 {
        let up = self.0.ceil();
        if up >= i32::MIN as f32 && up < -(i32::MIN as f32) {
            up as i32
        } else {
            i32::MIN
        }
    }
}

#[cfg(test)]
mod tests;

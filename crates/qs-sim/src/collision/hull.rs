// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/world.c, SV_InitBoxHull, SV_HullForBox, SV_HullForEntity, SV_HullPointContents
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/model.c, Mod_LoadClipnodes, Mod_MakeHull0, Mod_LoadBrushModel
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/world.c, SV_HullForEntity, SV_HullPointContents
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/sv_model.c, Mod_LoadClipnodes, Mod_LoadBrushModel

//! Hulls: the clipnode trees a box is clipped against (WORLD-1), and the contents of a point
//! in one (WORLD-2).

use qc_vm::convert::float_to_int;
pub use qs_bsp::Plane;
use qs_bsp::{BSP_HEADNODE_SLOTS, BSP_HULL1_MAXS, BSP_HULL1_MINS, Bsp, BspFormat, BspVersion};
use qs_units::{Bounds, Vec3};

use super::area::{FL_MONSTER, MoveKind};
use super::{Body, CollisionError, Solid};

/// `CONTENTS_EMPTY` (WORLD-2).
pub const CONTENTS_EMPTY: i32 = -1;
/// `CONTENTS_SOLID` (WORLD-2).
pub const CONTENTS_SOLID: i32 = -2;
/// `CONTENTS_WATER` (WORLD-2.2).
pub const CONTENTS_WATER: i32 = -3;
/// `CONTENTS_CURRENT_0`, the first current (WORLD-2.2).
pub const CONTENTS_CURRENT_0: i32 = -9;
/// `CONTENTS_CURRENT_DOWN`, the last current (WORLD-2.2).
pub const CONTENTS_CURRENT_DOWN: i32 = -14;

/// Hull 1's box, the player's (WORLD-1.2).
pub const HULL1: Bounds = Bounds::new(
    Vec3::from_array(BSP_HULL1_MINS),
    Vec3::from_array(BSP_HULL1_MAXS),
);
/// Hull 2's box (WORLD-1.2).
pub const HULL2: Bounds = Bounds::new(Vec3::new(-32.0, -32.0, -24.0), Vec3::new(32.0, 32.0, 64.0));
/// `size[0] < 3` picks hull 0 (WORLD-1.4).
const POINT_SIZE: f32 = 3.0;
/// `size[0] <= 32` picks hull 1 (WORLD-1.4).
const PLAYER_SIZE: f32 = 32.0;
/// Hexen II's `size[0] <= 8` that picks hull 4 in a world whose first spawnflag is set, the
/// pentacles' (H2-11.2).
const PENTACLE_SIZE: f32 = 8.0;
/// Hexen II's `size[2] <= 28` that picks hull 3, the half player's (H2-11.2).
const HALF_PLAYER_HEIGHT: f32 = 28.0;
/// The world's spawnflag that lets Hexen II pick hull 4 by size (H2-11.2).
const WORLD_PENTACLES: i32 = 1;
/// Hexen II's hulls picked by size: 0, 1, 3, 4 and 5 (H2-11.2).
const H2_HALF_PLAYER_HULL: usize = 3;
/// The pentacles' hull (H2-11.2).
const H2_PENTACLE_HULL: usize = 4;
/// The golem's hull, for any box wider than the player (H2-11.2).
const H2_GOLEM_HULL: usize = 5;

/// A clipnode: its plane and its children, each a clipnode or a contents value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipNode {
    /// The index of its plane.
    pub plane: usize,
    /// Child 0, in front of the plane, and child 1, behind it.
    pub children: [i32; 2],
}

/// The clipnodes and planes of one BSP, which each of its models' hulls walk (WORLD-1.1,
/// WORLD-1.2).
#[derive(Clone, Debug, PartialEq)]
pub struct HullSet {
    /// The game the BSP was read for, which says the hulls it has and how a point is placed
    /// against a plane.
    format: BspFormat,
    /// Which file it was read from. FTEQW takes the sizes of a Half-Life map's hulls from it.
    version: BspVersion,
    planes: Vec<Plane>,
    /// Hull 0: the drawing nodes as clipnodes.
    nodes: Vec<ClipNode>,
    /// Every other hull: 1 and 2 in Quake, 1 to 5 in Hexen II.
    clipnodes: Vec<ClipNode>,
}

impl HullSet {
    /// The hulls of `bsp`, as its format has them.
    #[must_use]
    pub fn new(bsp: &Bsp<'_>) -> Self {
        let planes = bsp.planes.clone();
        // WORLD-1.1: a child leaf is its contents.
        let child = |c: i32| {
            if c >= 0 {
                return c;
            }
            let leaf = c.checked_neg().and_then(|n| n.checked_sub(1));
            leaf.and_then(|l| usize::try_from(l).ok())
                .and_then(|l| bsp.leafs.get(l))
                .map_or(CONTENTS_SOLID, |leaf| leaf.contents)
        };
        let nodes = bsp
            .nodes
            .iter()
            .map(|n| ClipNode {
                plane: n.planenum,
                children: n.children.map(child),
            })
            .collect();
        let clipnodes = bsp
            .clipnodes
            .iter()
            .map(|c| ClipNode {
                plane: usize::try_from(c.planenum).unwrap_or(usize::MAX),
                children: c.children,
            })
            .collect();
        Self {
            format: bsp.format,
            version: bsp.version,
            planes,
            nodes,
            clipnodes,
        }
    }

    /// The game the hulls were read for.
    #[must_use]
    pub const fn format(&self) -> BspFormat {
        self.format
    }

    /// The kind of file that the hulls were read from.
    pub(crate) const fn version(&self) -> BspVersion {
        self.version
    }

    /// `SV_PointContents` in a world of these hulls: the contents of `p` walking hull 0 from
    /// node 0, a current read as water (WORLD-2.2).
    ///
    /// # Errors
    ///
    /// The errors of [`Hull::point_contents`].
    pub fn point_contents(&self, p: Vec3) -> Result<i32, CollisionError> {
        let contents = self.hull(0, &[]).point_contents(0, p)?;
        Ok(currents_as_water(contents))
    }

    /// Hull `index` of the model whose head nodes are `heads` (WORLD-1.1, WORLD-1.2): in
    /// Quake 0 to 2, any other read as 2; in Hexen II 0 to 7, of which 6 and 7 have no
    /// clipnodes, so any walk of them fails (H2-11.1).
    #[must_use]
    pub fn hull(&self, index: usize, heads: &[i32]) -> Hull<'_> {
        let clip = |nodes, clip_mins| Hull {
            planes: &self.planes,
            nodes,
            first: heads.get(index).copied().unwrap_or(0),
            last: last_index(self.clipnodes.len()),
            clip_mins,
            format: self.format,
        };
        match (index, self.format.hull_box(index), self.format) {
            (0, _, _) => Hull {
                last: last_index(self.nodes.len()),
                ..clip(&self.nodes, Vec3::ZERO)
            },
            (_, Some((mins, _)), _) => clip(&self.clipnodes, Vec3::from(mins)),
            (_, None, BspFormat::Quake) => clip(&self.clipnodes, HULL2.mins()),
            (_, None, BspFormat::Hexen2) => clip(&[], Vec3::ZERO),
        }
    }
}

/// `contents`, a current read as water, as `SV_PointContents` reads it (WORLD-2.2).
pub(crate) const fn currents_as_water(contents: i32) -> i32 {
    if contents <= CONTENTS_CURRENT_0 && contents >= CONTENTS_CURRENT_DOWN {
        CONTENTS_WATER
    } else {
        contents
    }
}

/// The name of `SV_HullPointContents`' error (WORLD-2.1).
pub(crate) const POINT_BAD_NODE: &str = "SV_HullPointContents: bad node number";

/// `count - 1`, the last index a hull of `count` clipnodes may visit.
fn last_index(count: usize) -> i32 {
    i32::try_from(count).map_or(i32::MAX, |c| c.saturating_sub(1))
}

/// A brush model the server clips against: the hulls it uses and its bounds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BrushModel {
    /// The [`HullSet`] of its BSP.
    pub set: usize,
    /// Its head node in each hull: Quake's 0 to 2 and Hexen II's 0 to 7.
    pub heads: [i32; BSP_HEADNODE_SLOTS],
    /// Its bounds.
    pub bounds: Bounds,
}

/// A hull: a tree of clipnodes over planes, the indices a walk may visit, and the box it was
/// built for.
#[derive(Clone, Copy, Debug)]
pub struct Hull<'a> {
    planes: &'a [Plane],
    nodes: &'a [ClipNode],
    /// `firstclipnode`.
    pub first: i32,
    /// `lastclipnode`.
    pub last: i32,
    /// `clip_mins`.
    pub clip_mins: Vec3,
    /// The game, which says how a point is placed against a plane.
    format: BspFormat,
}

impl<'a> Hull<'a> {
    /// The game, which says how a point is placed against a plane.
    pub(crate) const fn format(&self) -> BspFormat {
        self.format
    }

    /// The hull walked as `format`'s engine walks one.
    #[must_use]
    pub(crate) const fn in_game(self, format: BspFormat) -> Self {
        Self { format, ..self }
    }

    /// How far `p` is in front of `plane`: id's `DotProduct (plane->normal, p) - plane->dist`
    /// in floats (WORLD-2.1), Hexen II's dot product in doubles (H2-11.3).
    pub(crate) fn distance(&self, plane: &Plane, p: Vec3) -> f32 {
        match self.format {
            BspFormat::Quake => plane.distance(p.get()),
            BspFormat::Hexen2 => plane.distance_double(p.get()),
        }
    }

    /// Clipnode `num` and its plane; `name` is the function id's error names.
    ///
    /// # Errors
    ///
    /// [`CollisionError::BadNode`] outside `firstclipnode` to `lastclipnode` (WORLD-2.1,
    /// WORLD-3.2), and for a clipnode or plane the hull does not have.
    pub fn node(&self, num: i32, name: &'static str) -> Result<(ClipNode, Plane), CollisionError> {
        if num < self.first || num > self.last {
            return Err(CollisionError::BadNode(name));
        }
        // An error made for each node only to be dropped would take a tenth of a bot's time.
        let node = usize::try_from(num).ok().and_then(|n| self.nodes.get(n));
        let Some(node) = node else {
            return Err(CollisionError::BadNode(name));
        };
        let Some(plane) = self.planes.get(node.plane) else {
            return Err(CollisionError::BadNode(name));
        };
        Ok((*node, *plane))
    }

    /// `SV_HullPointContents`: the contents of `p` walking from clipnode `num` (WORLD-2.1).
    ///
    /// # Errors
    ///
    /// [`CollisionError::BadNode`] at a clipnode outside the hull, and when the walk visits
    /// more clipnodes than the hull has, which only a cycle can do.
    pub fn point_contents(&self, num: i32, p: Vec3) -> Result<i32, CollisionError> {
        let mut num = num;
        let mut budget = self.nodes.len();
        while num >= 0 {
            let Some(left) = budget.checked_sub(1) else {
                return Err(CollisionError::BadNode(POINT_BAD_NODE));
            };
            budget = left;
            let (node, plane) = self.node(num, POINT_BAD_NODE)?;
            let [front, back] = node.children;
            num = if self.distance(&plane, p) < 0.0 {
                back
            } else {
                front
            };
        }
        Ok(num)
    }

    /// The number of clipnodes the hull has: no walk through a tree is longer.
    #[must_use]
    pub const fn size(&self) -> usize {
        self.nodes.len()
    }

    /// A hull over `planes` and `nodes`, such as a [`BoxHull`]'s.
    #[must_use]
    pub const fn over(planes: &'a [Plane], nodes: &'a [ClipNode], last: i32) -> Self {
        Self {
            planes,
            nodes,
            first: 0,
            last,
            clip_mins: Vec3::ZERO,
            format: BspFormat::Quake,
        }
    }
}

/// `SV_InitBoxHull` and `SV_HullForBox`: a box of `mins` to `maxs` as a hull of six
/// clipnodes (WORLD-1.3).
#[derive(Clone, Debug, PartialEq)]
pub struct BoxHull {
    planes: [Plane; 6],
    nodes: [ClipNode; 6],
}

impl BoxHull {
    /// The hull of the box `bounds`.
    #[must_use]
    pub fn new(bounds: Bounds) -> Self {
        let (mins, maxs) = (bounds.mins(), bounds.maxs());
        let dists = [maxs.x(), mins.x(), maxs.y(), mins.y(), maxs.z(), mins.z()];
        let mut planes = [Plane {
            normal: [0.0; 3],
            dist: 0.0,
            plane_type: 0,
            signbits: 0,
        }; 6];
        let mut nodes = [ClipNode {
            plane: 0,
            children: [0; 2],
        }; 6];
        for (i, ((plane, node), dist)) in planes.iter_mut().zip(&mut nodes).zip(dists).enumerate() {
            let axis = i >> 1;
            if let Some(n) = plane.normal.get_mut(axis) {
                *n = 1.0;
            }
            plane.plane_type = i32::try_from(axis).unwrap_or(0);
            plane.dist = dist;
            node.plane = i;
            let inside = if i == 5 {
                CONTENTS_SOLID
            } else {
                i32::try_from(i).map_or(CONTENTS_SOLID, |n| n.saturating_add(1))
            };
            node.children = if i & 1 == 0 {
                [CONTENTS_EMPTY, inside]
            } else {
                [inside, CONTENTS_EMPTY]
            };
        }
        Self { planes, nodes }
    }

    /// The box as a hull.
    #[must_use]
    pub fn hull(&self) -> Hull<'_> {
        Hull::over(&self.planes, &self.nodes, 5)
    }
}

/// The hull a box is clipped against for one entity, and the offset its points are moved by
/// (WORLD-1.4).
#[derive(Debug)]
pub enum EntityHull<'a> {
    /// A hull of a brush model.
    Brush(Hull<'a>),
    /// A box made from the entity's bounds.
    Box(BoxHull),
}

impl EntityHull<'_> {
    /// The hull.
    #[must_use]
    pub fn hull(&self) -> Hull<'_> {
        match self {
            Self::Brush(hull) => *hull,
            Self::Box(hull) => hull.hull(),
        }
    }
}

/// What a move is, besides its line: the kind `SV_Move` was asked for and, for Hexen II,
/// what `SV_HullForEntity` reads of its `move_ent` and of the world (H2-11.2).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mover {
    /// The kind of move.
    pub kind: MoveKind,
    /// `move_ent->v.hull`: the hull it asks for, one more than its index, 0 for none.
    pub hull: f32,
    /// `(int)move_ent->v.flags`.
    pub flags: i32,
    /// `(int)(sv.edicts->v.spawnflags)`.
    pub world_spawnflags: i32,
}

impl Mover {
    /// A move of `kind` for `move_ent`, `None` for a move for no entity, in a world whose
    /// `spawnflags` are `world_spawnflags`.
    #[must_use]
    pub fn of(kind: MoveKind, move_ent: Option<&Body>, world_spawnflags: f32) -> Self {
        Self {
            kind,
            hull: move_ent.map_or(0.0, |body| body.hull),
            flags: move_ent.map_or(0, |body| body.flags),
            world_spawnflags: float_to_int(world_spawnflags),
        }
    }

    /// The same move for another `move_ent`, as Hexen II's `SV_ClipToLinks` clips each entity
    /// as its own `move_ent` (H2-11.4).
    #[must_use]
    pub const fn for_entity(self, move_ent: &Body) -> Self {
        Self {
            hull: move_ent.hull,
            flags: move_ent.flags,
            ..self
        }
    }

    /// The hull Hexen II clips a box `size` across against a brush model (H2-11.2):
    /// `move_ent`'s `hull` less one, truncated, when it names one, else the hull the size
    /// picks.
    ///
    /// # Errors
    ///
    /// [`CollisionError::NoSuchHull`] for a `hull` past the eight, which C reads outside
    /// `hulls`.
    fn hexen2_hull(&self, size: Vec3) -> Result<usize, CollisionError> {
        if self.hull != 0.0 {
            let index = float_to_int(self.hull - 1.0);
            return usize::try_from(index)
                .ok()
                .filter(|&index| index < BSP_HEADNODE_SLOTS)
                .ok_or(CollisionError::NoSuchHull(index));
        }
        let (width, height) = (size.x(), size.z());
        Ok(if width < POINT_SIZE {
            0
        } else if width <= PENTACLE_SIZE && self.world_spawnflags & WORLD_PENTACLES != 0 {
            H2_PENTACLE_HULL
        } else if width <= PLAYER_SIZE && height <= HALF_PLAYER_HEIGHT {
            H2_HALF_PLAYER_HULL
        } else if width <= PLAYER_SIZE {
            1
        } else {
            H2_GOLEM_HULL
        })
    }
}

/// `SV_HullForEntity`: the hull a box of `mins` to `maxs` is clipped against for `ent`, and
/// the offset to subtract from its points (WORLD-1.4). `model` is `ent`'s brush model, if it
/// is one, `sets` the hull sets models name, and `mover` the move, which picks the hull in
/// Hexen II (H2-11.2).
///
/// # Errors
///
/// [`CollisionError::SolidBspWithoutPush`] and [`CollisionError::PushWithoutBsp`], id's
/// `Sys_Error`s, and [`CollisionError::NoSuchHull`].
pub fn hull_for_entity<'a>(
    ent: &Body,
    model: Option<&BrushModel>,
    sets: &'a [HullSet],
    size: Bounds,
    mover: &Mover,
) -> Result<(EntityHull<'a>, Vec3), CollisionError> {
    let (mins, maxs) = (size.mins(), size.maxs());
    if ent.solid == Solid::Bsp {
        if !ent.pusher {
            return Err(CollisionError::SolidBspWithoutPush);
        }
        let model = model.ok_or(CollisionError::PushWithoutBsp)?;
        let set = sets.get(model.set).ok_or(CollisionError::PushWithoutBsp)?;
        let size = maxs - mins;
        let index = match set.format {
            BspFormat::Quake => {
                if size.x() < POINT_SIZE {
                    0
                } else if size.x() <= PLAYER_SIZE {
                    1
                } else {
                    2
                }
            }
            BspFormat::Hexen2 => mover.hexen2_hull(size)?,
        };
        let hull = set.hull(index, &model.heads);
        let mut offset = hull.clip_mins - mins;
        // H2-11.2: a monster's box is not moved across. C clears x and y only when one is not
        // 0, which leaves the same offset as clearing them always.
        match set.format {
            BspFormat::Hexen2 if mover.flags & FL_MONSTER != 0 => {
                offset = Vec3::new(0.0, 0.0, offset.z());
            }
            BspFormat::Hexen2 | BspFormat::Quake => {}
        }
        return Ok((EntityHull::Brush(hull), offset + ent.origin));
    }
    let hull = BoxHull::new(Bounds::new(
        ent.bounds.mins() - maxs,
        ent.bounds.maxs() - mins,
    ));
    Ok((EntityHull::Box(hull), ent.origin))
}

// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1996-2001 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/world.c, SV_CreateAreaNode, SV_ClearWorld, SV_UnlinkEdict, SV_TouchLinks, SV_FindTouchedLeafs, SV_LinkEdict, SV_ClipToLinks, SV_MoveBounds, SV_Move, SV_TestEntityPosition
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/common.c, ClearLink, RemoveLink, InsertLinkBefore
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/mathlib.c, BoxOnPlaneSide
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/model.c, Mod_PointInLeaf
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/gl_refrag.c, R_SplitEntityOnNode
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/world.c, SV_UnlinkEdict, SV_TouchLinks, SV_LinkEdict, SV_ClipToLinks, SV_Move

//! Area nodes (WORLD-5), linking entities into them and touching triggers (WORLD-6), and
//! moving a box past the entities linked in them (WORLD-7).

use qc_progs::Game;
use qs_bsp::BspFormat;
use qs_units::{Bounds, Vec3};

use super::hull::{CONTENTS_SOLID, Mover, Plane};
use super::trace::Trace;
use super::{
    Body, CollisionError, FTE_MAX_ENT_LEAFS, Host, MoveFlags, Solid, fte_move, world_move,
};

/// `AREA_DEPTH`: the depth of the leaf area nodes (WORLD-5.1).
pub const AREA_DEPTH: usize = 4;
/// `MAX_ENT_LEAFS`: the leaves an entity records (WORLD-6.3).
pub const MAX_ENT_LEAFS: usize = 16;
/// How far an item's box is widened on x and y, "to make items easier to pick up"
/// (WORLD-6.2).
const ITEM_REACH: f32 = 15.0;
/// How far any other box is widened, "because movement is clipped an epsilon away from an
/// actual edge" (WORLD-6.2).
const EDGE_REACH: f32 = 1.0;
/// The box a missile is clipped against monsters with (WORLD-7.1).
pub(super) const MISSILE_BOX: f32 = 15.0;
/// `FL_ITEM` (WORLD-6.2).
pub const FL_ITEM: i32 = 256;
/// `FL_MONSTER` (WORLD-7.3).
pub const FL_MONSTER: i32 = 32;

/// The axis an area node divides on: x or y, never z (WORLD-5.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axis {
    X,
    Y,
}

impl Axis {
    /// `v[axis]`.
    const fn of(self, v: Vec3) -> f32 {
        match self {
            Self::X => v.x(),
            Self::Y => v.y(),
        }
    }

    /// `v` with `v[axis]` set to `value`.
    const fn with(self, v: Vec3, value: f32) -> Vec3 {
        match self {
            Self::X => Vec3::new(value, v.y(), v.z()),
            Self::Y => Vec3::new(v.x(), value, v.z()),
        }
    }
}

/// One area node: its dividing plane, if it is not a leaf, and its two lists (WORLD-5).
#[derive(Clone, Debug, PartialEq)]
struct AreaNode {
    /// The axis and distance of its plane, and its children; `None` for a leaf.
    split: Option<(Axis, f32, [usize; 2])>,
    triggers: Vec<usize>,
    solids: Vec<usize>,
}

/// Which of a node's lists an entity is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum List {
    Triggers,
    Solids,
}

/// The area nodes, and where each entity is linked (WORLD-5).
#[derive(Clone, Debug, PartialEq)]
pub struct Area {
    nodes: Vec<AreaNode>,
    /// Each entity's node and list.
    links: Vec<Option<(usize, List)>>,
    /// Hexen II's `sv_link_next`: while a `SV_TouchLinks` follows it, the entity its loop
    /// goes to next, `None` for the end of the list (H2-11.7).
    link_next: Option<Option<usize>>,
}

impl Area {
    /// `SV_ClearWorld`'s nodes over the world's box (WORLD-5.1).
    #[must_use]
    pub fn new(world: Bounds) -> Self {
        let mut area = Self {
            nodes: Vec::new(),
            links: Vec::new(),
            link_next: None,
        };
        area.create(0, world);
        area
    }

    /// `SV_CreateAreaNode`: the node at `depth` over the box `over`, numbered before its
    /// children; returns its number.
    fn create(&mut self, depth: usize, over: Bounds) -> usize {
        let (mins, maxs) = (over.mins(), over.maxs());
        let number = self.nodes.len();
        self.nodes.push(AreaNode {
            split: None,
            triggers: Vec::new(),
            solids: Vec::new(),
        });
        if depth == AREA_DEPTH {
            return number;
        }
        let size = maxs - mins;
        let axis = if size.x() > size.y() {
            Axis::X
        } else {
            Axis::Y
        };
        let dist = 0.5 * (axis.of(maxs) + axis.of(mins));
        let maxs1 = axis.with(maxs, dist);
        let mins2 = axis.with(mins, dist);
        let deeper = depth.saturating_add(1);
        let front = self.create(deeper, Bounds::new(mins2, maxs));
        let back = self.create(deeper, Bounds::new(mins, maxs1));
        if let Some(node) = self.nodes.get_mut(number) {
            node.split = Some((axis, dist, [front, back]));
        }
        number
    }

    /// The number of area nodes.
    #[cfg(test)]
    pub(crate) const fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Node `node`'s axis (0 for x, 1 for y), distance and children, or `None` for a leaf.
    #[must_use]
    pub fn split(&self, node: usize) -> Option<(usize, f32, [usize; 2])> {
        let (axis, dist, children) = self.nodes.get(node)?.split?;
        Some((usize::from(axis == Axis::Y), dist, children))
    }

    /// Links `entity` at the end of `node`'s triggers or solids, for a test or a host that
    /// places an entity itself (WORLD-5.2).
    pub fn insert_at(&mut self, entity: usize, node: usize, trigger: bool) {
        self.unlink(entity);
        let list = if trigger {
            List::Triggers
        } else {
            List::Solids
        };
        self.insert(entity, node, list);
    }

    /// The node `entity` is linked in, and whether as a trigger.
    #[must_use]
    pub fn link_of(&self, entity: usize) -> Option<(usize, bool)> {
        let (node, list) = self.links.get(entity).copied().flatten()?;
        Some((node, list == List::Triggers))
    }

    /// The entities in `node`'s triggers or solids, in order.
    #[must_use]
    pub fn listed(&self, node: usize, triggers: bool) -> &[usize] {
        self.nodes
            .get(node)
            .map_or(&[], |n| if triggers { &n.triggers } else { &n.solids })
    }

    fn list_mut(&mut self, node: usize, list: List) -> Option<&mut Vec<usize>> {
        let node = self.nodes.get_mut(node)?;
        Some(match list {
            List::Triggers => &mut node.triggers,
            List::Solids => &mut node.solids,
        })
    }

    /// `InsertLinkBefore` the list's head: at the end (WORLD-5.2).
    fn insert(&mut self, entity: usize, node: usize, list: List) {
        if let Some(items) = self.list_mut(node, list) {
            items.push(entity);
        }
        if self.links.len() <= entity {
            self.links.resize(entity.saturating_add(1), None);
        }
        if let Some(link) = self.links.get_mut(entity) {
            *link = Some((node, list));
        }
    }

    /// `SV_UnlinkEdict`: takes `entity` out of its list, if it is in one (WORLD-6.8); the
    /// entity a Hexen II touch loop goes to next moves on past it (H2-11.7).
    pub fn unlink(&mut self, entity: usize) {
        let Some((node, list)) = self.links.get(entity).copied().flatten() else {
            return;
        };
        if self.link_next == Some(Some(entity)) {
            self.link_next = Some(self.after(node, list, entity));
        }
        if let Some(link) = self.links.get_mut(entity) {
            *link = None;
        }
        if let Some(items) = self.list_mut(node, list) {
            items.retain(|&e| e != entity);
        }
    }

    /// The entity after `entity` in `node`'s `list`, if `entity` is there.
    fn after(&self, node: usize, list: List, entity: usize) -> Option<usize> {
        let items = self.listed(node, list == List::Triggers);
        let at = items.iter().position(|&e| e == entity)?;
        items.get(at.saturating_add(1)).copied()
    }

    /// The solids listed in `node` and below it on each side that `reach` goes past, the front
    /// first.
    pub(super) fn solids_near(&self, node: usize, reach: Bounds) -> Vec<usize> {
        let mut found = self.listed(node, false).to_vec();
        if let Some((axis, dist, [front, back])) = self.nodes.get(node).and_then(|n| n.split) {
            if axis.of(reach.maxs()) > dist {
                found.extend(self.solids_near(front, reach));
            }
            if axis.of(reach.mins()) < dist {
                found.extend(self.solids_near(back, reach));
            }
        }
        found
    }

    fn contains(&self, node: usize, list: List, entity: usize) -> bool {
        self.listed(node, list == List::Triggers).contains(&entity)
    }
}

/// The drawing nodes of the world, which an entity's leaves are found in (WORLD-6.3).
#[derive(Clone, Debug, PartialEq)]
pub struct LeafTree {
    planes: Vec<Plane>,
    /// Each node's plane and children: a node when 0 or more, else leaf `-1 - c`.
    nodes: Vec<(usize, [i32; 2])>,
    leaf_contents: Vec<i32>,
}

impl LeafTree {
    /// The tree of `bsp`.
    #[must_use]
    pub fn new(bsp: &qs_bsp::Bsp<'_>) -> Self {
        Self {
            planes: bsp.planes.clone(),
            nodes: bsp.nodes.iter().map(|n| (n.planenum, n.children)).collect(),
            leaf_contents: bsp.leafs.iter().map(|l| l.contents).collect(),
        }
    }

    /// `SV_FindTouchedLeafs` from the world's node 0: the leaves, each its number less one,
    /// the box `abs` is in (WORLD-6.3).
    #[must_use]
    pub fn touched(&self, abs: Bounds) -> Vec<i32> {
        let mut leafs = Vec::new();
        self.find(0, abs, (&mut leafs, MAX_ENT_LEAFS), self.nodes.len());
        leafs
    }

    /// The same for FTE (FTEBI-21.6): one leaf more than it records stands for too many.
    pub(super) fn touched_in_fte(&self, abs: Bounds) -> Vec<i32> {
        let mut leafs = Vec::new();
        let cap = FTE_MAX_ENT_LEAFS.saturating_add(1);
        self.find(0, abs, (&mut leafs, cap), self.nodes.len());
        leafs
    }

    /// QuakeSpasm's `R_SplitEntityOnNode` from the world's node 0: how many efrags a static
    /// entity whose box is `abs` takes, one for each leaf it is in but a solid
    /// one, with no limit (VIEW-7.12). Its walk is `SV_FindTouchedLeafs`'s.
    #[must_use]
    pub fn efrags(&self, abs: Bounds) -> usize {
        let mut leafs = Vec::new();
        self.find(0, abs, (&mut leafs, usize::MAX), self.nodes.len());
        leafs.len()
    }

    /// The `contents` of the leaf `p` is in, as `Mod_PointInLeaf` finds it. A
    /// point on a plane goes to its back (BSP-21.1), where a hull's walk goes to its front
    /// (WORLD-2.1). `None` when the walk reaches no leaf (BSP-21.2).
    #[must_use]
    pub fn contents(&self, p: Vec3) -> Option<i32> {
        let mut child = 0_i32;
        for _ in 0..=self.nodes.len() {
            let Ok(node) = usize::try_from(child) else {
                let leaf = usize::try_from((-1_i32).wrapping_sub(child)).ok()?;
                return self.leaf_contents.get(leaf).copied();
            };
            let &(plane, [front, back]) = self.nodes.get(node)?;
            let distance = self.planes.get(plane)?.distance(p.get());
            child = if distance > 0.0 { front } else { back };
        }
        None
    }

    /// The walk from `child`, each leaf but a solid one added to `out` while it holds fewer
    /// than `cap`.
    fn find(&self, child: i32, bounds: Bounds, (out, cap): (&mut Vec<i32>, usize), depth: usize) {
        let Ok(node) = usize::try_from(child) else {
            // A leaf, `-1 - child`.
            let leaf = child
                .checked_neg()
                .and_then(|n| n.checked_sub(1))
                .unwrap_or(0);
            let contents = usize::try_from(leaf)
                .ok()
                .and_then(|l| self.leaf_contents.get(l))
                .copied()
                .unwrap_or(CONTENTS_SOLID);
            if contents != CONTENTS_SOLID && out.len() < cap {
                out.push(leaf.saturating_sub(1));
            }
            return;
        };
        // A tree is never deeper than its node count; a cycle in a damaged one ends there.
        let (Some(&(plane, [front, back])), Some(depth)) =
            (self.nodes.get(node), depth.checked_sub(1))
        else {
            return;
        };
        let Some(plane) = self.planes.get(plane) else {
            return;
        };
        let sides = box_on_plane_side(bounds, plane);
        if sides & 1 != 0 {
            self.find(front, bounds, (&mut *out, cap), depth);
        }
        if sides & 2 != 0 {
            self.find(back, bounds, (&mut *out, cap), depth);
        }
    }
}

/// `BOX_ON_PLANE_SIDE`: 1 when the box is in front of the plane, 2 when behind it, 3 when it
/// crosses it (WORLD-6.4).
#[must_use]
pub fn box_on_plane_side(bounds: Bounds, p: &Plane) -> u8 {
    let (emins, emaxs) = (bounds.mins(), bounds.maxs());
    let axial = match p.plane_type {
        0 => Some(qs_units::Axis::X),
        1 => Some(qs_units::Axis::Y),
        2 => Some(qs_units::Axis::Z),
        _ => None,
    };
    if let Some(axis) = axial {
        if p.dist <= emins[axis] {
            return 1;
        }
        if p.dist >= emaxs[axis] {
            return 2;
        }
        return 3;
    }
    // BoxOnPlaneSide: the corner furthest along the normal, and the opposite one.
    let mut near = Vec3::ZERO;
    let mut far = Vec3::ZERO;
    for (bit, axis) in qs_units::Axis::ALL.into_iter().enumerate() {
        let negative = p.signbits & (1 << bit) != 0;
        let (lo, hi) = (emins[axis], emaxs[axis]);
        (far[axis], near[axis]) = if negative { (lo, hi) } else { (hi, lo) };
    }
    let normal = Vec3::from(p.normal);
    let mut sides = 0;
    if normal.dot(far) >= p.dist {
        sides = 1;
    }
    if normal.dot(near) < p.dist {
        sides |= 2;
    }
    sides
}

/// `SV_LinkEdict`: puts `ent` in the area node its box crosses, after finding its box and its
/// leaves, and when `touch_triggers` is set runs the touch of every trigger it is in
/// (WORLD-6.1 to WORLD-6.7).
///
/// # Errors
///
/// Whatever a trigger's touch raises.
pub fn link_edict<H: Host + ?Sized>(
    host: &mut H,
    ent: usize,
    touch_triggers: bool,
) -> Result<(), CollisionError> {
    if host.collision().fte.is_some() {
        return match fte_move::link(host, ent) {
            Some(space) if touch_triggers => fte_move::touch_all_links(host, ent, space),
            Some(_) | None => Ok(()),
        };
    }
    host.collision_mut().area.unlink(ent);
    if ent == 0 {
        return Ok(());
    }
    let Some(body) = host.body(ent) else {
        return Ok(());
    };
    if body.free {
        return Ok(());
    }
    // WORLD-6.2; H2-11.5: a turned Hexen II brush model's box holds it at any angle.
    let turned = match host.collision().format() {
        BspFormat::Hexen2 => {
            body.solid == Solid::Bsp && body.angles.iter().any(|&angle| angle != 0.0)
        }
        BspFormat::Quake => false,
    };
    let (mut absmin, mut absmax) = if turned {
        let reach = body
            .bounds
            .mins()
            .get()
            .into_iter()
            .zip(body.bounds.maxs().get())
            .flat_map(|(min, max)| [min.abs(), max.abs()])
            .fold(0.0_f32, |reach, v| if v > reach { v } else { reach });
        (
            body.origin.map(|o| o - reach),
            body.origin.map(|o| o + reach),
        )
    } else {
        (
            body.origin + body.bounds.mins(),
            body.origin + body.bounds.maxs(),
        )
    };
    if body.flags & FL_ITEM != 0 {
        absmin = Vec3::new(absmin.x() - ITEM_REACH, absmin.y() - ITEM_REACH, absmin.z());
        absmax = Vec3::new(absmax.x() + ITEM_REACH, absmax.y() + ITEM_REACH, absmax.z());
    } else {
        absmin = absmin.map(|v| v - EDGE_REACH);
        absmax = absmax.map(|v| v + EDGE_REACH);
    }
    let abs = Bounds::new(absmin, absmax);
    host.set_abs(ent, abs);
    // WORLD-6.3
    // `if (ent->v.modelindex)`
    let modelled = body.modelindex != 0.0;
    let leafs = if modelled {
        host.collision().leafs.touched(abs)
    } else {
        Vec::new()
    };
    host.collision_mut().set_leafs(ent, leafs);
    // WORLD-6.5
    if body.solid == Solid::Not {
        return Ok(());
    }
    let area = &host.collision().area;
    let mut node = 0;
    while let Some((axis, dist, [front, back])) = area.nodes.get(node).and_then(|n| n.split) {
        if axis.of(absmin) > dist {
            node = front;
        } else if axis.of(absmax) < dist {
            node = back;
        } else {
            break;
        }
    }
    let list = if body.solid == Solid::Trigger {
        List::Triggers
    } else {
        List::Solids
    };
    host.collision_mut().area.insert(ent, node, list);
    if touch_triggers {
        touch_links(host, ent, 0)?;
    }
    Ok(())
}

/// `SV_TouchLinks`: runs the touch of every trigger in `node` and the nodes below it whose box
/// overlaps `ent`'s (WORLD-6.6, WORLD-6.7); Hexen II's follows `sv_link_next` (H2-11.7) and
/// goes down the back first (H2-11.4).
fn touch_links<H: Host + ?Sized>(
    host: &mut H,
    ent: usize,
    node: usize,
) -> Result<(), CollisionError> {
    let hexen2 = match host.collision().format() {
        BspFormat::Hexen2 => true,
        BspFormat::Quake => false,
    };
    if hexen2 {
        host.collision_mut().area.link_next = Some(None);
    }
    let mut current = host.collision().area.listed(node, true).first().copied();
    while let Some(touch) = current {
        let next = host.collision().area.after(node, List::Triggers, touch);
        let area = &mut host.collision_mut().area;
        if area.link_next.is_some() {
            area.link_next = Some(next);
        }
        if touch != ent
            && let (Some(trigger), Some(outline)) = (host.outline(touch), host.outline(ent))
            && trigger.solid == Solid::Trigger
            && overlaps(outline.abs, trigger.abs)
            && host.body(touch).is_some_and(|trigger| trigger.touch != 0)
        {
            host.touch(touch, ent)?;
        }
        // H2-11.7: the entity `sv_link_next` names while it is followed; WORLD-6.7: else the
        // next entity, when it is still in this list.
        current = match host.collision().area.link_next {
            Some(tracked) if hexen2 => tracked,
            _ => next.filter(|&n| host.collision().area.contains(node, List::Triggers, n)),
        };
    }
    if hexen2 {
        host.collision_mut().area.link_next = None;
    }
    let Some((axis, dist, [front, back])) =
        host.collision().area.nodes.get(node).and_then(|n| n.split)
    else {
        return Ok(());
    };
    let Some(outline) = host.outline(ent) else {
        return Ok(());
    };
    let (to_front, to_back) = (
        axis.of(outline.abs.maxs()) > dist,
        axis.of(outline.abs.mins()) < dist,
    );
    if hexen2 {
        if to_back {
            touch_links(host, ent, back)?;
        }
        if to_front {
            touch_links(host, ent, front)?;
        }
        return Ok(());
    }
    if to_front {
        touch_links(host, ent, front)?;
    }
    if to_back {
        touch_links(host, ent, back)?;
    }
    Ok(())
}

/// Whether two boxes overlap: neither's minimum is above the other's maximum on any axis.
fn overlaps(a: Bounds, b: Bounds) -> bool {
    let above = |a: Vec3, b: Vec3| a.get().into_iter().zip(b.get()).any(|(a, b)| a > b);
    !(above(a.mins(), b.maxs()) || above(b.mins(), a.maxs()))
}

/// The kind of move `SV_Move` makes (WORLD-7).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MoveKind {
    /// `MOVE_NORMAL`.
    #[default]
    Normal,
    /// `MOVE_NOMONSTERS`: only brush models stop it.
    NoMonsters,
    /// `MOVE_MISSILE`: monsters are hit with a ±15 box.
    Missile,
    /// Hexen II's `MOVE_WATER`: a move that would leave water does not move (H2-11.6).
    Water,
    /// Hexen II's `MOVE_PHASE`: only brush models stop it, hit with a missile's box (H2-11.6).
    Phase,
}

/// Hexen II's `MOVE_WATER` (H2-11.6).
const H2_MOVE_WATER: i32 = 3;
/// Hexen II's `MOVE_PHASE` (H2-11.6).
const H2_MOVE_PHASE: i32 = 4;

impl MoveKind {
    /// The kind a progs of `game` passes: 1 is `MOVE_NOMONSTERS`, 2 `MOVE_MISSILE`, in Hexen II
    /// 3 `MOVE_WATER` and 4 `MOVE_PHASE` (H2-11.6), anything else `MOVE_NORMAL`, as id compares
    /// the int.
    #[must_use]
    pub const fn from_int(value: i32, game: Game) -> Self {
        match game {
            Game::Quake | Game::QuakeWorld => match value {
                1 => Self::NoMonsters,
                2 => Self::Missile,
                _ => Self::Normal,
            },
            Game::Hexen2 => match value {
                1 => Self::NoMonsters,
                2 => Self::Missile,
                H2_MOVE_WATER => Self::Water,
                H2_MOVE_PHASE => Self::Phase,
                _ => Self::Normal,
            },
        }
    }

    /// Whether only brush models stop it (WORLD-7.2, H2-11.6).
    const fn brushes_only(self) -> bool {
        matches!(self, Self::NoMonsters | Self::Phase)
    }

    /// Whether monsters are hit with the ±15 box (WORLD-7.1, H2-11.6).
    const fn wide_against_monsters(self) -> bool {
        matches!(self, Self::Missile | Self::Phase)
    }
}

/// One move being clipped: id's `moveclip_t`.
struct MoveClip {
    /// `boxmins` and `boxmaxs`: the box the whole move sweeps.
    swept: Bounds,
    /// `mins` and `maxs`: the moving box.
    size: Bounds,
    /// `mins2` and `maxs2`: the moving box against a monster.
    monster_size: Bounds,
    start: Vec3,
    end: Vec3,
    trace: Trace,
    mover: Mover,
    pass: Option<usize>,
    /// The entity `pass`.
    passed: Option<Body>,
}

/// `SV_Move`: the trace of a box of `mins` to `maxs` from `start` to `end`, ignoring `pass`
/// (WORLD-7.1 to WORLD-7.5).
///
/// # Errors
///
/// The errors of [`Mover::clip_move_to_entity`], and [`CollisionError::TriggerInClipList`].
pub fn sv_move<H: Host + ?Sized>(
    host: &H,
    (start, mins, maxs, end): (Vec3, Vec3, Vec3, Vec3),
    kind: MoveKind,
    pass: Option<usize>,
) -> Result<Trace, CollisionError> {
    if host.collision().fte.is_some() {
        let line = (start, mins, maxs, end);
        let moved = world_move(host, line, MoveFlags::from(kind), pass.unwrap_or(0))?;
        return Ok(moved.impact.trace);
    }
    let world = host.body(0).ok_or(CollisionError::PushWithoutBsp)?;
    let collision = host.collision();
    // H2-11.4: the world is clipped with `passedict` as `move_ent`.
    let passed = pass.and_then(|p| host.body(p));
    let mover = Mover::of(kind, passed.as_ref(), world.spawnflags);
    let trace = mover.clip_move_to_entity(
        (0, &world),
        collision.model(world.modelindex),
        &collision.sets,
        (start, mins, maxs, end),
    )?;
    let (mins2, maxs2) = if kind.wide_against_monsters() {
        (Vec3::splat(-MISSILE_BOX), Vec3::splat(MISSILE_BOX))
    } else {
        (mins, maxs)
    };
    let mut boxmins = Vec3::ZERO;
    let mut boxmaxs = Vec3::ZERO;
    for axis in qs_units::Axis::ALL {
        // SV_MoveBounds
        let (s, e) = (start[axis], end[axis]);
        (boxmins[axis], boxmaxs[axis]) = if e > s {
            (s + mins2[axis] - 1.0, e + maxs2[axis] + 1.0)
        } else {
            (e + mins2[axis] - 1.0, s + maxs2[axis] + 1.0)
        };
    }
    let mut clip = MoveClip {
        swept: Bounds::new(boxmins, boxmaxs),
        size: Bounds::new(mins, maxs),
        monster_size: Bounds::new(mins2, maxs2),
        start,
        end,
        trace,
        mover,
        pass,
        passed,
    };
    clip.clip_to_links(host, 0)?;
    Ok(clip.trace)
}

impl MoveClip {
    /// `SV_ClipToLinks`: clips the move to every solid in `node` and the nodes below it that its
    /// bounds reach (WORLD-7.2 to WORLD-7.5).
    fn clip_to_links<H: Host + ?Sized>(
        &mut self,
        host: &H,
        node: usize,
    ) -> Result<(), CollisionError> {
        let collision = host.collision();
        for &number in collision.area.listed(node, false) {
            let Some(outline) = host.outline(number) else {
                continue;
            };
            if outline.solid == Solid::Not || Some(number) == self.pass {
                continue;
            }
            if outline.solid == Solid::Trigger {
                let classname = match collision.format() {
                    BspFormat::Hexen2 => Some(host.classname(number)),
                    BspFormat::Quake => None,
                };
                return Err(CollisionError::TriggerInClipList(classname));
            }
            if self.mover.kind.brushes_only() && outline.solid != Solid::Bsp {
                continue;
            }
            if !overlaps(self.swept, outline.abs) {
                continue;
            }
            let Some(touch) = host.body(number) else {
                continue;
            };
            if let Some(p) = &self.passed
                && p.size.x() != 0.0
                && touch.size.x() == 0.0
            {
                continue;
            }
            // WORLD-7.3
            if self.trace.allsolid {
                return Ok(());
            }
            if let Some(p) = &self.passed
                && (touch.owner == self.pass || p.owner == Some(number))
            {
                continue;
            }
            let size = if touch.flags & FL_MONSTER != 0 {
                self.monster_size
            } else {
                self.size
            };
            // H2-11.4: each entity is clipped as its own `move_ent`.
            let trace = self.mover.for_entity(&touch).clip_move_to_entity(
                (number, &touch),
                collision.model(touch.modelindex),
                &collision.sets,
                (self.start, size.mins(), size.maxs(), self.end),
            )?;
            // WORLD-7.4
            if trace.allsolid || trace.startsolid || trace.fraction < self.trace.fraction {
                // The clip names the entity already: its trace was clipped or started in solid
                // (WORLD-4.1), since all solid starts in solid (WORLD-3.1).
                let startsolid = self.trace.startsolid;
                self.trace = trace;
                if startsolid {
                    self.trace.startsolid = true;
                }
            }
        }
        let Some((axis, dist, [front, back])) =
            collision.area.nodes.get(node).and_then(|n| n.split)
        else {
            return Ok(());
        };
        let (to_front, to_back) = (
            axis.of(self.swept.maxs()) > dist,
            axis.of(self.swept.mins()) < dist,
        );
        // H2-11.4: Hexen II goes down the back first.
        match collision.format() {
            BspFormat::Hexen2 => {
                if to_back {
                    self.clip_to_links(host, back)?;
                }
                if to_front {
                    self.clip_to_links(host, front)?;
                }
                return Ok(());
            }
            BspFormat::Quake => {}
        }
        if to_front {
            self.clip_to_links(host, front)?;
        }
        if to_back {
            self.clip_to_links(host, back)?;
        }
        Ok(())
    }
}

/// `SV_TestEntityPosition`: whether `ent` starts in solid where it is (WORLD-7.6). For FTE, one
/// that stops nothing is in solid only where the map is (FTEBI-21.13).
///
/// # Errors
///
/// The errors of [`sv_move`].
pub fn test_entity_position<H: Host + ?Sized>(
    host: &H,
    ent: usize,
) -> Result<bool, CollisionError> {
    let Some(body) = host.body(ent) else {
        return Ok(false);
    };
    let kind = match body.solid {
        Solid::Not | Solid::Trigger | Solid::BspTrigger if host.collision().fte.is_some() => {
            MoveKind::NoMonsters
        }
        Solid::Not
        | Solid::Trigger
        | Solid::BBox
        | Solid::SlideBox
        | Solid::Bsp
        | Solid::Corpse
        | Solid::Ladder
        | Solid::Portal
        | Solid::BspTrigger
        | Solid::Other(_) => MoveKind::Normal,
    };
    let trace = sv_move(
        host,
        (
            body.origin,
            body.bounds.mins(),
            body.bounds.maxs(),
            body.origin,
        ),
        kind,
        Some(ent),
    )?;
    Ok(trace.startsolid || trace.allsolid)
}

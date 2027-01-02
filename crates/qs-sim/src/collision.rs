// SPDX-License-Identifier: GPL-3.0-or-later

//! World collision, id's `world.c` (`docs/spec/engine/world.md`): the hulls of brush models
//! and boxes, the contents of a point, a line through a hull, the area nodes entities are
//! linked in, triggers touched when an entity moves, and the trace of a box moved through the
//! world.
//!
//! The server owns the entities; this module reads them through [`Host`], which also runs a
//! trigger's touch, so a touch that moves or removes entities changes the area as id's does.
//!
//! A Hexen II map, read with [`BspFormat::Hexen2`](qs_bsp::BspFormat), is clipped as
//! uHexen2's `world.c` clips (H2-11).
//!
//! A program that FTE runs has FTE's `world.c` in its place ([`Collision::for_profile`]).
//!
//! Implements WORLD-1 to WORLD-7, H2-11, FTEBI-21, FTEBI-47.

mod area;
pub(crate) mod contents;
mod fte_move;
mod fte_player;
mod fte_trace;
mod grid;
mod hull;
mod model_hits;
mod solids;
pub(crate) mod surfaces;
mod trace;

use crate::messages::{BIT_MASK, BYTE_SHIFT};
use qc_progs::GameProfile;
use qc_vm::RunError;
use qc_vm::convert::{float_to_int, int_to_float};
use qs_bsp::{BSP_HEADNODE_SLOTS, Bsp, Submodel};
use qs_units::{Bounds, Vec3};

pub use area::{
    AREA_DEPTH, Area, FL_ITEM, FL_MONSTER, LeafTree, MAX_ENT_LEAFS, MoveKind, box_on_plane_side,
    link_edict, sv_move, test_entity_position,
};
pub use fte_move::FteBody;
pub(crate) use fte_move::{
    MoveFlags, all_contents, liquid_at, touch_all_links, world_move, world_move_past,
};
pub(crate) use fte_player::{FtePhysEnts, Portals};
pub(crate) use fte_trace::Impact;
pub use hull::{
    BoxHull, BrushModel, CONTENTS_CURRENT_0, CONTENTS_CURRENT_DOWN, CONTENTS_EMPTY, CONTENTS_SOLID,
    CONTENTS_WATER, ClipNode, EntityHull, HULL1, HULL2, Hull, HullSet, Mover, Plane,
    hull_for_entity,
};
pub(crate) use model_hits::{ShownModel, Struck};
pub(crate) use solids::Solids;
pub use trace::{DIST_EPSILON, Trace, TracePlane, recursive_hull_check};

pub(crate) use contents::Contents;
use contents::LeafContents;
use fte_move::{FteModel, FteWorld};
use fte_trace::{Brushwork, Place};
use surfaces::Surfaces;

/// Why a query of the world failed.
#[derive(Debug)]
pub enum CollisionError {
    /// A walk reached a clipnode outside its hull, id's `Sys_Error` with this message
    /// (WORLD-2.1, WORLD-3.2).
    BadNode(&'static str),
    /// `Sys_Error ("SOLID_BSP without MOVETYPE_PUSH")` (WORLD-1.4).
    SolidBspWithoutPush,
    /// `Sys_Error ("MOVETYPE_PUSH with a non bsp model")` (WORLD-1.4).
    PushWithoutBsp,
    /// `Sys_Error ("Trigger in clipping list")` (WORLD-7.2), which Hexen II follows with the
    /// trigger's classname (H2-11.4).
    TriggerInClipList(Option<String>),
    /// Hexen II's `move_ent->v.hull - 1`, an index past the eight hulls, which C reads outside
    /// the model's `hulls` (H2-11.2).
    NoSuchHull(i32),
    /// A trigger's touch failed.
    Touch(Box<RunError>),
}

impl core::fmt::Display for CollisionError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::BadNode(message) => f.write_str(message),
            Self::SolidBspWithoutPush => f.write_str("SOLID_BSP without MOVETYPE_PUSH"),
            Self::PushWithoutBsp => f.write_str("MOVETYPE_PUSH with a non bsp model"),
            Self::TriggerInClipList(None) => f.write_str("Trigger in clipping list"),
            Self::TriggerInClipList(Some(classname)) => {
                write!(f, "Trigger in clipping list ({classname})")
            }
            Self::NoSuchHull(index) => write!(f, "hull {index} is past the eight hulls"),
            Self::Touch(error) => write!(f, "a touch failed: {}", error.message()),
        }
    }
}

impl CollisionError {
    /// The error as QuakeWorld's player move raises it, whose own copies of the hull walks
    /// name themselves `PM_` (QW-10.2).
    #[must_use]
    pub(crate) fn in_player_move(self) -> Self {
        match self {
            Self::BadNode(trace::BAD_NODE) => {
                Self::BadNode("PM_RecursiveHullCheck: bad node number")
            }
            Self::BadNode(hull::POINT_BAD_NODE) => {
                Self::BadNode("PM_HullPointContents: bad node number")
            }
            other @ (Self::BadNode(_)
            | Self::SolidBspWithoutPush
            | Self::PushWithoutBsp
            | Self::TriggerInClipList(_)
            | Self::NoSuchHull(_)
            | Self::Touch(_)) => other,
        }
    }
}

impl core::error::Error for CollisionError {}

/// An entity's `solid`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Solid {
    /// `SOLID_NOT` (0): nothing touches or blocks it.
    Not,
    /// `SOLID_TRIGGER` (1): touched, never blocking.
    Trigger,
    /// `SOLID_BBOX` (2).
    BBox,
    /// `SOLID_SLIDEBOX` (3).
    SlideBox,
    /// `SOLID_BSP` (4): clipped by its brush model's hulls.
    Bsp,
    /// FTE's `SOLID_CORPSE` (5), which is Hexen II's `SOLID_PHASE` (PHYS-13.5).
    Corpse,
    /// FTE's `SOLID_LADDER` (20).
    Ladder,
    /// FTE's `SOLID_PORTAL` (21): a way through what is behind it.
    Portal,
    /// FTE's `SOLID_BSPTRIGGER` (22): a trigger that is as its brush model.
    BspTrigger,
    /// Any other value, which id compares equal to none of them.
    Other(f32),
}

impl Solid {
    const LADDER: f32 = 20.0;
    const PORTAL: f32 = 21.0;
    const BSP_TRIGGER: f32 = 22.0;

    /// The `solid` a progs stored.
    #[must_use]
    pub fn from_float(value: f32) -> Self {
        match value.to_bits() {
            b if b == 0.0_f32.to_bits() || b == (-0.0_f32).to_bits() => Self::Not,
            b if b == 1.0_f32.to_bits() => Self::Trigger,
            b if b == 2.0_f32.to_bits() => Self::BBox,
            b if b == 3.0_f32.to_bits() => Self::SlideBox,
            b if b == 4.0_f32.to_bits() => Self::Bsp,
            b if b == 5.0_f32.to_bits() => Self::Corpse,
            b if b == Self::LADDER.to_bits() => Self::Ladder,
            b if b == Self::PORTAL.to_bits() => Self::Portal,
            b if b == Self::BSP_TRIGGER.to_bits() => Self::BspTrigger,
            _ => Self::Other(value),
        }
    }

    /// Whether it clips what moves into it: id links an edict whose `solid` is `SOLID_NOT` nowhere
    /// and one whose `solid` is `SOLID_TRIGGER` only among the triggers, and clips a move against
    /// every other (`SV_LinkEdict`, `SV_ClipToLinks`, `world.c`).
    #[must_use]
    pub const fn clips(self) -> bool {
        !matches!(self, Self::Not | Self::Trigger)
    }

    /// The same, cut to a whole number as FTE reads it (FTEBI-21.8).
    fn truncated(self) -> Self {
        match self {
            Self::Other(value) => Self::from_float(int_to_float(float_to_int(value))),
            Self::Not
            | Self::Trigger
            | Self::BBox
            | Self::SlideBox
            | Self::Bsp
            | Self::Corpse
            | Self::Ladder
            | Self::Portal
            | Self::BspTrigger => self,
        }
    }
}

/// FTE's `MAX_ENT_LEAFS`: the leaves that an entity of its records (FTEBI-21.6).
const FTE_MAX_ENT_LEAFS: usize = 32;

/// The hull of a player's box in every game (WORLD-1.4, H2-11.2).
const PLAYER_HULL: usize = 1;

/// What the world reads of an entity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    /// Whether the edict is free.
    pub free: bool,
    /// `solid`.
    pub solid: Solid,
    /// Whether `movetype` is `MOVETYPE_PUSH` (WORLD-1.4).
    pub pusher: bool,
    /// `modelindex`.
    pub modelindex: f32,
    /// `origin`.
    pub origin: Vec3,
    /// `mins` and `maxs`: its box about its origin.
    pub bounds: Bounds,
    /// `absmin` and `absmax`: its box in the world.
    pub abs: Bounds,
    /// `size`.
    pub size: Vec3,
    /// `(int)flags`.
    pub flags: i32,
    /// The edict `owner` names, id's `PROG_TO_EDICT`.
    pub owner: Option<usize>,
    /// `touch`, a function number.
    pub touch: i32,
    /// `angles`, which turn a Hexen II brush model's hull (H2-11.5).
    pub angles: [f32; 3],
    /// Hexen II's `hull`, the hull it asks to be clipped with, 0 for none (H2-11.2).
    pub hull: f32,
    /// `spawnflags`, of which Hexen II reads the world's (H2-11.2).
    pub spawnflags: f32,
}

/// What tells of most entities that a move or a touch does not concern them, which the world reads of
/// every one that is near.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outline {
    /// `solid`.
    pub solid: Solid,
    /// `absmin` and `absmax`: its box in the world.
    pub abs: Bounds,
}

/// The server the world queries: its entities, and the touch of a trigger.
pub trait Host {
    /// The world's collision state.
    fn collision(&self) -> &Collision;
    /// The world's collision state, to link and unlink entities.
    fn collision_mut(&mut self) -> &mut Collision;
    /// Entity `n`, or `None` past the last edict.
    fn body(&self, n: usize) -> Option<Body>;
    /// The outline of entity `n`, or `None` past the last edict.
    fn outline(&self, n: usize) -> Option<Outline> {
        self.body(n).map(|body| Outline {
            solid: body.solid,
            abs: body.abs,
        })
    }
    /// Entity `n`'s classname, which Hexen II's errors name (H2-11.4).
    fn classname(&self, n: usize) -> String;
    /// Sets entity `n`'s `absmin` and `absmax` to the corners of `abs` (WORLD-6.2).
    fn set_abs(&mut self, n: usize, abs: Bounds);
    /// Runs trigger `trigger`'s touch with `other` as `other`, saving and restoring `self` and
    /// `other` and setting `time` to the server's (WORLD-6.6).
    ///
    /// # Errors
    ///
    /// [`CollisionError::Touch`] when the touch fails.
    fn touch(&mut self, trigger: usize, other: usize) -> Result<(), CollisionError>;
    /// What FTE's world reads of entity `n` beside its body.
    fn fte_body(&self, n: usize) -> FteBody;
    /// The model of entity `n` as it shows it, when it has animations.
    fn shown_model(&self, n: usize) -> Option<ShownModel>;
    /// The same as a player meets it (FTEBI-46.6).
    fn model_for_player(&self, n: usize) -> Option<ShownModel>;
    /// The entity that `other` names, the one that a move with FTE's `MOVE_OTHERONLY` is for.
    fn other(&self) -> usize;
    /// FTE's `sv_gameplayfix_nolinknonsolid`: whether what is not solid is linked too
    /// (FTEBI-21.6).
    fn links_nonsolid(&self) -> bool;
}

/// The world's collision state: the hulls of every brush model, the area nodes and the leaves
/// each entity is in.
#[derive(Clone, Debug, PartialEq)]
pub struct Collision {
    sets: Vec<HullSet>,
    /// Each model index's brush model, if it is one.
    models: Vec<Option<BrushModel>>,
    area: Area,
    leafs: LeafTree,
    /// Each entity's leaves (WORLD-6.3).
    entity_leafs: Vec<Vec<i32>>,
    /// What FTE has in place of the area nodes, for a program that it runs.
    fte: Option<FteWorld>,
}

impl Collision {
    /// `SV_ClearWorld` for the map `bsp`: its world model is model index 1 and its submodel
    /// `*n` index `1 + n`, as the server's model list has them (WORLD-5.1).
    #[must_use]
    pub fn new(bsp: &Bsp<'_>) -> Self {
        let (mins, maxs) = bsp
            .models
            .first()
            .map_or((Vec3::ZERO, Vec3::ZERO), |m| (m.mins.into(), m.maxs.into()));
        let mut collision = Self {
            sets: vec![HullSet::new(bsp)],
            models: vec![None],
            area: Area::new(Bounds::new(mins, maxs)),
            leafs: LeafTree::new(bsp),
            entity_leafs: Vec::new(),
            fte: None,
        };
        for model in &bsp.models {
            collision.models.push(Some(brush(0, model)));
        }
        collision
    }

    /// The world of the map `bsp` as the engine of `profile` has it.
    #[must_use]
    pub(crate) fn for_profile(bsp: &Bsp<'_>, profile: GameProfile) -> Self {
        let fte = profile.runs_fte_vm().then(|| {
            FteWorld::new(profile.game(), bsp, |submodel| {
                submodel.get().checked_add(1)
            })
        });
        Self {
            fte,
            ..Self::new(bsp)
        }
    }

    /// `SV_ClearWorld` for a new build of the running map (BRIDGE-4.15): its world model is
    /// model index 1 and each submodel at the index `index_of` gives it, its place in the
    /// running map's model list, a submodel the list does not have taking none; each brush model
    /// of `old` from another BSP (an item's) is kept at its index with its hulls.
    #[must_use]
    pub fn rebuilt(
        bsp: &Bsp<'_>,
        index_of: impl Fn(Submodel) -> Option<usize>,
        old: &Self,
    ) -> Self {
        let mut collision = Self::new(bsp);
        collision.models.truncate(2);
        let place = |collision: &mut Self, index: usize, model: BrushModel| {
            if collision.models.len() <= index {
                collision.models.resize(index.saturating_add(1), None);
            }
            if let Some(slot) = collision.models.get_mut(index) {
                *slot = Some(model);
            }
        };
        for (n, model) in bsp.models.iter().enumerate() {
            if let Some(index) = Submodel::new(n).and_then(&index_of) {
                place(&mut collision, index, brush(0, model));
            }
        }
        let others = old.models.iter().enumerate();
        let others =
            others.filter_map(|(n, model)| model.filter(|model| model.set != 0).map(|_| n));
        collision.fte = old
            .fte
            .as_ref()
            .map(|fte| fte.rebuilt(bsp, &index_of, others));
        for (index, model) in old.models.iter().enumerate() {
            let Some(model) = model.filter(|model| model.set != 0) else {
                continue;
            };
            let Some(hulls) = old.sets.get(model.set) else {
                continue;
            };
            let set = collision.sets.len();
            collision.sets.push(hulls.clone());
            place(&mut collision, index, BrushModel { set, ..model });
        }
        collision
    }

    /// Makes model index `index` model 0 of `bsp`, such as an item's `maps/b_bh25.bsp`.
    pub fn add_brush(&mut self, index: usize, bsp: &Bsp<'_>) {
        let set = self.sets.len();
        self.sets.push(HullSet::new(bsp));
        if self.models.len() <= index {
            self.models.resize(index.saturating_add(1), None);
        }
        if let (Some(slot), Some(model)) = (self.models.get_mut(index), bsp.models.first()) {
            *slot = Some(brush(set, model));
        }
        if let Some(fte) = &mut self.fte
            && let Some(model) = FteModel::all(bsp).into_iter().next()
        {
            fte.models.insert(index, model);
        }
    }

    /// The brush model of model index `modelindex` as FTE clips against it.
    fn brushwork(&self, modelindex: f32) -> Option<Brushwork<'_>> {
        let model = self.model(modelindex)?;
        let fte = self.fte.as_ref()?.model(modelindex);
        Some(Brushwork {
            set: self.sets.get(model.set)?,
            model,
            solids: fte.and_then(|fte| fte.solids.as_deref()),
        })
    }

    /// The faces of the brush model of model index `modelindex`, for a program that FTE runs.
    pub(crate) fn surfaces(&self, modelindex: f32) -> Option<&Surfaces> {
        let fte = self.fte.as_ref()?.model(modelindex)?;
        Some(&fte.surfaces)
    }

    /// The brush model of model index `modelindex`, id's `sv.models[(int)modelindex]`.
    #[must_use]
    pub fn model(&self, modelindex: f32) -> Option<&BrushModel> {
        let index = whole(modelindex)?;
        self.models.get(index)?.as_ref()
    }

    /// Whether a player with its feet at `feet` is in the solid of `model`, an entity's whose
    /// `origin` is `origin`: in the hull of a player's box, which each game has as hull 1. A hull
    /// that cannot be read is taken as solid.
    #[must_use]
    pub fn holds_player(&self, model: &BrushModel, origin: Vec3, feet: Vec3) -> bool {
        self.sets.get(model.set).is_none_or(|set| {
            let hull = set.hull(PLAYER_HULL, &model.heads);
            let local = feet - origin;
            let point = local.with_z(local.z() - hull.clip_mins.z());
            hull.point_contents(hull.first, point)
                .map_or(true, |contents| contents == CONTENTS_SOLID)
        })
    }

    /// The hull sets brush models name.
    #[must_use]
    pub fn sets(&self) -> &[HullSet] {
        &self.sets
    }

    /// The game whose rules the world is clipped by, its map's (H2-11).
    #[must_use]
    pub fn format(&self) -> qs_bsp::BspFormat {
        self.sets
            .first()
            .map_or(qs_bsp::BspFormat::Quake, HullSet::format)
    }

    /// The area nodes.
    #[must_use]
    pub const fn area(&self) -> &Area {
        &self.area
    }

    /// The efrags a static entity whose box is `abs` takes in the world,
    /// QuakeSpasm's `R_SplitEntityOnNode` (VIEW-7.12).
    #[must_use]
    pub fn efrags(&self, abs: Bounds) -> usize {
        self.leafs.efrags(abs)
    }

    /// The leaves entity `n` is in (WORLD-6.3).
    #[must_use]
    pub fn leafs_of(&self, n: usize) -> &[i32] {
        self.entity_leafs.get(n).map_or(&[], Vec::as_slice)
    }

    /// Whether entity `n` is in a leaf that the row `pvs` of leaves has. For FTE, one that is in
    /// more leaves than it records is seen from everywhere (FTEBI-21.6).
    pub(crate) fn in_pvs(&self, n: usize, pvs: &[u8]) -> bool {
        let leafs = self.leafs_of(n);
        if self.fte.is_some() && leafs.len() > FTE_MAX_ENT_LEAFS {
            return true;
        }
        leafs.iter().any(|&leaf| {
            usize::try_from(leaf).is_ok_and(|leaf| {
                pvs.get(leaf >> BYTE_SHIFT)
                    .is_some_and(|byte| byte & (1 << (leaf & BIT_MASK)) != 0)
            })
        })
    }

    /// `SV_UnlinkEdict` (WORLD-6.8), or `World_UnlinkEdict` (FTEBI-21.6).
    pub fn unlink(&mut self, n: usize) {
        match &mut self.fte {
            Some(fte) => fte.grid.unlink(n),
            None => self.area.unlink(n),
        }
    }

    /// The entities linked where `reach` may meet them, in the order that the engine looks at
    /// them: id's area nodes (WORLD-5.2), or FTE's grid (FTEBI-21.6).
    pub(crate) fn linked_near(&self, reach: Bounds) -> Vec<usize> {
        match &self.fte {
            Some(fte) => fte.grid.near(reach),
            None => self.area.solids_near(0, reach),
        }
    }

    /// How big the map's hull for a box of `size` is, where `asked` is one more than the hull that
    /// its entity asks for.
    pub(crate) fn hull_extent(&self, size: Vec3, asked: usize) -> Vec3 {
        self.brushwork(1.0)
            .map_or(size, |map| map.hull_extent(size, asked))
    }

    /// The box of the map's hull for players.
    pub(crate) fn player_hull(&self) -> Option<Bounds> {
        self.brushwork(1.0)?.set.player_hull()
    }

    /// What the map has at `p`, as FTE reads it (FTEBI-21.14).
    pub(crate) fn map_contents(&self, p: Vec3) -> Result<Contents, CollisionError> {
        let Some(map) = self.brushwork(1.0) else {
            return Ok(Contents::of_leaf(LeafContents::from(CONTENTS_SOLID)));
        };
        map.contents_at(Place::default(), p)
    }

    /// `SV_PointContents`: the contents of `p` in the world's hull 0, a current read as water
    /// (WORLD-2.2).
    ///
    /// # Errors
    ///
    /// The errors of [`Hull::point_contents`].
    pub fn point_contents(&self, p: Vec3) -> Result<i32, CollisionError> {
        Ok(hull::currents_as_water(self.true_point_contents(p)?))
    }

    /// `SV_TruePointContents`: the contents of `p` in the world's hull 0 (WORLD-2.2), or for FTE
    /// what it has there by id's numbers (FTEBI-21.14).
    ///
    /// # Errors
    ///
    /// The errors of [`Hull::point_contents`].
    pub fn true_point_contents(&self, p: Vec3) -> Result<i32, CollisionError> {
        if self.fte.is_some() {
            return Ok(self.map_contents(p)?.quake());
        }
        let set = self.sets.first().ok_or(CollisionError::PushWithoutBsp)?;
        let world = self
            .models
            .get(1)
            .copied()
            .flatten()
            .map_or([0; BSP_HEADNODE_SLOTS], |m| m.heads);
        let hull = set.hull(0, &world);
        hull.point_contents(0, p)
    }

    fn set_leafs(&mut self, n: usize, leafs: Vec<i32>) {
        if self.entity_leafs.len() <= n {
            self.entity_leafs.resize(n.saturating_add(1), Vec::new());
        }
        if let Some(slot) = self.entity_leafs.get_mut(n) {
            *slot = leafs;
        }
    }
}

fn brush(set: usize, model: &qs_bsp::Model) -> BrushModel {
    BrushModel {
        set,
        heads: model.headnode,
        bounds: Bounds::new(Vec3::from(model.mins), Vec3::from(model.maxs)),
    }
}

/// `(int)value` as an index; `None` for a negative or NaN value.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "spec WORLD-1.4: id indexes sv.models by (int)modelindex, which truncates"
)]
pub(crate) fn whole(value: f32) -> Option<usize> {
    (value >= 0.0).then_some(value as usize)
}

#[cfg(test)]
mod tests;

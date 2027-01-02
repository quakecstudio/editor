// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/world.c, World_LinkEdict, World_TouchAllLinks, World_ClipMoveToEntity, World_ClipToLinks, World_ClipToAllLinks, World_ClipToEverything, World_ContentsOfLinks, World_PointContentsAllBSPs, World_MoveBounds, World_Move

//! FTE's world: entities linked into it, and boxes moved through it (FTEBI-21).
//!
//! It differs from id's in what stops a move, which is a set of contents that an entity can name;
//! in brush models that are turned, or are liquids; and in portals.

use std::collections::BTreeMap;
use std::sync::Arc;

use qc_progs::Game;
use qc_vm::convert::float_to_int;
use qs_bsp::{Bsp, Submodel};
use qs_units::{Bounds, Vec3};

use super::area::{FL_ITEM, FL_MONSTER, MISSILE_BOX, MoveKind};
use super::contents::{Contents, LeafContents};
use super::fte_trace::{Hole, Impact, Movement, Obstacle, Place};
use super::grid::{Grid, GridList};
use super::solids::{MoverShape, Solids};
use super::surfaces::{Shape, Surfaces};
use super::{Body, CONTENTS_WATER, CollisionError, Host, ShownModel, Solid, Trace, whole};

/// `FL_FINDABLE_NONSOLID`: what may be found though it is not solid.
const FL_FINDABLE_NONSOLID: i32 = 1 << 14;
/// The most triggers one entity touches at once.
const MOST_TOUCHED: usize = 2048;
/// How far an item's box is widened along x and y.
const ITEM_REACH: Vec3 = Vec3::new(15.0, 15.0, 1.0);

/// What the world of a program that FTE runs has in place of the area nodes, and what it knows of
/// each brush model beside its hulls.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct FteWorld {
    /// The game of the program, which says what `solid` 5 is.
    game: Game,
    pub(super) grid: Grid,
    /// By model index.
    pub(super) models: BTreeMap<usize, FteModel>,
}

/// A brush model, as only FTE has it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct FteModel {
    pub(super) surfaces: Surfaces,
    /// The brushes that stand for its hulls, when its file lists them.
    pub(super) solids: Option<Arc<Solids>>,
}

impl FteWorld {
    /// `World_ClearWorld`: the world of the map `bsp` with nothing in it. `index_of` gives the model
    /// index of each submodel.
    pub(super) fn new(
        game: Game,
        bsp: &Bsp<'_>,
        index_of: impl Fn(Submodel) -> Option<usize>,
    ) -> Self {
        let map = bsp.models.first();
        let size = map.map_or(Bounds::at(Vec3::ZERO), |map| {
            Bounds::new(map.mins.into(), map.maxs.into())
        });
        let mut models = BTreeMap::new();
        for (number, model) in FteModel::all(bsp).into_iter().enumerate() {
            let index = match number {
                0 => Some(1),
                _ => Submodel::new(number).and_then(&index_of),
            };
            if let Some(index) = index {
                models.insert(index, model);
            }
        }
        Self {
            game,
            grid: Grid::new(size),
            models,
        }
    }

    /// The same world for a new build of its map: the models `kept` of it stay as they are.
    pub(super) fn rebuilt(
        &self,
        bsp: &Bsp<'_>,
        index_of: impl Fn(Submodel) -> Option<usize>,
        kept: impl Iterator<Item = usize>,
    ) -> Self {
        let mut world = Self::new(self.game, bsp, index_of);
        for index in kept {
            if let Some(model) = self.models.get(&index) {
                world.models.insert(index, model.clone());
            }
        }
        world
    }

    /// The brush model of model index `modelindex`.
    pub(super) fn model(&self, modelindex: f32) -> Option<&FteModel> {
        self.models.get(&whole(modelindex)?)
    }

    /// `w->usesolidcorpse`: whether 5 is a corpse and not Hexen II's `SOLID_PHASEH2`.
    const fn has_corpses(&self) -> bool {
        match self.game {
            Game::Quake | Game::QuakeWorld => true,
            Game::Hexen2 => false,
        }
    }
}

impl FteModel {
    /// The brush models of `bsp`.
    pub(super) fn all(bsp: &Bsp<'_>) -> Vec<Self> {
        let boxes = bsp.models.iter();
        let boxes: Vec<_> = boxes
            .map(|model| Bounds::new(model.mins.into(), model.maxs.into()))
            .collect();
        let mut listed = Solids::listed(bsp.bytes, &boxes);
        let shape = Arc::new(Shape::new(bsp));
        let models = bsp.models.iter().enumerate();
        models
            .map(|(number, model)| Self {
                surfaces: Surfaces::new(&shape, model),
                solids: listed.remove(&number).map(Arc::new),
            })
            .collect()
    }
}

/// What FTE's world reads of an entity beside its [`Body`]. A program need not have these fields
/// (FTEBI-21.15).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FteBody {
    /// `skin`: the contents that fill it, when it is below 0 (FTEBI-21.8).
    pub skin: f32,
    /// `dimension_solid`: the dimensions that it is solid in, a bit each.
    pub dimension_solid: i32,
    /// `dimension_hit`: the dimensions whose entities stop it.
    pub dimension_hit: i32,
    /// `hitcontentsmaski`: the contents that stop it, 0 for what its `solid` says (FTEBI-21.9).
    pub hitcontentsmaski: i32,
    /// `dphitcontentsmask`: the same by the bits that `DarkPlaces` has.
    pub dphitcontentsmask: f32,
    /// `hull`: the hull that it asks for, one more than its number.
    pub hull: f32,
    /// `geomtype`: the shape that it moves as.
    pub geomtype: f32,
    /// `impulse`: how wide a portal's hole is (FTEBI-21.12).
    pub impulse: f32,
}

impl FteBody {
    /// The dimensions that an entity is in when its program does not say: the first eight.
    pub(crate) const DIMENSIONS: i32 = 255;
}

impl Default for FteBody {
    fn default() -> Self {
        Self {
            skin: 0.0,
            dimension_solid: Self::DIMENSIONS,
            dimension_hit: Self::DIMENSIONS,
            hitcontentsmaski: 0,
            dphitcontentsmask: 0.0,
            hull: 0.0,
            geomtype: 0.0,
            impulse: 0.0,
        }
    }
}

/// `MOVE_*`: how a box is moved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct MoveFlags(i32);

impl MoveFlags {
    pub(crate) const NORMAL: Self = Self(0);
    /// Only brush models stop it.
    pub(crate) const NO_MONSTERS: Self = Self(1);
    /// Monsters are met with a box of 15 each way.
    const MISSILE: Self = Self(1 << 1);
    /// Together: only the world stops it.
    pub(crate) const WORLD_ONLY: Self = Self(Self::NO_MONSTERS.0 | Self::MISSILE.0);
    /// What the box of an entity stops goes on to the entity's model (FTEBI-46.1).
    const HIT_MODEL: Self = Self(1 << 2);
    /// Triggers that may be found stop it.
    const TRIGGERS: Self = Self(1 << 4);
    /// So does all else that may be found, linked or not.
    const EVERYTHING: Self = Self(1 << 5);
    /// What it meets is chained, and does not stop it.
    const CHAIN: Self = Self(1 << 7);
    /// `other` alone stops it.
    const OTHER_ONLY: Self = Self(1 << 8);
    /// The hull that the entity asks for is not used.
    pub(crate) const IGNORE_HULL: Self = Self(i32::MIN);

    /// The flags that a program passes to a builtin.
    pub(crate) fn of_program(flags: f32) -> Self {
        Self(float_to_int(flags)).with(Self::IGNORE_HULL)
    }

    pub(crate) const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    const fn has(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

impl From<MoveKind> for MoveFlags {
    fn from(kind: MoveKind) -> Self {
        match kind {
            // FTE keeps a swimmer in water where it is pushed, not where it is traced.
            MoveKind::Normal | MoveKind::Water => Self::NORMAL,
            MoveKind::NoMonsters => Self::NO_MONSTERS,
            MoveKind::Missile => Self::MISSILE,
            MoveKind::Phase => Self::WORLD_ONLY,
        }
    }
}

/// What a move through the world did.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Moved {
    pub(crate) impact: Impact,
    /// Each entity that it met and the one that its `chain` is to name, for a move that only asks
    /// for them.
    pub(crate) chained: Vec<(usize, usize)>,
}

/// An entity that may stop a move, or the one that moves.
#[derive(Clone, Copy, Debug)]
pub(super) struct Thing {
    number: usize,
    pub(super) solid: Solid,
    pub(super) body: Body,
    pub(super) fte: FteBody,
}

/// `moveclip_t`: one move past the entities.
struct MoveClip<'h, H: ?Sized> {
    host: &'h H,
    /// `boxmins` and `boxmaxs`: the box that the whole move sweeps.
    swept: Bounds,
    movement: Movement,
    /// `mins2` and `maxs2`: the moving box against a monster.
    monster_size: Bounds,
    flags: MoveFlags,
    /// `passedict`: the entity that moves; `None` for the world.
    pass: Option<Thing>,
    moved: Moved,
}

impl Thing {
    pub(super) fn of<H: Host + ?Sized>(host: &H, number: usize) -> Option<Self> {
        let body = host.body(number)?;
        Some(Self {
            number,
            solid: body.solid.truncated(),
            body,
            fte: host.fte_body(number),
        })
    }

    pub(super) const fn place(&self) -> Place {
        Place {
            origin: self.body.origin,
            angles: self.body.angles,
        }
    }

    /// The contents that stop it when it moves a box this wide (FTEBI-21.9).
    fn stops(&self, width: f32, world: &FteWorld) -> Contents {
        if self.fte.hitcontentsmaski != 0 {
            return Contents::from_bits(self.fte.hitcontentsmaski);
        }
        if self.fte.dphitcontentsmask != 0.0 {
            return Contents::of_darkplaces(float_to_int(self.fte.dphitcontentsmask));
        }
        let solid = Contents::WORLD_SOLID | Contents::BODY;
        match self.solid {
            Solid::SlideBox if self.body.flags & FL_MONSTER != 0 => solid | Contents::MONSTER_CLIP,
            Solid::SlideBox if width > 0.0 => solid | Contents::PLAYER_CLIP,
            Solid::Corpse if !world.has_corpses() => solid | Contents::CORPSE,
            Solid::SlideBox | Solid::Corpse | Solid::Trigger | Solid::BspTrigger => solid,
            Solid::Not
            | Solid::BBox
            | Solid::Bsp
            | Solid::Ladder
            | Solid::Portal
            | Solid::Other(_) => solid | Contents::CORPSE,
        }
    }

    /// `World_ClipMoveToEntity`: the move clipped to this alone (FTEBI-21.8), and then to its model
    /// when `flags` ask for that (FTEBI-46.1).
    fn clip<H: Host + ?Sized>(
        &self,
        host: &H,
        movement: &Movement,
        flags: MoveFlags,
    ) -> Result<Impact, CollisionError> {
        let collision = host.collision();
        let brushwork = collision.brushwork(self.body.modelindex);
        let has_model = match self.solid {
            Solid::Bsp | Solid::BspTrigger | Solid::Portal => true,
            Solid::Not
            | Solid::Trigger
            | Solid::BBox
            | Solid::SlideBox
            | Solid::Corpse
            | Solid::Ladder
            | Solid::Other(_) => false,
        };
        let fixed = if has_model && brushwork.is_none() {
            host.shown_model(self.number).filter(ShownModel::is_fixed)
        } else {
            None
        };
        let obstacle = match (brushwork, &fixed) {
            (Some(brushwork), _) if has_model => Obstacle::Model(brushwork),
            (_, Some(fixed)) => Obstacle::Shown(fixed),
            _ => Obstacle::Box(self.body.bounds),
        };
        let clip = |movement: &Movement| obstacle.clip(self.place(), movement);
        let world = collision.fte.as_ref();
        let filled = if self.solid == Solid::Corpse && world.is_some_and(FteWorld::has_corpses) {
            Some(Contents::CORPSE)
        } else {
            self.filled()
        };
        let mut impact = match filled {
            _ if self.solid == Solid::Portal => {
                // Only the mover's middle meets a model, but a box is met by all of it.
                let hole = obstacle.grown(movement.size);
                let point = Movement {
                    size: Bounds::at(Vec3::ZERO),
                    ..*movement
                };
                let mut impact = hole.clip(self.place(), &point)?;
                impact.trace.startsolid = false;
                impact
            }
            None => clip(movement)?,
            Some(filled) if movement.stops.meets(filled) => {
                let mut impact = clip(&Movement {
                    stops: Contents::ALL,
                    ..*movement
                })?;
                if impact.contents != Contents::EMPTY {
                    impact.contents = filled;
                }
                impact
            }
            Some(_) => Impact::clear(movement.end),
        };
        let is_box = match obstacle {
            Obstacle::Box(_) => self.solid != Solid::Portal,
            Obstacle::Model(_) | Obstacle::Shown(_) => false,
        };
        if flags.has(MoveFlags::HIT_MODEL) && is_box && impact.met_something() {
            let shown = host.shown_model(self.number);
            let model = match (&shown, brushwork) {
                (Some(shown), _) => Some(Obstacle::Shown(shown)),
                (None, Some(brushwork)) => Some(Obstacle::Model(brushwork)),
                (None, None) => None,
            };
            if let Some(model) = model {
                impact = model.clip(self.place(), movement)?;
            }
        }
        let trace = &mut impact.trace;
        if trace.fraction < 1.0 || trace.startsolid || trace.allsolid {
            trace.ent = Some(self.number);
        }
        Ok(impact)
    }

    /// What its `skin` fills it with, when that is below 0.
    fn filled(&self) -> Option<Contents> {
        (self.fte.skin < 0.0)
            .then(|| Contents::forced(LeafContents::from(float_to_int(self.fte.skin))))
    }
}

/// The first part of `World_LinkEdict`: puts entity `n` in the grid at its place. The box that it has
/// there is `None` for an entity that touches no trigger (FTEBI-21.6).
pub(super) fn link<H: Host + ?Sized>(host: &mut H, n: usize) -> Option<Bounds> {
    host.collision_mut().unlink(n);
    let body = host.body(n).filter(|body| n != 0 && !body.free)?;
    let solid = body.solid.truncated();
    let place = Place {
        origin: body.origin,
        angles: body.angles,
    };
    let space = match solid {
        Solid::Bsp => {
            let model = host.collision().model(body.modelindex);
            place.space_of(model.map_or(body.bounds, |model| model.bounds))
        }
        Solid::BspTrigger => place.space_of(body.bounds),
        Solid::Not
        | Solid::Trigger
        | Solid::BBox
        | Solid::SlideBox
        | Solid::Corpse
        | Solid::Ladder
        | Solid::Portal
        | Solid::Other(_) => body.bounds.moved(body.origin),
    };
    let space = space.grown(if body.flags & FL_ITEM != 0 {
        ITEM_REACH
    } else {
        Vec3::splat(1.0)
    });
    host.set_abs(n, space);
    let leafs = host.collision().leafs.touched_in_fte(space);
    host.collision_mut().set_leafs(n, leafs);
    if solid == Solid::Not && !host.links_nonsolid() {
        return None;
    }
    let list = match solid {
        Solid::Portal => GridList::Portals,
        Solid::Not
        | Solid::Trigger
        | Solid::BBox
        | Solid::SlideBox
        | Solid::Bsp
        | Solid::Corpse
        | Solid::Ladder
        | Solid::BspTrigger
        | Solid::Other(_) => GridList::Placed,
    };
    if let Some(world) = &mut host.collision_mut().fte {
        world.grid.insert(n, space, list);
    }
    (solid != Solid::Not).then_some(space)
}

/// `World_TouchAllLinks`: runs the touch of each trigger that entity `n`, whose box is `space`, is in,
/// the last linked first (FTEBI-21.7).
pub(crate) fn touch_all_links<H: Host + ?Sized>(
    host: &mut H,
    n: usize,
    space: Bounds,
) -> Result<(), CollisionError> {
    let is_trigger = |solid: Solid| matches!(solid.truncated(), Solid::Trigger | Solid::BspTrigger);
    let world = host.collision().fte.as_ref();
    let mut triggers = world.map_or_default(|world| world.grid.near(space));
    triggers.retain(|&trigger| {
        host.outline(trigger)
            .is_some_and(|trigger| is_trigger(trigger.solid) && trigger.abs.touches(space))
    });
    triggers.truncate(MOST_TOUCHED);
    for number in triggers.into_iter().rev() {
        // An earlier one may have moved either, or removed it.
        let (Some(trigger), Some(toucher)) = (Thing::of(host, number), Thing::of(host, n)) else {
            continue;
        };
        if trigger.body.free
            || trigger.body.touch == 0
            || !is_trigger(trigger.solid)
            || number == n
            || !toucher.body.abs.touches(trigger.body.abs)
            || toucher.fte.dimension_solid & trigger.fte.dimension_hit == 0
        {
            continue;
        }
        if trigger.solid == Solid::BspTrigger {
            let movement = Movement {
                start: toucher.body.origin,
                end: toucher.body.origin,
                size: toucher.body.bounds,
                stops: Contents::WORLD_SOLID,
                hull: 0,
                shape: MoverShape::of_entity(toucher.fte.geomtype),
            };
            if !trigger
                .clip(host, &movement, MoveFlags::NORMAL)?
                .trace
                .startsolid
            {
                continue;
            }
        }
        host.touch(number, n)?;
        if host.body(n).is_none_or(|body| body.free) {
            break;
        }
    }
    Ok(())
}

/// `World_Move`: a box moved from `start` to `end` for entity `mover`, 0 for the world
/// (FTEBI-21.9 to 21.13).
pub(crate) fn world_move<H: Host + ?Sized>(
    host: &H,
    (start, mins, maxs, end): (Vec3, Vec3, Vec3, Vec3),
    flags: MoveFlags,
    mover: usize,
) -> Result<Moved, CollisionError> {
    world_move_past(host, (start, mins, maxs, end), flags, mover, None)
}

/// As [`world_move`], with the contents that stop the box, when they are not those that the
/// entity's own fields say.
pub(crate) fn world_move_past<H: Host + ?Sized>(
    host: &H,
    (start, mins, maxs, end): (Vec3, Vec3, Vec3, Vec3),
    flags: MoveFlags,
    mover: usize,
    stops: Option<Contents>,
) -> Result<Moved, CollisionError> {
    let thing = |number| Thing::of(host, number).ok_or(CollisionError::PushWithoutBsp);
    let world = host
        .collision()
        .fte
        .as_ref()
        .ok_or(CollisionError::PushWithoutBsp)?;
    let mover = thing(mover)?;
    let size = Bounds::new(mins, maxs);
    let hull = if flags.has(MoveFlags::IGNORE_HULL) {
        0
    } else {
        whole(mover.fte.hull).unwrap_or(0)
    };
    let movement = Movement {
        start,
        end,
        size,
        stops: stops.unwrap_or_else(|| mover.stops(maxs.x() - mins.x(), world)),
        hull,
        shape: MoverShape::of_entity(mover.fte.geomtype),
    };
    let only = if flags.has(MoveFlags::OTHER_ONLY) {
        host.other()
    } else {
        0
    };
    let moved = Moved {
        impact: thing(only)?.clip(host, &movement, flags)?,
        chained: Vec::new(),
    };
    if flags.has(MoveFlags::OTHER_ONLY) || flags.has(MoveFlags::WORLD_ONLY) {
        return Ok(moved);
    }
    let monster_size = if flags.has(MoveFlags::MISSILE) {
        Bounds::at(Vec3::ZERO).grown(Vec3::splat(MISSILE_BOX))
    } else {
        size
    };
    // World_MoveBounds
    let line = Bounds::between(start, end);
    let swept = Bounds::new(
        line.mins() + monster_size.mins() - Vec3::splat(1.0),
        line.maxs() + monster_size.maxs() + Vec3::splat(1.0),
    );
    let mut clip = MoveClip {
        host,
        swept,
        // Hexen II needs the hull that the mover asks for to be the map's alone.
        movement: Movement {
            hull: 0,
            ..movement
        },
        monster_size,
        flags,
        pass: (mover.number != 0).then_some(mover),
        moved,
    };
    if flags.has(MoveFlags::EVERYTHING) {
        clip.clip_to_everything(world)?;
    } else {
        for touch in world.grid.near(swept) {
            clip.clip_to_linked(touch)?;
        }
        for &touch in world.grid.portals() {
            clip.clip_to_linked(touch)?;
        }
    }
    Ok(clip.moved)
}

impl<H: Host + ?Sized> MoveClip<'_, H> {
    /// `World_ClipToEverything`: the move clipped to every entity there is, linked or not
    /// (FTEBI-21.13).
    fn clip_to_everything(&mut self, world: &FteWorld) -> Result<(), CollisionError> {
        for number in 1.. {
            let Some(touch) = Thing::of(self.host, number) else {
                break;
            };
            let is_hidden = match touch.solid {
                Solid::Not | Solid::Trigger | Solid::BspTrigger => {
                    touch.body.flags & FL_FINDABLE_NONSOLID == 0
                }
                Solid::BBox
                | Solid::SlideBox
                | Solid::Bsp
                | Solid::Corpse
                | Solid::Ladder
                | Solid::Portal
                | Solid::Other(_) => false,
            };
            let is_passed = self.flags.has(MoveFlags::NO_MONSTERS) && touch.solid != Solid::Bsp;
            // Corpses and what slides go through each other.
            let is_through = world.has_corpses()
                && self.pass.is_some_and(|pass| {
                    matches!(
                        (pass.solid, touch.solid),
                        (Solid::Corpse, Solid::SlideBox | Solid::Corpse)
                            | (Solid::SlideBox, Solid::Corpse)
                    )
                });
            if !(touch.body.free || is_hidden || is_passed || is_through) {
                self.clip_to_thing(&touch)?;
            }
        }
        Ok(())
    }

    /// The first part of `World_ClipToLinks` for one entity: whether its `solid` lets it stop a move
    /// of this kind.
    fn clip_to_linked(&mut self, number: usize) -> Result<(), CollisionError> {
        let Some(outline) = self.host.outline(number) else {
            return Ok(());
        };
        if !self.swept.touches(outline.abs) {
            return Ok(());
        }
        let is_looked_for = match outline.solid.truncated() {
            Solid::Not => false,
            Solid::Trigger | Solid::BspTrigger | Solid::Ladder => {
                self.flags.has(MoveFlags::TRIGGERS) && !self.flags.has(MoveFlags::NO_MONSTERS)
            }
            Solid::Bsp | Solid::Portal => true,
            Solid::BBox | Solid::SlideBox | Solid::Corpse | Solid::Other(_) => {
                !self.flags.has(MoveFlags::NO_MONSTERS)
            }
        };
        if !is_looked_for {
            return Ok(());
        }
        let Some(touch) = Thing::of(self.host, number) else {
            return Ok(());
        };
        match touch.solid {
            Solid::Trigger | Solid::BspTrigger | Solid::Ladder
                if touch.body.flags & FL_FINDABLE_NONSOLID == 0 =>
            {
                Ok(())
            }
            Solid::Not
            | Solid::Trigger
            | Solid::BspTrigger
            | Solid::Ladder
            | Solid::BBox
            | Solid::SlideBox
            | Solid::Bsp
            | Solid::Corpse
            | Solid::Portal
            | Solid::Other(_) => self.clip_to_thing(&touch),
        }
    }

    /// The rest of `World_ClipToLinks` for one entity: whether it is where the move goes and not
    /// the mover's own, and then the move clipped to it (FTEBI-21.10, FTEBI-21.11).
    fn clip_to_thing(&mut self, touch: &Thing) -> Result<(), CollisionError> {
        if !self.swept.touches(touch.body.abs) {
            return Ok(());
        }
        if let Some(pass) = &self.pass
            && (touch.number == pass.number
                || pass.fte.dimension_hit & touch.fte.dimension_solid == 0
                || (pass.body.size.x() != 0.0 && touch.body.size.x() == 0.0)
                || touch.body.owner == Some(pass.number)
                || pass.body.owner == Some(touch.number))
        {
            return Ok(());
        }
        let Movement {
            start, end, size, ..
        } = self.movement;
        if touch.solid == Solid::Portal {
            let hole = Hole::for_things(touch.place(), touch.fte.impulse);
            let trace = &mut self.moved.impact.trace;
            if hole.lengthen(trace, (start, end), size) {
                trace.ent = Some(touch.number);
            }
        }
        let size = if touch.body.flags & FL_MONSTER != 0 {
            self.monster_size
        } else {
            size
        };
        let movement = Movement {
            size,
            ..self.movement
        };
        let met = touch.clip(self.host, &movement, self.flags)?;
        self.join(touch.number, &met);
        Ok(())
    }

    /// The move also met entity `number`.
    fn join(&mut self, number: usize, met: &Impact) {
        let impact = &mut self.moved.impact;
        let before = impact.trace;
        if met.trace.fraction < before.fraction {
            if self.flags.has(MoveFlags::CHAIN) {
                self.moved.chained.push((number, before.ent.unwrap_or(0)));
                impact.trace.ent = Some(number);
                return;
            }
            *impact = Impact {
                trace: Trace {
                    startsolid: met.trace.startsolid || before.startsolid,
                    allsolid: met.trace.allsolid || before.allsolid,
                    ..met.trace
                },
                ..*met
            };
        } else if met.trace.startsolid || met.trace.allsolid {
            impact.trace.startsolid |= met.trace.startsolid;
            impact.trace.allsolid |= met.trace.allsolid;
            impact.contents |= met.contents;
            #[expect(
                clippy::float_cmp,
                reason = "spec FTEBI-21.11: FTE compares the fractions"
            )]
            let is_as_far = met.trace.fraction == before.fraction;
            if before.ent.is_none() || is_as_far {
                impact.trace.ent = Some(number);
            }
        }
    }
}

/// `World_PointContentsAllBSPs`: what the map and the brush models that stand in it have at `point`
/// (FTEBI-21.14).
pub(crate) fn all_contents<H: Host + ?Sized>(
    host: &H,
    point: Vec3,
) -> Result<Contents, CollisionError> {
    let collision = host.collision();
    let mut contents = collision.map_contents(point)?;
    let world = collision.fte.as_ref();
    let near = world.map_or_default(|world| world.grid.near(Bounds::at(point)));
    for number in near {
        let is_there = host.outline(number).is_some_and(|outline| {
            outline.solid.truncated() == Solid::Bsp && outline.abs.holds(point)
        });
        if let Some(touch) = Thing::of(host, number).filter(|_| is_there)
            && let Some(brushwork) = collision.brushwork(touch.body.modelindex)
        {
            let own = brushwork.contents_at(touch.place(), point)?;
            contents |= match touch.filled() {
                Some(filled) if own != Contents::EMPTY => filled,
                Some(_) | None => own,
            };
        }
    }
    Ok(contents)
}

/// What a player swims in at `point`: the map's liquid, a brush model's too for FTE, or nothing
/// (PHYS-8.4, FTEBI-21.14).
pub(crate) fn liquid_at<H: Host + ?Sized>(
    host: &H,
    point: Vec3,
) -> Result<Option<i32>, CollisionError> {
    let collision = host.collision();
    if collision.fte.is_some() {
        return Ok(all_contents(host, point)?.liquid());
    }
    let contents = collision.point_contents(point)?;
    Ok((contents <= CONTENTS_WATER).then_some(contents))
}

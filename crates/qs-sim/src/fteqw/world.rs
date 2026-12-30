// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/world.c, World_LinkEdict, World_TouchAllLinks, World_ClipMoveToEntity, World_PortalCSG, World_ClipToLinks, World_ClipToEverything, World_ContentsOfLinks, World_PointContentsWorldOnly, World_PointContentsAllBSPs, World_TestEntityPosition, World_MoveBounds, World_Move, World_ClipToNetwork

//! FTEQW's world: entities linked into it, and boxes moved through it (FTEBI-21).
//!
//! It differs from id's in what stops a move, which is a set of contents that an entity can name;
//! in brush models that are turned, or are liquids; and in portals.

use std::rc::Rc;

use qc_progs::Game;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{float_to_int, int_to_float};
use qs_units::{Bounds, Vec3};

use super::ModelIndex;
use super::brushes::MoverShape;
use super::client_program::SentShape;
use super::contents::{Contents, LeafContents};
use super::model_hits::ShownModel;
use super::surfaces::Surfaces;
use super::trace::{Brushwork, Hole, Impact, Movement, Obstacle, Place};
use crate::collision::grid::GridList;
use crate::collision::{FL_ITEM, FL_MONSTER, Host, HullSet, MoveKind, Trace, whole};
use crate::server::ServerCall;

/// `FL_FINDABLE_NONSOLID`: what may be found though it is not solid.
const FL_FINDABLE_NONSOLID: i32 = 1 << 14;
/// The most triggers one entity touches at once.
const MOST_TOUCHED: usize = 2048;
/// How far an item's box is widened along x and y.
const ITEM_REACH: Vec3 = Vec3::new(15.0, 15.0, 1.0);
/// The box a missile is clipped against monsters with, each way.
const MISSILE_BOX: f32 = 15.0;

const SOLID_NOT: i32 = 0;
const SOLID_TRIGGER: i32 = 1;
const SOLID_BBOX: i32 = 2;
const SOLID_SLIDEBOX: i32 = 3;
const SOLID_BSP: i32 = 4;
const SOLID_CORPSE: i32 = 5;
const SOLID_LADDER: i32 = 20;
const SOLID_PORTAL: i32 = 21;
const SOLID_BSPTRIGGER: i32 = 22;

/// An entity's `solid`, of those that the world tells apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Solidity {
    Not,
    Trigger,
    SlideBox,
    Bsp,
    /// `SOLID_CORPSE`, which is `SOLID_PHASEH2` in Hexen II.
    Corpse,
    Ladder,
    Portal,
    BspTrigger,
    Box,
    /// Any other, which the world takes as a box too.
    Other,
}

impl From<f32> for Solidity {
    fn from(solid: f32) -> Self {
        match float_to_int(solid) {
            SOLID_NOT => Self::Not,
            SOLID_TRIGGER => Self::Trigger,
            SOLID_BBOX => Self::Box,
            SOLID_SLIDEBOX => Self::SlideBox,
            SOLID_BSP => Self::Bsp,
            SOLID_CORPSE => Self::Corpse,
            SOLID_LADDER => Self::Ladder,
            SOLID_PORTAL => Self::Portal,
            SOLID_BSPTRIGGER => Self::BspTrigger,
            _ => Self::Other,
        }
    }
}

impl Solidity {
    /// `SOLID_ISTRIGGER`: what is touched and stops nothing.
    const fn is_trigger(self) -> bool {
        matches!(self, Self::Trigger | Self::BspTrigger | Self::Ladder)
    }

    /// Whether it is as its model is, where it has a brush model.
    const fn has_model(self) -> bool {
        matches!(self, Self::Bsp | Self::BspTrigger | Self::Portal)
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
    pub(crate) const MISSILE: Self = Self(1 << 1);
    /// A model itself stops it, and not the box around it.
    const HIT_MODEL: Self = Self(1 << 2);
    /// Together: only the world stops it.
    pub(super) const WORLD_ONLY: Self = Self(Self::NO_MONSTERS.0 | Self::MISSILE.0);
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

    /// The flags a program passes.
    pub(crate) fn from_float(flags: f32) -> Self {
        Self(float_to_int(flags))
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
            MoveKind::Phase => Self::NO_MONSTERS.with(Self::MISSILE),
        }
    }
}

/// What the world reads of an entity that may stop a move.
#[derive(Clone, Copy, Debug)]
struct Thing {
    solid: Solidity,
    place: Place,
    bounds: Bounds,
    modelindex: f32,
    /// `skin`, which says what a brush model is filled with when it is below 0.
    skin: f32,
}

/// `moveclip_t`: one move past the entities.
struct MoveClip {
    /// `boxmins` and `boxmaxs`: the box that the whole move sweeps.
    swept: Bounds,
    movement: Movement,
    /// `mins2` and `maxs2`: the moving box against a monster.
    monster_size: Bounds,
    impact: Impact,
    flags: MoveFlags,
    /// `passedict`: the entity that moves; `None` for the world.
    pass: Option<Passing>,
}

/// What a move reads of the entity that moves.
#[derive(Clone, Copy)]
struct Passing {
    entity: usize,
    solid: Solidity,
    owner: usize,
    dimension_hit: i32,
    /// `size[0]`.
    width: f32,
}

impl ServerCall<'_, '_, '_> {
    /// `dimension_solid` or `dimension_hit`, which every entity of a program without them has the
    /// first eight of.
    pub(super) fn dimension(&self, n: usize, name: &str) -> i32 {
        const ALL: i32 = 255;
        self.progs_field(n, name)
            .map_or(ALL, |dimensions| float_to_int(dimensions.as_f32()))
    }

    pub(super) fn solidity(&self, n: usize) -> Solidity {
        Solidity::from(self.float(n, "solid"))
    }

    /// The box in the world that an entity was last linked with.
    pub(super) fn space(&self, n: usize) -> Bounds {
        Bounds::new(self.vector(n, "absmin"), self.vector(n, "absmax"))
    }

    pub(super) fn size_of(&self, n: usize) -> Bounds {
        Bounds::new(self.vector(n, "mins"), self.vector(n, "maxs"))
    }

    fn thing(&self, n: usize) -> Thing {
        Thing {
            solid: self.solidity(n),
            place: Place {
                origin: self.vector(n, "origin"),
                angles: self.angles(n, "angles"),
            },
            bounds: self.size_of(n),
            modelindex: self.float(n, "modelindex"),
            skin: self.float(n, "skin"),
        }
    }

    /// `w->usesolidcorpse`: whether 5 is a corpse and not Hexen II's `SOLID_PHASEH2`.
    fn has_corpses(&self) -> bool {
        match self.game() {
            Game::Quake | Game::QuakeWorld => true,
            Game::Hexen2 => false,
        }
    }

    /// `World_LinkEdict`: puts entity `n` in the grid at its place (FTEBI-21.6).
    pub(crate) fn link_fteqw(&mut self, n: usize) {
        self.server.collision.unlink(n);
        if n == 0 || self.is_free(n) {
            return;
        }
        let solid = self.solidity(n);
        let mut size = self.size_of(n);
        if solid == Solidity::Bsp
            && let Some(index) = ModelIndex::of(self.float(n, "modelindex"))
            && let Some(model) = self.server.collision.model_at(index)
        {
            size = model.bounds;
        }
        let origin = self.vector(n, "origin");
        let angles = self.angles(n, "angles");
        let mut space = match solid {
            Solidity::Bsp | Solidity::BspTrigger => Place { origin, angles }.space_of(size),
            _ => size.moved(origin),
        };
        let item = self.flags(n) & FL_ITEM != 0;
        space = space.grown(if item { ITEM_REACH } else { Vec3::splat(1.0) });
        self.set_abs(n, space);
        let links_nonsolid = self.setting_named("sv_gameplayfix_nolinknonsolid", 1.0) != 0.0;
        let collision = &mut self.server.collision;
        collision.find_leafs(n, space);
        if solid == Solidity::Not && !links_nonsolid {
            return;
        }
        let list = match solid {
            Solidity::Portal => GridList::Portals,
            _ => GridList::Placed,
        };
        if let Some(grid) = &mut collision.grid {
            grid.insert(n, space, list);
        }
    }

    /// The entities in the grid whose boxes may be in `space`.
    pub(super) fn near(&self, space: Bounds) -> Vec<usize> {
        let grid = self.server.collision.grid.as_ref();
        grid.map_or_default(|grid| grid.near(space))
    }

    /// The portals, wherever they are.
    pub(super) fn portals(&self) -> Vec<usize> {
        let grid = self.server.collision.grid.as_ref();
        grid.map_or_default(|grid| grid.portals().to_vec())
    }

    /// `World_TouchAllLinks`: runs the touch of each trigger entity `n` is in, the last linked
    /// first (FTEBI-21.7).
    pub(crate) fn touch_triggers(&mut self, n: usize) -> Result<(), RunError> {
        let space = self.space(n);
        let mut triggers = self.near(space);
        triggers.retain(|&touch| {
            matches!(
                self.solidity(touch),
                Solidity::Trigger | Solidity::BspTrigger
            ) && self.space(touch).touches(space)
        });
        triggers.truncate(MOST_TOUCHED);
        for touch in triggers.into_iter().rev() {
            // "make sure nothing moved it away"
            let solid = self.solidity(touch);
            if self.is_free(touch)
                || self.entity_raw(touch, "touch") == 0
                || !matches!(solid, Solidity::Trigger | Solidity::BspTrigger)
                || touch == n
                || !self.space(n).touches(self.space(touch))
                || self.dimension(n, "dimension_solid") & self.dimension(touch, "dimension_hit")
                    == 0
            {
                continue;
            }
            if solid == Solidity::BspTrigger {
                let origin = self.vector(n, "origin");
                let movement = Movement {
                    start: origin,
                    end: origin,
                    size: self.size_of(n),
                    stops: Contents::WORLD_SOLID,
                    hull: 0,
                    shape: self.shape_of(n),
                };
                if !self
                    .clip_to(touch, &movement, MoveFlags::NORMAL)?
                    .trace
                    .startsolid
                {
                    continue;
                }
            }
            self.touch(touch, n).map_err(|error| self.error(error))?;
            if self.is_free(n) {
                break;
            }
        }
        Ok(())
    }

    /// The hulls and the model of an entity's brush model.
    pub(super) fn brushes(&self, modelindex: f32) -> Option<Obstacle<'_>> {
        let collision = &self.server.collision;
        let index = ModelIndex::of(modelindex)?;
        let model = collision.model_at(index)?;
        Some(Obstacle::Model(Brushwork {
            set: collision.sets().get(model.set)?,
            model,
            solids: (self.server.surfaces.get(index)).and_then(Surfaces::solids),
            added: self.server.fteqw.brushes.get(&index),
        }))
    }

    /// The shape that entity `n` moves as.
    pub(super) fn shape_of(&self, n: usize) -> MoverShape {
        MoverShape::of_entity(self.extra(n, "geomtype"))
    }

    /// The number of the map's own model. Only a client's program may have another as its world.
    pub(super) fn world_model(&self) -> f32 {
        let client = self.server.fteqw.client.as_ref();
        client.map_or(1.0, |side| side.world.model)
    }

    /// The map's hulls.
    pub(super) fn map_hulls(&self) -> Option<&HullSet> {
        let collision = &self.server.collision;
        let index = ModelIndex::of(self.world_model())?;
        let model = collision.model_at(index)?;
        collision.sets().get(model.set)
    }

    /// `World_ClipMoveToEntity`: the move clipped to entity `n` alone (FTEBI-21.8), and then to
    /// its model itself when `flags` ask for that (FTEBI-46.1).
    fn clip_to(
        &mut self,
        n: usize,
        movement: &Movement,
        flags: MoveFlags,
    ) -> Result<Impact, RunError> {
        let thing = self.thing(n);
        let has_model = thing.solid.has_model();
        let is_brush = has_model && self.brushes(thing.modelindex).is_some();
        let fixed = if has_model && !is_brush {
            self.shown_model(n)?.filter(ShownModel::is_fixed)
        } else {
            None
        };
        let is_box = !is_brush && fixed.is_none();
        let impact = self.clip_to_thing(&thing, movement, fixed)?;
        let mut impact = if flags.has(MoveFlags::HIT_MODEL)
            && is_box
            && thing.solid != Solidity::Portal
            && impact.met_something()
        {
            self.clip_to_model(n, movement)?.unwrap_or(impact)
        } else {
            impact
        };
        if impact.met_something() || impact.trace.allsolid {
            impact.trace.ent = Some(n);
        }
        Ok(impact)
    }

    /// The move clipped to the model of entity `n`, whatever its `solid` is; `None` when it has
    /// none that can stop a move.
    fn clip_to_model(&mut self, n: usize, movement: &Movement) -> Result<Option<Impact>, RunError> {
        let shown = self
            .shown_model(n)?
            .map(|shown| Obstacle::Shown(Rc::new(shown)));
        let thing = self.thing(n);
        let obstacle = shown.or_else(|| self.brushes(thing.modelindex));
        let impact = obstacle.map(|obstacle| obstacle.clip(thing.place, movement));
        impact.transpose().map_err(|error| self.error(error))
    }

    /// The move clipped to a thing, to its `fixed` model when it has one.
    fn clip_to_thing(
        &self,
        thing: &Thing,
        movement: &Movement,
        fixed: Option<ShownModel>,
    ) -> Result<Impact, RunError> {
        let model = (thing.solid.has_model())
            .then(|| self.brushes(thing.modelindex))
            .flatten();
        let obstacle = (fixed.map(|fixed| Obstacle::Shown(Rc::new(fixed))).or(model))
            .unwrap_or(Obstacle::Box(thing.bounds));
        let clip = |movement: &Movement| {
            obstacle
                .clip(thing.place, movement)
                .map_err(|error| self.error(error))
        };
        let corpse = thing.solid == Solidity::Corpse && self.has_corpses();
        Ok(if thing.solid == Solidity::Portal {
            let point = Movement {
                size: Bounds::at(Vec3::ZERO),
                hull: 0,
                ..*movement
            };
            let mut impact = clip(&point)?;
            impact.trace.startsolid = false;
            impact
        } else if corpse || thing.skin < 0.0 {
            let filled = if corpse {
                Contents::CORPSE
            } else {
                Contents::forced(LeafContents::from(float_to_int(thing.skin)))
            };
            if movement.stops.meets(filled) {
                let whatever = Movement {
                    stops: Contents::ALL,
                    ..*movement
                };
                let mut impact = clip(&whatever)?;
                if impact.contents != Contents::EMPTY {
                    impact.contents = filled;
                }
                impact
            } else {
                Impact::clear(movement.end)
            }
        } else {
            clip(movement)?
        })
    }

    /// The contents that stop entity `n`, moving a box this wide (FTEBI-21.9).
    fn stops(&self, n: usize, width: f32) -> Contents {
        let named = self
            .progs_field(n, "hitcontentsmaski")
            .map_or(0, Slot::as_i32);
        if named != 0 {
            return Contents::from_bits(named);
        }
        let darkplaces = self.extra(n, "dphitcontentsmask");
        if darkplaces != 0.0 {
            return Contents::of_darkplaces(float_to_int(darkplaces));
        }
        let solid = Contents::WORLD_SOLID | Contents::BODY;
        match self.solidity(n) {
            Solidity::SlideBox if self.flags(n) & FL_MONSTER != 0 => solid | Contents::MONSTER_CLIP,
            Solidity::SlideBox if width > 0.0 => solid | Contents::PLAYER_CLIP,
            Solidity::Corpse if !self.has_corpses() => solid | Contents::CORPSE,
            Solidity::SlideBox | Solidity::Corpse | Solidity::Trigger | Solidity::BspTrigger => {
                solid
            }
            Solidity::Not
            | Solidity::Bsp
            | Solidity::Ladder
            | Solidity::Portal
            | Solidity::Box
            | Solidity::Other => solid | Contents::CORPSE,
        }
    }

    /// `World_Move`: a box moved from `start` to `end`, for entity `n` (FTEBI-21.9 to 21.13).
    pub(crate) fn world_move(
        &mut self,
        line: (Vec3, Vec3, Vec3, Vec3),
        flags: MoveFlags,
        n: usize,
    ) -> Result<Impact, RunError> {
        let (_, mins, maxs, _) = line;
        self.world_move_past(line, flags, n, self.stops(n, maxs.x() - mins.x()))
    }

    /// The same, stopped by the contents `stops` and not those that the entity names.
    pub(super) fn world_move_past(
        &mut self,
        (start, mins, maxs, end): (Vec3, Vec3, Vec3, Vec3),
        flags: MoveFlags,
        n: usize,
        stops: Contents,
    ) -> Result<Impact, RunError> {
        let size = Bounds::new(mins, maxs);
        let hull = if flags.has(MoveFlags::IGNORE_HULL) {
            0
        } else {
            whole(self.extra(n, "hull")).unwrap_or(0)
        };
        let movement = Movement {
            start,
            end,
            size,
            stops,
            hull,
            shape: self.shape_of(n),
        };
        if flags.has(MoveFlags::OTHER_ONLY) {
            let other = self.edict_of(self.global("other").as_i32());
            return self.clip_to(other, &movement, flags);
        }
        let impact = self.clip_to(0, &movement, MoveFlags::NORMAL)?;
        if flags.has(MoveFlags::WORLD_ONLY) {
            return Ok(impact);
        }
        let monster_size = if flags.has(MoveFlags::MISSILE) {
            Bounds::at(Vec3::ZERO).grown(Vec3::splat(MISSILE_BOX))
        } else {
            size
        };
        let pass = (n != 0).then(|| Passing {
            entity: n,
            solid: self.solidity(n),
            owner: self.entity(n, "owner"),
            dimension_hit: self.dimension(n, "dimension_hit"),
            width: self.vector(n, "size").x(),
        });
        // World_MoveBounds
        let line = Bounds::between(start, end);
        let swept = Bounds::new(
            line.mins() + monster_size.mins() - Vec3::splat(1.0),
            line.maxs() + monster_size.maxs() + Vec3::splat(1.0),
        );
        let mut clip = MoveClip {
            swept,
            // Hexen II needs the hull that the mover asks for to be the map's alone.
            movement: Movement {
                hull: 0,
                ..movement
            },
            monster_size,
            impact,
            flags,
            pass,
        };
        self.clip_to_entities(&mut clip)?;
        self.clip_to_sent(&mut clip)?;
        Ok(clip.impact)
    }

    /// The move clipped to the program's own entities.
    fn clip_to_entities(&mut self, clip: &mut MoveClip) -> Result<(), RunError> {
        if clip.flags.has(MoveFlags::EVERYTHING) {
            let count = self.vm.machine_view().edicts().num_edicts();
            for touch in 1..count {
                if !self.is_free(touch) && self.may_be_found(clip, touch) {
                    self.clip_against(clip, touch)?;
                }
            }
            return Ok(());
        }
        for touch in self.near(clip.swept) {
            if self.may_be_hit(clip, touch) {
                self.clip_against(clip, touch)?;
            }
        }
        for touch in self.portals() {
            if self.may_be_hit(clip, touch) {
                self.clip_against(clip, touch)?;
            }
        }
        Ok(())
    }

    /// `World_ClipToNetwork`: the move of a client's program clipped to the brush models among the
    /// server's entities (CSM-12.4).
    fn clip_to_sent(&mut self, clip: &mut MoveClip) -> Result<(), RunError> {
        let Some(side) = &self.server.fteqw.client else {
            return Ok(());
        };
        if clip.flags.has(MoveFlags::CHAIN) || side.frame.solids.is_empty() {
            return Ok(());
        }
        let solids = Rc::clone(&side.frame.solids);
        let skipped = match clip.pass {
            Some(pass) if pass.dimension_hit & 1 == 0 => return Ok(()),
            Some(pass) => float_to_int(self.extra(pass.entity, "entnum")),
            None => 0,
        };
        for sent in solids.iter().filter(|sent| sent.number() != skipped) {
            let SentShape::Model(model) = sent.shape else {
                continue;
            };
            let filled = match LeafContents::from(float_to_int(sent.skin)) {
                LeafContents::Stripped | LeafContents::Unknown => None,
                leaf => Some(Contents::forced(leaf)),
            };
            if filled.is_some_and(|filled| !clip.movement.stops.meets(filled)) {
                continue;
            }
            let shown = self.model_numbered(model, sent.angles)?;
            let shown = shown.map(|shown| Obstacle::Shown(Rc::new(shown)));
            let Some(obstacle) = self.brushes(int_to_float(model)).or(shown) else {
                continue;
            };
            let place = Place {
                origin: sent.origin,
                angles: sent.angles,
            };
            let bounds = obstacle.bounds().unwrap_or(Bounds::at(Vec3::ZERO));
            if !clip.swept.touches(place.space_of(bounds)) {
                continue;
            }
            let mut impact =
                (obstacle.clip(place, &clip.movement)).map_err(|error| self.error(error))?;
            impact.contents = filled.unwrap_or(impact.contents);
            clip.impact.join_sent(impact, sent.entity);
        }
        Ok(())
    }

    /// Whether the kind of the move and what entity `touch` is let it stop the move, among those
    /// that are linked.
    fn may_be_hit(&self, clip: &MoveClip, touch: usize) -> bool {
        let solid = self.solidity(touch);
        if solid == Solidity::Not {
            return false;
        }
        if solid.is_trigger()
            && !(clip.flags.has(MoveFlags::TRIGGERS)
                && self.flags(touch) & FL_FINDABLE_NONSOLID != 0)
        {
            return false;
        }
        !clip.flags.has(MoveFlags::NO_MONSTERS) || matches!(solid, Solidity::Bsp | Solidity::Portal)
    }

    /// The same among every entity there is, for a move that asks for them all.
    fn may_be_found(&self, clip: &MoveClip, touch: usize) -> bool {
        let solid = self.solidity(touch);
        if matches!(
            solid,
            Solidity::Not | Solidity::Trigger | Solidity::BspTrigger
        ) && self.flags(touch) & FL_FINDABLE_NONSOLID == 0
        {
            return false;
        }
        if clip.flags.has(MoveFlags::NO_MONSTERS) && solid != Solidity::Bsp {
            return false;
        }
        let Some(pass) = clip.pass.filter(|_| self.has_corpses()) else {
            return true;
        };
        !matches!(
            (pass.solid, solid),
            (Solidity::Corpse, Solidity::SlideBox | Solidity::Corpse)
                | (Solidity::SlideBox, Solidity::Corpse)
        )
    }

    /// The rest of `World_ClipToLinks` for one entity: whether it is where the move goes and not
    /// the mover's own, and then the move clipped to it.
    fn clip_against(&mut self, clip: &mut MoveClip, touch: usize) -> Result<(), RunError> {
        if let Some(pass) = clip.pass
            && (touch == pass.entity
                || pass.dimension_hit & self.dimension(touch, "dimension_solid") == 0)
        {
            return Ok(());
        }
        if !clip.swept.touches(self.space(touch)) {
            return Ok(());
        }
        if let Some(pass) = clip.pass
            && ((pass.width != 0.0 && self.vector(touch, "size").x() == 0.0)
                || self.entity(touch, "owner") == pass.entity
                || pass.owner == touch)
        {
            return Ok(());
        }
        if self.solidity(touch) == Solidity::Portal {
            self.portal_hole(touch, clip);
        }
        let mut movement = clip.movement;
        if self.flags(touch) & FL_MONSTER != 0 {
            movement.size = clip.monster_size;
        }
        let impact = self.clip_to(touch, &movement, clip.flags)?;
        let before = clip.impact.trace;
        if impact.trace.fraction < before.fraction {
            if clip.flags.has(MoveFlags::CHAIN) {
                self.set_entity(touch, "chain", before.ent.unwrap_or(0));
                clip.impact.trace.ent = Some(touch);
                return Ok(());
            }
            clip.impact = Impact {
                trace: Trace {
                    startsolid: impact.trace.startsolid || before.startsolid,
                    allsolid: impact.trace.allsolid || before.allsolid,
                    ent: Some(touch),
                    ..impact.trace
                },
                ..impact
            };
        } else if impact.trace.startsolid || impact.trace.allsolid {
            let trace = &mut clip.impact.trace;
            trace.startsolid |= impact.trace.startsolid;
            trace.allsolid |= impact.trace.allsolid;
            clip.impact.contents |= impact.contents;
            #[expect(
                clippy::float_cmp,
                reason = "spec FTEBI-21.11: FTE compares the fractions"
            )]
            let as_far = impact.trace.fraction == before.fraction;
            if before.ent.is_none() || as_far {
                clip.impact.trace.ent = Some(touch);
            }
        }
        Ok(())
    }

    /// `World_PortalCSG`: a move that something behind `portal` stopped goes on to the edge of
    /// the portal's hole, which is as wide as its `impulse` (FTEBI-21.12).
    fn portal_hole(&self, portal: usize, clip: &mut MoveClip) {
        let Movement {
            start, end, size, ..
        } = clip.movement;
        let place = Place {
            origin: self.vector(portal, "origin"),
            angles: self.angles(portal, "angles"),
        };
        let hole = Hole::for_things(place, self.float(portal, "impulse"));
        if hole.lengthen(&mut clip.impact.trace, (start, end), size) {
            clip.impact.trace.ent = Some(portal);
        }
    }

    /// `World_TestEntityPosition`: what entity `n` is stuck in where it is.
    pub(crate) fn stuck_in(&mut self, n: usize) -> Result<Option<usize>, RunError> {
        let kind = match self.solidity(n) {
            Solidity::Not | Solidity::Trigger | Solidity::BspTrigger => MoveFlags::NO_MONSTERS,
            _ => MoveFlags::NORMAL,
        };
        let (origin, size) = (self.vector(n, "origin"), self.size_of(n));
        let trace = self
            .world_move((origin, size.mins(), size.maxs(), origin), kind, n)?
            .trace;
        Ok((trace.startsolid || trace.allsolid).then(|| trace.ent.unwrap_or(0)))
    }

    /// `World_PointContentsWorldOnly`: what the map has at `point` (FTEBI-21.14).
    pub(crate) fn map_contents(&self, point: Vec3) -> Result<Contents, RunError> {
        let nowhere = Place {
            origin: Vec3::ZERO,
            angles: Vec3::ZERO.get(),
        };
        self.model_contents(self.world_model(), nowhere, point)
    }

    pub(super) fn model_contents(
        &self,
        modelindex: f32,
        place: Place,
        point: Vec3,
    ) -> Result<Contents, RunError> {
        let Some(Obstacle::Model(brushwork)) = self.brushes(modelindex) else {
            return Ok(Contents::EMPTY);
        };
        brushwork
            .contents_at(place, point)
            .map_err(|error| self.error(error))
    }

    /// `World_PointContentsAllBSPs`: what the map and the brush models have at `point`.
    pub(crate) fn all_contents(&self, point: Vec3) -> Result<Contents, RunError> {
        let mut contents = self.map_contents(point)?;
        for touch in self.near(Bounds::at(point)) {
            let thing = self.thing(touch);
            if thing.solid != Solidity::Bsp || !self.space(touch).holds(point) {
                continue;
            }
            let filled = self.model_contents(thing.modelindex, thing.place, point)?;
            contents |= if filled != Contents::EMPTY && thing.skin < 0.0 {
                Contents::forced(LeafContents::from(float_to_int(thing.skin)))
            } else {
                filled
            };
        }
        Ok(contents)
    }
}

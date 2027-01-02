// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/pmovetst.c, PM_HullForBox, PM_PointContents, PM_TestPlayerPosition, PM_PlayerMove

//! What a player's move can meet, as the move asks for it, and QuakeWorld's own: the world and the
//! solid entities near the player (QW-10.2).

use qs_units::{Bounds, Vec3};

use super::{PLAYER_MAXS, PLAYER_MINS, PlayerMove};
use crate::collision::{
    BoxHull, BrushModel, CONTENTS_SOLID, CONTENTS_WATER, Collision, CollisionError, Hull, Trace,
    TracePlane, recursive_hull_check,
};

/// `MAX_PHYSENTS`, the most entities one move clips against, the world among them (QW-10.2).
pub(crate) const MAX_PHYSENTS: usize = 32;
/// `CONTENTS_SLIME` (QW-10.7).
pub(super) const CONTENTS_SLIME: i32 = -4;
/// The upward speeds of a swim in water, slime and lava (QW-10.7).
const SWIM_UP: [f32; 3] = [100.0, 80.0, 50.0];

/// What is at a point (QW-10.2).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointContents {
    /// Its contents by id's number.
    pub contents: i32,
    /// How fast a player in it swims up, when it is a liquid.
    pub swim_up: Option<f32>,
}

impl PointContents {
    /// How fast a player swims up in the liquid `contents`, which is nothing else (QW-10.7).
    pub(crate) const fn swim_up(contents: i32) -> f32 {
        let [water, slime, lava] = SWIM_UP;
        match contents {
            CONTENTS_WATER => water,
            CONTENTS_SLIME => slime,
            _ => lava,
        }
    }
}

/// A player's move as it comes to a portal, or as it goes on beyond one (FTEBI-21.49).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crossing {
    /// Where the player is.
    pub from: Vec3,
    /// The rest of its move.
    pub rest: Vec3,
    /// Its velocity.
    pub velocity: Vec3,
    /// Where it looks.
    pub angles: [f32; 3],
    /// Its way down.
    pub down: Vec3,
}

/// Whether a player fits at a place (FTEBI-21.48).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// Nothing is there.
    Free,
    /// Only because a portal has a hole there.
    InPortal,
    /// Something solid is there.
    Blocked,
}

/// `pmove.physents`: what a player's move can meet.
pub trait Surroundings {
    /// Why it cannot be asked.
    type Error;

    /// `PM_PlayerTrace`: a box of `size` moved from `start` to `end`. The `ent` of the trace is the
    /// place in the list of what stopped it.
    ///
    /// # Errors
    ///
    /// A hull that is broken.
    fn trace(&self, line: (Vec3, Vec3), size: Bounds) -> Result<Trace, Self::Error>;

    /// `PM_TestPlayerPosition`: whether a player of `size` fits at `place`.
    ///
    /// # Errors
    ///
    /// A hull that is broken.
    fn fit(&self, place: Vec3, size: Bounds) -> Result<Fit, Self::Error>;

    /// `PM_PointContents`.
    ///
    /// # Errors
    ///
    /// A hull that is broken.
    fn point_contents(&self, point: Vec3) -> Result<PointContents, Self::Error>;

    /// `PM_ExtraBoxContents`'s ladders: whether a player of `size` at `place` is where one is.
    ///
    /// # Errors
    ///
    /// A hull that is broken.
    fn has_ladder(&self, _place: Vec3, _size: Bounds) -> Result<bool, Self::Error> {
        Ok(false)
    }

    /// `PM_PortalTransform`: what becomes of a move of a player of `size` that comes to what is at
    /// `ent` in the list. `None` when that is no portal, or has no room behind it.
    ///
    /// # Errors
    ///
    /// The portal's own function failed.
    fn cross(
        &mut self,
        _ent: usize,
        _crossing: Crossing,
        _size: Bounds,
    ) -> Result<Option<Crossing>, Self::Error> {
        Ok(None)
    }
}

/// What a physent is: a brush model clipped by its hull 1, or a box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// `pe->model`: a brush model.
    Brush(BrushModel),
    /// `pe->mins` and `pe->maxs`: a box, its corners about the origin.
    Box(Bounds),
}

/// `physent_t`, an entity a move clips against (QW-10.2).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhysEnt {
    /// `origin`.
    pub origin: Vec3,
    /// `model`, or `mins` and `maxs`.
    pub shape: Shape,
    /// `info`, the edict it is.
    pub info: usize,
}

/// `physents`, the world first.
#[derive(Clone, Debug)]
pub struct PhysEnts<'a> {
    collision: &'a Collision,
    /// Each of them, in its place.
    pub list: Vec<PhysEnt>,
}

impl<'a> PhysEnts<'a> {
    /// `collision`'s `world`, with nothing in it.
    #[must_use]
    pub fn new(collision: &'a Collision, world: BrushModel) -> Self {
        Self {
            collision,
            list: vec![PhysEnt {
                origin: Vec3::ZERO,
                shape: Shape::Brush(world),
                info: 0,
            }],
        }
    }

    /// The hull physent `pe` is clipped by: a brush model's hull 1, or its first for a line, or
    /// `PM_HullForBox` of its box grown by the player's.
    fn hull_of(&self, pe: &PhysEnt, size: Bounds) -> Result<PhysHull<'a>, CollisionError> {
        match pe.shape {
            Shape::Brush(model) => {
                let set = self
                    .collision
                    .sets()
                    .get(model.set)
                    .ok_or(CollisionError::PushWithoutBsp)?;
                let index = usize::from(!size.size().is_zero());
                Ok(PhysHull::Brush(set.hull(index, &model.heads)))
            }
            Shape::Box(shape) => Ok(PhysHull::Box(BoxHull::new(Bounds::new(
                shape.mins() - size.maxs(),
                shape.maxs() - size.mins(),
            )))),
        }
    }

    /// `PM_PlayerMove` (QW-10.2): a player's box from `start` to `end`.
    ///
    /// # Errors
    ///
    /// [`CollisionError::BadNode`] at a clipnode outside a hull, with `PM_` in its name.
    pub fn player_trace(&self, start: Vec3, end: Vec3) -> Result<Trace, CollisionError> {
        self.trace((start, end), Bounds::new(PLAYER_MINS, PLAYER_MAXS))
    }
}

impl Surroundings for PhysEnts<'_> {
    type Error = CollisionError;

    /// The trace through every physent that went least far.
    fn trace(&self, (start, end): (Vec3, Vec3), size: Bounds) -> Result<Trace, CollisionError> {
        let mut total = Trace {
            allsolid: false,
            startsolid: false,
            inopen: false,
            inwater: false,
            fraction: 1.0,
            endpos: end,
            plane: TracePlane::default(),
            ent: None,
        };
        for (i, pe) in self.list.iter().enumerate() {
            let hull = self.hull_of(pe, size)?;
            let hull = hull.hull();
            let offset = pe.origin;
            let mut trace = Trace::new(end);
            recursive_hull_check(
                &hull,
                hull.first,
                (start - offset, end - offset),
                &mut trace,
            )
            .map_err(CollisionError::in_player_move)?;
            if trace.allsolid {
                trace.startsolid = true;
            }
            if trace.startsolid {
                trace.fraction = 0.0;
            }
            // "did we clip the move?"
            if trace.fraction < total.fraction {
                trace.endpos += offset;
                total = Trace {
                    ent: Some(i),
                    ..trace
                };
            }
        }
        Ok(total)
    }

    fn fit(&self, place: Vec3, size: Bounds) -> Result<Fit, CollisionError> {
        for pe in &self.list {
            let hull = self.hull_of(pe, size)?;
            let hull = hull.hull();
            let test = place - pe.origin;
            if hull
                .point_contents(hull.first, test)
                .map_err(CollisionError::in_player_move)?
                == CONTENTS_SOLID
            {
                return Ok(Fit::Blocked);
            }
        }
        Ok(Fit::Free)
    }

    /// The contents in the world's hull 0, a current as itself.
    fn point_contents(&self, point: Vec3) -> Result<PointContents, CollisionError> {
        let Some(Shape::Brush(world)) = self.list.first().map(|pe| pe.shape) else {
            return Err(CollisionError::PushWithoutBsp);
        };
        let set = self
            .collision
            .sets()
            .get(world.set)
            .ok_or(CollisionError::PushWithoutBsp)?;
        let hull = set.hull(0, &world.heads);
        let contents = hull
            .point_contents(hull.first, point)
            .map_err(CollisionError::in_player_move)?;
        Ok(PointContents {
            contents,
            swim_up: (contents <= CONTENTS_WATER).then(|| PointContents::swim_up(contents)),
        })
    }
}

/// A physent's hull: a brush model's, borrowed, or a box's, made for the test.
enum PhysHull<'a> {
    Brush(Hull<'a>),
    Box(BoxHull),
}

impl PhysHull<'_> {
    fn hull(&self) -> Hull<'_> {
        match self {
            Self::Brush(hull) => *hull,
            Self::Box(hull) => hull.hull(),
        }
    }
}

/// What pmove.c's globals keep from one move to the next, as no level clears them: each
/// physent place's box and edict (QW-11.3), and `onground`, `waterlevel` and `watertype`, which
/// a spectator's move leaves as they were (QW-10.13).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PmoveGlobals {
    /// Each place's `mins` and `maxs`, written only by a box: a solid BSP entity whose model
    /// index names no brush model, `pe->model = sv.models[(int)(check->v.modelindex)];` with
    /// that entry `NULL`, is clipped as the box a box entity last left in its place, all zero
    /// until one has.
    pub(super) boxes: [Bounds; MAX_PHYSENTS],
    /// Each place's `info`, its edict.
    pub(super) infos: [usize; MAX_PHYSENTS],
    /// `onground`.
    pub(super) onground: Option<usize>,
    /// `waterlevel`.
    pub(super) waterlevel: u8,
    /// `watertype`.
    pub(super) watertype: i32,
}

impl Default for PmoveGlobals {
    /// `int onground; int waterlevel; int watertype;`, zero before any move: on physent 0, the
    /// world, out of water, a `watertype` of 0.
    fn default() -> Self {
        Self {
            boxes: [Bounds::at(Vec3::ZERO); MAX_PHYSENTS],
            infos: [0; MAX_PHYSENTS],
            onground: Some(0),
            waterlevel: 0,
            watertype: 0,
        }
    }
}

impl PmoveGlobals {
    /// `onground` as the last move left it: the physent stood on, `None` for `-1`.
    #[must_use]
    pub const fn onground(&self) -> Option<usize> {
        self.onground
    }

    /// The box the next physent after `physents` holds: its `mins` and `maxs`.
    pub(crate) fn next_box(&self, physents: &[PhysEnt]) -> Shape {
        Shape::Box(
            self.boxes
                .get(physents.len())
                .copied()
                .unwrap_or(Bounds::at(Vec3::ZERO)),
        )
    }

    /// The globals `pm` leaves: each of its physents' edict and box's bounds, the other places
    /// unchanged, and its ground and water.
    #[must_use]
    pub fn after(mut self, pm: &PlayerMove<PhysEnts<'_>>) -> Self {
        let physents = &pm.around.list;
        for ((bounds, info), pe) in self.boxes.iter_mut().zip(&mut self.infos).zip(physents) {
            if let Shape::Box(shape) = pe.shape {
                *bounds = shape;
            }
            *info = pe.info;
        }
        self.onground = pm.onground;
        self.waterlevel = pm.waterlevel;
        self.watertype = pm.watertype;
        self
    }

    /// The ground's edict, `EDICT_NUM(pmove.physents[onground].info)`, read from the place
    /// `onground` names, which a spectator's move leaves from an earlier one, or `None` off
    /// the ground.
    pub(crate) fn ground(&self) -> Option<usize> {
        self.onground.and_then(|n| self.infos.get(n).copied())
    }
}

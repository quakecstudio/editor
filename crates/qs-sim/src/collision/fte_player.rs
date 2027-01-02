// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pmovetst.c, PM_TransformedModelPointContents, PM_PointContents, PM_ExtraBoxContents, PM_TransformedHullCheck, PM_TestPlayerPosition, PM_PlayerTrace
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_user.c, AddEntityToPmove, AddLinksToPmove, AddPortalsToPmove, AddAllLinksToPmove

//! What a player that a command moves can meet, as FTE has it: the map and the entities near the
//! player (FTEBI-21.47 and FTEBI-21.48).

use std::rc::Rc;

use qc_vm::convert::float_to_int;
use qs_units::{Bounds, Vec3};

use super::contents::{Contents, LeafContents};
use super::fte_move::Thing;
use super::fte_trace::{Hole, Impact, Movement, Obstacle, Place};
use super::solids::MoverShape;
use super::{Collision, CollisionError, Host, ShownModel, Solid, Trace};
use crate::pmove::Fit;

/// `MAX_PHYSENTS`.
const MAX_PHYSENTS: usize = 2048;
/// How far from a player, each way, an entity may be that its move can meet.
const REACH: f32 = 256.0;

/// Whether an entity stops a player, or the player is only in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Density {
    Solid,
    /// `nonsolid`.
    Passable,
}

/// What an entity is to a player that meets it, when it is not a box.
#[derive(Clone, Debug)]
enum PhysModel {
    /// A brush model, by its index.
    Brush(f32),
    Shown(Rc<ShownModel>),
}

/// `physent_t`.
#[derive(Clone, Debug)]
pub(crate) struct FtePhysEnt {
    /// `info`: the entity that it is.
    pub(crate) info: usize,
    /// Not `notouch`: whether the two touch when they meet.
    pub(crate) touches: bool,
    solid: Solid,
    place: Place,
    /// `None` for one that is a box.
    model: Option<PhysModel>,
    bounds: Bounds,
    density: Density,
    /// `forcecontentsmask`: what it is filled with, whatever its model has.
    filled: Contents,
}

/// What a test of a place makes of the portals there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Portals {
    Counted,
    Ignored,
}

/// `pmove.physents`: the map, and after it the entities near a player.
#[derive(Clone, Debug)]
pub(crate) struct FtePhysEnts {
    list: Vec<FtePhysEnt>,
    /// `capsule`: what the player moves as.
    shape: MoverShape,
}

impl FtePhysEnt {
    /// The map.
    fn map() -> Self {
        Self {
            info: 0,
            touches: true,
            solid: Solid::Bsp,
            place: Place::default(),
            model: Some(PhysModel::Brush(1.0)),
            bounds: Bounds::at(Vec3::ZERO),
            density: Density::Solid,
            filled: Contents::EMPTY,
        }
    }

    /// `AddEntityToPmove`: `check` as `player` meets it, when it does.
    fn of<H: Host + ?Sized>(host: &H, player: &Thing, check: usize, thing: &Thing) -> Option<Self> {
        let can_be_met = match thing.solid {
            Solid::Trigger => thing.fte.skin < 0.0,
            Solid::Bsp | Solid::Portal | Solid::BBox | Solid::SlideBox | Solid::Ladder => true,
            Solid::Not | Solid::Corpse | Solid::BspTrigger | Solid::Other(_) => false,
        };
        let meets = player.fte.dimension_hit & thing.fte.dimension_solid != 0;
        // "points are not meant to be solid"
        if !can_be_met || !meets || thing.body.size.x() == 0.0 {
            return None;
        }
        let leaf = if thing.solid == Solid::Ladder {
            LeafContents::Ladder
        } else {
            LeafContents::from(float_to_int(thing.fte.skin))
        };
        let density = match leaf {
            LeafContents::Solid | LeafContents::Clip | LeafContents::PlayerClip => Density::Solid,
            LeafContents::Stripped | LeafContents::Unknown if thing.solid != Solid::Trigger => {
                Density::Solid
            }
            LeafContents::Stripped
            | LeafContents::Unknown
            | LeafContents::Empty
            | LeafContents::Water
            | LeafContents::Slime
            | LeafContents::Lava
            | LeafContents::Sky
            | LeafContents::Current(_)
            | LeafContents::Translucent
            | LeafContents::Ladder
            | LeafContents::MonsterClip
            | LeafContents::Corpse => Density::Passable,
        };
        let has_model = matches!(thing.solid, Solid::Portal | Solid::Bsp);
        let index = thing.body.modelindex;
        let angles = if has_model {
            thing.body.angles
        } else {
            Vec3::ZERO.get()
        };
        let model = if !has_model {
            None
        } else if host.collision().brushwork(index).is_some() {
            Some(PhysModel::Brush(index))
        } else {
            let shown = host.model_for_player(check);
            shown.map(|shown| PhysModel::Shown(Rc::new(shown)))
        };
        Some(Self {
            info: check,
            touches: player.fte.dimension_solid & thing.fte.dimension_hit != 0,
            solid: thing.solid,
            place: Place {
                angles,
                ..thing.place()
            },
            model,
            bounds: thing.body.bounds,
            density,
            filled: Contents::forced(leaf),
        })
    }

    /// Whether it can stop a player.
    fn stops(&self) -> bool {
        self.density == Density::Solid
            && (self.filled == Contents::EMPTY || self.filled.meets(Contents::PLAYER_SOLID))
    }

    pub(crate) fn is_portal(&self) -> bool {
        self.solid == Solid::Portal
    }

    /// What a player's move is clipped against.
    fn obstacle<'c>(&'c self, collision: &'c Collision) -> Obstacle<'c> {
        let model = match &self.model {
            Some(PhysModel::Brush(index)) => collision.brushwork(*index).map(Obstacle::Model),
            Some(PhysModel::Shown(shown)) => Some(Obstacle::Shown(shown)),
            None => None,
        };
        model.unwrap_or(Obstacle::Box(self.bounds))
    }

    /// `PM_TransformedHullCheck`: a move clipped to this alone; `None` when it goes past the box of
    /// its model.
    fn clip(
        &self,
        collision: &Collision,
        movement: &Movement,
    ) -> Result<Option<Impact>, CollisionError> {
        let obstacle = self.obstacle(collision);
        let bounds = match obstacle {
            Obstacle::Model(brushwork) => Some(brushwork.model.bounds),
            Obstacle::Shown(shown) => shown.bounds(),
            Obstacle::Box(_) => None,
        };
        let is_upright = self.place.angles.iter().all(|angle| *angle == 0.0);
        if let Some(bounds) = bounds.filter(|_| is_upright) {
            let bounds = bounds.moved(self.place.origin);
            let swept = |at: Vec3| movement.size.moved(at);
            let (from, to) = (swept(movement.start), swept(movement.end));
            if !Bounds::between(from.mins(), to.mins())
                .joined(Bounds::between(from.maxs(), to.maxs()))
                .touches(bounds)
            {
                return Ok(None);
            }
        }
        obstacle.clip(self.place, movement).map(Some)
    }
}

impl FtePhysEnts {
    /// `AddAllLinksToPmove`: what player `n` can meet as it moves from `origin`. `None` when there
    /// is no such entity.
    pub(crate) fn near<H: Host + ?Sized>(host: &H, n: usize, origin: Vec3) -> Option<Self> {
        let player = Thing::of(host, n)?;
        let collision = host.collision();
        let mut list = vec![FtePhysEnt::map()];
        if let Some(world) = &collision.fte {
            let space = Bounds::at(origin).grown(Vec3::splat(REACH));
            let mut near = world.grid.near(space);
            near.retain(|&check| {
                host.outline(check)
                    .is_some_and(|outline| outline.abs.touches(space))
            });
            near.extend(world.grid.portals());
            let met = near.into_iter().filter_map(|check| {
                let thing = Thing::of(host, check)?;
                // "player's own missile"
                let is_own = check == n || thing.body.owner == Some(n);
                if is_own {
                    return None;
                }
                FtePhysEnt::of(host, &player, check, &thing)
            });
            list.extend(met.take(MAX_PHYSENTS.saturating_sub(1)));
        }
        Some(Self {
            list,
            shape: MoverShape::of_entity(player.fte.geomtype),
        })
    }

    pub(crate) fn get(&self, number: usize) -> Option<&FtePhysEnt> {
        self.list.get(number)
    }

    /// The player's move along `line` with a box of `size`.
    const fn movement(&self, (start, end): (Vec3, Vec3), size: Bounds) -> Movement {
        Movement {
            start,
            end,
            size,
            stops: Contents::PLAYER_SOLID,
            hull: 0,
            shape: self.shape,
        }
    }

    /// The portals after `number` cut their holes in it, while the move is all in it.
    fn cut(&self, number: usize, trace: &mut Trace, line: (Vec3, Vec3), size: Bounds) {
        let behind = self.list.iter().skip(number.saturating_add(1));
        for portal in behind.filter(|pe| pe.is_portal()) {
            if !trace.allsolid {
                break;
            }
            Hole::for_players(portal.place).lengthen(trace, line, size);
        }
    }

    /// `PM_PlayerTrace`: a box of `size` moved past them all. The `ent` of the trace is the place in
    /// the list of what stopped it.
    pub(crate) fn trace(
        &self,
        collision: &Collision,
        line: (Vec3, Vec3),
        size: Bounds,
    ) -> Result<Trace, CollisionError> {
        let mut total = Impact::clear(line.1).trace;
        for (number, pe) in self.list.iter().enumerate() {
            if !pe.stops() {
                continue;
            }
            let has_model = pe.model.is_some();
            let mut width = size;
            if has_model && pe.is_portal() {
                // "make sure we don't hit the world if we're inside the portal"
                if Hole::for_players(pe.place).lengthen(&mut total, line, size) {
                    total.ent = Some(number);
                }
                width = Bounds::at(Vec3::ZERO);
            }
            let Some(impact) = pe.clip(collision, &self.movement(line, width))? else {
                continue;
            };
            let mut trace = impact.trace;
            if has_model && !pe.is_portal() {
                self.cut(number, &mut trace, line, size);
            }
            trace.startsolid = (trace.startsolid || trace.allsolid) && !pe.is_portal();
            // "did we clip the move?"
            if trace.fraction < total.fraction || (trace.startsolid && !total.startsolid) {
                total = Trace {
                    ent: Some(number),
                    ..trace
                };
            }
        }
        if total.startsolid {
            total.fraction = 0.0;
        }
        Ok(total)
    }

    /// `PM_TestPlayerPosition`: whether a player of `size` can be at `place`.
    pub(crate) fn fit(
        &self,
        collision: &Collision,
        place: Vec3,
        size: Bounds,
        portals: Portals,
    ) -> Result<Fit, CollisionError> {
        let line = (place, place);
        let mut fit = Fit::Free;
        for (number, pe) in self.list.iter().enumerate() {
            if !pe.stops() || (pe.is_portal() && portals == Portals::Ignored) {
                continue;
            }
            let width = if pe.is_portal() {
                Bounds::at(Vec3::ZERO)
            } else {
                size
            };
            let clipped = pe.clip(collision, &self.movement(line, width))?;
            let Some(mut trace) = clipped.map(|impact| impact.trace) else {
                continue;
            };
            if !trace.allsolid {
                continue;
            }
            if pe.is_portal() || pe.model.is_none() {
                return Ok(Fit::Blocked);
            }
            self.cut(number, &mut trace, line, size);
            if trace.allsolid {
                return Ok(Fit::Blocked);
            }
            fit = Fit::InPortal;
        }
        Ok(fit)
    }

    /// `PM_PointContents`: what is at `point`, in the map and in the entities there.
    pub(crate) fn contents(
        &self,
        collision: &Collision,
        point: Vec3,
    ) -> Result<Contents, CollisionError> {
        let mut contents = collision.map_contents(point)?;
        for pe in self.list.iter().skip(1) {
            let brushwork = match pe.obstacle(collision) {
                Obstacle::Model(brushwork) => brushwork,
                // It has no insides.
                Obstacle::Shown(_) => continue,
                Obstacle::Box(bounds) => {
                    if bounds.moved(pe.place.origin).holds(point) {
                        contents |= pe.filled;
                    }
                    continue;
                }
            };
            let is_filled = pe.filled != Contents::EMPTY;
            let bounds = brushwork.model.bounds.moved(pe.place.origin);
            if !bounds.holds(point) || (!is_filled && pe.density == Density::Passable) {
                continue;
            }
            let own = brushwork.contents_at(pe.place, point)?;
            contents |= if is_filled && own != Contents::EMPTY {
                pe.filled
            } else {
                own
            };
        }
        Ok(contents)
    }

    /// `PM_ExtraBoxContents`: what the entities have that a player of `size` at `origin` is in and
    /// that do not stop it.
    pub(crate) fn contents_about(
        &self,
        collision: &Collision,
        origin: Vec3,
        size: Bounds,
    ) -> Result<Contents, CollisionError> {
        let mut contents = Contents::EMPTY;
        for pe in self.list.iter().skip(1) {
            if pe.density == Density::Solid || pe.filled == Contents::EMPTY {
                continue;
            }
            let is_in = if pe.model.is_some() {
                let clipped = pe.clip(collision, &self.movement((origin, origin), size))?;
                clipped.is_some_and(|Impact { trace, .. }| trace.startsolid || trace.inwater)
            } else {
                size.moved(origin).touches(pe.bounds.moved(pe.place.origin))
            };
            if is_in {
                contents |= pe.filled;
            }
        }
        Ok(contents)
    }
}

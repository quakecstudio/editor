// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pmovetst.c, PM_TransformedModelPointContents, PM_PointContents, PM_ExtraBoxContents, PM_TransformedHullCheck, PM_TestPlayerPosition, PM_PlayerTrace
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_user.c, AddEntityToPmove, AddLinksToPmove, AddPortalsToPmove, AddAllLinksToPmove
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_ents.c, CL_SetSolidEntities

//! What a player that a command moves can meet: the map and the entities near it (FTEBI-21.47
//! and 21.48).

use std::rc::Rc;

use qc_edict::EdictNumber;
use qc_vm::RunError;
use qc_vm::convert::{float_to_int, int_to_float};
use qs_units::{Bounds, Vec3};

use crate::POINT;
use crate::fteqw::brushes::MoverShape;
use crate::fteqw::client_program::SentShape;
use crate::fteqw::contents::{Contents, LeafContents};
use crate::fteqw::model_hits::ShownModel;
use crate::fteqw::trace::{Hole, Impact, Movement, Obstacle, Place};
use crate::fteqw::world::Solidity;
use crate::server::ServerCall;

/// `MAX_PHYSENTS`.
const MOST_BODIES: usize = 2048;
/// How far from a player, each way, things may be that its move can meet.
const REACH: f32 = 256.0;

/// Whether a player is stopped by a thing, or is only in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Density {
    Solid,
    /// `nonsolid`.
    Passable,
}

/// The model that a player meets.
#[derive(Clone, Debug)]
enum BodyModel {
    /// A brush model, by its number.
    Brush(f32),
    Shown(Rc<ShownModel>),
}

/// `physent_t`: a thing that a player can meet.
#[derive(Clone, Debug)]
pub(super) struct Body {
    /// `info`: the entity it is.
    pub(super) entity: EdictNumber,
    /// Not `notouch`: whether the two touch when they meet.
    pub(super) is_told: bool,
    solid: Solidity,
    place: Place,
    /// `None` for one that is a box.
    model: Option<BodyModel>,
    bounds: Bounds,
    density: Density,
    /// `forcecontentsmask`: what it is filled with, whatever its model has.
    filled: Contents,
    /// What the player that meets it moves as.
    mover: MoverShape,
}

impl Body {
    /// Whether it can stop a player.
    fn stops(&self) -> bool {
        self.density == Density::Solid
            && (self.filled == Contents::EMPTY || self.filled.meets(Contents::PLAYER_SOLID))
    }

    pub(super) fn is_portal(&self) -> bool {
        self.solid == Solidity::Portal
    }

    /// A portal's hole in what stands behind it.
    fn hole(&self) -> Hole {
        Hole::for_players(self.place)
    }
}

/// How a player's move ended.
#[derive(Clone, Copy, Debug)]
pub(super) struct Met {
    pub(super) impact: Impact,
    /// Which of the bodies stopped it.
    pub(super) body: Option<usize>,
}

/// What a test of a place makes of the portals there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Portals {
    Counted,
    Ignored,
}

/// What a place is for a player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fit {
    Free,
    /// It is free because a portal has a hole there.
    InPortal,
    Blocked,
}

/// `pmove.physents`: the map, and after it the things near a player.
#[derive(Clone, Debug)]
pub(in crate::fteqw) struct Bodies(Vec<Body>);

impl ServerCall<'_, '_, '_> {
    /// `AddAllLinksToPmove`: what entity `n` can meet as it moves from `origin`.
    pub(in crate::fteqw) fn bodies_near(
        &mut self,
        n: usize,
        origin: Vec3,
    ) -> Result<Bodies, RunError> {
        let map = self.map_body(n);
        let space = Bounds::at(origin).grown(Vec3::splat(REACH));
        let mut near = self.near(space);
        near.retain(|&check| self.space(check).touches(space));
        near.extend(self.portals());
        let mut bodies = vec![map];
        for check in near {
            if bodies.len() == MOST_BODIES {
                break;
            }
            if check != n && self.entity(check, "owner") != n {
                bodies.extend(self.body(n, check)?);
            }
        }
        Ok(Bodies(bodies))
    }

    /// `CL_SetSolidEntities`: what entity `n` of a client's program can meet, of which `sent_as`
    /// is the server's number: the map, and the server's solid entities.
    pub(in crate::fteqw) fn bodies_sent(
        &mut self,
        n: usize,
        sent_as: i32,
    ) -> Result<Bodies, RunError> {
        let mut bodies = vec![self.map_body(n)];
        let solids = Rc::clone(&self.side().frame.solids);
        let others = solids.iter().filter(|sent| sent.number() != sent_as);
        for sent in others.take(MOST_BODIES.saturating_sub(1)) {
            let (model, bounds) = match sent.shape {
                SentShape::Box(bounds) => (None, bounds),
                SentShape::Model(number) => {
                    let place = int_to_float(number);
                    let model = if self.brushes(place).is_some() {
                        BodyModel::Brush(place)
                    } else if let Some(shown) = self.model_numbered(number, sent.angles)? {
                        BodyModel::Shown(Rc::new(shown))
                    } else {
                        continue;
                    };
                    (Some(model), Bounds::at(Vec3::ZERO))
                }
            };
            let filled = match LeafContents::from(float_to_int(sent.skin)) {
                leaf @ (LeafContents::Ladder
                | LeafContents::Sky
                | LeafContents::Lava
                | LeafContents::Slime
                | LeafContents::Water) => Contents::forced(leaf),
                _ => Contents::EMPTY,
            };
            bodies.push(Body {
                entity: sent.entity,
                is_told: false,
                solid: if model.is_some() {
                    Solidity::Bsp
                } else {
                    Solidity::Box
                },
                place: Place {
                    origin: sent.origin,
                    angles: if model.is_some() {
                        sent.angles
                    } else {
                        Vec3::ZERO.get()
                    },
                },
                model,
                bounds,
                density: if filled == Contents::EMPTY {
                    Density::Solid
                } else {
                    Density::Passable
                },
                filled,
                mover: self.shape_of(n),
            });
        }
        Ok(Bodies(bodies))
    }

    /// The map as player `n` meets it.
    fn map_body(&self, n: usize) -> Body {
        Body {
            entity: EdictNumber::new(0),
            is_told: true,
            solid: Solidity::Bsp,
            place: Place {
                origin: Vec3::ZERO,
                angles: Vec3::ZERO.get(),
            },
            model: Some(BodyModel::Brush(self.world_model())),
            bounds: Bounds::at(Vec3::ZERO),
            density: Density::Solid,
            filled: Contents::EMPTY,
            mover: self.shape_of(n),
        }
    }

    /// `AddEntityToPmove`: entity `check` as player `n` meets it, when it does.
    fn body(&mut self, n: usize, check: usize) -> Result<Option<Body>, RunError> {
        let solid = self.solidity(check);
        let skin = self.float(check, "skin");
        let can_be_met = match solid {
            Solidity::Trigger => skin < 0.0,
            Solidity::Bsp
            | Solidity::Portal
            | Solidity::Box
            | Solidity::SlideBox
            | Solidity::Ladder => true,
            Solidity::Not | Solidity::Corpse | Solidity::BspTrigger | Solidity::Other => false,
        };
        let meets = self.dimension(n, "dimension_hit") & self.dimension(check, "dimension_solid");
        if !can_be_met || meets == 0 || self.vector(check, "size").x() == 0.0 {
            return Ok(None);
        }
        let leaf = match solid {
            Solidity::Ladder => LeafContents::Ladder,
            _ => LeafContents::from(float_to_int(skin)),
        };
        let density = match leaf {
            LeafContents::Stripped | LeafContents::Unknown if solid == Solidity::Trigger => {
                Density::Passable
            }
            LeafContents::Stripped
            | LeafContents::Unknown
            | LeafContents::Solid
            | LeafContents::Clip
            | LeafContents::PlayerClip => Density::Solid,
            _ => Density::Passable,
        };
        let has_model = matches!(solid, Solidity::Portal | Solidity::Bsp);
        let modelindex = self.float(check, "modelindex");
        let model = if !has_model {
            None
        } else if self.brushes(modelindex).is_some() {
            Some(BodyModel::Brush(modelindex))
        } else {
            let shown = self.model_for_player(check)?;
            shown.map(|shown| BodyModel::Shown(Rc::new(shown)))
        };
        Ok(Some(Body {
            entity: EdictNumber::new(check),
            is_told: self.dimension(n, "dimension_solid") & self.dimension(check, "dimension_hit")
                != 0,
            solid,
            place: Place {
                origin: self.vector(check, "origin"),
                angles: if has_model {
                    self.angles(check, "angles")
                } else {
                    Vec3::ZERO.get()
                },
            },
            model,
            bounds: self.size_of(check),
            density,
            filled: Contents::forced(leaf),
            mover: self.shape_of(n),
        }))
    }
}

impl Bodies {
    pub(super) fn get(&self, number: usize) -> Option<&Body> {
        self.0.get(number)
    }

    /// `PM_TransformedHullCheck`: a move clipped to one body; `None` when it goes past a model's
    /// box.
    fn clip(
        call: &ServerCall<'_, '_, '_>,
        body: &Body,
        line: (Vec3, Vec3),
        size: Bounds,
    ) -> Result<Option<Impact>, RunError> {
        let (start, end) = line;
        let model = match &body.model {
            Some(BodyModel::Brush(index)) => call.brushes(*index),
            Some(BodyModel::Shown(shown)) => Some(Obstacle::Shown(Rc::clone(shown))),
            None => None,
        };
        let obstacle = model.unwrap_or(Obstacle::Box(body.bounds));
        if let Some(bounds) = obstacle.bounds()
            && body.place.angles.iter().all(|angle| *angle == 0.0)
        {
            let at = |v: Vec3| size.moved(v - body.place.origin);
            let (from, to) = (at(start), at(end));
            let past = |from: Vec3, to: Vec3, side: Vec3, is_past: fn(f32, f32) -> bool| {
                let ends = from.get().into_iter().zip(to.get());
                ends.zip(side.get())
                    .any(|((from, to), side)| is_past(from, side) && is_past(to, side))
            };
            if past(from.mins(), to.mins(), bounds.maxs(), |at, top| at > top)
                || past(from.maxs(), to.maxs(), bounds.mins(), |at, foot| at < foot)
            {
                return Ok(None);
            }
        }
        let movement = Movement {
            start,
            end,
            size,
            stops: Contents::PLAYER_SOLID,
            hull: 0,
            shape: body.mover,
        };
        obstacle
            .clip(body.place, &movement)
            .map(Some)
            .map_err(|error| call.error(error))
    }

    /// The portals after body `number` cut their holes in it, while the move is all in it.
    fn cut(&self, number: usize, impact: &mut Impact, line: (Vec3, Vec3), size: Bounds) {
        let behind = self.0.iter().skip(number.saturating_add(1));
        for portal in behind.filter(|body| body.is_portal()) {
            if !impact.trace.allsolid {
                break;
            }
            portal.hole().lengthen(&mut impact.trace, line, size);
        }
    }

    /// `PM_PlayerTrace`: a box of `size` moved past them all.
    pub(super) fn trace(
        &self,
        call: &ServerCall<'_, '_, '_>,
        line: (Vec3, Vec3),
        size: Bounds,
    ) -> Result<Met, RunError> {
        let mut total = Met {
            impact: Impact::clear(line.1),
            body: None,
        };
        for (number, body) in self.0.iter().enumerate() {
            if !body.stops() {
                continue;
            }
            let has_model = body.model.is_some();
            let mut width = size;
            if has_model && body.is_portal() {
                let hole = body.hole();
                if hole.lengthen(&mut total.impact.trace, line, size) {
                    total.body = Some(number);
                }
                width = Bounds::at(POINT);
            }
            let Some(mut impact) = Self::clip(call, body, line, width)? else {
                continue;
            };
            if has_model && !body.is_portal() {
                self.cut(number, &mut impact, line, size);
            }
            let trace = &mut impact.trace;
            trace.startsolid = (trace.startsolid || trace.allsolid) && !body.is_portal();
            let before = total.impact.trace;
            if trace.fraction < before.fraction || (trace.startsolid && !before.startsolid) {
                total = Met {
                    impact,
                    body: Some(number),
                };
            }
        }
        if total.impact.trace.startsolid {
            total.impact.trace.fraction = 0.0;
        }
        Ok(total)
    }

    /// `PM_TestPlayerPosition`: whether a player of `size` can be at `place`.
    pub(super) fn fit(
        &self,
        call: &ServerCall<'_, '_, '_>,
        place: Vec3,
        size: Bounds,
        portals: Portals,
    ) -> Result<Fit, RunError> {
        let line = (place, place);
        let mut fit = Fit::Free;
        for (number, body) in self.0.iter().enumerate() {
            if !body.stops() || (body.is_portal() && portals == Portals::Ignored) {
                continue;
            }
            let width = if body.is_portal() {
                Bounds::at(POINT)
            } else {
                size
            };
            let Some(mut impact) = Self::clip(call, body, line, width)? else {
                continue;
            };
            if !impact.trace.allsolid {
                continue;
            }
            if body.is_portal() || body.model.is_none() {
                return Ok(Fit::Blocked);
            }
            self.cut(number, &mut impact, line, size);
            if impact.trace.allsolid {
                return Ok(Fit::Blocked);
            }
            fit = Fit::InPortal;
        }
        Ok(fit)
    }

    /// `PM_PointContents`: what is at `point`, in the map and in the things there.
    pub(super) fn contents(
        &self,
        call: &ServerCall<'_, '_, '_>,
        point: Vec3,
    ) -> Result<Contents, RunError> {
        let mut contents = call.map_contents(point)?;
        for body in self.0.iter().skip(1) {
            let Some(model) = &body.model else {
                if body.bounds.moved(body.place.origin).holds(point) {
                    contents |= body.filled;
                }
                continue;
            };
            let BodyModel::Brush(modelindex) = *model else {
                // It has no insides.
                continue;
            };
            let Some(Obstacle::Model(brushwork)) = call.brushes(modelindex) else {
                continue;
            };
            let is_forced = body.filled != Contents::EMPTY;
            if !brushwork.bounds().moved(body.place.origin).holds(point)
                || (!is_forced && body.density == Density::Passable)
            {
                continue;
            }
            let found = call.model_contents(modelindex, body.place, point)?;
            contents |= if is_forced && found != Contents::EMPTY {
                body.filled
            } else {
                found
            };
        }
        Ok(contents)
    }

    /// `PM_ExtraBoxContents`: what the things have that a player of `size` at `origin` is in and
    /// that do not stop it.
    pub(super) fn contents_about(
        &self,
        call: &ServerCall<'_, '_, '_>,
        origin: Vec3,
        size: Bounds,
    ) -> Result<Contents, RunError> {
        let mut contents = Contents::EMPTY;
        for body in self.0.iter().skip(1) {
            if body.density == Density::Solid || body.filled == Contents::EMPTY {
                continue;
            }
            let is_in = if body.model.is_some() {
                let impact = Self::clip(call, body, (origin, origin), size)?;
                impact.is_some_and(|Impact { trace, .. }| trace.startsolid || trace.inwater)
            } else {
                size.moved(origin)
                    .touches(body.bounds.moved(body.place.origin))
            };
            if is_in {
                contents |= body.filled;
            }
        }
        Ok(contents)
    }
}

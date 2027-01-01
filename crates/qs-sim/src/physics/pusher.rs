// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/sv_phys.c, SV_Physics_Pusher, SV_PushMove
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_phys.c, SV_Physics_Pusher, SV_PushMove, SV_Push
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_phys.c, SV_Physics_Pusher, SV_PushMove, SV_PushRotate
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_phys.c, WPhys_Push, WPhys_PushMove, WPhys_Physics_Pusher

//! How a door or a lift moves, and what it does to the entities that ride it or stand in its way
//! (PHYS-3, QW-6.4 to QW-6.6). One loop goes through the entities for every engine. How an entity
//! is carried is the engine's rule (PRULE-1.6 to PRULE-1.8, PRULE-2.8 to PRULE-2.10).

use qc_vm::RunError;
use qc_vm::convert::double_to_float;
use qs_units::{Axis, Vec3};

use super::MoveType;
use super::hexen2::Turn;
use super::rules::{Calls, Push, PusherThink, PusherTurn};
use crate::collision::test_entity_position;
use crate::server::{FL_ONGROUND, ServerCall};
use crate::world::SOLID_BSP;
use qc_types::Slot;

/// QuakeWorld's `if (l > 1.0/64)`: a think that moved its pusher further is pushed (QW-6.6).
const SNAP_LENGTH: f64 = 1.0 / 64.0;
/// How far past its box FTE's pusher looks for what it pushes (PRULE-2.8).
const REACH: f32 = 1.0 / 32.0;
/// How far on FTE nudges what a push leaves stuck (PRULE-2.8).
const NUDGE: f64 = 1.0 / 8.0;
/// `PUSHABLE_LIMIT`: the most entities that one push of FTE's takes along (FTEBI-21.31).
const MOST_PUSHED: usize = 8192;

mod fteqw;

/// A pusher's move in one frame.
pub(super) struct PushMove {
    /// `move`, how far it goes.
    pub(super) step: Vec3,
    /// `movetime`, how long it takes.
    pub(super) movetime: f32,
    /// How it turns.
    pub(super) turn: Option<Turn>,
}

/// What a push did to an entity in its way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Carried {
    /// It moved, or gave way.
    Moved,
    /// It stays where it was, out of the way there.
    Left,
    /// It blocks the pusher.
    Blocked,
}

/// Whether a push got to its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pushed {
    Whole,
    Blocked,
}

impl ServerCall<'_, '_, '_> {
    /// `SV_Physics_Pusher` (PHYS-3.1): the pusher moves until its think, whose time is its own
    /// `ltime`. In QuakeWorld's, a think that moved it pushes the others along that move (QW-6.6).
    pub(super) fn physics_pusher(&mut self, ent: usize, frametime: f64) -> Result<(), RunError> {
        let oldltime = self.float(ent, "ltime");
        let thinktime = self.float(ent, "nextthink");
        // PHYS-9.7: `thinktime < ent->v.ltime + host_frametime` is compared in double, and
        // `movetime = host_frametime` stored as a float.
        let movetime = if f64::from(thinktime) < f64::from(oldltime) + frametime {
            (thinktime - oldltime).max(0.0)
        } else {
            double_to_float(frametime)
        };
        if movetime != 0.0 {
            self.push_move(ent, movetime)?;
        }
        if thinktime > oldltime && thinktime <= self.float(ent, "ltime") {
            let oldorg = self.vector(ent, "origin");
            let oldang = self.angles(ent, "angles");
            self.set_float(ent, "nextthink", 0.0);
            self.run_entity_think(ent, double_to_float(self.clock()))?;
            match self.server.rules.pusher_think {
                PusherThink::Alone => {}
                PusherThink::Pushes => self.push_from(ent, oldorg)?,
                PusherThink::PushesAndTurns => self.push_and_turn_from(ent, (oldorg, oldang))?,
            }
        }
        Ok(())
    }

    /// The push along the move from `oldorg` that the pusher's think made (QW-6.6).
    fn push_from(&mut self, pusher: usize, oldorg: Vec3) -> Result<(), RunError> {
        if self.is_free(pusher) {
            return Ok(());
        }
        let step = self.vector(pusher, "origin") - oldorg;
        if f64::from(step.length()) > SNAP_LENGTH {
            self.set_vector(pusher, "origin", oldorg);
            let along = PushMove {
                step,
                movetime: 0.0,
                turn: None,
            };
            self.push(pusher, &along)?;
        }
        Ok(())
    }

    /// `SV_PushMove` (PHYS-3.2, QW-6.5), and `SV_PushRotate` for a pusher that turns (H2-12.5).
    fn push_move(&mut self, pusher: usize, movetime: f32) -> Result<(), RunError> {
        let velocity = self.vector(pusher, "velocity");
        let turn = match self.server.rules.pusher_turn {
            PusherTurn::TurnsRiders => return self.push_and_turn_for(pusher, movetime),
            PusherTurn::Ignored => None,
            PusherTurn::Turns => Turn::new(self.angles(pusher, "avelocity"), movetime),
        };
        if velocity.is_zero() && turn.is_none() {
            self.add_ltime(pusher, movetime);
            return Ok(());
        }
        let step = velocity * movetime;
        let pushed = self.push(
            pusher,
            &PushMove {
                step,
                movetime,
                turn,
            },
        )?;
        match (self.server.rules.push, pushed) {
            (Push::ByOrigin, Pushed::Whole) => self.add_ltime(pusher, movetime),
            (Push::ByOrigin, Pushed::Blocked) | (Push::ByTrace | Push::Nudging, _) => {}
        }
        Ok(())
    }

    /// Moves `pusher`'s own clock on by `movetime`.
    fn add_ltime(&mut self, pusher: usize, movetime: f32) {
        let ltime = self.float(pusher, "ltime");
        self.set_float(pusher, "ltime", ltime + movetime);
    }

    /// The loop of `SV_PushMove`, `SV_Push` and `SV_PushRotate` (PHYS-3.3, QW-6.4, H2-12.5):
    /// moves `pusher`, then carries each entity that rides it or is in its way.
    fn push(&mut self, pusher: usize, push: &PushMove) -> Result<Pushed, RunError> {
        let rule = self.server.rules.push;
        let reach = Vec3::splat(match rule {
            Push::ByTrace | Push::ByOrigin => 0.0,
            Push::Nudging => REACH,
        });
        let mins = self.vector(pusher, "absmin") + push.step - reach;
        let maxs = self.vector(pusher, "absmax") + push.step + reach;
        let pushorig = self.vector(pusher, "origin");
        let pushorigangles = self.angles(pusher, "angles");
        self.set_vector(pusher, "origin", pushorig + push.step);
        if let Some(turn) = &push.turn {
            self.set_angles(pusher, "angles", turn.applied_to(pushorigangles));
        }
        match rule {
            Push::ByTrace => self.add_ltime(pusher, push.movetime),
            Push::ByOrigin | Push::Nudging => {}
        }
        self.link(pusher)?;
        let mut moved: Vec<(usize, Vec3)> = Vec::new();
        let mut check = 1;
        while check < self.vm.machine_view().edicts().num_edicts() {
            let n = check;
            check = check.saturating_add(1);
            if self.is_free(n) || !self.pushable(n, push) {
                continue;
            }
            // QW-6.4: already stuck with the pusher out of the way, it is left where it is.
            let stuck_before = match rule {
                Push::ByTrace => false,
                Push::ByOrigin | Push::Nudging => self.stuck_without(pusher, n)?,
            };
            if stuck_before || !self.in_the_way(n, pusher, (mins, maxs))? {
                continue;
            }
            match rule {
                Push::Nudging if moved.len() == MOST_PUSHED => break,
                Push::ByTrace | Push::ByOrigin | Push::Nudging => {}
            }
            let from = self.vector(n, "origin");
            moved.push((n, from));
            let carried = match (rule, &push.turn) {
                (Push::ByTrace, None) => self.carry_by_trace(pusher, n, push.step)?,
                (Push::ByTrace, Some(turn)) => {
                    self.clear_ground(n);
                    if self.rotate_entity(pusher, n, push, turn)? && !self.gives_way(n) {
                        Carried::Blocked
                    } else {
                        Carried::Moved
                    }
                }
                (Push::ByOrigin, _) => self.carry_by_origin(n, push.step)?,
                (Push::Nudging, _) => self.carry_nudging(pusher, n, push.step)?,
            };
            match carried {
                Carried::Moved => {}
                Carried::Left => {
                    moved.pop();
                }
                Carried::Blocked => {
                    match rule {
                        Push::ByTrace => {
                            self.set_vector(n, "origin", from);
                            self.link_and_touch(n)?;
                        }
                        Push::ByOrigin | Push::Nudging => {}
                    }
                    self.set_vector(pusher, "origin", pushorig);
                    if push.turn.is_some() {
                        self.set_angles(pusher, "angles", pushorigangles);
                    }
                    self.link(pusher)?;
                    match rule {
                        Push::ByTrace => self.add_ltime(pusher, -push.movetime),
                        Push::ByOrigin | Push::Nudging => {}
                    }
                    self.run_blocked(pusher, n)?;
                    for (m, from) in moved {
                        self.set_vector(m, "origin", from);
                        if let Some(turn) = &push.turn {
                            self.set_angles(m, "angles", turn.yaw_undone(self.angles(m, "angles")));
                        }
                        self.link(m)?;
                    }
                    return Ok(Pushed::Blocked);
                }
            }
        }
        Ok(Pushed::Whole)
    }

    /// Whether a pusher moves entities of `n`'s movetype. `SV_PushRotate` leaves a
    /// `MOVETYPE_FOLLOW` one too (H2-12.5), and so does FTE's push (PRULE-2.8).
    fn pushable(&self, n: usize, push: &PushMove) -> bool {
        let rule = self.server.rules.push;
        match (self.movetype(n), rule) {
            (MoveType::Push | MoveType::None | MoveType::Noclip, _)
            | (MoveType::Follow | MoveType::AngleNoclip, Push::Nudging) => false,
            (MoveType::Follow, Push::ByTrace | Push::ByOrigin) => push.turn.is_none(),
            _ => true,
        }
    }

    /// Whether `n` stands on `pusher`, or is in a solid inside the box from `mins` to `maxs`
    /// (PHYS-3.3).
    fn in_the_way(
        &self,
        n: usize,
        pusher: usize,
        (mins, maxs): (Vec3, Vec3),
    ) -> Result<bool, RunError> {
        if self.flags(n) & FL_ONGROUND != 0 && self.entity(n, "groundentity") == pusher {
            return Ok(true);
        }
        let (absmin, absmax) = (self.vector(n, "absmin"), self.vector(n, "absmax"));
        let apart = Axis::ALL.iter().any(|&axis| absmin[axis] >= maxs[axis])
            || Axis::ALL.iter().any(|&axis| absmax[axis] <= mins[axis]);
        Ok(!apart && self.stuck(n)?)
    }

    /// `SV_TestEntityPosition`: whether entity `n` is in a solid where it stands.
    pub(super) fn stuck(&self, n: usize) -> Result<bool, RunError> {
        test_entity_position(self, n).map_err(|e| self.error(e))
    }

    /// Whether `n` is in a solid with `pusher` out of the way (QW-6.4).
    fn stuck_without(&mut self, pusher: usize, n: usize) -> Result<bool, RunError> {
        let solid = self.solid_after_push(pusher);
        self.set_float(pusher, "solid", 0.0);
        let stuck = self.stuck(n)?;
        self.set_float(pusher, "solid", solid);
        Ok(stuck)
    }

    /// The `solid` that `pusher` has once it has pushed something: `SOLID_BSP`, as id sets it, or
    /// what it has now when its model is no brush model (PHYS-3.7). FTE gives it back its own.
    pub(super) fn solid_after_push(&self, pusher: usize) -> f32 {
        match self.server.rules.push {
            Push::Nudging => return self.float(pusher, "solid"),
            Push::ByTrace | Push::ByOrigin => {}
        }
        let model = self
            .server
            .collision
            .model(self.float(pusher, "modelindex"));
        model.map_or_else(|| self.float(pusher, "solid"), |_| SOLID_BSP)
    }

    /// "remove the onground flag for non-players" (PHYS-3.4).
    fn clear_ground(&mut self, n: usize) {
        if self.movetype(n) != MoveType::Walk {
            let flags = self.flags(n) & !FL_ONGROUND;
            self.set_flags(n, flags);
        }
    }

    /// Carries `n` by `step` as `SV_PushMove` does (PHYS-3.4, PHYS-3.5).
    fn carry_by_trace(&mut self, pusher: usize, n: usize, step: Vec3) -> Result<Carried, RunError> {
        self.clear_ground(n);
        let solid = self.solid_after_push(pusher);
        self.set_float(pusher, "solid", 0.0);
        self.push_entity(n, step)?;
        self.set_float(pusher, "solid", solid);
        Ok(if self.stuck(n)? && !self.gives_way(n) {
            Carried::Blocked
        } else {
            Carried::Moved
        })
    }

    /// Carries `n` by `step` as QuakeWorld's `SV_Push` does (QW-6.4).
    fn carry_by_origin(&mut self, n: usize, step: Vec3) -> Result<Carried, RunError> {
        let from = self.vector(n, "origin");
        self.set_vector(n, "origin", from + step);
        if self.stuck(n)? {
            // "if it is ok to leave in the old position, do it"
            let origin = self.vector(n, "origin");
            self.set_vector(n, "origin", origin - step);
            if !self.stuck(n)? {
                return Ok(Carried::Left);
            }
            if !self.gives_way(n) {
                return Ok(Carried::Blocked);
            }
        }
        self.link(n)?;
        Ok(Carried::Moved)
    }

    /// Whether `n`, still in a solid, lets the pusher go on: a point does, and what clips nothing
    /// becomes a flat "corpse" (PHYS-3.5, QW-6.4, H2-12.5).
    fn gives_way(&mut self, n: usize) -> bool {
        if self.is_flat(n) {
            return true;
        }
        if self.solid(n).clips() {
            return false;
        }
        let flat = Vec3::new(0.0, 0.0, self.vector(n, "mins").z());
        self.set_vector(n, "mins", flat);
        self.set_vector(n, "maxs", flat);
        true
    }

    /// Whether `n` has no width, as a point has none.
    fn is_flat(&self, n: usize) -> bool {
        let (mins, maxs) = (self.vector(n, "mins"), self.vector(n, "maxs"));
        #[expect(
            clippy::float_cmp,
            reason = "spec PHYS-3.5: id compares mins[0] == maxs[0] as floats"
        )]
        let is_flat = mins.x() == maxs.x();
        is_flat
    }

    /// Runs the pusher's `blocked` with `other` the entity that blocks it (PHYS-3.5).
    fn run_blocked(&mut self, pusher: usize, blocker: usize) -> Result<(), RunError> {
        let blocked = self.function(pusher, "blocked");
        if blocked == 0 {
            match self.server.rules.calls {
                Calls::Id => {}
                Calls::Fteqw => self.set_global("other", Slot::ZERO),
            }
            return Ok(());
        }
        let (p, o) = (self.value_of(pusher), self.value_of(blocker));
        self.set_global("self", Slot::from_i32(p));
        self.set_global("other", Slot::from_i32(o));
        self.run(blocked)
    }
}

#[cfg(test)]
mod tests;

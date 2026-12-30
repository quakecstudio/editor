// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_phys.c, WPhys_PushAngles, WPhys_Push, WPhys_PushMove, WPhys_Physics_Pusher

//! FTEQW's doors and platforms: what moves, and takes what stands on it or in its way along
//! (FTEBI-21.30 to 21.33).

use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::double_to_float;
use qs_units::{Bounds, Vec3};

use super::physics::moved_on;
use super::world::Solidity;
use crate::physics::MoveType;
use crate::player::angle_vectors;
use crate::server::{FL_ONGROUND, ServerCall};

/// `PUSHABLE_LIMIT`: the most entities a pusher takes along.
const MOST_PUSHED: usize = 8192;
/// The most that one that turns does, itself among them.
const MOST_TURNED: usize = 1024;
/// How far past its box a pusher looks for what it pushes.
const REACH: f32 = 1.0 / 32.0;
/// How far on a thing is nudged that a push leaves stuck.
const NUDGE: f64 = 1.0 / 8.0;
/// The corners of a cube, which a thing that a turn leaves stuck is nudged to.
const CORNERS: u8 = 8;
/// A think that moves or turns its pusher by more than this pushes.
const SNAP: f32 = 1.0 / 64.0;

/// How far a pusher goes and turns.
#[derive(Clone, Copy, Debug)]
pub(super) struct Push {
    pub(super) step: Vec3,
    pub(super) turn: Vec3,
}

/// Where an entity was before a pusher took it along.
#[derive(Clone, Copy, Debug)]
struct Pushed {
    entity: usize,
    origin: Vec3,
    angles: [f32; 3],
}

/// Whether a pusher went where it was to go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    Moved,
    Blocked,
}

/// What becomes of an entity that a pusher leaves stuck.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Obstacle {
    /// It is dead or a thing that nothing meets, and is crushed; or the pusher is a liquid.
    Passed,
    Blocks,
}

impl ServerCall<'_, '_, '_> {
    /// `WPhys_Physics_Pusher` (FTEBI-21.30).
    pub(super) fn move_pusher(&mut self, n: usize) -> Result<(), RunError> {
        let before = self.float(n, "ltime");
        let thinktime = self.float(n, "nextthink");
        let frametime = self.server.fteqw.frametime;
        let movetime = if f64::from(thinktime) < f64::from(before) + frametime {
            (thinktime - before).max(0.0)
        } else {
            double_to_float(frametime)
        };
        if movetime != 0.0 {
            self.push_for(n, movetime)?;
        }
        if !(thinktime > before && thinktime <= self.float(n, "ltime")) {
            return Ok(());
        }
        let origin = self.vector(n, "origin");
        let angles = self.angles(n, "angles");
        self.set_float(n, "nextthink", 0.0);
        self.set_time(self.clock());
        self.run_think_function(n)?;
        if self.is_free(n) {
            return Ok(());
        }
        let push = Push {
            step: self.vector(n, "origin") - origin,
            turn: Vec3::from(self.angles(n, "angles")) - Vec3::from(angles),
        };
        if push.step.length() + push.turn.length() > SNAP {
            self.set_vector(n, "origin", origin);
            self.set_angles(n, "angles", angles);
            self.push_by(n, push)?;
        }
        Ok(())
    }

    /// `WPhys_PushMove`: the pusher goes on for `movetime`, and so does its own clock unless
    /// something blocks it.
    fn push_for(&mut self, n: usize, movetime: f32) -> Result<(), RunError> {
        let velocity = self.vector(n, "velocity");
        let turning = Vec3::from(self.angles(n, "avelocity"));
        let still = velocity.is_zero() && turning.is_zero();
        let push = Push {
            step: velocity * movetime,
            turn: turning * movetime,
        };
        if still || self.push_by(n, push)? == Outcome::Moved {
            let ltime = self.float(n, "ltime") + movetime;
            self.set_float(n, "ltime", ltime);
        }
        Ok(())
    }

    /// `PF_pushmove`: whether a pusher that the program moves itself could go.
    pub(super) fn push_all(&mut self, pusher: usize, push: Push) -> Result<bool, RunError> {
        Ok(self.push_by(pusher, push)? == Outcome::Moved)
    }

    /// `WPhys_Push` (FTEBI-21.31).
    fn push_by(&mut self, pusher: usize, push: Push) -> Result<Outcome, RunError> {
        if !push.turn.is_zero() {
            return self.turn_by(pusher, push);
        }
        let Push { step, .. } = push;
        let from = self.vector(pusher, "origin");
        let reach = self.space(pusher).moved(step).grown(Vec3::splat(REACH));
        self.set_vector(pusher, "origin", from + step);
        self.link(pusher)?;
        let mut moved: Vec<Pushed> = Vec::new();
        let mut n = 1;
        while n < self.vm.machine_view().edicts().num_edicts() {
            let check = n;
            n = n.saturating_add(1);
            if self.movetype(check) == MoveType::Follow
                || !self.is_in_the_way(pusher, check, reach)?
                || self.stuck_without(pusher, check)?
            {
                continue;
            }
            if moved.len() == MOST_PUSHED {
                break;
            }
            let was = self.pushed(check);
            if self.entity(check, "groundentity") != pusher {
                self.leave_ground(check);
            }
            self.set_vector(check, "origin", was.origin + step);
            let stuck = if self.float(pusher, "skin") < 0.0 {
                self.stuck_without(pusher, check)?
            } else {
                self.stuck_in(check)?.is_some()
            };
            if !stuck || self.nudged_on(check, step)? {
                self.link(check)?;
                moved.push(was);
                continue;
            }
            self.set_vector(check, "origin", was.origin);
            if self.stuck_in(check)?.is_none() {
                // Left where it was, it falls after a platform that goes down.
                if self.movetype(check) != MoveType::Walk {
                    self.leave_ground(check);
                }
                continue;
            }
            moved.push(was);
            if self.is_crushed(pusher, check)? == Obstacle::Passed {
                continue;
            }
            self.set_vector(pusher, "origin", from);
            self.link(pusher)?;
            if !self.run_blocked(pusher, check)? {
                self.set_global("other", Slot::from_i32(0));
            }
            for was in moved {
                self.set_vector(was.entity, "origin", was.origin);
                self.link(was.entity)?;
            }
            return Ok(Outcome::Blocked);
        }
        Ok(Outcome::Moved)
    }

    /// `WPhys_PushAngles`: a pusher that turns, and takes what is on it round with it
    /// (FTEBI-21.32).
    fn turn_by(&mut self, pusher: usize, push: Push) -> Result<Outcome, RunError> {
        let Push { step, turn } = push;
        let reach = self.space(pusher).moved(step);
        let (forward, right, up) = angle_vectors((-turn).get());
        let mut moved = vec![self.pushed(pusher)];
        self.set_vector(pusher, "origin", self.vector(pusher, "origin") + step);
        let angles = Vec3::from(self.angles(pusher, "angles")) + turn;
        self.set_angles(pusher, "angles", angles.get());
        self.link(pusher)?;
        let movetype = self.movetype(pusher);
        let mut n = 1;
        while movetype != MoveType::PushPull && n < self.vm.machine_view().edicts().num_edicts() {
            let check = n;
            n = n.saturating_add(1);
            if !self.is_in_the_way(pusher, check, reach)? {
                continue;
            }
            if movetype == MoveType::Push || self.entity(check, "groundentity") == pusher {
                if moved.len() == MOST_TURNED {
                    continue;
                }
                let was = self.pushed(check);
                moved.push(was);
                let to = was.origin + step;
                let offset = to - self.vector(pusher, "origin");
                let round = Vec3::new(offset.dot(forward), -offset.dot(right), offset.dot(up));
                self.set_vector(check, "origin", to + (round - offset));
                let angles = Vec3::from(was.angles) + turn;
                self.set_angles(check, "angles", angles.get());
                if self.movetype(check) != MoveType::Walk {
                    self.leave_ground(check);
                }
                if self.entity(check, "groundentity") != pusher {
                    self.set_entity_raw(check, "groundentity", 0);
                }
                if self.stuck_in(check)?.is_none() {
                    self.link(check)?;
                    continue;
                }
                self.set_vector(check, "origin", was.origin);
                if self.stuck_in(check)?.is_none() {
                    moved.pop();
                    continue;
                }
                self.push_fteqw(check, step)?;
                if self.stuck_in(check)?.is_none() {
                    continue;
                }
                if self.nudged_about(check)? {
                    self.link(check)?;
                    continue;
                }
            }
            // A liquid that turns leaves a corpse as it is, which one that does not crushes.
            let size = self.size_of(check);
            #[expect(
                clippy::float_cmp,
                reason = "spec FTEBI-21.33: FTE compares mins and maxs"
            )]
            let flat = size.mins().x() == size.maxs().x();
            if (!flat && self.float(pusher, "skin") < 0.0)
                || self.is_crushed(pusher, check)? == Obstacle::Passed
            {
                continue;
            }
            self.run_blocked(pusher, check)?;
            for was in moved.into_iter().rev() {
                self.set_vector(was.entity, "origin", was.origin);
                self.set_angles(was.entity, "angles", was.angles);
                self.link(was.entity)?;
            }
            return Ok(Outcome::Blocked);
        }
        for was in moved.into_iter().rev() {
            self.touch_triggers(was.entity)?;
        }
        Ok(Outcome::Moved)
    }

    fn pushed(&self, entity: usize) -> Pushed {
        Pushed {
            entity,
            origin: self.vector(entity, "origin"),
            angles: self.angles(entity, "angles"),
        }
    }

    fn leave_ground(&mut self, n: usize) {
        self.set_flags(n, self.flags(n) & !FL_ONGROUND);
    }

    /// Whether entity `check` can be pushed, and stands on `pusher` or is stuck in `reach`.
    fn is_in_the_way(
        &mut self,
        pusher: usize,
        check: usize,
        reach: Bounds,
    ) -> Result<bool, RunError> {
        if self.is_free(check)
            || matches!(
                self.movetype(check),
                MoveType::Push | MoveType::None | MoveType::Noclip | MoveType::AngleNoclip
            )
        {
            return Ok(false);
        }
        let rides =
            self.flags(check) & FL_ONGROUND != 0 && self.entity(check, "groundentity") == pusher;
        Ok(rides || (self.space(check).overlaps(reach) && self.stuck_in(check)?.is_some()))
    }

    /// Whether entity `check` is stuck in something else than `pusher`.
    fn stuck_without(&mut self, pusher: usize, check: usize) -> Result<bool, RunError> {
        let solid = self.float(pusher, "solid");
        self.set_float(pusher, "solid", 0.0);
        let stuck = self.stuck_in(check);
        self.set_float(pusher, "solid", solid);
        Ok(stuck?.is_some())
    }

    /// Whether a nudge the way of `step` frees entity `n`.
    fn nudged_on(&mut self, n: usize, step: Vec3) -> Result<bool, RunError> {
        let scale = NUDGE / f64::from(step.length());
        let origin = moved_on(self.vector(n, "origin"), scale, step);
        self.set_vector(n, "origin", origin);
        Ok(self.stuck_in(n)?.is_none())
    }

    /// Whether a nudge along x, y and z frees entity `n`.
    fn nudged_about(&mut self, n: usize) -> Result<bool, RunError> {
        let origin = self.vector(n, "origin").get();
        for corner in 0..CORNERS {
            let mut bit = 1;
            let nudged = origin.map(|part| {
                let nudge = if corner & bit == 0 { NUDGE } else { -NUDGE };
                bit <<= 1;
                double_to_float(f64::from(part) + nudge)
            });
            self.set_vector(n, "origin", Vec3::from(nudged));
            if self.stuck_in(n)?.is_none() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// What becomes of entity `check`, which `pusher` leaves stuck (FTEBI-21.33).
    fn is_crushed(&mut self, pusher: usize, check: usize) -> Result<Obstacle, RunError> {
        let size = self.size_of(check);
        #[expect(
            clippy::float_cmp,
            reason = "spec FTEBI-21.33: FTE compares mins and maxs"
        )]
        let flat = size.mins().x() == size.maxs().x();
        let corpse = matches!(self.solidity(check), Solidity::Not | Solidity::Trigger);
        if flat {
            self.link(check)?;
            return Ok(Obstacle::Passed);
        }
        if corpse {
            let point = Vec3::new(0.0, 0.0, size.mins().z());
            self.set_vector(check, "mins", point);
            self.set_vector(check, "maxs", point);
            self.link(check)?;
            return Ok(Obstacle::Passed);
        }
        Ok(if self.float(pusher, "skin") < 0.0 {
            Obstacle::Passed
        } else {
            Obstacle::Blocks
        })
    }

    /// Runs the `blocked` of `pusher`, which `check` stops. Whether it has one.
    fn run_blocked(&mut self, pusher: usize, check: usize) -> Result<bool, RunError> {
        let blocked = self.function(pusher, "blocked");
        if blocked == 0 {
            return Ok(false);
        }
        let (pusher, check) = (self.value_of(pusher), self.value_of(check));
        self.set_global("self", Slot::from_i32(pusher));
        self.set_global("other", Slot::from_i32(check));
        self.run(blocked)?;
        Ok(true)
    }
}

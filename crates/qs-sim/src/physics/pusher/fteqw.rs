// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_phys.c, WPhys_PushAngles, WPhys_Push, WPhys_PushMove, WPhys_Physics_Pusher

//! What only FTEQW's pushers do: one that turns takes what is on it round with it (FTEBI-21.32),
//! and one that leaves something stuck nudges it on (FTEBI-21.31).

use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::double_to_float;
use qs_units::{Bounds, Vec3};

use super::{Carried, NUDGE, PushMove, Pushed, SNAP_LENGTH};
use crate::collision::touch_all_links;
use crate::physics::MoveType;
use crate::player::angle_vectors;
use crate::server::{FL_ONGROUND, ServerCall};

/// The most places that one that turns keeps, its own among them.
const MOST_TURNED: usize = 1024;
/// The corners of a cube, which what a turn leaves stuck is nudged to.
const CORNERS: u8 = 8;

/// Where an entity was before a pusher took it along.
#[derive(Clone, Copy, Debug)]
struct Was {
    entity: usize,
    origin: Vec3,
    angles: [f32; 3],
}

impl ServerCall<'_, '_, '_> {
    /// The push along the move and the turn that the pusher's think made, from `origin` and
    /// `angles` (PRULE-2.9).
    pub(super) fn push_and_turn_from(
        &mut self,
        pusher: usize,
        (origin, angles): (Vec3, [f32; 3]),
    ) -> Result<(), RunError> {
        if self.is_free(pusher) {
            return Ok(());
        }
        let step = self.vector(pusher, "origin") - origin;
        let turn = Vec3::from(self.angles(pusher, "angles")) - Vec3::from(angles);
        if f64::from(step.length() + turn.length()) > SNAP_LENGTH {
            self.set_vector(pusher, "origin", origin);
            self.set_angles(pusher, "angles", angles);
            self.push_and_turn(pusher, (step, turn))?;
        }
        Ok(())
    }

    /// `WPhys_PushMove`: the pusher goes on for `movetime`, and so does its own clock unless
    /// something blocks it (FTEBI-21.30).
    pub(super) fn push_and_turn_for(
        &mut self,
        pusher: usize,
        movetime: f32,
    ) -> Result<(), RunError> {
        let velocity = self.vector(pusher, "velocity");
        let avelocity = Vec3::from(self.angles(pusher, "avelocity"));
        let is_still = velocity.is_zero() && avelocity.is_zero();
        let way = (velocity * movetime, avelocity * movetime);
        if is_still || self.push_and_turn(pusher, way)? == Pushed::Whole {
            self.add_ltime(pusher, movetime);
        }
        Ok(())
    }

    /// `WPhys_Push`: the pusher goes by `step` and turns by `turn`, which one in a program for the
    /// re-release does not (FTEBI-21.31).
    pub(crate) fn push_and_turn(
        &mut self,
        pusher: usize,
        (step, turn): (Vec3, Vec3),
    ) -> Result<Pushed, RunError> {
        if !turn.is_zero() && !self.is_rerelease() {
            return self.push_turned(pusher, (step, turn));
        }
        let along = PushMove {
            step,
            movetime: 0.0,
            turn: None,
        };
        self.push(pusher, &along)
    }

    /// Carries `n` by `step`, and a little further when that leaves it stuck.
    pub(super) fn carry_nudging(
        &mut self,
        pusher: usize,
        n: usize,
        step: Vec3,
    ) -> Result<Carried, RunError> {
        let is_contents = self.float(pusher, "skin") < 0.0;
        if self.entity(n, "groundentity") != pusher {
            let flags = self.flags(n) & !FL_ONGROUND;
            self.set_flags(n, flags);
        }
        let from = self.vector(n, "origin");
        self.set_vector(n, "origin", from + step);
        let stuck = if is_contents {
            self.stuck_without(pusher, n)?
        } else {
            self.stuck(n)?
        };
        if !stuck || self.nudged_on(n, step)? {
            self.link(n)?;
            return Ok(Carried::Moved);
        }
        // "if it is ok to leave in the old position, do it"
        self.set_vector(n, "origin", from);
        if !self.stuck(n)? {
            self.clear_ground(n);
            return Ok(Carried::Left);
        }
        if self.gives_way(n) {
            self.link(n)?;
            return Ok(Carried::Moved);
        }
        Ok(if is_contents {
            Carried::Moved
        } else {
            Carried::Blocked
        })
    }

    /// Whether a nudge the way of `step` frees entity `n`. A step of 0 has no way, for which FTE
    /// divides by 0.
    fn nudged_on(&mut self, n: usize, step: Vec3) -> Result<bool, RunError> {
        if step.is_zero() {
            return Ok(false);
        }
        let scale = NUDGE / f64::from(step.length());
        let origin = self.vector(n, "origin");
        let origin = self.server.rules.moved_on(origin, scale, step);
        self.set_vector(n, "origin", origin);
        Ok(!self.stuck(n)?)
    }

    /// `WPhys_PushAngles`: a pusher that turns, and takes what is on it round with it
    /// (FTEBI-21.32).
    fn push_turned(
        &mut self,
        pusher: usize,
        (step, turn): (Vec3, Vec3),
    ) -> Result<Pushed, RunError> {
        let mins = self.vector(pusher, "absmin") + step;
        let maxs = self.vector(pusher, "absmax") + step;
        let mut moved = vec![self.place_of(pusher)];
        self.set_vector(pusher, "origin", self.vector(pusher, "origin") + step);
        let angles = Vec3::from(self.angles(pusher, "angles")) + turn;
        self.set_angles(pusher, "angles", angles.get());
        self.link(pusher)?;
        let movetype = self.movetype(pusher);
        let mut check = 1;
        while movetype != MoveType::PushPull && check < self.vm.machine_view().edicts().num_edicts()
        {
            let n = check;
            check = check.saturating_add(1);
            let is_still = matches!(
                self.movetype(n),
                MoveType::Push | MoveType::None | MoveType::Noclip | MoveType::AngleNoclip
            );
            if self.is_free(n) || is_still || !self.in_the_way(n, pusher, (mins, maxs))? {
                continue;
            }
            if movetype == MoveType::Push || self.entity(n, "groundentity") == pusher {
                if moved.len() == MOST_TURNED {
                    continue;
                }
                let was = self.place_of(n);
                moved.push(was);
                match self.carry_round(pusher, was, (step, turn))? {
                    Carried::Moved => continue,
                    Carried::Left => {
                        moved.pop();
                        continue;
                    }
                    Carried::Blocked => {}
                }
            }
            if self.is_passed(pusher, n)? {
                continue;
            }
            let blocked = self.function(pusher, "blocked");
            if blocked != 0 {
                let (p, o) = (self.value_of(pusher), self.value_of(n));
                self.set_global("self", Slot::from_i32(p));
                self.set_global("other", Slot::from_i32(o));
                self.run(blocked)?;
            }
            // "go backwards, so if the same entity was pushed twice, it goes back to the original
            // position"
            for was in moved.into_iter().rev() {
                self.set_vector(was.entity, "origin", was.origin);
                self.set_angles(was.entity, "angles", was.angles);
                self.link(was.entity)?;
            }
            return Ok(Pushed::Blocked);
        }
        for was in moved.into_iter().rev() {
            let n = was.entity;
            let space = Bounds::new(self.vector(n, "absmin"), self.vector(n, "absmax"));
            touch_all_links(self, n, space).map_err(|error| self.error(error))?;
        }
        Ok(Pushed::Whole)
    }

    fn place_of(&self, entity: usize) -> Was {
        Was {
            entity,
            origin: self.vector(entity, "origin"),
            angles: self.angles(entity, "angles"),
        }
    }

    /// Takes the entity that stood at `was` round with `pusher`, which has gone by `step` and turned
    /// by `turn`.
    fn carry_round(
        &mut self,
        pusher: usize,
        was: Was,
        (step, turn): (Vec3, Vec3),
    ) -> Result<Carried, RunError> {
        let n = was.entity;
        let (forward, right, up) = angle_vectors((-turn).get());
        let to = was.origin + step;
        let offset = to - self.vector(pusher, "origin");
        let round = Vec3::new(offset.dot(forward), -offset.dot(right), offset.dot(up));
        self.set_vector(n, "origin", to + (round - offset));
        let angles = Vec3::from(was.angles) + turn;
        self.set_angles(n, "angles", angles.get());
        self.clear_ground(n);
        // "may have pushed them off an edge"
        if self.entity(n, "groundentity") != pusher {
            self.set_entity(n, "groundentity", 0);
        }
        if !self.stuck(n)? {
            self.link(n)?;
            return Ok(Carried::Moved);
        }
        self.set_vector(n, "origin", was.origin);
        if !self.stuck(n)? {
            return Ok(Carried::Left);
        }
        self.push_entity(n, step)?;
        if !self.stuck(n)? {
            return Ok(Carried::Moved);
        }
        if self.nudged_about(n)? {
            self.link(n)?;
            return Ok(Carried::Moved);
        }
        Ok(Carried::Blocked)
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
            if !self.stuck(n)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether a pusher that turns goes on past `n`, which is stuck: a point and what clips
    /// nothing let it, and all do when it is contents, which leaves a corpse its size
    /// (FTEBI-21.33).
    fn is_passed(&mut self, pusher: usize, n: usize) -> Result<bool, RunError> {
        let is_contents = self.float(pusher, "skin") < 0.0;
        if (is_contents && !self.is_flat(n)) || !self.gives_way(n) {
            return Ok(is_contents);
        }
        self.link(n)?;
        Ok(true)
    }
}

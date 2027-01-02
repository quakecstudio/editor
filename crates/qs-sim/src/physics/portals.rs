// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_phys.c, WPhys_PortalTransform, WPhys_FlyMove, WPhys_PushEntity
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pmove.c, PM_PortalTransform

//! Moves that go on through a portal, which only FTEQW has (PRULE-2.19, FTEBI-21.21).

use qc_builtins::fte::Axes;
use qc_types::Slot;
use qc_vm::RunError;
use qs_units::{DVec3, Vec3};

use super::Met;
use crate::builtins::{PARM0, PARM1};
use crate::clients::ClientId;
use crate::collision::{FL_MONSTER, MoveFlags, MoveKind, Solid};
use crate::player::angle_vectors;
use crate::pmove::{Crossing, DOWN, to_eighth};
use crate::server::ServerCall;

/// A player that comes out of a portal another way up than it went in goes this fast at least.
const EXIT_SPEED: f32 = 200.0;
/// The cosine of the most that its way down turns without that.
const SAME_WAY_DOWN: f32 = 0.7;

/// The globals that hold the vectors a `camera_transform` turns.
const VECTORS: [&str; 3] = ["v_forward", "v_right", "v_up"];

impl ServerCall<'_, '_, '_> {
    /// The move of `ent` from where it is to `end`, and the rest of it on the other side when it
    /// meets a portal.
    pub(super) fn move_through_portals(
        &mut self,
        ent: usize,
        end: Vec3,
        kind: MoveKind,
    ) -> Result<Met, RunError> {
        let flags = MoveFlags::from(kind);
        let (mins, maxs) = (self.vector(ent, "mins"), self.vector(ent, "maxs"));
        let line = (self.vector(ent, "origin"), mins, maxs, end);
        let impact = self.world_move(line, flags, ent)?;
        let portal = impact
            .trace
            .ent
            .filter(|&hit| self.solid(hit) == Solid::Portal);
        let Some(portal) = portal else {
            return Ok(Met {
                impact,
                end,
                portal: None,
            });
        };
        let at = impact.trace.endpos;
        let (from, rest) = self.portal_transform(ent, portal, (at, end - at))?;
        let end = from + rest;
        let line = (from, mins, maxs, end);
        Ok(Met {
            impact: self.world_move(line, flags, ent)?,
            end,
            portal: Some(impact.trace.fraction),
        })
    }

    /// `WPhys_PortalTransform`: takes `ent` through `portal`. `from` is where it is on this side,
    /// and `rest` the rest of its move. The same two on the other side are returned.
    fn portal_transform(
        &mut self,
        ent: usize,
        portal: usize,
        (from, rest): (Vec3, Vec3),
    ) -> Result<(Vec3, Vec3), RunError> {
        let was = self.global("self");
        let value = self.value_of(portal);
        self.set_global("self", Slot::from_i32(value));
        let transform = self.progs_raw(portal, "camera_transform");
        let gravity = self.progs_vector(ent, "gravitydir");
        let falls_as_world = gravity.is_zero();
        let down = if falls_as_world { DOWN } else { gravity };
        let vectors = [self.vector(ent, "velocity"), rest, down];
        let (from, [velocity, rest, _]) =
            self.transform(transform, (from, self.angles(ent, "angles")), vectors)?;
        self.set_vector(ent, "velocity", velocity);
        // "monsters get their gravitydir set if it isn't already, to ensure that they still work"
        if self.flags(ent) & FL_MONSTER != 0 && falls_as_world {
            self.set_progs_vector(ent, "gravitydir", DOWN);
        }
        self.turn_through_portal(ent, transform, from)?;
        self.set_global("self", was);
        Ok((from, rest))
    }

    /// Runs a portal's `camera_transform`, with `self` the portal, for what is at a place with these
    /// angles: where it comes out, and its `vectors` there.
    fn transform(
        &mut self,
        transform: i32,
        (from, angles): (Vec3, [f32; 3]),
        vectors: [Vec3; 3],
    ) -> Result<(Vec3, [Vec3; 3]), RunError> {
        self.vm.set_parm_vector(PARM0, from);
        self.vm.set_parm_vector(PARM1, Vec3::from(angles));
        for (name, vector) in VECTORS.into_iter().zip(vectors) {
            self.set_global_vector(name, vector);
        }
        self.run(transform)?;
        let from = self.vm.returned_vector();
        Ok((from, VECTORS.map(|name| self.global_vector(name))))
    }

    /// `PM_PortalTransform` (FTEBI-21.49): a player's move as it goes on beyond `portal`, at an
    /// eighth of a unit; `None` when it does not fit there, as `fits` says.
    pub(crate) fn cross_portal(
        &mut self,
        portal: usize,
        crossing: Crossing,
        fits: impl FnOnce(&Self, Vec3) -> Result<bool, RunError>,
    ) -> Result<Option<Crossing>, RunError> {
        let was = self.global("self");
        let value = self.value_of(portal);
        self.set_global("self", Slot::from_i32(value));
        let transform = self.progs_raw(portal, "camera_transform");
        let down = if crossing.down.is_zero() {
            DOWN
        } else {
            crossing.down
        };
        let vectors = [crossing.velocity, crossing.rest, down];
        let (from, [mut velocity, rest, turned]) =
            self.transform(transform, (crossing.from, crossing.angles), vectors)?;
        let from = from.map(to_eighth);
        let beyond = if fits(self, from)? {
            if turned.dot(crossing.down) < SAME_WAY_DOWN {
                let speed = f64::from(velocity.dot(velocity)).sqrt();
                if speed < f64::from(EXIT_SPEED) {
                    velocity = (DVec3::from(velocity) * (f64::from(EXIT_SPEED) / speed)).to_f32();
                }
            }
            let (forward, right, up) = angle_vectors(crossing.angles);
            let (_, [forward, _, up]) =
                self.transform(transform, (from, crossing.angles), [forward, right, up])?;
            let faced = Axes::of_directions([forward.get(), Vec3::ZERO.get(), up.get()]);
            Some(Crossing {
                from,
                rest,
                velocity,
                angles: faced.view_angles(),
                down: crossing.down,
            })
        } else {
            None
        };
        self.set_global("self", was);
        Ok(beyond)
    }

    /// The portal's second run: turns `ent`, which comes out at `from`, by the axes that it faces
    /// along.
    fn turn_through_portal(
        &mut self,
        ent: usize,
        transform: i32,
        from: Vec3,
    ) -> Result<(), RunError> {
        let signs = self.server.builtins.engine().mesh_signs();
        let is_player =
            ClientId::of_edict(ent).is_some_and(|id| self.server.clients.get(id).is_some());
        // A player's are the ones it looks along, which go the other way up.
        let flipped = |[pitch, yaw, roll]: [f32; 3]| [pitch * signs.pitch(), yaw, roll];
        let angles = if is_player {
            self.angles(ent, "v_angle")
        } else {
            flipped(self.angles(ent, "angles"))
        };
        let [forward, left, up] = Axes::of_angles(angles).directions().map(Vec3::from);
        let (_, [forward, _, up]) =
            self.transform(transform, (from, angles), [forward, -left, up])?;
        let faced = Axes::of_directions([forward.get(), Vec3::ZERO.get(), up.get()]);
        let faced = faced.mesh_angles(signs);
        self.set_angles(ent, "angles", faced);
        if is_player {
            self.set_angles(ent, "v_angle", flipped(faced));
            self.set_float(ent, "fixangle", 1.0);
        }
        Ok(())
    }
}

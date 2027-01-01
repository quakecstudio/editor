// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_phys.c, WPhys_PortalTransform, WPhys_FlyMove, WPhys_PushEntity

//! Moves that go on through a portal, which only FTEQW has (PRULE-2.19, FTEBI-21.21).

use qc_builtins::fte::Axes;
use qc_types::Slot;
use qc_vm::RunError;
use qs_units::Vec3;

use super::Met;
use crate::builtins::{PARM0, PARM1};
use crate::clients::ClientId;
use crate::collision::{FL_MONSTER, MoveFlags, MoveKind, Solid};
use crate::server::ServerCall;

/// The way down, for an entity with no `gravitydir`.
const DOWN: Vec3 = Vec3::new(0.0, 0.0, -1.0);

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
        self.vm.set_parm_vector(PARM0, from);
        let angles = Vec3::from(self.angles(ent, "angles"));
        self.vm.set_parm_vector(PARM1, angles);
        self.set_global_vector("v_forward", self.vector(ent, "velocity"));
        self.set_global_vector("v_right", rest);
        self.set_global_vector("v_up", if falls_as_world { DOWN } else { gravity });
        self.run(transform)?;
        let from = self.vm.returned_vector();
        let velocity = self.global_vector("v_forward");
        self.set_vector(ent, "velocity", velocity);
        let rest = self.global_vector("v_right");
        // "monsters get their gravitydir set if it isn't already, to ensure that they still work"
        if self.flags(ent) & FL_MONSTER != 0 && falls_as_world {
            self.set_progs_vector(ent, "gravitydir", DOWN);
        }
        self.turn_through_portal(ent, transform, from)?;
        self.set_global("self", was);
        Ok((from, rest))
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
        self.vm.set_parm_vector(PARM0, from);
        self.vm.set_parm_vector(PARM1, Vec3::from(angles));
        let [forward, left, up] = Axes::of_angles(angles).directions().map(Vec3::from);
        self.set_global_vector("v_forward", forward);
        self.set_global_vector("v_right", -left);
        self.set_global_vector("v_up", up);
        self.run(transform)?;
        let forward = self.global_vector("v_forward").get();
        let up = self.global_vector("v_up").get();
        let faced = Axes::of_directions([forward, Vec3::ZERO.get(), up]).mesh_angles(signs);
        self.set_angles(ent, "angles", faced);
        if is_player {
            self.set_angles(ent, "v_angle", flipped(faced));
            self.set_float(ent, "fixangle", 1.0);
        }
        Ok(())
    }
}

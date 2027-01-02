// SPDX-License-Identifier: GPL-3.0-or-later

//! What a player that FTEQW moves can meet, as its move asks for it (FTEBI-21.47): the map and the
//! entities near it, with the portals that the program's own functions take it through.

use qc_vm::RunError;
use qs_units::{Bounds, Vec3};

use super::{Met, Moved};
use crate::collision::contents::Contents;
use crate::collision::{CollisionError, FtePhysEnts, Portals, Trace};
use crate::pmove::{Crossing, Fit, PlayerMove, PointContents, Surroundings};
use crate::server::ServerCall;

/// The entities near a player, and the server that runs the functions of the portals among them.
pub(super) struct Around<'c, 'm, 'a, 'p> {
    call: &'c mut ServerCall<'m, 'a, 'p>,
    bodies: FtePhysEnts,
}

impl<'c, 'm, 'a, 'p> Around<'c, 'm, 'a, 'p> {
    /// What player `n` can meet as it moves from `origin`.
    pub(super) fn new(
        call: &'c mut ServerCall<'m, 'a, 'p>,
        n: usize,
        origin: Vec3,
    ) -> Result<Self, RunError> {
        let bodies = FtePhysEnts::near(call, n, origin)
            .ok_or_else(|| call.error(CollisionError::PushWithoutBsp))?;
        Ok(Self { call, bodies })
    }

    pub(super) const fn call(&mut self) -> &mut ServerCall<'m, 'a, 'p> {
        self.call
    }
}

impl Surroundings for Around<'_, '_, '_, '_> {
    type Error = RunError;

    fn trace(&self, line: (Vec3, Vec3), size: Bounds) -> Result<Trace, RunError> {
        let trace = self.bodies.trace(&self.call.server.collision, line, size);
        trace.map_err(|error| self.call.error(error))
    }

    fn fit(&self, place: Vec3, size: Bounds) -> Result<Fit, RunError> {
        let collision = &self.call.server.collision;
        let fit = self.bodies.fit(collision, place, size, Portals::Counted);
        fit.map_err(|error| self.call.error(error))
    }

    fn point_contents(&self, point: Vec3) -> Result<PointContents, RunError> {
        let contents = self.bodies.contents(&self.call.server.collision, point);
        let contents = contents.map_err(|error| self.call.error(error))?;
        Ok(PointContents {
            contents: contents.quake(),
            swim_up: contents.liquid().map(PointContents::swim_up),
        })
    }

    fn has_ladder(&self, place: Vec3, size: Bounds) -> Result<bool, RunError> {
        let collision = &self.call.server.collision;
        let contents = self.bodies.contents_about(collision, place, size);
        let contents = contents.map_err(|error| self.call.error(error))?;
        Ok(contents.meets(Contents::LADDER))
    }

    fn cross(
        &mut self,
        ent: usize,
        crossing: Crossing,
        size: Bounds,
    ) -> Result<Option<Crossing>, RunError> {
        let Self { call, bodies } = self;
        let Some(portal) = bodies.get(ent).filter(|body| body.is_portal()) else {
            return Ok(None);
        };
        call.cross_portal(portal.info, crossing, |call, place| {
            let fit = bodies.fit(&call.server.collision, place, size, Portals::Ignored);
            Ok(fit.map_err(|error| call.error(error))? != Fit::Blocked)
        })
    }
}

impl From<&PlayerMove<Around<'_, '_, '_, '_>>> for Moved {
    fn from(pm: &PlayerMove<Around<'_, '_, '_, '_>>) -> Self {
        let body = |number: usize| pm.around.bodies.get(number);
        Self {
            origin: pm.origin,
            velocity: pm.velocity,
            angles: pm.angles,
            down: pm.down,
            safe: pm.safe,
            oldbuttons: pm.oldbuttons,
            waterjumptime: pm.waterjumptime,
            waterlevel: pm.waterlevel,
            watertype: pm.watertype,
            ground: pm.onground.and_then(body).map(|body| body.info),
            met: pm
                .touches
                .iter()
                .filter_map(|touch| {
                    let body = body(touch.physent)?;
                    Some(Met {
                        ent: body.info,
                        touches: body.touches,
                        velocity: touch.velocity,
                    })
                })
                .collect(),
        }
    }
}

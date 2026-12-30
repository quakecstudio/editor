// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_getsurfacenumpoints, PF_getsurfacepoint, PF_getsurfacenormal, PF_getsurfacetexture, PF_getsurfacenearpoint, PF_getsurfaceclippedpoint, PF_getsurfacenumtriangles, PF_getsurfacetriangle, PF_getsurfacepointattribute, PF_checkpvs, PF_checkcommand, PF_physics_supported, PF_physics_enable, PF_physics_addforce, PF_physics_addtorque

//! FTEQW's builtins that look at the map (FTEBI-20).

use qc_builtins::BuiltinError;
use qc_builtins::fte::{Call, Function};
use qc_vm::convert::int_to_float;
use qc_vm::{Context, RunError};
use qs_units::Vec3;

use super::surfaces::{Attribute, ModelIndex, Surface, Surfaces};
use crate::builtins::PARM3;
use crate::collision::whole;
use crate::console::command_names;
use crate::server::{Server, ServerCall};

/// `PF_checkcommand`'s answer for a setting.
const IS_SETTING: f32 = 3.0;

type Outcome = Result<(), BuiltinError>;

/// A call of a builtin that needs the map.
pub(super) struct MapCall<'c, 'm, 'p> {
    pub(super) server: &'c mut Server,
    pub(super) context: &'c mut Context<'m, 'p>,
}

impl<'m, 'p> MapCall<'_, 'm, 'p> {
    /// Answers `function`; `None` when it is another's.
    pub(super) fn map(&mut self, function: Function) -> Option<Result<(), RunError>> {
        let done = match function {
            Function::Getsurfacenumpoints => self.surface_count(Surface::corner_count),
            Function::Getsurfacenumtriangles => self.surface_count(Surface::triangles),
            Function::Getsurfacepoint => self.surface_point(Attribute::Position),
            Function::Getsurfacepointattribute => self.surface_attribute(),
            Function::Getsurfacenormal => self.surface_normal(),
            Function::Getsurfacetexture => self.surface_texture(),
            Function::Getsurfacenearpoint => self.surface_near(),
            Function::Getsurfaceclippedpoint => self.surface_clipped(),
            Function::Getsurfacetriangle => self.surface_triangle(),
            Function::Checkpvs => self.checkpvs(),
            Function::Checkcommand => self.checkcommand(),
            // FTEBI-20.8: there is no rigid body engine to start.
            Function::PhysicsSupported => self.call().return_float(0.0),
            Function::PhysicsEnable | Function::PhysicsAddforce | Function::PhysicsAddtorque => {
                Ok(())
            }
            _ => return None,
        };
        Some(done.map_err(|error| self.call().run_error(error)))
    }

    /// The call as the builtins that need no map see it.
    pub(super) fn call(&mut self) -> Call<'_, 'm, 'p> {
        Call {
            host: self.server,
            context: self.context,
        }
    }

    /// The call as the engine's own code sees it.
    pub(super) fn world(&mut self) -> ServerCall<'_, 'm, 'p> {
        ServerCall::in_builtin(self.context, self.server)
    }

    /// The faces of the model of the entity that is the first parameter.
    fn surfaces(&mut self) -> Result<Option<Surfaces>, BuiltinError> {
        let entity = self.call().edict(0)?;
        let index = self.world().float(entity.index(), "modelindex");
        Ok(
            whole(index)
                .and_then(|index| self.server.surfaces.get(ModelIndex::new(index)).cloned()),
        )
    }

    /// Parameter `n` as a number from 0; `None` for one below it.
    fn number(&mut self, n: u16) -> Result<Option<usize>, BuiltinError> {
        Ok(whole(self.call().float(n)?))
    }

    /// The face that the first two parameters name, with the model's.
    fn surface(&mut self) -> Result<Option<(Surfaces, Surface)>, BuiltinError> {
        let number = self.number(1)?;
        Ok(self.surfaces()?.and_then(|surfaces| {
            let surface = surfaces.surface(number?)?.clone();
            Some((surfaces, surface))
        }))
    }

    fn surface_count(&mut self, count: fn(&Surface) -> usize) -> Outcome {
        let count = self.surface()?.map_or(0, |(_, surface)| count(&surface));
        self.call().return_float(as_float(count))
    }

    fn surface_point(&mut self, attribute: Attribute) -> Outcome {
        let corner = self.number(2)?;
        let value = self
            .surface()?
            .and_then(|(surfaces, surface)| surfaces.attribute(&surface, corner?, attribute));
        self.call().return_vector(value.unwrap_or(Vec3::ZERO).get())
    }

    fn surface_attribute(&mut self) -> Outcome {
        let attribute = self.number(PARM3)?.and_then(|n| Attribute::ALL.get(n));
        match attribute {
            Some(&attribute) => self.surface_point(attribute),
            None => self.call().return_vector(Vec3::ZERO.get()),
        }
    }

    fn surface_normal(&mut self) -> Outcome {
        let normal = self
            .surface()?
            .map_or(Vec3::ZERO, |(_, surface)| surface.normal());
        self.call().return_vector(normal.get())
    }

    fn surface_texture(&mut self) -> Outcome {
        let number = self.call().whole(1)?;
        let surfaces = self.surfaces()?;
        let name = surfaces.as_ref().and_then(|surfaces| {
            if let Ok(number) = usize::try_from(number) {
                return surfaces.texture_of(surfaces.surface(number)?);
            }
            surfaces.texture(usize::try_from((-1_i32).wrapping_sub(number)).ok()?)
        });
        match name {
            Some(name) => self.call().return_string(name.to_vec()),
            None => self.call().return_int(0),
        }
    }

    fn surface_near(&mut self) -> Outcome {
        let point = Vec3::from(self.call().vector(1)?);
        let nearest = self
            .surfaces()?
            .and_then(|surfaces| surfaces.nearest(point));
        self.call().return_float(nearest.map_or(-1.0, as_float))
    }

    fn surface_clipped(&mut self) -> Outcome {
        let point = Vec3::from(self.call().vector(2)?);
        let place = self
            .surface()?
            .map_or(point, |(surfaces, surface)| surfaces.onto(&surface, point));
        self.call().return_vector(place.get())
    }

    fn surface_triangle(&mut self) -> Outcome {
        let number = self.number(2)?;
        let corners = self
            .surface()?
            .and_then(|(_, surface)| surface.triangle(number?));
        self.call()
            .return_vector(corners.unwrap_or_default().map(as_float))
    }

    /// `PF_checkpvs`: whether an entity may be seen from a place.
    fn checkpvs(&mut self) -> Outcome {
        let from = Vec3::from(self.call().vector(0)?);
        let entity = self.call().edict(1)?;
        let vis = &self.server.messages.vis;
        let row = vis.point_in_leaf(from).and_then(|leaf| vis.leaf_row(leaf));
        let seen = row.is_some_and(|row| self.server.collision.in_pvs(entity.index(), &row));
        self.call().return_float(f32::from(u8::from(seen)))
    }

    /// `PF_checkcommand`: what the console has of a name.
    fn checkcommand(&mut self) -> Outcome {
        let name = self.call().string(0)?;
        let name = String::from_utf8_lossy(&name);
        let game = self.world().game();
        let answer = if command_names(game).iter().any(|command| *command == name)
            || self.server.fteqw.has_command(name.as_bytes())
        {
            1.0
        } else if self.server.aliases.iter().any(|(alias, _)| *alias == name) {
            2.0
        } else if self.call().engine().cvars.value(&name).is_some() {
            IS_SETTING
        } else {
            0.0
        };
        self.call().return_float(answer)
    }
}

/// A count as a float.
fn as_float(count: usize) -> f32 {
    int_to_float(i32::try_from(count).unwrap_or(i32::MAX))
}

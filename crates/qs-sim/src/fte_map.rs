// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, set_trace_globals, PF_svtraceline, PF_traceboxh2, PF_traceboxdp, PF_TraceToss, PF_pointcontentsmask
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_getsurfacenumpoints, PF_getsurfacepoint, PF_getsurfacenormal, PF_getsurfacetexture, PF_getsurfacenearpoint, PF_getsurfaceclippedpoint, PF_getsurfacenumtriangles, PF_getsurfacetriangle, PF_getsurfacepointattribute, PF_checkpvs, PF_checkcommand, PF_physics_supported, PF_physics_enable, PF_physics_addforce, PF_physics_addtorque, PF_droptofloor, PF_checkbottom, PF_pushmove

//! FTE's builtins that look at the map (FTEBI-20), or move a box or an entity through it
//! (FTEBI-22).

use qc_builtins::fte::Function;
use qc_progs::Def;
use qc_types::{DefType, Etype, Slot};
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qc_vm::{InProgram, ProgramNumber, RunError};
use qs_mdl::animated::AnimatedModel;
use qs_units::Vec3;

use crate::builtins::{PARM0, PARM1, PARM2, PARM3, PARM4, PARM5};
use crate::collision::surfaces::{Attribute, Surface, Surfaces};
use crate::collision::{
    CollisionError, Impact, MoveFlags, Struck, all_contents, whole, world_move,
};
use crate::console::command_names;
use crate::fte_models::ModelFile;
use crate::physics::Pushed;
use crate::server::ServerCall;
use crate::{HALF, POINT};

/// `traceline`'s count of parameters when it leaves out whose line it is, and when it has a box.
const OWN_LINE: usize = 3;
const BOX_LINE: usize = 6;
/// How far `droptofloor` looks when `pr_droptofloorunits` is not above 0.
const DROP: f32 = 256.0;
/// `PF_checkcommand`'s answer for a setting.
const IS_SETTING: f32 = 3.0;
/// `ev_integer`, FTE's type for an int.
const EV_INTEGER: DefType = DefType::Unknown(8);

impl ServerCall<'_, '_, '_> {
    /// Answers `function` when it is one of these; `None` when it is not.
    pub(crate) fn map_builtin(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::Svtraceline => self.fte_traceline(),
            Function::Traceboxh2 => self.fte_tracebox([PARM0, PARM2, PARM3, PARM1]),
            Function::Traceboxdp => self.fte_tracebox([PARM0, PARM1, PARM2, PARM3]),
            Function::TraceToss => self.tracetoss(),
            Function::Pointcontentsmask => self.pointcontentsmask(),
            Function::Droptofloor => self.fte_droptofloor(),
            Function::Checkbottom => self.fte_checkbottom(),
            Function::Pushmove => self.pushmove(),
            Function::Walkmove => self.fte_walkmove(),
            Function::Walkmovedist => self.walkmovedist(),
            Function::H2movestep => self.fte_h2movestep(),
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
            Function::PhysicsSupported => self.set_return(0.0),
            Function::PhysicsEnable | Function::PhysicsAddforce | Function::PhysicsAddtorque => {
                Ok(())
            }
            _ => return None,
        })
    }

    /// `callargc`: how many parameters the program gave.
    pub(crate) fn argc(&self) -> usize {
        self.vm.machine_view().argc()
    }

    /// A place or a size in parameter `n`.
    pub(crate) fn parm_place(&self, n: u16) -> Vec3 {
        Vec3::from(self.vm.parm_vector(n))
    }

    /// The move of a builtin for entity `mover`, and the globals that tell the program of it.
    fn trace_for(
        &mut self,
        line: (Vec3, Vec3, Vec3, Vec3),
        flags: f32,
        mover: usize,
    ) -> Result<(), RunError> {
        let moved = world_move(self, line, MoveFlags::of_program(flags), mover)
            .map_err(|error| self.error(error))?;
        // `World_ClipToLinks`, for a move that only asks what it meets.
        for (met, before) in moved.chained {
            self.set_entity(met, "chain", before);
        }
        self.set_impact_globals(&moved.impact);
        Ok(())
    }

    /// `PF_svtraceline`.
    fn fte_traceline(&mut self) -> Result<(), RunError> {
        let argc = self.argc();
        let mover = if argc == OWN_LINE {
            self.self_edict()
        } else {
            self.vm.parm_edict(PARM3)?
        };
        let (mins, maxs) = if argc == BOX_LINE {
            (self.parm_place(PARM4), self.parm_place(PARM5))
        } else {
            (POINT, POINT)
        };
        let line = (self.parm_place(PARM0), mins, maxs, self.parm_place(PARM1));
        self.trace_for(line, self.vm.parm_float(PARM2), mover)
    }

    /// `PF_traceboxdp`, and `PF_traceboxh2` with its parameters in another order: those of the
    /// start, the box's corners and the end.
    fn fte_tracebox(&mut self, line: [u16; 4]) -> Result<(), RunError> {
        let [start, mins, maxs, end] = line.map(|n| self.parm_place(n));
        let flags = self.vm.parm_float(PARM4);
        let mover = self.vm.parm_edict(PARM5)?;
        self.trace_for((start, mins, maxs, end), flags, mover)
    }

    /// `PF_TraceToss` (FTEBI-22.1).
    fn tracetoss(&mut self) -> Result<(), RunError> {
        let (ent, ignored) = (self.vm.parm_edict(PARM0)?, self.vm.parm_edict(PARM1)?);
        if ent == 0 {
            let engine = self.server.builtins.engine_mut();
            engine.print_for_developer("tracetoss: can not use world entity\n");
        }
        let impact = self.trace_toss(ent, ignored)?;
        self.set_impact_globals(&impact);
        Ok(())
    }

    /// `PF_droptofloor` (FTEBI-22.4).
    fn fte_droptofloor(&mut self) -> Result<(), RunError> {
        let ent = self.self_edict();
        let down = self.gravity_way(ent);
        let cvars = &self.server.builtins.engine().cvars;
        let far = cvars.value("pr_droptofloorunits").filter(|far| *far > 0.0);
        let (mins, maxs) = (self.vector(ent, "mins"), self.vector(ent, "maxs"));
        let start = self.vector(ent, "origin");
        let end = start.scaled_add(far.unwrap_or(DROP), down);
        let trace = self.world_move((start, mins, maxs, end), MoveFlags::NORMAL, ent)?;
        let mut trace = trace.trace;
        #[expect(
            clippy::float_cmp,
            reason = "spec FTEBI-22.4: FTE tests gravitydir[2] == -1"
        )]
        let is_plain = down.z() == -1.0;
        if trace.allsolid && is_plain && self.is_on("sv_gameplayfix_droptofloorstartsolid") {
            let middle = (mins + maxs) * HALF;
            let foot = middle.with_z(mins.z());
            let line = (start + foot, POINT, POINT, end + foot);
            trace = self.world_move(line, MoveFlags::NORMAL, ent)?.trace;
            if trace.fraction >= 1.0 {
                // FTE returns nothing, so the program finds what the last call returned.
                return Ok(());
            }
            trace.endpos -= foot;
        } else if trace.fraction >= 1.0 || trace.allsolid {
            return self.set_return(0.0);
        }
        self.set_vector(ent, "origin", trace.endpos);
        self.link(ent)?;
        self.stand_on(ent, trace.ent.unwrap_or(0));
        self.set_return(1.0)
    }

    /// `PF_checkbottom` (FTEBI-22.5).
    fn fte_checkbottom(&mut self) -> Result<(), RunError> {
        let ent = self.vm.parm_edict(PARM0)?;
        let gravity = self.progs_vector(ent, "gravitydir");
        let up = if gravity.is_zero() {
            Vec3::new(0.0, 0.0, 1.0)
        } else {
            -gravity
        };
        let has_ground = self.fte_bottom(ent, up)?;
        self.set_return(f32::from(u8::from(has_ground)))
    }

    /// `PF_pushmove`: whether a pusher that the program moves itself could go (FTEBI-21.64).
    fn pushmove(&mut self) -> Result<(), RunError> {
        let pusher = self.vm.parm_edict(PARM0)?;
        let way = (self.parm_place(PARM1), self.parm_place(PARM2));
        let is_whole = self.push_and_turn(pusher, way)? == Pushed::Whole;
        self.set_return(f32::from(u8::from(is_whole)))
    }

    /// `PF_pointcontentsmask`: the bits of the map alone, or of its brush models too.
    fn pointcontentsmask(&mut self) -> Result<(), RunError> {
        let point = self.parm_place(PARM0);
        let is_of_map = self.vm.parm_float(PARM1) != 0.0;
        let contents = self.in_world(if is_of_map {
            self.server.collision.map_contents(point)
        } else {
            all_contents(self, point)
        })?;
        self.set_return_int(contents.bits())
    }

    /// What the world answered, its error as the run's.
    fn in_world<T>(&self, answer: Result<T, CollisionError>) -> Result<T, RunError> {
        answer.map_err(|error| self.error(error))
    }

    /// `set_trace_globals` (FTEBI-22.2): what a move did, in the globals that the program has.
    pub(crate) fn set_impact_globals(&mut self, impact: &Impact) {
        let trace = &impact.trace;
        let truth = |is_so: bool| [Slot::from_f32(f32::from(u8::from(is_so)))];
        let fraction = if trace.startsolid && !self.is_on("sv_gameplayfix_honest_tracelines") {
            1.0
        } else {
            trace.fraction
        };
        let ent = self.value_of(trace.ent.unwrap_or(0));
        self.set_named_global("trace_allsolid", truth(trace.allsolid));
        self.set_named_global("trace_startsolid", truth(trace.startsolid));
        self.set_named_global("trace_inwater", truth(trace.inwater));
        self.set_named_global("trace_inopen", truth(trace.inopen));
        self.set_named_global("trace_fraction", [Slot::from_f32(fraction)]);
        let endpos = trace.endpos.get().map(Slot::from_f32);
        self.set_named_global("trace_endpos", endpos);
        let normal = trace.plane.normal.get().map(Slot::from_f32);
        self.set_named_global("trace_plane_normal", normal);
        self.set_named_global("trace_plane_dist", [Slot::from_f32(trace.plane.dist)]);
        self.set_named_global("trace_ent", [Slot::from_i32(ent)]);
        self.set_trace_bits("trace_endcontents", impact.contents.bits());
        let hit = int_to_float(impact.contents.darkplaces());
        self.set_named_global("trace_dphitcontents", [Slot::from_f32(hit)]);
        self.set_struck_globals(impact.struck);
    }

    /// Sets the globals that say which part of a thing a move met (FTEBI-46.4). A map's own hulls
    /// and brushes do not say which face it was.
    fn set_struck_globals(&mut self, struck: Struck) {
        let counted = |index: usize| i32::try_from(index.saturating_add(1)).unwrap_or(0);
        let mut name = None;
        let (mut flags, mut surface, mut bone, mut triangle) = (0, 0, 0, 0);
        let (mut brush, mut side) = (0, 0);
        match struck {
            Struck::Unknown => {}
            Struck::Hitbox(hit) => {
                (brush, side) = (counted(hit.number), i32::from(hit.side));
                (surface, bone) = (hit.body, counted(hit.bone));
            }
            Struck::Triangle(hit) => {
                bone = hit.bone.map_or(0, counted);
                triangle = counted(hit.triangle);
                let file = self.model_file(hit.model);
                if let Some(AnimatedModel::Alias(model)) = file
                    .as_ref()
                    .and_then(ModelFile::animated)
                    .map(|model| &**model)
                    && let Some(met) = model.surfaces.get(hit.surface)
                {
                    name = Some(met.struck_name.clone()).filter(|name| !name.is_empty());
                    flags = met.flags.cast_signed();
                    surface = met.id.number().cast_signed();
                }
            }
        }
        let strings = &mut self.server.builtins.engine_mut().strings;
        let name = name.map_or(0, |name| strings.set_temp(name));
        for (global, value) in [
            ("trace_surfacename", name),
            ("trace_dphittexturename", name),
            ("trace_dpstartcontents", 0),
            ("trace_brush_id", brush),
            ("trace_brush_faceid", side),
            ("trace_surface_id", surface),
            ("trace_bone_id", bone),
            ("trace_triangle_id", triangle),
        ] {
            self.set_named_global(global, [Slot::from_i32(value)]);
        }
        let as_float = double_to_float(f64::from(flags.cast_unsigned()));
        self.set_named_global("trace_dphitq3surfaceflags", [Slot::from_f32(as_float)]);
        self.set_trace_bits("trace_surfaceflags", flags);
    }

    /// Sets a global of bits that FTE has as a float, `name` with an `f`, and as an int, with an
    /// `i`. `DarkPlaces` has it under `name` alone as either.
    fn set_trace_bits(&mut self, name: &str, bits: i32) {
        let as_float = Slot::from_f32(double_to_float(f64::from(bits.cast_unsigned())));
        let as_int = Slot::from_i32(bits);
        let (float, int) = (format!("{name}f"), format!("{name}i"));
        if self.global_at(&float).is_some() || self.global_at(&int).is_some() {
            self.set_named_global(&float, [as_float]);
            self.set_named_global(&int, [as_int]);
            return;
        }
        let kind = self.global_named(name).map(|def| def.def_type());
        if kind == Some(DefType::Known(Etype::Float)) {
            self.set_named_global(name, [as_float]);
        } else if kind == Some(EV_INTEGER) {
            self.set_named_global(name, [as_int]);
        }
    }

    /// The global that the program names `name`.
    fn global_named(&self, name: &str) -> Option<Def> {
        let first = InProgram::Number(ProgramNumber::FIRST);
        let machine = self.vm.machine_view();
        machine.find_global(self.vm.progs(), name.as_bytes(), first)
    }

    /// Where the program has it.
    fn global_at(&self, name: &str) -> Option<i32> {
        i32::try_from(self.global_named(name)?.ofs).ok()
    }

    /// Sets the global that the program names `name`, when it has one (FTEBI-21.15).
    pub(crate) fn set_named_global<const N: usize>(&mut self, name: &str, values: [Slot; N]) {
        let Some(first) = self.global_at(name) else {
            return;
        };
        for (slot, value) in (first..).zip(values) {
            // A program's own global is always in range.
            let _written = self.vm.machine().set_global(slot, value);
        }
    }

    /// The global that the program names `name`, 0 when it has none.
    pub(crate) fn named_global(&self, name: &str) -> Slot {
        self.global_at(name)
            .and_then(|slot| self.vm.machine_view().global(slot).ok())
            .unwrap_or(Slot::ZERO)
    }

    /// The vector that the program names `name`, when it has one.
    pub(crate) fn named_global_vector(&self, name: &str) -> Option<Vec3> {
        let first = self.global_at(name)?;
        Some(Vec3::from([0, 1, 2].map(|part| {
            let slot = self.vm.machine_view().global(first.saturating_add(part));
            slot.map_or(0.0, Slot::as_f32)
        })))
    }

    /// The text of a setting of FTE's.
    pub(crate) fn setting_text(&self, name: &str) -> String {
        let cvars = &self.server.builtins.engine().cvars;
        cvars.text(name).unwrap_or_default().to_owned()
    }

    /// Whether a setting of FTE's is on: its number, cut to a whole one, is not 0.
    pub(crate) fn is_on(&self, name: &str) -> bool {
        let cvars = &self.server.builtins.engine().cvars;
        float_to_int(cvars.value(name).unwrap_or(0.0)) != 0
    }

    /// The number of the setting `name`, or nothing when it is empty.
    pub(crate) fn number_when_set(&self, name: &str) -> Option<f32> {
        let cvars = &self.server.builtins.engine().cvars;
        let is_set = cvars.text(name).is_some_and(|text| !text.is_empty());
        cvars.value(name).filter(|_| is_set)
    }

    /// The faces of the model of the entity that is the first parameter.
    fn surfaces(&self) -> Result<Option<&Surfaces>, RunError> {
        let entity = self.vm.parm_edict(PARM0)?;
        let model = self.float(entity, "modelindex");
        Ok(self.server.collision.surfaces(model))
    }

    /// Parameter `n` as a number from 0; `None` for one below it.
    fn parm_number(&self, n: u16) -> Option<usize> {
        whole(self.vm.parm_float(n))
    }

    /// The face that the first two parameters name, with the model's.
    fn surface(&self) -> Result<Option<(&Surfaces, &Surface)>, RunError> {
        let number = self.parm_number(PARM1);
        Ok(self
            .surfaces()?
            .and_then(|surfaces| Some((surfaces, surfaces.surface(number?)?))))
    }

    fn surface_count(&mut self, count: fn(&Surface) -> usize) -> Result<(), RunError> {
        let count = self.surface()?.map_or(0, |(_, surface)| count(surface));
        self.set_return(as_float(count))
    }

    fn surface_point(&mut self, attribute: Attribute) -> Result<(), RunError> {
        let corner = self.parm_number(PARM2);
        let value = self
            .surface()?
            .and_then(|(surfaces, surface)| surfaces.attribute(surface, corner?, attribute));
        self.set_return_vector(value.unwrap_or(Vec3::ZERO))
    }

    fn surface_attribute(&mut self) -> Result<(), RunError> {
        let attribute = self.parm_number(PARM3).and_then(|n| Attribute::ALL.get(n));
        match attribute {
            Some(&attribute) => self.surface_point(attribute),
            None => self.set_return_vector(Vec3::ZERO),
        }
    }

    fn surface_normal(&mut self) -> Result<(), RunError> {
        let normal = self.surface()?.map(|(_, surface)| surface.normal());
        self.set_return_vector(normal.unwrap_or(Vec3::ZERO))
    }

    fn surface_texture(&mut self) -> Result<(), RunError> {
        let number = float_to_int(self.vm.parm_float(PARM1));
        let name = self.surfaces()?.and_then(|surfaces| {
            if let Ok(number) = usize::try_from(number) {
                return surfaces.texture_of(surfaces.surface(number)?);
            }
            surfaces.texture(usize::try_from((-1_i32).wrapping_sub(number)).ok()?)
        });
        let value = name.map(<[u8]>::to_vec).map_or(0, |name| {
            self.server.builtins.engine_mut().strings.set_temp(name)
        });
        self.set_return_int(value)
    }

    fn surface_near(&mut self) -> Result<(), RunError> {
        let point = self.parm_place(PARM1);
        let nearest = self
            .surfaces()?
            .and_then(|surfaces| surfaces.nearest(point));
        self.set_return(nearest.map_or(-1.0, as_float))
    }

    fn surface_clipped(&mut self) -> Result<(), RunError> {
        let point = self.parm_place(PARM2);
        let place = self
            .surface()?
            .map_or(point, |(surfaces, surface)| surfaces.onto(surface, point));
        self.set_return_vector(place)
    }

    fn surface_triangle(&mut self) -> Result<(), RunError> {
        let number = self.parm_number(PARM2);
        let corners = self
            .surface()?
            .and_then(|(_, surface)| surface.triangle(number?));
        self.set_return_vector(Vec3::from(corners.unwrap_or_default().map(as_float)))
    }

    /// `PF_checkpvs`: whether an entity may be seen from a place.
    fn checkpvs(&mut self) -> Result<(), RunError> {
        let from = self.parm_place(PARM0);
        let entity = self.vm.parm_edict(PARM1)?;
        let vis = &self.server.messages.vis;
        let row = vis.point_in_leaf(from).and_then(|leaf| vis.leaf_row(leaf));
        let is_seen = row.is_some_and(|row| self.server.collision.in_pvs(entity, &row));
        self.set_return(f32::from(u8::from(is_seen)))
    }

    /// `PF_checkcommand`: what the console has of a name.
    fn checkcommand(&mut self) -> Result<(), RunError> {
        let name = self.string_text(self.vm.parm_raw(PARM0));
        let name = String::from_utf8_lossy(&name);
        let engine = self.server.builtins.engine();
        let answer = if command_names(engine.profile).iter().any(|own| *own == name) {
            1.0
        } else if self.server.aliases.iter().any(|(alias, _)| *alias == name) {
            2.0
        } else if engine.cvars.text(&name).is_some() {
            IS_SETTING
        } else {
            0.0
        };
        self.set_return(answer)
    }
}

/// A count as a float.
fn as_float(count: usize) -> f32 {
    int_to_float(i32::try_from(count).unwrap_or(i32::MAX))
}

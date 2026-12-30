// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/world.c, SV_LinkEdict, SV_Move
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_exec.c, PR_ExecuteProgram

//! How the server's own code reads and writes the game: an edict's fields, the QuakeC program's
//! globals, a builtin's parameters and return value, and the moves through the world that both
//! the frame and the builtins make.

use qc_builtins::engine_state::EngineProfile;
use qc_edict::EdictNumber;
use qc_edict::system::SystemDefs;
use qc_progs::{Game, Progs};
use qc_types::{EntityRef, PROGS_OFS_RETURN, Slot, ofs_parm};
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qc_vm::{Context, ErrorKind, Machine, RunError, Thread};
use qs_units::{Bounds, Vec3};

use super::Server;
use crate::collision::{
    Body, Collision, CollisionError, Host, MoveKind, Outline, Solid, Trace, link_edict, sv_move,
    test_entity_position,
};
use crate::debug::Watch;
use crate::physics::MoveType;
use crate::settings::Setting;

/// `FL_ONGROUND`.
pub(crate) const FL_ONGROUND: i32 = 512;

/// The QuakeC program as the server's code reaches it. The code runs either inside a builtin the
/// program called, so what it runs nests in the program's call, or in the server frame, with no
/// QuakeC running.
pub(crate) enum Vm<'c, 'a, 'p> {
    /// Inside a builtin.
    Builtin(&'c mut Context<'a, 'p>),
    /// In the server frame, between runs.
    Frame {
        machine: &'c mut Machine,
        progs: &'c Progs<'p>,
    },
}

impl Vm<'_, '_, '_> {
    pub(crate) fn machine_view(&self) -> &Machine {
        match self {
            Self::Builtin(context) => context.machine_view(),
            Self::Frame { machine, .. } => machine,
        }
    }

    pub(crate) fn machine(&mut self) -> &mut Machine {
        match self {
            Self::Builtin(context) => context.machine(),
            Self::Frame { machine, .. } => machine,
        }
    }

    /// Both, to write the one while the other is read.
    pub(crate) fn program(&mut self) -> (&mut Machine, &Progs<'_>) {
        match self {
            Self::Builtin(context) => context.program(),
            Self::Frame { machine, progs } => (machine, progs),
        }
    }

    pub(crate) fn progs(&self) -> &Progs<'_> {
        match self {
            Self::Builtin(context) => context.progs(),
            Self::Frame { progs, .. } => progs,
        }
    }

    /// `PR_ExecuteProgram (function)`: nested in a builtin, or a run of its own in the frame.
    pub(crate) fn execute_program(
        &mut self,
        server: &mut Server,
        function: i32,
    ) -> Result<(), RunError> {
        match self {
            Self::Builtin(context) => context.execute_program(server, function),
            Self::Frame { .. } => self.watched(server, |machine, progs, server, watch| {
                machine.execute_program(progs, server.run_state, server, watch, function)
            }),
        }
    }

    /// `PR_ResumeThread`: goes on with `thread`, in the frame.
    pub(crate) fn resume(&mut self, server: &mut Server, thread: &Thread) -> Result<(), RunError> {
        self.watched(server, |machine, progs, server, watch| {
            machine.resume(progs, server.run_state, server, watch, thread)
        })
    }

    /// A run of the frame's, which the debugger, the profile and the recorder of a firing see. A
    /// builtin has none of its own.
    fn watched(
        &mut self,
        server: &mut Server,
        run: impl FnOnce(
            &mut Machine,
            &Progs<'_>,
            &mut Server,
            &mut Watch<'_, '_>,
        ) -> Result<(), RunError>,
    ) -> Result<(), RunError> {
        match self {
            Self::Builtin(_) => Ok(()),
            Self::Frame { machine, progs } => {
                // WORLD-9.6, PHYS-13.7: the debugger, when there is one, and the profile counts
                // watch the run; they are lent so the builtins and they are not borrowed twice.
                let mut debugger = server.debugger.take();
                let mut profile = core::mem::take(&mut server.profile);
                // FIRE-2.2: the recorder of a firing, when there is one, is lent with them.
                let mut tracer = server.tracer.take();
                if let Some(tracer) = &mut tracer {
                    tracer.begin_run(machine);
                }
                let mut watch = Watch {
                    debugger: debugger.as_mut(),
                    profile: &mut profile,
                    tracer: tracer.as_mut(),
                    progs,
                };
                let engine = server.builtins.engine_mut();
                engine.follow_settings(machine, progs);
                let start = std::time::Instant::now();
                let outcome = run(machine, progs, server, &mut watch);
                server.qc_time = server.qc_time.saturating_add(start.elapsed());
                if let Some(tracer) = &mut tracer {
                    tracer.end_run(machine);
                }
                server.tracer = tracer;
                server.debugger = debugger;
                server.profile = profile;
                outcome
            }
        }
    }

    /// An error the engine raises, with the current stack inside a builtin.
    pub(crate) fn run_error(&self, kind: ErrorKind) -> RunError {
        match self {
            Self::Builtin(context) => context.run_error(kind),
            Self::Frame { .. } => RunError {
                kind,
                function: 0,
                statement: -1,
                trace: Vec::new(),
            },
        }
    }

    /// System field `name` of edict `n`.
    fn field(&self, n: usize, name: &str) -> Option<Slot> {
        let edicts = self.machine_view().edicts();
        let slot = field_slot(edicts.layout().system_defs(), name)?;
        edicts.field(EdictNumber::new(n), slot)
    }

    /// Parameter `n`, `G_INT (OFS_PARMn)`'s slot.
    fn parm(&self, n: u16) -> Slot {
        ofs_parm(n)
            .and_then(|slot| self.machine_view().global(i32::from(slot)).ok())
            .unwrap_or(Slot::from_i32(0))
    }

    /// Parameter `n`'s raw bits.
    pub(crate) fn parm_raw(&self, n: u16) -> i32 {
        self.parm(n).as_i32()
    }

    /// Parameter `n` as a float, `G_FLOAT`.
    pub(crate) fn parm_float(&self, n: u16) -> f32 {
        self.parm(n).as_f32()
    }

    /// Parameter `n` as a vector, `G_VECTOR`.
    pub(crate) fn parm_vector(&self, n: u16) -> [f32; 3] {
        let first = ofs_parm(n).map_or(0, i32::from);
        [0, 1, 2].map(|i| {
            self.machine_view()
                .global(first.saturating_add(i))
                .map_or(0.0, Slot::as_f32)
        })
    }

    /// Parameter `n` as an edict, `G_EDICT`: an error for a value that is not one.
    pub(crate) fn parm_edict(&self, n: u16) -> Result<usize, RunError> {
        let value = self.parm(n).as_i32();
        self.machine_view()
            .edicts()
            .edict_number(EntityRef::from_bits(value))
            .map(EdictNumber::index)
            .ok_or_else(|| {
                self.run_error(ErrorKind::Builtin {
                    message: "invalid entity".to_owned(),
                })
            })
    }
}

/// The server's code at work: the [`Server`] and the QuakeC program ([`Vm`]) together, which is
/// what id's C functions reach as globals. Every function ported from the engine that reads or
/// writes an edict is a method on this, in the file named for its subject.
///
/// An edict is given by its number. A field or a global is given by its QuakeC name, such as
/// `call.vector(ent, "origin")`. One the game does not have reads as 0 and is not written.
pub(crate) struct ServerCall<'c, 'a, 'p> {
    pub(crate) vm: Vm<'c, 'a, 'p>,
    pub(crate) server: &'c mut Server,
}

impl<'c, 'a, 'p> ServerCall<'c, 'a, 'p> {
    /// The code of a builtin the program called.
    pub(crate) fn in_builtin(context: &'c mut Context<'a, 'p>, server: &'c mut Server) -> Self {
        Self {
            vm: Vm::Builtin(context),
            server,
        }
    }

    /// The code of the server frame, between the program's runs.
    pub(crate) fn in_frame(
        machine: &'c mut Machine,
        progs: &'c Progs<'p>,
        server: &'c mut Server,
    ) -> Self {
        Self {
            vm: Vm::Frame { machine, progs },
            server,
        }
    }

    /// A world error as the run's error: id's `Sys_Error`, or the error a touch raised.
    pub(crate) fn error(&self, error: CollisionError) -> RunError {
        match error {
            CollisionError::Touch(run) => *run,
            other => self.vm.run_error(ErrorKind::Fatal {
                message: other.to_string(),
            }),
        }
    }

    /// `SV_LinkEdict (ent, false)`: puts the edict in the area lists at its place.
    pub(crate) fn link(&mut self, ent: usize) -> Result<(), RunError> {
        match self.profile() {
            EngineProfile::Id | EngineProfile::VkQuake => {
                link_edict(self, ent, false).map_err(|e| self.error(e))
            }
            EngineProfile::Fteqw => {
                self.link_fteqw(ent);
                Ok(())
            }
        }
    }

    /// `SV_LinkEdict (ent, true)`: links the edict, then runs the triggers it is in.
    pub(crate) fn link_and_touch(&mut self, ent: usize) -> Result<(), RunError> {
        match self.profile() {
            EngineProfile::Id | EngineProfile::VkQuake => {
                link_edict(self, ent, true).map_err(|e| self.error(e))
            }
            EngineProfile::Fteqw => {
                self.link_fteqw(ent);
                let solid = self.float(ent, "solid");
                if ent == 0 || self.is_free(ent) || solid == 0.0 {
                    return Ok(());
                }
                self.touch_triggers(ent)
            }
        }
    }

    /// `SV_Move`, ignoring `pass`.
    pub(crate) fn trace(
        &mut self,
        line: (Vec3, Vec3, Vec3, Vec3),
        kind: MoveKind,
        pass: usize,
    ) -> Result<Trace, RunError> {
        match self.profile() {
            EngineProfile::Id | EngineProfile::VkQuake => {
                sv_move(self, line, kind, Some(pass)).map_err(|e| self.error(e))
            }
            EngineProfile::Fteqw => Ok(self.world_move(line, kind.into(), pass)?.trace),
        }
    }

    /// `SV_TestEntityPosition`: whether the edict is in something solid where it is.
    pub(crate) fn is_stuck(&mut self, ent: usize) -> Result<bool, RunError> {
        match self.profile() {
            EngineProfile::Id | EngineProfile::VkQuake => {
                test_entity_position(self, ent).map_err(|e| self.error(e))
            }
            EngineProfile::Fteqw => Ok(self.stuck_in(ent)?.is_some()),
        }
    }

    /// The engine that the server is as.
    pub(crate) fn profile(&self) -> EngineProfile {
        self.server.builtins.engine().profile
    }

    // ---- fields and globals ----

    /// A float field.
    pub(crate) fn float(&self, n: usize, name: &str) -> f32 {
        self.vm.field(n, name).map_or(0.0, Slot::as_f32)
    }

    /// A vector field: a position, a velocity, a direction or a size.
    pub(crate) fn vector(&self, n: usize, name: &str) -> Vec3 {
        Vec3::from(self.field_triple(n, name))
    }

    /// An angles field, pitch, yaw and roll: `angles`, `avelocity`, `punchangle` or `v_angle`.
    pub(crate) fn angles(&self, n: usize, name: &str) -> [f32; 3] {
        self.field_triple(n, name)
    }

    /// The three floats of a vector field, 0 for a field the progs does not have.
    fn field_triple(&self, n: usize, name: &str) -> [f32; 3] {
        let Some(first) = field_slot(self.defs(), name) else {
            return Vec3::ZERO.get();
        };
        let edicts = self.vm.machine_view().edicts();
        [0, 1, 2].map(|i| {
            edicts
                .field(EdictNumber::new(n), first.saturating_add(i))
                .map_or(0.0, Slot::as_f32)
        })
    }

    /// The system definitions of the progs' game, where its system globals and fields are
    /// (QW-1.5).
    pub(crate) fn defs(&self) -> SystemDefs<'_> {
        self.vm.machine_view().edicts().layout().system_defs()
    }

    /// The game whose progs runs (QW-1).
    pub(crate) fn game(&self) -> Game {
        self.vm.machine_view().edicts().layout().game()
    }

    /// `SV_PointContents`: the contents of `p` in the world's hull 0, a current read as water
    /// in Quake's (WORLD-2.2) and as itself in QuakeWorld's (QW-6.7).
    pub(crate) fn point_contents(&self, p: Vec3) -> Result<i32, RunError> {
        match self.profile() {
            EngineProfile::Id | EngineProfile::VkQuake => {}
            EngineProfile::Fteqw => return Ok(self.map_contents(p)?.quake()),
        }
        let contents = match self.game() {
            Game::Quake | Game::Hexen2 => self.server.collision.point_contents(p),
            Game::QuakeWorld => self.server.collision.true_point_contents(p),
        };
        contents.map_err(|e| self.error(e))
    }

    /// A field's value as an int: a function, a string or an entity value.
    pub(crate) fn entity_raw(&self, n: usize, name: &str) -> i32 {
        self.vm.field(n, name).map_or(0, Slot::as_i32)
    }

    /// Field `name` of the progs, not of the system set, when the progs has one:
    /// `GetEdictFieldValue` (PHYS-6.4).
    pub(crate) fn progs_field(&self, n: usize, name: &str) -> Option<Slot> {
        let machine = self.vm.machine_view();
        let def = machine.find_field(self.vm.progs(), name.as_bytes())?;
        let slot = usize::try_from(def.ofs).ok()?;
        self.vm
            .machine_view()
            .edicts()
            .field(EdictNumber::new(n), slot)
    }

    /// The edict an entity field names, as [`ServerCall::edict_of`] reads its value.
    pub(crate) fn entity(&self, n: usize, name: &str) -> usize {
        let value = self.vm.field(n, name).map_or(0, Slot::as_i32);
        self.edict_of(value)
    }

    /// The edict an entity value names, id's `PROG_TO_EDICT`; the world for any value that is
    /// not an edict.
    pub(crate) fn edict_of(&self, value: i32) -> usize {
        self.vm
            .machine_view()
            .edicts()
            .edict_number(EntityRef::from_bits(value))
            .map_or(0, EdictNumber::index)
    }

    /// The entity value of edict `n`, id's `EDICT_TO_PROG`.
    pub(crate) fn value_of(&self, n: usize) -> i32 {
        self.vm
            .machine_view()
            .edicts()
            .layout()
            .entity_value(EdictNumber::new(n))
            .map_or(0, EntityRef::bits)
    }

    /// Sets a float field.
    pub(crate) fn set_float(&mut self, n: usize, name: &str, value: f32) {
        let Some(slot) = field_slot(self.defs(), name) else {
            return;
        };
        // A slot past the edict's fields is not written.
        let _written = self.vm.machine().edicts_mut().set_field(
            EdictNumber::new(n),
            slot,
            Slot::from_f32(value),
        );
    }

    /// Sets a vector field: a position, a velocity, a direction or a size.
    pub(crate) fn set_vector(&mut self, n: usize, name: &str, value: Vec3) {
        self.set_field_triple(n, name, value.get());
    }

    /// Sets an angles field, pitch, yaw and roll.
    pub(crate) fn set_angles(&mut self, n: usize, name: &str, value: [f32; 3]) {
        self.set_field_triple(n, name, value);
    }

    fn set_field_triple(&mut self, n: usize, name: &str, value: [f32; 3]) {
        let Some(first) = field_slot(self.defs(), name) else {
            return;
        };
        let edicts = self.vm.machine().edicts_mut();
        for (i, v) in value.into_iter().enumerate() {
            // A slot past the edict's fields is not written.
            let _written = edicts.set_field(
                EdictNumber::new(n),
                first.saturating_add(i),
                Slot::from_f32(v),
            );
        }
    }

    /// Sets a field to a raw value: a string, function or entity value.
    pub(crate) fn set_entity_raw(&mut self, n: usize, name: &str, value: i32) {
        let Some(slot) = field_slot(self.defs(), name) else {
            return;
        };
        // A slot past the edict's fields is not written.
        let _written = self.vm.machine().edicts_mut().set_field(
            EdictNumber::new(n),
            slot,
            Slot::from_i32(value),
        );
    }

    /// Sets an entity field to name edict `ent`.
    pub(crate) fn set_entity(&mut self, n: usize, name: &str, ent: usize) {
        self.set_entity_raw(n, name, self.value_of(ent));
    }

    /// `(int)flags`.
    pub(crate) fn flags(&self, n: usize) -> i32 {
        float_to_int(self.float(n, "flags"))
    }

    pub(crate) fn set_flags(&mut self, n: usize, flags: i32) {
        self.set_float(n, "flags", int_to_float(flags));
    }

    /// The system global `name`.
    pub(crate) fn global(&self, name: &str) -> Slot {
        self.defs()
            .global_slot_named(name)
            .and_then(|slot| i32::try_from(slot).ok())
            .and_then(|slot| self.vm.machine_view().global(slot).ok())
            .unwrap_or(Slot::from_i32(0))
    }

    /// Sets the system global `name`.
    pub(crate) fn set_global(&mut self, name: &str, value: Slot) {
        if let Some(slot) = self
            .defs()
            .global_slot_named(name)
            .and_then(|slot| i32::try_from(slot).ok())
            && self.vm.machine().set_global(slot, value).is_err()
        {
            // A system global of a progs that loaded is always in range.
        }
    }

    /// The value of the server setting `setting` (PHYS-12.2).
    pub(crate) fn setting(&self, setting: Setting) -> f32 {
        self.server
            .builtins
            .engine()
            .cvars
            .value(setting.name())
            .unwrap_or(0.0)
    }

    /// The edict `self` names.
    pub(crate) fn self_edict(&self) -> usize {
        self.edict_of(self.global("self").as_i32())
    }

    /// `OFS_RETURN`'s slot.
    fn return_slot(&mut self, value: Slot) {
        if self
            .vm
            .machine()
            .set_global(i32::from(PROGS_OFS_RETURN), value)
            .is_err()
        {
            // OFS_RETURN is always a global.
        }
    }

    /// Returns the float `value` from a builtin.
    pub(crate) fn set_return(&mut self, value: f32) -> Result<(), RunError> {
        self.return_slot(Slot::from_f32(value));
        Ok(())
    }

    /// One draw of the engine's random source, id's `rand()`.
    pub(crate) fn rand(&mut self) -> u32 {
        self.server.builtins.engine_mut().rng.next_rand()
    }

    /// Runs `f` with edict `ent`'s `hull` 0, put back after, in Hexen II, so its traces clip
    /// the world with the hull their box picks (H2-14.1, H2-13.14); elsewhere `f` alone.
    pub(crate) fn hull_cleared<T>(
        &mut self,
        ent: usize,
        f: impl FnOnce(&mut Self) -> Result<T, RunError>,
    ) -> Result<T, RunError> {
        match self.game() {
            Game::Quake | Game::QuakeWorld => {
                return f(self);
            }
            Game::Hexen2 => {}
        }
        let hull = self.float(ent, "hull");
        self.set_float(ent, "hull", 0.0);
        let result = f(self);
        self.set_float(ent, "hull", hull);
        result
    }

    /// `trace` into the trace globals, `PF_traceline`'s tail (WORLD-8.4), Hexen II's
    /// `PR_SetTrace` and `set_move_trace` (H2-14.3).
    pub(crate) fn set_trace_globals(&mut self, trace: &Trace) {
        let truth = |b: bool| Slot::from_f32(if b { 1.0 } else { 0.0 });
        self.set_global("trace_allsolid", truth(trace.allsolid));
        self.set_global("trace_startsolid", truth(trace.startsolid));
        self.set_global("trace_fraction", Slot::from_f32(trace.fraction));
        self.set_global("trace_inwater", truth(trace.inwater));
        self.set_global("trace_inopen", truth(trace.inopen));
        self.set_global_vector("trace_endpos", trace.endpos);
        self.set_global_vector("trace_plane_normal", trace.plane.normal);
        self.set_global("trace_plane_dist", Slot::from_f32(trace.plane.dist));
        let ent = self.value_of(trace.ent.unwrap_or(0));
        self.set_global("trace_ent", Slot::from_i32(ent));
    }

    /// Returns the int `value`, as `G_INT(OFS_RETURN)` does.
    pub(crate) fn set_return_int(&mut self, value: i32) -> Result<(), RunError> {
        self.return_slot(Slot::from_i32(value));
        Ok(())
    }

    /// The system global vector `name`.
    pub(crate) fn global_vector(&self, name: &str) -> Vec3 {
        let Some(first) = self
            .defs()
            .global_slot_named(name)
            .and_then(|slot| i32::try_from(slot).ok())
        else {
            return Vec3::ZERO;
        };
        Vec3::from(core::array::from_fn(|i| {
            let slot = first.saturating_add(i32::try_from(i).unwrap_or(0));
            self.vm
                .machine_view()
                .global(slot)
                .map_or(0.0, Slot::as_f32)
        }))
    }

    /// Returns the vector `value`.
    pub(crate) fn set_return_vector(&mut self, value: Vec3) -> Result<(), RunError> {
        for (i, v) in (0..).zip(value.get()) {
            if self
                .vm
                .machine()
                .set_global(
                    i32::from(PROGS_OFS_RETURN).saturating_add(i),
                    Slot::from_f32(v),
                )
                .is_err()
            {
                // OFS_RETURN's three slots are always globals.
            }
        }
        Ok(())
    }

    /// Edict `n`'s `origin + view_ofs`.
    pub(crate) fn eye(&self, n: usize) -> Vec3 {
        self.vector(n, "origin") + self.vector(n, "view_ofs")
    }

    /// Returns the entity value of edict `n`.
    pub(crate) fn set_return_entity(&mut self, n: usize) -> Result<(), RunError> {
        let value = self.value_of(n);
        self.return_slot(Slot::from_i32(value));
        Ok(())
    }

    /// Sets the system global vector `name`.
    pub(crate) fn set_global_vector(&mut self, name: &str, value: Vec3) {
        if let Some(first) = self
            .defs()
            .global_slot_named(name)
            .and_then(|slot| i32::try_from(slot).ok())
        {
            for (i, v) in (0..).zip(value.get()) {
                if self
                    .vm
                    .machine()
                    .set_global(first.saturating_add(i), Slot::from_f32(v))
                    .is_err()
                {
                    // A system global of a progs that loaded is always in range.
                }
            }
        }
    }
}

impl Host for ServerCall<'_, '_, '_> {
    fn collision(&self) -> &Collision {
        &self.server.collision
    }

    fn collision_mut(&mut self) -> &mut Collision {
        &mut self.server.collision
    }

    fn body(&self, n: usize) -> Option<Body> {
        let edicts = self.vm.machine_view().edicts();
        let free = edicts.is_free(EdictNumber::new(n))?;
        // WORLD-1.4: id tests `movetype == MOVETYPE_PUSH`.
        let pusher = self.movetype(n) == MoveType::Push;
        Some(Body {
            free,
            solid: Solid::from_float(self.float(n, "solid")),
            pusher,
            modelindex: self.float(n, "modelindex"),
            origin: self.vector(n, "origin"),
            bounds: Bounds::new(self.vector(n, "mins"), self.vector(n, "maxs")),
            abs: Bounds::new(self.vector(n, "absmin"), self.vector(n, "absmax")),
            size: self.vector(n, "size"),
            flags: self.flags(n),
            owner: Some(self.entity(n, "owner")),
            touch: self.vm.field(n, "touch").map_or(0, Slot::as_i32),
            angles: self.angles(n, "angles"),
            hull: self.float(n, "hull"),
            spawnflags: self.float(n, "spawnflags"),
        })
    }

    fn outline(&self, n: usize) -> Option<Outline> {
        let edicts = self.vm.machine_view().edicts();
        edicts.is_free(EdictNumber::new(n))?;
        Some(Outline {
            solid: Solid::from_float(self.float(n, "solid")),
            abs: Bounds::new(self.vector(n, "absmin"), self.vector(n, "absmax")),
        })
    }

    fn classname(&self, n: usize) -> String {
        let value = self.vm.field(n, "classname").map_or(0, Slot::as_i32);
        String::from_utf8_lossy(&self.string_text(value)).into_owned()
    }

    fn set_abs(&mut self, n: usize, abs: Bounds) {
        self.set_vector(n, "absmin", abs.mins());
        self.set_vector(n, "absmax", abs.maxs());
    }

    fn touch(&mut self, trigger: usize, other: usize) -> Result<(), CollisionError> {
        let function = self.vm.field(trigger, "touch").map_or(0, Slot::as_i32);
        let old_self = self.global("self");
        let old_other = self.global("other");
        let trigger_value = self.value_of(trigger);
        let other_value = self.value_of(other);
        self.set_global("self", Slot::from_i32(trigger_value));
        self.set_global("other", Slot::from_i32(other_value));
        let time = double_to_float(self.server.builtins.engine().clock);
        self.set_global("time", Slot::from_f32(time));
        let result = self.vm.execute_program(self.server, function);
        self.set_global("self", old_self);
        self.set_global("other", old_other);
        result.map_err(|e| CollisionError::Touch(Box::new(e)))
    }
}

/// The slot of the system field `name` in `defs` (EDICT-3.1), `None` when the game has no such
/// field, as QuakeWorld has no `punchangle` (QW-1.5).
pub(crate) fn field_slot(defs: SystemDefs<'_>, name: &str) -> Option<usize> {
    defs.field_by_name(name).map(|var| var.slot)
}

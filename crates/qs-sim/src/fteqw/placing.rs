// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PR_SV_FillWorldGlobals, set_trace_globals, PF_svtraceline, PF_traceboxh2, PF_traceboxdp, PF_TraceToss, PF_pointcontents, PF_pointcontentsmask, PF_walkmove, PF_walkmovedist, PF_h2movestep, PF_sv_movetogoal, PF_runclientphys
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_droptofloor, PF_checkbottom, PF_pushmove

//! FTEQW's builtins that move a box through the world, or an entity by one (FTEBI-22).

use qc_builtins::BuiltinError;
use qc_builtins::fte::Function;
use qc_builtins::fte::value::FteType;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qs_units::Vec3;

use super::map::MapCall;
use super::pusher::Push;
use super::trace::{Impact, Struck};
use super::walking::{Gait, Step};
use super::world::MoveFlags;
use crate::builtins::{PARM3, PARM4, PARM5};
use crate::server::ServerCall;
use crate::{HALF, POINT};

/// How far `droptofloor` looks, where `pr_droptofloorunits` is not above 0.
const DROP: f32 = 256.0;
/// `traceline`'s parameters when it leaves out whose line it is, and when it has a box.
const OWN_LINE: u16 = 3;
const BOX_LINE: u16 = 6;

/// What a builtin answers that only says yes or no.
#[derive(Clone, Copy, Debug)]
pub(super) enum Answer {
    Yes,
    No,
}

impl From<bool> for Answer {
    fn from(is_so: bool) -> Self {
        if is_so { Self::Yes } else { Self::No }
    }
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one that moves things; `None` when it is another's.
    pub(super) fn place(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::Svtraceline => self.traceline(),
            Function::Traceboxh2 => self.tracebox([0, 2, PARM3, 1]),
            Function::Traceboxdp => self.tracebox([0, 1, 2, PARM3]),
            Function::TraceToss => self.tracetoss(),
            Function::Pointcontents => self.pointcontents(),
            Function::Pointcontentsmask => self.pointcontentsmask(),
            Function::Droptofloor => self.droptofloor(),
            Function::Checkbottom => self.checkbottom(),
            Function::Pushmove => self.pushmove(),
            Function::Walkmove | Function::CsWalkmove => {
                self.walkmove().and_then(|moved| self.answer(moved.into()))
            }
            Function::Walkmovedist => self.walkmovedist(),
            Function::H2movestep => self.movestep(),
            Function::SvMovetogoal | Function::CsMovetogoal => self.movetogoal(),
            Function::Runclientphys => self.run_client_physics(),
            _ => return None,
        })
    }

    /// Gives a builtin's own failure the run's.
    pub(super) fn read<T>(
        &mut self,
        read: impl FnOnce(&mut Self) -> Result<T, BuiltinError>,
    ) -> Result<T, RunError> {
        read(self).map_err(|error| self.call().run_error(error))
    }

    pub(super) fn point(&mut self, n: u16) -> Result<Vec3, RunError> {
        self.read(|call| call.call().vector(n)).map(Vec3::from)
    }

    pub(super) fn number_of(&mut self, n: u16) -> Result<f32, RunError> {
        self.read(|call| call.call().float(n))
    }

    pub(super) fn entity(&mut self, n: u16) -> Result<usize, RunError> {
        self.read(|call| call.call().edict(n))
            .map(|entity| entity.index())
    }

    pub(super) fn program_self(&mut self) -> usize {
        let world = self.world();
        world.edict_of(world.global("self").as_i32())
    }

    pub(super) fn answer(&mut self, answer: Answer) -> Result<(), RunError> {
        let value = match answer {
            Answer::Yes => 1.0,
            Answer::No => 0.0,
        };
        self.read(|call| call.call().return_float(value))
    }

    /// The move of a builtin, and the globals that tell the program of it.
    fn trace_for(
        &mut self,
        line: (Vec3, Vec3, Vec3, Vec3),
        flags: f32,
        n: usize,
    ) -> Result<(), RunError> {
        let flags = MoveFlags::from_float(flags).with(MoveFlags::IGNORE_HULL);
        let mut world = self.world();
        let impact = world.world_move(line, flags, n)?;
        world.set_impact_globals(&impact)
    }

    /// `PF_svtraceline`.
    fn traceline(&mut self) -> Result<(), RunError> {
        let (start, end) = (self.point(0)?, self.point(1)?);
        let flags = self.number_of(2)?;
        let argc = self.call().argc();
        let n = if argc == OWN_LINE {
            self.program_self()
        } else {
            self.entity(PARM3)?
        };
        let (mins, maxs) = if argc == BOX_LINE {
            (self.point(PARM4)?, self.point(PARM5)?)
        } else {
            (POINT, POINT)
        };
        self.trace_for((start, mins, maxs, end), flags, n)
    }

    /// `PF_traceboxdp`, and `PF_traceboxh2` with its parameters in another order: those of the
    /// start, the box's corners and the end.
    fn tracebox(&mut self, [start, mins, maxs, end]: [u16; 4]) -> Result<(), RunError> {
        let line = (
            self.point(start)?,
            self.point(mins)?,
            self.point(maxs)?,
            self.point(end)?,
        );
        let flags = self.number_of(PARM4)?;
        let n = self.entity(PARM5)?;
        self.trace_for(line, flags, n)
    }

    /// `PF_TraceToss`.
    fn tracetoss(&mut self) -> Result<(), RunError> {
        let n = self.entity(0)?;
        let ignored = self.entity(1)?;
        let mut world = self.world();
        if n == 0 {
            world.con_dprintf(b"tracetoss: can not use world entity\n")?;
        }
        let impact = world.trace_toss(n, ignored)?;
        world.set_impact_globals(&impact)
    }

    fn pointcontents(&mut self) -> Result<(), RunError> {
        let point = self.point(0)?;
        let contents = self.world().map_contents(point)?.quake();
        self.read(|call| call.call().return_float(int_to_float(contents)))
    }

    /// `PF_pointcontentsmask`: the bits of the map alone, or of its brush models too.
    fn pointcontentsmask(&mut self) -> Result<(), RunError> {
        let point = self.point(0)?;
        let of_map = self.call().argc() < 1 || self.number_of(1)? != 0.0;
        let world = self.world();
        let contents = if of_map {
            world.map_contents(point)?
        } else {
            world.all_contents(point)?
        };
        self.read(|call| call.call().return_int(contents.bits()))
    }

    /// `PF_droptofloor` (FTEBI-22.4).
    fn droptofloor(&mut self) -> Result<(), RunError> {
        let n = self.program_self();
        let mut world = self.world();
        let down = world.gravity_way(n);
        let far = world.setting_named("pr_droptofloorunits", DROP);
        let far = if far > 0.0 { far } else { DROP };
        let size = world.size_of(n);
        let start = world.vector(n, "origin");
        let end = start.scaled_add(far, down);
        let line = (start, size.mins(), size.maxs(), end);
        let trace = world.world_move(line, MoveFlags::NORMAL, n)?.trace;
        #[expect(
            clippy::float_cmp,
            reason = "spec FTEBI-22.4: FTE tests -1 and fraction == 1"
        )]
        let (is_plain, is_open) = (down.z() == -1.0, trace.fraction == 1.0);
        let place =
            if trace.allsolid && is_plain && world.is_on("sv_gameplayfix_droptofloorstartsolid") {
                let middle = (size.mins() + size.maxs()) * HALF;
                let foot = middle.with_z(size.mins().z());
                let line = (start + foot, POINT, POINT, end + foot);
                let trace = world.world_move(line, MoveFlags::NORMAL, n)?.trace;
                if trace.fraction >= 1.0 {
                    // FTE returns nothing, so the program finds what the last call returned.
                    return Ok(());
                }
                Some((trace.endpos - foot, trace.ent))
            } else {
                (!is_open && !trace.allsolid).then_some((trace.endpos, trace.ent))
            };
        if let Some((origin, ground)) = place {
            world.set_vector(n, "origin", origin);
            world.link(n)?;
            world.stand_on(n, ground.unwrap_or(0));
        }
        self.answer(place.is_some().into())
    }

    fn checkbottom(&mut self) -> Result<(), RunError> {
        let n = self.entity(0)?;
        let mut world = self.world();
        let own = world.extra_vector(n, "gravitydir");
        let up = if own.is_zero() {
            Vec3::new(0.0, 0.0, 1.0)
        } else {
            -own
        };
        let stands = world.has_bottom(n, up)?;
        self.answer(stands.into())
    }

    fn pushmove(&mut self) -> Result<(), RunError> {
        let n = self.entity(0)?;
        let push = Push {
            step: self.point(1)?,
            turn: self.point(2)?,
        };
        let moved = self.world().push_all(n, push)?;
        self.answer(moved.into())
    }

    /// `PF_walkmove`: a step of the program's own `self` one way (FTEBI-22.7).
    fn walkmove(&mut self) -> Result<bool, RunError> {
        let n = self.program_self();
        let (yaw, dist) = (self.number_of(0)?, self.number_of(1)?);
        let tells = self.call().argc() >= OWN_LINE && self.number_of(2)? != 0.0;
        let mut world = self.world();
        if !world.can_step(n) {
            return Ok(false);
        }
        let stance = world.stance_of(n);
        let step = Step {
            by: stance.towards(yaw, dist),
            stance,
            gait: Gait {
                tells,
                ..Gait::WALK
            },
        };
        world.keeping_self(|world| world.step_by(n, &step))
    }

    /// `PF_walkmovedist`: how far the step went.
    fn walkmovedist(&mut self) -> Result<(), RunError> {
        let n = self.program_self();
        let start = self.world().vector(n, "origin");
        self.walkmove()?;
        let gone = self.world().vector(n, "origin") - start;
        self.read(|call| call.call().return_float(gone.length()))
    }

    /// `PF_h2movestep`.
    fn movestep(&mut self) -> Result<(), RunError> {
        let n = self.program_self();
        let by = Vec3::new(self.number_of(0)?, self.number_of(1)?, self.number_of(2)?);
        let tells = float_to_int(self.number_of(PARM3)?) != 0;
        let mut world = self.world();
        let step = Step {
            by,
            stance: world.stance_of(n),
            gait: Gait {
                tells,
                ..Gait::BLIND
            },
        };
        let moved = world.keeping_self(|world| world.step_by(n, &step))?;
        self.read(|call| call.call().return_int(i32::from(moved)))
    }

    fn movetogoal(&mut self) -> Result<(), RunError> {
        let n = self.program_self();
        let dist = self.number_of(0)?;
        self.world().walk_to_goal(n, dist)
    }

    /// `PF_runclientphys` (FTEBI-21.46).
    fn run_client_physics(&mut self) -> Result<(), RunError> {
        let n = self.entity(0)?;
        let mut world = self.world();
        if n == 0 {
            return world.con_printf(b"runplayerphysics called on read-only entity\n");
        }
        world.run_players_physics(n)
    }
}

impl ServerCall<'_, '_, '_> {
    /// Sets the global of a trace that has one of `names`: the first that the program has.
    fn set_trace_global<const N: usize>(&mut self, names: &[&str], values: [Slot; N]) {
        let mut names = names.iter();
        if let Some(name) = names.find(|name| self.named_global(name).is_some()) {
            self.set_named_global(name, values);
        }
    }

    /// Sets a global of a trace that FTEQW has as a float and as an int, and that DarkPlaces has
    /// under one name as either.
    fn set_trace_bits(&mut self, [float, int, either]: [&str; 3], bits: u32) {
        let as_float = Slot::from_f32(double_to_float(f64::from(bits)));
        let value = bits.cast_signed();
        if self.named_global(float).is_none() && self.named_global(int).is_none() {
            let def = self.vm.progs().ed_find_global(either.as_bytes());
            match def.map(FteType::of) {
                Some(FteType::Float) => self.set_named_global(either, [as_float]),
                Some(FteType::Integer) => {
                    self.set_named_global(either, [Slot::from_i32(value)]);
                }
                _ => {}
            }
            return;
        }
        self.set_named_global(float, [as_float]);
        self.set_named_global(int, [Slot::from_i32(value)]);
    }

    /// `set_trace_globals` (FTEBI-22.2): what a move did, in the globals that the program has.
    pub(super) fn set_impact_globals(&mut self, impact: &Impact) -> Result<(), RunError> {
        let trace = &impact.trace;
        let truth = |yes: bool| [Slot::from_f32(if yes { 1.0 } else { 0.0 })];
        let fraction = if trace.startsolid && !self.is_on("sv_gameplayfix_honest_tracelines") {
            1.0
        } else {
            trace.fraction
        };
        self.set_named_global("trace_allsolid", truth(trace.allsolid));
        self.set_named_global("trace_startsolid", truth(trace.startsolid));
        self.set_named_global("trace_inwater", truth(trace.inwater));
        self.set_named_global("trace_inopen", truth(trace.inopen));
        self.set_trace_global(
            &["trace_fraction", "trace_frac"],
            [Slot::from_f32(fraction)],
        );
        let endpos = trace.endpos.get().map(Slot::from_f32);
        self.set_trace_global(&["trace_endpos", "trace_impact"], endpos);
        let normal = trace.plane.normal.get().map(Slot::from_f32);
        self.set_trace_global(&["trace_plane_normal", "trace_normal"], normal);
        self.set_named_global("trace_plane_dist", [Slot::from_f32(trace.plane.dist)]);
        let ent = self.value_of(trace.ent.unwrap_or(0));
        self.set_named_global("trace_ent", [Slot::from_i32(ent)]);
        self.set_struck_globals(impact.struck)?;
        self.set_trace_bits(
            [
                "trace_endcontentsf",
                "trace_endcontentsi",
                "trace_endcontents",
            ],
            impact.contents.bits().cast_unsigned(),
        );
        let hit = int_to_float(impact.contents.darkplaces());
        self.set_named_global("trace_dphitcontents", [Slot::from_f32(hit)]);
        Ok(())
    }

    /// Sets the globals that say which part of a thing a move met (FTEBI-45.9, FTEBI-46.4). A
    /// Quake map's own hulls do not say.
    fn set_struck_globals(&mut self, struck: Struck) -> Result<(), RunError> {
        let mut name = None;
        let mut flags = 0;
        let counted = |index: usize| i32::try_from(index.saturating_add(1)).unwrap_or(0);
        let (mut brush, mut face, mut surface) = (0, 0, 0);
        let (mut bone, mut triangle) = (0, 0);
        match struck {
            Struck::Unknown | Struck::Nameless => {}
            Struck::Added(hit) => (brush, face) = (hit.brush.number(), hit.face.number()),
            Struck::Hitbox(hit) => {
                (brush, face) = (counted(hit.number), i32::from(hit.side));
                (surface, bone) = (hit.body, counted(hit.bone));
            }
            Struck::Triangle(hit) => {
                bone = hit.bone.map_or(0, counted);
                triangle = counted(hit.triangle);
                if let Some(known) = self.surface_of(&hit)? {
                    name = Some(known.struck_name);
                    flags = known.flags;
                    surface = known.id.number().cast_signed();
                }
            }
        }
        let name = name.filter(|name| !name.is_empty());
        let name = name.map_or(0, |name| {
            self.server.builtins.engine_mut().strings.set_temp(name)
        });
        for (global, value) in [
            ("trace_surfacename", name),
            ("trace_dphittexturename", name),
            ("trace_dpstartcontents", 0),
            ("trace_brush_id", brush),
            ("trace_brush_faceid", face),
            ("trace_surface_id", surface),
            ("trace_bone_id", bone),
            ("trace_triangle_id", triangle),
        ] {
            self.set_named_global(global, [Slot::from_i32(value)]);
        }
        let as_float = Slot::from_f32(double_to_float(f64::from(flags)));
        self.set_named_global("trace_dphitq3surfaceflags", [as_float]);
        self.set_trace_bits(
            [
                "trace_surfaceflagsf",
                "trace_surfaceflagsi",
                "trace_surfaceflags",
            ],
            flags,
        );
        Ok(())
    }

    /// Runs `f` and puts `self` back as it was.
    pub(super) fn keeping_self<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T, RunError>,
    ) -> Result<T, RunError> {
        let was = self.global("self");
        let done = f(self);
        self.set_global("self", was);
        done
    }
}
